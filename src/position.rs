//! Board representation, FEN parsing/printing and legal move generation.

use std::fmt;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Color {
    White,
    Black,
}

impl Color {
    pub fn opposite(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Color::White => "White",
            Color::Black => "Black",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

impl Kind {
    /// Uppercase letter used in SAN/FEN ('P' for pawns).
    pub fn letter(self) -> char {
        match self {
            Kind::Pawn => 'P',
            Kind::Knight => 'N',
            Kind::Bishop => 'B',
            Kind::Rook => 'R',
            Kind::Queen => 'Q',
            Kind::King => 'K',
        }
    }

    /// Case-insensitive parse of a piece letter.
    pub fn from_letter(c: char) -> Option<Kind> {
        Some(match c.to_ascii_uppercase() {
            'P' => Kind::Pawn,
            'N' => Kind::Knight,
            'B' => Kind::Bishop,
            'R' => Kind::Rook,
            'Q' => Kind::Queen,
            'K' => Kind::King,
            _ => return None,
        })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Piece {
    pub color: Color,
    pub kind: Kind,
}

impl Piece {
    pub fn new(color: Color, kind: Kind) -> Piece {
        Piece { color, kind }
    }

    pub fn fen_char(self) -> char {
        let c = self.kind.letter();
        match self.color {
            Color::White => c,
            Color::Black => c.to_ascii_lowercase(),
        }
    }

    pub fn from_fen_char(c: char) -> Option<Piece> {
        let kind = Kind::from_letter(c)?;
        let color = if c.is_ascii_uppercase() { Color::White } else { Color::Black };
        Some(Piece { color, kind })
    }
}

/// Square index: a1 = 0, b1 = 1, ..., h8 = 63.
pub type Square = u8;

pub fn sq(file: u8, rank: u8) -> Square {
    rank * 8 + file
}

pub fn file_of(s: Square) -> u8 {
    s % 8
}

pub fn rank_of(s: Square) -> u8 {
    s / 8
}

pub fn square_name(s: Square) -> String {
    format!("{}{}", (b'a' + file_of(s)) as char, (b'1' + rank_of(s)) as char)
}

pub fn parse_square(text: &str) -> Option<Square> {
    let b = text.as_bytes();
    if b.len() != 2 {
        return None;
    }
    let (f, r) = (b[0], b[1]);
    if (b'a'..=b'h').contains(&f) && (b'1'..=b'8').contains(&r) {
        Some(sq(f - b'a', r - b'1'))
    } else {
        None
    }
}

/// Offset a square by (file, rank) deltas, returning None when it leaves the board.
fn offset(s: Square, df: i8, dr: i8) -> Option<Square> {
    let f = file_of(s) as i8 + df;
    let r = rank_of(s) as i8 + dr;
    if (0..8).contains(&f) && (0..8).contains(&r) {
        Some(sq(f as u8, r as u8))
    } else {
        None
    }
}

const KNIGHT_DELTAS: [(i8, i8); 8] = [(1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2)];
const KING_DELTAS: [(i8, i8); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
const ROOK_DIRS: [(i8, i8); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const BISHOP_DIRS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Move {
    pub from: Square,
    pub to: Square,
    pub promotion: Option<Kind>,
}

impl Move {
    pub fn uci(&self) -> String {
        let mut s = format!("{}{}", square_name(self.from), square_name(self.to));
        if let Some(k) = self.promotion {
            s.push(k.letter().to_ascii_lowercase());
        }
        s
    }
}

pub const CASTLE_WK: u8 = 1;
pub const CASTLE_WQ: u8 = 2;
pub const CASTLE_BK: u8 = 4;
pub const CASTLE_BQ: u8 = 8;

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Position {
    pub board: [Option<Piece>; 64],
    pub side_to_move: Color,
    pub castling: u8,
    pub en_passant: Option<Square>,
    pub halfmove_clock: u32,
    pub fullmove_number: u32,
    /// Cached king squares, indexed by `Color as usize` (kept in sync by `make_move`).
    pub king_sq: [Square; 2],
}

impl Default for Position {
    fn default() -> Self {
        Position::from_fen(START_FEN).expect("start FEN is valid")
    }
}

impl Position {
    pub fn piece_at(&self, s: Square) -> Option<Piece> {
        self.board[s as usize]
    }

    // ---------------------------------------------------------------- FEN

    pub fn from_fen(fen: &str) -> Result<Position, String> {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        if parts.len() < 4 || parts.len() > 6 {
            return Err("a FEN needs 4 to 6 space-separated fields".into());
        }

        let mut board = [None; 64];
        let ranks: Vec<&str> = parts[0].split('/').collect();
        if ranks.len() != 8 {
            return Err("FEN board must have 8 ranks".into());
        }
        for (i, rank_text) in ranks.iter().enumerate() {
            let rank = 7 - i as u8;
            let mut file: u8 = 0;
            for c in rank_text.chars() {
                if let Some(d) = c.to_digit(10) {
                    if !(1..=8).contains(&d) {
                        return Err(format!("bad digit '{c}' in FEN"));
                    }
                    file += d as u8;
                } else {
                    let p = Piece::from_fen_char(c).ok_or_else(|| format!("bad piece '{c}' in FEN"))?;
                    if file >= 8 {
                        return Err(format!("rank {} is too long", rank + 1));
                    }
                    board[sq(file, rank) as usize] = Some(p);
                    file += 1;
                }
                if file > 8 {
                    return Err(format!("rank {} is too long", rank + 1));
                }
            }
            if file != 8 {
                return Err(format!("rank {} does not have 8 squares", rank + 1));
            }
        }

        let side_to_move = match parts[1] {
            "w" => Color::White,
            "b" => Color::Black,
            other => return Err(format!("bad side to move '{other}'")),
        };

        let mut castling = 0;
        if parts[2] != "-" {
            for c in parts[2].chars() {
                castling |= match c {
                    'K' => CASTLE_WK,
                    'Q' => CASTLE_WQ,
                    'k' => CASTLE_BK,
                    'q' => CASTLE_BQ,
                    _ => return Err(format!("bad castling flag '{c}'")),
                };
            }
        }

        let en_passant = if parts[3] == "-" {
            None
        } else {
            Some(parse_square(parts[3]).ok_or_else(|| format!("bad en passant square '{}'", parts[3]))?)
        };

        let halfmove_clock = match parts.get(4) {
            Some(t) => t.parse().map_err(|_| format!("bad halfmove clock '{t}'"))?,
            None => 0,
        };
        let fullmove_number = match parts.get(5) {
            Some(t) => t.parse::<u32>().map_err(|_| format!("bad fullmove number '{t}'"))?.max(1),
            None => 1,
        };

        let find_king = |c: Color| board.iter().position(|p| *p == Some(Piece::new(c, Kind::King))).unwrap_or(0) as Square;
        let king_sq = [find_king(Color::White), find_king(Color::Black)];
        let mut pos = Position { board, side_to_move, castling, en_passant, halfmove_clock, fullmove_number, king_sq };
        pos.validate()?;
        // Drop castling rights that the piece placement makes impossible.
        pos.sanitize_castling();
        Ok(pos)
    }

    fn validate(&self) -> Result<(), String> {
        for color in [Color::White, Color::Black] {
            let kings = self.board.iter().filter(|p| **p == Some(Piece::new(color, Kind::King))).count();
            if kings != 1 {
                return Err(format!("{} must have exactly one king", color.name()));
            }
        }
        for s in 0..64u8 {
            if let Some(p) = self.piece_at(s) {
                if p.kind == Kind::Pawn && (rank_of(s) == 0 || rank_of(s) == 7) {
                    return Err("pawns cannot stand on the first or last rank".into());
                }
            }
        }
        let opp = self.side_to_move.opposite();
        if self.is_attacked(self.king_square(opp), self.side_to_move) {
            return Err("the side not to move is in check".into());
        }
        Ok(())
    }

    fn sanitize_castling(&mut self) {
        let has = |s: Square, p: Piece| self.board[s as usize] == Some(p);
        let wk = Piece::new(Color::White, Kind::King);
        let wr = Piece::new(Color::White, Kind::Rook);
        let bk = Piece::new(Color::Black, Kind::King);
        let br = Piece::new(Color::Black, Kind::Rook);
        let mut c = self.castling;
        if !has(4, wk) || !has(7, wr) {
            c &= !CASTLE_WK;
        }
        if !has(4, wk) || !has(0, wr) {
            c &= !CASTLE_WQ;
        }
        if !has(60, bk) || !has(63, br) {
            c &= !CASTLE_BK;
        }
        if !has(60, bk) || !has(56, br) {
            c &= !CASTLE_BQ;
        }
        self.castling = c;
        // An en passant square only makes sense on the 3rd/6th rank behind a just-moved pawn.
        if let Some(ep) = self.en_passant {
            let ok = match self.side_to_move {
                Color::White => rank_of(ep) == 5 && self.piece_at(ep - 8) == Some(Piece::new(Color::Black, Kind::Pawn)),
                Color::Black => rank_of(ep) == 2 && self.piece_at(ep + 8) == Some(Piece::new(Color::White, Kind::Pawn)),
            };
            if !ok {
                self.en_passant = None;
            }
        }
    }

    pub fn to_fen(&self) -> String {
        let mut out = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                match self.board[sq(file, rank) as usize] {
                    Some(p) => {
                        if empty > 0 {
                            out.push_str(&empty.to_string());
                            empty = 0;
                        }
                        out.push(p.fen_char());
                    }
                    None => empty += 1,
                }
            }
            if empty > 0 {
                out.push_str(&empty.to_string());
            }
            if rank > 0 {
                out.push('/');
            }
        }
        out.push(' ');
        out.push(if self.side_to_move == Color::White { 'w' } else { 'b' });
        out.push(' ');
        if self.castling == 0 {
            out.push('-');
        } else {
            for (flag, c) in [(CASTLE_WK, 'K'), (CASTLE_WQ, 'Q'), (CASTLE_BK, 'k'), (CASTLE_BQ, 'q')] {
                if self.castling & flag != 0 {
                    out.push(c);
                }
            }
        }
        out.push(' ');
        match self.en_passant {
            Some(s) => out.push_str(&square_name(s)),
            None => out.push('-'),
        }
        out.push_str(&format!(" {} {}", self.halfmove_clock, self.fullmove_number));
        out
    }

    // ---------------------------------------------------------------- attacks

    pub fn king_square(&self, color: Color) -> Square {
        self.king_sq[color as usize]
    }

    /// Is square `s` attacked by any piece of color `by`?
    pub fn is_attacked(&self, s: Square, by: Color) -> bool {
        let is = |t: Option<Square>, kinds: &[Kind]| -> bool {
            t.and_then(|t| self.piece_at(t)).is_some_and(|p| p.color == by && kinds.contains(&p.kind))
        };

        // Pawns attack diagonally forward, so look diagonally "backward" from s.
        let pawn_dr = if by == Color::White { -1 } else { 1 };
        if is(offset(s, -1, pawn_dr), &[Kind::Pawn]) || is(offset(s, 1, pawn_dr), &[Kind::Pawn]) {
            return true;
        }
        if KNIGHT_DELTAS.iter().any(|&(df, dr)| is(offset(s, df, dr), &[Kind::Knight])) {
            return true;
        }
        if KING_DELTAS.iter().any(|&(df, dr)| is(offset(s, df, dr), &[Kind::King])) {
            return true;
        }
        let slide_hits = |dirs: &[(i8, i8)], kinds: &[Kind]| {
            dirs.iter().any(|&(df, dr)| {
                let mut cur = s;
                while let Some(next) = offset(cur, df, dr) {
                    if let Some(p) = self.piece_at(next) {
                        return p.color == by && kinds.contains(&p.kind);
                    }
                    cur = next;
                }
                false
            })
        };
        slide_hits(&ROOK_DIRS, &[Kind::Rook, Kind::Queen]) || slide_hits(&BISHOP_DIRS, &[Kind::Bishop, Kind::Queen])
    }

    pub fn in_check(&self) -> bool {
        self.is_attacked(self.king_square(self.side_to_move), self.side_to_move.opposite())
    }

    // ---------------------------------------------------------------- move generation

    /// Pseudo-legal moves (may leave the own king in check). With `noisy_only`, only
    /// captures and promotions are generated (for quiescence search).
    pub fn generate(&self, out: &mut Vec<Move>, noisy_only: bool) {
        let us = self.side_to_move;
        let them = us.opposite();
        let push = |out: &mut Vec<Move>, from, to| out.push(Move { from, to, promotion: None });

        for from in 0..64u8 {
            let Some(p) = self.piece_at(from) else { continue };
            if p.color != us {
                continue;
            }
            match p.kind {
                Kind::Pawn => {
                    let dr: i8 = if us == Color::White { 1 } else { -1 };
                    let start_rank = if us == Color::White { 1 } else { 6 };
                    let promo_rank = if us == Color::White { 7 } else { 0 };
                    let add = |out: &mut Vec<Move>, to: Square| {
                        if rank_of(to) == promo_rank {
                            for k in [Kind::Queen, Kind::Rook, Kind::Bishop, Kind::Knight] {
                                out.push(Move { from, to, promotion: Some(k) });
                            }
                        } else {
                            push(out, from, to);
                        }
                    };
                    if let Some(one) = offset(from, 0, dr) {
                        if self.piece_at(one).is_none() && (!noisy_only || rank_of(one) == promo_rank) {
                            add(out, one);
                            if rank_of(from) == start_rank && !noisy_only {
                                let two = offset(one, 0, dr).unwrap();
                                if self.piece_at(two).is_none() {
                                    push(out, from, two);
                                }
                            }
                        }
                    }
                    for df in [-1, 1] {
                        if let Some(to) = offset(from, df, dr) {
                            match self.piece_at(to) {
                                Some(t) if t.color == them => add(out, to),
                                None if self.en_passant == Some(to) => push(out, from, to),
                                _ => {}
                            }
                        }
                    }
                }
                Kind::Knight | Kind::King => {
                    let deltas = if p.kind == Kind::Knight { &KNIGHT_DELTAS } else { &KING_DELTAS };
                    for &(df, dr) in deltas {
                        if let Some(to) = offset(from, df, dr) {
                            match self.piece_at(to) {
                                None if !noisy_only => push(out, from, to),
                                Some(t) if t.color == them => push(out, from, to),
                                _ => {}
                            }
                        }
                    }
                }
                Kind::Bishop | Kind::Rook | Kind::Queen => {
                    let dirs: &[(i8, i8)] = match p.kind {
                        Kind::Bishop => &BISHOP_DIRS,
                        Kind::Rook => &ROOK_DIRS,
                        _ => &KING_DELTAS, // queen: all eight directions
                    };
                    for &(df, dr) in dirs {
                        let mut cur = from;
                        while let Some(to) = offset(cur, df, dr) {
                            match self.piece_at(to) {
                                None => {
                                    if !noisy_only {
                                        push(out, from, to);
                                    }
                                }
                                Some(t) => {
                                    if t.color == them {
                                        push(out, from, to);
                                    }
                                    break;
                                }
                            }
                            cur = to;
                        }
                    }
                }
            }
        }

        if noisy_only {
            return;
        }
        // Castling. Squares the king crosses must be empty and not attacked.
        let (rank, k_flag, q_flag) = match us {
            Color::White => (0, CASTLE_WK, CASTLE_WQ),
            Color::Black => (7, CASTLE_BK, CASTLE_BQ),
        };
        let king_from = sq(4, rank);
        if self.castling & (k_flag | q_flag) != 0
            && self.piece_at(king_from) == Some(Piece::new(us, Kind::King))
            && !self.is_attacked(king_from, them)
        {
            let empty = |files: &[u8]| files.iter().all(|&f| self.piece_at(sq(f, rank)).is_none());
            let safe = |files: &[u8]| files.iter().all(|&f| !self.is_attacked(sq(f, rank), them));
            let rook = Some(Piece::new(us, Kind::Rook));
            if self.castling & k_flag != 0 && self.piece_at(sq(7, rank)) == rook && empty(&[5, 6]) && safe(&[5, 6]) {
                push(out, king_from, sq(6, rank));
            }
            if self.castling & q_flag != 0 && self.piece_at(sq(0, rank)) == rook && empty(&[1, 2, 3]) && safe(&[2, 3]) {
                push(out, king_from, sq(2, rank));
            }
        }
    }

    /// All legal moves in this position.
    pub fn legal_moves(&self) -> Vec<Move> {
        let mut moves = Vec::with_capacity(64);
        self.generate(&mut moves, false);
        moves.retain(|&m| self.play_if_legal(m).is_some());
        moves
    }

    /// The position after a pseudo-legal move, or None if it leaves the mover's king in check.
    pub fn play_if_legal(&self, m: Move) -> Option<Position> {
        let us = self.side_to_move;
        let mut next = *self;
        next.make_move(m);
        if next.is_attacked(next.king_square(us), us.opposite()) { None } else { Some(next) }
    }

    /// Is this move an en passant capture in this position?
    pub fn is_en_passant(&self, m: Move) -> bool {
        self.piece_at(m.from).is_some_and(|p| p.kind == Kind::Pawn)
            && Some(m.to) == self.en_passant
            && file_of(m.from) != file_of(m.to)
            && self.piece_at(m.to).is_none()
    }

    pub fn is_capture(&self, m: Move) -> bool {
        self.piece_at(m.to).is_some() || self.is_en_passant(m)
    }

    pub fn is_castling(&self, m: Move) -> bool {
        self.piece_at(m.from).is_some_and(|p| p.kind == Kind::King) && file_of(m.from).abs_diff(file_of(m.to)) == 2
    }

    /// Apply a move. The move must be at least pseudo-legal.
    pub fn make_move(&mut self, m: Move) {
        let piece = self.piece_at(m.from).expect("move must start on a piece");
        let mut capture = self.piece_at(m.to).is_some();

        if self.is_en_passant(m) {
            self.board[sq(file_of(m.to), rank_of(m.from)) as usize] = None;
            capture = true;
        }
        if self.is_castling(m) {
            let rank = rank_of(m.from);
            let (rook_from, rook_to) = if file_of(m.to) == 6 { (sq(7, rank), sq(5, rank)) } else { (sq(0, rank), sq(3, rank)) };
            self.board[rook_to as usize] = self.board[rook_from as usize].take();
        }

        let placed = match m.promotion {
            Some(kind) => Piece::new(piece.color, kind),
            None => piece,
        };
        self.board[m.to as usize] = Some(placed);
        self.board[m.from as usize] = None;
        if piece.kind == Kind::King {
            self.king_sq[piece.color as usize] = m.to;
        }

        // Moving from or capturing on a king/rook home square loses the matching rights.
        for s in [m.from, m.to] {
            self.castling &= !match s {
                0 => CASTLE_WQ,
                7 => CASTLE_WK,
                4 => CASTLE_WK | CASTLE_WQ,
                56 => CASTLE_BQ,
                63 => CASTLE_BK,
                60 => CASTLE_BK | CASTLE_BQ,
                _ => 0,
            };
        }

        self.en_passant = if piece.kind == Kind::Pawn && rank_of(m.from).abs_diff(rank_of(m.to)) == 2 {
            Some(sq(file_of(m.from), (rank_of(m.from) + rank_of(m.to)) / 2))
        } else {
            None
        };

        if piece.kind == Kind::Pawn || capture {
            self.halfmove_clock = 0;
        } else {
            self.halfmove_clock += 1;
        }
        if self.side_to_move == Color::Black {
            self.fullmove_number += 1;
        }
        self.side_to_move = self.side_to_move.opposite();
    }

    /// Neither side can possibly deliver mate (FIDE dead-position cases that are cheap to detect):
    /// K v K, K+minor v K, and any number of bishops all on the same square color.
    pub fn insufficient_material(&self) -> bool {
        let mut minors = 0;
        let mut knights = 0;
        let mut bishop_square_colors = [false, false];
        for s in 0..64u8 {
            if let Some(p) = self.piece_at(s) {
                match p.kind {
                    Kind::King => {}
                    Kind::Pawn | Kind::Rook | Kind::Queen => return false,
                    Kind::Knight => {
                        minors += 1;
                        knights += 1;
                    }
                    Kind::Bishop => {
                        minors += 1;
                        bishop_square_colors[((file_of(s) + rank_of(s)) % 2) as usize] = true;
                    }
                }
            }
        }
        minors <= 1 || (knights == 0 && !(bishop_square_colors[0] && bishop_square_colors[1]))
    }

    /// Count leaf nodes of the legal move tree (used to verify move generation).
    #[cfg(test)]
    pub fn perft(&self, depth: u32) -> u64 {
        if depth == 0 {
            return 1;
        }
        let moves = self.legal_moves();
        if depth == 1 {
            return moves.len() as u64;
        }
        moves
            .iter()
            .map(|&m| {
                let mut next = *self;
                next.make_move(m);
                next.perft(depth - 1)
            })
            .sum()
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for rank in (0..8).rev() {
            for file in 0..8 {
                let c = self.board[sq(file, rank) as usize].map_or('.', |p| p.fen_char());
                write!(f, "{c} ")?;
            }
            writeln!(f)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perft(fen: &str, depth: u32) -> u64 {
        Position::from_fen(fen).unwrap().perft(depth)
    }

    #[test]
    fn perft_start() {
        assert_eq!(perft(START_FEN, 1), 20);
        assert_eq!(perft(START_FEN, 2), 400);
        assert_eq!(perft(START_FEN, 3), 8902);
        assert_eq!(perft(START_FEN, 4), 197_281);
    }

    #[test]
    fn perft_kiwipete() {
        let fen = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
        assert_eq!(perft(fen, 1), 48);
        assert_eq!(perft(fen, 2), 2039);
        assert_eq!(perft(fen, 3), 97_862);
    }

    #[test]
    fn perft_position3() {
        let fen = "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1";
        assert_eq!(perft(fen, 1), 14);
        assert_eq!(perft(fen, 2), 191);
        assert_eq!(perft(fen, 3), 2812);
        assert_eq!(perft(fen, 4), 43_238);
        assert_eq!(perft(fen, 5), 674_624);
    }

    #[test]
    fn perft_position4() {
        let fen = "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1";
        assert_eq!(perft(fen, 1), 6);
        assert_eq!(perft(fen, 2), 264);
        assert_eq!(perft(fen, 3), 9467);
        assert_eq!(perft(fen, 4), 422_333);
    }

    #[test]
    fn perft_position5() {
        let fen = "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8";
        assert_eq!(perft(fen, 1), 44);
        assert_eq!(perft(fen, 2), 1486);
        assert_eq!(perft(fen, 3), 62_379);
    }

    #[test]
    fn fen_round_trip() {
        for fen in [
            START_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "rnbqkbnr/ppp1pppp/8/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq d6 0 3",
        ] {
            assert_eq!(Position::from_fen(fen).unwrap().to_fen(), fen);
        }
    }

    #[test]
    fn fen_rejects_garbage() {
        assert!(Position::from_fen("hello world").is_err());
        assert!(Position::from_fen("8/8/8/8/8/8/8/8 w - - 0 1").is_err()); // no kings
        assert!(Position::from_fen("rnbqkbnr/pppppppp/9/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").is_err());
    }

    #[test]
    fn insufficient_material_cases() {
        let im = |fen: &str| Position::from_fen(fen).unwrap().insufficient_material();
        assert!(im("8/8/4k3/8/8/3K4/8/8 w - - 0 1"));
        assert!(im("8/8/4k3/8/8/3KN3/8/8 w - - 0 1"));
        assert!(im("8/8/4k3/8/8/3KB3/8/8 w - - 0 1"));
        assert!(im("8/8/3bk3/8/8/3KB3/8/8 w - - 0 1")); // bishops on d6 and e3: same square color
        assert!(!im("8/8/2b1k3/8/8/3KB3/8/8 w - - 0 1")); // bishops on c6 and e3: opposite colors
        assert!(!im("8/8/4k3/8/8/3KNN2/8/8 w - - 0 1"));
        assert!(!im("8/8/4k3/8/8/3KP3/8/8 w - - 0 1"));
    }
}
