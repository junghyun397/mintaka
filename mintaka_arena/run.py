import argparse
import csv
import json
import re
import uuid
from collections.abc import Callable, Generator, Iterable
from dataclasses import asdict, dataclass
from pathlib import Path

from rusty_renju_c import RuleKind, log

from . import arena, binary_manager
from .engine import Protocol, TimeUnit
from .worker_manager import WorkerManager, WorkerSettings


def log_pattern(value: str) -> str:
    try:
        re.compile(value)
    except re.error as error:
        raise argparse.ArgumentTypeError(str(error)) from error
    return value


def new_parser(default_time: list[int]) -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser()
    binary_manager.add_build_arguments(parser)

    parser.add_argument("--workers", nargs="+", default=["local=2"],
                        metavar="URL", help="http(s)://HOST:PORT?workers=N or local=N (default: local=2)")
    parser.add_argument("--priority", type=str.lower, choices=list(arena.Priority), default=arena.Priority.NORMAL,
                        help="remote scheduling priority (low is background only, default: normal)")
    parser.add_argument("--timeout-start", type=float, help="engine preparation timeout in seconds")
    parser.add_argument("--timeout-play", type=float, help="pair timeout in seconds, excluding queue time")

    for player in arena.Player:
        parser.add_argument(f"--{player}-protocol", type=str.lower, choices=list(Protocol),
                            default=Protocol.MINTAKA, help=f"defaults to mintaka, piskvork requires --{player}-path")
        parser.add_argument(f"--{player}-params", type=str, default="")
        parser.add_argument(f"--{player}-time", type=int, nargs=3, default=default_time,
                            metavar=("TOTAL", "INCREMENT", "TURN"), help="in ms or kilo nodes")
        parser.add_argument(f"--{player}-init-commands", action="extend", nargs="+", default=[],
                            metavar="COMMAND", help="commands sent after engine setup, one quoted argument per command")
        parser.add_argument(f"--{player}-log-regex", type=log_pattern, metavar="REGEX",
                            help="search Piskvork log lines using integer groups score, depth, seldepth, nodes, "\
                                 "knodes or mnodes (capture digits without unit suffixes)")

    parser.add_argument("--openings-file", type=Path, help="CSV with opening sequences in the first column")
    parser.add_argument("--max-openings", type=int, help="total pair limit including replayed pairs (default: all openings)")

    parser.add_argument("--cpus-per-pair", type=int, help="CPUs allocated to each game pair")

    parser.add_argument("--resume", action="store_true", help="restore run settings and replay completed pairs")
    parser.add_argument("--jsonl-path", type=Path, help="pair results (defaults to metadata path with .jsonl suffix)")
    parser.add_argument("--metadata-path", type=Path, help="write run settings, or read them with --resume")

    parser.add_argument("--monitor-urls", action="extend", nargs="+", default=[],
                        metavar="URL", help="base URLs for posting run progress")
    parser.add_argument("--monitor-title", help="display name for the monitored run")

    parser.add_argument("--time-unit", type=str.lower, choices=list(TimeUnit), default=TimeUnit.CLOCK)

    parser.add_argument("--draw-in", type=int, default=201)

    parser.add_argument("--log-level", choices=["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"], default="INFO")

    return parser


@dataclass
class Run:
    mode: str
    id: uuid.UUID
    game: arena.GameSettings
    workers: WorkerSettings
    sources: binary_manager.Sources
    openings: list[arena.Opening]
    max_openings: int
    metadata_path: Path | None
    jsonl_path: Path | None
    resume: bool
    monitor_urls: tuple[str, ...]
    monitor_title: str | None

    @classmethod
    def parse[T](
        cls,
        parser: argparse.ArgumentParser,
        mode: str,
        from_args: Callable[[argparse.Namespace], T],
        settings_type: type[T],
    ) -> tuple["Run", T]:
        args = parser.parse_args()
        log.configure(args.log_level)

        workers = WorkerSettings(
            workers=tuple(args.workers),
            priority=arena.Priority(args.priority),
            timeout_start=args.timeout_start,
            timeout_play=args.timeout_play,
            bin_lib=args.bin_lib,
        )
        jsonl_path = args.jsonl_path
        if args.metadata_path and not jsonl_path:
            jsonl_path = args.metadata_path.with_suffix(".jsonl")

        def load_openings(lines: Iterable[str], rule: RuleKind) -> tuple[list[arena.Opening], int]:
            openings = arena.parse_openings(lines, rule)
            if not openings:
                parser.error("no openings found")
            limit = len(openings) if args.max_openings is None else args.max_openings
            if not 1 <= limit <= len(openings):
                parser.error(f"--max-openings must be between 1 and {len(openings)}")
            return openings, limit

        if args.resume:
            if not args.metadata_path:
                parser.error("--resume requires --metadata-path")

            data = json.loads(args.metadata_path.read_text(encoding="utf-8"))
            if data["mode"] != mode:
                parser.error(f"expected {mode} metadata, found {data['mode']}")

            game = arena.GameSettings.from_json(data["settings"])
            openings, limit = load_openings(data["openings"], game.rule)
            sources = binary_manager.sources_from_json(data["sources"])
            settings = settings_type(**data[mode])
        else:
            if not args.openings_file:
                parser.error("--openings-file is required for a new run")

            game = arena.GameSettings(
                rule=args.rule,
                time_unit=TimeUnit(args.time_unit),
                draw_in=args.draw_in,
                cpus_per_pair=args.cpus_per_pair,
                base=arena.PlayerSettings(
                    protocol=Protocol(args.base_protocol),
                    params=args.base_params,
                    time=tuple(args.base_time),
                    init_commands=tuple(args.base_init_commands),
                    log_regex=args.base_log_regex,
                ),
                target=arena.PlayerSettings(
                    protocol=Protocol(args.target_protocol),
                    params=args.target_params,
                    time=tuple(args.target_time),
                    init_commands=tuple(args.target_init_commands),
                    log_regex=args.target_log_regex,
                ),
            )
            with args.openings_file.open(encoding="utf-8", newline="") as stream:
                sequences = (row[0] for row in csv.reader(stream) if row)
                openings, limit = load_openings(sequences, game.rule)

            sources = binary_manager.prepare_sources(binary_manager.parse_build_options(args))
            settings = from_args(args)

        run = cls(
            mode, uuid.uuid7(), game, workers, sources, openings, limit,
            metadata_path=args.metadata_path, jsonl_path=jsonl_path, resume=args.resume,
            monitor_urls=tuple(args.monitor_urls), monitor_title=args.monitor_title,
        )
        return run, settings

    def save(self, settings: object):
        if self.resume or self.metadata_path is None:
            return

        data = {
            "mode": self.mode,
            "openings": [opening.sequence for opening in self.openings],
            "sources": binary_manager.sources_to_json(self.sources),
            "settings": self.game.to_json(),
            self.mode: settings,
        }

        assert self.jsonl_path is not None
        if self.jsonl_path.exists() and self.jsonl_path.stat().st_size:
            raise FileExistsError(self.jsonl_path)
        with self.metadata_path.open("x", encoding="utf-8") as stream:
            json.dump(data, stream, default=asdict, ensure_ascii=False, allow_nan=False, indent=2)
        self.jsonl_path.touch()

    def results(self) -> Generator[arena.PairResult, None, None]:
        completed = 0
        if self.resume:
            assert self.jsonl_path is not None
            with self.jsonl_path.open(encoding="utf-8") as stream:
                for index, line in enumerate(stream):
                    pair = arena.PairResult.from_json(json.loads(line))
                    if index >= self.max_openings:
                        raise ValueError("--max-openings is smaller than the number of completed pairs")
                    if pair.opening != self.openings[index]:
                        raise ValueError(f"unexpected opening at pair {index + 1}")
                    completed = index + 1
                    yield pair

        remaining = self.openings[completed:self.max_openings]
        if not remaining:
            return

        with WorkerManager(self.workers, self.game, self.sources) as workers:
            for pair in workers.results(remaining):
                if self.jsonl_path:
                    log.jsonl(str(self.jsonl_path), pair.to_json())
                yield pair
