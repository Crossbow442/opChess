//! Analysis for the evaluation bar: Stockfish (over the UCI protocol) when it is
//! installed, otherwise the built-in engine. Press E in the app to switch.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::engine::{ANALYSIS_LINES, Analysis, BuiltinAnalyzer, PV_LEN, PvLine, Score};
use crate::notation::parse_move;
use crate::position::{Move, Position, START_FEN};

/// Per-position limits for Stockfish. It reports as it goes, so the bar updates live.
const STOCKFISH_GO: &str = "go depth 40 movetime 12000";
const STOCKFISH_HASH_MB: usize = 256;

// ------------------------------------------------------------------------- Stockfish

enum Event {
    Analyze { position: Position, command: String },
    Stop,
    Line(String),
    Exit,
}

pub struct Stockfish {
    name: String,
    events: Sender<Event>,
    latest: Arc<Mutex<Option<Analysis>>>,
    alive: Arc<AtomicBool>,
    child: Child,
}

impl Drop for Stockfish {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// Where to look for a Stockfish binary. `CHESS_STOCKFISH=/path` overrides; `CHESS_STOCKFISH=none` disables.
pub(crate) fn find_stockfish() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("CHESS_STOCKFISH") {
        return if p.is_empty() || p == "none" { None } else { Some(PathBuf::from(p)) };
    }
    // Apps launched from Finder get a minimal PATH, so check the usual install locations first.
    let known = ["/opt/homebrew/bin/stockfish", "/usr/local/bin/stockfish", "/usr/bin/stockfish", "/usr/games/stockfish"];
    if let Some(p) = known.iter().map(PathBuf::from).find(|p| p.is_file()) {
        return Some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join("stockfish")).find(|p| p.is_file())
}

fn wait_for(rx: &Receiver<Event>, token: &str, timeout: Duration, mut on_line: impl FnMut(&str)) -> bool {
    loop {
        match rx.recv_timeout(timeout) {
            Ok(Event::Line(l)) => {
                on_line(&l);
                if l.trim() == token {
                    return true;
                }
            }
            _ => return false,
        }
    }
}

/// Parse a UCI "info" line into its multipv number (1 = best) and an analysis of `pos` holding
/// that one line (None for partial or bound-only lines).
fn parse_info(line: &str, pos: &Position) -> Option<(usize, Analysis)> {
    let t: Vec<&str> = line.split_whitespace().collect();
    if t.first() != Some(&"info") {
        return None;
    }
    let mut depth = None;
    let mut score = None;
    let mut bound = false;
    let mut multipv = 1;
    let mut moves = Vec::new();
    let mut i = 1;
    while i < t.len() {
        match t[i] {
            "depth" => depth = t.get(i + 1).and_then(|v| v.parse::<u32>().ok()),
            "multipv" => multipv = t.get(i + 1).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1),
            "score" => {
                let kind = t.get(i + 1).copied().unwrap_or("");
                let value = t.get(i + 2).and_then(|v| v.parse::<i32>().ok());
                score = value.and_then(|v| Score::from_uci(kind, v, pos.side_to_move));
                i += 2;
            }
            "lowerbound" | "upperbound" => bound = true,
            "pv" => {
                let mut p = *pos;
                for text in t[i + 1..].iter().take(PV_LEN) {
                    let Some(m) = parse_move(&p, text).ok() else { break };
                    p.make_move(m);
                    moves.push(m);
                }
                break;
            }
            _ => {}
        }
        i += 1;
    }
    if bound || multipv == 0 {
        return None;
    }
    let (depth, score) = (depth?, score?);
    let best = moves.first().copied();
    let lines = if moves.is_empty() { Vec::new() } else { vec![PvLine { score, moves }] };
    Some((multipv, Analysis { position: *pos, depth, score, best, lines, finished: false }))
}

/// Fold one parsed info line into the latest analysis. Stockfish reports multipv 1 first at each
/// depth, so it starts the new result and keeps the other lines until their own updates arrive.
fn merge_info(latest: &mut Option<Analysis>, multipv: usize, info: Analysis) {
    if multipv == 1 {
        let rest: Vec<PvLine> = match latest.take() {
            Some(a) if a.position == info.position => a.lines.into_iter().skip(1).collect(),
            _ => Vec::new(),
        };
        let mut info = info;
        info.lines.extend(rest);
        *latest = Some(info);
    } else if let Some(a) = latest.as_mut().filter(|a| a.position == info.position) {
        let Some(line) = info.lines.into_iter().next() else { return };
        let k = multipv - 1;
        if k < a.lines.len() {
            a.lines[k] = line;
        } else if k == a.lines.len() {
            a.lines.push(line);
        }
    }
}

pub(crate) fn position_command(start: &Position, moves: &[Move]) -> String {
    let fen = start.to_fen();
    let mut cmd = if fen == START_FEN { "position startpos".to_string() } else { format!("position fen {fen}") };
    if !moves.is_empty() {
        cmd.push_str(" moves");
        for m in moves {
            cmd.push(' ');
            cmd.push_str(&m.uci());
        }
    }
    cmd
}

impl Stockfish {
    /// Start Stockfish and complete the UCI handshake. None if it isn't installed or doesn't respond.
    pub fn launch() -> Option<Stockfish> {
        let path = find_stockfish()?;
        let mut child = Command::new(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;

        let (events, rx) = mpsc::channel::<Event>();
        let reader_events = events.clone();
        thread::Builder::new()
            .name("stockfish-reader".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if reader_events.send(Event::Line(line)).is_err() {
                        return;
                    }
                }
                let _ = reader_events.send(Event::Exit);
            })
            .ok()?;

        let mut name = "Stockfish".to_string();
        let handshake = (|| {
            writeln!(stdin, "uci").ok()?;
            let ok = wait_for(&rx, "uciok", Duration::from_secs(5), |l| {
                if let Some(n) = l.strip_prefix("id name ") {
                    name = n.trim().to_string();
                }
            });
            if !ok {
                return None;
            }
            let threads = thread::available_parallelism().map(|n| n.get()).unwrap_or(2).saturating_sub(1).max(1);
            writeln!(stdin, "setoption name Threads value {threads}").ok()?;
            writeln!(stdin, "setoption name Hash value {STOCKFISH_HASH_MB}").ok()?;
            writeln!(stdin, "setoption name MultiPV value {ANALYSIS_LINES}").ok()?;
            writeln!(stdin, "isready").ok()?;
            wait_for(&rx, "readyok", Duration::from_secs(10), |_| {}).then_some(())
        })();
        if handshake.is_none() {
            let _ = child.kill();
            return None;
        }

        let latest: Arc<Mutex<Option<Analysis>>> = Arc::new(Mutex::new(None));
        let alive = Arc::new(AtomicBool::new(true));
        let (thread_latest, thread_alive) = (latest.clone(), alive.clone());
        thread::Builder::new()
            .name("stockfish".into())
            .spawn(move || {
                run_session(rx, stdin, &thread_latest);
                thread_alive.store(false, Ordering::Relaxed);
            })
            .ok()?;

        Some(Stockfish { name, events, latest, alive, child })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    pub fn analyze(&self, start: &Position, moves: &[Move]) {
        let mut position = *start;
        for &m in moves {
            position.make_move(m);
        }
        *self.latest.lock().unwrap() = None;
        let _ = self.events.send(Event::Analyze { position, command: position_command(start, moves) });
    }

    pub fn stop(&self) {
        *self.latest.lock().unwrap() = None;
        let _ = self.events.send(Event::Stop);
    }

    pub fn latest(&self) -> Option<Analysis> {
        self.latest.lock().unwrap().clone()
    }
}

/// The Stockfish conversation: one search at a time. A new request stops the running
/// search and starts once Stockfish confirms with "bestmove", so stale info lines are
/// never attributed to the new position.
fn run_session(rx: Receiver<Event>, mut stdin: ChildStdin, latest: &Mutex<Option<Analysis>>) {
    let mut searching = false;
    let mut stop_sent = false;
    let mut current: Option<Position> = None;
    let mut pending: Option<(Position, String)> = None;

    fn start(stdin: &mut ChildStdin, command: &str) -> bool {
        writeln!(stdin, "{command}").is_ok() && writeln!(stdin, "{STOCKFISH_GO}").is_ok()
    }

    for event in rx {
        match event {
            Event::Analyze { position, command } => {
                if searching {
                    pending = Some((position, command));
                    current = None; // ignore output from the old search
                    if !stop_sent {
                        stop_sent = writeln!(stdin, "stop").is_ok();
                    }
                } else {
                    if !start(&mut stdin, &command) {
                        return;
                    }
                    current = Some(position);
                    searching = true;
                }
            }
            Event::Stop => {
                pending = None;
                current = None;
                if searching && !stop_sent {
                    stop_sent = writeln!(stdin, "stop").is_ok();
                }
            }
            Event::Line(line) => {
                if line.starts_with("bestmove") {
                    searching = false;
                    stop_sent = false;
                    if let Some(pos) = current.take() {
                        if let Some(a) = latest.lock().unwrap().as_mut().filter(|a| a.position == pos) {
                            a.finished = true;
                        }
                    }
                    if let Some((position, command)) = pending.take() {
                        if !start(&mut stdin, &command) {
                            return;
                        }
                        current = Some(position);
                        searching = true;
                    }
                } else if let Some(pos) = current {
                    if let Some((k, a)) = parse_info(&line, &pos) {
                        merge_info(&mut latest.lock().unwrap(), k, a);
                    }
                }
            }
            Event::Exit => return,
        }
    }
}

// ------------------------------------------------------------------------- front end

pub struct Analyzer {
    stockfish: Option<Stockfish>,
    builtin: BuiltinAnalyzer,
    use_stockfish: bool,
    request: Option<(Position, Vec<Move>)>,
}

impl Analyzer {
    pub fn new() -> Analyzer {
        let stockfish = Stockfish::launch();
        let use_stockfish = stockfish.is_some();
        Analyzer { stockfish, builtin: BuiltinAnalyzer::new(), use_stockfish, request: None }
    }

    fn active_stockfish(&self) -> Option<&Stockfish> {
        self.stockfish.as_ref().filter(|s| self.use_stockfish && s.is_alive())
    }

    fn dispatch(&self) {
        match &self.request {
            Some((start, moves)) => {
                if let Some(sf) = self.active_stockfish() {
                    self.builtin.stop();
                    sf.analyze(start, moves);
                } else {
                    if let Some(sf) = &self.stockfish {
                        sf.stop();
                    }
                    self.builtin.analyze(start, moves);
                }
            }
            None => {
                self.builtin.stop();
                if let Some(sf) = &self.stockfish {
                    sf.stop();
                }
            }
        }
    }

    /// Analyse the position reached by playing `moves` from `start`.
    pub fn analyze(&mut self, start: &Position, moves: &[Move]) {
        self.request = Some((*start, moves.to_vec()));
        self.dispatch();
    }

    pub fn stop(&mut self) {
        self.request = None;
        self.dispatch();
    }

    /// Call every frame: falls back to the built-in engine if Stockfish has died.
    pub fn poll(&mut self) {
        if self.use_stockfish && self.stockfish.as_ref().is_some_and(|s| !s.is_alive()) {
            self.use_stockfish = false;
            self.dispatch();
        }
    }

    pub fn latest(&self) -> Option<Analysis> {
        match self.active_stockfish() {
            Some(sf) => sf.latest(),
            None => self.builtin.latest(),
        }
    }

    pub fn engine_name(&self) -> String {
        match self.active_stockfish() {
            Some(sf) => sf.name().to_string(),
            None => "Built-in engine".to_string(),
        }
    }

    /// Whether there is more than one engine to choose from.
    pub fn can_switch(&self) -> bool {
        self.stockfish.as_ref().is_some_and(|s| s.is_alive())
    }

    /// Choose Stockfish (when available) or the built-in engine.
    pub fn set_use_stockfish(&mut self, on: bool) {
        let on = on && self.can_switch();
        if on != self.use_stockfish {
            self.use_stockfish = on;
            self.dispatch();
        }
    }

    pub fn using_stockfish(&self) -> bool {
        self.active_stockfish().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::Color;
    use std::time::Instant;

    #[test]
    fn parses_info_lines() {
        let pos = Position::default();
        let (k, a) = parse_info(
            "info depth 14 seldepth 25 multipv 1 score cp 31 nodes 103508 nps 234712 hashfull 33 tbhits 0 time 441 pv e2e4 e7e5",
            &pos,
        )
        .unwrap();
        assert_eq!(k, 1);
        assert_eq!(a.depth, 14);
        assert_eq!(a.score, Score::Cp(31));
        assert_eq!(a.best.unwrap().uci(), "e2e4");
        let pv: Vec<String> = a.lines[0].moves.iter().map(|m| m.uci()).collect();
        assert_eq!(pv, ["e2e4", "e7e5"]);

        let black = Position::from_fen("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1").unwrap();
        let (_, a) = parse_info("info depth 20 score mate 3 pv e7e5", &black).unwrap();
        assert_eq!(a.score, Score::Mate(-3));
        assert_eq!(black.side_to_move, Color::Black);

        // An illegal move ends the line there.
        let (_, a) = parse_info("info depth 9 score cp 5 pv e2e4 e2e4", &pos).unwrap();
        assert_eq!(a.lines[0].moves.len(), 1);

        assert!(parse_info("info depth 20 score cp 10 lowerbound pv e2e4", &pos).is_none());
        assert_eq!(parse_info("info depth 20 multipv 2 score cp 10 pv d2d4", &pos).unwrap().0, 2);
        assert!(parse_info("info string NNUE evaluation enabled", &pos).is_none());
        assert!(parse_info("info depth 5 currmove e2e4 currmovenumber 1", &pos).is_none());
    }

    #[test]
    fn merges_multipv_lines() {
        let pos = Position::default();
        let info = |l: &str| parse_info(l, &pos).unwrap();
        let mut latest = None;
        let (k, a) = info("info depth 10 multipv 1 score cp 30 pv e2e4 e7e5");
        merge_info(&mut latest, k, a);
        for l in ["info depth 10 multipv 2 score cp 25 pv d2d4", "info depth 10 multipv 3 score cp 20 pv g1f3"] {
            let (k, a) = info(l);
            merge_info(&mut latest, k, a);
        }
        let firsts = |a: &Analysis| a.lines.iter().map(|l| l.moves[0].uci()).collect::<Vec<_>>();
        assert_eq!(firsts(latest.as_ref().unwrap()), ["e2e4", "d2d4", "g1f3"]);
        // A new depth's best line replaces line 1 and keeps the others until they update.
        let (k, a) = info("info depth 11 multipv 1 score cp 28 pv d2d4");
        merge_info(&mut latest, k, a);
        let a = latest.as_ref().unwrap();
        assert_eq!((a.depth, a.score), (11, Score::Cp(28)));
        assert_eq!(firsts(a), ["d2d4", "d2d4", "g1f3"]);
        // A line beyond the next free slot is dropped.
        let (k, a) = info("info depth 11 multipv 5 score cp 0 pv a2a3");
        merge_info(&mut latest, k, a);
        assert_eq!(latest.unwrap().lines.len(), 3);
    }

    #[test]
    fn builds_position_commands() {
        let start = Position::default();
        let e4 = parse_move(&start, "e4").unwrap();
        assert_eq!(position_command(&start, &[]), "position startpos");
        assert_eq!(position_command(&start, &[e4]), "position startpos moves e2e4");
        let custom = Position::from_fen("4k3/8/8/8/8/8/8/4K2R w K - 0 1").unwrap();
        assert_eq!(position_command(&custom, &[]), "position fen 4k3/8/8/8/8/8/8/4K2R w K - 0 1");
    }

    /// Runs only when Stockfish is installed.
    #[test]
    fn stockfish_end_to_end() {
        let Some(sf) = Stockfish::launch() else {
            eprintln!("stockfish not installed; skipping");
            return;
        };
        // Mate in one for White.
        let pos = Position::from_fen("6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1").unwrap();
        sf.analyze(&pos, &[]);
        // Immediately switch to another position: the old search must not leak into it.
        let start = Position::default();
        let moves: Vec<Move> = ["f3", "e5", "g4"]
            .iter()
            .scan(start, |p, m| {
                let mv = parse_move(p, m).unwrap();
                p.make_move(mv);
                Some(mv)
            })
            .collect();
        sf.analyze(&start, &moves);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(a) = sf.latest() {
                assert_ne!(a.position, pos, "stale analysis leaked into the new position");
                if a.score == Score::Mate(-1) {
                    assert_eq!(a.best.unwrap().uci(), "d8h4");
                    break;
                }
            }
            assert!(Instant::now() < deadline, "no mate found; latest {:?}", sf.latest());
            thread::sleep(Duration::from_millis(20));
        }
    }
}
