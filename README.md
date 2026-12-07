# OpenChess

A fast desktop chess app written in Rust, with a live evaluation bar.

## Features

- Full rules: castling, en passant, promotion (with piece picker), check, checkmate,
  stalemate, threefold repetition and insufficient material (no 50-move rule).
- Click-to-move or drag-and-drop, legal-move hints, last-move and check highlights.
- Move history in standard algebraic notation.
- FEN / PGN import and export via the clipboard.
- Evaluation bar powered by **Stockfish** (if installed) or a built-in alpha-beta engine.
- Settings panel: 7 piece sets, 6 board color themes, display toggles, engine choice.
  Settings are saved to `~/Library/Application Support/OpenChess/settings.txt`.
- Opening lessons: the app walks you through an opening's main line, then teaches each
  branch, first with arrows showing the moves and then from memory. Openings are
  `.opening` files in the [`openings/`](openings/README.md) folder, which documents the format.

## Running

```sh
cargo run --release
```

For the strongest evaluation bar, install Stockfish (`brew install stockfish` on macOS).
The app finds it automatically; set `CHESS_STOCKFISH=/path/to/stockfish` to point at
another binary or `CHESS_STOCKFISH=none` to use the built-in engine.

### Controls

| Key | Action |
|---|---|
| F | Flip board |
| E | Switch between Stockfish and the built-in engine |
| Cmd/Ctrl+V | Paste a FEN or PGN |
| Esc | Cancel selection / close settings |
| H | Lesson hint (practice) |
| Enter | Start / continue a lesson |

## Code layout

| File | Contents |
|---|---|
| `src/position.rs` | Board, FEN, legal move generation (perft-verified) |
| `src/notation.rs` | SAN writing and parsing |
| `src/game.rs` | Game history, end-of-game rules, PGN |
| `src/engine.rs` | Built-in engine: evaluation and search |
| `src/analysis.rs` | Stockfish UCI client and analysis front end |
| `src/opening.rs` | Opening files and the lesson state machine |
| `src/pieces.rs` | Piece set rendering (SVG to textures) |
| `src/settings.rs` | Settings and board themes |
| `src/main.rs` | GUI (macroquad) |

## Tests

```sh
cargo test --release
# Engine benchmark and a match against the previous engine version:
cargo test --release bench -- --ignored --nocapture
cargo test --release engine_match -- --ignored --nocapture
```

## Credits

Piece sets come from the [Lichess](https://github.com/lichess-org/lila) project; see
[assets/pieces/LICENSES.md](assets/pieces/LICENSES.md) for authors and licenses
(some sets are CC BY-NC-SA: non-commercial use only).
