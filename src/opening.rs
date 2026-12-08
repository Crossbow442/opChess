//! Opening lessons: the `.opening` file format, the openings folder and the lesson state machine.
//!
//! An opening is a main line plus named branches. A lesson walks the main line once (guided:
//! the move to play is shown), then teaches each branch twice: guided from the point where it
//! leaves its parent, then as a practice run of the whole line from memory.
//!
//! The format is documented in `openings/README.md`. This module has no GUI code; `main.rs`
//! drives a `Lesson` and keeps `App::game` in step with it.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::notation::{parse_move, to_san};
use crate::position::{Color, Kind, Move, Position, Square, parse_square, square_name};

/// The newest format version this build understands.
pub const FORMAT_VERSION: u64 = 1;
/// Opening files end in this extension.
pub const EXTENSION: &str = "opening";

/// One move of a line, with what the lesson says and shows about it.
#[derive(Clone, Debug)]
pub struct Step {
    pub mv: Move,
    /// The move in SAN, as the app writes it (not necessarily as the file spelled it).
    pub san: String,
    /// Explanation shown with the move (may be empty).
    pub say: String,
    /// Arrows drawn on the board while the move is discussed: (from, to).
    pub arrows: Vec<(Square, Square)>,
    /// Squares highlighted while the move is discussed.
    pub marks: Vec<Square>,
}

/// The main line or a branch, always stored as the full sequence of moves from the start.
#[derive(Clone, Debug)]
pub struct Line {
    pub name: String,
    pub intro: String,
    pub steps: Vec<Step>,
    /// How many of `steps` are shared with the parent line (0 for the main line).
    pub branch_ply: usize,
}

/// Which tab of the Lessons list a file belongs to.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Category {
    #[default]
    Opening,
    /// Traps, cheap tricks and gimmicky gambits.
    Trap,
    Endgame,
}

impl Category {
    pub const ALL: [Category; 3] = [Category::Opening, Category::Trap, Category::Endgame];

    /// The value of the file's `"category"` field.
    pub fn key(self) -> &'static str {
        match self {
            Category::Opening => "opening",
            Category::Trap => "trap",
            Category::Endgame => "endgame",
        }
    }

    /// The tab title in the Lessons list.
    pub fn title(self) -> &'static str {
        match self {
            Category::Opening => "Openings",
            Category::Trap => "Traps",
            Category::Endgame => "Endgames",
        }
    }

    pub fn from_key(key: &str) -> Option<Category> {
        Category::ALL.into_iter().find(|c| c.key() == key)
    }
}

/// What the student has to achieve from an endgame's start position, for endgame practice.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Goal {
    Win,
    Draw,
}

impl Goal {
    pub fn from_key(key: &str) -> Option<Goal> {
        match key {
            "win" => Some(Goal::Win),
            "draw" => Some(Goal::Draw),
            _ => None,
        }
    }

    /// "win", "hold the draw": what the student is asked to do.
    pub fn task(self) -> &'static str {
        match self {
            Goal::Win => "win",
            Goal::Draw => "hold the draw",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Opening {
    pub name: String,
    /// The Lessons tab it is listed under.
    pub category: Category,
    /// The result the student's side should get from the start position. Endgames with a goal
    /// are used for endgame practice against the engine.
    pub goal: Option<Goal>,
    /// The side the student plays.
    pub side: Color,
    pub intro: String,
    pub start: Position,
    /// `lines[0]` is the main line (possibly empty); the rest are the branches, in file order.
    pub lines: Vec<Line>,
}

impl Opening {
    pub fn branch_count(&self) -> usize {
        self.lines.len() - 1
    }

    /// The lines that can be practised on their own (each has moves): every line but an empty
    /// main line.
    pub fn line_choices(&self) -> Vec<usize> {
        (0..self.lines.len()).filter(|&i| !self.lines[i].steps.is_empty()).collect()
    }

    /// The lines "practise all" goes through: every branch, plus the main line unless it is
    /// only the shared start of a branch (practising that branch covers it).
    pub fn practice_lines(&self) -> Vec<usize> {
        let main = &self.lines[0].steps;
        let covered = self.lines[1..].iter().any(|l| l.steps.len() > main.len() && l.steps[..main.len()].iter().zip(main).all(|(a, b)| a.mv == b.mv));
        self.line_choices().into_iter().filter(|&i| i != 0 || !covered).collect()
    }

    /// The side that plays the move at `ply` (counted from the start position).
    pub fn mover(&self, ply: usize) -> Color {
        if ply % 2 == 0 { self.start.side_to_move } else { self.start.side_to_move.opposite() }
    }

    /// Move-number prefix for the move at `ply`: "3." for White, "3..." for Black.
    pub fn move_label(&self, ply: usize) -> String {
        let black_first = self.start.side_to_move == Color::Black;
        let index = ply + black_first as usize;
        let number = self.start.fullmove_number as usize + index / 2;
        if index % 2 == 0 { format!("{number}.") } else { format!("{number}...") }
    }

    /// Moves `steps` as numbered text: "1. e4 e5 2. Nf3".
    pub fn movetext(&self, steps: &[Step]) -> String {
        let mut out = String::new();
        for (ply, s) in steps.iter().enumerate() {
            if !out.is_empty() {
                out.push(' ');
            }
            if self.mover(ply) == Color::White || ply == 0 {
                out.push_str(&self.move_label(ply));
                out.push(' ');
            }
            out.push_str(&s.san);
        }
        out
    }
}

// ---------------------------------------------------------------- parsing

/// Read an opening from the text of a `.opening` file (JSON). Errors say where the problem is.
pub fn parse(text: &str) -> Result<Opening, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let root = object(&root, "the file")?;
    allow_keys(root, &["format", "name", "category", "goal", "side", "intro", "fen", "main", "branches"], "the file")?;

    match root.get("format") {
        Some(Value::Number(n)) if n.as_u64().is_some_and(|v| (1..=FORMAT_VERSION).contains(&v)) => {}
        Some(Value::Number(n)) => {
            return Err(format!("format {n} is not supported (this version of OpenChess reads format {FORMAT_VERSION})"));
        }
        Some(_) => return Err("\"format\" must be a number".into()),
        None => return Err(format!("missing \"format\": {FORMAT_VERSION}")),
    }
    let name = string(root, "name", "the file")?.ok_or("missing \"name\"")?;
    if name.trim().is_empty() {
        return Err("\"name\" is empty".into());
    }
    let side = match string(root, "side", "the file")?.as_deref() {
        Some("white") => Color::White,
        Some("black") => Color::Black,
        Some(other) => return Err(format!("\"side\" must be \"white\" or \"black\", not \"{other}\"")),
        None => return Err("missing \"side\" (\"white\" or \"black\")".into()),
    };
    let category = match string(root, "category", "the file")? {
        None => Category::Opening,
        Some(c) => Category::from_key(&c).ok_or_else(|| {
            let keys: Vec<String> = Category::ALL.iter().map(|c| format!("\"{}\"", c.key())).collect();
            format!("\"category\" must be {}, not \"{c}\"", keys.join(", "))
        })?,
    };
    let goal = match string(root, "goal", "the file")? {
        None => None,
        Some(g) => Some(Goal::from_key(&g).ok_or_else(|| format!("\"goal\" must be \"win\" or \"draw\", not \"{g}\""))?),
    };
    let intro = string(root, "intro", "the file")?.unwrap_or_default();
    let start = match string(root, "fen", "the file")? {
        Some(fen) => Position::from_fen(&fen).map_err(|e| format!("bad \"fen\": {e}"))?,
        None => Position::default(),
    };

    let main_steps = match root.get("main") {
        Some(v) => parse_steps(v, start, "the main line", 0)?.0,
        None => Vec::new(),
    };
    let mut lines =
        vec![Line { name: "Main line".into(), intro: String::new(), steps: main_steps, branch_ply: 0 }];

    let branches = match root.get("branches") {
        Some(Value::Array(a)) => a.as_slice(),
        Some(_) => return Err("\"branches\" must be a list".into()),
        None => &[],
    };
    for (i, b) in branches.iter().enumerate() {
        let what = format!("branch {}", i + 1);
        let b = object(b, &what)?;
        let name = string(b, "name", &what)?.ok_or_else(|| format!("{what} has no \"name\""))?;
        let what = format!("branch \"{name}\"");
        allow_keys(b, &["name", "intro", "parent", "at", "moves"], &what)?;
        if name.trim().is_empty() {
            return Err(format!("branch {} has an empty \"name\"", i + 1));
        }
        if lines[1..].iter().any(|l| l.name == name) {
            return Err(format!("two branches are called \"{name}\""));
        }
        let parent = match string(b, "parent", &what)? {
            None => 0,
            Some(p) => lines[1..].iter().position(|l| l.name == p).map(|k| k + 1).ok_or_else(|| {
                format!("{what}: parent \"{p}\" is not a branch listed above it")
            })?,
        };
        let parent_len = lines[parent].steps.len();
        let at = match b.get("at") {
            None => parent_len,
            Some(v) => {
                let at = v.as_u64().ok_or_else(|| format!("{what}: \"at\" must be a whole number of moves"))? as usize;
                if at > parent_len {
                    let of = if parent == 0 { "the main line".to_string() } else { format!("\"{}\"", lines[parent].name) };
                    return Err(format!("{what}: \"at\" is {at} but {of} only has {parent_len} moves"));
                }
                at
            }
        };
        let mut steps: Vec<Step> = lines[parent].steps[..at].to_vec();
        let mut pos = start;
        for s in &steps {
            pos.make_move(s.mv);
        }
        let moves = b.get("moves").ok_or_else(|| format!("{what} has no \"moves\""))?;
        let (own, _) = parse_steps(moves, pos, &what, at)?;
        if own.is_empty() {
            return Err(format!("{what} has no moves"));
        }
        steps.extend(own);
        let intro = string(b, "intro", &what)?.unwrap_or_default();
        lines.push(Line { name, intro, steps, branch_ply: at });
    }
    if lines.iter().all(|l| l.steps.is_empty()) {
        return Err("the file has no moves: add a \"main\" line or some \"branches\"".into());
    }
    Ok(Opening { name, category, goal, side, intro, start, lines })
}

fn object<'a>(v: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| format!("{what} must be an object {{ ... }}"))
}

fn allow_keys(map: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), String> {
    match map.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(format!("unknown field \"{k}\" in {what} (allowed: {})", allowed.join(", "))),
        None => Ok(()),
    }
}

fn string(map: &Map<String, Value>, key: &str, what: &str) -> Result<Option<String>, String> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("\"{key}\" in {what} must be text")),
    }
}

fn string_list(map: &Map<String, Value>, key: &str, what: &str) -> Result<Vec<String>, String> {
    match map.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_string).ok_or_else(|| format!("\"{key}\" of {what} must be a list of text")))
            .collect(),
        Some(_) => Err(format!("\"{key}\" of {what} must be a list, like [\"e2e4\"]")),
    }
}

/// Parse a list of moves played from `pos`; `first_ply` numbers them for error messages.
fn parse_steps(list: &Value, mut pos: Position, what: &str, first_ply: usize) -> Result<(Vec<Step>, Position), String> {
    let Value::Array(items) = list else {
        return Err(format!("the moves of {what} must be a list"));
    };
    let mut steps = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let n = first_ply + i + 1;
        let (text, say, arrows, marks) = match item {
            Value::String(s) => (s.clone(), String::new(), Vec::new(), Vec::new()),
            Value::Object(o) => {
                let here = format!("move {n} of {what}");
                allow_keys(o, &["move", "say", "arrows", "marks"], &here)?;
                let text = string(o, "move", &here)?.ok_or_else(|| format!("{here} has no \"move\""))?;
                let say = string(o, "say", &here)?.unwrap_or_default();
                let arrows = string_list(o, "arrows", &here)?
                    .iter()
                    .map(|a| parse_arrow(a).ok_or_else(|| format!("{here}: bad arrow \"{a}\" (write it like \"e2e4\")")))
                    .collect::<Result<_, _>>()?;
                let marks = string_list(o, "marks", &here)?
                    .iter()
                    .map(|m| parse_square(m).ok_or_else(|| format!("{here}: bad square \"{m}\" in \"marks\"")))
                    .collect::<Result<_, _>>()?;
                (text, say, arrows, marks)
            }
            _ => return Err(format!("move {n} of {what} must be text like \"Nf3\" or an object {{\"move\": ...}}")),
        };
        let mv = parse_move(&pos, &text).map_err(|e| format!("move {n} of {what}: {e}"))?;
        let san = to_san(&pos, mv);
        pos.make_move(mv);
        steps.push(Step { mv, san, say, arrows, marks });
    }
    Ok((steps, pos))
}

/// "e2e4" or "e2-e4".
fn parse_arrow(text: &str) -> Option<(Square, Square)> {
    let t: String = text.chars().filter(|&c| c != '-').collect();
    if t.len() != 4 {
        return None;
    }
    let (from, to) = (parse_square(&t[..2])?, parse_square(&t[2..])?);
    (from != to).then_some((from, to))
}

/// The same position seen in a mirror (files a and h swapped) and/or with the colours swapped
/// (ranks flipped, White and Black exchanged, the other side to move). Either way the result
/// with best play is the same, for the side that took the original side's place. `None` if
/// castling rights would not survive the change.
pub fn transform(pos: &Position, mirror: bool, swap: bool) -> Option<Position> {
    let fen = pos.to_fen();
    let f: Vec<&str> = fen.split_whitespace().collect();
    if f.len() < 4 || ((mirror || swap) && f[2] != "-") {
        return None;
    }
    let mut ranks: Vec<String> = f[0].split('/').map(String::from).collect();
    let mut side = f[1].to_string();
    let mut ep: Vec<char> = f[3].chars().collect();
    if mirror {
        for r in &mut ranks {
            *r = r.chars().rev().collect();
        }
        if ep.len() == 2 {
            ep[0] = (b'a' + b'h' - ep[0] as u8) as char;
        }
    }
    if swap {
        ranks.reverse();
        for r in &mut ranks {
            *r = r.chars().map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() }).collect();
        }
        side = if side == "w" { "b".into() } else { "w".into() };
        if ep.len() == 2 {
            ep[1] = if ep[1] == '3' { '6' } else { '3' };
        }
    }
    let ep: String = ep.into_iter().collect();
    Position::from_fen(&format!("{} {side} {} {ep} {}", ranks.join("/"), f[2], f[4..].join(" "))).ok()
}

// ---------------------------------------------------------------- the openings folder

/// A file in the openings folder: the opening, or why it could not be read.
pub struct Entry {
    pub file: String,
    pub opening: Result<Opening, String>,
    /// The Lessons tab it is listed under. A broken file goes under the category it names, if
    /// that much can be read, so its error shows up where its author will look for it.
    pub category: Category,
}

/// The category a file names, read leniently (for files that fail to load).
fn guess_category(text: &str) -> Category {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v.get("category")?.as_str().and_then(Category::from_key))
        .unwrap_or_default()
}

/// Where the openings live: `$CHESS_OPENINGS` if set, otherwise an `openings` folder next to
/// the executable or a few levels above it (so `cargo run` finds the repo's folder), or in a
/// macOS bundle's `Contents/Resources`.
pub fn find_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CHESS_OPENINGS") {
        return Some(PathBuf::from(dir));
    }
    let exe = std::env::current_exe().ok()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    find_dir_from(exe.parent()?)
}

fn find_dir_from(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors().take(4) {
        for candidate in [dir.join("openings"), dir.join("Resources").join("openings")] {
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Every `.opening` file in `dir`, sorted: valid openings by name, then broken files.
pub fn load_dir(dir: &Path) -> Result<Vec<Entry>, String> {
    let read = std::fs::read_dir(dir).map_err(|e| format!("cannot open {}: {e}", dir.display()))?;
    let mut entries: Vec<Entry> = read
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == EXTENSION))
        .map(|p| {
            let file = p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            let (opening, category) = match std::fs::read_to_string(&p) {
                Ok(text) => match parse(&text) {
                    Ok(o) => {
                        let c = o.category;
                        (Ok(o), c)
                    }
                    Err(e) => (Err(e), guess_category(&text)),
                },
                Err(e) => (Err(format!("cannot read: {e}")), Category::Opening),
            };
            Entry { file, opening, category }
        })
        .collect();
    entries.sort_by_cached_key(|e| match &e.opening {
        Ok(o) => (0, o.name.to_lowercase()),
        Err(_) => (1, e.file.to_lowercase()),
    });
    Ok(entries)
}

// ---------------------------------------------------------------- lessons

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The move to play is shown with an arrow and explained.
    Guided,
    /// The whole line from the start, from memory; hints on request.
    Practice,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The chapter's introduction is shown; the board waits.
    Briefing,
    Playing,
    /// The chapter is finished (the last one: the lesson is finished).
    Done,
}

/// One pass over a line.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Chapter {
    /// Index into `Opening::lines`.
    pub line: usize,
    pub mode: Mode,
    /// The moves before this are set up on the board without being taught.
    pub from_ply: usize,
}

/// What became of a move the student tried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Correct,
    /// Not this line's move, but another line's move in this position (an index into `Opening::lines`).
    OtherLine(usize),
    Wrong,
}

/// What a lesson covers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Every line, guided: the main line from the start, then each branch from where it leaves
    /// its parent.
    Learn,
    /// From memory, each line from move 1: every line (`None`) or just one (an index into
    /// `Opening::lines`).
    Practice(Option<usize>),
}

pub struct Lesson {
    pub opening: Opening,
    pub plan: Plan,
    pub chapters: Vec<Chapter>,
    pub chapter: usize,
    pub phase: Phase,
    /// Moves of the current line played so far.
    pub ply: usize,
    /// Wrong tries at the current move.
    pub tries: u32,
    /// Practice hints shown for the current move: 0 none, 1 the piece, 2 the move.
    pub hint: u8,
    /// Wrong moves and hints in the current chapter.
    pub mistakes: u32,
    pub hints_used: u32,
}

/// Wrong tries in practice after which the piece to move is shown without asking.
const AUTO_HINT_AFTER: u32 = 2;

impl Lesson {
    pub fn new(opening: Opening, plan: Plan) -> Lesson {
        let chapters = match plan {
            Plan::Learn => opening
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.steps.len() > l.branch_ply)
                .map(|(i, l)| Chapter { line: i, mode: Mode::Guided, from_ply: l.branch_ply })
                .collect(),
            Plan::Practice(Some(i)) => vec![Chapter { line: i.min(opening.lines.len() - 1), mode: Mode::Practice, from_ply: 0 }],
            Plan::Practice(None) => opening
                .practice_lines()
                .into_iter()
                .map(|i| Chapter { line: i, mode: Mode::Practice, from_ply: 0 })
                .collect(),
        };
        Lesson { opening, plan, chapters, chapter: 0, phase: Phase::Briefing, ply: 0, tries: 0, hint: 0, mistakes: 0, hints_used: 0 }
    }

    pub fn current(&self) -> Chapter {
        self.chapters[self.chapter]
    }

    pub fn line(&self) -> &Line {
        &self.opening.lines[self.current().line]
    }

    pub fn is_last_chapter(&self) -> bool {
        self.chapter + 1 == self.chapters.len()
    }

    /// "Main line", or the branch's name.
    pub fn chapter_title(&self) -> &str {
        &self.line().name
    }

    /// Start playing the chapter. Returns the moves to set up on the board, from the start position.
    pub fn begin(&mut self) -> Vec<Move> {
        let from = self.current().from_ply;
        self.phase = Phase::Playing;
        self.ply = from;
        self.tries = 0;
        self.hint = 0;
        self.mistakes = 0;
        self.hints_used = 0;
        self.line().steps[..from].iter().map(|s| s.mv).collect()
    }

    /// The move the line continues with.
    pub fn expected(&self) -> Option<&Step> {
        if self.phase != Phase::Playing { None } else { self.line().steps.get(self.ply) }
    }

    /// The last move played in this chapter (not one of the set-up moves).
    pub fn last_played(&self) -> Option<&Step> {
        if self.phase == Phase::Briefing || self.ply <= self.current().from_ply {
            return None;
        }
        self.line().steps.get(self.ply - 1)
    }

    /// The board is waiting for the student's move.
    pub fn student_turn(&self) -> bool {
        self.expected().is_some() && self.opening.mover(self.ply) == self.opening.side
    }

    /// The other side's move, if it is due: returns it and moves the lesson on.
    pub fn opponent_move(&mut self) -> Option<Move> {
        if self.expected().is_none() || self.student_turn() {
            return None;
        }
        let mv = self.line().steps[self.ply].mv;
        self.advance();
        Some(mv)
    }

    /// Judge the student's move. Only `Correct` moves the lesson on (and should be played).
    pub fn try_move(&mut self, mv: Move) -> Verdict {
        let Some(step) = self.expected().filter(|_| self.student_turn()) else { return Verdict::Wrong };
        if step.mv == mv {
            self.advance();
            return Verdict::Correct;
        }
        self.tries += 1;
        self.mistakes += 1;
        if self.current().mode == Mode::Practice && self.tries >= AUTO_HINT_AFTER && self.hint == 0 {
            self.hint = 1;
        }
        let played = &self.line().steps[..self.ply];
        let other = self.opening.lines.iter().position(|l| {
            l.steps.len() > self.ply
                && l.steps[self.ply].mv == mv
                && l.steps[..self.ply].iter().zip(played).all(|(a, b)| a.mv == b.mv)
        });
        match other {
            Some(i) => Verdict::OtherLine(i),
            None => Verdict::Wrong,
        }
    }

    /// Show more of the answer in practice: first the piece, then the move.
    pub fn more_hint(&mut self) {
        if self.student_turn() && self.current().mode == Mode::Practice && self.hint < 2 {
            self.hint += 1;
            self.hints_used += 1;
        }
    }

    fn advance(&mut self) {
        self.ply += 1;
        self.tries = 0;
        self.hint = 0;
        if self.ply >= self.line().steps.len() {
            self.phase = Phase::Done;
        }
    }

    /// On to the next chapter's briefing (does nothing after the last one).
    pub fn next_chapter(&mut self) {
        if !self.is_last_chapter() {
            self.chapter += 1;
            self.phase = Phase::Briefing;
            self.ply = 0;
        }
    }

    /// Back to the current chapter's briefing.
    pub fn restart_chapter(&mut self) {
        self.phase = Phase::Briefing;
        self.ply = 0;
    }

    /// Back to the first chapter.
    pub fn restart(&mut self) {
        self.chapter = 0;
        self.restart_chapter();
    }
}

/// "knight on g1", for practice hints.
pub fn piece_on(pos: &Position, s: Square) -> String {
    let kind = match pos.piece_at(s).map(|p| p.kind) {
        Some(Kind::Pawn) => "pawn",
        Some(Kind::Knight) => "knight",
        Some(Kind::Bishop) => "bishop",
        Some(Kind::Rook) => "rook",
        Some(Kind::Queen) => "queen",
        Some(Kind::King) => "king",
        None => "piece",
    };
    format!("{kind} on {}", square_name(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITALIAN: &str = r#"{
      "format": 1,
      "name": "Italian Game",
      "side": "white",
      "intro": "Develop quickly and aim at f7.",
      "main": [
        {"move": "e4", "say": "Take the centre.", "arrows": ["e2e4"]},
        "e5",
        {"move": "Nf3", "say": "Attack e5."},
        "Nc6",
        {"move": "Bc4", "say": "Eye f7.", "marks": ["f7"], "arrows": ["c4-f7"]}
      ],
      "branches": [
        {"name": "Giuoco Piano", "intro": "Black copies.", "moves": ["Bc5", {"move": "c3", "say": "Prepare d4."}]},
        {"name": "Two Knights", "moves": ["Nf6", "Ng5"]},
        {"name": "Evans Gambit", "parent": "Giuoco Piano", "at": 6, "moves": ["b4"]}
      ]
    }"#;

    fn mv(o: &Opening, line: usize, ply: usize) -> Move {
        o.lines[line].steps[ply].mv
    }

    #[test]
    fn parses_main_line_and_branches() {
        let o = parse(ITALIAN).unwrap();
        assert_eq!(o.name, "Italian Game");
        assert_eq!(o.side, Color::White);
        assert_eq!(o.lines.len(), 4);
        assert_eq!(o.movetext(&o.lines[0].steps), "1. e4 e5 2. Nf3 Nc6 3. Bc4");
        assert_eq!(o.movetext(&o.lines[1].steps), "1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 4. c3");
        assert_eq!(o.lines[1].branch_ply, 5);
        assert_eq!(o.movetext(&o.lines[3].steps), "1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 4. b4");
        assert_eq!(o.lines[3].branch_ply, 6);
        let bc4 = &o.lines[0].steps[4];
        assert_eq!(bc4.marks, vec![parse_square("f7").unwrap()]);
        assert_eq!(bc4.arrows, vec![(parse_square("c4").unwrap(), parse_square("f7").unwrap())]);
        assert_eq!(o.lines[1].steps[6].say, "Prepare d4.");
    }

    #[test]
    fn move_labels_follow_the_start_position() {
        let o = parse(ITALIAN).unwrap();
        assert_eq!(o.move_label(0), "1.");
        assert_eq!(o.move_label(1), "1...");
        assert_eq!(o.move_label(4), "3.");
        let black = parse(r#"{"format":1,"name":"x","side":"black","fen":"rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1","main":["c5","Nf3"]}"#).unwrap();
        assert_eq!(black.move_label(0), "1...");
        assert_eq!(black.movetext(&black.lines[0].steps), "1... c5 2. Nf3");
    }

    #[test]
    fn errors_say_where() {
        let cases = [
            ("{", "not valid JSON"),
            (r#"{"name":"x","side":"white","main":["e4"]}"#, "missing \"format\""),
            (r#"{"format":2,"name":"x","side":"white","main":["e4"]}"#, "not supported"),
            (r#"{"format":1,"side":"white","main":["e4"]}"#, "missing \"name\""),
            (r#"{"format":1,"name":"x","side":"red","main":["e4"]}"#, "\"side\" must be"),
            (r#"{"format":1,"name":"x","side":"white","main":["e4"],"colour":1}"#, "unknown field \"colour\""),
            (r#"{"format":1,"name":"x","side":"white","main":["e4","e5","Ke3"]}"#, "move 3 of the main line"),
            (r#"{"format":1,"name":"x","side":"white","main":[{"move":"e4","sya":"hi"}]}"#, "unknown field \"sya\" in move 1"),
            (r#"{"format":1,"name":"x","side":"white","main":[{"move":"e4","arrows":["e9e4"]}]}"#, "bad arrow"),
            (r#"{"format":1,"name":"x","side":"white","main":[]}"#, "no moves"),
            (r#"{"format":1,"name":"x","side":"white","main":["e4"],"branches":[{"name":"a","moves":["e5"]},{"name":"a","moves":["c5"]}]}"#, "two branches"),
            (r#"{"format":1,"name":"x","side":"white","main":["e4"],"branches":[{"name":"a","parent":"b","moves":["e5"]}]}"#, "parent \"b\""),
            (r#"{"format":1,"name":"x","side":"white","main":["e4"],"branches":[{"name":"a","at":3,"moves":["e5"]}]}"#, "only has 1 moves"),
            (r#"{"format":1,"name":"x","side":"white","main":["e4"],"branches":[{"name":"a","moves":["Nf3"]}]}"#, "move 2 of branch \"a\""),
            (r#"{"format":1,"name":"x","side":"white","main":["e4"],"branches":[{"name":"a","moves":[]}]}"#, "has no moves"),
            (r#"{"format":1,"name":"x","category":"traps","side":"white","main":["e4"]}"#, "\"category\" must be"),
        ];
        for (text, expected) in cases {
            let err = parse(text).err().unwrap_or_else(|| panic!("{text} should fail"));
            assert!(err.contains(expected), "{text}\n  gave: {err}\n  expected: {expected}");
        }
    }

    #[test]
    fn goals() {
        assert_eq!(parse(ITALIAN).unwrap().goal, None);
        let o = parse(r#"{"format":1,"name":"x","category":"endgame","goal":"draw","side":"black","fen":"8/8/8/5k2/P7/8/8/7K b - - 0 1","main":["Ke5"]}"#).unwrap();
        assert_eq!(o.goal, Some(Goal::Draw));
        let err = parse(r#"{"format":1,"name":"x","goal":"lose","side":"white","main":["e4"]}"#).unwrap_err();
        assert!(err.contains("\"goal\" must be"), "{err}");
    }

    #[test]
    fn transforms_keep_the_position() {
        let pos = Position::from_fen("8/8/8/8/8/8/4P3/4K2k w - - 3 40").unwrap();
        let fen = |m, s| transform(&pos, m, s).unwrap().to_fen();
        assert_eq!(fen(false, false), pos.to_fen());
        assert_eq!(fen(true, false), "8/8/8/8/8/8/3P4/k2K4 w - - 3 40");
        assert_eq!(fen(false, true), "4k2K/4p3/8/8/8/8/8/8 b - - 3 40");
        assert_eq!(fen(true, true), "K2k4/3p4/8/8/8/8/8/8 b - - 3 40");
        let ep = Position::from_fen("4k3/8/8/8/3pP3/8/8/4K3 b - e3 0 1").unwrap();
        assert_eq!(transform(&ep, true, true).unwrap().to_fen(), "3k4/8/8/3pP3/8/8/8/3K4 w - d6 0 1");
        // Castling rights can't be mirrored.
        assert!(transform(&Position::default(), true, false).is_none());
        assert!(transform(&Position::default(), false, false).is_some());
    }

    #[test]
    fn categories() {
        assert_eq!(parse(ITALIAN).unwrap().category, Category::Opening);
        let trap = r#"{"format":1,"name":"x","category":"trap","side":"white","main":["e4"]}"#;
        assert_eq!(parse(trap).unwrap().category, Category::Trap);
        // A broken file is still listed under the category it names.
        assert_eq!(guess_category(r#"{"format":1,"category":"endgame","side":"white"}"#), Category::Endgame);
        assert_eq!(guess_category("{"), Category::Opening);
    }

    #[test]
    fn branches_can_leave_the_main_line_early() {
        let o = parse(r#"{"format":1,"name":"x","side":"black","main":["e4","e5","Nf3"],"branches":[{"name":"KG","at":2,"moves":["f4","exf4"]}]}"#).unwrap();
        assert_eq!(o.movetext(&o.lines[1].steps), "1. e4 e5 2. f4 exf4");
        // A file with only branches has no main-line chapter.
        let o = parse(r#"{"format":1,"name":"x","side":"white","branches":[{"name":"a","moves":["e4"]},{"name":"b","moves":["d4"]}]}"#).unwrap();
        let lesson = Lesson::new(o.clone(), Plan::Learn);
        assert_eq!(lesson.chapters.iter().map(|c| c.line).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(Lesson::new(o, Plan::Practice(None)).chapters.len(), 2);
    }

    #[test]
    fn chapter_order() {
        let order = |lesson: Lesson| lesson.chapters.iter().map(|c| (c.line, c.mode, c.from_ply)).collect::<Vec<_>>();
        let o = parse(ITALIAN).unwrap();
        // Learn: every line guided, each branch from where it starts.
        assert_eq!(
            order(Lesson::new(o.clone(), Plan::Learn)),
            vec![(0, Mode::Guided, 0), (1, Mode::Guided, 5), (2, Mode::Guided, 5), (3, Mode::Guided, 6)]
        );
        // Practise all: every line from move 1. The main line is only the branches' shared
        // start here, so practising the branches covers it.
        assert_eq!(o.practice_lines(), vec![1, 2, 3]);
        assert_eq!(order(Lesson::new(o.clone(), Plan::Practice(None))), vec![(1, Mode::Practice, 0), (2, Mode::Practice, 0), (3, Mode::Practice, 0)]);
        // Practise one line, the main line included.
        assert_eq!(o.line_choices(), vec![0, 1, 2, 3]);
        assert_eq!(order(Lesson::new(o.clone(), Plan::Practice(Some(0)))), vec![(0, Mode::Practice, 0)]);
        assert_eq!(order(Lesson::new(o, Plan::Practice(Some(2)))), vec![(2, Mode::Practice, 0)]);
        // A main line with moves of its own (a branch leaves it early) is practised too.
        let o = parse(r#"{"format":1,"name":"x","side":"black","main":["e4","e5","Nf3"],"branches":[{"name":"KG","at":2,"moves":["f4"]}]}"#).unwrap();
        assert_eq!(o.practice_lines(), vec![0, 1]);
        // Without branches: the main line, learnt or practised.
        let single = parse(r#"{"format":1,"name":"x","side":"white","main":["e4"]}"#).unwrap();
        assert_eq!(order(Lesson::new(single.clone(), Plan::Learn)), vec![(0, Mode::Guided, 0)]);
        assert_eq!(order(Lesson::new(single, Plan::Practice(None))), vec![(0, Mode::Practice, 0)]);
    }

    #[test]
    fn playing_through_a_lesson() {
        let o = parse(ITALIAN).unwrap();
        let mut lesson = Lesson::new(o.clone(), Plan::Learn);
        assert_eq!(lesson.phase, Phase::Briefing);
        assert!(!lesson.student_turn());

        // Main line, guided: the student plays White, the lesson answers for Black.
        assert!(lesson.begin().is_empty());
        assert!(lesson.student_turn());
        assert_eq!(lesson.opponent_move(), None);
        assert_eq!(lesson.try_move(mv(&o, 0, 2)), Verdict::Wrong); // Nf3 before e4
        assert_eq!(lesson.try_move(mv(&o, 0, 0)), Verdict::Correct);
        assert_eq!(lesson.last_played().unwrap().san, "e4");
        assert_eq!(lesson.opponent_move(), Some(mv(&o, 0, 1)));
        assert_eq!(lesson.try_move(mv(&o, 0, 2)), Verdict::Correct);
        assert_eq!(lesson.opponent_move(), Some(mv(&o, 0, 3)));
        assert_eq!(lesson.try_move(mv(&o, 0, 4)), Verdict::Correct);
        assert_eq!(lesson.phase, Phase::Done);
        assert_eq!(lesson.mistakes, 1);

        // Giuoco Piano, guided: set up from the branch point, Black's Bc5 comes first.
        lesson.next_chapter();
        assert_eq!(lesson.phase, Phase::Briefing);
        assert_eq!(lesson.chapter_title(), "Giuoco Piano");
        assert_eq!(lesson.begin(), o.lines[1].steps[..5].iter().map(|s| s.mv).collect::<Vec<_>>());
        assert_eq!(lesson.mistakes, 0);
        assert!(lesson.last_played().is_none());
        assert_eq!(lesson.opponent_move(), Some(mv(&o, 1, 5)));
        // b4 is the Evans Gambit's move, not this line's.
        assert_eq!(lesson.try_move(mv(&o, 3, 6)), Verdict::OtherLine(3));
        assert_eq!(lesson.try_move(mv(&o, 1, 6)), Verdict::Correct);
        assert_eq!(lesson.phase, Phase::Done);

        // Giuoco Piano, practice: from the start, with hints.
        let mut lesson = Lesson::new(o.clone(), Plan::Practice(Some(1)));
        assert_eq!(lesson.current().mode, Mode::Practice);
        assert!(lesson.begin().is_empty());
        let wrong = Move { from: parse_square("a2").unwrap(), to: parse_square("a3").unwrap(), promotion: None };
        assert_eq!(lesson.try_move(wrong), Verdict::Wrong);
        assert_eq!(lesson.hint, 0);
        assert_eq!(lesson.try_move(wrong), Verdict::Wrong);
        assert_eq!(lesson.hint, 1, "the piece is shown after two wrong tries");
        lesson.more_hint();
        assert_eq!((lesson.hint, lesson.hints_used), (2, 1));
        lesson.more_hint();
        assert_eq!(lesson.hint, 2);
        assert_eq!(lesson.try_move(mv(&o, 1, 0)), Verdict::Correct);
        assert_eq!(lesson.hint, 0);
        for ply in 1..o.lines[1].steps.len() {
            match lesson.opponent_move() {
                Some(m) => assert_eq!(m, mv(&o, 1, ply)),
                None => assert_eq!(lesson.try_move(mv(&o, 1, ply)), Verdict::Correct),
            }
        }
        assert_eq!(lesson.phase, Phase::Done);
        assert_eq!((lesson.mistakes, lesson.hints_used), (2, 1));

        assert!(lesson.is_last_chapter());

        // Skip to the end of a longer lesson.
        let mut lesson = Lesson::new(o.clone(), Plan::Learn);
        while !lesson.is_last_chapter() {
            lesson.next_chapter();
        }
        lesson.next_chapter();
        assert_eq!(lesson.chapter, lesson.chapters.len() - 1);
        lesson.restart();
        assert_eq!((lesson.chapter, lesson.phase), (0, Phase::Briefing));
    }

    #[test]
    fn finds_the_folder_above_the_executable() {
        let root = std::env::temp_dir().join(format!("openchess-test-{}", std::process::id()));
        let bin = root.join("target").join("release");
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(find_dir_from(&bin), None);
        std::fs::create_dir_all(root.join("openings")).unwrap();
        std::fs::write(root.join("openings").join("b.opening"), ITALIAN).unwrap();
        std::fs::write(root.join("openings").join("a.opening"), "{}").unwrap();
        std::fs::write(root.join("openings").join("notes.txt"), "ignored").unwrap();
        let dir = find_dir_from(&bin).unwrap();
        assert_eq!(dir, root.join("openings"));
        let entries = load_dir(&dir).unwrap();
        let files: Vec<&str> = entries.iter().map(|e| e.file.as_str()).collect();
        assert_eq!(files, vec!["b.opening", "a.opening"], "valid openings first");
        assert!(entries[1].opening.is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Every opening shipped in the repo's `openings/` folder must load.
    #[test]
    fn bundled_openings_are_valid() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("openings");
        for e in load_dir(&dir).unwrap() {
            if let Err(err) = e.opening {
                panic!("openings/{}: {err}", e.file);
            }
        }
    }
}
