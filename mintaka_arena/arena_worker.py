import argparse
import hashlib
import json
import math
import os
import select
import sys
import threading
from collections import deque
from contextlib import contextmanager
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from rusty_renju_c import log

from . import arena
from . import binary_manager
from .engine import TimeUnit

type Core = tuple[int] | tuple[int, int]


@dataclass(eq=False)
class Task:
    cpus_per_pair: int | None
    time_unit: TimeUnit
    ready: threading.Event = field(default_factory=threading.Event)
    allocation: list[Core] = field(default_factory=list)

    @property
    def size(self) -> int:
        return self.cpus_per_pair if self.cpus_per_pair is not None else 1

    @property
    def cpus(self) -> list[int]:
        return [core[0] for core in self.allocation]

    @property
    def cost(self) -> int:
        return sum(map(len, self.allocation))


@dataclass
class TaskQueue:
    weight: int | None = None
    pending: deque[Task] = field(default_factory=deque)
    active: int = 0
    last_served: int = 0

    def score(self):
        if self.weight is None:
            return math.inf, self.last_served

        return self.active / self.weight, self.last_served


class CorePool:
    def __init__(self, cores: list[Core], pin_workers: bool = True):
        self.cores = cores
        self.pin_workers = pin_workers
        self.free = {cpu for core in cores for cpu in core}
        if len(self.free) != self.capacity(TimeUnit.NODES):
            raise ValueError("affinity pools must contain distinct CPUs")

    @classmethod
    def from_args(cls, args):
        if args.smt_affinity_pool:
            if sys.platform != "linux":
                raise ValueError("--smt-affinity-pool requires Linux")
            if not args.affinity_pool or len(args.affinity_pool) != len(args.smt_affinity_pool):
                raise ValueError("--smt-affinity-pool requires a matching --affinity-pool")
            return cls(list(zip(args.affinity_pool, args.smt_affinity_pool)))

        if args.affinity_pool:
            return cls([(cpu,) for cpu in args.affinity_pool])

        if args.max_workers is not None and args.max_workers < 1:
            raise ValueError("--max-workers must be positive")

        if sys.platform == "linux":
            cpus = sorted(os.sched_getaffinity(0))[:args.max_workers]
        else:
            cpus = range(args.max_workers or os.cpu_count() or 1)
        return cls([(cpu,) for cpu in cpus], pin_workers=False)

    def capacity(self, time_unit: TimeUnit) -> int:
        if time_unit == TimeUnit.CLOCK:
            return len(self.cores)
        return sum(map(len, self.cores))

    def allocate(self, task: Task) -> bool:
        idle = [core for core in self.cores if self.free.issuperset(core)]

        if task.time_unit == TimeUnit.CLOCK:
            candidates = idle
        else:
            available = [core[0] for core in idle]
            if len(available) < task.size:
                available.extend(sorted(self.free.difference(available)))
            candidates = [(cpu,) for cpu in available]

        if len(candidates) < task.size:
            return False

        task.allocation = candidates[:task.size]
        for core in task.allocation:
            self.free.difference_update(core)
        return True

    def release(self, task: Task):
        for core in task.allocation:
            self.free.update(core)
        task.allocation.clear()

    def affinity(self, task: Task) -> list[int] | None:
        if sys.platform == "linux" and (self.pin_workers or task.cpus_per_pair is not None):
            return task.cpus
        return None


class Scheduler:
    def __init__(self, pool: CorePool):
        self.pool = pool
        self.queues = {
            arena.Priority.HIGH: TaskQueue(2),
            arena.Priority.NORMAL: TaskQueue(1),
            arena.Priority.LOW: TaskQueue(),
        }
        self.sequence = 0
        self.lock = threading.Lock()
        self.closed = False

    def dispatch(self):
        while not self.closed:
            waiting = (queue for queue in self.queues.values() if queue.pending)
            queue = min(waiting, key=TaskQueue.score, default=None)
            if queue is None or not self.pool.allocate(queue.pending[0]):
                return

            task = queue.pending.popleft()
            self.sequence += 1
            queue.last_served = self.sequence
            queue.active += task.cost
            task.ready.set()

    @contextmanager
    def submit(self, priority: arena.Priority, cpus_per_pair: int | None, time_unit: TimeUnit):
        task = Task(cpus_per_pair, time_unit)
        if not 1 <= task.size <= self.pool.capacity(time_unit):
            raise ValueError("invalid CPU count per pair")

        queue = self.queues[priority]

        with self.lock:
            if self.closed:
                raise RuntimeError("worker is shutting down")
            queue.pending.append(task)
            self.dispatch()

        try:
            yield task
        finally:
            with self.lock:
                if task.allocation:
                    queue.active -= task.cost
                    self.pool.release(task)
                else:
                    queue.pending.remove(task)
                self.dispatch()

    def close(self):
        with self.lock:
            self.closed = True
            for queue in self.queues.values():
                for task in queue.pending:
                    task.ready.set()


class ArenaWorker(ThreadingHTTPServer):
    daemon_threads = False
    request_queue_size = 128

    def __init__(self, address, pool: CorePool, bin_lib="."):
        self.bin_lib = bin_lib
        self.engines: dict[str, str] = {}
        self.scheduler = Scheduler(pool)
        super().__init__(address, ArenaWorkerHandler)

    def server_close(self):
        self.scheduler.close()
        super().server_close()

    def prepare(self, data):
        sources = {
            arena.Player(name): binary_manager.Source.from_json(source) if isinstance(source, dict) else source
            for name, source in data["sources"].items()
        }
        paths = binary_manager.prepare_engines(sources, data["rule"], self.bin_lib)
        engines = {}
        for name, path in paths.items():
            key = hashlib.sha256(path.encode()).hexdigest()
            self.engines[key] = path
            engines[name] = key
        return engines

    def config(self, data) -> arena.Config:
        engines = data["engines"]
        return arena.Config(argparse.Namespace(
            base_path=self.engines[engines["base_path"]],
            target_path=self.engines[engines["target_path"]],
            **data["settings"],
        ))


class ArenaWorkerHandler(BaseHTTPRequestHandler):
    server: ArenaWorker

    def log_message(self, format, *args):
        log.debug(f"Arena Worker [{self.address_string()}]", {"message": format % args})

    def log_error(self, format, *args):
        log.error(f"Arena Worker [{self.address_string()}]", {"message": format % args})

    def reply(self, status, data):
        body = json.dumps(data).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/status/clock":
            self.reply(200, self.server.scheduler.pool.capacity(TimeUnit.CLOCK))
        elif self.path == "/status/nodes":
            self.reply(200, self.server.scheduler.pool.capacity(TimeUnit.NODES))
        else:
            self.send_error(404)

    def do_POST(self):
        try:
            data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if self.path == "/prepare":
                self.reply(200, self.server.prepare(data))
            elif self.path == "/play":
                self.play(data)
            else:
                self.send_error(404)
        except (BrokenPipeError, ConnectionResetError):
            pass
        except Exception as error:
            log.exception("Arena request failed", {"path": self.path})
            self.reply(500, {"error": str(error)})

    def wait_for_slot(self, task: Task, timeout: float | None) -> bool:
        interval = min(1, timeout / 2) if timeout else 1
        while True:
            ready = task.ready.wait(interval)
            if self.server.scheduler.closed or select.select([self.connection], [], [], 0)[0]:
                return False

            if ready:
                self.wfile.write(b'{"status":"playing"}\n')
                return True
            self.wfile.write(b'{"status":"queued"}\n')

    def play(self, data):
        config = self.server.config(data)
        opening = arena.Opening.from_json(data["opening"])
        priority = arena.Priority(data["priority"])

        scheduler = self.server.scheduler
        with scheduler.submit(priority, config.args.cpus_per_pair, config.time_unit) as task:
            self.send_response(200)
            self.send_header("Content-Type", "application/x-ndjson")
            self.end_headers()

            if not self.wait_for_slot(task, data["timeout"]):
                return

            cpus = scheduler.pool.affinity(task)
            log.info("Arena play", {"priority": priority, "opening": opening.sequence})
            try:
                pair = arena.play_pair(config, opening, cpus)
                result = pair.to_json()
            except Exception as error:
                log.exception("Arena play failed", {"opening": opening.sequence})
                result = {"error": str(error)}

        self.wfile.write(json.dumps(result).encode() + b"\n")


def main():
    parser = argparse.ArgumentParser()

    parser.add_argument("--bin-lib", default=".")
    parser.add_argument("--address", type=str, default="0.0.0.0")

    group = parser.add_mutually_exclusive_group()
    group.add_argument("--max-workers", type=int)
    group.add_argument("--affinity-pool", type=int, nargs="+")
    parser.add_argument("--smt-affinity-pool", type=int, nargs="+")

    parser.add_argument("--port", type=int, default=8051)
    parser.add_argument("--log-level", choices=["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"], default="INFO")

    args = parser.parse_args()
    log.configure(args.log_level)

    try:
        pool = CorePool.from_args(args)
    except ValueError as error:
        parser.error(str(error))

    address = (args.address, args.port)
    with ArenaWorker(address, pool, args.bin_lib) as worker:
        log.info("Arena worker", {"address": args.address, "port": args.port, "max-workers": pool.capacity(TimeUnit.CLOCK)})
        try:
            worker.serve_forever()
        except KeyboardInterrupt:
            pass
        finally:
            log.info("Arena worker", {"status": "shutting down"})


if __name__ == "__main__":
    main()
