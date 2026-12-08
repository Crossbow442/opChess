# Lessons

OpenChess teaches lessons from the `.opening` files in this folder. A file's `category` puts it
under one of the three tabs of the **Lessons** list: Openings, Traps (traps and gimmicky
gambits) or Endgames. The files are read when the app runs; they are not compiled in, so you can
add or edit one and press **Reload** in the Lessons list (opening the list also re-reads the
folder).

The app looks for this folder next to its executable or up to three levels above it, so
`cargo run` finds the repo's copy. Inside a macOS `.app` bundle it looks in
`Contents/Resources/openings`. Set `CHESS_OPENINGS=/some/folder` to use another folder.

If a file has a mistake, it still appears in the list, in red, and clicking it shows the full
error. `cargo test --release bundled_openings` checks every file in this folder.

## How a lesson runs

Click a lesson in the list to open its page. It has three buttons:

- **Learn** walks through every line, guided. The opening's intro is shown first. You play your
  side's moves with a green arrow showing each one, and the app plays the other side's replies.
  The main line is taught from the start; each branch is then taught from the point where it
  leaves its parent.
- **Practice** plays a line from move 1, from memory. Press H for a hint: the first shows which
  piece to move, the second shows the move. After two wrong tries, the piece is shown anyway.
  The page's line picker chooses what to practice: **All lines** (one after another) or any
  single line, the main line included. "All lines" skips the main line when it is only the
  shared start of the branches, since practicing them covers it.
- **Play vs bot** (openings only) opens the bot's strength picker, then starts a game where the
  bot plays the picked line's moves for its side (a random line if "All lines" is picked). When
  the line ends, or you play a move that isn't in it, the bot plays on at the chosen strength.

A wrong move is never played. If the move belongs to a different line of the same lesson,
the lesson names that line.

## Endgame practice

The Endgames tab starts with **Random endgame practice**. It picks a random endgame that has a
`goal`, and you play it out from its start position against the strongest bot (full Stockfish,
or the built-in engine without it), with the evaluation hidden and the 50-move rule in force.
For variety the position may be mirrored (a-file and h-file swapped) and/or have the colours
swapped, which never changes the result. A `"win"` goal is met by checkmate (or the engine
resigning); a `"draw"` goal by any draw, or by winning.

## File format

A `.opening` file is JSON:

```json
{
  "format": 1,
  "name": "Italian Game",
  "side": "white",
  "intro": "Develop quickly and aim at f7.",
  "main": [
    {"move": "e4", "say": "Take the centre.", "arrows": ["e2e4"]},
    "e5",
    {"move": "Nf3", "say": "Attack e5."},
    "Nc6",
    {"move": "Bc4", "say": "Eye f7.", "marks": ["f7"]}
  ],
  "branches": [
    {"name": "Giuoco Piano", "intro": "Black copies.",
     "moves": ["Bc5", {"move": "c3", "say": "Prepare d4."}]},
    {"name": "Two Knights", "moves": ["Nf6", "Ng5"]},
    {"name": "Evans Gambit", "parent": "Giuoco Piano", "at": 6, "moves": ["b4"]}
  ]
}
```

### Top level

| Field | Required | Meaning |
|---|---|---|
| `format` | yes | Always `1` for now. Files with a newer number are refused. |
| `name` | yes | Shown in the list and the lesson. |
| `category` | no | `"opening"` (the default), `"trap"` or `"endgame"`: the tab it is listed under. |
| `goal` | no | `"win"` or `"draw"`: what the student's side should get from the start position. Endgames with a goal are used for endgame practice (below). |
| `side` | yes | `"white"` or `"black"`: the side the student plays. The board is turned to face that side. |
| `intro` | no | Shown before the lesson starts. |
| `fen` | no | Start position, if not the normal one. Endgame lessons use it. If the side to move is not the student's, the lesson starts with the other side's move. |
| `main` | no* | The main line: the moves every branch shares. |
| `branches` | no* | The variations, taught in this order. |

\* The file needs at least one move somewhere.

### Moves

A move is either plain text, such as `"Nf3"`, or an object:

| Field | Meaning |
|---|---|
| `move` | The move in SAN (`Nf3`, `exd5`, `O-O`, `e8=Q`) or UCI (`g1f3`). Check and annotation marks such as `+`, `#` and `!?` are ignored. |
| `say` | Explanation shown with the move. |
| `arrows` | Arrows drawn in orange while the move is discussed, e.g. `["c4f7", "d1-h5"]`. |
| `marks` | Squares highlighted in red, e.g. `["f7"]`. |

When it is the student's move, the lesson shows its `say`, `arrows` and `marks` along with the
green arrow for the move itself. For a move the app plays, they are shown after it is played.
In practice, only the notes on the move just played are shown, so the answer is never given away.

Write the moves of both sides in order. Moves are checked against the rules when the file is
loaded, and the error says which move is wrong.

### Branches

| Field | Required | Meaning |
|---|---|---|
| `name` | yes | Unique within the file. Shown in the lesson. |
| `intro` | no | Shown before the branch is taught. |
| `parent` | no | The `name` of an earlier branch this one splits from. Leave it out to split from the main line. |
| `at` | no | How many moves (half-moves, counted from the start) of the parent to keep before this branch's moves. Default: all of them. |
| `moves` | yes | The branch's own moves, continuing from that point. |

In the example, "Two Knights" continues after the main line's 5 moves: 3... Nf6 4. Ng5.
"Evans Gambit" keeps the first 6 moves of "Giuoco Piano" (up to 3... Bc5) and continues
4. b4. A branch can also split from the main line early: `"at": 2` after 1. e4 e5 teaches
another second move for White.
