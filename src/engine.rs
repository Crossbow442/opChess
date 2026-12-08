//! The built-in chess engine (used for the evaluation bar when Stockfish isn't installed).
//!
//! Evaluation (tapered between middlegame and endgame): material, piece-square tables,
//! mobility, king safety (attacks on the king zone, pawn shield), pawn structure
//! (passed, isolated, doubled), rooks on open files, bishop pair, endgame scaling and
//! a mop-up term for won endings without pawns.
//!
//! Search: iterative deepening with aspiration windows, principal variation search,
//! transposition table, null-move pruning, reverse futility pruning, futility pruning,
//! late move reductions, check extensions, mate distance pruning, repetition detection
//! (including the game history), killer + history move ordering and a quiescence
//! search with delta pruning and check evasions.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::position::{Color, Kind, Move, Piece, Position, Square, file_of, rank_of};

const MATE: i32 = 30_000;
const MATE_THRESHOLD: i32 = MATE - 1_000;
const INF: i32 = 32_000;
const MAX_PLY: usize = 100;

/// How long the background analysis thinks about one position.
pub const THINK_TIME: Duration = Duration::from_secs(6);
pub const MAX_DEPTH: u32 = 64;
/// How many lines the analysis (eval bar and the panel's best moves) reports.
pub const ANALYSIS_LINES: usize = 3;
/// The longest continuation kept for each line.
pub const PV_LEN: usize = 12;

// ------------------------------------------------------------------------- evaluation

const MG_VALUE: [i32; 6] = [82, 337, 365, 477, 1025, 0];
const EG_VALUE: [i32; 6] = [94, 281, 297, 512, 936, 0];
const PHASE_WEIGHT: [i32; 6] = [0, 1, 1, 2, 4, 0];

// Middlegame piece-square tables from White's point of view, rank 8 first.
#[rustfmt::skip]
const PST_MG: [[i32; 64]; 6] = [
    // Pawn
    [  0,  0,  0,  0,  0,  0,  0,  0,
      50, 50, 50, 50, 50, 50, 50, 50,
      10, 10, 20, 30, 30, 20, 10, 10,
       5,  5, 10, 25, 25, 10,  5,  5,
       0,  0,  0, 20, 20,  0,  0,  0,
       5, -5,-10,  0,  0,-10, -5,  5,
       5, 10, 10,-20,-20, 10, 10,  5,
       0,  0,  0,  0,  0,  0,  0,  0],
    // Knight
    [-50,-40,-30,-30,-30,-30,-40,-50,
     -40,-20,  0,  0,  0,  0,-20,-40,
     -30,  0, 10, 15, 15, 10,  0,-30,
     -30,  5, 15, 20, 20, 15,  5,-30,
     -30,  0, 15, 20, 20, 15,  0,-30,
     -30,  5, 10, 15, 15, 10,  5,-30,
     -40,-20,  0,  5,  5,  0,-20,-40,
     -50,-40,-30,-30,-30,-30,-40,-50],
    // Bishop
    [-20,-10,-10,-10,-10,-10,-10,-20,
     -10,  0,  0,  0,  0,  0,  0,-10,
     -10,  0,  5, 10, 10,  5,  0,-10,
     -10,  5,  5, 10, 10,  5,  5,-10,
     -10,  0, 10, 10, 10, 10,  0,-10,
     -10, 10, 10, 10, 10, 10, 10,-10,
     -10,  5,  0,  0,  0,  0,  5,-10,
     -20,-10,-10,-10,-10,-10,-10,-20],
    // Rook
    [  0,  0,  0,  0,  0,  0,  0,  0,
       5, 10, 10, 10, 10, 10, 10,  5,
      -5,  0,  0,  0,  0,  0,  0, -5,
      -5,  0,  0,  0,  0,  0,  0, -5,
      -5,  0,  0,  0,  0,  0,  0, -5,
      -5,  0,  0,  0,  0,  0,  0, -5,
      -5,  0,  0,  0,  0,  0,  0, -5,
       0,  0,  0,  5,  5,  0,  0,  0],
    // Queen
    [-20,-10,-10, -5, -5,-10,-10,-20,
     -10,  0,  0,  0,  0,  0,  0,-10,
     -10,  0,  5,  5,  5,  5,  0,-10,
      -5,  0,  5,  5,  5,  5,  0, -5,
       0,  0,  5,  5,  5,  5,  0, -5,
     -10,  5,  5,  5,  5,  5,  0,-10,
     -10,  0,  5,  0,  0,  0,  0,-10,
     -20,-10,-10, -5, -5,-10,-10,-20],
    // King
    [-30,-40,-40,-50,-50,-40,-40,-30,
     -30,-40,-40,-50,-50,-40,-40,-30,
     -30,-40,-40,-50,-50,-40,-40,-30,
     -30,-40,-40,-50,-50,-40,-40,-30,
     -20,-30,-30,-40,-40,-30,-30,-20,
     -10,-20,-20,-20,-20,-20,-20,-10,
      20, 20,  0,  0,  0,  0, 20, 20,
      20, 30, 10,  0,  0, 10, 30, 20],
];

#[rustfmt::skip]
const CENTER: [i32; 64] = [
    -40,-30,-20,-20,-20,-20,-30,-40,
    -30,-15, -5,  0,  0, -5,-15,-30,
    -20, -5, 10, 15, 15, 10, -5,-20,
    -20,  0, 15, 20, 20, 15,  0,-20,
    -20,  0, 15, 20, 20, 15,  0,-20,
    -20, -5, 10, 15, 15, 10, -5,-20,
    -30,-15, -5,  0,  0, -5,-15,-30,
    -40,-30,-20,-20,-20,-20,-30,-40,
];

#[rustfmt::skip]
const KING_EG: [i32; 64] = [
    -50,-40,-30,-20,-20,-30,-40,-50,
    -30,-20,-10,  0,  0,-10,-20,-30,
    -30,-10, 20, 30, 30, 20,-10,-30,
    -30,-10, 30, 40, 40, 30,-10,-30,
    -30,-10, 30, 40, 40, 30,-10,-30,
    -30,-10, 20, 30, 30, 20,-10,-30,
    -30,-30,  0,  0,  0,  0,-30,-30,
    -50,-30,-30,-30,-30,-30,-30,-50,
];

/// Endgame pawn advancement bonus per table row (row 0 = rank 8).
const PAWN_EG_ROW: [i32; 8] = [0, 40, 25, 12, 5, 0, 0, 0];

/// Passed pawn bonus by rank relative to the pawn's owner (0 = own back rank).
const PASSED_MG: [i32; 8] = [0, 5, 10, 15, 25, 40, 65, 0];
const PASSED_EG: [i32; 8] = [0, 10, 18, 30, 50, 85, 130, 0];

fn eg_pst(kind: Kind, idx: usize) -> i32 {
    match kind {
        Kind::Pawn => PAWN_EG_ROW[idx / 8],
        Kind::Knight => CENTER[idx],
        Kind::Bishop | Kind::Queen => CENTER[idx] / 2,
        Kind::Rook => 0,
        Kind::King => KING_EG[idx],
    }
}

/// Index into the "rank 8 first, White's view" tables.
fn table_index(s: Square, color: Color) -> usize {
    match color {
        Color::White => (7 - rank_of(s)) as usize * 8 + file_of(s) as usize,
        Color::Black => rank_of(s) as usize * 8 + file_of(s) as usize,
    }
}

struct Tables {
    knight: [[Square; 8]; 64],
    knight_len: [u8; 64],
    /// rays[square][direction]: directions 0..4 are orthogonal, 4..8 diagonal.
    rays: [[[Square; 7]; 8]; 64],
    ray_len: [[u8; 8]; 64],
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = Tables { knight: [[0; 8]; 64], knight_len: [0; 64], rays: [[[0; 7]; 8]; 64], ray_len: [[0; 8]; 64] };
        let on_board = |f: i8, r: i8| (0..8).contains(&f) && (0..8).contains(&r);
        let knight_deltas = [(1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2)];
        let dirs = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];
        for s in 0..64u8 {
            let (f, r) = (file_of(s) as i8, rank_of(s) as i8);
            for (df, dr) in knight_deltas {
                if on_board(f + df, r + dr) {
                    let n = &mut t.knight_len[s as usize];
                    t.knight[s as usize][*n as usize] = ((r + dr) * 8 + f + df) as Square;
                    *n += 1;
                }
            }
            for (d, (df, dr)) in dirs.iter().enumerate() {
                let (mut cf, mut cr) = (f + df, r + dr);
                while on_board(cf, cr) {
                    let n = &mut t.ray_len[s as usize][d];
                    t.rays[s as usize][d][*n as usize] = (cr * 8 + cf) as Square;
                    *n += 1;
                    cf += df;
                    cr += dr;
                }
            }
        }
        t
    })
}

fn near(a: Square, b: Square) -> bool {
    file_of(a).abs_diff(file_of(b)) <= 1 && rank_of(a).abs_diff(rank_of(b)) <= 1
}

fn center_distance(s: Square) -> i32 {
    let f = file_of(s) as i32;
    let r = rank_of(s) as i32;
    (3 - f).max(f - 4) + (3 - r).max(r - 4)
}

/// Static evaluation in centipawns from White's point of view.
pub fn evaluate(pos: &Position) -> i32 {
    if pos.insufficient_material() {
        return 0;
    }
    let t = tables();
    let board = &pos.board;

    // Pass 1: pawn files.
    let mut pawn_count = [[0i32; 8]; 2];
    let mut white_min_rank = [8i8; 8]; // lowest white pawn per file
    let mut black_max_rank = [-1i8; 8]; // highest black pawn per file
    for s in 0..64u8 {
        if let Some(p) = board[s as usize] {
            if p.kind == Kind::Pawn {
                let (f, r) = (file_of(s) as usize, rank_of(s) as i8);
                pawn_count[p.color as usize][f] += 1;
                match p.color {
                    Color::White => white_min_rank[f] = white_min_rank[f].min(r),
                    Color::Black => black_max_rank[f] = black_max_rank[f].max(r),
                }
            }
        }
    }

    let mut mg = [0i32; 2];
    let mut eg = [0i32; 2];
    let mut phase = 0;
    let mut bishops = [0; 2];
    let mut knights = [0; 2];
    let mut non_pawn = [0i32; 2];
    let mut pawns = [0i32; 2];
    let mut has_queen = [false; 2];
    // King-safety bookkeeping, indexed by the side whose king is attacked.
    let mut attack_units = [0i32; 2];
    let mut attackers = [0i32; 2];

    for s in 0..64u8 {
        let Some(p) = board[s as usize] else { continue };
        let c = p.color as usize;
        let k = p.kind as usize;
        let idx = table_index(s, p.color);
        mg[c] += MG_VALUE[k] + PST_MG[k][idx];
        eg[c] += EG_VALUE[k] + eg_pst(p.kind, idx);
        phase += PHASE_WEIGHT[k];
        let f = file_of(s) as usize;
        let r = rank_of(s) as i8;
        let enemy_king = pos.king_sq[1 - c];
        let own = |to: Square| board[to as usize].is_some_and(|q| q.color == p.color);

        match p.kind {
            Kind::Pawn => {
                pawns[c] += 1;
                let rel = if p.color == Color::White { r } else { 7 - r } as usize;
                let lo = f.saturating_sub(1);
                let hi = (f + 1).min(7);
                let isolated = (lo..=hi).all(|ff| ff == f || pawn_count[c][ff] == 0);
                if isolated {
                    mg[c] -= 10;
                    eg[c] -= 15;
                }
                let passed = (lo..=hi).all(|ff| match p.color {
                    Color::White => black_max_rank[ff] <= r,
                    Color::Black => white_min_rank[ff] >= r,
                });
                if passed {
                    mg[c] += PASSED_MG[rel];
                    eg[c] += PASSED_EG[rel];
                }
            }
            Kind::Knight => {
                knights[c] += 1;
                non_pawn[c] += MG_VALUE[k];
                let mut mobility = 0;
                let mut hits = 0;
                for &to in &t.knight[s as usize][..t.knight_len[s as usize] as usize] {
                    if !own(to) {
                        mobility += 1;
                        if near(to, enemy_king) {
                            hits += 1;
                        }
                    }
                }
                mg[c] += 4 * (mobility - 4);
                eg[c] += 4 * (mobility - 4);
                if hits > 0 {
                    attack_units[1 - c] += 2 * hits;
                    attackers[1 - c] += 1;
                }
            }
            Kind::Bishop | Kind::Rook | Kind::Queen => {
                non_pawn[c] += MG_VALUE[k];
                let (dirs, weight, (mob_mg, mob_eg), base) = match p.kind {
                    Kind::Bishop => {
                        bishops[c] += 1;
                        (4..8, 2, (5, 5), 6)
                    }
                    Kind::Rook => (0..4, 3, (2, 4), 7),
                    _ => {
                        has_queen[c] = true;
                        (0..8, 5, (1, 2), 13)
                    }
                };
                let mut mobility = 0;
                let mut hits = 0;
                for d in dirs {
                    for &to in &t.rays[s as usize][d][..t.ray_len[s as usize][d] as usize] {
                        if !own(to) {
                            mobility += 1;
                            if near(to, enemy_king) {
                                hits += 1;
                            }
                        }
                        if board[to as usize].is_some() {
                            break;
                        }
                    }
                }
                mg[c] += mob_mg * (mobility - base);
                eg[c] += mob_eg * (mobility - base);
                if hits > 0 {
                    attack_units[1 - c] += weight * hits;
                    attackers[1 - c] += 1;
                }
                if p.kind == Kind::Rook {
                    if pawn_count[c][f] == 0 && pawn_count[1 - c][f] == 0 {
                        mg[c] += 25;
                        eg[c] += 10;
                    } else if pawn_count[c][f] == 0 {
                        mg[c] += 12;
                        eg[c] += 6;
                    }
                }
            }
            Kind::King => {}
        }
    }

    for c in 0..2 {
        // Doubled pawns.
        for f in 0..8 {
            if pawn_count[c][f] > 1 {
                mg[c] -= 10 * (pawn_count[c][f] - 1);
                eg[c] -= 20 * (pawn_count[c][f] - 1);
            }
        }
        if bishops[c] >= 2 {
            mg[c] += 30;
            eg[c] += 50;
        }
        // King safety: several pieces hitting the squares around the king is dangerous.
        if attackers[c] >= 2 && has_queen[1 - c] {
            mg[c] -= (attack_units[c] * attack_units[c] / 2).min(450);
        }
        // Pawn shield in front of a king on its first two ranks.
        let ks = pos.king_sq[c];
        let color = if c == 0 { Color::White } else { Color::Black };
        let rel_rank = if color == Color::White { rank_of(ks) } else { 7 - rank_of(ks) };
        if rel_rank <= 1 {
            let kf = file_of(ks) as i8;
            let dir: i8 = if color == Color::White { 1 } else { -1 };
            for ff in (kf - 1).max(0)..=(kf + 1).min(7) {
                let pawn_at = |dr: i8| {
                    let rr = rank_of(ks) as i8 + dir * dr;
                    (0..8).contains(&rr) && board[(rr * 8 + ff) as usize] == Some(Piece::new(color, Kind::Pawn))
                };
                mg[c] += if pawn_at(1) {
                    12
                } else if pawn_at(2) {
                    6
                } else {
                    -12
                };
            }
        }
    }
    mg[pos.side_to_move as usize] += 10; // tempo

    let phase = phase.min(24);
    let mg_score = mg[0] - mg[1];
    let eg_score = eg[0] - eg[1];
    let mut score = (mg_score * phase + eg_score * (24 - phase)) / 24;

    // Endgame knowledge.
    let (strong, weak) = if score > 0 { (0, 1) } else { (1, 0) };
    if pawns[strong] == 0 {
        if non_pawn[strong] - non_pawn[weak] <= 400 {
            score /= 4; // e.g. rook vs minor piece: drawish
        } else if knights[strong] == 2 && non_pawn[strong] == 2 * MG_VALUE[1] && non_pawn[weak] == 0 {
            score /= 8; // two knights can't force mate
        }
    }
    if pawns[weak] == 0 && non_pawn[weak] == 0 && non_pawn[strong] >= MG_VALUE[3] {
        // Mop-up: drive the lone king to the edge and bring our king closer.
        let wk = pos.king_sq[weak];
        let sk = pos.king_sq[strong];
        let king_dist = file_of(wk).abs_diff(file_of(sk)) as i32 + rank_of(wk).abs_diff(rank_of(sk)) as i32;
        let bonus = 10 * center_distance(wk) + 4 * (14 - king_dist);
        score += if strong == 0 { bonus } else { -bonus };
    }
    score
}

fn evaluate_relative(pos: &Position) -> i32 {
    let e = evaluate(pos);
    if pos.side_to_move == Color::White { e } else { -e }
}

// ------------------------------------------------------------------------- scores

/// An evaluation from White's point of view.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Score {
    /// Centipawns (100 = one pawn).
    Cp(i32),
    /// Forced mate in this many moves: positive means White mates, negative means Black mates.
    Mate(i32),
}

impl Score {
    fn from_relative(score: i32, side: Color) -> Score {
        let white = if side == Color::White { score } else { -score };
        if white.abs() >= MATE_THRESHOLD {
            let plies = MATE - white.abs();
            let moves = (plies + 1) / 2;
            Score::Mate(if white > 0 { moves.max(1) } else { -moves.max(1) })
        } else {
            Score::Cp(white)
        }
    }

    /// Convert a side-to-move-relative UCI score ("cp N" / "mate N") to White's view.
    pub fn from_uci(kind: &str, value: i32, side: Color) -> Option<Score> {
        let flip = if side == Color::White { 1 } else { -1 };
        match kind {
            "cp" => Some(Score::Cp(value * flip)),
            // "mate 0" means the side to move is already mated.
            "mate" if value == 0 => Some(Score::Mate(-flip)),
            "mate" => Some(Score::Mate(value * flip)),
            _ => None,
        }
    }

    /// How much of the bar belongs to White, 0.0..=1.0.
    pub fn white_share(&self) -> f32 {
        match *self {
            Score::Mate(n) => {
                if n > 0 {
                    1.0
                } else {
                    0.0
                }
            }
            Score::Cp(cp) => {
                // Logistic mapping from centipawns to winning chances.
                let w = 2.0 / (1.0 + (-0.00368208 * cp as f32).exp()) - 1.0;
                (0.5 + 0.5 * w).clamp(0.0, 1.0)
            }
        }
    }

    pub fn white_is_better(&self) -> bool {
        match *self {
            Score::Mate(n) => n > 0,
            Score::Cp(cp) => cp >= 0,
        }
    }

    /// Short label without sign, e.g. "1.3" or "M4".
    pub fn short_label(&self) -> String {
        match *self {
            Score::Mate(n) => format!("M{}", n.abs()),
            Score::Cp(cp) => format!("{:.1}", cp.abs() as f32 / 100.0),
        }
    }

    /// Signed label, e.g. "+1.32", "-0.40", "#3", "#-2".
    pub fn label(&self) -> String {
        match *self {
            Score::Mate(n) => format!("#{n}"),
            Score::Cp(cp) => format!("{}{:.2}", if cp >= 0 { "+" } else { "-" }, cp.abs() as f32 / 100.0),
        }
    }
}

/// One line of an analysis: its score (White's point of view) and the moves from the analysed
/// position, best first.
#[derive(Clone, Debug, PartialEq)]
pub struct PvLine {
    pub score: Score,
    pub moves: Vec<Move>,
}

#[derive(Clone, Debug)]
pub struct Analysis {
    pub position: Position,
    pub depth: u32,
    /// The best line's score and first move.
    pub score: Score,
    pub best: Option<Move>,
    /// The top lines, best first (at most `ANALYSIS_LINES`; empty when there is no legal move).
    pub lines: Vec<PvLine>,
    pub finished: bool,
}

impl Analysis {
    /// The lines with distinct first moves, best first. (While Stockfish moves to a new depth,
    /// a new best line can briefly repeat a line from the previous depth.)
    pub fn distinct_lines(&self) -> Vec<&PvLine> {
        let mut out: Vec<&PvLine> = Vec::new();
        for line in &self.lines {
            if !line.moves.is_empty() && out.iter().all(|o| o.moves[0] != line.moves[0]) {
                out.push(line);
            }
        }
        out
    }
}

// ------------------------------------------------------------------------- hashing

const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

const ZOBRIST_LEN: usize = 12 * 64 + 1 + 16 + 64;
const ZOBRIST: [u64; ZOBRIST_LEN] = {
    let mut table = [0u64; ZOBRIST_LEN];
    let mut i = 0;
    while i < ZOBRIST_LEN {
        table[i] = splitmix64((i as u64).wrapping_mul(0x2545_F491_4F6C_DD1D).wrapping_add(1));
        i += 1;
    }
    table
};

pub fn zobrist(pos: &Position) -> u64 {
    let mut h = 0;
    for s in 0..64usize {
        if let Some(p) = pos.board[s] {
            h ^= ZOBRIST[(p.color as usize * 6 + p.kind as usize) * 64 + s];
        }
    }
    if pos.side_to_move == Color::Black {
        h ^= ZOBRIST[12 * 64];
    }
    h ^= ZOBRIST[12 * 64 + 1 + pos.castling as usize];
    if let Some(ep) = pos.en_passant {
        h ^= ZOBRIST[12 * 64 + 17 + ep as usize];
    }
    h
}

/// Replay a game and return the hash keys of every position before the final one,
/// plus the final position.
pub fn history_keys(start: &Position, moves: &[Move]) -> (Vec<u64>, Position) {
    let mut pos = *start;
    let mut keys = Vec::with_capacity(moves.len());
    for &m in moves {
        keys.push(zobrist(&pos));
        pos.make_move(m);
    }
    (keys, pos)
}

// ------------------------------------------------------------------------- search

const TT_SIZE: usize = 1 << 21;
const FLAG_EXACT: u8 = 0;
const FLAG_LOWER: u8 = 1;
const FLAG_UPPER: u8 = 2;

#[derive(Copy, Clone, Default)]
struct TtEntry {
    key: u64,
    best: Option<Move>,
    score: i32,
    depth: i8,
    flag: u8,
}

// Mate scores are stored relative to the node so they stay correct at other plies.
fn score_to_tt(s: i32, ply: usize) -> i32 {
    if s >= MATE_THRESHOLD {
        s + ply as i32
    } else if s <= -MATE_THRESHOLD {
        s - ply as i32
    } else {
        s
    }
}

fn score_from_tt(s: i32, ply: usize) -> i32 {
    if s >= MATE_THRESHOLD {
        s - ply as i32
    } else if s <= -MATE_THRESHOLD {
        s + ply as i32
    } else {
        s
    }
}

fn has_non_pawn_material(pos: &Position, color: Color) -> bool {
    pos.board
        .iter()
        .flatten()
        .any(|p| p.color == color && !matches!(p.kind, Kind::Pawn | Kind::King))
}

pub struct Searcher {
    tt: Vec<TtEntry>,
    killers: [[Option<Move>; 2]; MAX_PLY + 1],
    history: Box<[[[i32; 64]; 64]; 2]>,
    /// Keys of the positions leading to the current node (game history, then search path).
    path: Vec<u64>,
    pub nodes: u64,
    stopped: bool,
    root_best: Option<Move>,
    /// Root moves skipped by the search: the lines already found at this depth (multi-PV).
    excluded: Vec<Move>,
    /// How many lines `run` reports (1 for the bots; `ANALYSIS_LINES` for the analysis).
    pub lines: usize,
}

impl Default for Searcher {
    fn default() -> Self {
        Searcher::new()
    }
}

impl Searcher {
    pub fn new() -> Searcher {
        Searcher {
            tt: vec![TtEntry::default(); TT_SIZE],
            killers: [[None; 2]; MAX_PLY + 1],
            history: Box::new([[[0; 64]; 64]; 2]),
            path: Vec::new(),
            nodes: 0,
            stopped: false,
            root_best: None,
            excluded: Vec::new(),
            lines: 1,
        }
    }

    /// Iterative deepening. `history` holds the keys of the game's earlier positions
    /// (for repetition detection). Calls `report` after each completed depth and once
    /// more, with `finished: true`, when the search ends (unless it was aborted).
    pub fn run(
        &mut self,
        pos: Position,
        history: &[u64],
        max_depth: u32,
        time: Duration,
        abort: &dyn Fn() -> bool,
        report: &mut dyn FnMut(Analysis),
    ) -> Option<Analysis> {
        let deadline = Instant::now() + time;
        let should_stop = || abort() || Instant::now() >= deadline;
        self.nodes = 0;
        self.stopped = false;
        self.killers = [[None; 2]; MAX_PLY + 1];
        for side in self.history.iter_mut() {
            for row in side.iter_mut() {
                for h in row.iter_mut() {
                    *h /= 8; // age history from the previous search
                }
            }
        }
        self.path.clear();
        self.path.extend_from_slice(history);

        let mut last: Option<Analysis> = None;
        let mut prev_score = 0;
        let wanted = self.lines.clamp(1, pos.legal_moves().len().max(1));
        'deepen: for depth in 1..=max_depth.min(MAX_PLY as u32 - 4) {
            self.excluded.clear();
            self.root_best = None;
            let mut score;
            if depth >= 4 {
                // Aspiration window around the previous score, widened on failure.
                let mut delta = 30;
                let mut alpha = (prev_score - delta).max(-INF);
                let mut beta = (prev_score + delta).min(INF);
                loop {
                    score = self.negamax(&pos, depth as i32, 0, alpha, beta, true, true, &should_stop);
                    if self.stopped {
                        break;
                    }
                    if score <= alpha {
                        alpha = (alpha - delta).max(-INF);
                    } else if score >= beta {
                        beta = (beta + delta).min(INF);
                    } else {
                        break;
                    }
                    delta *= 2;
                }
            } else {
                score = self.negamax(&pos, depth as i32, 0, -INF, INF, true, true, &should_stop);
            }
            if self.stopped {
                break;
            }
            prev_score = score;
            // The best line, then (multi-PV) the best of the remaining root moves, again and again.
            let mut found: Vec<(i32, Vec<Move>)> = Vec::new();
            if let Some(m) = self.root_best {
                found.push((score, self.pv_from(&pos, m)));
            }
            while found.len() < wanted && !found.is_empty() {
                self.excluded.push(found[found.len() - 1].1[0]);
                self.root_best = None;
                let s = self.negamax(&pos, depth as i32, 0, -INF, INF, true, true, &should_stop);
                if self.stopped {
                    break 'deepen;
                }
                let Some(m) = self.root_best else { break };
                found.push((s, self.pv_from(&pos, m)));
            }
            self.excluded.clear();
            found.sort_by_key(|(s, _)| -s);
            let lines: Vec<PvLine> = found
                .into_iter()
                .map(|(s, moves)| PvLine { score: Score::from_relative(s, pos.side_to_move), moves })
                .collect();
            let analysis = Analysis {
                position: pos,
                depth,
                score: lines.first().map_or(Score::from_relative(score, pos.side_to_move), |l| l.score),
                best: lines.first().map(|l| l.moves[0]),
                lines,
                finished: false,
            };
            report(analysis.clone());
            let forced_mate = matches!(analysis.score, Score::Mate(n) if (n.abs() * 2) as u32 + 2 <= depth);
            last = Some(analysis);
            if forced_mate || last.as_ref().is_some_and(|a| a.best.is_none()) {
                break;
            }
        }
        if abort() {
            return None;
        }
        if let Some(a) = &mut last {
            a.finished = true;
            report(a.clone());
        }
        last
    }

    /// Score every legal move with a full-window search `depth` plies deep (the move
    /// itself counts as one), in centipawns from the mover's point of view. Used by the
    /// weaker bots, which pick among the scored moves rather than always the best one.
    pub fn score_moves(&mut self, pos: &Position, history: &[u64], depth: u32) -> Vec<(Move, i32)> {
        self.nodes = 0;
        self.stopped = false;
        self.path.clear();
        self.path.extend_from_slice(history);
        let key = zobrist(pos);
        let never = || false;
        let mut moves = Vec::with_capacity(48);
        pos.generate(&mut moves, false);
        let mut scored = Vec::with_capacity(moves.len());
        for m in moves {
            let Some(next) = pos.play_if_legal(m) else { continue };
            self.path.push(key);
            let score = -self.negamax(&next, depth.max(1) as i32 - 1, 1, -INF, INF, true, true, &never);
            self.path.pop();
            scored.push((m, score));
        }
        scored
    }

    /// The line starting with `first` from `pos`: `first`, then the transposition table's best
    /// moves, up to `PV_LEN` moves (and never into a repeated position).
    fn pv_from(&self, pos: &Position, first: Move) -> Vec<Move> {
        let mut moves = vec![first];
        let Some(mut p) = pos.play_if_legal(first) else { return moves };
        let mut seen = vec![zobrist(pos)];
        while moves.len() < PV_LEN {
            let key = zobrist(&p);
            if seen.contains(&key) {
                break;
            }
            seen.push(key);
            let entry = self.tt[key as usize & (TT_SIZE - 1)];
            let Some(next) = entry.best.filter(|_| entry.key == key).and_then(|m| p.play_if_legal(m).map(|n| (m, n)))
            else {
                break;
            };
            moves.push(next.0);
            p = next.1;
        }
        moves
    }

    fn check_stop(&mut self, should_stop: &dyn Fn() -> bool) -> bool {
        if !self.stopped && self.nodes & 2047 == 0 && should_stop() {
            self.stopped = true;
        }
        self.stopped
    }

    /// Has this position occurred before, since the last capture or pawn move?
    fn is_repetition(&self, key: u64, halfmove_clock: u32) -> bool {
        let n = self.path.len();
        let limit = (halfmove_clock as usize).min(n);
        (2..=limit).step_by(2).any(|d| self.path[n - d] == key)
    }

    fn move_score(&self, pos: &Position, m: Move, tt_move: Option<Move>, ply: usize) -> i32 {
        if Some(m) == tt_move {
            return 10_000_000;
        }
        if pos.is_capture(m) {
            let victim = pos.piece_at(m.to).map_or(Kind::Pawn, |p| p.kind) as i32; // en passant: pawn
            let attacker = pos.piece_at(m.from).map_or(0, |p| p.kind as i32);
            return 1_000_000 + victim * 100 - attacker + if m.promotion == Some(Kind::Queen) { 5_000 } else { 0 };
        }
        if let Some(k) = m.promotion {
            return if k == Kind::Queen { 950_000 } else { -1_000 + k as i32 };
        }
        let killers = &self.killers[ply.min(MAX_PLY)];
        if killers[0] == Some(m) {
            return 900_000;
        }
        if killers[1] == Some(m) {
            return 800_000;
        }
        self.history[pos.side_to_move as usize][m.from as usize][m.to as usize]
    }

    /// Pick the best-scored remaining move (lazy selection sort: cheap when we cut off early).
    fn pick(moves: &mut [Move], scores: &mut [i32], i: usize) -> Move {
        let mut best = i;
        for j in i + 1..moves.len() {
            if scores[j] > scores[best] {
                best = j;
            }
        }
        moves.swap(i, best);
        scores.swap(i, best);
        moves[i]
    }

    #[allow(clippy::too_many_arguments)]
    fn negamax(
        &mut self,
        pos: &Position,
        mut depth: i32,
        ply: usize,
        mut alpha: i32,
        mut beta: i32,
        pv_node: bool,
        allow_null: bool,
        should_stop: &dyn Fn() -> bool,
    ) -> i32 {
        if self.check_stop(should_stop) {
            return 0;
        }
        self.nodes += 1;
        let key = zobrist(pos);

        if ply > 0 {
            if self.is_repetition(key, pos.halfmove_clock) || pos.insufficient_material() {
                return 0;
            }
            // Mate distance pruning.
            alpha = alpha.max(-MATE + ply as i32);
            beta = beta.min(MATE - ply as i32 - 1);
            if alpha >= beta {
                return alpha;
            }
        }

        let in_check = pos.in_check();
        if in_check {
            depth += 1;
        }
        if depth <= 0 {
            return self.quiesce(pos, ply, alpha, beta, should_stop);
        }
        if ply >= MAX_PLY - 1 {
            return evaluate_relative(pos);
        }

        // Transposition table.
        let slot = key as usize & (TT_SIZE - 1);
        let entry = self.tt[slot];
        let mut tt_move = None;
        if entry.key == key {
            tt_move = entry.best;
            if !pv_node && entry.depth as i32 >= depth {
                let s = score_from_tt(entry.score, ply);
                match entry.flag {
                    FLAG_EXACT => return s,
                    FLAG_LOWER if s >= beta => return s,
                    FLAG_UPPER if s <= alpha => return s,
                    _ => {}
                }
            }
        }

        let static_eval = if in_check { -INF } else { evaluate_relative(pos) };

        if !pv_node && !in_check && beta.abs() < MATE_THRESHOLD {
            // Reverse futility pruning: far above beta near the leaves.
            if depth <= 5 && static_eval - 85 * depth >= beta {
                return static_eval;
            }
            // Null move pruning: if passing still beats beta, this node is very likely a cut-node.
            if allow_null && depth >= 3 && static_eval >= beta && has_non_pawn_material(pos, pos.side_to_move) {
                let r = 3 + depth / 6;
                let mut null = *pos;
                null.side_to_move = pos.side_to_move.opposite();
                null.en_passant = None;
                null.halfmove_clock = 0; // repetitions can't span a null move
                self.path.push(key);
                let score = -self.negamax(&null, depth - 1 - r, ply + 1, -beta, -beta + 1, false, false, should_stop);
                self.path.pop();
                if self.stopped {
                    return 0;
                }
                if score >= beta {
                    return if score >= MATE_THRESHOLD { beta } else { score };
                }
            }
        }

        let mut moves = Vec::with_capacity(48);
        pos.generate(&mut moves, false);
        let mut scores: Vec<i32> = moves.iter().map(|&m| self.move_score(pos, m, tt_move, ply)).collect();

        // Futility pruning: quiet moves can't raise a hopeless score near the leaves.
        let futile = !pv_node && !in_check && depth <= 2 && static_eval + 110 + 160 * depth <= alpha;

        let original_alpha = alpha;
        let mut best = -INF;
        let mut best_move = None;
        let mut legal = 0;
        for i in 0..moves.len() {
            let m = Self::pick(&mut moves, &mut scores, i);
            if ply == 0 && self.excluded.contains(&m) {
                continue;
            }
            let Some(next) = pos.play_if_legal(m) else { continue };
            legal += 1;
            let quiet = !pos.is_capture(m) && m.promotion.is_none();
            let gives_check = next.in_check();
            if futile && quiet && !gives_check && legal > 1 {
                continue;
            }

            self.path.push(key);
            let score = if legal == 1 {
                -self.negamax(&next, depth - 1, ply + 1, -beta, -alpha, pv_node, true, should_stop)
            } else {
                // Late move reductions for quiet moves ordered late.
                let mut r = 0;
                if depth >= 3 && quiet && !in_check && !gives_check && legal > 3 && scores[i] < 800_000 {
                    r = 1 + (legal > 8) as i32 + (depth >= 8) as i32;
                    if pv_node {
                        r -= 1;
                    }
                    r = r.clamp(0, depth - 2);
                }
                let mut s = -self.negamax(&next, depth - 1 - r, ply + 1, -alpha - 1, -alpha, false, true, should_stop);
                if s > alpha && r > 0 {
                    s = -self.negamax(&next, depth - 1, ply + 1, -alpha - 1, -alpha, false, true, should_stop);
                }
                if s > alpha && s < beta {
                    s = -self.negamax(&next, depth - 1, ply + 1, -beta, -alpha, true, true, should_stop);
                }
                s
            };
            self.path.pop();
            if self.stopped {
                return 0;
            }

            if score > best {
                best = score;
                best_move = Some(m);
                if ply == 0 {
                    self.root_best = Some(m);
                }
            }
            if score > alpha {
                alpha = score;
            }
            if alpha >= beta {
                if quiet {
                    let k = &mut self.killers[ply.min(MAX_PLY)];
                    if k[0] != Some(m) {
                        k[1] = k[0];
                        k[0] = Some(m);
                    }
                    let h = &mut self.history[pos.side_to_move as usize][m.from as usize][m.to as usize];
                    *h = (*h + depth * depth).min(700_000);
                }
                break;
            }
        }

        if legal == 0 {
            return if in_check { -MATE + ply as i32 } else { 0 };
        }

        let flag = if best <= original_alpha {
            FLAG_UPPER
        } else if best >= beta {
            FLAG_LOWER
        } else {
            FLAG_EXACT
        };
        // A root search with moves left out is not the position's real result.
        if ply > 0 || self.excluded.is_empty() {
            self.tt[slot] = TtEntry { key, best: best_move, score: score_to_tt(best, ply), depth: depth.min(127) as i8, flag };
        }
        best
    }

    /// Search captures and promotions until the position is quiet (all moves when in check).
    fn quiesce(&mut self, pos: &Position, ply: usize, mut alpha: i32, beta: i32, should_stop: &dyn Fn() -> bool) -> i32 {
        if self.check_stop(should_stop) {
            return 0;
        }
        self.nodes += 1;
        if ply >= MAX_PLY - 1 {
            return evaluate_relative(pos);
        }

        let in_check = pos.in_check();
        let stand_pat = if in_check { -INF } else { evaluate_relative(pos) };
        if stand_pat >= beta {
            return stand_pat;
        }
        alpha = alpha.max(stand_pat);

        let mut moves = Vec::with_capacity(16);
        pos.generate(&mut moves, !in_check);
        let mut scores: Vec<i32> = moves.iter().map(|&m| self.move_score(pos, m, None, ply)).collect();
        let mut best = stand_pat;
        let mut legal = 0;
        for i in 0..moves.len() {
            let m = Self::pick(&mut moves, &mut scores, i);
            if !in_check {
                // Under-promotions are almost never better than queening.
                if matches!(m.promotion, Some(k) if k != Kind::Queen) {
                    continue;
                }
                // Delta pruning: even winning this piece can't bring us back to alpha.
                if m.promotion.is_none() {
                    let victim = pos.piece_at(m.to).map_or(Kind::Pawn, |p| p.kind) as usize;
                    if stand_pat + MG_VALUE[victim].max(EG_VALUE[victim]) + 200 < alpha {
                        continue;
                    }
                }
            }
            let Some(next) = pos.play_if_legal(m) else { continue };
            legal += 1;
            let score = -self.quiesce(&next, ply + 1, -beta, -alpha, should_stop);
            if self.stopped {
                return 0;
            }
            if score > best {
                best = score;
            }
            if score >= beta {
                return score;
            }
            alpha = alpha.max(score);
        }
        if in_check && legal == 0 {
            return -MATE + ply as i32;
        }
        best
    }
}

// ------------------------------------------------------------------------- background analysis

struct Job {
    generation: u64,
    position: Position,
    history: Vec<u64>,
}

/// Runs the built-in engine on a background thread. A new position aborts the old search.
pub struct BuiltinAnalyzer {
    generation: Arc<AtomicU64>,
    jobs: Sender<Job>,
    latest: Arc<Mutex<Option<Analysis>>>,
}

impl Default for BuiltinAnalyzer {
    fn default() -> Self {
        BuiltinAnalyzer::new()
    }
}

impl BuiltinAnalyzer {
    pub fn new() -> BuiltinAnalyzer {
        let generation = Arc::new(AtomicU64::new(0));
        let latest: Arc<Mutex<Option<Analysis>>> = Arc::new(Mutex::new(None));
        let (jobs, rx) = mpsc::channel::<Job>();

        let thread_generation = generation.clone();
        let thread_latest = latest.clone();
        thread::Builder::new()
            .name("analysis".into())
            .spawn(move || {
                let mut searcher = Searcher::new();
                searcher.lines = ANALYSIS_LINES;
                while let Ok(mut job) = rx.recv() {
                    // Skip straight to the newest position if several queued up.
                    while let Ok(newer) = rx.try_recv() {
                        job = newer;
                    }
                    let g = job.generation;
                    let abort = || thread_generation.load(Ordering::Relaxed) != g;
                    let mut publish = |a: Analysis| {
                        if thread_generation.load(Ordering::Relaxed) == g {
                            *thread_latest.lock().unwrap() = Some(a);
                        }
                    };
                    searcher.run(job.position, &job.history, MAX_DEPTH, THINK_TIME, &abort, &mut publish);
                }
            })
            .expect("spawn analysis thread");

        BuiltinAnalyzer { generation, jobs, latest }
    }

    /// Start analysing the position reached by `moves` from `start` (cancels any analysis in progress).
    pub fn analyze(&self, start: &Position, moves: &[Move]) {
        let (history, position) = history_keys(start, moves);
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        *self.latest.lock().unwrap() = None;
        let _ = self.jobs.send(Job { generation, position, history });
    }

    /// Stop analysing without starting anything new.
    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        *self.latest.lock().unwrap() = None;
    }

    /// Deepest completed result for the current position, if any yet.
    pub fn latest(&self) -> Option<Analysis> {
        self.latest.lock().unwrap().clone()
    }
}

/// Synchronous search, mainly for tests.
#[cfg(test)]
pub fn search(pos: &Position, max_depth: u32, time: Duration) -> Option<Analysis> {
    Searcher::new().run(*pos, &[], max_depth, time, &|| false, &mut |_| {})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::to_san;
    use crate::position::START_FEN;

    fn analyse(fen: &str, depth: u32) -> Analysis {
        let pos = Position::from_fen(fen).unwrap();
        search(&pos, depth, Duration::from_secs(60)).unwrap()
    }

    fn best_san(fen: &str, depth: u32) -> String {
        let a = analyse(fen, depth);
        to_san(&a.position, a.best.unwrap())
    }

    fn analyse_lines(fen: &str, depth: u32) -> Analysis {
        let pos = Position::from_fen(fen).unwrap();
        let mut searcher = Searcher::new();
        searcher.lines = ANALYSIS_LINES;
        searcher.run(pos, &[], depth, Duration::from_secs(60), &|| false, &mut |_| {}).unwrap()
    }

    #[test]
    fn multipv_reports_distinct_sorted_lines() {
        let a = analyse_lines(START_FEN, 6);
        assert_eq!(a.lines.len(), ANALYSIS_LINES);
        assert_eq!(a.distinct_lines().len(), ANALYSIS_LINES, "first moves must differ");
        assert_eq!(a.best, Some(a.lines[0].moves[0]));
        assert_eq!(a.score, a.lines[0].score);
        for w in a.lines.windows(2) {
            assert!(w[0].score.white_share() >= w[1].score.white_share(), "lines sorted best first: {:?}", a.lines);
        }
        // Every line is a legal sequence from the position.
        for line in &a.lines {
            let mut p = a.position;
            for &m in &line.moves {
                p = p.play_if_legal(m).expect("legal pv move");
            }
        }
        // White wins the queen: that line comes first, well ahead of the others.
        let a = analyse_lines("4k3/8/8/3q4/8/8/8/3RK3 w - - 0 1", 5);
        assert_eq!(to_san(&a.position, a.best.unwrap()), "Rxd5");
        assert_eq!(a.lines.len(), ANALYSIS_LINES);
        // Only one legal move: one line. Checkmated: no lines.
        assert_eq!(analyse_lines("k7/8/8/8/8/8/1q6/K7 w - - 0 1", 4).lines.len(), 1);
        let mated = analyse_lines("k7/8/8/8/8/8/1q6/1q5K w - - 0 1", 3);
        assert!(mated.lines.is_empty() || mated.best.is_none());
    }

    #[test]
    fn single_line_search_is_unchanged() {
        // The bots search one line; it still carries its continuation.
        let a = analyse(START_FEN, 5);
        assert_eq!(a.lines.len(), 1);
        assert_eq!(a.best, Some(a.lines[0].moves[0]));
    }

    #[test]
    fn noisy_generation_matches_filtered_full_generation() {
        for fen in [
            START_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "rnbqkbnr/ppp1pppp/8/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq d6 0 3",
        ] {
            let pos = Position::from_fen(fen).unwrap();
            let mut all = Vec::new();
            pos.generate(&mut all, false);
            let mut noisy = Vec::new();
            pos.generate(&mut noisy, true);
            let expected: Vec<Move> =
                all.into_iter().filter(|&m| pos.is_capture(m) || m.promotion.is_some()).collect();
            assert_eq!(noisy, expected, "{fen}");
        }
    }

    #[test]
    fn start_position_is_roughly_equal() {
        let a = analyse(START_FEN, 6);
        match a.score {
            Score::Cp(cp) => assert!(cp.abs() < 60, "start eval {cp}"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn evaluation_is_symmetric() {
        // Mirroring the board and swapping colors must negate the evaluation.
        let pairs = [
            (
                "r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4",
                "rnbqk2r/pppp1ppp/5n2/2b1p3/4P3/2N2N2/PPPP1PPP/R1BQKB1R b KQkq - 4 4",
            ),
            ("8/5k2/3p4/1p1Pp2p/pP2Pp1P/P4P1K/8/8 b - - 0 1", "8/8/p4p1k/Pp2pP1p/1P1pP2P/3P4/5K2/8 w - - 0 1"),
        ];
        for (a, b) in pairs {
            let a = Position::from_fen(a).unwrap();
            let b = Position::from_fen(b).unwrap();
            assert_eq!(evaluate(&a), -evaluate(&b));
        }
    }

    #[test]
    fn finds_mate_in_one() {
        let fen = "6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1";
        assert_eq!(best_san(fen, 4), "Ra8#");
        assert_eq!(analyse(fen, 4).score, Score::Mate(1));
    }

    #[test]
    fn black_mates_are_negative() {
        let fen = "r5k1/5ppp/8/8/8/8/5PPP/6K1 b - - 0 1";
        assert_eq!(best_san(fen, 4), "Ra1#");
        assert_eq!(analyse(fen, 4).score, Score::Mate(-1));
    }

    #[test]
    fn finds_mate_in_two() {
        let fen = "6k1/8/8/8/8/8/R7/1R4K1 w - - 0 1";
        let a = analyse(fen, 8);
        assert_eq!(a.score, Score::Mate(2), "best {}", to_san(&a.position, a.best.unwrap()));
    }

    #[test]
    fn finds_king_and_queen_mate() {
        // KQ vs K from a random-ish position: must find a forced mate.
        let fen = "8/8/8/4k3/8/8/8/KQ6 w - - 0 1";
        let a = search(&Position::from_fen(fen).unwrap(), 64, Duration::from_secs(10)).unwrap();
        assert!(matches!(a.score, Score::Mate(n) if n > 0) || matches!(a.score, Score::Cp(cp) if cp > 900), "{:?}", a.score);
    }

    #[test]
    fn grabs_hanging_queen() {
        let fen = "rnb1kbnr/pppp1ppp/8/4p1q1/3P4/2N5/PPP1PPPP/R1BQKBNR w KQkq - 0 1";
        assert_eq!(best_san(fen, 6), "Bxg5");
        assert!(matches!(analyse(fen, 6).score, Score::Cp(cp) if cp > 600));
    }

    #[test]
    fn tactics() {
        let cases = [
            // Knight fork of king and queen.
            ("2q1k3/8/8/8/4N3/8/8/4K3 w - - 0 1", "Nd6+"),
            // Back-rank mate.
            ("4r1k1/5ppp/8/8/8/8/5PPP/3QR1K1 w - - 0 1", "Rxe8#"),
            // Scholar's mate.
            ("r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4", "Qxf7#"),
        ];
        for (fen, best) in cases {
            assert_eq!(best_san(fen, 8), best, "{fen}");
        }
    }

    #[test]
    fn repetition_detection() {
        let start = Position::from_fen("k7/8/8/8/8/8/8/KQ6 w - - 0 1").unwrap();
        let key = zobrist(&start);
        let mut s = Searcher::new();
        s.path = vec![key, 1, key, 2];
        assert!(s.is_repetition(key, 10));
        assert!(!s.is_repetition(key, 1));
    }

    #[test]
    fn repetition_in_game_history_is_seen() {
        // Black is a rook down; the knights have been shuffling and ...Ng8 repeats the
        // start-of-shuffle position. The history-aware search should grab the draw.
        let mut game =
            crate::game::Game::from_fen("rnbqkbn1/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQq - 0 1").unwrap();
        for m in ["Nf3", "Nf6", "Ng1", "Ng8", "Nf3", "Nf6", "Ng1"] {
            game.play_text(m).unwrap();
        }
        let (keys, pos) = history_keys(game.start_position(), game.moves());
        let mut s = Searcher::new();
        let a = s.run(pos, &keys, 6, Duration::from_secs(10), &|| false, &mut |_| {}).unwrap();
        assert_eq!(to_san(&pos, a.best.unwrap()), "Ng8");
        assert_eq!(a.score, Score::Cp(0));
    }

    #[test]
    fn rook_vs_bishop_is_drawish() {
        let a = evaluate(&Position::from_fen("8/8/3bk3/8/8/3RK3/8/8 w - - 0 1").unwrap());
        assert!(a.abs() < 80, "{a}");
    }

    #[test]
    fn score_labels_and_share() {
        assert_eq!(Score::Cp(132).label(), "+1.32");
        assert_eq!(Score::Cp(-40).label(), "-0.40");
        assert_eq!(Score::Mate(-2).label(), "#-2");
        assert_eq!(Score::Cp(0).white_share(), 0.5);
        assert!(Score::Cp(300).white_share() > 0.7);
        assert!(Score::Cp(-300).white_share() < 0.3);
        assert_eq!(Score::Mate(3).white_share(), 1.0);
        assert_eq!(Score::from_uci("cp", 50, Color::Black), Some(Score::Cp(-50)));
        assert_eq!(Score::from_uci("mate", 3, Color::Black), Some(Score::Mate(-3)));
        assert_eq!(Score::from_uci("mate", 0, Color::White), Some(Score::Mate(-1)));
    }

    #[test]
    fn background_analyzer_reports() {
        let an = BuiltinAnalyzer::new();
        let pos = Position::from_fen("6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1").unwrap();
        an.analyze(&pos, &[]);
        let start = Instant::now();
        loop {
            if let Some(a) = an.latest() {
                if a.score == Score::Mate(1) {
                    break;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(5), "no result");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use crate::engine_old;
    use crate::game::Game;

    /// `cargo test --release bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench() {
        let fens = [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "r1bq1rk1/pp2bppp/2n1pn2/3p4/2PP4/2N1PN2/PP2BPPP/R2QKB1R w KQ - 0 8",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        ];
        let mut total_nodes = 0;
        let start = Instant::now();
        for fen in fens {
            let pos = Position::from_fen(fen).unwrap();
            let mut s = Searcher::new();
            let t = Instant::now();
            let a = s.run(pos, &[], 64, Duration::from_secs(3), &|| false, &mut |_| {}).unwrap();
            total_nodes += s.nodes;
            println!("{fen}\n  depth {} score {:?} nodes {} time {:?}", a.depth, a.score, s.nodes, t.elapsed());
        }
        let el = start.elapsed().as_secs_f64();
        println!("TOTAL nodes {total_nodes} time {el:.2}s nps {:.0}", total_nodes as f64 / el);
    }

    const OPENINGS: [&str; 16] = [
        "e4 e5 Nf3 Nc6 Bb5 a6",
        "e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3",
        "d4 d5 c4 e6 Nc3 Nf6",
        "d4 Nf6 c4 g6 Nc3 Bg7 e4 d6",
        "e4 e6 d4 d5 Nc3 Bb4",
        "e4 c6 d4 d5 e5 Bf5",
        "c4 e5 Nc3 Nf6 g3",
        "Nf3 d5 g3 Nf6 Bg2 c6 O-O",
        "e4 e5 Nf3 Nc6 Bc4 Bc5 c3 Nf6",
        "d4 Nf6 c4 e6 Nc3 Bb4 e3",
        "e4 d5 exd5 Qxd5 Nc3 Qa5",
        "d4 d5 Bf4 Nf6 e3 c5",
        "e4 c5 Nc3 Nc6 g3 g6 Bg2 Bg7",
        "d4 f5 g3 Nf6 Bg2 e6",
        "e4 e5 Nf3 Nf6 Nxe5 d6 Nf3 Nxe4",
        "c4 c5 Nc3 Nc6 g3 g6 Bg2 Bg7",
    ];

    /// Plays the new engine against the previous version from each opening with both colors.
    /// `MATCH_MS=100 cargo test --release engine_match -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn engine_match() {
        let move_time = Duration::from_millis(
            std::env::var("MATCH_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(100),
        );
        let mut handles = Vec::new();
        for (i, opening) in OPENINGS.iter().enumerate() {
            for new_is_white in [true, false] {
                handles.push(thread::spawn(move || {
                    let mut game = Game::new();
                    for m in opening.split_whitespace() {
                        game.play_text(m).unwrap();
                    }
                    let mut new = Searcher::new();
                    let mut old = engine_old::Searcher::new();
                    while !game.is_over() && game.moves().len() < 300 {
                        let pos = *game.position();
                        let new_to_move = (pos.side_to_move == Color::White) == new_is_white;
                        let best = if new_to_move {
                            let (keys, _) = history_keys(game.start_position(), game.moves());
                            new.run(pos, &keys, 64, move_time, &|| false, &mut |_| {}).and_then(|a| a.best)
                        } else {
                            old.run(pos, 64, move_time, &|| false, &mut |_| {}).and_then(|a| a.best)
                        };
                        let m = best.unwrap_or_else(|| game.legal_moves()[0]);
                        game.play(m).unwrap();
                    }
                    let result = game.outcome().map(|o| o.result()).unwrap_or("1/2-1/2");
                    let new_points = match (result, new_is_white) {
                        ("1-0", true) | ("0-1", false) => 1.0,
                        ("1/2-1/2", _) => 0.5,
                        _ => 0.0,
                    };
                    println!(
                        "opening {i:2} new as {} -> {result} ({} plies)",
                        if new_is_white { "W" } else { "B" },
                        game.moves().len()
                    );
                    new_points
                }));
            }
        }
        let points: Vec<f64> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let wins = points.iter().filter(|&&p| p == 1.0).count();
        let draws = points.iter().filter(|&&p| p == 0.5).count();
        let losses = points.len() - wins - draws;
        let score: f64 = points.iter().sum::<f64>() / points.len() as f64;
        let elo = if score > 0.0 && score < 1.0 { -400.0 * (1.0 / score - 1.0).log10() } else { f64::NAN };
        println!("NEW vs OLD: +{wins} ={draws} -{losses}  score {:.1}%  (~{elo:+.0} Elo)", score * 100.0);
    }
}
