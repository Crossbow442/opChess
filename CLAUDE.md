# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

OpenChess is a desktop chess app in Rust: free play with an eval bar, bots, bot-vs-bot matches and opening lessons. The crate and binary are `openchess`. The GitHub repo is still named `opChess`.

## Commands

```sh
cargo run --release                      # run the app (macroquad window)
cargo build --release
cargo test --release                     # all tests; use --release, perft tests are slow in debug
cargo test --release perft_kiwipete      # single test (substring match on the name)
cargo test --release bench -- --ignored --nocapture          # engine nodes/sec + depth benchmark
MATCH_MS=100 cargo test --release engine_match -- --ignored --nocapture  # new engine vs engine_old, 32 games
BOT_GAMES=20 cargo test --release bot_ladder -- --ignored --nocapture    # each bot level vs the one below it
BOT_SEAM=1300 cargo test --release bot_seam -- --ignored --nocapture     # built-in levels vs Stockfish's lowest UCI_Elo (slow)
cargo test --release bundled_openings    # every openings/*.opening file loads
```

On this machine cargo comes from Homebrew's keg-only rustup (`/opt/homebrew/opt/rustup/bin`). Non-interactive shells may not have it on PATH, so prefix commands with `export PATH=/opt/homebrew/opt/rustup/bin:$PATH` if `cargo` is not found.

There is no lint config. Keep `cargo build --release` free of warnings.

### Verifying UI changes without a screen

Screen capture is not available from the terminal, so the app has debug env vars that render a frame to PNG and exit. By default this happens after ~2.5 s, so the eval bar has a result:

```sh
CHESS_SCREENSHOT=/tmp/out.png \
CHESS_PGN="1. e4 e5 2. Nf3" \            # optional: load a game first
CHESS_SELECT=f3 \                        # optional: select a square (shows move hints)
CHESS_SETTINGS="pieces=merida;board=blue;eval_bar=false" \  # optional: override settings, not saved
CHESS_SHOW_SETTINGS=1 \                  # optional: open the settings panel
CHESS_SHOW_BOT=1 \                       # optional: open the Play vs bot panel
CHESS_BOT=1 \                            # optional: start a bot game (don't combine with CHESS_PGN)
CHESS_MATCH=1 \                          # optional: start a bot match (don't combine with CHESS_PGN)
CHESS_VIEW_PLY=3 \                       # optional: browse to the position after 3 moves
CHESS_DRAW="g1f3,e5:green,d1h5:blue" \   # optional: draw arrows (two squares) / highlight squares (one), as if right-clicked
CHESS_SCREENSHOT_AFTER=12 \              # optional: seconds before the screenshot (default 2.5), e.g. to let a match play
./target/release/openchess
```

Lessons have their own debug vars. Applied in this order:
- `CHESS_SHOW_OPENINGS=1` opens the Lessons list; `CHESS_LESSONS_TAB=opening|trap|endgame` picks its tab; `CHESS_LESSONS_SCROLL=<design px>` scrolls it.
- `CHESS_PRACTICE=1` starts random endgame practice; `CHESS_PRACTICE=<file, stem or name>` practises that endgame, untransformed.
- `CHESS_PLAY_LINE=<lesson>[:<line index>]` opens "play the line" (the bot's strength picker); add `CHESS_PLAY_START=1` to start the game.
- `CHESS_LESSON=<file, file stem or name>` starts a lesson, which opens on its first briefing. `CHESS_LESSON_PLAN=learn|practice|practice:<line index>` picks the plan (default learn). `CHESS_LESSON_PAGE=1` opens the lesson's page instead, with `CHESS_LESSON_LINE=<line index>` picked.
- `CHESS_LESSON_CHAPTER=n` skips to chapter n (counted from 0) and starts it.
- `CHESS_LESSON_MOVES=n` plays the line's next n moves, for both sides.
- `CHESS_LESSON_TRY=<move>` tries a move as the student, to show the feedback (and, on a lesson's last move, the celebration: use `CHESS_SCREENSHOT_AFTER=0.8` to catch the confetti).

`CHESS_SOUND_DUMP=<folder>` writes every sound of every design as a WAV file and exits; nothing can be heard from the terminal, so listen to those.

With `CHESS_SCREENSHOT`, the lesson's next reply is held so the screenshot shows the student's turn. `CHESS_LESSON` can name any bundled lesson (e.g. `ruy-lopez`, `legals-mate`, `lucena-position`). To test format edge cases, point `CHESS_OPENINGS` at a scratch folder of test `.opening` files.

`CHESS_BOT`, `CHESS_MATCH` and `CHESS_SHOW_BOT` use the saved bot choices. Set them with `CHESS_SETTINGS`:
- Games against the bot: `bot_level=800;bot_side=black;bot_eval=true`.
- Matches: `bot_mode=match;match_a=300;match_b=max;match_games=4`.

Levels are a rating or `max`.

`CHESS_STOCKFISH=none` forces the built-in engine, for the eval bar and the bot alike. `CHESS_STOCKFISH=/path` picks a specific binary.

## Architecture

Rules, engine, bot and lesson code are plain Rust; only `main.rs`, `pieces.rs`, `settings.rs` and the playback half of `sound.rs` depend on macroquad (built with its `audio` feature). Everything ships as one binary crate. The piece SVGs and the opening-name table are embedded with `include_bytes!`/`include_str!`. Lessons are the exception: they are read at runtime from the `openings/` folder.

**Rules layer (`position.rs` → `notation.rs` → `game.rs`).**
- `Position` is a `Copy` mailbox board (`[Option<Piece>; 64]`, square = `rank*8 + file`, a1 = 0). Moves are applied copy-make style: `make_move` mutates a copy, and nothing is ever unmade.
- `Move` is just `{from, to, promotion}`. Whether a move is castling, en passant or a capture is derived from the position (`is_castling`, `is_en_passant`, `is_capture`) rather than stored as flags.
- `king_sq` caches both king squares and must stay in sync with `board`. `from_fen` and `make_move` maintain it. Any code that edits `board` directly (tests, null moves) must keep it valid.
- `generate(out, noisy_only)` produces pseudo-legal moves. `play_if_legal` does the legality check. `legal_moves()` combines the two.
- Move generation is verified by perft tests against published node counts. Run them after touching movegen or `make_move`.
- `Game` owns the history: start position, moves, SAN strings, cached legal moves and repetition keys. It decides the outcome: checkmate, stalemate, threefold repetition (automatic) or insufficient material. Two outcomes are set from outside:
  - Resignation, by `resign()`.
  - The 50-move rule, by `apply_fifty_move_rule()`.

  `undo()` replays the moves from the start (`position_at`) and recomputes the outcome, which clears either.
- There is deliberately **no 50-move rule** in normal play. `halfmove_clock` is tracked for FEN and for limiting repetition scans.
- The one exception is bot matches: they call `apply_fifty_move_rule()` every frame (`Outcome::FiftyMoveRule`), so engines can't shuffle forever.
- PGN import/export lives in `Game`. SAN parsing (`notation::parse_move`) is lenient and also accepts UCI strings.

**Engines.** Both produce `engine::Analysis`, whose `Score` (`Cp` / `Mate`) is always **from White's point of view**. Besides the best `score` / `best`, it carries `lines`: up to `ANALYSIS_LINES` (3) `PvLine`s (score + moves, up to `PV_LEN`), best first for the side to move. Use `distinct_lines()` to display them (it drops a line whose first move repeats an earlier one, which happens briefly with Stockfish between depths).
- `engine.rs`: the built-in engine. It has a tapered hand-written eval and a negamax/PVS search with a transposition table, null-move pruning, LMR and quiescence search.
  - Repetition detection uses `Searcher.path`, which holds the game's prior Zobrist keys (from `history_keys`) plus the current search line. Nodes below the root treat a 2-fold repetition as a draw.
  - `BuiltinAnalyzer` runs it on a background thread. A generation counter aborts stale searches.
  - Multi-PV: `Searcher.lines` (1 by default, so the bots are unaffected; `BuiltinAnalyzer` sets `ANALYSIS_LINES`). After each depth's normal search, `run` re-searches the root with the lines found so far in `Searcher.excluded`, once per extra line. Such a root search does not store its root TT entry. A depth only counts if all its lines finish. The continuations come from walking the TT (`pv_from`); there is no PV table.
- `engine_old.rs` is a frozen copy of an earlier engine, compiled only for tests. It exists solely as the opponent in `engine_match`. When the engine improves meaningfully, refresh the snapshot so the match keeps measuring against the previous best.
- `analysis.rs`: the Stockfish UCI client, plus the `Analyzer` front end the GUI uses.
  - The Stockfish session is one thread fed by a single event channel. Stdout lines and GUI requests both arrive on it.
  - Invariant: a new search is only sent after the previous one's `bestmove`. While switching, `current` is `None`, so info lines from an old search are never attributed to a new position.
  - The GUI sends the full move list (`position ... moves ...`), so Stockfish can see repetitions.
  - The analyzer's Stockfish runs with `MultiPV` = `ANALYSIS_LINES` (the bots' Stockfish does not). `parse_info` returns the multipv number with a one-line analysis; `merge_info` folds it in: multipv 1 starts the new result and keeps the other lines until their own updates arrive.
  - `Analyzer::poll()` falls back to the built-in engine if the Stockfish process dies.

**Bots (`bot.rs`).** `Level` is `Rating(100..=3200, step 100)` or `Max`.
- `Bot` runs on its own thread with its **own** Stockfish process, separate from the eval bar's `Analyzer`. Use `request` to ask for a move and `take` to collect it. A generation counter drops stale results, and `cancel` is used by takeback and leaving a game.
- Which engine plays which level:
  - `Max`: unlimited Stockfish.
  - Ratings inside Stockfish's `UCI_Elo` range (read from its `option` line; 1320–3190): Stockfish's limiter.
  - Anything lower, and every level when Stockfish is missing: the built-in engine. `Searcher::score_moves` scores each move with a shallow search, then the bot does a softmax pick plus an occasional random move. The `STYLE_ANCHORS` table sets how much randomness and depth each rating gets.
  - Without Stockfish, ratings from 2000 up play the built-in engine's best move.
  - Think times are the `STOCKFISH_*_TIME` / `BUILTIN_MAX_TIME` constants. The bots move as soon as they have a move; there are no clocks and no artificial delay.
- There is no `rand` dependency; `bot.rs` has a small xorshift `Rng` (also used by endgame practice).
- These ratings are not calibrated against humans. `bot_ladder` only checks that each level beats the one below it. `bot_seam` checks that built-in 1300 plays about evenly with Stockfish's 1320 (8.5/16 when tuned), so the slider has no jump where Stockfish takes over. Re-run both after changing `STYLE_ANCHORS` or the eval.
- Bot games live in `App::bot_game`, and bot-vs-bot matches in `App::bot_match`; only one is active at a time.
- Endgame practice is a bot game with `BotGame::drill` set: an endgame lesson's start position (randomly passed through `opening::transform`, which mirrors and/or swaps colours), the student's side and the `Goal`. The bot plays `Level::Max`, the eval stays hidden, and `update_bot` applies the 50-move rule. `Drill::reached` judges the result. The game panel shows Try again / Next endgame instead of Rematch / New bot game. `start_practice` never repeats the previous endgame when there is a choice.
  - `App::bot` (the engine thread) is created lazily when the Play vs bot panel first opens, so Stockfish has started by the time the game does.
  - Board input is blocked on the bot's turn (`human_to_move`), and always in a match.
  - Loading a FEN/PGN calls `leave_bot_game()` and `leave_match()`.
- `BotMatch` plays `games_total` games between bots A and B.
  - A has White in games 1, 3, 5…
  - One `Bot` thread plays both sides; each request carries the level of the side to move.
  - `update_match` scores a finished game, waits `MATCH_PAUSE` seconds, moves it to `finished` and starts the next. The game in progress is always `App::game`.
  - `eval_hidden()` hides the bar and the eval and stops the analyzer until the game ends.
  - `Game::undo` / `Game::resign` / `Outcome::Resignation` support takeback and resignation.

**Lessons (`opening.rs`).** Lessons are `.opening` files in `openings/`, in three categories (`Category`, the file's optional `category` field), each a tab of the Lessons list: 28 openings (one file per opening, its main variations as branches), 16 traps (the trap as the main line, the correct defense or a second trap as branches) and 12 endgames (start position from `fen`, and a `goal`). A broken file is listed under the category it names if its JSON can be read (`guess_category`), otherwise under Openings. `openings/README.md` is the format reference for authors, so keep it in sync with the parser. The bundled lines were checked move by move with Stockfish (no move loses much against the engine's best, apart from deliberate gambits); recheck any line you add or change.
- Format: JSON with a `.opening` extension, parsed with `serde_json::Value` by hand rather than serde derive, so every error names its place ("move 3 of branch \"X\": illegal move"). Unknown fields are errors, to catch typos. `format` is a version number (`FORMAT_VERSION`); bump it only for incompatible changes.
- Structure: a `main` line plus `branches`. A branch splits from the main line or from an earlier branch (`parent`), after `at` half-moves of it (default: all of them). Moves are SAN or UCI, checked against the rules at load time, and may carry `say`, `arrows` and `marks`.
- `Opening::lines[0]` is the main line, possibly empty. Every `Line` stores its full move sequence from the start position, plus `branch_ply`, the point where it leaves its parent.
- `Lesson` is a plain state machine with no GUI and no clock. Its `Plan` sets the chapters:
  - `Plan::Learn`: every line guided, the main line from move 1 and each branch from its `branch_ply`.
  - `Plan::Practice(Some(i))`: line `i` from move 1, from memory (the main line included).
  - `Plan::Practice(None)`: every line of `Opening::practice_lines()`, which skips the main line when it is only a prefix of a branch.
  - Each chapter goes Briefing → Playing → Done.
  - `try_move` judges the student's move. A wrong move is never played. `Verdict::OtherLine` reports when the move belongs to another line of the opening.
  - Practice hints come in two levels: the piece, then the move. The first level is shown automatically after 2 wrong tries.
- Folder discovery (`find_dir`):
  1. `$CHESS_OPENINGS`.
  2. Otherwise `openings/` beside the executable or up to 3 levels above it. `target/release` → the repo root.
  3. Or `Resources/openings` inside a macOS `.app` bundle.

  The folder is re-read whenever the Lessons list opens or Reload is pressed. Broken files appear in the list in red with their error. The list shows one category at a time (`App::lessons_tab`).
- Clicking a lesson opens its page (`App::lesson_page`, `draw_lesson_page`): Learn, Practice (with the line picker, `App::line_choice`, `None` = all lines) and, for openings, Play vs bot. From inside a lesson, "Learn · Practice · Play" returns to that page; after Learn, the finish screen offers to practice.
- **Play the line** (`start_line_game`): a bot game with `BotGame::book` set. `update_bot` plays the line's moves for the bot (after `BOOK_MOVE_DELAY`) while the game still matches the line; once it ends or the player leaves it, the bot plays normally at the chosen level. `App::play_setup` turns the bot setup panel into the line version (side fixed, strength only). With "all lines" a random line is picked per game.
- In the GUI, `App::lesson` is one more mode, alongside `bot_game` and `bot_match`. Starting any of them leaves the others, and `load_game` leaves all three.
  - Board moves go through `play_user_move`. In a lesson they reach `App::game` only when `Lesson::try_move` says `Correct`.
  - `update_lesson` plays the other side's move `LESSON_REPLY_DELAY` seconds later.
  - The eval bar is hidden during lessons (`eval_hidden`).
  - Arrows, marks and hint squares come from `lesson_annotations()` and are drawn only while live.

**GUI (`main.rs`).** Immediate-mode macroquad. Each frame runs `handle_shortcuts → handle_board_input → update_bot → update_match → update_lesson → update_analysis → update_feedback → draw_eval_bar → draw_board → draw_panel → draw_confetti`.
- **Look.** A warm charcoal ground with one green accent (`ACCENT`, the chess.com-style green); all colours are the constants at the top of `main.rs`. Three button weights: `primary_button` (green, bold, with a lip; one main action per screen), `button` (secondary) and `quiet_button` (text only, for utilities). `choice_button` is the selectable kind. Shapes use `rounded_rect` (a triangle fan, so translucent fills stay even) and `rounded_outline`. Hover highlights ease in through `hover_amount`, keyed by the widget's design position. Titles use `text_bold` (Arial Bold); lesson titles use `title_fit`, which shrinks the type until the whole name fits. `fit()` shortens text with "..." to a width. The game panel's opening name wraps to a second line when long, and the move list moves down to make room.
- **Feedback** (`update_feedback`) compares the game with what it saw last frame (`Seen`): a new move gets its sound (`move_cue`: check > promotion > castle > capture > move) and slides in (`MoveAnim`, `ANIM_SECS`; dragged moves don't slide). Browsing forward slides too. A game ending, a lesson chapter or the whole lesson finishing get their cues; wins, reached practice goals and finished lessons get confetti (`celebrate`). Queued cues (`cue_later`) land with the sliding piece.
- **Sound** (`sound.rs`): every cue is synthesized in code, so there are no audio files. Move-like cues (move, opponent move, capture, castle) use a physical model: a Hertzian contact pulse (`contact`) drives two-pole resonators (`resonate`) for the plate modes of the board struck at the landing square (`plate_modes`: orthotropic plate, radiation rising with frequency, loss rising with frequency), plus the table and the piece's own modes, a second settling touch, then a small Schroeder room and air roll-off (`room_and_air`). The built-in set is the one `MATERIALS` preset, Felt (Wood and Glass presets existed once; saved `sound=wood|glass` now loads as Felt) (tune them by rendering with `CHESS_SOUND_DUMP` and measuring: there is no way to listen from the terminal). Each square has its own render; mirror-image squares share one (`square_key`, 16 per cue), all built at startup. Each play picks a random pitch step (`PITCH_STEPS`, ±3%, never the same twice running); off-centre steps are re-synthesized with `Material::pitched` on first use and cached (`ready_now` polls the already-complete load future, so it works outside async code). An illegal drop on the board plays the `Illegal` buzz. Chimes use tuned partials. There is no choice of design: the app always plays `sound::CUSTOM`, i.e. your file for a cue if the sounds folder has one, else Felt (`DESIGNS`, the only built-in set). Settings has only on/off (`settings.sound: bool`) and `sound_volume`; turning sound on previews it. `SoundBank` loads everything at startup. Move and capture have three takes each so repeats don't sound mechanical. Moves are `Cue::Move` for the player and `Cue::MoveOpponent` for the bot or the lesson's other side (`is_opponent`).
- **Your own sounds** (`sound::CUSTOM`): files in `~/Library/Application Support/OpenChess/sounds` (or `$CHESS_SOUNDS`), named by `sound::file_names` (common sound-pack names such as `move-self`, `move-opponent`, `move-check`, `game-start`). `read_custom` converts each with macOS's `afconvert` to 16-bit WAV (so MP3/M4A work) and `is_playable_wav` checks it before loading, because the decoder panics on files it can't read. Missing cues fall back to Felt, so an empty folder means all Felt. Settings shows how many cues have a file. The folder is re-read when Settings opens and after "Open folder". It lives outside the repo: never commit third-party sound files.
- **Opening names** (`eco.rs`): Lichess's CC0 opening list (`assets/eco/openings.tsv`, about 3,900 names) keyed by position (pieces, side, castling: not en passant, so transpositions match). The game panel shows the deepest named position of the shown game (`opening_label`, cached).
- All layout constants are in a 1112×760 design space. `Layout` scales and centres them to the real window, and widgets take design coordinates. Coordinates are logical pixels; macroquad applies the Retina scale itself.
- Buttons report clicks from the draw call (`button()`, `clicked()`, `toggle_row()`). Input handling and drawing are interleaved on purpose.
- **Browsing.** The board shows `shown_game()` at `shown_ply()`, not necessarily `App::game`'s latest position.
  - `view_game` picks a finished match game; `view_ply: None` means "latest".
  - `is_live()` means both are `None`. Board input only works when live.
  - Drawing, the eval and Copy FEN/PGN all use the `shown_*` helpers, so use them, not `self.game`, for anything about what is on screen.
  - Keys: ← → step, Home/End jump, ↑ ↓ switch match games. Clicking a move in the list also jumps to it.
  - While browsing, the game in progress keeps going. `reset_interaction()` returns to live.
- The analyzer is re-targeted whenever the shown position differs from `analyzed`, with the shown game's moves up to that point. Results are shown only if `analysis.position` equals the shown position.
- The side panel shows one of five views, checked in this order: settings (`show_settings`), bot setup (`show_bot_setup`), the Lessons list (`show_openings`), the lesson panel (whenever `lesson` is set) or the game panel.
- **Scrolling lists** (the move list, the Lessons list) use `Scroll`: a position in design units that eases toward a target moved by the wheel or trackpad (by the distance actually scrolled, not a row per event) or by dragging the scrollbar (`Scroll::update`, `draw_bar`). Rows are drawn at fractional offsets and clipped to the list with `clip_to` (a scissor rect in physical pixels); rows only take hover and clicks while the pointer is inside the list.
- Long panel text goes through `wrap()` / `paragraph()`. Lesson text is cut off with "..." to fit the space it has, so it never overlaps the buttons.
- The bot setup panel has a mode switch (`settings.bot_match_mode`): you vs bot (`draw_play_setup`) or bot vs bot (`draw_match_setup`).
- **Drawing on the board** (chess.com style, `handle_drawing`, called first in `handle_board_input` so it works in every mode and while browsing): right-click a square toggles a highlight, right-drag toggles an arrow. Both happen only on release (`App::right_drag` holds the press square; there is no preview while dragging). The modifier picks the `Ink`: none (orange arrow / red square), Shift green, Alt blue, Ctrl/Cmd yellow; the same thing in another colour recolours it. `App::drawing` (`Drawing`) belongs to one position: it is cleared when the shown position changes and by any left click on the board. `draw_arrow` draws knight jumps as an L (`ARROW_SHAFT`; the legs don't overlap, so translucent colours stay even).
- **The game panel** shows the status, the eval line (or who is playing), the opening name, then two bubbles of equal height (`BUBBLE_HEAD` header row each): **Best moves** on top (`draw_engine_lines`: an eval chip and the line in SAN per engine line, from `pv_tokens`) and the game's **Moves** below. While the eval is hidden (`eval_hidden`) the Best moves bubble is gone and the moves fill the space. Hovering an engine line sets `App::engine_hover`, which `draw_board` draws as a green arrow (a frame later, since the panel draws after the board). Clicking a line plays its first move through `play_user_move`, but only live and on your turn.
- The game panel's buttons: a mode-dependent top row, then quiet utilities (Copy FEN / Copy PGN, then Paste game or Flip board / Settings), then the main action at the bottom:
  - Free play: New game / Flip, and Play vs bot / Lessons (both primary).
  - Bot game in progress: Takeback / Resign, and Leave game.
  - Bot game over: Rematch / New bot game. Endgame practice: Try again / Next endgame. A line game: Play again / Other lines.
  - Match: Prev / Next game plus Stop match. Once it is over, New match / Leave match.
- Resign needs a second click within 3 s (`resign_armed_at`).

**Pieces and settings.**
- `pieces.rs` parses each SVG set with usvg on first use.
- It rasterizes them with resvg into textures keyed by (set, physical pixel size rounded up to 8), so they stay sharp on HiDPI. tiny-skia output is premultiplied and must be demultiplied for macroquad.
- `PieceArt` lives in a `RefCell` on `App` because textures are created lazily inside `&self` draw methods.
- The `"glyphs"` set draws Unicode chess symbols from a system font (Apple Symbols). It is also the fallback whenever an SVG set fails.
- Embedded SVG order is white P N B R Q K, then black. Adding a set means adding a folder under `assets/pieces/<id>/` with the 12 `wP.svg…bK.svg` files, a `PIECE_SETS` entry, and a line in `assets/pieces/LICENSES.md`.
- `settings.rs` persists `key=value` lines to `~/Library/Application Support/OpenChess/settings.txt`. If that file is missing, it reads the pre-rename `.../Chess/settings.txt`. The `CHESS_*` env var names were kept through the rename. Piece sets are saved by `id` and board themes by name, so reordering the arrays does not break saved settings. The last bot choices (`bot_level`, `bot_side`, `bot_eval`, `bot_mode`, `match_a`, `match_b`, `match_games`) are saved when a game or match starts. Sound is saved as `sound=on|off` (older `felt`/`custom`/`wood`/`glass` values load as on) and `sound_volume`.

## Constraints

- Sounds are synthesized in `sound.rs`. Do not add recordings from chess.com or other proprietary sources; any recorded sound must be openly licensed and credited.
- The opening-name table is Lichess's CC0 list, credited in `assets/eco/README.md`.
- Piece artwork must come from openly licensed sources and be credited in `assets/pieces/LICENSES.md`. Several bundled Lichess sets are CC BY-NC-SA, i.e. non-commercial only. Do not copy proprietary piece art, such as chess.com's.
- The repo is public on GitHub (`Crossbow442/opChess`, branch `main`).
