import json
import signal
import sys
import threading
import time
import urllib.error
import urllib.request
from collections import deque
from collections.abc import Callable, Iterator
from concurrent.futures import FIRST_COMPLETED, Future, ThreadPoolExecutor, wait
from contextlib import contextmanager
from dataclasses import dataclass
from functools import partial

from rusty_renju_c import log

from . import arena
from . import binary_manager


class HTTPError(RuntimeError):
    def __init__(self, status, message):
        super().__init__(message)
        self.status = status


class AllocationLost(HTTPError):
    pass


def request_json(address, path, data=None, timeout=None):
    request = urllib.request.Request(
        address.rstrip("/") + path,
        data=json.dumps(data).encode() if data is not None else None,
        headers={"Content-Type": "application/json"},
    )
    try:
        response = urllib.request.urlopen(request, timeout=timeout)
    except urllib.error.HTTPError as error:
        error_type = AllocationLost if error.code == 410 else HTTPError
        raise error_type(error.code, f"{address}{path}: {error.read().decode(errors='replace')}") from error
    with response:
        return json.load(response)


@dataclass
class RemoteWorker:
    address: str
    key: str

    @classmethod
    def acquire(cls, address, timeout=None, preempt=False):
        allocation = request_json(address, "/acquire", {"preempt": preempt}, timeout=timeout)
        return cls(address, allocation["key"])

    def start(self, count, sources, settings, timeout=None):
        request_json(self.address, "/start", {
            "key": self.key,
            "workers": count,
            "sources": {
                str(player): source.to_json() if isinstance(source, binary_manager.Source) else source
                for player, source in sources.items()
            },
            "settings": settings,
        }, timeout=timeout)

    def play(self, opening, timeout=None):
        return arena.PairResult.from_json(request_json(self.address, "/play", {
            "key": self.key,
            "opening": opening.to_json(),
        }, timeout=timeout))

    def stop(self, timeout=None):
        try:
            request_json(self.address, "/stop", {"key": self.key}, timeout=timeout)
        except HTTPError as error:
            if error.status not in (409, 410):
                raise


@dataclass
class Running:
    play: Callable[[arena.Opening], arena.PairResult]
    remote: RemoteWorker | None = None


@dataclass
class Waiting:
    retry_at: float


@dataclass
class Disabled:
    remote: RemoteWorker | None = None


@dataclass
class Starting:
    future: Future[Running | Waiting | Disabled]


WorkerState = Starting | Running | Waiting | Disabled


@dataclass
class Worker:
    options: arena.WorkerOptions
    state: WorkerState
    active: int = 0


PendingGames = dict[Future[arena.PairResult], tuple[Worker, int]]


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


class WorkerManager:
    def __init__(self, config: arena.Config):
        self.config = config
        self.workers: list[Worker] = []
        self.executor = None

    @property
    def concurrency(self) -> int:
        return sum(worker.options.count for worker in self.workers if isinstance(worker.state, Running))

    def __enter__(self):
        try:
            self.prepare()
        except BaseException:
            self.__exit__(*sys.exc_info())
            raise
        return self

    def prepare(self):
        args = self.config.args
        requests = {worker.address: worker for worker in args.workers}
        self.sources = binary_manager.prepare_sources(args)
        self.settings = {name: getattr(args, name) for name in arena.GAME_SETTINGS}
        self.retry_interval = 10 if args.wait is None else args.wait

        requested = sum(options.count for options in requests.values())
        self.executor = ThreadPoolExecutor(max_workers=sum(max(1, options.count) for options in requests.values()))
        for options in requests.values():
            future = self.executor.submit(self.start_worker, options, initial=True)
            self.workers.append(Worker(options, Starting(future)))

        for worker in self.workers:
            worker.state = worker.state.future.result()

        concurrency = self.concurrency
        if concurrency == 0 and not any(isinstance(worker.state, Waiting) for worker in self.workers):
            raise RuntimeError("no arena workers remaining")
        if concurrency < requested:
            log.warning("Arena concurrency", {"requested": requested, "available": concurrency})

    def start_worker(self, options, *, initial) -> Running | Waiting | Disabled:
        address, count = options.address, options.count
        if address == "local":
            config = binary_manager.build_config(self.sources, self.settings)
            affinity_queue = arena.create_affinity_queue(config, count)
            log.info("Arena workers", {"address": address, "count": count})
            return Running(partial(arena.play_pair, config, affinity_queue=affinity_queue))

        args = self.config.args
        try:
            remote = RemoteWorker.acquire(address, timeout=args.timeout_start, preempt=initial and options.preempt)
        except Exception as error:
            if isinstance(error, HTTPError) and error.status == 409 and (not initial or args.wait is not None):
                if initial:
                    log.warning("Arena waiting", {"address": address})
                return Waiting(time.monotonic() + self.retry_interval)
            log.warning("Arena skipping", {"address": address, "error": error})
            return Disabled()

        try:
            remote.start(count, self.sources, self.settings, timeout=args.timeout_start)
        except Exception as error:
            return self.failed_state(remote, error)

        log.info("Arena workers", {"address": address, "count": count})
        return Running(partial(remote.play, timeout=args.timeout_play), remote)

    def failed_state(self, remote, error) -> Waiting | Disabled:
        if isinstance(error, AllocationLost):
            log.warning("Arena lost", {"address": remote.address})
            return Waiting(time.monotonic() + self.retry_interval)

        log.warning("Arena disabled", {"address": remote.address, "error": error})
        return Disabled(remote)

    def poll_workers(self, pending: PendingGames):
        starts = {}
        deadlines = []
        for worker in self.workers:
            state = worker.state
            if isinstance(state, Waiting) and not worker.active:
                if state.retry_at <= time.monotonic():
                    future = self.executor.submit(self.start_worker, worker.options, initial=False)
                    worker.state = Starting(future)
                else:
                    deadlines.append(state.retry_at)
            if isinstance(worker.state, Starting):
                starts[worker.state.future] = worker

        timeout = max(0, min(deadlines) - time.monotonic()) if deadlines else None
        if not pending and not starts:
            if timeout is None:
                raise RuntimeError("no arena workers remaining")
            time.sleep(timeout)
            return ()

        done, _ = wait(pending.keys() | starts.keys(), timeout=timeout, return_when=FIRST_COMPLETED)
        for future in done & starts.keys():
            starts[future].state = future.result()
        return done & pending.keys()

    def submit_openings(self, openings, pending: PendingGames, retries, next_opening):
        for worker in self.workers:
            if not isinstance(worker.state, Running):
                continue
            while worker.active < worker.options.count:
                if retries:
                    index = retries.popleft()
                elif next_opening < self.config.args.max_openings:
                    index = next_opening
                    next_opening += 1
                else:
                    break
                future = self.executor.submit(worker.state.play, openings[index])
                pending[future] = worker, index
                worker.active += 1

        return next_opening

    def handle_worker_failure(self, worker, error):
        if worker.options.address == "local":
            raise error

        state = worker.state
        if isinstance(state, Running) or (isinstance(state, Disabled) and isinstance(error, AllocationLost)):
            worker.state = self.failed_state(state.remote, error)

    def process_completed_games(self, done, pending: PendingGames, completed, retries):
        for future in done:
            worker, index = pending.pop(future)
            worker.active -= 1
            try:
                pair = future.result()
            except Exception as error:
                self.handle_worker_failure(worker, error)

                if isinstance(error, AllocationLost):
                    retries.append(index)
                else:
                    completed[index] = None
            else:
                completed[index] = pair
                log.debug("Arena result received", {"worker": worker.options.address, "opening": index + 1})

    def results(self, openings: list[arena.Opening]) -> Iterator[arena.PairResult]:
        pending: PendingGames = {}
        completed: dict[int, arena.PairResult | None] = {}
        retries = deque()
        next_opening = 0
        next_result = 0

        try:
            while next_result < self.config.args.max_openings:
                next_opening = self.submit_openings(openings, pending, retries, next_opening)
                done = self.poll_workers(pending)
                self.process_completed_games(done, pending, completed, retries)

                while next_result in completed:
                    pair = completed.pop(next_result)
                    next_result += 1
                    if pair is not None:
                        yield pair
        finally:
            for future in pending:
                future.cancel()

    def stop_worker(self, worker):
        state = worker.state
        if isinstance(state, Starting):
            future = state.future
            if future.cancelled() or future.exception() is not None:
                return

            state = future.result()

        if isinstance(state, Waiting) or state.remote is None:
            return

        try:
            state.remote.stop(timeout=5 if isinstance(state, Disabled) else None)
        except Exception as error:
            if isinstance(state, Disabled):
                log.warning("Arena stop failed", {"address": state.remote.address, "error": error})
            else:
                log.error("Arena stop failed", {"address": state.remote.address, "error": error})
                return error

    @finish_on_interrupt()
    def __exit__(self, exc_type, exc_value, traceback):
        if self.executor is not None:
            self.executor.shutdown(wait=True, cancel_futures=True)

        cleanup_error = None
        for worker in self.workers:
            error = self.stop_worker(worker)
            cleanup_error = cleanup_error or error

        if exc_type is None and cleanup_error is not None:
            raise cleanup_error
