# Opening names

`openings.tsv` is the opening list from Lichess's
[chess-openings](https://github.com/lichess-org/chess-openings) repository (files `a.tsv` to
`e.tsv` joined, one header line). It is dedicated to the public domain under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).

OpenChess embeds it at compile time (`src/eco.rs`) to name the opening being played. Columns:
ECO code, name, and the moves as PGN movetext from the standard start position.
