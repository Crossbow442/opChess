//! Computer opponents, from a 100-rated beginner up to full-strength Stockfish.
//!
//! - **Max** is Stockfish with no limits.
//! - Ratings Stockfish can imitate (its `UCI_Elo` range, 1320–3190 in current
//!   versions) use Stockfish's own strength limiter.
//! - Lower ratings, and every rating when Stockfish isn't installed, use the built-in
//!   engine. It scores each legal move with a shallow search, then picks one at random,
//!   favouring the better ones, and now and then plays a completely random move. The
//!   lower the rating, the shallower the search and the more random the choice. These
//!   ratings are rough guides: they are tuned so each level beats the one below it, not
//!   calibrated against human players.
//!
//! The bot thinks on its own thread with its own Stockfish process, so it never
//! disturbs the evaluation bar's analysis.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::analysis::{find_stockfish, position_command};
use crate::engine::{MAX_DEPTH, Searcher, history_keys};
use crate::notation::parse_move;
use crate::position::{Color, Move, Position};

pub const MIN_RATING: u32 = 100;
/// The highest limited rating; the slider's next stop is Max.
pub const MAX_RATING: u32 = 3200;
pub const RATING_STEP: u32 = 100;

/// How long Stockfish thinks per move when limited, and at Max.
const STOCKFISH_LIMITED_TIME: Duration = Duration::from_millis(400);
const STOCKFISH_MAX_TIME: Duration = Duration::from_millis(1000);

/// From this rating up, the built-in engine plays its best move, with more time for
/// higher ratings (only used when Stockfish is missing).
const BUILTIN_FULL_FROM: u32 = 2000;
const BUILTIN_MAX_TIME: Duration = Duration::from_millis(2000);

// ------------------------------------------------------------------------- levels

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Level {
    Rating(u32),
    Max,
}

impl Level {
    /// Slider stops: every rating step, then Max.
    pub const STOPS: usize = ((MAX_RATING - MIN_RATING) / RATING_STEP) as usize + 2;

    pub fn index(self) -> usize {
        match self {
            Level::Rating(r) => ((r.clamp(MIN_RATING, MAX_RATING) - MIN_RATING) / RATING_STEP) as usize,
            Level::Max => Self::STOPS - 1,
        }
    }

    pub fn from_index(i: usize) -> Level {
        if i >= Self::STOPS - 1 {
            Level::Max
        } else {
            Level::Rating(MIN_RATING + i as u32 * RATING_STEP)
        }
    }

    /// "1200" or "Max".
    pub fn label(self) -> String {
        match self {
            Level::Rating(r) => r.to_string(),
            Level::Max => "Max".to_string(),
        }
    }

    /// A rough description of the playing strength.
    pub fn title(self) -> &'static str {
        match self {
            Level::Max => "Full strength",
            Level::Rating(r) => match r {
                ..=400 => "Beginner",
                ..=800 => "Novice",
                ..=1200 => "Casual player",
                ..=1600 => "Club player",
                ..=2000 => "Strong club player",
                ..=2300 => "Expert",
                ..=2500 => "Master",
                _ => "Grandmaster",
            },
        }
    }

    /// Settings-file form: "1200" or "max".
    pub fn key(self) -> String {
        self.label().to_lowercase()
    }

    pub fn parse(text: &str) -> Option<Level> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("max") {
            return Some(Level::Max);
        }
        let r: u32 = text.parse().ok()?;
        let r = r.clamp(MIN_RATING, MAX_RATING);
        Some(Level::Rating((r + RATING_STEP / 2) / RATING_STEP * RATING_STEP))
    }
}

/// Which side the player wants.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SideChoice {
    White,
    Black,
    Random,
}

impl SideChoice {
    pub const ALL: [SideChoice; 3] = [SideChoice::White, SideChoice::Black, SideChoice::Random];

    pub fn label(self) -> &'static str {
        match self {
            SideChoice::White => "White",
            SideChoice::Black => "Black",
            SideChoice::Random => "Random",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            SideChoice::White => "white",
            SideChoice::Black => "black",
            SideChoice::Random => "random",
        }
    }

    pub fn parse(text: &str) -> Option<SideChoice> {
        SideChoice::ALL.into_iter().find(|c| c.key().eq_ignore_ascii_case(text.trim()))
    }

    /// The colour to play, tossing a coin for Random.
    pub fn resolve(self) -> Color {
        match self {
            SideChoice::White => Color::White,
            SideChoice::Black => Color::Black,
            SideChoice::Random => {
                if Rng::seeded().next() & 1 == 0 {
                    Color::White
                } else {
                    Color::Black
                }
            }
        }
    }
}

// ------------------------------------------------------------------------- randomness

/// xorshift64*: plenty for picking moves.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn seeded() -> Rng {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        // The counter keeps generators created in the same instant apart.
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        Rng((nanos ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in [0, 1).
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

// ------------------------------------------------------------------------- built-in play

/// How a weakened built-in level picks its moves.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Style {
    /// Chance of playing a uniformly random legal move.
    random: f64,
    /// Softmax temperature in centipawns: a move this much worse than the best is
    /// e (≈2.7) times less likely to be chosen.
    temperature: f64,
    /// Search depth used to score the moves.
    depth: u32,
}

/// (rating, random, temperature, depth); ratings in between are interpolated.
/// The 1300 anchor is tuned to play about evenly with Stockfish's lowest `UCI_Elo`
/// (1320), so the slider has no jump where Stockfish takes over (see `bot_seam`).
const STYLE_ANCHORS: [(u32, f64, f64, f64); 7] = [
    (100, 0.50, 300.0, 1.0),
    (400, 0.30, 200.0, 1.0),
    (700, 0.16, 110.0, 2.0),
    (1000, 0.08, 55.0, 3.0),
    (1300, 0.03, 28.0, 4.0),
    (1600, 0.015, 16.0, 4.0),
    (BUILTIN_FULL_FROM, 0.0, 8.0, 5.0),
];

fn style(rating: u32) -> Style {
    let first = STYLE_ANCHORS[0];
    let last = STYLE_ANCHORS[STYLE_ANCHORS.len() - 1];
    let (_, random, temperature, depth) = if rating <= first.0 {
        first
    } else if rating >= last.0 {
        last
    } else {
        let i = STYLE_ANCHORS.iter().position(|a| a.0 > rating).unwrap();
        let (a, b) = (STYLE_ANCHORS[i - 1], STYLE_ANCHORS[i]);
        let t = (rating - a.0) as f64 / (b.0 - a.0) as f64;
        let lerp = |x: f64, y: f64| x + (y - x) * t;
        (rating, lerp(a.1, b.1), lerp(a.2, b.2), lerp(a.3, b.3))
    };
    Style { random, temperature, depth: depth.round() as u32 }
}

/// Pick a move the way a player of `rating` might.
fn weakened_move(searcher: &mut Searcher, rng: &mut Rng, pos: &Position, history: &[u64], rating: u32) -> Option<Move> {
    let st = style(rating);
    let scored = searcher.score_moves(pos, history, st.depth);
    if scored.is_empty() {
        return None;
    }
    if scored.len() == 1 || rng.unit() < st.random {
        return Some(scored[rng.below(scored.len())].0);
    }
    let best = scored.iter().map(|&(_, s)| s).max().unwrap();
    let weights: Vec<f64> =
        scored.iter().map(|&(_, s)| (-((best - s).min(2000) as f64) / st.temperature).exp()).collect();
    let mut pick = rng.unit() * weights.iter().sum::<f64>();
    for (&(m, _), w) in scored.iter().zip(&weights) {
        pick -= w;
        if pick < 0.0 {
            return Some(m);
        }
    }
    Some(scored[scored.len() - 1].0)
}

fn builtin_move(searcher: &mut Searcher, rng: &mut Rng, pos: &Position, history: &[u64], level: Level) -> Option<Move> {
    let time = match level {
        Level::Rating(r) if r < BUILTIN_FULL_FROM => return weakened_move(searcher, rng, pos, history, r),
        Level::Rating(r) => {
            let t = (r - BUILTIN_FULL_FROM) as f64 / (MAX_RATING - BUILTIN_FULL_FROM) as f64;
            Duration::from_millis((150.0 + t * 1050.0) as u64)
        }
        Level::Max => BUILTIN_MAX_TIME,
    };
    let analysis = searcher.run(*pos, history, MAX_DEPTH, time, &|| false, &mut |_| {})?;
    analysis.best.or_else(|| pos.legal_moves().first().copied())
}

// ------------------------------------------------------------------------- Stockfish

/// A Stockfish process used one move at a time.
struct StockfishBot {
    name: String,
    /// Range of the `UCI_Elo` option, if Stockfish supports limiting its strength.
    elo_range: Option<(u32, u32)>,
    /// The strength currently set: None = unlimited.
    current_limit: Option<Option<u32>>,
    stdin: ChildStdin,
    lines: Receiver<String>,
    child: Child,
}

impl Drop for StockfishBot {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// Parse "option name UCI_Elo type spin default 1320 min 1320 max 3190".
fn parse_elo_option(line: &str) -> Option<(u32, u32)> {
    let rest = line.strip_prefix("option name UCI_Elo ")?;
    let t: Vec<&str> = rest.split_whitespace().collect();
    let value = |key: &str| t.iter().position(|&w| w == key).and_then(|i| t.get(i + 1)?.parse().ok());
    Some((value("min")?, value("max")?))
}

impl StockfishBot {
    fn launch() -> Option<StockfishBot> {
        let path = find_stockfish()?;
        let mut child = Command::new(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        let (tx, lines) = mpsc::channel();
        thread::Builder::new()
            .name("bot-stockfish-reader".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        let mut sf = StockfishBot {
            name: "Stockfish".into(),
            elo_range: None,
            current_limit: None,
            stdin,
            lines,
            child,
        };

        sf.send("uci")?;
        let mut has_limiter = false;
        let mut elo_range = None;
        let mut name = None;
        sf.wait_for("uciok", Duration::from_secs(5), |l| {
            if let Some(n) = l.strip_prefix("id name ") {
                name = Some(n.trim().to_string());
            }
            if l.starts_with("option name UCI_LimitStrength ") {
                has_limiter = true;
            }
            if let Some(r) = parse_elo_option(l) {
                elo_range = Some(r);
            }
        })?;
        sf.elo_range = elo_range.filter(|_| has_limiter);
        if let Some(n) = name {
            sf.name = n;
        }
        // Leave most cores to the evaluation bar's Stockfish.
        let threads = thread::available_parallelism().map_or(2, |n| n.get()) / 2;
        sf.send(&format!("setoption name Threads value {}", threads.max(1)))?;
        sf.send("setoption name Hash value 64")?;
        sf.send("isready")?;
        sf.wait_for("readyok", Duration::from_secs(10), |_| {})?;
        Some(sf)
    }

    fn send(&mut self, command: &str) -> Option<()> {
        writeln!(self.stdin, "{command}").ok()
    }

    /// Read lines until one starts with `prefix`; returns that line.
    fn wait_for(&self, prefix: &str, timeout: Duration, mut on_line: impl FnMut(&str)) -> Option<String> {
        loop {
            let line = self.lines.recv_timeout(timeout).ok()?;
            on_line(&line);
            if line.starts_with(prefix) {
                return Some(line);
            }
        }
    }

    /// The best move with strength limited to `elo` (None: unlimited).
    /// Returns None if Stockfish has stopped working.
    fn best_move(&mut self, start: &Position, moves: &[Move], pos: &Position, elo: Option<u32>) -> Option<Move> {
        if self.current_limit != Some(elo) {
            match elo {
                Some(e) => {
                    self.send("setoption name UCI_LimitStrength value true")?;
                    self.send(&format!("setoption name UCI_Elo value {e}"))?;
                }
                None => self.send("setoption name UCI_LimitStrength value false")?,
            }
            self.current_limit = Some(elo);
        }
        let time = if elo.is_some() { STOCKFISH_LIMITED_TIME } else { STOCKFISH_MAX_TIME };
        self.send(&position_command(start, moves))?;
        self.send(&format!("go movetime {}", time.as_millis()))?;
        let line = self.wait_for("bestmove", time + Duration::from_secs(10), |_| {})?;
        let token = line.split_whitespace().nth(1)?;
        parse_move(pos, token).ok()
    }
}

// ------------------------------------------------------------------------- choosing moves

/// Everything that picks moves: Stockfish (if installed), the built-in engine and a
/// random number generator.
struct Brain {
    stockfish: Option<StockfishBot>,
    searcher: Searcher,
    rng: Rng,
}

impl Brain {
    fn new(use_stockfish: bool) -> Brain {
        Brain {
            stockfish: if use_stockfish { StockfishBot::launch() } else { None },
            searcher: Searcher::new(),
            rng: Rng::seeded(),
        }
    }

    /// The bot's move in the position reached by `moves` from `start`.
    fn choose(&mut self, start: &Position, moves: &[Move], level: Level) -> Option<Move> {
        let (history, pos) = history_keys(start, moves);
        if pos.legal_moves().is_empty() {
            return None;
        }
        if let Some(sf) = &mut self.stockfish {
            if let Some(limit) = stockfish_limit(sf.elo_range, level) {
                match sf.best_move(start, moves, &pos, limit) {
                    Some(m) => return Some(m),
                    None => self.stockfish = None, // it died: carry on with the built-in engine
                }
            }
        }
        builtin_move(&mut self.searcher, &mut self.rng, &pos, &history, level)
    }

    fn status(&self) -> EngineStatus {
        match &self.stockfish {
            Some(sf) => EngineStatus::Stockfish { name: sf.name.clone(), elo_range: sf.elo_range },
            None => EngineStatus::BuiltinOnly,
        }
    }
}

/// Whether Stockfish plays `level`: Some(None) = unlimited, Some(Some(elo)) = limited,
/// None = too weak for Stockfish's limiter.
fn stockfish_limit(elo_range: Option<(u32, u32)>, level: Level) -> Option<Option<u32>> {
    match level {
        Level::Max => Some(None),
        Level::Rating(r) => {
            let (lo, hi) = elo_range?;
            (r >= lo).then_some(Some(r.min(hi)))
        }
    }
}

// ------------------------------------------------------------------------- front end

#[derive(Clone, Debug, PartialEq)]
pub enum EngineStatus {
    Starting,
    Stockfish { name: String, elo_range: Option<(u32, u32)> },
    BuiltinOnly,
}

struct Job {
    generation: u64,
    start: Position,
    moves: Vec<Move>,
    level: Level,
}

/// The bot's background thread. Ask for a move with `request`, then `take` it once it
/// is ready. A new request or `cancel` makes any move still being computed obsolete.
pub struct Bot {
    jobs: Sender<Job>,
    generation: Arc<AtomicU64>,
    result: Arc<Mutex<Option<(u64, Move)>>>,
    status: Arc<Mutex<EngineStatus>>,
}

impl Bot {
    pub fn new() -> Bot {
        let use_stockfish = std::env::var("CHESS_STOCKFISH").map_or(true, |v| !v.is_empty() && v != "none");
        let generation = Arc::new(AtomicU64::new(0));
        let result = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new(EngineStatus::Starting));
        let (jobs, rx) = mpsc::channel::<Job>();
        let (t_generation, t_result, t_status) = (generation.clone(), result.clone(), status.clone());
        thread::Builder::new()
            .name("bot".into())
            .spawn(move || {
                let mut brain = Brain::new(use_stockfish);
                *t_status.lock().unwrap() = brain.status();
                while let Ok(mut job) = rx.recv() {
                    // Only the newest request matters.
                    while let Ok(newer) = rx.try_recv() {
                        job = newer;
                    }
                    if t_generation.load(Ordering::Relaxed) != job.generation {
                        continue;
                    }
                    let m = brain.choose(&job.start, &job.moves, job.level);
                    *t_status.lock().unwrap() = brain.status();
                    if let Some(m) = m {
                        *t_result.lock().unwrap() = Some((job.generation, m));
                    }
                }
            })
            .expect("spawn bot thread");
        Bot { jobs, generation, result, status }
    }

    /// Start thinking about the position reached by `moves` from `start`.
    pub fn request(&self, start: &Position, moves: &[Move], level: Level) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        *self.result.lock().unwrap() = None;
        let _ = self.jobs.send(Job { generation, start: *start, moves: moves.to_vec(), level });
    }

    /// Forget the current request.
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        *self.result.lock().unwrap() = None;
    }

    /// The move for the latest request, once it is ready.
    pub fn take(&self) -> Option<Move> {
        let mut result = self.result.lock().unwrap();
        match *result {
            Some((g, m)) if g == self.generation.load(Ordering::Relaxed) => {
                *result = None;
                Some(m)
            }
            _ => None,
        }
    }

    /// One line describing which engine plays `level`.
    pub fn describe(&self, level: Level) -> String {
        match &*self.status.lock().unwrap() {
            EngineStatus::Starting => "Starting engine...".into(),
            EngineStatus::Stockfish { name, elo_range } => match stockfish_limit(*elo_range, level) {
                Some(None) => format!("{name} at full strength"),
                Some(Some(elo)) => format!("Stockfish limited to {elo} Elo"),
                None => "Built-in engine, weakened".into(),
            },
            EngineStatus::BuiltinOnly => match level {
                Level::Rating(r) if r < BUILTIN_FULL_FROM => "Built-in engine, weakened".into(),
                _ => "Built-in engine (no Stockfish)".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Game, Outcome};

    #[test]
    fn levels_round_trip() {
        assert_eq!(Level::STOPS, 33);
        for i in 0..Level::STOPS {
            let level = Level::from_index(i);
            assert_eq!(level.index(), i);
            assert_eq!(Level::parse(&level.key()), Some(level));
        }
        assert_eq!(Level::from_index(0), Level::Rating(100));
        assert_eq!(Level::from_index(31), Level::Rating(3200));
        assert_eq!(Level::from_index(32), Level::Max);
        assert_eq!(Level::parse("1234"), Some(Level::Rating(1200)));
        assert_eq!(Level::parse("5"), Some(Level::Rating(100)));
        assert_eq!(Level::parse("MAX"), Some(Level::Max));
        assert_eq!(Level::parse("strong"), None);
        assert_eq!(SideChoice::parse("Random"), Some(SideChoice::Random));
    }

    #[test]
    fn styles_get_stronger_with_rating() {
        let mut prev = style(MIN_RATING);
        for r in (MIN_RATING..=BUILTIN_FULL_FROM).step_by(100).skip(1) {
            let s = style(r);
            assert!(s.random <= prev.random && s.temperature <= prev.temperature && s.depth >= prev.depth, "{r}: {s:?}");
            prev = s;
        }
        assert_eq!(style(50), style(100));
    }

    #[test]
    fn parses_stockfish_elo_option() {
        assert_eq!(parse_elo_option("option name UCI_Elo type spin default 1320 min 1320 max 3190"), Some((1320, 3190)));
        assert_eq!(parse_elo_option("option name UCI_LimitStrength type check default false"), None);
        assert_eq!(stockfish_limit(Some((1320, 3190)), Level::Rating(1300)), None);
        assert_eq!(stockfish_limit(Some((1320, 3190)), Level::Rating(1400)), Some(Some(1400)));
        assert_eq!(stockfish_limit(Some((1320, 3190)), Level::Rating(3200)), Some(Some(3190)));
        assert_eq!(stockfish_limit(None, Level::Rating(2000)), None);
        assert_eq!(stockfish_limit(None, Level::Max), Some(None));
    }

    #[test]
    fn every_level_plays_legal_moves() {
        let mut brain = Brain::new(false);
        let mut game = Game::from_fen("r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4").unwrap();
        for level in [Level::Rating(100), Level::Rating(800), Level::Rating(1500), Level::Rating(2400)] {
            let m = brain.choose(game.start_position(), game.moves(), level).unwrap();
            assert!(game.legal_moves().contains(&m), "{level:?} chose {}", m.uci());
        }
        // No move in a finished game.
        game.play_text("Qxf7#").unwrap();
        assert!(brain.choose(game.start_position(), game.moves(), Level::Rating(1000)).is_none());
    }

    #[test]
    fn strong_levels_take_mate_in_one() {
        let mut brain = Brain::new(false);
        let game = Game::from_fen("r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4").unwrap();
        for _ in 0..5 {
            let m = brain.choose(game.start_position(), game.moves(), Level::Rating(2000)).unwrap();
            assert_eq!(m.uci(), "h5f7");
        }
    }

    #[test]
    fn background_bot_replies_and_cancels() {
        let bot = Bot::new();
        let start = Position::default();
        bot.request(&start, &[], Level::Rating(300));
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let m = loop {
            if let Some(m) = bot.take() {
                break m;
            }
            assert!(std::time::Instant::now() < deadline, "bot never answered");
            thread::sleep(Duration::from_millis(5));
        };
        assert!(start.legal_moves().contains(&m));
        bot.request(&start, &[], Level::Rating(300));
        bot.cancel();
        thread::sleep(Duration::from_millis(300));
        assert!(bot.take().is_none(), "a cancelled request must not deliver a move");
    }

    /// Play `games` games between two levels (alternating colours) and return the
    /// first level's score. Games are adjudicated as draws after 300 plies.
    fn play_match(brain: &mut Brain, a: Level, b: Level, games: usize) -> f64 {
        play_match_between(brain, None, a, b, games)
    }

    /// Like `play_match`, but level `b` can be played by a different brain.
    fn play_match_between(brain_a: &mut Brain, mut brain_b: Option<&mut Brain>, a: Level, b: Level, games: usize) -> f64 {
        let mut score = 0.0;
        for g in 0..games {
            let a_color = if g % 2 == 0 { Color::White } else { Color::Black };
            let mut game = Game::new();
            while !game.is_over() && game.moves().len() < 300 {
                let a_to_move = game.position().side_to_move == a_color;
                let (brain, level) = match &mut brain_b {
                    Some(other) if !a_to_move => (&mut **other, b),
                    _ => (&mut *brain_a, if a_to_move { a } else { b }),
                };
                let m = brain.choose(game.start_position(), game.moves(), level).unwrap();
                game.play(m).unwrap();
            }
            score += match game.outcome() {
                Some(Outcome::Checkmate { winner }) if winner == a_color => 1.0,
                Some(Outcome::Checkmate { .. }) => 0.0,
                _ => 0.5,
            };
        }
        score
    }

    /// Checks that each level beats the one below it:
    /// `cargo test --release bot_ladder -- --ignored --nocapture`
    /// (BOT_GAMES=n sets the games per pairing.)
    #[test]
    #[ignore]
    fn bot_ladder() {
        let games: usize = std::env::var("BOT_GAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
        let mut brain = Brain::new(true);
        let pairs = [(400, 100), (700, 400), (1000, 700), (1300, 1000), (1600, 1300), (2000, 1600)];
        for (stronger, weaker) in pairs {
            let s = play_match(&mut brain, Level::Rating(stronger), Level::Rating(weaker), games);
            println!("{stronger} vs {weaker}: {s}/{games}");
        }
    }

    /// Where the built-in levels meet Stockfish's limiter: Stockfish at its lowest
    /// `UCI_Elo` against built-in levels around it.
    /// `cargo test --release bot_seam -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bot_seam() {
        let games: usize = std::env::var("BOT_GAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
        let mut sf = Brain::new(true);
        let Some((lo, _)) = sf.stockfish.as_ref().and_then(|s| s.elo_range) else {
            eprintln!("stockfish not installed; skipping");
            return;
        };
        let mut builtin = Brain::new(false);
        let ratings: Vec<u32> = std::env::var("BOT_SEAM")
            .ok()
            .map(|v| v.split(',').filter_map(|r| r.trim().parse().ok()).collect())
            .unwrap_or_else(|| vec![1300, 1600, 2000]);
        for r in ratings {
            let s = play_match_between(&mut builtin, Some(&mut sf), Level::Rating(r), Level::Rating(lo), games);
            println!("built-in {r} vs Stockfish {lo}: {s}/{games}");
        }
    }
}
