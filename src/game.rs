//! A game: move history, end-of-game detection and PGN import/export.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::notation::{parse_move, to_san};
use crate::position::{Color, Move, Position, START_FEN};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Checkmate { winner: Color },
    Stalemate,
    ThreefoldRepetition,
    InsufficientMaterial,
    /// The other side resigned.
    Resignation { winner: Color },
    /// 50 moves without a capture or pawn move. Only applied in bot matches
    /// (`apply_fifty_move_rule`); the app otherwise has no 50-move rule.
    FiftyMoveRule,
}

impl Outcome {
    pub fn result(&self) -> &'static str {
        match self {
            Outcome::Checkmate { winner: Color::White } | Outcome::Resignation { winner: Color::White } => "1-0",
            Outcome::Checkmate { winner: Color::Black } | Outcome::Resignation { winner: Color::Black } => "0-1",
            _ => "1/2-1/2",
        }
    }

    pub fn description(&self) -> String {
        match self {
            Outcome::Checkmate { winner } => format!("Checkmate - {} wins", winner.name()),
            Outcome::Stalemate => "Draw by stalemate".into(),
            Outcome::ThreefoldRepetition => "Draw by threefold repetition".into(),
            Outcome::InsufficientMaterial => "Draw by insufficient material".into(),
            Outcome::Resignation { winner } => format!("{} resigned - {} wins", winner.opposite().name(), winner.name()),
            Outcome::FiftyMoveRule => "Draw by the 50-move rule".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Game {
    start: Position,
    position: Position,
    moves: Vec<Move>,
    sans: Vec<String>,
    /// Repetition key of every position reached, starting with the initial one.
    keys: Vec<u64>,
    legal: Vec<Move>,
    outcome: Option<Outcome>,
    /// PGN tags kept from an imported game (Seven Tag Roster order is restored on export).
    tags: Vec<(String, String)>,
    /// Result declared in an imported PGN (e.g. a resignation) when the rules didn't end the game.
    declared_result: Option<String>,
}

impl Default for Game {
    fn default() -> Self {
        Game::from_position(Position::default())
    }
}

/// Positions count as the same for repetition when pieces, side to move, castling rights
/// and the possibility of an en passant capture are all identical (clocks don't matter).
fn repetition_key(pos: &Position, legal: &[Move]) -> u64 {
    let ep_possible = pos.en_passant.filter(|_| legal.iter().any(|&m| pos.is_en_passant(m)));
    let mut h = DefaultHasher::new();
    (pos.board, pos.side_to_move, pos.castling, ep_possible).hash(&mut h);
    h.finish()
}

impl Game {
    pub fn new() -> Game {
        Game::default()
    }

    pub fn from_position(position: Position) -> Game {
        let legal = position.legal_moves();
        let mut game = Game {
            start: position,
            position,
            moves: Vec::new(),
            sans: Vec::new(),
            keys: vec![repetition_key(&position, &legal)],
            legal,
            outcome: None,
            tags: Vec::new(),
            declared_result: None,
        };
        game.update_outcome();
        game
    }

    pub fn from_fen(fen: &str) -> Result<Game, String> {
        Ok(Game::from_position(Position::from_fen(fen)?))
    }

    pub fn position(&self) -> &Position {
        &self.position
    }

    pub fn start_position(&self) -> &Position {
        &self.start
    }

    pub fn legal_moves(&self) -> &[Move] {
        &self.legal
    }

    pub fn moves(&self) -> &[Move] {
        &self.moves
    }

    pub fn san_moves(&self) -> &[String] {
        &self.sans
    }

    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome
    }

    pub fn is_over(&self) -> bool {
        self.outcome.is_some()
    }

    pub fn play(&mut self, m: Move) -> Result<(), String> {
        if let Some(o) = self.outcome {
            return Err(format!("the game is over ({})", o.description()));
        }
        if !self.legal.contains(&m) {
            return Err(format!("illegal move {}", m.uci()));
        }
        let san = to_san(&self.position, m);
        self.position.make_move(m);
        self.legal = self.position.legal_moves();
        self.moves.push(m);
        self.sans.push(san);
        self.keys.push(repetition_key(&self.position, &self.legal));
        self.update_outcome();
        Ok(())
    }

    /// Take back the last move. Returns it, or None if no moves have been played.
    pub fn undo(&mut self) -> Option<Move> {
        let m = self.moves.pop()?;
        self.sans.pop();
        self.keys.pop();
        let pos = self.position_at(self.moves.len());
        self.position = pos;
        self.legal = pos.legal_moves();
        self.update_outcome();
        Some(m)
    }

    /// The position after the first `ply` moves.
    pub fn position_at(&self, ply: usize) -> Position {
        let mut pos = self.start;
        for &m in &self.moves[..ply.min(self.moves.len())] {
            pos.make_move(m);
        }
        pos
    }

    /// End the game as a draw if 50 moves have passed without a capture or pawn move.
    /// Bot matches use this so engines can't shuffle forever. Returns true if it ended the game.
    pub fn apply_fifty_move_rule(&mut self) -> bool {
        if self.outcome.is_none() && self.position.halfmove_clock >= 100 {
            self.outcome = Some(Outcome::FiftyMoveRule);
            return true;
        }
        false
    }

    /// `color` resigns. Does nothing if the game is already over.
    pub fn resign(&mut self, color: Color) {
        if self.outcome.is_none() {
            self.outcome = Some(Outcome::Resignation { winner: color.opposite() });
        }
    }

    /// Set a PGN tag such as "White" or "Event" (replacing any earlier value).
    pub fn set_tag(&mut self, name: &str, value: &str) {
        match self.tags.iter_mut().find(|(k, _)| k == name) {
            Some((_, v)) => *v = value.to_string(),
            None => self.tags.push((name.to_string(), value.to_string())),
        }
    }

    /// Play a move given in SAN or UCI notation.
    pub fn play_text(&mut self, text: &str) -> Result<(), String> {
        let m = parse_move(&self.position, text)?;
        self.play(m)
    }

    fn update_outcome(&mut self) {
        let pos = &self.position;
        self.outcome = if self.legal.is_empty() {
            if pos.in_check() {
                Some(Outcome::Checkmate { winner: pos.side_to_move.opposite() })
            } else {
                Some(Outcome::Stalemate)
            }
        } else if pos.insufficient_material() {
            Some(Outcome::InsufficientMaterial)
        } else if self.keys.iter().filter(|&&k| Some(&k) == self.keys.last()).count() >= 3 {
            Some(Outcome::ThreefoldRepetition)
        } else {
            None
        };
    }

    pub fn result(&self) -> String {
        match (self.outcome, &self.declared_result) {
            (Some(o), _) => o.result().to_string(),
            (None, Some(r)) => r.clone(),
            (None, None) => "*".to_string(),
        }
    }

    // ---------------------------------------------------------------- PGN export

    pub fn to_pgn(&self) -> String {
        let get = |name: &str, default: String| {
            self.tags.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or(default)
        };
        let mut tags: Vec<(String, String)> = vec![
            ("Event".into(), get("Event", "Casual game".into())),
            ("Site".into(), get("Site", "?".into())),
            ("Date".into(), get("Date", today())),
            ("Round".into(), get("Round", "-".into())),
            ("White".into(), get("White", "?".into())),
            ("Black".into(), get("Black", "?".into())),
            ("Result".into(), self.result()),
        ];
        let start_fen = self.start.to_fen();
        if start_fen != START_FEN {
            tags.push(("SetUp".into(), "1".into()));
            tags.push(("FEN".into(), start_fen));
        }
        for (k, v) in &self.tags {
            if !tags.iter().any(|(t, _)| t == k) {
                tags.push((k.clone(), v.clone()));
            }
        }

        let mut out = String::new();
        for (k, v) in &tags {
            out.push_str(&format!("[{k} \"{}\"]\n", v.replace('\\', "\\\\").replace('"', "\\\"")));
        }
        out.push('\n');

        // Movetext, wrapped at 80 columns.
        let mut tokens: Vec<String> = Vec::new();
        let mut number = self.start.fullmove_number;
        let mut white_to_move = self.start.side_to_move == Color::White;
        for (i, san) in self.sans.iter().enumerate() {
            if white_to_move {
                tokens.push(format!("{number}."));
            } else if i == 0 {
                tokens.push(format!("{number}..."));
            }
            tokens.push(san.clone());
            if !white_to_move {
                number += 1;
            }
            white_to_move = !white_to_move;
        }
        tokens.push(self.result());

        let mut line = String::new();
        for t in tokens {
            if !line.is_empty() && line.len() + 1 + t.len() > 80 {
                out.push_str(&line);
                out.push('\n');
                line.clear();
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&t);
        }
        out.push_str(&line);
        out.push('\n');
        out
    }

    // ---------------------------------------------------------------- PGN import

    /// Parse the first game in a PGN text. Comments, variations and NAGs are skipped.
    pub fn from_pgn(text: &str) -> Result<Game, String> {
        let mut tags: Vec<(String, String)> = Vec::new();
        let mut tokens: Vec<String> = Vec::new();
        let mut chars = text.chars().peekable();
        let mut current = String::new();
        let mut saw_movetext = false;

        let flush = |current: &mut String, tokens: &mut Vec<String>| {
            if !current.is_empty() {
                tokens.push(std::mem::take(current));
            }
        };

        while let Some(c) = chars.next() {
            match c {
                '[' if !saw_movetext || tokens.is_empty() && current.is_empty() => {
                    // Tag pair: [Name "value"]
                    let mut inner = String::new();
                    let mut in_string = false;
                    let mut escaped = false;
                    for c in chars.by_ref() {
                        if in_string {
                            if escaped {
                                escaped = false;
                            } else if c == '\\' {
                                escaped = true;
                                continue;
                            } else if c == '"' {
                                in_string = false;
                            }
                        } else if c == '"' {
                            in_string = true;
                        } else if c == ']' {
                            break;
                        }
                        inner.push(c);
                    }
                    if let Some((name, value)) = inner.trim().split_once(char::is_whitespace) {
                        let value = value.trim().trim_matches('"').to_string();
                        tags.push((name.to_string(), value));
                    }
                }
                '[' => break, // start of a second game
                '{' => {
                    flush(&mut current, &mut tokens);
                    for c in chars.by_ref() {
                        if c == '}' {
                            break;
                        }
                    }
                }
                ';' => {
                    flush(&mut current, &mut tokens);
                    for c in chars.by_ref() {
                        if c == '\n' {
                            break;
                        }
                    }
                }
                '(' => {
                    flush(&mut current, &mut tokens);
                    let mut depth = 1;
                    while depth > 0 {
                        match chars.next() {
                            Some('(') => depth += 1,
                            Some(')') => depth -= 1,
                            Some('{') => {
                                for c in chars.by_ref() {
                                    if c == '}' {
                                        break;
                                    }
                                }
                            }
                            Some(_) => {}
                            None => break,
                        }
                    }
                }
                c if c.is_whitespace() => flush(&mut current, &mut tokens),
                c => {
                    saw_movetext = true;
                    current.push(c);
                }
            }
        }
        flush(&mut current, &mut tokens);

        let fen = tags.iter().find(|(k, _)| k == "FEN").map(|(_, v)| v.clone());
        let mut game = match fen {
            Some(f) => Game::from_fen(&f).map_err(|e| format!("bad FEN tag: {e}"))?,
            None => Game::new(),
        };

        let mut declared = None;
        for token in tokens {
            if token.starts_with('$') {
                continue; // NAG
            }
            if matches!(token.as_str(), "1-0" | "0-1" | "1/2-1/2" | "*") {
                declared = Some(token);
                break;
            }
            // Strip a leading move number such as "12." or "12..." (possibly glued to the move).
            let digits = token.chars().take_while(|c| c.is_ascii_digit()).count();
            let rest = &token[digits..];
            let san = if digits > 0 && rest.starts_with('.') { rest.trim_start_matches('.') } else { token.as_str() };
            if san.is_empty() {
                continue;
            }
            let ply = game.moves.len();
            game.play_text(san).map_err(|e| format!("move {} ({san}): {e}", ply / 2 + 1))?;
        }

        if tokens_were_empty(&game, &tags, &declared) {
            return Err("no PGN game found".into());
        }
        game.tags = tags.into_iter().filter(|(k, _)| k != "FEN" && k != "SetUp" && k != "Result").collect();
        if game.outcome.is_none() {
            game.declared_result = declared.filter(|r| r != "*");
        }
        Ok(game)
    }
}

fn tokens_were_empty(game: &Game, tags: &[(String, String)], declared: &Option<String>) -> bool {
    game.moves.is_empty() && tags.is_empty() && declared.is_none()
}

/// Today's date (UTC) in PGN format, YYYY.MM.DD.
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // Days-to-civil conversion (Howard Hinnant's algorithm).
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{year:04}.{month:02}.{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play_all(game: &mut Game, moves: &str) {
        for m in moves.split_whitespace() {
            game.play_text(m).unwrap_or_else(|e| panic!("{m}: {e}"));
        }
    }

    #[test]
    fn undo_restores_the_previous_state() {
        let mut game = Game::new();
        play_all(&mut game, "f3 e5 g4");
        let before = game.clone();
        play_all(&mut game, "Qh4#");
        assert!(game.is_over());
        assert_eq!(game.undo().unwrap().uci(), "d8h4");
        assert!(!game.is_over());
        assert_eq!(game.position(), before.position());
        assert_eq!(game.legal_moves(), before.legal_moves());
        assert_eq!(game.san_moves(), before.san_moves());
        while game.undo().is_some() {}
        assert_eq!(game.position(), &Position::default());
        assert!(game.undo().is_none());
    }

    #[test]
    fn position_at_and_fifty_move_rule() {
        let mut game = Game::new();
        play_all(&mut game, "Nf3 Nf6 Ng1 Ng8 Nc3");
        assert_eq!(game.position_at(0), Position::default());
        assert_eq!(game.position_at(4).to_fen(), Position::default().to_fen().replace(" 0 1", " 4 3"));
        assert_eq!(&game.position_at(99), game.position());
        assert!(!game.apply_fifty_move_rule());
        let mut game = Game::from_fen("4k3/8/8/8/8/8/8/R3K3 w - - 99 80").unwrap();
        play_all(&mut game, "Ra2");
        assert!(game.apply_fifty_move_rule());
        assert_eq!(game.outcome(), Some(Outcome::FiftyMoveRule));
        assert_eq!(game.result(), "1/2-1/2");
    }

    #[test]
    fn resignation_ends_the_game() {
        let mut game = Game::new();
        play_all(&mut game, "e4 e5");
        game.resign(Color::White);
        assert_eq!(game.outcome(), Some(Outcome::Resignation { winner: Color::Black }));
        assert_eq!(game.result(), "0-1");
        assert!(game.play_text("Nf3").is_err());
        game.set_tag("White", "You");
        game.set_tag("White", "Me");
        let pgn = game.to_pgn();
        assert!(pgn.contains("[White \"Me\"]"), "{pgn}");
        assert!(pgn.contains("[Result \"0-1\"]"));
        assert!(pgn.trim_end().ends_with("0-1"));
    }

    #[test]
    fn fools_mate() {
        let mut g = Game::new();
        play_all(&mut g, "f3 e5 g4 Qh4");
        assert_eq!(g.outcome(), Some(Outcome::Checkmate { winner: Color::Black }));
        assert_eq!(g.san_moves().last().unwrap(), "Qh4#");
        assert!(g.play_text("a3").is_err());
    }

    #[test]
    fn stalemate() {
        let mut g = Game::from_fen("7k/8/6Q1/8/8/8/8/K7 w - - 0 1").unwrap();
        g.play_text("Qe6").unwrap();
        assert_eq!(g.outcome(), None);
        let mut g = Game::from_fen("7k/8/8/5Q2/8/8/8/K7 w - - 0 1").unwrap();
        g.play_text("Qf7").unwrap();
        assert_eq!(g.outcome(), Some(Outcome::Stalemate));
    }

    #[test]
    fn threefold_repetition() {
        let mut g = Game::new();
        play_all(&mut g, "Nf3 Nf6 Ng1 Ng8 Nf3 Nf6 Ng1");
        assert_eq!(g.outcome(), None);
        g.play_text("Ng8").unwrap(); // start position for the third time
        assert_eq!(g.outcome(), Some(Outcome::ThreefoldRepetition));
    }

    #[test]
    fn insufficient_material_after_capture() {
        let mut g = Game::from_fen("8/8/4k3/8/8/3K4/4r3/8 w - - 0 1").unwrap();
        g.play_text("Kxe2").unwrap();
        assert_eq!(g.outcome(), Some(Outcome::InsufficientMaterial));
    }

    #[test]
    fn no_fifty_move_rule() {
        let mut g = Game::from_fen("4k3/8/8/8/8/8/8/R3K3 w - - 120 80").unwrap();
        g.play_text("Ra2").unwrap();
        assert_eq!(g.outcome(), None);
    }

    #[test]
    fn pgn_round_trip() {
        let mut g = Game::new();
        play_all(&mut g, "e4 e5 Nf3 Nc6 Bb5 a6 Ba4 Nf6 O-O Be7 Re1 b5 Bb3 d6 c3 O-O h3 Nb8 d4 Nbd7");
        let pgn = g.to_pgn();
        assert!(pgn.contains("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6"));
        assert!(pgn.trim_end().ends_with('*'));
        let back = Game::from_pgn(&pgn).unwrap();
        assert_eq!(back.moves(), g.moves());
        assert_eq!(back.position(), g.position());
    }

    #[test]
    fn pgn_import_with_noise() {
        let pgn = r#"[Event "Test"]
[White "Alice"]
[Black "Bob"]
[Result "1-0"]

1. e4 {best by test} e5 2. Nf3 (2. f4 exf4 (2... d5)) 2... Nc6 $1 3.Bc4 Nd4?! ; a comment
4. Nxe5 Qg5 5. Nxf7 Qxg2 6. Rf1 Qxe4+ 7. Be2 Nf3# 0-1
"#;
        let g = Game::from_pgn(pgn).unwrap();
        assert_eq!(g.moves().len(), 14);
        assert_eq!(g.outcome(), Some(Outcome::Checkmate { winner: Color::Black }));
        let out = g.to_pgn();
        assert!(out.contains("[White \"Alice\"]"));
        assert!(out.contains("[Result \"0-1\"]"));
    }

    #[test]
    fn pgn_from_fen_with_black_to_move() {
        let fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        let mut g = Game::from_fen(fen).unwrap();
        play_all(&mut g, "e5 Nf3");
        let pgn = g.to_pgn();
        assert!(pgn.contains("[FEN \""));
        assert!(pgn.contains("1... e5 2. Nf3"));
        let back = Game::from_pgn(&pgn).unwrap();
        assert_eq!(back.position(), g.position());
    }

    #[test]
    fn pgn_declared_result_kept() {
        let g = Game::from_pgn("1. e4 e5 2. Qh5 1-0").unwrap();
        assert_eq!(g.result(), "1-0");
        assert!(Game::from_pgn("1. e4 e9").is_err());
        assert!(Game::from_pgn("").is_err());
    }
}
