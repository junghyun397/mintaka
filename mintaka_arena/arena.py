from __future__ import annotations

import argparse
import copy
import os
import random
import re
import secrets
import shlex
import subprocess
import sys
import time
from collections import Counter
from contextlib import ExitStack, suppress
from dataclasses import dataclass
from datetime import timedelta
from enum import Enum
from urllib.parse import parse_qs, urlsplit, urlunsplit

from rusty_renju_c import Board, Color, Pos, RuleKind, log


POS_RE = re.compile(r"[a-o](?:1[0-5]|[1-9])(?!\d)")
MICROSECOND = timedelta(microseconds=1)
MILLISECOND = timedelta(milliseconds=1)


def elapsed_since(start_ns: int) -> timedelta:
    return timedelta(microseconds=(time.perf_counter_ns() - start_ns) // 1_000)


class Player(Enum):
    BASE = "Base"
    TARGET = "Target"

    def flip(self) -> 'Player':
        return Player.TARGET if self == Player.BASE else Player.BASE

    def __str__(self) -> str:
        return self.name.lower()


class TimeUnit(Enum):
    CLOCK = "Clock"
    NODES = "Nodes"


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
    "rule", "base_params", "target_params", "time_unit", "base_time", "target_time",
    "draw_in", "affinity",
)


class Config:
    def __init__(self, args):
        self.args = args

        self.path_params_resource: PathParamsResource = {
            player: (path, params, TimeManager(
                time_unit=TimeUnit(args.time_unit),
                total_remaining=total or None,
                increment=increment,
                turn=turn or None,
            ))

            for player, path, params, (total, increment, turn) in (
                (Player.BASE, args.base_path, args.base_params, args.base_time),
                (Player.TARGET, args.target_path, args.target_params, args.target_time),
            )
        }


@dataclass
class Opening:
    initial_color: Color
    sequence: str
    rule: RuleKind

    def moves(self) -> list[Pos]:
        return [Pos.from_string(move) for move in POS_RE.findall(self.sequence)]

    def to_json(self):
        return {"initial_color": self.initial_color.name, "sequence": self.sequence, "rule": self.rule.name}

    @classmethod
    def from_json(cls, data) -> Opening:
        return cls(Color[data["initial_color"]], data["sequence"], RuleKind[data["rule"]])


@dataclass
class TimeManager:
    time_unit: TimeUnit
    total_remaining: int | None
    increment: int
    turn: int | None

    def consume(self, amount: int):
        if self.total_remaining is not None:
            self.total_remaining = max(0, self.total_remaining - amount)


@dataclass
class GameSnapshot:
    winner: tuple[Player, Color] | None
    total_duration: timedelta
    turn_duration: list[timedelta]
    history: str

    def to_json(self):
        return {
            "winner": [part.name for part in self.winner] if self.winner else None,
            "total_duration": self.total_duration // MICROSECOND,
            "turn_duration": [duration // MICROSECOND for duration in self.turn_duration],
            "history": self.history,
        }

    @classmethod
    def from_json(cls, data) -> GameSnapshot:
        winner = data["winner"]
        return cls(
            winner=(Player[winner[0]], Color[winner[1]]) if winner is not None else None,
            total_duration=timedelta(microseconds=data["total_duration"]),
            turn_duration=[timedelta(microseconds=duration) for duration in data["turn_duration"]],
            history=data["history"],
        )


Snapshots = dict[Player, GameSnapshot]


PathParamsResource = dict[Player, tuple[str, str, TimeManager]]


@dataclass
class PairResult:
    opening: Opening
    snapshots: Snapshots

    def to_json(self):
        return {
            "opening": self.opening.to_json(),
            "snapshots": {player.name: snapshot.to_json() for player, snapshot in self.snapshots.items()},
        }

    @classmethod
    def from_json(cls, data) -> PairResult:
        snapshots = {Player[player]: GameSnapshot.from_json(snapshot) for player, snapshot in data["snapshots"].items()}
        return cls(Opening.from_json(data["opening"]), snapshots)


WDL = tuple[int, int, int]


def combine_wdl(black: WDL, white: WDL) -> WDL:
    bw, bd, bl = black
    ww, wd, wl = white
    return bw + ww, bd + wd, bl + wl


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
        initial_color = pair.opening.initial_color
        bucket = 0

        for first_player, snapshot in pair.snapshots.items():
            target_color = initial_color if first_player == Player.TARGET else initial_color.flip()
            winner = snapshot.winner[0] if snapshot.winner is not None else None
            self.games[target_color, winner] += 1

            if winner == Player.TARGET:
                bucket += 2
            elif winner is None:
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
        wdl = combine_wdl(bwdl, wwdl)

        return {
            "pen": self.pentanomial.copy(),
            "wdl": "-".join(map(str, wdl)),
            "bwdl": "-".join(map(str, bwdl)),
            "wwdl": "-".join(map(str, wwdl)),
        }


class EngineError(Exception):
    def __init__(self, process, message):
        super().__init__(message)
        self.process = process


@dataclass
class Engine:
    process: subprocess.Popen
    resource: TimeManager

    def _command(self, command: str) -> str | None:
        return command_process(self.process, command)

    def gen(self) -> tuple[str, timedelta]:
        started = time.perf_counter_ns()
        response = self._command("gen")
        duration = elapsed_since(started)

        if response is None:
            raise EngineError(self.process, "engine gen failed")

        try:
            result = dict(field.strip().split("=", 1) for field in response.split(","))

            move = result["pos"]

            if self.resource.time_unit == TimeUnit.CLOCK:
                self.resource.consume(duration // MILLISECOND)
            elif self.resource.total_remaining is not None:
                self.resource.consume(int(result["nodes"].removesuffix("K")))
        except (KeyError, ValueError) as error:
            raise EngineError(self.process, f"invalid search result: {response}") from error

        return move, duration

    def play(self, move: str) -> None:
        self._command(f"play {move}")

    def apply_increment(self):
        if self.resource.total_remaining is not None:
            self.resource.total_remaining += self.resource.increment
            remaining = max(1, self.resource.total_remaining)
            self._command(f"time total {remaining}")


def spawn_process(path, params, resource: TimeManager, opening: Opening, draw_in: int) -> subprocess.Popen:
    resource_param = [
        "--time-unit", resource.time_unit.value,
        "--time-total", str(resource.total_remaining or 0),
        "--time-increment", str(resource.increment),
        "--time-turn", str(resource.turn or 0),
    ]

    return subprocess.Popen(
        [path]
            + shlex.split(params)
            + resource_param
            + ["--history", opening.sequence, "--draw-in", str(draw_in)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=sys.stderr,
        text=True,
        bufsize=1,
        start_new_session=True,
    )


def command_process(process, command: str) -> str | None:
    def engine_exited(context):
        return EngineError(process, f"engine exited {context}: exit={process.poll()}")

    try:
        process.stdin.write(f"{command}\n")
        process.stdin.flush()
    except BrokenPipeError as error:
        raise engine_exited(f"while sending {command!r}") from error

    response = process.stdout.readline()
    if not response:
        raise engine_exited(f"while handling {command!r}")
    response = response.rstrip("\r\n")

    if response == "=":
        return None

    if response.startswith("?"):
        raise EngineError(process, f"command: {command}, error: {response[1:].strip()}")

    if response.startswith("=\x02"):
        chunks = []
        line = response[2:]
        while "\x03" not in line:
            chunks.append(line)
            line = process.stdout.readline()
            if not line:
                raise engine_exited("while reading a response")
        chunks.append(line.split("\x03", 1)[0])
        return "".join(chunks)

    if response.startswith("="):
        return response[2:]

    raise EngineError(process, f"command: {command}, invalid response: {response!r}")


def play_game(
        path_params_resource: PathParamsResource,
        draw_in: int, opening: Opening, first_player: Player
) -> GameSnapshot:
    board = Board.from_history(opening.moves(), opening.rule)
    history = opening.sequence

    colors = {first_player: board.player_color, first_player.flip(): board.player_color.flip()}
    players = {color: player for player, color in colors.items()}

    game_timer = time.perf_counter_ns()
    turn_duration = []
    winner = None

    with ExitStack() as stack:
        stack.enter_context(suppress(BrokenPipeError))
        engines: dict[Player, Engine] = {}

        for player, (path, params, resource) in path_params_resource.items():
            process = stack.enter_context(spawn_process(path, params, resource, opening, draw_in))
            stack.callback(process.terminate)

            engines[player] = Engine(process, copy.copy(resource))

        try:
            for moves in range(len(opening.moves()) + 1, draw_in + 1):
                player = players[board.player_color]
                engine = engines[player]
                move, duration = engine.gen()
                if move == "none":
                    winner = (player.flip(), colors[player.flip()])
                    break

                pos = Pos.from_string(move)
                if not board.is_legal_move(pos):
                    raise EngineError(engine.process, f"illegal move: {move}")

                board = board.set(pos)
                history += move
                turn_duration.append(duration)

                if (color := board.winner) is not None:
                    winner = (players[color], color)
                    break

                if board.is_full() or moves == draw_in:
                    break

                engine.play(move)
                engines[player.flip()].play(move)

                engine.apply_increment()
        except EngineError as error:
            loser = next(side for side, engine in engines.items() if engine.process is error.process)
            winner = (loser.flip(), colors[loser.flip()])
            log.error("Arena engine failed", {"player": loser, "history": history, "error": error})

        log.debug("Game State", {"board": board})
        log.debug("Game History", {"history": history})
        log.debug("Game Finished", {"base": colors[Player.BASE], "target": colors[Player.TARGET], "win": winner})

    return GameSnapshot(
        winner=winner,
        total_duration=elapsed_since(game_timer),
        turn_duration=turn_duration,
        history=history,
    )


def play_pair(config: Config, opening: Opening, cpus: list[int] | None) -> PairResult:
    with ExitStack() as stack:
        if cpus:
            stack.callback(os.sched_setaffinity, 0, os.sched_getaffinity(0))
            os.sched_setaffinity(0, cpus)

        snapshots: Snapshots = {
            first_player: play_game(
                config.path_params_resource,
                config.args.draw_in, opening, first_player
            )
            for first_player in Player
        }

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
        parser.add_argument(f"--{player}-params", type=str, default="")
        parser.add_argument(f"--{player}-time", type=int, nargs=3, default=default_time, metavar=("TOTAL", "INCREMENT", "TURN"), help="in ms")

    parser.add_argument("--openings-file", type=str, required=True)
    parser.add_argument("--max-openings", type=int, default=100)
    parser.add_argument("--shuffle_openings", type=bool, default=False)
    parser.add_argument("--rotate_openings", type=bool, default=False)
    parser.add_argument("--affinity", type=int, help="affinity per each player")
    parser.add_argument("--jsonl-path", help="append each opening and both game snapshots to this JSONL file")

    parser.add_argument("--time-unit", type=str, choices=[unit.value for unit in TimeUnit], default=TimeUnit.CLOCK.value)

    parser.add_argument("--draw-in", type=int, default=201)

    parser.add_argument("--log-level", choices=["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"], default="INFO")

    return parser


def load_openings(config: Config) -> list[Opening]:
    with open(config.args.openings_file, "r") as openings_file:
        openings = [
            Opening(Color.BLACK if len(moves) % 2 == 0 else Color.WHITE, "".join(moves), RuleKind.RENJU)
            for line in openings_file
            if (moves := POS_RE.findall(line.lower()))
        ]

    if not openings:
        raise Exception()

    if len(openings) < config.args.max_openings:
        repeats = config.args.max_openings // len(openings)
        remainder = config.args.max_openings % len(openings)
        openings = openings * repeats + openings[:remainder]

    if config.args.shuffle_openings:
        rng = random.Random(config.args.seed)
        rng.shuffle(openings)

    return openings
