# mintaka_interface

## Mintaka text protocol

| Example | Action |
| --- | --- |
| | **Gameplay** |
| `play h8` | Play H8. |
| `gen` | Suggest a move without playing it. |
| `playgen h8` | Play H8, play the engine’s reply, and show the board. |
| `undo` | Undo one move. |
| `ponder` | Start pondering. |
| `abort` | Stop the current search. |
| `load history h8g8` | Load a move sequence. |
| `set black h8` / `set white h8` | Place a stone at H8. |
| `unset black h8` / `unset white h8` | Remove a stone from H8. |
| `clear` | Clear all game and search data. |
| `quit` | Exit. |
| | **Settings** |
| `workers 4` / `workers auto` | Set the worker count. |
| `memory 65536` | Set the transposition table size in KiB. |
| `time unit clock` / `time unit nodes` | Use milliseconds or kilo nodes. |
| `time total 60000` / `time turn 1000` / `time increment 500` | Set the game limit, turn limit, or per-move increment. |
| | **Lookups** |
| `board` | Show the board. |
| `history` | Show the move history. |
| `time left` | Show the remaining budget and limits. |
| `version` | Show the rule and versions. |

## Piskvork protocol
[Piskvork protocol](https://plastovicka.github.io/protocl2en.htm)

## Usage

### Text protocol
```shell
cargo run --release -p mintaka_interface --bin mintaka_text_protocol_renju
cargo run --release -p mintaka_interface --bin mintaka_text_protocol_gomoku
cargo run --release -p mintaka_interface --bin mintaka_text_protocol_freestyle
```

### Piskvork
```shell
cargo build --release -p mintaka_interface --bin pbrain-mintaka_renju-15
cargo build --release -p mintaka_interface --bin pbrain-mintaka_gomoku-15
cargo build --release -p mintaka_interface --bin pbrain-mintaka_freestyle-15
```
