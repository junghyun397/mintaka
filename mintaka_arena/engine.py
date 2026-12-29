from __future__ import annotations

import shlex
import subprocess
import sys
import time
from abc import ABC, abstractmethod
from collections.abc import Iterator
from contextlib import closing, contextmanager, suppress
from dataclasses import dataclass
from datetime import timedelta
from enum import StrEnum, auto
from typing import TYPE_CHECKING

from rusty_renju_c import Pos, RuleKind
from rusty_renju_c.notation import BOARD_WIDTH

if TYPE_CHECKING:
    from .arena import Opening


MICROSECOND = timedelta(microseconds=1)
MILLISECOND = timedelta(milliseconds=1)
PISKVORK_RULES = {RuleKind.FREESTYLE: 0, RuleKind.GOMOKU: 1, RuleKind.RENJU: 4}
PISKVORK_UNLIMITED = 2_147_483_647


def elapsed_since(start_ns: int) -> timedelta:
    return timedelta(microseconds=(time.perf_counter_ns() - start_ns) // 1_000)


class Protocol(StrEnum):
    MINTAKA = auto()
    PISKVORK = auto()


class TimeUnit(StrEnum):
    CLOCK = auto()
    NODES = auto()


@dataclass
class TimeManager:
    time_unit: TimeUnit
    total: int
    increment: int
    turn: int

    @property
    def scale(self) -> int:
        return MILLISECOND // MICROSECOND if self.time_unit == TimeUnit.CLOCK else 1


@dataclass
class EngineConfig:
    path: str
    params: str
    protocol: Protocol
    resource: TimeManager
    init_commands: tuple[str, ...] = ()

    @contextmanager
    def spawn(self, opening: Opening, draw_in: int) -> Iterator[Engine]:
        engine: Engine
        if self.protocol == Protocol.PISKVORK:
            engine = PiskvorkEngine(self, opening)
        else:
            engine = MintakaEngine(self, opening, draw_in)

        with suppress(BrokenPipeError), engine.process, closing(engine):
            yield engine


class EngineError(Exception):
    def __init__(self, engine: Engine, message: str):
        super().__init__(message)
        self.engine = engine


class Engine(ABC):
    line_end = "\n"

    def __init__(self, config: EngineConfig, *args: str):
        self.resource = config.resource
        self.init_commands = config.init_commands
        self.remaining = self.resource.total * self.resource.scale
        self.timeover = False
        self.process = subprocess.Popen(
            [config.path, *shlex.split(config.params), *args],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=sys.stderr,
            text=True,
            errors="replace",
            bufsize=1,
            start_new_session=True,
        )

    @abstractmethod
    def start(self) -> None: ...

    def close(self) -> None:
        self.process.terminate()

    def _send(self, command: str) -> None:
        try:
            self.process.stdin.write(command + self.line_end)
            self.process.stdin.flush()
        except BrokenPipeError as error:
            raise EngineError(self, f"engine exited while sending {command!r}") from error

    def _read(self) -> str:
        line = self.process.stdout.readline()
        if not line:
            raise EngineError(self, f"engine exited: exit={self.process.poll()}")
        return line

    @property
    def time_left(self) -> int:
        return max(1, self.remaining // self.resource.scale)

    @abstractmethod
    def play(self, pos: Pos, own: bool) -> None: ...

    @abstractmethod
    def _search(self) -> tuple[Pos | None, int | None]: ...

    def gen(self) -> tuple[Pos | None, timedelta, int | None]:
        started = time.perf_counter_ns()
        try:
            pos, knodes = self._search()
        finally:
            duration = elapsed_since(started)
            if self.resource.time_unit == TimeUnit.CLOCK:
                if self.resource.turn and duration > self.resource.turn * MILLISECOND:
                    self.timeover = True
                if self.resource.total and duration > self.remaining * MICROSECOND:
                    self.timeover = True

        if self.resource.total:
            used = duration // MICROSECOND if self.resource.time_unit == TimeUnit.CLOCK else knodes
            if used is not None:
                self.remaining = max(0, self.remaining - used)
            self.remaining += self.resource.increment * self.resource.scale

        return pos, duration, knodes


class MintakaEngine(Engine):
    def __init__(self, config: EngineConfig, opening: Opening, draw_in: int):
        resource = config.resource
        super().__init__(
            config,
            "--time-unit", resource.time_unit,
            "--time-total", str(resource.total),
            "--time-increment", str(resource.increment),
            "--time-turn", str(resource.turn),
            "--history", opening.sequence,
            "--draw-in", str(draw_in),
        )

    def start(self) -> None:
        _ = self._command("version")

        for command in self.init_commands:
            self._command(command)

    def _command(self, command: str) -> str | None:
        self._send(command)
        response = self._read().rstrip("\r\n")

        if response == "=":
            return None

        if response.startswith("?"):
            raise EngineError(self, f"command: {command}, error: {response[1:].strip()}")

        if response.startswith("=\x02"):
            chunks = []
            line = response[2:]
            while "\x03" not in line:
                chunks.append(line)
                line = self._read()
            chunks.append(line.split("\x03", 1)[0])
            return "".join(chunks)

        if response.startswith("="):
            return response[2:]

        raise EngineError(self, f"command: {command}, invalid response: {response!r}")

    def _search(self) -> tuple[Pos | None, int]:
        response = self._command("gen")
        if response is None:
            raise EngineError(self, "engine gen failed")

        try:
            result = dict(field.strip().split("=", 1) for field in response.split(","))
            move = result["pos"]
            pos = None if move == "none" else Pos.from_string(move)
            knodes = int(result["knodes"])
        except (KeyError, ValueError, IndexError) as error:
            raise EngineError(self, f"invalid search result: {response}") from error

        return pos, knodes

    def play(self, pos: Pos, own: bool) -> None:
        self._command(f"play {pos}")
        if own and self.resource.total:
            self._command(f"time total {self.time_left}")


class PiskvorkEngine(Engine):
    line_end = "\r\n"

    def __init__(self, config: EngineConfig, opening: Opening):
        self.rule = opening.rule
        self.opening = opening.moves()
        self.last_move: Pos | None = None
        super().__init__(config)

    def _response(self) -> str:
        while True:
            line = self._read().strip()
            if not line:
                continue

            command = line.split(maxsplit=1)[0].upper()
            if command in ("MESSAGE", "DEBUG"):
                continue
            if command in ("ERROR", "UNKNOWN"):
                raise EngineError(self, line)
            return line

    def start(self) -> None:
        self._send(f"START {BOARD_WIDTH}")
        response = self._response()
        if response.upper() != "OK":
            raise EngineError(self, f"START failed: {response}")

        turn = self.resource.turn or self.resource.total or PISKVORK_UNLIMITED
        self._send(f"INFO rule {PISKVORK_RULES[self.rule]}")
        self._send("INFO game_type 2")
        self._send(f"INFO timeout_match {self.resource.total}")
        self._send(f"INFO timeout_turn {turn}")

        for command in self.init_commands:
            self._send(command)

    def close(self) -> None:
        with suppress(EngineError, subprocess.TimeoutExpired):
            self._send("END")
            self.process.wait(timeout=1)
            return
        self.process.kill()

    def play(self, pos: Pos, own: bool) -> None:
        if own:
            return

        if self.opening:
            self.opening.append(pos)
        else:
            self.last_move = pos

    def _search(self) -> tuple[Pos, None]:
        remaining = self.time_left if self.resource.total else PISKVORK_UNLIMITED
        self._send(f"INFO time_left {remaining}")

        if self.opening:
            self._send("BOARD")
            own_parity = len(self.opening) % 2
            for index, pos in enumerate(self.opening):
                owner = 1 if index % 2 == own_parity else 2
                self._send(f"{pos.col},{pos.row},{owner}")
            self._send("DONE")
            self.opening.clear()
        elif self.last_move is not None:
            self._send(f"TURN {self.last_move.col},{self.last_move.row}")
        else:
            self._send("BEGIN")

        response = self._response()
        while self.init_commands and response.upper() == "OK":
            response = self._response()

        try:
            x, y = map(int, response.split(","))
            return Pos.from_cartesian(y, x), None
        except ValueError as error:
            raise EngineError(self, f"invalid search result: {response}") from error
