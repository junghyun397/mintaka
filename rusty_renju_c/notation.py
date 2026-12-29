from __future__ import annotations

from enum import Enum


BOARD_WIDTH = 15
BOARD_SIZE = BOARD_WIDTH ** 2


class Pos:
    def __init__(self, index: int):
        if not 0 <= index < BOARD_SIZE:
            raise ValueError()
        self.__index = index

    @classmethod
    def from_index(cls, index: int) -> Pos:
        return cls(index)

    @classmethod
    def from_string(cls, move: str) -> Pos:
        return cls.from_cartesian(int(move[1:]) - 1, ord(move[0]) - ord("a"))

    @classmethod
    def from_cartesian(cls, row: int, col: int) -> Pos:
        if not 0 <= row < BOARD_WIDTH or not 0 <= col < BOARD_WIDTH:
            raise ValueError()
        return cls(row * BOARD_WIDTH + col)

    @property
    def index(self) -> int:
        return self.__index

    @property
    def row(self) -> int:
        return self.__index // BOARD_WIDTH

    @property
    def col(self) -> int:
        return self.__index % BOARD_WIDTH

    def __eq__(self, other):
        return isinstance(other, Pos) and self.__index == other.__index

    def __hash__(self):
        return hash(self.__index)

    def __str__(self) -> str:
        return f"{chr(ord('a') + self.col)}{self.row + 1}"

    def __repr__(self):
        return f"Pos({self.__index})"


class Color(Enum):
    BLACK = 0
    WHITE = 1

    def flip(self) -> Color:
        return Color.WHITE if self == Color.BLACK else Color.BLACK

    def __str__(self) -> str:
        return self.name.lower()


class RuleKind(Enum):
    RENJU = 0
    GOMOKU = 1
    FREESTYLE = 2

    @classmethod
    def parse(cls, value: str) -> RuleKind:
        try:
            return cls[value.upper()]
        except KeyError:
            raise ValueError(value) from None

    def __str__(self) -> str:
        return self.name.lower()


class ForbiddenKind(Enum):
    DOUBLE_THREE = 1
    DOUBLE_FOUR = 2
    OVERLINE = 3
