import argparse
import hashlib
import json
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


@dataclass(eq=False)
class Task:
    size: int
    ready: threading.Event = field(default_factory=threading.Event)
    cpus: list[int] = field(default_factory=list)


@dataclass
class TaskQueue:
    weight: int
    pending: deque[Task] = field(default_factory=deque)
    active: int = 0
    last_served: int = 0

    def score(self):
        return self.active / self.weight, self.last_served


class Scheduler:
    def __init__(self, capacity: int, affinity_pool: list[int] | None):
        self.capacity = capacity
        self.available = capacity
        self.cpus = deque(affinity_pool or [])
        self.queues = {priority: TaskQueue(priority.value) for priority in arena.Priority}
        self.sequence = 0
        self.lock = threading.Lock()
        self.closed = False

    def dispatch(self):
        while self.available and not self.closed:
            waiting = (queue for queue in self.queues.values() if queue.pending)
            queue = min(waiting, key=TaskQueue.score, default=None)
            if queue is None or queue.pending[0].size > self.available:
                return

            task = queue.pending.popleft()
            if self.cpus:
                task.cpus = [self.cpus.popleft() for _ in range(task.size)]

            self.sequence += 1
            queue.last_served = self.sequence
            queue.active += task.size
            self.available -= task.size
            task.ready.set()

    @contextmanager
    def submit(self, priority: arena.Priority, size: int):
        queue = self.queues[priority]
        task = Task(size)

        with self.lock:
            if self.closed:
                raise RuntimeError("worker is shutting down")
            queue.pending.append(task)
            self.dispatch()

        try:
            yield task
        finally:
            with self.lock:
                if task in queue.pending:
                    queue.pending.remove(task)
                else:
                    queue.active -= size
                    self.available += size
                    self.cpus.extend(task.cpus)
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

    def __init__(self, address, max_workers, affinity_pool=None, bin_lib="."):
        self.bin_lib = bin_lib
        self.engines: dict[str, str] = {}
        self.pin_workers = affinity_pool is not None
        if sys.platform == "linux":
            if affinity_pool is None:
                affinity_pool = sorted(os.sched_getaffinity(0))
            max_workers = min(max_workers, len(affinity_pool))
        else:
            affinity_pool = None

        self.scheduler = Scheduler(max_workers, affinity_pool)
        super().__init__(address, ArenaWorkerHandler)

    def server_close(self):
        self.scheduler.close()
        super().server_close()

    def prepare(self, data):
        sources = {
            arena.Player[name.upper()]: binary_manager.Source.from_json(source) if isinstance(source, dict) else source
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
        if self.path == "/status":
            self.reply(200, self.server.scheduler.capacity)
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
        priority = arena.Priority.parse(data["priority"])
        size = config.args.affinity or 1

        with self.server.scheduler.submit(priority, size) as task:
            self.send_response(200)
            self.send_header("Content-Type", "application/x-ndjson")
            self.end_headers()

            if not self.wait_for_slot(task, data["timeout"]):
                return

            cpus = task.cpus if self.server.pin_workers or config.args.affinity else None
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

    parser.add_argument("--port", type=int, default=8051)
    parser.add_argument("--log-level", choices=["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"], default="INFO")

    args = parser.parse_args()
    log.configure(args.log_level)

    max_workers = args.max_workers if args.max_workers is not None \
        else len(args.affinity_pool) if args.affinity_pool is not None \
        else (os.cpu_count() or 1)

    with ArenaWorker((args.address, args.port), max_workers, args.affinity_pool, args.bin_lib) as worker:
        log.info("Arena worker", {"address": args.address, "port": args.port, "max-workers": worker.scheduler.capacity})
        try:
            worker.serve_forever()
        except KeyboardInterrupt:
            pass
        finally:
            log.info("Arena worker", {"status": "shutting down"})


if __name__ == "__main__":
    main()
