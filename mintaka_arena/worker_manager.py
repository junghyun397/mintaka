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
from urllib.parse import parse_qs, urlsplit, urlunsplit

from rusty_renju_c import log

from . import arena
from . import binary_manager
from .engine import TimeUnit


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
class WorkerOptions:
    address: str
    count: int


def parse_worker(value: str, time_unit: TimeUnit) -> WorkerOptions:
    if value == "local" or value.startswith("local="):
        count = int(value.split("=", 1)[1]) if "=" in value else os.cpu_count() or 1
        return WorkerOptions("local", count)

    url = urlsplit(value)
    query = parse_qs(url.query)
    address = urlunsplit((url.scheme, url.netloc, "", "", ""))
    if "workers" in query:
        count = int(query["workers"][0])
    else:
        count = request_json(address, f"/status/{time_unit}", timeout=3)

    return WorkerOptions(address, count)


@dataclass
class WorkerSettings:
    workers: tuple[str, ...]
    priority: arena.Priority
    timeout_start: float | None
    timeout_play: float | None
    bin_lib: str


@dataclass
class Worker:
    options: WorkerOptions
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


def local_player(config: arena.GameConfig, concurrency: int) -> Play:
    count = config.game.cpus_per_pair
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


def remote_player(
    address: str,
    workers: WorkerSettings,
    game: arena.GameSettings,
    sources: binary_manager.Sources,
    stopping: threading.Event,
) -> Play:
    settings = game.to_json()
    engines = request_json(address, "/prepare", {
        "rule": game.rule.name,
        "sources": binary_manager.sources_to_json(sources),
    }, timeout=workers.timeout_start)

    def play(opening: arena.Opening) -> arena.PairResult:
        data = {
            "engines": engines,
            "settings": settings,
            "priority": workers.priority,
            "opening": opening.to_json(),
            "timeout": workers.timeout_play,
        }

        with request(address, "/play", data, workers.timeout_play) as response:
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
    def __init__(self, settings: WorkerSettings, game: arena.GameSettings, sources: binary_manager.Sources):
        self.settings = settings
        self.game = game
        self.sources = sources
        self.workers: list[Worker] = []
        self.stopping = threading.Event()

    def __enter__(self):
        workers = (parse_worker(value, self.game.time_unit) for value in self.settings.workers)
        options = {worker.address: worker for worker in workers}

        with ThreadPoolExecutor(max_workers=len(options)) as executor:
            starts = [
                executor.submit(self.prepare, worker)
                for worker in options.values()
            ]
            for future in starts:
                worker = future.result()
                if worker is not None:
                    self.workers.append(worker)

        if not self.workers:
            raise RuntimeError("no arena workers remaining")

        count = sum(worker.options.count for worker in self.workers)
        log.info("Arena ready", {"workers": count})
        self.executor = ThreadPoolExecutor(max_workers=count)
        return self

    @finish_on_interrupt()
    def __exit__(self, exc_type, exc_value, traceback):
        self.stopping.set()
        self.executor.shutdown(wait=True, cancel_futures=True)

    def prepare(self, options: WorkerOptions) -> Worker | None:
        if options.address == "local":
            engines = binary_manager.prepare_engines(self.sources, self.game.rule, self.settings.bin_lib)
            config = arena.GameConfig(self.game, **engines)
            play = local_player(config, options.count)
        else:
            try:
                play = remote_player(options.address, self.settings, self.game, self.sources, self.stopping)
            except Exception as error:
                log.warning("Arena skipping", {"address": options.address, "error": error})
                return None

        log.info("Arena workers", {"address": options.address, "count": options.count})
        return Worker(options, play)

    def results(self, openings: list[arena.Opening]) -> Iterator[arena.PairResult]:
        remaining = deque(range(len(openings)))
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
