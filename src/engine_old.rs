//! Previous version of the engine, kept only as a sparring partner for match tests.
#![allow(dead_code)]
//! A small chess engine used for the evaluation bar.
//!
//! Evaluation: material + piece-square tables (king table tapered between middlegame
//! and endgame). Search: iterative-deepening negamax with alpha-beta pruning, a
//! transposition table, check extensions, killer moves, MVV-LVA capture ordering and a
//! quiescence search over captures. Analysis runs on a background thread.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::position::{Color, Kind, Move, Position, file_of, rank_of};

const MATE: i32 = 30_000;
const MATE_THRESHOLD: i32 = MATE - 1_000;
const INF: i32 = 32_000;
const MAX_PLY: usize = 64;

/// How long the background analysis thinks about one position.
pub const THINK_TIME: Duration = Duration::from_secs(4);
pub const MAX_DEPTH: u32 = 30;

// ------------------------------------------------------------------------- evaluation

const PIECE_VALUE: [i32; 6] = [100, 320, 330, 500, 900, 0];

// Piece-square tables from White's point of view, rank 8 first (as you'd see the board).
#[rustfmt::skip]
const PST: [[i32; 64]; 6] = [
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
    // King (middlegame)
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
const KING_ENDGAME: [i32; 64] = [
    -50,-40,-30,-20,-20,-30,-40,-50,
    -30,-20,-10,  0,  0,-10,-20,-30,
    -30,-10, 20, 30, 30, 20,-10,-30,
    -30,-10, 30, 40, 40, 30,-10,-30,
    -30,-10, 30, 40, 40, 30,-10,-30,
    -30,-10, 20, 30, 30, 20,-10,-30,
    -30,-30,  0,  0,  0,  0,-30,-30,
    -50,-30,-30,-30,-30,-30,-30,-50,
];

/// Static evaluation in centipawns from White's point of view.
pub fn evaluate(pos: &Position) -> i32 {
    if pos.insufficient_material() {
        return 0;
    }
    // Game phase: 24 with all minor/major pieces on the board, 0 with none.
    let mut phase = 0;
    let mut bishops = [0; 2];
    for p in pos.board.iter().flatten() {
        phase += match p.kind {
            Kind::Knight | Kind::Bishop => 1,
            Kind::Rook => 2,
            Kind::Queen => 4,
            _ => 0,
        };
        if p.kind == Kind::Bishop {
            bishops[p.color as usize] += 1;
        }
    }
    let phase = phase.min(24);

    let mut score = 0;
    for s in 0..64u8 {
        let Some(p) = pos.piece_at(s) else { continue };
        // Table index: tables are written rank 8 first from White's side; mirror for Black.
        let idx = match p.color {
            Color::White => (7 - rank_of(s)) as usize * 8 + file_of(s) as usize,
            Color::Black => rank_of(s) as usize * 8 + file_of(s) as usize,
        };
        let k = p.kind as usize;
        let positional = if p.kind == Kind::King {
            (PST[k][idx] * phase + KING_ENDGAME[idx] * (24 - phase)) / 24
        } else {
            PST[k][idx]
        };
        let v = PIECE_VALUE[k] + positional;
        score += if p.color == Color::White { v } else { -v };
    }
    if bishops[0] >= 2 {
        score += 30;
    }
    if bishops[1] >= 2 {
        score -= 30;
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

#[derive(Clone, Debug)]
pub struct Analysis {
    pub position: Position,
    pub depth: u32,
    pub score: Score,
    pub best: Option<Move>,
    pub finished: bool,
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

fn zobrist(pos: &Position) -> u64 {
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

// ------------------------------------------------------------------------- search

const TT_SIZE: usize = 1 << 19;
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

pub struct Searcher {
    tt: Vec<TtEntry>,
    killers: [[Option<Move>; 2]; MAX_PLY],
    nodes: u64,
    stopped: bool,
    root_best: Option<Move>,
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
            killers: [[None; 2]; MAX_PLY],
            nodes: 0,
            stopped: false,
            root_best: None,
        }
    }

    /// Iterative deepening. Calls `report` after each completed depth and once more,
    /// with `finished: true`, when the search ends (unless it was aborted).
    pub fn run(
        &mut self,
        pos: Position,
        max_depth: u32,
        time: Duration,
        abort: &dyn Fn() -> bool,
        report: &mut dyn FnMut(Analysis),
    ) -> Option<Analysis> {
        let deadline = Instant::now() + time;
        let should_stop = || abort() || Instant::now() >= deadline;
        self.nodes = 0;
        self.stopped = false;
        self.killers = [[None; 2]; MAX_PLY];
        let mut last: Option<Analysis> = None;

        for depth in 1..=max_depth {
            self.root_best = None;
            let score = self.negamax(&pos, depth as i32, 0, -INF, INF, &should_stop);
            if self.stopped {
                break;
            }
            let analysis = Analysis {
                position: pos,
                depth,
                score: Score::from_relative(score, pos.side_to_move),
                best: self.root_best,
                finished: false,
            };
            report(analysis.clone());
            let forced_mate = matches!(analysis.score, Score::Mate(n) if (n.abs() * 2) as u32 <= depth);
            last = Some(analysis);
            if forced_mate {
                break; // the shortest mate has been found; deeper search won't change it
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

    fn check_stop(&mut self, should_stop: &dyn Fn() -> bool) -> bool {
        if !self.stopped && self.nodes & 2047 == 0 && should_stop() {
            self.stopped = true;
        }
        self.stopped
    }

    fn order_moves(&self, pos: &Position, moves: &mut [Move], tt_move: Option<Move>, ply: usize) {
        let killers = if ply < MAX_PLY { self.killers[ply] } else { [None; 2] };
        moves.sort_by_cached_key(|&m| {
            let score = if Some(m) == tt_move {
                1_000_000
            } else if pos.is_capture(m) {
                let victim = pos.piece_at(m.to).map_or(Kind::Pawn, |p| p.kind) as i32; // en passant: pawn
                let attacker = pos.piece_at(m.from).map_or(0, |p| p.kind as i32);
                100_000 + victim * 10 - attacker + if m.promotion.is_some() { 1000 } else { 0 }
            } else if let Some(k) = m.promotion {
                90_000 + k as i32
            } else if killers.contains(&Some(m)) {
                80_000
            } else {
                0
            };
            -score
        });
    }

    fn negamax(
        &mut self,
        pos: &Position,
        mut depth: i32,
        ply: usize,
        mut alpha: i32,
        beta: i32,
        should_stop: &dyn Fn() -> bool,
    ) -> i32 {
        if self.check_stop(should_stop) {
            return 0;
        }
        self.nodes += 1;

        let in_check = pos.in_check();
        if in_check && ply < MAX_PLY / 2 {
            depth += 1; // look further when in check so mates aren't cut off
        }
        if depth <= 0 {
            return self.quiesce(pos, ply, alpha, beta, should_stop);
        }
        if ply > 0 && pos.insufficient_material() {
            return 0;
        }
        if ply >= MAX_PLY - 1 {
            return evaluate_relative(pos);
        }

        let key = zobrist(pos);
        let slot = key as usize & (TT_SIZE - 1);
        let entry = self.tt[slot];
        let mut tt_move = None;
        if entry.key == key {
            tt_move = entry.best;
            if ply > 0 && entry.depth as i32 >= depth {
                let s = score_from_tt(entry.score, ply);
                match entry.flag {
                    FLAG_EXACT => return s,
                    FLAG_LOWER if s >= beta => return s,
                    FLAG_UPPER if s <= alpha => return s,
                    _ => {}
                }
            }
        }

        let mut moves = pos.legal_moves();
        if moves.is_empty() {
            return if in_check { -MATE + ply as i32 } else { 0 };
        }
        self.order_moves(pos, &mut moves, tt_move, ply);

        let original_alpha = alpha;
        let mut best = -INF;
        let mut best_move = None;
        for m in moves {
            let mut next = *pos;
            next.make_move(m);
            let score = -self.negamax(&next, depth - 1, ply + 1, -beta, -alpha, should_stop);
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
            alpha = alpha.max(score);
            if alpha >= beta {
                if !pos.is_capture(m) && self.killers[ply][0] != Some(m) {
                    self.killers[ply][1] = self.killers[ply][0];
                    self.killers[ply][0] = Some(m);
                }
                break;
            }
        }

        let flag = if best <= original_alpha {
            FLAG_UPPER
        } else if best >= beta {
            FLAG_LOWER
        } else {
            FLAG_EXACT
        };
        self.tt[slot] = TtEntry { key, best: best_move, score: score_to_tt(best, ply), depth: depth.min(127) as i8, flag };
        best
    }

    /// Search captures (and queen promotions) until the position is quiet.
    fn quiesce(&mut self, pos: &Position, ply: usize, mut alpha: i32, beta: i32, should_stop: &dyn Fn() -> bool) -> i32 {
        if self.check_stop(should_stop) {
            return 0;
        }
        self.nodes += 1;

        let stand_pat = evaluate_relative(pos);
        if stand_pat >= beta || ply >= MAX_PLY - 1 {
            return stand_pat;
        }
        alpha = alpha.max(stand_pat);

        let mut moves: Vec<Move> = pos
            .legal_moves()
            .into_iter()
            .filter(|&m| pos.is_capture(m) || m.promotion == Some(Kind::Queen))
            .collect();
        self.order_moves(pos, &mut moves, None, ply);
        for m in moves {
            let mut next = *pos;
            next.make_move(m);
            let score = -self.quiesce(&next, ply + 1, -beta, -alpha, should_stop);
            if self.stopped {
                return 0;
            }
            if score >= beta {
                return score;
            }
            alpha = alpha.max(score);
        }
        alpha
    }
}

// ------------------------------------------------------------------------- background analysis

/// Analyses positions on a background thread. Sending a new position aborts the old search.
pub struct Analyzer {
    generation: Arc<AtomicU64>,
    jobs: Sender<(u64, Position)>,
    latest: Arc<Mutex<Option<Analysis>>>,
}

impl Analyzer {
    pub fn new() -> Analyzer {
        let generation = Arc::new(AtomicU64::new(0));
        let latest: Arc<Mutex<Option<Analysis>>> = Arc::new(Mutex::new(None));
        let (jobs, rx) = mpsc::channel::<(u64, Position)>();

        let thread_generation = generation.clone();
        let thread_latest = latest.clone();
        thread::Builder::new()
            .name("analysis".into())
            .spawn(move || {
                let mut searcher = Searcher::new();
                while let Ok(mut job) = rx.recv() {
                    // Skip straight to the newest position if several queued up.
                    while let Ok(newer) = rx.try_recv() {
                        job = newer;
                    }
                    let (job_generation, pos) = job;
                    let current = || thread_generation.load(Ordering::Relaxed) != job_generation;
                    let mut publish = |a: Analysis| {
                        if thread_generation.load(Ordering::Relaxed) == job_generation {
                            *thread_latest.lock().unwrap() = Some(a);
                        }
                    };
                    searcher.run(pos, MAX_DEPTH, THINK_TIME, &current, &mut publish);
                }
            })
            .expect("spawn analysis thread");

        Analyzer { generation, jobs, latest }
    }

    /// Start analysing a new position (cancels any analysis in progress).
    pub fn analyze(&self, pos: Position) {
        let g = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        *self.latest.lock().unwrap() = None;
        let _ = self.jobs.send((g, pos));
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
    Searcher::new().run(*pos, max_depth, time, &|| false, &mut |_| {})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::to_san;
    use crate::position::START_FEN;

    fn analyse(fen: &str, depth: u32) -> Analysis {
        let pos = Position::from_fen(fen).unwrap();
        search(&pos, depth, Duration::from_secs(30)).unwrap()
    }

    fn best_san(fen: &str, depth: u32) -> String {
        let a = analyse(fen, depth);
        to_san(&a.position, a.best.unwrap())
    }

    #[test]
    fn start_position_is_roughly_equal() {
        let a = analyse(START_FEN, 4);
        match a.score {
            Score::Cp(cp) => assert!(cp.abs() < 60, "start eval {cp}"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn evaluation_is_symmetric() {
        // Mirroring the board and swapping colors must negate the evaluation.
        let a = Position::from_fen("r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4").unwrap();
        let b = Position::from_fen("rnbqk2r/pppp1ppp/5n2/2b1p3/4P3/2N2N2/PPPP1PPP/R1BQKB1R b KQkq - 4 4").unwrap();
        assert_eq!(evaluate(&a), -evaluate(&b));
    }

    #[test]
    fn finds_mate_in_one() {
        // Back-rank mate: Ra8#.
        let fen = "6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1";
        assert_eq!(best_san(fen, 3), "Ra8#");
        assert_eq!(analyse(fen, 3).score, Score::Mate(1));
    }

    #[test]
    fn black_mates_are_negative() {
        // Mirror image: Black plays Ra1#, reported from White's point of view.
        let fen = "r5k1/5ppp/8/8/8/8/5PPP/6K1 b - - 0 1";
        assert_eq!(best_san(fen, 3), "Ra1#");
        assert_eq!(analyse(fen, 3).score, Score::Mate(-1));
    }

    #[test]
    fn finds_mate_in_two() {
        // Two rooks ladder mate: 1. Rb7 (any) 2. Ra8#.
        let fen = "6k1/8/8/8/8/8/R7/1R4K1 w - - 0 1";
        let a = analyse(fen, 6);
        assert_eq!(a.score, Score::Mate(2), "best {}", to_san(&a.position, a.best.unwrap()));
    }

    #[test]
    fn grabs_hanging_queen() {
        let fen = "rnb1kbnr/pppp1ppp/8/4p1q1/3P4/2N5/PPP1PPPP/R1BQKBNR w KQkq - 0 1";
        assert_eq!(best_san(fen, 4), "Bxg5");
        let a = analyse(fen, 4);
        assert!(matches!(a.score, Score::Cp(cp) if cp > 600));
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
    }

    #[test]
    fn background_analyzer_reports() {
        let an = Analyzer::new();
        let pos = Position::from_fen("6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1").unwrap();
        an.analyze(pos);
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

