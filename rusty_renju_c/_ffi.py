import ctypes as ct
import os
import sys
from pathlib import Path
from typing import NamedTuple

from .notation import BOARD_SIZE, Color, ForbiddenKind, Pos


def release_library_path(crate: str) -> Path:
    filename = {
        "darwin": f"lib{crate}.dylib",
        "win32": f"{crate}.dll",
    }.get(sys.platform, f"lib{crate}.so")
    return Path(__file__).resolve().parents[1] / "target/release" / filename


_release = release_library_path("rusty_renju_c")
_bundled = Path(__file__).resolve().with_name(_release.name)
DEFAULT_LIBRARY = Path(os.environ.get("RUSTY_RENJU_LIB", _bundled if _bundled.is_file() else _release))


class BoardDescribe(NamedTuple):
    hash_key: int
    player_color: Color
    bitfield: dict[Color, tuple[int, ...]]
    five_pos: dict[Color, tuple[Pos, ...]]
    field: tuple[Color | ForbiddenKind | None, ...]
    winner: Color | None


class _Winner(ct.Structure):
    _fields_ = [
        ("is_some", ct.c_uint8),
        ("color", ct.c_uint8),
        ("sequence", ct.c_uint32 * 5),
    ]


class _Item(ct.Structure):
    _fields_ = [("kind", ct.c_uint8), ("content", ct.c_uint8)]

    def decode(self):
        if self.kind == 1:
            return Color(self.content)
        if self.kind == 2:
            return ForbiddenKind(self.content)
        return None


class _Description(ct.Structure):
    _fields_ = [
        ("hash_key", ct.c_uint64),
        ("player_color", ct.c_uint8),
        ("bitfield", ct.c_uint64 * 4 * 2),
        ("five_pos", ct.c_uint8 * 2 * 2),
        ("field", _Item * BOARD_SIZE),
        ("winner", _Winner),
    ]

    def decode(self, no_pos):
        return BoardDescribe(
            self.hash_key,
            Color(self.player_color),
            {color: tuple(self.bitfield[color.value]) for color in Color},
            {color: tuple(Pos(i) for i in self.five_pos[color.value] if i != no_pos) for color in Color},
            tuple(item.decode() for item in self.field),
            Color(self.winner.color) if self.winner.is_some else None,
        )


class RustyRenjuLib:
    def __init__(self, path=DEFAULT_LIBRARY):
        path = Path(path).resolve()
        if not path.is_file():
            raise FileNotFoundError(f"{path} missing")
        self._lib = ct.CDLL(str(path))
        self.version = self._bind("version", ct.c_char_p)().decode()
        self.empty_hash = self._bind("empty_hash", ct.c_uint64)()
        self.no_pos = self._bind("pos_none", ct.c_uint32)()
        self._size = self._bind("board_size", ct.c_size_t)()
        self._align = self._bind("board_align", ct.c_size_t)()

        ptr = ct.c_void_p
        self._empty = self._bind("empty_board", ct.c_bool, ct.c_uint8, ptr)
        self._history = self._bind(
            "board_from_history", ct.c_bool, ct.c_uint8, ct.POINTER(ct.c_uint32), ct.c_size_t, ptr,
        )
        self._parse = self._bind("board_from_string", ct.c_bool, ct.c_uint8, ct.c_char_p, ptr)
        self._render = self._bind("board_to_string", ct.c_size_t, ptr, ptr, ct.c_size_t)
        self._describe = self._bind("board_describe", ct.c_bool, ptr, ct.POINTER(_Description))
        self._set = self._bind("board_set", ct.c_bool, ptr, ct.c_uint32, ptr)
        self._unset = self._bind("board_unset", ct.c_bool, ptr, ct.c_uint32, ptr)
        self._patterns_type = ct.c_uint32 * 256 * 2
        self._patterns = self._bind("board_patterns", ct.c_bool, ptr, ct.POINTER(self._patterns_type))
        self.pattern_masks = {
            name: self._bind(name + "_mask", ct.c_uint32)()
            for name in ("closed_four", "open_four", "open_three", "close_three", "potential_three", "potential_four")
        }

    def _bind(self, name, result, *args):
        function = getattr(self._lib, "rusty_renju_" + name)
        function.argtypes = args
        function.restype = result
        return function

    def _allocate(self):
        storage = ct.create_string_buffer(self._size + self._align - 1)
        offset = -ct.addressof(storage) % self._align
        return (ct.c_char * self._size).from_buffer(storage, offset)
