import argparse
import json
import os
import signal
import sys
import threading
import urllib.request
from collections import deque
from collections.abc import Callable, Iterator
from concurrent.futures import FIRST_COMPLETED, Future, ThreadPoolExecutor, wait
from contextlib import contextmanager
from dataclasses import dataclass
from functools import partial
from queue import Queue

from rusty_renju_c import log

from . import arena
from . import binary_manager


def request(address, path, data=None, timeout=None):
    message = urllib.request.Request(
        address.rstrip("/") + path,
        data=json.dumps(data).encode() if data is not None else None,
        headers={"Content-Type": "application/json"},
    )
    return urllib.request.urlopen(message, timeout=timeout)


def request_json(address, path, data=None, timeout=None):
    with request(address, path, data, timeout) as response:
        return json.load(response)


Play = Callable[[arena.Opening], arena.PairResult]


@dataclass
class Worker:
    options: arena.WorkerOptions
    play: Play
    active: int = 0


@contextmanager
def finish_on_interrupt():
    if threading.current_thread() is not threading.main_thread():
        yield
        return

    interrupted = False

    def interrupt(_, __):
        nonlocal interrupted
        interrupted = True

    previous = {
        signum: signal.signal(signum, interrupt)
        for signum in (signal.SIGINT, signal.SIGTERM)
    }

    try:
        yield
    finally:
        for signum, handler in previous.items():
            signal.signal(signum, handler)
    if interrupted:
        raise KeyboardInterrupt


def local_player(config: arena.Config, concurrency: int) -> Play:
    count = config.args.affinity
    if sys.platform != "linux" or count is None:
        return partial(arena.play_pair, config, cpus=None)

    cpus = sorted(os.sched_getaffinity(0))
    slots = Queue()
    for slot in range(concurrency):
        slots.put([cpus[(slot * count + offset) % len(cpus)] for offset in range(min(count, len(cpus)))])

    def play(opening: arena.Opening) -> arena.PairResult:
        affinity = slots.get()
        try:
            return arena.play_pair(config, opening, affinity)
        finally:
            slots.put(affinity)

    return play


def remote_player(address: str, sources, settings, args, stopping: threading.Event) -> Play:
    engines = request_json(address, "/prepare", {
        "rule": args.rule,
        "sources": {
            str(player): source.to_json() if isinstance(source, binary_manager.Source) else source
            for player, source in sources.items()
        },
    }, timeout=args.timeout_start)

    def play(opening: arena.Opening) -> arena.PairResult:
        data = {
            "engines": engines,
            "settings": settings,
            "priority": str(args.priority),
            "opening": opening.to_json(),
            "timeout": args.timeout_play,
        }

        with request(address, "/play", data, args.timeout_play) as response:
            for line in response:
                result = json.loads(line)
                if "status" in result:
                    if result["status"] == "queued" and stopping.is_set():
                        raise InterruptedError
                    continue

                if "error" in result:
                    raise RuntimeError(result["error"])
                return arena.PairResult.from_json(result)

        raise ConnectionError(address)

    return play


class WorkerManager:
    def __init__(self, config: arena.Config):
        self.config = config
        self.workers: list[Worker] = []
        self.stopping = threading.Event()

    def __enter__(self):
        args = self.config.args
        options = {worker.address: worker for worker in args.workers}
        sources = binary_manager.prepare_sources(args)
        settings = {name: getattr(args, name) for name in arena.GAME_SETTINGS}

        with ThreadPoolExecutor(max_workers=len(options)) as executor:
            starts = [
                executor.submit(self.prepare, worker, sources, settings)
                for worker in options.values()
            ]
            for future in starts:
                worker = future.result()
                if worker is not None:
                    self.workers.append(worker)

        if not self.workers:
            raise RuntimeError("no arena workers remaining")

        self.executor = ThreadPoolExecutor(max_workers=sum(worker.options.count for worker in self.workers))
        return self

    @finish_on_interrupt()
    def __exit__(self, exc_type, exc_value, traceback):
        self.stopping.set()
        self.executor.shutdown(wait=True, cancel_futures=True)

    def prepare(self, options: arena.WorkerOptions, sources, settings) -> Worker | None:
        args = self.config.args
        if options.address == "local":
            engines = binary_manager.prepare_engines(sources, args.rule, args.bin_lib)
            config = arena.Config(argparse.Namespace(**settings, **engines))
            play = local_player(config, options.count)
        else:
            try:
                play = remote_player(options.address, sources, settings, args, self.stopping)
            except Exception as error:
                log.warning("Arena skipping", {"address": options.address, "error": error})
                return None

        log.info("Arena workers", {"address": options.address, "count": options.count})
        return Worker(options, play)

    def results(self, openings: list[arena.Opening]) -> Iterator[arena.PairResult]:
        remaining = deque(range(self.config.args.max_openings))
        pending: dict[Future[arena.PairResult], tuple[Worker, int]] = {}
        completed: dict[int, arena.PairResult] = {}
        next_result = 0

        while remaining or pending:
            for worker in self.workers:
                while remaining and worker.active < worker.options.count:
                    index = remaining.popleft()
                    future = self.executor.submit(worker.play, openings[index])
                    pending[future] = worker, index
                    worker.active += 1

            if not pending:
                raise RuntimeError("no arena workers remaining")

            done, _ = wait(pending, return_when=FIRST_COMPLETED)
            for future in done:
                worker, index = pending.pop(future)
                worker.active -= 1
                try:
                    completed[index] = future.result()
                except Exception as error:
                    if worker.options.address == "local":
                        raise
                    if worker in self.workers:
                        self.workers.remove(worker)
                        log.warning("Arena disabled", {"address": worker.options.address, "error": error})
                    remaining.appendleft(index)

            while next_result in completed:
                yield completed.pop(next_result)
                next_result += 1
