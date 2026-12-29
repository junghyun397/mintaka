from __future__ import annotations

import argparse
import os
import random
import re
import secrets
import time
from collections import Counter
from contextlib import ExitStack
from dataclasses import dataclass
from datetime import timedelta
from enum import Enum
from urllib.parse import parse_qs, urlsplit, urlunsplit

from rusty_renju_c import Board, Color, Pos, RuleKind, log

from .engine import MICROSECOND, EngineConfig, EngineError, Protocol, TimeManager, TimeUnit, elapsed_since

POS_RE = re.compile(r"[a-o](?:1[0-5]|[1-9])(?!\d)")


class Player(Enum):
    BASE = "Base"
    TARGET = "Target"

    def flip(self) -> Player:
        return Player.TARGET if self == Player.BASE else Player.BASE

    def __str__(self) -> str:
        return self.name.lower()


class Priority(Enum):
    HIGH = 4
    NORMAL = 2
    LOW = 1

    def __str__(self) -> str:
        return self.name.lower()

    @classmethod
    def parse(cls, value: str) -> Priority:
        try:
            return cls[value.upper()]
        except KeyError:
            raise ValueError(value) from None


GAME_SETTINGS = (
    "rule", "time_unit", "draw_in", "affinity",
    "base_protocol", "base_params", "base_time",
    "target_protocol", "target_params", "target_time",
)


class Config:
    def __init__(self, args):
        self.args = args
        self.engines: dict[Player, EngineConfig] = {}
        time_unit = TimeUnit(args.time_unit)

        for player in Player:
            self.engines[player] = EngineConfig(
                path=getattr(args, f"{player}_path"),
                params=getattr(args, f"{player}_params"),
                protocol=Protocol(getattr(args, f"{player}_protocol")),
                resource=TimeManager(time_unit, *getattr(args, f"{player}_time")),
            )

    @classmethod
    def parse(cls, parser: argparse.ArgumentParser) -> Config:
        try:
            return cls(parser.parse_args())
        except ValueError as error:
            parser.error(str(error))


@dataclass
class Opening:
    opener_color: Color
    sequence: str
    rule: RuleKind

    def moves(self) -> list[Pos]:
        return [Pos.from_string(move) for move in POS_RE.findall(self.sequence)]

    def to_json(self):
        return {"opener_color": self.opener_color.name, "sequence": self.sequence, "rule": self.rule.name}

    @classmethod
    def from_json(cls, data) -> Opening:
        return cls(Color[data["opener_color"]], data["sequence"], RuleKind[data["rule"]])


@dataclass
class GameSnapshot:
    opener: Player
    winner: Player | None
    total_duration: timedelta
    turn_duration: list[timedelta]
    turn_knodes: list[int | None]
    history: str

    def to_json(self):
        return {
            "opener": self.opener.name,
            "winner": self.winner.name if self.winner is not None else None,
            "total_duration": self.total_duration // MICROSECOND,
            "turn_duration": [duration // MICROSECOND for duration in self.turn_duration],
            "turn_knodes": self.turn_knodes,
            "history": self.history,
        }

    @classmethod
    def from_json(cls, data) -> GameSnapshot:
        return cls(
            opener=Player[data["opener"]],
            winner=Player[data["winner"]] if data["winner"] is not None else None,
            total_duration=timedelta(microseconds=data["total_duration"]),
            turn_duration=[timedelta(microseconds=duration) for duration in data["turn_duration"]],
            turn_knodes=data["turn_knodes"],
            history=data["history"],
        )


@dataclass
class PairResult:
    opening: Opening
    snapshots: tuple[GameSnapshot, GameSnapshot]

    def to_json(self):
        return {
            "opening": self.opening.to_json(),
            "snapshots": [snapshot.to_json() for snapshot in self.snapshots],
        }

    @classmethod
    def from_json(cls, data) -> PairResult:
        first, second = map(GameSnapshot.from_json, data["snapshots"])
        return cls(Opening.from_json(data["opening"]), (first, second))


WDL = tuple[int, int, int]


class GameResults:
    def __init__(self):
        self.games: Counter[tuple[Color, Player | None]] = Counter()
        self.pentanomial = [0, 0, 0, 0, 0]

    @property
    def pair_count(self) -> int:
        return sum(self.pentanomial)

    @property
    def score(self) -> float:
        count = self.pair_count
        if count == 0:
            return 0.5

        points = sum(bucket * frequency for bucket, frequency in enumerate(self.pentanomial))
        return points / (4 * count)

    def add_pair(self, pair: PairResult) -> float:
        opener_color = pair.opening.opener_color
        bucket = 0

        for snapshot in pair.snapshots:
            target_color = opener_color if snapshot.opener == Player.TARGET else opener_color.flip()
            self.games[target_color, snapshot.winner] += 1

            if snapshot.winner == Player.TARGET:
                bucket += 2
            elif snapshot.winner is None:
                bucket += 1

        self.pentanomial[bucket] += 1
        return bucket / 2

    def color_wdl(self, target_color: Color) -> WDL:
        return (
            self.games[target_color, Player.TARGET],
            self.games[target_color, None],
            self.games[target_color, Player.BASE],
        )

    def progress_stats(self) -> dict:
        bwdl = self.color_wdl(Color.BLACK)
        wwdl = self.color_wdl(Color.WHITE)
        wdl = tuple(black + white for black, white in zip(bwdl, wwdl))

        return {
            "pen": self.pentanomial.copy(),
            "wdl": "-".join(map(str, wdl)),
            "bwdl": "-".join(map(str, bwdl)),
            "wwdl": "-".join(map(str, wwdl)),
        }


def play_game(config: Config, opening: Opening, opener: Player) -> GameSnapshot:
    draw_in = config.args.draw_in
    moves = opening.moves()
    board = Board.from_history(moves, opening.rule)
    history = opening.sequence

    colors = {opener: board.player_color, opener.flip(): board.player_color.flip()}
    players = {color: player for player, color in colors.items()}

    game_timer = time.perf_counter_ns()
    turn_duration = []
    turn_knodes: list[int | None] = []
    winner = None

    with ExitStack() as stack:
        engines = {
            player: stack.enter_context(settings.spawn(opening, draw_in))
            for player, settings in config.engines.items()
        }

        try:
            for engine in engines.values():
                engine.start()

            for ply in range(len(moves) + 1, draw_in + 1):
                player = players[board.player_color]
                engine = engines[player]
                pos, duration, knodes = engine.gen()
                if pos is None:
                    winner = player.flip()
                    break

                move = str(pos)
                if not board.is_legal_move(pos):
                    raise EngineError(engine, f"illegal move: {move}")

                board = board.set(pos)
                history += move
                turn_duration.append(duration)
                turn_knodes.append(knodes)

                if (color := board.winner) is not None:
                    winner = players[color]
                    break

                if board.is_full() or ply == draw_in:
                    break

                engine.play(pos, own=True)
                engines[player.flip()].play(pos, own=False)
        except EngineError as error:
            loser = next(side for side, engine in engines.items() if engine is error.engine)
            winner = loser.flip()
            log.error("Arena engine failed", {"player": loser, "history": history, "error": error})

        log.debug("Game State", {"board": board})
        log.debug("Game History", {"history": history})
        log.debug("Game Finished", {"base": colors[Player.BASE], "target": colors[Player.TARGET], "win": winner})

    return GameSnapshot(
        opener=opener,
        winner=winner,
        total_duration=elapsed_since(game_timer),
        turn_duration=turn_duration,
        turn_knodes=turn_knodes,
        history=history,
    )


def play_pair(config: Config, opening: Opening, cpus: list[int] | None) -> PairResult:
    with ExitStack() as stack:
        if cpus:
            stack.callback(os.sched_setaffinity, 0, os.sched_getaffinity(0))
            os.sched_setaffinity(0, cpus)

        snapshots = (
            play_game(config, opening, Player.BASE),
            play_game(config, opening, Player.TARGET),
        )

        return PairResult(opening, snapshots)


@dataclass
class WorkerOptions:
    address: str
    count: int


def parse_worker(value: str) -> WorkerOptions:
    from . import worker_manager

    if value == "local" or value.startswith("local="):
        count = int(value.split("=", 1)[1]) if "=" in value else os.cpu_count() or 1
        return WorkerOptions("local", count)

    url = urlsplit(value)
    query = parse_qs(url.query)
    address = urlunsplit((url.scheme, url.netloc, "", "", ""))
    count = int(query["workers"][0]) if "workers" in query else worker_manager.request_json(address, "/status", timeout=3)
    return WorkerOptions(address, count)


def new_parser(default_time: list[int]) -> argparse.ArgumentParser:
    from . import binary_manager

    parser = argparse.ArgumentParser()
    binary_manager.add_build_arguments(parser)

    parser.add_argument("--seed", type=int, default=secrets.randbits(42))

    parser.add_argument("--workers", type=parse_worker, nargs="+", default=[WorkerOptions("local", 2)],
                        metavar="URL", help="http(s)://HOST:PORT?workers=N or local=N (default: local=2)")
    parser.add_argument("--priority", type=Priority.parse, choices=list(Priority), default=Priority.NORMAL,
                        help="remote scheduling priority (default: normal)")
    parser.add_argument("--timeout-start", type=float, help="engine preparation timeout in seconds")
    parser.add_argument("--timeout-play", type=float, help="pair timeout in seconds, excluding queue time")

    for player in Player:
        parser.add_argument(f"--{player}-protocol", type=Protocol.parse, choices=list(Protocol),
                            default=Protocol.MINTAKA, help=f"defaults to mintaka, piskvork requires --{player}-path")
        parser.add_argument(f"--{player}-params", type=str, default="")
        parser.add_argument(f"--{player}-time", type=int, nargs=3, default=default_time,
                            metavar=("TOTAL", "INCREMENT", "TURN"), help="in ms or thousands of nodes")

    parser.add_argument("--openings-file", type=str, required=True)
    parser.add_argument("--max-openings", type=int, default=100)
    parser.add_argument("--shuffle_openings", type=bool, default=False)
    parser.add_argument("--rotate_openings", type=bool, default=False)
    parser.add_argument("--affinity", type=int, help="affinity per each player")
    parser.add_argument("--jsonl-path", type=str)

    parser.add_argument("--time-unit", choices=[unit.value for unit in TimeUnit], default=TimeUnit.CLOCK.value)

    parser.add_argument("--draw-in", type=int, default=201)

    parser.add_argument("--log-level", choices=["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"], default="INFO")

    return parser


def load_openings(config: Config) -> list[Opening]:
    rule = RuleKind[config.args.rule.upper()]
    with open(config.args.openings_file, "r") as openings_file:
        openings = [
            Opening(Color.BLACK if len(moves) % 2 == 0 else Color.WHITE, "".join(moves), rule)
            for line in openings_file
            if (moves := POS_RE.findall(line.lower()))
        ]

    if not openings:
        raise ValueError()

    if len(openings) < config.args.max_openings:
        repeats = config.args.max_openings // len(openings)
        remainder = config.args.max_openings % len(openings)
        openings = openings * repeats + openings[:remainder]

    if config.args.shuffle_openings:
        rng = random.Random(config.args.seed)
        rng.shuffle(openings)

    return openings
