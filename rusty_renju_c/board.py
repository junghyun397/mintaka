from __future__ import annotations

import ctypes as ct
from typing import Sequence

from ._ffi import BoardDescribe, RustyRenjuLib, _Description
from .notation import BOARD_SIZE, Color, ForbiddenKind, Pos, RuleKind


class Board:
    def __init__(self, lib: RustyRenjuLib | None = None, rule: RuleKind = RuleKind.RENJU):
        self._lib = lib or RustyRenjuLib()
        self.rule = rule
        self._storage = self._lib._allocate()
        self._description = None
        self._lib._empty(rule.value, self._storage)

    @property
    def _ptr(self):
        if self._storage is None:
            raise RuntimeError("board not found")
        return self._storage

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc_val, exc_tb):
        self.close()

    def close(self):
        self._storage = None
        self._description = None

    @classmethod
    def empty(cls, rule=RuleKind.RENJU, lib=None) -> Board:
        return cls(lib, rule)

    @classmethod
    def from_history(cls, history: Sequence[Pos | None], rule: RuleKind, lib=None) -> Board:
        board = cls(lib, rule)

        moves = [board._lib.no_pos if pos is None else pos.index for pos in history]

        if not board._lib._history(rule.value, (ct.c_uint32 * len(moves))(*moves), len(moves), board._ptr):
            raise ValueError("invalid board history")

        return board

    @classmethod
    def from_string(cls, source: str, rule=RuleKind.RENJU, lib=None) -> Board:
        board = cls(lib, rule)

        if not board._lib._parse(rule.value, source.encode(), board._ptr):
            raise ValueError("invalid board string")

        return board

    def __str__(self):
        size = self._lib._render(self._ptr, None, 0)
        output = ct.create_string_buffer(size)
        self._lib._render(self._ptr, output, size)
        return output.value.decode()

    def describe(self) -> BoardDescribe:
        if self._description is None:
            result = _Description()
            self._lib._describe(self._ptr, ct.byref(result))
            self._description = result.decode(self._lib.no_pos)
        return self._description

    def patterns(self) -> dict[Color, tuple[int, ...]]:
        result = self._lib._patterns_type()
        self._lib._patterns(self._ptr, ct.byref(result))
        return {color: tuple(result[color.value][:BOARD_SIZE]) for color in Color}

    @property
    def player_color(self) -> Color:
        return self.describe().player_color

    @property
    def winner(self) -> Color | None:
        return self.describe().winner

    def is_full(self) -> bool:
        return all(isinstance(item, Color) for item in self.describe().field)

    def is_legal_move(self, pos: Pos) -> bool:
        item = self.describe().field[pos.index]
        return item is None or (self.player_color == Color.WHITE and isinstance(item, ForbiddenKind))

    def _move(self, update, pos: Pos | None) -> Board:
        index = self._lib.no_pos if pos is None else pos.index
        result = Board(self._lib, self.rule)
        update(self._ptr, index, result._ptr)
        return result

    def set(self, pos: Pos | None) -> Board:
        return self._move(self._lib._set, pos)

    def unset(self, pos: Pos | None) -> Board:
        return self._move(self._lib._unset, pos)
