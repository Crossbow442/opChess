//! Opening names ("C65 Ruy Lopez: Berlin Defense") for the game on the board.
//!
//! The names come from Lichess's public-domain opening list, embedded from
//! `assets/eco/openings.tsv`. Positions are matched rather than move orders, so transpositions
//! get their name too.

use std::collections::HashMap;

use crate::notation::parse_move;
use crate::position::{Move, Position};

const TABLE: &str = include_str!("../assets/eco/openings.tsv");

pub struct OpeningNames {
    /// (ECO code, name), in file order.
    names: Vec<(String, String)>,
    /// Position key -> index into `names`.
    by_position: HashMap<String, usize>,
}

/// The parts of a FEN that identify a position for naming: pieces, side to move and castling.
/// The en passant square is left out: it is set after every double pawn step, which would
/// keep transpositions (1.c4 ... 3.d4 reaching a 1.d4 position) from matching.
fn key(pos: &Position) -> String {
    let fen = pos.to_fen();
    fen.split_whitespace().take(3).collect::<Vec<_>>().join(" ")
}

impl OpeningNames {
    pub fn load() -> OpeningNames {
        let mut names = Vec::new();
        let mut by_position = HashMap::new();
        for row in TABLE.lines().skip(1) {
            let mut cols = row.split('\t');
            let (Some(eco), Some(name), Some(pgn)) = (cols.next(), cols.next(), cols.next()) else { continue };
            let Some(pos) = play(pgn) else { continue };
            names.push((eco.to_string(), name.to_string()));
            // The first (most general) name for a position wins.
            by_position.entry(key(&pos)).or_insert(names.len() - 1);
        }
        OpeningNames { names, by_position }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// The most specific name along a game: the name of the last position, counting from the
    /// start, that has one. Only games from the standard start position are named.
    pub fn name(&self, start: &Position, moves: &[Move]) -> Option<(&str, &str)> {
        if *start != Position::default() {
            return None;
        }
        let mut pos = *start;
        let mut found = None;
        for &m in moves.iter().take(40) {
            pos.make_move(m);
            if let Some(&i) = self.by_position.get(&key(&pos)) {
                found = Some(i);
            }
        }
        found.map(|i| (self.names[i].0.as_str(), self.names[i].1.as_str()))
    }
}

/// The position after a line of PGN movetext ("1. e4 e5 2. Nf3"), if every move is legal.
fn play(pgn: &str) -> Option<Position> {
    let mut pos = Position::default();
    for token in pgn.split_whitespace() {
        if token.ends_with('.') || token.chars().next().is_some_and(|c| c.is_ascii_digit()) && token.contains('.') {
            continue;
        }
        let m = parse_move(&pos, token).ok()?;
        pos = pos.play_if_legal(m)?;
    }
    Some(pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Game;

    #[test]
    fn every_line_of_the_table_loads() {
        let rows = TABLE.lines().count() - 1;
        assert_eq!(OpeningNames::load().len(), rows, "a row of openings.tsv did not parse");
    }

    #[test]
    fn names_games() {
        let names = OpeningNames::load();
        let name = |pgn: &str| {
            let g = if pgn.is_empty() { Game::new() } else { Game::from_pgn(pgn).unwrap() };
            names.name(g.start_position(), g.moves()).map(|(eco, n)| format!("{eco} {n}"))
        };
        assert_eq!(name(""), None);
        assert_eq!(name("1. e4").as_deref(), Some("B00 King's Pawn Game"));
        assert_eq!(name("1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6").as_deref(), Some("B90 Sicilian Defense: Najdorf Variation"));
        // Leaving theory keeps the last name.
        assert_eq!(name("1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6 6. h4 h5 7. a4").as_deref(), Some("B90 Sicilian Defense: Najdorf Variation"));
        // A transposition: the Queen's Gambit Declined reached by 1.c4.
        assert_eq!(name("1. c4 e6 2. Nc3 d5 3. d4").map(|n| n.contains("Queen's Gambit Declined")), Some(true));
        // Not from the start position: no name.
        let g = Game::from_fen("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1").unwrap();
        assert_eq!(names.name(g.start_position(), g.moves()), None);
    }
}
