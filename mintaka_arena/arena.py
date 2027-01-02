from __future__ import annotations

import math
import os
import re
import time
from collections import Counter
from collections.abc import Iterable
from contextlib import ExitStack
from dataclasses import asdict, dataclass
from datetime import timedelta
from enum import StrEnum, auto

from rusty_renju_c import Board, Color, ForbiddenKind, Pos, RuleKind, log

from .engine import MICROSECOND, EngineConfig, EngineError, Protocol, TimeManager, TimeUnit, elapsed_since

POS_RE = re.compile(r"[a-o](?:1[0-5]|[1-9])(?!\d)")


class Player(StrEnum):
    BASE = auto()
    TARGET = auto()

    def flip(self) -> Player:
        return Player.TARGET if self == Player.BASE else Player.BASE


class Priority(StrEnum):
    HIGH = auto()
    NORMAL = auto()
    LOW = auto()


@dataclass
class PlayerSettings:
    protocol: Protocol
    params: str
    time: tuple[int, int, int]
    init_commands: tuple[str, ...] = ()
    log_regex: str | None = None

    @classmethod
    def from_json(cls, data) -> PlayerSettings:
        return cls(
            protocol=Protocol(data["protocol"]),
            params=data["params"],
            time=tuple(data["time"]),
            init_commands=tuple(data.get("init_commands", ())),
            log_regex=data["log_regex"],
        )

    def engine(self, path: str, unit: TimeUnit) -> EngineConfig:
        return EngineConfig(
            path=path,
            params=self.params,
            protocol=self.protocol,
            resource=TimeManager(unit, *self.time),
            init_commands=self.init_commands,
            log_regex=re.compile(self.log_regex) if self.log_regex else None,
        )


@dataclass
class GameSettings:
    rule: RuleKind
    time_unit: TimeUnit
    draw_in: int
    cpus_per_pair: int | None
    base: PlayerSettings
    target: PlayerSettings

    def to_json(self):
        return asdict(self) | {"rule": self.rule.name}

    @classmethod
    def from_json(cls, data) -> GameSettings:
        return cls(
            rule=RuleKind.parse(data["rule"]),
            time_unit=TimeUnit(data["time_unit"]),
            draw_in=data["draw_in"],
            cpus_per_pair=data["cpus_per_pair"],
            base=PlayerSettings.from_json(data["base"]),
            target=PlayerSettings.from_json(data["target"]),
        )


class GameConfig:
    def __init__(self, game: GameSettings, base_path: str, target_path: str):
        self.game = game
        self.engines = {
            Player.BASE: game.base.engine(base_path, game.time_unit),
            Player.TARGET: game.target.engine(target_path, game.time_unit),
        }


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
        return cls(Color[data["opener_color"]], data["sequence"], RuleKind.parse(data["rule"]))


class Termination(StrEnum):
    FIVE_IN_A_ROW = auto()
    FORBIDDEN_MOVE = auto()
    BOARD_FULL = auto()
    DRAW_AT = auto()
    ENGINE_ERROR = auto()


type TerminationRecord = tuple[Termination] | tuple[Termination, str]


@dataclass
class GameSnapshot:
    opener: Player
    winner: Player | None
    termination: TerminationRecord
    total_duration: timedelta
    turn_duration: list[timedelta]
    turn_knodes: list[int | None]
    turn_scores: list[int | None]
    turn_depths: list[int | None]
    turn_seldepths: list[int | None]
    timeover: bool
    history: str

    def to_json(self):
        return {
            "opener": self.opener,
            "winner": self.winner,
            "termination": self.termination,
            "total_duration": self.total_duration // MICROSECOND,
            "turn_duration": [duration // MICROSECOND for duration in self.turn_duration],
            "turn_knodes": self.turn_knodes,
            "turn_scores": self.turn_scores,
            "turn_depths": self.turn_depths,
            "turn_seldepths": self.turn_seldepths,
            "timeover": self.timeover,
            "history": self.history,
        }

    @classmethod
    def from_json(cls, data) -> GameSnapshot:
        reason, *detail = data["termination"]
        termination = Termination(reason)
        return cls(
            opener=Player(data["opener"]),
            winner=Player(data["winner"]) if data["winner"] is not None else None,
            termination=(termination, detail[0]) if detail else (termination,),
            total_duration=timedelta(microseconds=data["total_duration"]),
            turn_duration=[timedelta(microseconds=duration) for duration in data["turn_duration"]],
            turn_knodes=data["turn_knodes"],
            turn_scores=data["turn_scores"],
            turn_depths=data["turn_depths"],
            turn_seldepths=data["turn_seldepths"],
            timeover=data.get("timeover", False),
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


def calculate_elo(score: float) -> float:
    if score == 0.0:
        return -math.inf
    if score == 1.0:
        return math.inf
    return 400.0 * math.log10(score / (1.0 - score))


def calculate_elo_ci95(score: float, squared_errors: float, count: int) -> tuple[float, float]:
    if count == 0:
        return -math.inf, math.inf

    variance = max(squared_errors, 1.0)
    loglog = math.log(math.log(2.0 * variance))
    radius = (1.7 * math.sqrt(variance * (loglog + 3.8)) + 3.4 * loglog + 13.0) / count
    return calculate_elo(max(0.0, score - radius)), calculate_elo(min(1.0, score + radius))


WDL = tuple[int, int, int]


class GameResults:
    def __init__(self):
        self.games: Counter[tuple[Color, Player | None]] = Counter()
        self.pentanomial = [0, 0, 0, 0, 0]
        self.squared_errors = 0.0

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

        self.squared_errors += (bucket / 4.0 - self.score) ** 2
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

        count = self.pair_count
        score = self.score
        lower, upper = calculate_elo_ci95(score, self.squared_errors, count)

        return {
            "pairs": count,
            "score": score,
            "pen": self.pentanomial.copy(),
            "wdl": wdl,
            "bwdl": bwdl,
            "wwdl": wwdl,
            "elo": calculate_elo(score),
            "ci95": (lower, upper),
            "ci95-hw": (upper - lower) / 2.0,
        }


def forbidden_move(pos: Pos, kind: ForbiddenKind) -> TerminationRecord:
    return Termination.FORBIDDEN_MOVE, f"{pos}: {kind.name.lower()}"


def board_termination(board: Board, ply: int, draw_in: int) -> tuple[Color | None, TerminationRecord] | None:
    state = board.describe()
    if state.winner is not None:
        return state.winner, (Termination.FIVE_IN_A_ROW,)
    if board.is_full():
        return None, (Termination.BOARD_FULL,)
    if ply >= draw_in:
        return None, (Termination.DRAW_AT,)

    if board.rule != RuleKind.RENJU or state.player_color != Color.BLACK or state.five_pos[Color.BLACK]:
        return None

    for pos in state.five_pos[Color.WHITE]:
        kind = state.field[pos.index]
        if isinstance(kind, ForbiddenKind):
            return Color.WHITE, forbidden_move(pos, kind)
    return None


def play_game(config: GameConfig, opening: Opening, opener: Player) -> GameSnapshot:
    draw_in = config.game.draw_in
    moves = opening.moves()
    board = Board.from_history(moves, opening.rule)
    history = opening.sequence

    colors = {opener: board.player_color, opener.flip(): board.player_color.flip()}
    players = {color: player for player, color in colors.items()}

    game_timer = time.perf_counter_ns()
    turn_duration = []
    turn_knodes: list[int | None] = []
    turn_scores: list[int | None] = []
    turn_depths: list[int | None] = []
    turn_seldepths: list[int | None] = []
    winner = None
    termination: TerminationRecord = (Termination.DRAW_AT,)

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
                result, duration = engine.gen()
                pos = result.pos
                if pos is None:
                    raise EngineError(engine, "no move returned")

                if not board.is_legal_move(pos):
                    item = board.describe().field[pos.index]
                    if isinstance(item, ForbiddenKind):
                        winner = player.flip()
                        termination = forbidden_move(pos, item)
                        break
                    raise EngineError(engine, f"illegal move: {pos}")

                board = board.set(pos)
                history += str(pos)
                turn_duration.append(duration)
                turn_knodes.append(result.knodes)
                turn_scores.append(result.score)
                turn_depths.append(result.depth)
                turn_seldepths.append(result.seldepth)

                if outcome := board_termination(board, ply, draw_in):
                    color, termination = outcome
                    winner = players[color] if color is not None else None
                    break

                engine.play(pos, own=True)
                engines[player.flip()].play(pos, own=False)
        except EngineError as error:
            loser = next(side for side, engine in engines.items() if engine is error.engine)
            winner = loser.flip()
            termination = (Termination.ENGINE_ERROR, str(error))
            log.error("Arena engine failed", {"player": loser, "history": history, "error": error})

        log.debug("Game State", {"board": board})
        log.debug("Game History", {"history": history})
        log.debug("Game Finished", {
            "base": colors[Player.BASE], "target": colors[Player.TARGET],
            "win": winner, "termination": termination,
        })

    return GameSnapshot(
        opener=opener,
        winner=winner,
        termination=termination,
        total_duration=elapsed_since(game_timer),
        turn_duration=turn_duration,
        turn_knodes=turn_knodes,
        turn_scores=turn_scores,
        turn_depths=turn_depths,
        turn_seldepths=turn_seldepths,
        timeover=any(engine.timeover for engine in engines.values()),
        history=history,
    )


def play_pair(config: GameConfig, opening: Opening, cpus: list[int] | None) -> PairResult:
    with ExitStack() as stack:
        if cpus:
            stack.callback(os.sched_setaffinity, 0, os.sched_getaffinity(0))
            os.sched_setaffinity(0, cpus)

        snapshots = (
            play_game(config, opening, Player.BASE),
            play_game(config, opening, Player.TARGET),
        )

        return PairResult(opening, snapshots)


def parse_openings(lines: Iterable[str], rule: RuleKind) -> list[Opening]:
    return [
        Opening(Color.BLACK if len(moves) % 2 == 0 else Color.WHITE, "".join(moves), rule)
        for line in lines
        if (moves := POS_RE.findall(line.lower()))
    ]
