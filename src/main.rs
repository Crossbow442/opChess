mod analysis;
mod bot;
mod engine;
#[cfg(test)]
mod engine_old;
mod game;
mod notation;
mod opening;
mod pieces;
mod position;
mod settings;

use std::cell::RefCell;

use macroquad::miniquad::window::{clipboard_get, clipboard_set};
use macroquad::prelude::*;

use analysis::Analyzer;
use bot::{Bot, Level, SideChoice};
use game::{Game, Outcome};
use opening::{Lesson, Mode, Phase, Verdict};
use pieces::{PIECE_SETS, PieceArt};
use position::{Color as Side, Kind, Move, Piece, Position, Square, file_of, rank_of, sq};
use settings::{BOARD_THEMES, Settings};

// Layout is designed for a 1100x760 window and scaled to the actual window size.
const DESIGN_W: f32 = 1112.0;
const DESIGN_H: f32 = 760.0;
const BAR_X: f32 = 34.0;
const BAR_W: f32 = 24.0;
const BOARD_X: f32 = 76.0;
const BOARD_Y: f32 = 50.0;
const SQUARE: f32 = 80.0;
const PANEL_X: f32 = 752.0;
const PANEL_W: f32 = 330.0;

const BG: Color = Color::new(0.16, 0.165, 0.19, 1.0);
const PANEL_BG: Color = Color::new(0.21, 0.215, 0.245, 1.0);
const TEXT: Color = Color::new(0.92, 0.92, 0.93, 1.0);
const TEXT_DIM: Color = Color::new(0.62, 0.63, 0.67, 1.0);
const LAST_MOVE: Color = Color::new(0.95, 0.85, 0.2, 0.38);
const SELECTED: Color = Color::new(0.35, 0.75, 0.95, 0.45);
const CHECK: Color = Color::new(0.9, 0.15, 0.15, 0.6);
const HINT: Color = Color::new(0.1, 0.1, 0.1, 0.25);
const BUTTON: Color = Color::new(0.30, 0.31, 0.36, 1.0);
const BUTTON_HOVER: Color = Color::new(0.38, 0.39, 0.45, 1.0);
const ACCENT: Color = Color::new(0.35, 0.75, 0.95, 1.0);
const ERROR: Color = Color::new(0.95, 0.45, 0.45, 1.0);
const GOOD: Color = Color::new(0.45, 0.85, 0.5, 1.0);
/// Lessons: the arrow for the move to play, the author's own arrows, marked squares,
/// and the square of the piece to move (a practice hint).
const ARROW_MOVE: Color = Color::new(0.2, 0.72, 0.32, 0.82);
const ARROW_NOTE: Color = Color::new(1.0, 0.6, 0.1, 0.82);
const MARK: Color = Color::new(0.92, 0.32, 0.22, 0.5);
const HINT_SQUARE: Color = Color::new(0.2, 0.72, 0.32, 0.5);
/// Seconds before the lesson plays the other side's move.
const LESSON_REPLY_DELAY: f64 = 0.6;

fn window_conf() -> Conf {
    Conf {
        window_title: "OpenChess".to_owned(),
        window_width: DESIGN_W as i32,
        window_height: DESIGN_H as i32,
        high_dpi: true,
        window_resizable: true,
        sample_count: 4,
        ..Default::default()
    }
}

fn load_font(paths: &[&str]) -> Option<Font> {
    paths.iter().find_map(|p| {
        let bytes = std::fs::read(p).ok()?;
        let mut font = load_ttf_font_from_bytes(&bytes).ok()?;
        font.set_filter(FilterMode::Linear);
        Some(font)
    })
}

struct Fonts {
    ui: Option<Font>,
}

/// Window-scaled layout helpers.
#[derive(Copy, Clone)]
struct Layout {
    s: f32,
    ox: f32,
    oy: f32,
}

impl Layout {
    fn current() -> Layout {
        let s = (screen_width() / DESIGN_W).min(screen_height() / DESIGN_H);
        // Center the design area in the window.
        let ox = (screen_width() - DESIGN_W * s) / 2.0;
        let oy = (screen_height() - DESIGN_H * s) / 2.0;
        Layout { s, ox, oy }
    }
    fn x(&self, v: f32) -> f32 {
        self.ox + v * self.s
    }
    fn y(&self, v: f32) -> f32 {
        self.oy + v * self.s
    }
    fn len(&self, v: f32) -> f32 {
        v * self.s
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.x(x), self.y(y), self.len(w), self.len(h))
    }
}

/// A game against the computer in progress (or just finished).
struct BotGame {
    level: Level,
    /// The colour the player has.
    human: Side,
    show_eval: bool,
    /// The ply count when the bot was last asked for a move.
    requested_at: Option<usize>,
    /// The end of the game has been announced.
    announced: bool,
}

/// A bot-vs-bot match: one or more games between bots A and B, alternating colours.
struct BotMatch {
    a: Level,
    b: Level,
    games_total: usize,
    /// Finished games, oldest first. The game being played is `App::game`.
    finished: Vec<Game>,
    a_score: f32,
    b_score: f32,
    /// The ply count when the bot was last asked for a move.
    requested_at: Option<usize>,
    /// When the current game ended; the next one starts `MATCH_PAUSE` seconds later.
    ended_at: Option<f64>,
}

/// Seconds between the end of one match game and the start of the next.
const MATCH_PAUSE: f64 = 2.0;

impl BotMatch {
    /// Bot A has White in games 1, 3, 5... (`game` counts from 0).
    fn a_is_white(game: usize) -> bool {
        game % 2 == 0
    }

    /// (White's level, Black's level) in game `game`.
    fn levels(&self, game: usize) -> (Level, Level) {
        if Self::a_is_white(game) { (self.a, self.b) } else { (self.b, self.a) }
    }

    /// Display names for bots A and B (marked A/B when the levels are equal).
    fn names(&self) -> (String, String) {
        let (a, b) = (self.a.label(), self.b.label());
        if a == b { (format!("{a} (A)"), format!("{b} (B)")) } else { (a, b) }
    }

    fn score_line(&self) -> String {
        let points = |s: f32| if s.fract() == 0.0 { format!("{}", s as u32) } else { format!("{s:.1}") };
        let (a, b) = self.names();
        format!("{a} {}-{} {b}", points(self.a_score), points(self.b_score))
    }

    /// A fresh game `game` of the match, with PGN tags filled in.
    fn new_game(&self, game: usize) -> Game {
        let mut g = Game::new();
        let (white, black) = self.levels(game);
        g.set_tag("Event", "Bot match");
        g.set_tag("Round", &(game + 1).to_string());
        g.set_tag("White", &format!("OpenChess bot ({})", white.label()));
        g.set_tag("Black", &format!("OpenChess bot ({})", black.label()));
        g
    }
}

/// Lesson highlights for the board: tinted squares (under the pieces) and arrows (over them).
#[derive(Default)]
struct Annotations {
    squares: Vec<(Square, Color)>,
    arrows: Vec<(Square, Square, Color)>,
}

struct Message {
    text: String,
    is_error: bool,
    shown_at: f64,
}

struct App {
    game: Game,
    fonts: Fonts,
    flipped: bool,
    selected: Option<Square>,
    /// Mouse is held down on the selected piece and it follows the cursor.
    dragging: bool,
    /// The press that started the current drag landed on an already-selected piece.
    press_on_selected: bool,
    /// A promotion move waiting for the player to choose a piece.
    pending_promotion: Option<(Square, Square)>,
    history_scroll: usize,
    /// (viewed game, viewed ply, move count) when the move list last scrolled; None forces a scroll.
    history_key: Option<(Option<usize>, usize, usize)>,
    message: Option<Message>,
    analyzer: Analyzer,
    /// The position the analyzer was last asked about.
    analyzed: Option<Position>,
    /// White's share of the eval bar: displayed value (animated) and target.
    bar_shown: f32,
    bar_target: f32,
    settings: Settings,
    /// Save settings changes to disk (off for debug screenshots).
    persist_settings: bool,
    show_settings: bool,
    /// Piece textures are created lazily while drawing, hence the RefCell.
    art: RefCell<PieceArt>,
    /// The bot's engine thread, started the first time the bot panel opens.
    bot: Option<Bot>,
    bot_game: Option<BotGame>,
    show_bot_setup: bool,
    bot_match: Option<BotMatch>,
    /// Browsing: a finished match game to show instead of the current one.
    view_game: Option<usize>,
    /// Browsing: show the position after this many moves instead of the latest one.
    view_ply: Option<usize>,
    /// Which rating slider is being dragged.
    slider_drag: Option<u8>,
    /// When Resign was first clicked; a second click within a few seconds confirms.
    resign_armed_at: Option<f64>,
    /// The openings list is open in the side panel.
    show_openings: bool,
    /// The openings folder and what was found in it (re-read whenever the list opens).
    library_dir: Option<std::path::PathBuf>,
    library: Result<Vec<opening::Entry>, String>,
    openings_scroll: usize,
    /// A broken opening file whose error is shown under the list.
    openings_detail: Option<usize>,
    lesson: Option<Lesson>,
    /// The lesson plays the other side's move no earlier than this.
    lesson_reply_at: f64,
    /// What the lesson said about the student's last try: (text, is_error).
    lesson_feedback: Option<(String, bool)>,
}

impl App {
    fn new(fonts: Fonts, art: PieceArt, settings: Settings, persist_settings: bool) -> App {
        let mut analyzer = Analyzer::new();
        analyzer.set_use_stockfish(settings.use_stockfish);
        App {
            game: Game::new(),
            fonts,
            flipped: false,
            selected: None,
            dragging: false,
            press_on_selected: false,
            pending_promotion: None,
            history_scroll: 0,
            history_key: None,
            message: None,
            analyzer,
            analyzed: None,
            bar_shown: 0.5,
            bar_target: 0.5,
            settings,
            persist_settings,
            show_settings: false,
            art: RefCell::new(art),
            bot: None,
            bot_game: None,
            show_bot_setup: false,
            bot_match: None,
            view_game: None,
            view_ply: None,
            slider_drag: None,
            resign_armed_at: None,
            show_openings: false,
            library_dir: None,
            library: Ok(Vec::new()),
            openings_scroll: 0,
            openings_detail: None,
            lesson: None,
            lesson_reply_at: 0.0,
            lesson_feedback: None,
        }
    }

    fn notify(&mut self, text: impl Into<String>, is_error: bool) {
        self.message = Some(Message { text: text.into(), is_error, shown_at: get_time() });
    }

    fn reset_interaction(&mut self) {
        self.selected = None;
        self.dragging = false;
        self.pending_promotion = None;
        self.go_live();
    }

    fn load_game(&mut self, game: Game, what: &str) {
        self.leave_bot_game();
        self.leave_match();
        self.leave_lesson();
        let n = game.moves().len();
        self.game = game;
        self.reset_interaction();
        self.history_key = None; // force scroll to the end
        let detail = if n > 0 { format!(" ({n} half-moves)") } else { String::new() };
        self.notify(format!("Loaded {what}{detail}"), false);
    }

    // ------------------------------------------------------------ board geometry

    fn square_rect(&self, l: &Layout, s: Square) -> Rect {
        let (col, row) = if self.flipped { (7 - file_of(s), rank_of(s)) } else { (file_of(s), 7 - rank_of(s)) };
        l.rect(BOARD_X + col as f32 * SQUARE, BOARD_Y + row as f32 * SQUARE, SQUARE, SQUARE)
    }

    fn square_at(&self, l: &Layout, (mx, my): (f32, f32)) -> Option<Square> {
        let col = ((mx - l.x(BOARD_X)) / l.len(SQUARE)).floor();
        let row = ((my - l.y(BOARD_Y)) / l.len(SQUARE)).floor();
        if !(0.0..8.0).contains(&col) || !(0.0..8.0).contains(&row) {
            return None;
        }
        let (col, row) = (col as u8, row as u8);
        Some(if self.flipped { sq(7 - col, row) } else { sq(col, 7 - row) })
    }

    fn moves_from(&self, from: Square) -> impl Iterator<Item = Move> + '_ {
        self.game.legal_moves().iter().copied().filter(move |m| m.from == from)
    }

    fn can_move(&self, from: Square, to: Square) -> bool {
        self.moves_from(from).any(|m| m.to == to)
    }

    fn movable_piece(&self, s: Square) -> bool {
        !self.game.is_over()
            && self.human_to_move()
            && self.game.position().piece_at(s).is_some_and(|p| p.color == self.game.position().side_to_move)
    }

    /// False while it is the bot's turn, always in a bot match, and in a lesson unless the
    /// lesson is waiting for the student's move.
    fn human_to_move(&self) -> bool {
        self.bot_match.is_none()
            && self.bot_game.as_ref().is_none_or(|b| b.human == self.game.position().side_to_move)
            && self.lesson.as_ref().is_none_or(|ls| ls.student_turn())
    }

    // ------------------------------------------------------------ browsing

    /// The game on the board: the current one, or a finished match game being reviewed.
    fn shown_game(&self) -> &Game {
        match (self.view_game, &self.bot_match) {
            (Some(i), Some(m)) if i < m.finished.len() => &m.finished[i],
            _ => &self.game,
        }
    }

    /// How many moves of the shown game are on the board.
    fn shown_ply(&self) -> usize {
        let n = self.shown_game().moves().len();
        self.view_ply.map_or(n, |p| p.min(n))
    }

    /// Showing the current game's latest position (the board accepts moves only then).
    fn is_live(&self) -> bool {
        self.view_game.is_none() && self.view_ply.is_none()
    }

    fn shown_position(&self) -> Position {
        match self.view_ply {
            None => *self.shown_game().position(),
            Some(_) => self.shown_game().position_at(self.shown_ply()),
        }
    }

    /// The shown game's result, if the board shows its final position.
    fn shown_outcome(&self) -> Option<Outcome> {
        let g = self.shown_game();
        if self.shown_ply() == g.moves().len() { g.outcome() } else { None }
    }

    fn shown_last_move(&self) -> Option<Move> {
        let ply = self.shown_ply();
        ply.checked_sub(1).map(|i| self.shown_game().moves()[i])
    }

    fn go_live(&mut self) {
        self.view_game = None;
        self.view_ply = None;
    }

    /// Show the position after `ply` moves of the shown game (its end: follow new moves).
    fn view_at(&mut self, ply: usize) {
        let n = self.shown_game().moves().len();
        self.view_ply = if ply >= n { None } else { Some(ply) };
        self.selected = None;
        self.dragging = false;
        self.pending_promotion = None;
    }

    fn step_view(&mut self, delta: isize) {
        let ply = (self.shown_ply() as isize + delta).max(0) as usize;
        self.view_at(ply);
    }

    /// Switch to an earlier (negative) or later (positive) game of the match, at its end.
    fn step_game(&mut self, delta: isize) {
        let Some(m) = &self.bot_match else { return };
        let latest = m.finished.len();
        let current = self.view_game.unwrap_or(latest);
        let target = (current as isize + delta).clamp(0, latest as isize) as usize;
        if target == current {
            let text = if delta < 0 { "This is the first game" } else { "This is the latest game" };
            self.notify(text, false);
            return;
        }
        self.view_game = (target < latest).then_some(target);
        self.view_ply = None;
        self.selected = None;
    }

    // ------------------------------------------------------------ bot matches

    fn start_match(&mut self) {
        self.leave_bot_game();
        self.leave_lesson();
        self.bot.get_or_insert_with(Bot::new).cancel();
        let m = BotMatch {
            a: self.settings.match_a,
            b: self.settings.match_b,
            games_total: self.settings.match_games.max(1),
            finished: Vec::new(),
            a_score: 0.0,
            b_score: 0.0,
            requested_at: None,
            ended_at: None,
        };
        self.game = m.new_game(0);
        let (a, b) = m.names();
        let games = m.games_total;
        self.bot_match = Some(m);
        self.reset_interaction();
        self.history_key = None;
        self.flipped = false;
        self.show_bot_setup = false;
        self.save_settings();
        let plural = if games == 1 { "game" } else { "games" };
        self.notify(format!("Bot match: {a} vs {b}, {games} {plural}"), false);
    }

    /// Back to free play with the current game's position on the board.
    fn leave_match(&mut self) {
        if self.bot_match.take().is_some() {
            if let Some(bot) = &self.bot {
                bot.cancel();
            }
            self.go_live();
        }
    }

    /// Play the bots' moves, score finished games and start the next one.
    fn update_match(&mut self) {
        let (Some(m), Some(bot)) = (&mut self.bot_match, &self.bot) else { return };
        let index = m.finished.len();
        self.game.apply_fifty_move_rule();
        if let Some(outcome) = self.game.outcome() {
            let now = get_time();
            match m.ended_at {
                None => {
                    m.ended_at = Some(now);
                    let white_points = match outcome {
                        Outcome::Checkmate { winner } | Outcome::Resignation { winner } => {
                            if winner == Side::White { 1.0 } else { 0.0 }
                        }
                        _ => 0.5,
                    };
                    let a_points = if BotMatch::a_is_white(index) { white_points } else { 1.0 - white_points };
                    m.a_score += a_points;
                    m.b_score += 1.0 - a_points;
                    if index + 1 >= m.games_total {
                        let text = format!("Match over: {}", m.score_line());
                        self.notify(text, false);
                    }
                }
                Some(t) if now - t >= MATCH_PAUSE && index + 1 < m.games_total => {
                    let next = m.new_game(index + 1);
                    m.finished.push(std::mem::replace(&mut self.game, next));
                    m.requested_at = None;
                    m.ended_at = None;
                    // Someone browsing the game that just ended keeps looking at it.
                    if self.view_game.is_none() && self.view_ply.is_some() {
                        self.view_game = Some(index);
                    }
                }
                _ => {}
            }
            return;
        }
        let ply = self.game.moves().len();
        if m.requested_at != Some(ply) {
            let (white, black) = m.levels(index);
            let level = if self.game.position().side_to_move == Side::White { white } else { black };
            bot.request(self.game.start_position(), self.game.moves(), level);
            m.requested_at = Some(ply);
        }
        if let Some(mv) = bot.take() {
            if let Err(e) = self.game.play(mv) {
                self.notify(format!("Bot: {e}"), true);
            }
        }
    }

    // ------------------------------------------------------------ bot games

    fn open_bot_setup(&mut self) {
        // Start the engine now so it is ready by the time the game starts.
        self.bot.get_or_insert_with(Bot::new);
        self.show_bot_setup = true;
        self.show_settings = false;
        self.show_openings = false;
    }

    fn start_bot_game(&mut self) {
        self.leave_match();
        self.leave_lesson();
        let level = self.settings.bot_level;
        let human = self.settings.bot_side.resolve();
        self.bot.get_or_insert_with(Bot::new).cancel();
        let mut game = Game::new();
        let bot_name = format!("OpenChess bot ({})", level.label());
        game.set_tag("Event", "Game vs bot");
        let (white, black) = if human == Side::White { ("You", bot_name.as_str()) } else { (bot_name.as_str(), "You") };
        game.set_tag("White", white);
        game.set_tag("Black", black);
        self.game = game;
        self.reset_interaction();
        self.history_key = None;
        self.flipped = human == Side::Black;
        self.bot_game = Some(BotGame {
            level,
            human,
            show_eval: self.settings.bot_show_eval,
            requested_at: None,
            announced: false,
        });
        self.show_bot_setup = false;
        self.resign_armed_at = None;
        self.save_settings();
        self.notify(format!("New game vs bot {} - you play {}", level.label(), human.name()), false);
    }

    /// Back to free play, keeping the position on the board.
    fn leave_bot_game(&mut self) {
        if let Some(bot) = &self.bot {
            bot.cancel();
        }
        self.bot_game = None;
        self.resign_armed_at = None;
    }

    /// Ask the bot for a move when it is its turn, and play it once it arrives.
    fn update_bot(&mut self) {
        let (Some(bg), Some(bot)) = (&mut self.bot_game, &self.bot) else { return };
        if let Some(o) = self.game.outcome() {
            if !bg.announced {
                bg.announced = true;
                let text = match o {
                    Outcome::Checkmate { winner } | Outcome::Resignation { winner } if winner == bg.human => "You won!",
                    Outcome::Checkmate { .. } | Outcome::Resignation { .. } => "The bot won",
                    _ => "Draw",
                };
                self.notify(text, false);
            }
            return;
        }
        if self.game.position().side_to_move == bg.human {
            return;
        }
        let ply = self.game.moves().len();
        if bg.requested_at != Some(ply) {
            bot.request(self.game.start_position(), self.game.moves(), bg.level);
            bg.requested_at = Some(ply);
        }
        if let Some(m) = bot.take() {
            if let Err(e) = self.game.play(m) {
                self.notify(format!("Bot: {e}"), true);
            }
        }
    }

    /// Undo the player's last move (and the bot's reply to it).
    fn takeback(&mut self) {
        let Some(bg) = &mut self.bot_game else { return };
        let first = self.game.start_position().side_to_move;
        let mover = |ply: usize| if ply % 2 == 0 { first } else { first.opposite() };
        let Some(target) = (0..self.game.moves().len()).rev().find(|&ply| mover(ply) == bg.human) else {
            self.notify("Nothing to take back", true);
            return;
        };
        while self.game.moves().len() > target {
            self.game.undo();
        }
        bg.requested_at = None;
        if let Some(bot) = &self.bot {
            bot.cancel();
        }
        self.reset_interaction();
        self.notify("Move taken back", false);
    }

    /// The evaluation is hidden while a bot game that asked for it is still going, and in lessons.
    fn eval_hidden(&self) -> bool {
        (self.bot_game.as_ref().is_some_and(|b| !b.show_eval) && !self.game.is_over()) || self.lesson.is_some()
    }

    // ------------------------------------------------------------ opening lessons

    /// Show the openings list, re-reading the folder so edited files show up.
    fn open_openings(&mut self) {
        self.reload_openings();
        self.show_openings = true;
        self.show_settings = false;
        self.show_bot_setup = false;
    }

    fn reload_openings(&mut self) {
        self.library_dir = opening::find_dir();
        self.library = match &self.library_dir {
            Some(dir) => opening::load_dir(dir),
            None => Ok(Vec::new()),
        };
        self.openings_detail = None;
    }

    /// Start a lesson on the `index`th entry of the openings list (if it loaded).
    fn start_lesson(&mut self, index: usize) {
        let Some(Ok(o)) = self.library.as_ref().ok().and_then(|l| l.get(index)).map(|e| e.opening.clone()) else {
            return;
        };
        self.leave_bot_game();
        self.leave_match();
        self.flipped = o.side == Side::Black;
        self.lesson = Some(Lesson::new(o));
        self.lesson_show_board();
        self.show_openings = false;
        self.show_settings = false;
        self.show_bot_setup = false;
    }

    /// Put the lesson's start position on the board, ready for the current chapter's briefing.
    fn lesson_show_board(&mut self) {
        let Some(ls) = &self.lesson else { return };
        let mut game = Game::from_position(ls.opening.start);
        game.set_tag("Event", &format!("Opening lesson: {}", ls.opening.name));
        self.game = game;
        self.lesson_feedback = None;
        self.reset_interaction();
        self.history_key = None;
    }

    /// Briefing -> play the chapter; chapter done -> next chapter's briefing.
    fn lesson_continue(&mut self) {
        let Some(ls) = &mut self.lesson else { return };
        match ls.phase {
            Phase::Briefing => {
                let setup = ls.begin();
                self.lesson_show_board();
                for m in setup {
                    if let Err(e) = self.game.play(m) {
                        self.notify(format!("Lesson: {e}"), true);
                    }
                }
                self.lesson_reply_at = get_time() + LESSON_REPLY_DELAY;
            }
            Phase::Done if !ls.is_last_chapter() => {
                ls.next_chapter();
                self.lesson_show_board();
            }
            Phase::Done => {}
            Phase::Playing => {}
        }
    }

    fn lesson_restart_chapter(&mut self) {
        if let Some(ls) = &mut self.lesson {
            ls.restart_chapter();
            self.lesson_show_board();
        }
    }

    fn lesson_restart(&mut self) {
        if let Some(ls) = &mut self.lesson {
            ls.restart();
            self.lesson_show_board();
        }
    }

    /// Back to free play, keeping the position on the board.
    fn leave_lesson(&mut self) {
        self.lesson = None;
        self.lesson_feedback = None;
    }

    /// The student moved on the board: play it if it is the line's move, otherwise say why not.
    fn lesson_move(&mut self, m: Move) {
        let Some(ls) = &mut self.lesson else { return };
        let side = ls.opening.side.name();
        let mode = ls.current().mode;
        let expected = ls.expected().map(|s| s.san.clone()).unwrap_or_default();
        let feedback = match ls.try_move(m) {
            Verdict::Correct => {
                if let Err(e) = self.game.play(m) {
                    self.notify(format!("Lesson: {e}"), true);
                }
                self.lesson_reply_at = get_time() + LESSON_REPLY_DELAY;
                (if mode == Mode::Practice { "Correct!".to_string() } else { String::new() }, false)
            }
            Verdict::OtherLine(i) => {
                let what = if i == 0 { "the main line's move".to_string() } else { format!("the {} move", ls.opening.lines[i].name) };
                (format!("That's {what}. Here we're learning a different move for {side}."), true)
            }
            Verdict::Wrong if mode == Mode::Guided => (format!("Not quite - play {expected}, shown by the green arrow."), true),
            Verdict::Wrong => ("That's not the book move. Try again.".to_string(), true),
        };
        self.lesson_feedback = (!feedback.0.is_empty()).then_some(feedback);
    }

    /// Play the lesson's reply once the student has had a moment to see their own move.
    fn update_lesson(&mut self) {
        let Some(ls) = &mut self.lesson else { return };
        if ls.phase != Phase::Playing || ls.student_turn() || get_time() < self.lesson_reply_at {
            return;
        }
        if let Some(m) = ls.opponent_move() {
            if let Err(e) = self.game.play(m) {
                self.notify(format!("Lesson: {e}"), true);
            }
            self.lesson_reply_at = get_time() + LESSON_REPLY_DELAY;
        }
    }

    fn lesson_hint(&mut self) {
        if let Some(ls) = &mut self.lesson {
            ls.more_hint();
        }
    }

    // ------------------------------------------------------------ input

    /// A move made on the board. In a lesson it is only played if it is the line's move.
    fn play_user_move(&mut self, m: Move) {
        if self.lesson.is_some() {
            self.lesson_move(m);
        } else if let Err(e) = self.game.play(m) {
            self.notify(e, true);
        }
    }

    fn try_move(&mut self, from: Square, to: Square) {
        let candidates: Vec<Move> = self.moves_from(from).filter(|m| m.to == to).collect();
        match candidates.as_slice() {
            [] => {}
            [m] => {
                let m = *m;
                self.selected = None;
                self.play_user_move(m);
            }
            _ => {
                // Several moves between the same squares means a promotion: ask which piece.
                self.pending_promotion = Some((from, to));
                self.selected = None;
            }
        }
    }

    /// The four promotion choices drawn in a box over the board.
    fn promotion_choices(&self, l: &Layout) -> Vec<(Kind, Rect)> {
        let kinds = [Kind::Queen, Kind::Rook, Kind::Bishop, Kind::Knight];
        let size = SQUARE * 1.1;
        let total = size * 4.0;
        let x0 = BOARD_X + (8.0 * SQUARE - total) / 2.0;
        let y0 = BOARD_Y + 4.0 * SQUARE - size / 2.0 + 14.0;
        kinds.iter().enumerate().map(|(i, &k)| (k, l.rect(x0 + i as f32 * size, y0, size, size))).collect()
    }

    fn handle_board_input(&mut self, l: &Layout) {
        if !self.is_live() {
            return; // browsing: the board is read-only
        }
        let mouse = mouse_position();

        if let Some((from, to)) = self.pending_promotion {
            if is_mouse_button_pressed(MouseButton::Left) {
                let choice = self.promotion_choices(l).into_iter().find(|(_, r)| r.contains(mouse.into()));
                self.pending_promotion = None;
                if let Some((kind, _)) = choice {
                    self.play_user_move(Move { from, to, promotion: Some(kind) });
                }
            }
            if is_key_pressed(KeyCode::Escape) {
                self.pending_promotion = None;
            }
            return;
        }

        if is_key_pressed(KeyCode::Escape) {
            self.selected = None;
            self.dragging = false;
        }

        if is_mouse_button_pressed(MouseButton::Left) {
            let target = self.square_at(l, mouse);
            match (self.selected, target) {
                (Some(sel), Some(t)) if self.can_move(sel, t) => self.try_move(sel, t),
                (_, Some(t)) if self.movable_piece(t) => {
                    self.press_on_selected = self.selected == Some(t);
                    self.selected = Some(t);
                    self.dragging = true;
                }
                (_, Some(_)) => self.selected = None,
                (_, None) => {}
            }
        }

        if is_mouse_button_released(MouseButton::Left) && self.dragging {
            self.dragging = false;
            if let (Some(sel), Some(t)) = (self.selected, self.square_at(l, mouse)) {
                if t != sel && self.can_move(sel, t) {
                    self.try_move(sel, t);
                } else if t == sel && self.press_on_selected {
                    // Clicking a selected piece again deselects it.
                    self.selected = None;
                }
            }
        }
    }

    fn handle_shortcuts(&mut self) {
        if is_key_pressed(KeyCode::F) {
            self.flipped = !self.flipped;
        }
        if is_key_pressed(KeyCode::E) && self.analyzer.can_switch() {
            self.settings.use_stockfish = !self.analyzer.using_stockfish();
            self.analyzer.set_use_stockfish(self.settings.use_stockfish);
            self.save_settings();
        }
        if is_key_pressed(KeyCode::Escape) {
            self.show_settings = false;
            self.show_bot_setup = false;
            self.show_openings = false;
        }
        if self.lesson.is_some() && !self.show_settings && !self.show_bot_setup && !self.show_openings {
            if is_key_pressed(KeyCode::H) {
                self.lesson_hint();
            }
            if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
                self.lesson_continue();
            }
        }
        if self.show_bot_setup {
            if !self.settings.bot_match_mode {
                let i = self.settings.bot_level.index();
                if is_key_pressed(KeyCode::Left) && i > 0 {
                    self.settings.bot_level = Level::from_index(i - 1);
                }
                if is_key_pressed(KeyCode::Right) {
                    self.settings.bot_level = Level::from_index(i + 1);
                }
            }
            if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
                if self.settings.bot_match_mode {
                    self.start_match();
                } else {
                    self.start_bot_game();
                }
            }
        } else {
            // Browse the moves: arrows step, Home/End jump; Up/Down switch match games.
            if is_key_pressed(KeyCode::Left) {
                self.step_view(-1);
            }
            if is_key_pressed(KeyCode::Right) {
                self.step_view(1);
            }
            if is_key_pressed(KeyCode::Home) {
                self.view_at(0);
            }
            if is_key_pressed(KeyCode::End) {
                self.view_at(usize::MAX);
            }
            if is_key_pressed(KeyCode::Up) {
                self.step_game(-1);
            }
            if is_key_pressed(KeyCode::Down) {
                self.step_game(1);
            }
        }
        let cmd = is_key_down(KeyCode::LeftSuper)
            || is_key_down(KeyCode::RightSuper)
            || is_key_down(KeyCode::LeftControl)
            || is_key_down(KeyCode::RightControl);
        if cmd && is_key_pressed(KeyCode::V) {
            self.paste();
        }
    }

    fn paste(&mut self) {
        let Some(text) = clipboard_get() else {
            self.notify("Clipboard is empty", true);
            return;
        };
        let text = text.trim();
        if text.is_empty() {
            self.notify("Clipboard is empty", true);
            return;
        }
        // A single line with slashes is probably a FEN; otherwise treat it as PGN.
        let looks_like_fen = !text.contains('\n') && text.contains('/') && !text.contains('[');
        if looks_like_fen {
            match Game::from_fen(text) {
                Ok(g) => self.load_game(g, "FEN"),
                Err(e) => self.notify(format!("Invalid FEN: {e}"), true),
            }
        } else {
            match Game::from_pgn(text) {
                Ok(g) => self.load_game(g, "PGN"),
                Err(e) => self.notify(format!("Invalid PGN: {e}"), true),
            }
        }
    }

    // ------------------------------------------------------------ drawing

    fn text(&self, l: &Layout, text: &str, x: f32, y: f32, size: f32, color: Color) {
        draw_text_ex(
            text,
            l.x(x),
            l.y(y),
            TextParams { font: self.fonts.ui.as_ref(), font_size: l.len(size).round() as u16, color, ..Default::default() },
        );
    }

    fn text_width(&self, l: &Layout, text: &str, size: f32) -> f32 {
        measure_text(text, self.fonts.ui.as_ref(), l.len(size).round() as u16, 1.0).width
    }

    fn draw_piece(&self, piece: Piece, cx: f32, cy: f32, size: f32) {
        self.draw_piece_in_set(self.settings.piece_set, piece, cx, cy, size);
    }

    fn draw_piece_in_set(&self, set: usize, piece: Piece, cx: f32, cy: f32, size: f32) {
        self.art.borrow_mut().draw(set, piece, cx, cy, size);
    }

    fn draw_board(&self, l: &Layout) {
        let pos = &self.shown_position();

        // Frame
        let frame = l.rect(BOARD_X - 6.0, BOARD_Y - 6.0, 8.0 * SQUARE + 12.0, 8.0 * SQUARE + 12.0);
        draw_rectangle(frame.x, frame.y, frame.w, frame.h, Color::new(0.11, 0.11, 0.13, 1.0));

        let theme = self.settings.theme();
        for s in 0..64u8 {
            let r = self.square_rect(l, s);
            let light = (file_of(s) + rank_of(s)) % 2 == 1;
            draw_rectangle(r.x, r.y, r.w, r.h, if light { theme.light } else { theme.dark });
        }

        if let Some(m) = self.shown_last_move().filter(|_| self.settings.show_last_move) {
            for s in [m.from, m.to] {
                let r = self.square_rect(l, s);
                draw_rectangle(r.x, r.y, r.w, r.h, LAST_MOVE);
            }
        }
        let notes = self.lesson_annotations();
        for &(s, color) in &notes.squares {
            let r = self.square_rect(l, s);
            draw_rectangle(r.x, r.y, r.w, r.h, color);
        }
        if let Some(s) = self.selected {
            let r = self.square_rect(l, s);
            draw_rectangle(r.x, r.y, r.w, r.h, SELECTED);
        }
        if pos.in_check() {
            let r = self.square_rect(l, pos.king_square(pos.side_to_move));
            let c = r.center();
            // Soft radial glow that stays inside the king's square.
            for i in 0..6 {
                let t = i as f32 / 6.0;
                draw_circle(c.x, c.y, r.w * 0.5 * (1.0 - 0.55 * t), Color { a: 0.14 + 0.08 * t, ..CHECK });
            }
        }

        // Coordinates in the corners of edge squares.
        let coord_size = 15.0;
        for i in (0..8u8).filter(|_| self.settings.show_coordinates) {
            let file = if self.flipped { 7 - i } else { i };
            let rank = if self.flipped { i } else { 7 - i };
            let bottom_sq = sq(file, if self.flipped { 7 } else { 0 });
            let left_sq = sq(if self.flipped { 7 } else { 0 }, rank);
            let ink = |s: Square| if (file_of(s) + rank_of(s)) % 2 == 1 { theme.dark } else { theme.light };
            let fx = BOARD_X + i as f32 * SQUARE + SQUARE - 13.0;
            let fy = BOARD_Y + 8.0 * SQUARE - 5.0;
            self.text(l, &((b'a' + file) as char).to_string(), fx, fy, coord_size, ink(bottom_sq));
            let ry = BOARD_Y + i as f32 * SQUARE + 16.0;
            self.text(l, &((b'1' + rank) as char).to_string(), BOARD_X + 4.0, ry, coord_size, ink(left_sq));
        }

        // Pieces (the dragged one is drawn last, under the cursor).
        let dragged = if self.dragging { self.selected } else { None };
        for s in 0..64u8 {
            if let Some(p) = pos.piece_at(s) {
                let r = self.square_rect(l, s);
                if dragged == Some(s) {
                    self.draw_piece(p, r.center().x, r.center().y, r.w);
                    draw_rectangle(r.x, r.y, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.25));
                    continue;
                }
                self.draw_piece(p, r.center().x, r.center().y, r.w);
            }
        }

        // Legal move hints for the selected piece.
        if let Some(sel) = self.selected.filter(|_| self.settings.show_legal_moves) {
            for m in self.moves_from(sel) {
                let r = self.square_rect(l, m.to);
                let c = r.center();
                if pos.is_capture(m) {
                    draw_circle_lines(c.x, c.y, r.w * 0.44, r.w * 0.07, HINT);
                } else {
                    draw_circle(c.x, c.y, r.w * 0.16, HINT);
                }
            }
        }

        for &(from, to, color) in &notes.arrows {
            self.draw_arrow(l, from, to, color);
        }

        if let (Some(s), Some(p)) = (dragged, dragged.and_then(|s| pos.piece_at(s))) {
            let _ = s;
            let (mx, my) = mouse_position();
            self.draw_piece(p, mx, my, l.len(SQUARE) * 1.08);
        }

        if self.pending_promotion.is_some() {
            let b = l.rect(BOARD_X, BOARD_Y, 8.0 * SQUARE, 8.0 * SQUARE);
            draw_rectangle(b.x, b.y, b.w, b.h, Color::new(0.0, 0.0, 0.0, 0.55));
            let choices = self.promotion_choices(l);
            let first = choices[0].1;
            let last = choices[3].1;
            let pad = l.len(10.0);
            draw_rectangle(first.x - pad, first.y - pad - l.len(34.0), last.right() - first.x + 2.0 * pad, first.h + 2.0 * pad + l.len(34.0), PANEL_BG);
            let title = "Promote to";
            let tw = self.text_width(l, title, 22.0);
            let tx = (first.x + last.right()) / 2.0 - tw / 2.0;
            draw_text_ex(title, tx, first.y - l.len(16.0), TextParams { font: self.fonts.ui.as_ref(), font_size: l.len(22.0) as u16, color: TEXT, ..Default::default() });
            let mouse: Vec2 = mouse_position().into();
            let side = pos.side_to_move;
            for (kind, r) in choices {
                let hover = r.contains(mouse);
                draw_rectangle(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0, if hover { BUTTON_HOVER } else { BUTTON });
                self.draw_piece(Piece::new(side, kind), r.center().x, r.center().y, r.w * 0.92);
            }
        }
    }

    /// What the lesson highlights on the board right now.
    fn lesson_annotations(&self) -> Annotations {
        let mut notes = Annotations::default();
        let Some(ls) = self.lesson.as_ref().filter(|ls| ls.phase != Phase::Briefing && self.is_live()) else {
            return notes;
        };
        let mut add = |step: &opening::Step| {
            notes.squares.extend(step.marks.iter().map(|&s| (s, MARK)));
            notes.arrows.extend(step.arrows.iter().map(|&(a, b)| (a, b, ARROW_NOTE)));
        };
        match ls.expected().filter(|_| ls.student_turn()) {
            // Guided: the move to play, with the author's notes on it.
            Some(step) if ls.current().mode == Mode::Guided => {
                add(step);
                notes.arrows.push((step.mv.from, step.mv.to, ARROW_MOVE));
            }
            // Practice: only what was asked for, plus the notes on the move just played.
            Some(step) => {
                let (from, to) = (step.mv.from, step.mv.to);
                if let Some(last) = ls.last_played() {
                    add(last);
                }
                match ls.hint {
                    0 => {}
                    1 => notes.squares.push((from, HINT_SQUARE)),
                    _ => notes.arrows.push((from, to, ARROW_MOVE)),
                }
            }
            None => {
                if let Some(last) = ls.last_played() {
                    add(last);
                }
            }
        }
        notes
    }

    /// An arrow from the centre of one square to another, drawn over the pieces.
    fn draw_arrow(&self, l: &Layout, from: Square, to: Square, color: Color) {
        let a = self.square_rect(l, from).center();
        let b = self.square_rect(l, to).center();
        let len = a.distance(b);
        if len < 1.0 {
            return;
        }
        let dir = (b - a) / len;
        let normal = vec2(-dir.y, dir.x);
        let sq = l.len(SQUARE);
        let (shaft, head_len, head_w) = (sq * 0.17, (sq * 0.42).min(len * 0.6), sq * 0.46);
        // The head's tip stops a little short of the centre so it doesn't hide the target piece's middle.
        let tip = b - dir * sq * 0.12;
        let base = tip - dir * head_len;
        if (base - a).dot(dir) > 0.0 {
            draw_line(a.x, a.y, base.x, base.y, shaft, color);
        }
        draw_triangle(tip, base + normal * head_w / 2.0, base - normal * head_w / 2.0, color);
    }

    fn button(&self, l: &Layout, label: &str, x: f32, y: f32, w: f32, h: f32) -> bool {
        let r = l.rect(x, y, w, h);
        let hover = r.contains(mouse_position().into());
        draw_rectangle(r.x, r.y, r.w, r.h, if hover { BUTTON_HOVER } else { BUTTON });
        let size = 19.0;
        let tw = self.text_width(l, label, size);
        let d = measure_text(label, self.fonts.ui.as_ref(), l.len(size) as u16, 1.0);
        draw_text_ex(
            label,
            r.center().x - tw / 2.0,
            r.center().y + d.offset_y / 2.0 - l.len(1.0),
            TextParams { font: self.fonts.ui.as_ref(), font_size: l.len(size).round() as u16, color: TEXT, ..Default::default() },
        );
        hover && is_mouse_button_pressed(MouseButton::Left) && self.pending_promotion.is_none()
    }

    // ------------------------------------------------------------ evaluation

    /// Keep the background analysis pointed at the current position and animate the bar.
    fn update_analysis(&mut self) {
        self.analyzer.poll();
        if self.eval_hidden() {
            // Nothing to show, so don't spend the CPU (the bot needs it).
            if self.analyzed.take().is_some() {
                self.analyzer.stop();
            }
            return;
        }
        let pos = self.shown_position();
        let outcome = self.shown_outcome();
        if self.analyzed != Some(pos) {
            self.analyzed = Some(pos);
            // A resigned position is still worth evaluating.
            if outcome.is_some() && !matches!(outcome, Some(Outcome::Resignation { .. })) {
                self.analyzer.stop();
            } else {
                // The full move list lets the engine know about repetitions.
                let g = self.shown_game();
                let (start, moves) = (*g.start_position(), g.moves()[..self.shown_ply()].to_vec());
                self.analyzer.analyze(&start, &moves);
            }
        }
        self.bar_target = match outcome {
            Some(Outcome::Checkmate { winner: Side::White }) => 1.0,
            Some(Outcome::Checkmate { winner: Side::Black }) => 0.0,
            Some(Outcome::Resignation { .. }) | None => match self.analyzer.latest() {
                Some(a) if a.position == pos => a.score.white_share(),
                _ => self.bar_target, // keep the old value until the first result arrives
            },
            Some(_) => 0.5,
        };
        let t = (get_frame_time() * 6.0).min(1.0);
        self.bar_shown += (self.bar_target - self.bar_shown) * t;
    }

    /// Text for the end of the bar: the evaluation, or the result once the game is over.
    fn bar_label(&self) -> Option<(String, bool)> {
        match self.shown_outcome() {
            Some(Outcome::Checkmate { winner } | Outcome::Resignation { winner }) => {
                Some((if winner == Side::White { "1-0" } else { "0-1" }.into(), winner == Side::White))
            }
            Some(_) => Some(("\u{00BD}".into(), true)),
            None => {
                let a = self.analyzer.latest().filter(|a| a.position == self.shown_position())?;
                Some((a.score.short_label(), a.score.white_is_better()))
            }
        }
    }

    fn draw_eval_bar(&self, l: &Layout) {
        if !self.settings.show_eval_bar || self.eval_hidden() {
            return;
        }
        let frame = l.rect(BAR_X - 3.0, BOARD_Y - 6.0, BAR_W + 6.0, 8.0 * SQUARE + 12.0);
        draw_rectangle(frame.x, frame.y, frame.w, frame.h, Color::new(0.11, 0.11, 0.13, 1.0));
        let bar = l.rect(BAR_X, BOARD_Y, BAR_W, 8.0 * SQUARE);
        let black_fill = Color::new(0.24, 0.24, 0.26, 1.0);
        let white_fill = Color::new(0.95, 0.95, 0.93, 1.0);
        draw_rectangle(bar.x, bar.y, bar.w, bar.h, black_fill);
        // White's share grows from White's side of the board (bottom unless flipped).
        let white_h = bar.h * self.bar_shown.clamp(0.0, 1.0);
        let white_y = if self.flipped { bar.y } else { bar.y + bar.h - white_h };
        draw_rectangle(bar.x, white_y, bar.w, white_h, white_fill);
        // Midline marks equality.
        let mid = bar.y + bar.h / 2.0;
        draw_line(bar.x, mid, bar.x + bar.w, mid, l.len(2.0), Color::new(0.85, 0.35, 0.3, 0.8));

        if let Some((label, white_side)) = self.bar_label() {
            let size = 13.0;
            let fs = l.len(size).round() as u16;
            let d = measure_text(&label, self.fonts.ui.as_ref(), fs, 1.0);
            let x = bar.center().x - d.width / 2.0;
            let at_bottom = white_side != self.flipped;
            let y = if at_bottom { bar.y + bar.h - l.len(7.0) } else { bar.y + l.len(7.0) + d.offset_y };
            let color = if white_side { Color::new(0.2, 0.2, 0.22, 1.0) } else { Color::new(0.9, 0.9, 0.9, 1.0) };
            draw_text_ex(&label, x, y, TextParams { font: self.fonts.ui.as_ref(), font_size: fs, color, ..Default::default() });
        }
    }

    /// One-line engine summary for the side panel.
    /// Engine summary for the side panel: (evaluation line, engine line).
    fn eval_lines(&self) -> (String, String) {
        let name = self.analyzer.engine_name();
        let switch = if self.analyzer.can_switch() { "   (E to switch)" } else { "" };
        if let Some(o) = self.shown_outcome() {
            return (format!("Result {}", o.result()), format!("{name}{switch}"));
        }
        match self.analyzer.latest().filter(|a| a.position == self.shown_position()) {
            None => ("Evaluating...".into(), format!("{name}{switch}")),
            Some(a) => {
                let mut eval = format!("Eval {}", a.score.label());
                if let Some(m) = a.best {
                    eval.push_str(&format!("    best {}", notation::to_san(&a.position, m)));
                }
                (eval, format!("{name}  \u{00B7}  depth {}{switch}", a.depth))
            }
        }
    }

    fn draw_panel(&mut self, l: &Layout) {
        let p = l.rect(PANEL_X, BOARD_Y - 6.0, PANEL_W, 8.0 * SQUARE + 12.0);
        draw_rectangle(p.x, p.y, p.w, p.h, PANEL_BG);
        if self.show_settings {
            self.draw_settings(l);
            return;
        }
        if self.show_bot_setup {
            self.draw_bot_setup(l);
            return;
        }
        if self.show_openings {
            self.draw_openings(l);
            return;
        }
        if self.lesson.is_some() {
            self.draw_lesson(l);
            return;
        }
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;

        // Status
        let pos = self.shown_position();
        let outcome = self.shown_outcome();
        let (ply, total) = (self.shown_ply(), self.shown_game().moves().len());
        let (status, status_color) = match outcome {
            Some(o) => (o.description(), ACCENT),
            None if !self.is_live() => (format!("Viewing move {ply} of {total}"), ACCENT),
            None => {
                let mut s = format!("{} to move", pos.side_to_move.name());
                if pos.in_check() {
                    s.push_str(" - check!");
                }
                (s, TEXT)
            }
        };
        let turn_color = match pos.side_to_move {
            Side::White => WHITE,
            Side::Black => BLACK,
        };
        let dot = l.rect(x, 74.0, 16.0, 16.0);
        if outcome.is_none() {
            draw_circle(dot.center().x, dot.center().y, dot.w / 2.0, turn_color);
            draw_circle_lines(dot.center().x, dot.center().y, dot.w / 2.0, l.len(1.5), TEXT_DIM);
            self.text(l, &status, x + 26.0, 89.0, if self.is_live() { 24.0 } else { 22.0 }, status_color);
        } else {
            self.text(l, &status, x, 89.0, 22.0, status_color);
        }

        // Engine evaluation, plus who is playing in bot games.
        let shown_index = self.bot_match.as_ref().map(|m| self.view_game.unwrap_or(m.finished.len()));
        let (line1, line2) = if let (Some(m), Some(i)) = (&self.bot_match, shown_index) {
            (self.eval_lines().0, format!("Game {}/{}  \u{00B7}  {}", i + 1, m.games_total, m.score_line()))
        } else if let Some(bg) = &self.bot_game {
            let players = format!("You ({}) vs bot {}", bg.human.name(), bg.level.label());
            let eval = if self.eval_hidden() { "Eval hidden until the game ends".to_string() } else { self.eval_lines().0 };
            (players, eval)
        } else {
            self.eval_lines()
        };
        self.text(l, &line1, x, 120.0, 17.0, TEXT);
        self.text(l, &line2, x, 142.0, 14.0, TEXT_DIM);

        // Move history header: in a match, which bot has which colour.
        let header = match (&self.bot_match, shown_index) {
            (Some(m), Some(i)) => {
                let (w, b) = m.levels(i);
                format!("White {}  \u{00B7}  Black {}", w.label(), b.label())
            }
            _ => "Moves".to_string(),
        };
        self.text(l, &header, x, 176.0, 16.0, TEXT_DIM);
        if !self.is_live() && self.choice_button(l, "Back to live", x + inner_w - 104.0, 157.0, 104.0, 25.0, true) {
            self.go_live();
        }

        // Move list. Each cell is the index of a move; click one to view the position after it.
        let list_top = 186.0;
        let list_h = 274.0;
        let row_h = 26.0;
        let list = l.rect(x - 8.0, list_top, inner_w + 16.0, list_h);
        draw_rectangle(list.x, list.y, list.w, list.h, Color::new(0.17, 0.175, 0.2, 1.0));

        let shown = self.shown_game();
        let sans: Vec<String> = shown.san_moves().to_vec();
        let start = *shown.start_position();
        let black_first = start.side_to_move == Side::Black;
        let row_of = |k: usize| if black_first { (k + 1) / 2 } else { k / 2 };
        let mut rows: Vec<(u32, Option<usize>, Option<usize>)> = Vec::new();
        for k in 0..sans.len() {
            let r = row_of(k);
            if r == rows.len() {
                rows.push((start.fullmove_number + r as u32, None, None));
            }
            let white_move = (k % 2 == 0) != black_first;
            if white_move {
                rows[r].1 = Some(k);
            } else {
                rows[r].2 = Some(k);
            }
        }

        let visible = (list_h / row_h).floor() as usize;
        let max_scroll = rows.len().saturating_sub(visible);
        // Scroll to the shown move whenever it (or the game) changes.
        let key = (self.view_game, ply, total);
        if self.history_key != Some(key) {
            self.history_key = Some(key);
            match ply.checked_sub(1).map(row_of) {
                _ if self.is_live() => self.history_scroll = max_scroll,
                None => self.history_scroll = 0,
                Some(row) if row < self.history_scroll => self.history_scroll = row,
                Some(row) if row >= self.history_scroll + visible => self.history_scroll = row + 1 - visible,
                Some(_) => {}
            }
        }
        if list.contains(mouse_position().into()) {
            let wheel = mouse_wheel().1;
            if wheel > 0.0 {
                self.history_scroll = self.history_scroll.saturating_sub(1);
            } else if wheel < 0.0 {
                self.history_scroll += 1;
            }
        }
        self.history_scroll = self.history_scroll.min(max_scroll);

        let current = ply.checked_sub(1);
        let mut clicked_move = None;
        for (i, (n, w, b)) in rows.iter().enumerate().skip(self.history_scroll).take(visible) {
            let y = list_top + (i - self.history_scroll) as f32 * row_h;
            if i % 2 == 1 {
                let r = l.rect(x - 8.0, y, inner_w + 16.0, row_h);
                draw_rectangle(r.x, r.y, r.w, r.h, Color::new(1.0, 1.0, 1.0, 0.03));
            }
            let base = y + 19.0;
            self.text(l, &format!("{n}."), x, base, 18.0, TEXT_DIM);
            for (k, cx, cw) in [(*w, x + 44.0, 104.0), (*b, x + 152.0, inner_w - 152.0)] {
                let Some(k) = k else {
                    if cx < x + 100.0 {
                        self.text(l, "...", cx + 8.0, base, 18.0, TEXT);
                    }
                    continue;
                };
                let cell = l.rect(cx, y, cw, row_h);
                if Some(k) == current {
                    draw_rectangle(cell.x, cell.y + l.len(2.0), cell.w, cell.h - l.len(4.0), Color::new(0.35, 0.75, 0.95, 0.18));
                } else if cell.contains(mouse_position().into()) {
                    draw_rectangle(cell.x, cell.y + l.len(2.0), cell.w, cell.h - l.len(4.0), Color::new(1.0, 1.0, 1.0, 0.06));
                }
                self.text(l, &sans[k], cx + 8.0, base, 18.0, if Some(k) == current { ACCENT } else { TEXT });
                if self.clicked(cell) {
                    clicked_move = Some(k);
                }
            }
        }
        if let Some(k) = clicked_move {
            self.view_at(k + 1);
        }
        if rows.is_empty() {
            self.text(l, "No moves yet", x, list_top + 24.0, 17.0, TEXT_DIM);
        }
        if max_scroll > 0 {
            // Scrollbar
            let track = l.rect(x + inner_w + 2.0, list_top + 4.0, 4.0, list_h - 8.0);
            let frac = visible as f32 / rows.len() as f32;
            let thumb_h = track.h * frac;
            let thumb_y = track.y + (track.h - thumb_h) * (self.history_scroll as f32 / max_scroll as f32);
            draw_rectangle(track.x, thumb_y, track.w, thumb_h, TEXT_DIM);
        }

        // Buttons: four rows that depend on the mode.
        let bw = (inner_w - 12.0) / 2.0;
        let bh = 40.0;
        let by = 476.0;
        let x2 = x + bw + 12.0;
        let in_bot_game = self.bot_game.is_some();
        let match_over = self.bot_match.as_ref().map(|m| self.game.is_over() && m.finished.len() + 1 >= m.games_total);
        if match_over.is_some() {
            if self.button(l, "Prev game", x, by, bw, bh) {
                self.step_game(-1);
            }
            if self.button(l, "Next game", x2, by, bw, bh) {
                self.step_game(1);
            }
        } else if !in_bot_game {
            if self.button(l, "New game", x, by, bw, bh) {
                self.game = Game::new();
                self.reset_interaction();
                self.notify("New game", false);
            }
            if self.button(l, "Flip board (F)", x2, by, bw, bh) {
                self.flipped = !self.flipped;
            }
        } else if self.game.is_over() {
            if self.button(l, "Rematch", x, by, bw, bh) {
                self.start_bot_game();
            }
            if self.button(l, "New bot game", x2, by, bw, bh) {
                self.open_bot_setup();
            }
        } else {
            if self.button(l, "Takeback", x, by, bw, bh) {
                self.takeback();
            }
            // Resigning takes a second click within a few seconds.
            let armed = self.resign_armed_at.is_some_and(|t| get_time() - t < 3.0);
            if self.button(l, if armed { "Really resign?" } else { "Resign" }, x2, by, bw, bh) {
                if armed {
                    let human = self.bot_game.as_ref().map_or(Side::White, |b| b.human);
                    self.game.resign(human);
                    self.resign_armed_at = None;
                } else {
                    self.resign_armed_at = Some(get_time());
                }
            }
        }
        if self.button(l, "Copy FEN", x, by + 52.0, bw, bh) {
            clipboard_set(&self.shown_position().to_fen());
            self.notify("FEN copied to clipboard", false);
        }
        if self.button(l, "Copy PGN", x2, by + 52.0, bw, bh) {
            clipboard_set(&self.shown_game().to_pgn());
            self.notify("PGN copied to clipboard", false);
        }
        if in_bot_game || match_over.is_some() {
            if self.button(l, "Flip board (F)", x, by + 104.0, bw, bh) {
                self.flipped = !self.flipped;
            }
        } else if self.button(l, "Paste FEN/PGN", x, by + 104.0, bw, bh) {
            self.paste();
        }
        if self.button(l, "Settings", x2, by + 104.0, bw, bh) {
            self.show_settings = true;
        }
        match match_over {
            Some(false) => {
                if self.button(l, "Stop match", x, by + 156.0, inner_w, bh) {
                    self.leave_match();
                    self.notify("Match stopped - the position stays on the board", false);
                }
            }
            Some(true) => {
                if self.button(l, "New match", x, by + 156.0, bw, bh) {
                    self.open_bot_setup();
                }
                if self.button(l, "Leave match", x2, by + 156.0, bw, bh) {
                    self.leave_match();
                }
            }
            None if in_bot_game => {
                if self.button(l, "Leave bot game", x, by + 156.0, inner_w, bh) {
                    self.leave_bot_game();
                    self.notify("Left the bot game - the position stays on the board", false);
                }
            }
            None => {
                if self.button(l, "Play vs bot", x, by + 156.0, bw, bh) {
                    self.open_bot_setup();
                }
                if self.button(l, "Learn openings", x2, by + 156.0, bw, bh) {
                    self.open_openings();
                }
            }
        }
        self.draw_message(l, x);
    }

    // ------------------------------------------------------------ settings

    fn save_settings(&self) {
        if self.persist_settings {
            self.settings.save();
        }
    }

    /// Was `r` clicked this frame?
    fn clicked(&self, r: Rect) -> bool {
        r.contains(mouse_position().into()) && is_mouse_button_pressed(MouseButton::Left) && self.pending_promotion.is_none()
    }

    /// A labelled on/off switch filling one row. Returns true when clicked.
    fn toggle_row(&self, l: &Layout, label: &str, on: bool, enabled: bool, x: f32, y: f32, w: f32) -> bool {
        let row = l.rect(x - 8.0, y, w + 16.0, 30.0);
        let hover = enabled && row.contains(mouse_position().into());
        if hover {
            draw_rectangle(row.x, row.y, row.w, row.h, Color::new(1.0, 1.0, 1.0, 0.04));
        }
        self.text(l, label, x, y + 21.0, 16.0, if enabled { TEXT } else { TEXT_DIM });
        // Pill switch on the right.
        let sw = l.rect(x + w - 40.0, y + 5.0, 40.0, 20.0);
        let track = if on && enabled { ACCENT } else { Color::new(0.36, 0.37, 0.42, 1.0) };
        let rad = sw.h / 2.0;
        draw_circle(sw.x + rad, sw.y + rad, rad, track);
        draw_circle(sw.right() - rad, sw.y + rad, rad, track);
        draw_rectangle(sw.x + rad, sw.y, sw.w - 2.0 * rad, sw.h, track);
        let knob_x = if on { sw.right() - rad } else { sw.x + rad };
        draw_circle(knob_x, sw.y + rad, rad - l.len(3.0), WHITE);
        enabled && self.clicked(row)
    }

    fn draw_settings(&mut self, l: &Layout) {
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;
        let mouse: Vec2 = mouse_position().into();
        let mut changed = false;

        self.text(l, "Settings", x, 89.0, 24.0, TEXT);
        if self.button(l, "Done", x + inner_w - 80.0, 66.0, 80.0, 32.0) {
            self.show_settings = false;
        }

        // Piece sets: cards with a preview, 3 per row.
        self.text(l, "Pieces", x, 128.0, 15.0, TEXT_DIM);
        let gap = 8.0;
        let card_w = (inner_w - 2.0 * gap) / 3.0;
        let card_h = 78.0;
        for (i, set) in PIECE_SETS.iter().enumerate() {
            let cx = x + (i % 3) as f32 * (card_w + gap);
            let cy = 138.0 + (i / 3) as f32 * (card_h + gap);
            let r = l.rect(cx, cy, card_w, card_h);
            let selected = self.settings.piece_set == i;
            let hover = r.contains(mouse);
            let theme = self.settings.theme();
            draw_rectangle(r.x, r.y, r.w, r.h, if hover { BUTTON_HOVER } else { BUTTON });
            // Two preview squares in the current board colors.
            let sq_size = l.len(40.0);
            let px = r.center().x - sq_size;
            let py = r.y + l.len(6.0);
            draw_rectangle(px, py, sq_size, sq_size, theme.light);
            draw_rectangle(px + sq_size, py, sq_size, sq_size, theme.dark);
            self.draw_piece_in_set(i, Piece::new(Side::White, Kind::Knight), px + sq_size / 2.0, py + sq_size / 2.0, sq_size);
            self.draw_piece_in_set(i, Piece::new(Side::Black, Kind::Queen), px + sq_size * 1.5, py + sq_size / 2.0, sq_size);
            let tw = self.text_width(l, set.name, 13.0);
            let name_color = if selected { ACCENT } else { TEXT };
            draw_text_ex(
                set.name,
                r.center().x - tw / 2.0,
                r.bottom() - l.len(10.0),
                TextParams { font: self.fonts.ui.as_ref(), font_size: l.len(13.0).round() as u16, color: name_color, ..Default::default() },
            );
            if selected {
                draw_rectangle_lines(r.x, r.y, r.w, r.h, l.len(2.5), ACCENT);
            }
            if self.clicked(r) && !selected {
                self.settings.piece_set = i;
                changed = true;
            }
        }

        // Board colors: swatches with a 2x2 checker.
        let board_y = 138.0 + 3.0 * (card_h + gap) + 14.0;
        self.text(l, "Board", x, board_y, 15.0, TEXT_DIM);
        let n = BOARD_THEMES.len() as f32;
        let sw_gap = 8.0;
        let sw = (inner_w - (n - 1.0) * sw_gap) / n;
        for (i, theme) in BOARD_THEMES.iter().enumerate() {
            let sx = x + i as f32 * (sw + sw_gap);
            let r = l.rect(sx, board_y + 10.0, sw, sw);
            let half = r.w / 2.0;
            draw_rectangle(r.x, r.y, half, half, theme.light);
            draw_rectangle(r.x + half, r.y, half, half, theme.dark);
            draw_rectangle(r.x, r.y + half, half, half, theme.dark);
            draw_rectangle(r.x + half, r.y + half, half, half, theme.light);
            let selected = self.settings.board_theme == i;
            if selected {
                draw_rectangle_lines(r.x - l.len(3.0), r.y - l.len(3.0), r.w + l.len(6.0), r.h + l.len(6.0), l.len(2.5), ACCENT);
            } else if r.contains(mouse) {
                draw_rectangle_lines(r.x - l.len(3.0), r.y - l.len(3.0), r.w + l.len(6.0), r.h + l.len(6.0), l.len(1.5), TEXT_DIM);
            }
            let tw = self.text_width(l, theme.name, 12.0);
            draw_text_ex(
                theme.name,
                r.center().x - tw / 2.0,
                r.bottom() + l.len(17.0),
                TextParams {
                    font: self.fonts.ui.as_ref(),
                    font_size: l.len(12.0).round() as u16,
                    color: if selected { ACCENT } else { TEXT_DIM },
                    ..Default::default()
                },
            );
            if self.clicked(r) && !selected {
                self.settings.board_theme = i;
                changed = true;
            }
        }

        // Display and engine options.
        let mut y = board_y + 10.0 + sw + 46.0;
        self.text(l, "Options", x, y, 15.0, TEXT_DIM);
        y += 8.0;
        let options: [(&str, fn(&mut Settings) -> &mut bool); 4] = [
            ("Show legal moves", |s| &mut s.show_legal_moves),
            ("Highlight last move", |s| &mut s.show_last_move),
            ("Show coordinates", |s| &mut s.show_coordinates),
            ("Show eval bar", |s| &mut s.show_eval_bar),
        ];
        for (label, field) in options {
            let on = *field(&mut self.settings);
            if self.toggle_row(l, label, on, true, x, y, inner_w) {
                *field(&mut self.settings) = !on;
                changed = true;
            }
            y += 30.0;
        }
        let has_stockfish = self.analyzer.can_switch();
        let label = if has_stockfish { "Use Stockfish (E)" } else { "Use Stockfish (not installed)" };
        let on = has_stockfish && self.settings.use_stockfish;
        if self.toggle_row(l, label, on, has_stockfish, x, y, inner_w) {
            self.settings.use_stockfish = !on;
            self.analyzer.set_use_stockfish(self.settings.use_stockfish);
            changed = true;
        }

        if changed {
            self.save_settings();
        }
        self.draw_message(l, x);
    }

    // ------------------------------------------------------------ bot setup

    /// A button that can be shown as selected (accent outline and text).
    fn choice_button(&self, l: &Layout, label: &str, x: f32, y: f32, w: f32, h: f32, selected: bool) -> bool {
        let r = l.rect(x, y, w, h);
        let hover = r.contains(mouse_position().into());
        draw_rectangle(r.x, r.y, r.w, r.h, if hover { BUTTON_HOVER } else { BUTTON });
        if selected {
            draw_rectangle_lines(r.x, r.y, r.w, r.h, l.len(2.5), ACCENT);
        }
        let size = 16.0;
        let tw = self.text_width(l, label, size);
        let d = measure_text(label, self.fonts.ui.as_ref(), l.len(size) as u16, 1.0);
        draw_text_ex(
            label,
            r.center().x - tw / 2.0,
            r.center().y + d.offset_y / 2.0 - l.len(1.0),
            TextParams {
                font: self.fonts.ui.as_ref(),
                font_size: l.len(size).round() as u16,
                color: if selected { ACCENT } else { TEXT },
                ..Default::default()
            },
        );
        self.clicked(r)
    }

    /// A rating slider (one stop per 100 points, then Max). Returns the level after any
    /// dragging this frame; `id` tells the sliders apart.
    fn level_slider(&mut self, l: &Layout, id: u8, x: f32, y: f32, w: f32, level: Level) -> Level {
        let stops = Level::STOPS;
        let knob_r = 10.0;
        let track = l.rect(x + knob_r, y, w - 2.0 * knob_r, 6.0);
        let frac = level.index() as f32 / (stops - 1) as f32;
        let knob_x = track.x + track.w * frac;
        let cy = track.center().y;
        draw_rectangle(track.x, track.y, track.w, track.h, Color::new(0.36, 0.37, 0.42, 1.0));
        draw_rectangle(track.x, track.y, knob_x - track.x, track.h, ACCENT);
        draw_circle(knob_x, cy, l.len(knob_r), WHITE);
        draw_circle_lines(knob_x, cy, l.len(knob_r), l.len(2.0), ACCENT);
        if self.clicked(l.rect(x, y - 14.0, w, 34.0)) {
            self.slider_drag = Some(id);
        }
        if !is_mouse_button_down(MouseButton::Left) {
            self.slider_drag = None;
        }
        if self.slider_drag != Some(id) {
            return level;
        }
        let t = ((mouse_position().0 - track.x) / track.w).clamp(0.0, 1.0);
        Level::from_index((t * (stops - 1) as f32).round() as usize)
    }

    /// A grid of preset buttons; returns the one clicked.
    #[allow(clippy::too_many_arguments)]
    fn level_presets(&self, l: &Layout, presets: &[Level], per_row: usize, x: f32, y: f32, w: f32, h: f32, current: Level) -> Option<Level> {
        let gap = 8.0;
        let pw = (w - (per_row - 1) as f32 * gap) / per_row as f32;
        let mut chosen = None;
        for (i, &p) in presets.iter().enumerate() {
            let px = x + (i % per_row) as f32 * (pw + gap);
            let py = y + (i / per_row) as f32 * (h + gap);
            if self.choice_button(l, &p.label(), px, py, pw, h, current == p) {
                chosen = Some(p);
            }
        }
        chosen
    }

    fn draw_bot_setup(&mut self, l: &Layout) {
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;
        let gap = 8.0;
        let match_mode = self.settings.bot_match_mode;

        self.text(l, if match_mode { "Bot match" } else { "Play vs bot" }, x, 89.0, 24.0, TEXT);
        if self.button(l, "Cancel", x + inner_w - 80.0, 66.0, 80.0, 32.0) {
            self.show_bot_setup = false;
            self.save_settings();
            return;
        }

        // Mode switch.
        let mw = (inner_w - gap) / 2.0;
        if self.choice_button(l, "You vs bot", x, 108.0, mw, 34.0, !match_mode) {
            self.settings.bot_match_mode = false;
        }
        if self.choice_button(l, "Bot vs bot", x + mw + gap, 108.0, mw, 34.0, match_mode) {
            self.settings.bot_match_mode = true;
        }

        if match_mode {
            self.draw_match_setup(l, x, inner_w);
            if self.button(l, "Start match  (Enter)", x, 632.0, inner_w, 44.0) {
                self.start_match();
                return;
            }
        } else {
            self.draw_play_setup(l, x, inner_w);
            if self.button(l, "Start game  (Enter)", x, 632.0, inner_w, 44.0) {
                self.start_bot_game();
                return;
            }
        }
        self.draw_message(l, x);
    }

    /// Setup for a game against the bot.
    fn draw_play_setup(&mut self, l: &Layout, x: f32, inner_w: f32) {
        let gap = 8.0;

        // Rating, big, with a rough strength description.
        let level = self.settings.bot_level;
        self.text(l, "Strength", x, 174.0, 15.0, TEXT_DIM);
        self.text(l, &level.label(), x, 218.0, 40.0, TEXT);
        let num_w = self.text_width(l, &level.label(), 40.0) / l.s;
        self.text(l, level.title(), x + num_w + 12.0, 216.0, 17.0, TEXT_DIM);

        self.settings.bot_level = self.level_slider(l, 0, x, 244.0, inner_w, level);
        self.text(l, "100", x, 278.0, 13.0, TEXT_DIM);
        let max_w = self.text_width(l, "Max", 13.0) / l.s;
        self.text(l, "Max", x + inner_w - max_w, 278.0, 13.0, TEXT_DIM);
        let hint = "\u{2190} \u{2192} keys";
        let hint_w = self.text_width(l, hint, 13.0) / l.s;
        self.text(l, hint, x + (inner_w - hint_w) / 2.0, 278.0, 13.0, TEXT_DIM);

        let presets = [100, 500, 1000, 1500, 2000, 2500, 3000].map(Level::Rating);
        let presets: Vec<Level> = presets.into_iter().chain([Level::Max]).collect();
        if let Some(p) = self.level_presets(l, &presets, 4, x, 296.0, inner_w, 34.0, self.settings.bot_level) {
            self.settings.bot_level = p;
        }

        // Side.
        self.text(l, "You play", x, 406.0, 15.0, TEXT_DIM);
        let sw = (inner_w - 2.0 * gap) / 3.0;
        for (i, choice) in SideChoice::ALL.into_iter().enumerate() {
            let sx = x + i as f32 * (sw + gap);
            if self.choice_button(l, choice.label(), sx, 416.0, sw, 40.0, self.settings.bot_side == choice) {
                self.settings.bot_side = choice;
            }
        }

        // Options.
        if self.toggle_row(l, "Show eval during the game", self.settings.bot_show_eval, true, x, 474.0, inner_w) {
            self.settings.bot_show_eval = !self.settings.bot_show_eval;
        }
        let eval_note = if self.settings.bot_show_eval {
            "Eval bar and best move stay visible"
        } else {
            "Eval is hidden until the game ends"
        };
        self.text(l, eval_note, x, 522.0, 14.0, TEXT_DIM);

        // Which engine will play.
        if let Some(bot) = &self.bot {
            self.text(l, "Engine", x, 562.0, 15.0, TEXT_DIM);
            self.text(l, &bot.describe(self.settings.bot_level), x, 584.0, 16.0, TEXT);
        }
    }

    /// Setup for a bot-vs-bot match: a strength picker per bot and the number of games.
    fn draw_match_setup(&mut self, l: &Layout, x: f32, inner_w: f32) {
        let presets = [100, 800, 1500, 2200, 3000].map(Level::Rating);
        let presets: Vec<Level> = presets.into_iter().chain([Level::Max]).collect();
        for (i, name) in ["White", "Black"].into_iter().enumerate() {
            let y = 178.0 + i as f32 * 108.0;
            let level = if i == 0 { self.settings.match_a } else { self.settings.match_b };
            self.text(l, name, x, y, 15.0, TEXT_DIM);
            self.text(l, &level.label(), x + 52.0, y + 1.0, 22.0, TEXT);
            let lw = self.text_width(l, &level.label(), 22.0) / l.s;
            self.text(l, level.title(), x + 52.0 + lw + 10.0, y, 14.0, TEXT_DIM);
            let mut new = self.level_slider(l, i as u8 + 1, x, y + 18.0, inner_w, level);
            if let Some(p) = self.level_presets(l, &presets, 6, x, y + 38.0, inner_w, 30.0, level) {
                new = p;
            }
            if i == 0 {
                self.settings.match_a = new;
            } else {
                self.settings.match_b = new;
            }
        }

        self.text(l, "Games", x, 394.0, 15.0, TEXT_DIM);
        let counts = [1usize, 2, 4, 10, 20];
        let gap = 8.0;
        let cw = (inner_w - 4.0 * gap) / 5.0;
        for (i, n) in counts.into_iter().enumerate() {
            let cx = x + i as f32 * (cw + gap);
            if self.choice_button(l, &n.to_string(), cx, 404.0, cw, 34.0, self.settings.match_games == n) {
                self.settings.match_games = n;
            }
        }
        let note = if self.settings.match_games > 1 { "Colours swap after every game" } else { "A single game" };
        self.text(l, note, x, 462.0, 14.0, TEXT_DIM);
        self.text(l, "Browse the moves any time with \u{2190} \u{2192}", x, 482.0, 14.0, TEXT_DIM);

        if let Some(bot) = &self.bot {
            self.text(l, "Engines", x, 524.0, 15.0, TEXT_DIM);
            let white = format!("White: {}", bot.describe(self.settings.match_a));
            let black = format!("Black: {}", bot.describe(self.settings.match_b));
            self.text(l, &white, x, 546.0, 14.0, TEXT);
            self.text(l, &black, x, 566.0, 14.0, TEXT);
        }
    }

    // ------------------------------------------------------------ openings and lessons

    /// Split `text` into lines no wider than `width` (design units). Newlines start new lines.
    fn wrap(&self, l: &Layout, text: &str, size: f32, width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for para in text.split('\n') {
            let mut line = String::new();
            for long_word in para.split_whitespace() {
                // A word wider than the line (such as a file path) is broken anywhere.
                let mut word = long_word.to_string();
                while self.text_width(l, &word, size) > l.len(width) && word.chars().count() > 1 {
                    let mut cut = word.chars().count() - 1;
                    while cut > 1 && self.text_width(l, &word.chars().take(cut).collect::<String>(), size) > l.len(width) {
                        cut -= 1;
                    }
                    let head: String = word.chars().take(cut).collect();
                    if !line.is_empty() {
                        lines.push(std::mem::take(&mut line));
                    }
                    lines.push(head);
                    word = word.chars().skip(cut).collect();
                }
                let word = word.as_str();
                let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if !line.is_empty() && self.text_width(l, &candidate, size) > l.len(width) {
                    lines.push(std::mem::replace(&mut line, word.to_string()));
                } else {
                    line = candidate;
                }
            }
            lines.push(line);
        }
        lines
    }

    /// Draw wrapped text from baseline `y`, at most `max_lines` lines (the last one cut short
    /// with "..." if there is more). Returns the baseline after the last line.
    #[allow(clippy::too_many_arguments)]
    fn paragraph(&self, l: &Layout, text: &str, x: f32, y: f32, width: f32, size: f32, color: Color, max_lines: usize) -> f32 {
        let mut lines = self.wrap(l, text, size, width);
        if lines.len() > max_lines {
            lines.truncate(max_lines);
            if let Some(last) = lines.last_mut() {
                last.push_str(" ...");
                while last.len() > 4 && self.text_width(l, last, size) > l.len(width) {
                    let cut = last.trim_end_matches(" ...").chars().count().saturating_sub(1);
                    *last = last.chars().take(cut).collect::<String>() + " ...";
                }
            }
        }
        let line_h = size * 1.38;
        for (i, line) in lines.iter().enumerate() {
            self.text(l, line, x, y + i as f32 * line_h, size, color);
        }
        y + lines.len() as f32 * line_h
    }

    /// The openings list: pick an opening to learn.
    fn draw_openings(&mut self, l: &Layout) {
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;

        self.text(l, "Openings", x, 89.0, 24.0, TEXT);
        if self.button(l, "Close", x + inner_w - 80.0, 66.0, 80.0, 32.0) {
            self.show_openings = false;
            return;
        }
        self.text(l, "Choose an opening to learn", x, 120.0, 15.0, TEXT_DIM);

        let list_top = 136.0;
        let list_h = 420.0;
        let row_h = 60.0;
        let list = l.rect(x - 8.0, list_top, inner_w + 16.0, list_h);
        draw_rectangle(list.x, list.y, list.w, list.h, Color::new(0.17, 0.175, 0.2, 1.0));

        let folder = self.library_dir.as_ref().map(|d| d.display().to_string());
        let mut clicked = None;
        match (&self.library, &folder) {
            (_, None) => {
                let text = "No openings folder found.\nCreate a folder named \"openings\" next to the app (or set CHESS_OPENINGS to a folder), then press Reload.";
                self.paragraph(l, text, x, list_top + 28.0, inner_w, 16.0, TEXT_DIM, 8);
            }
            (Err(e), _) => {
                self.paragraph(l, e, x, list_top + 28.0, inner_w, 16.0, ERROR, 8);
            }
            (Ok(entries), Some(_)) if entries.is_empty() => {
                self.text(l, "No openings yet", x, list_top + 30.0, 18.0, TEXT);
                let text = "Add .opening files to the openings folder shown below and press Reload. openings/README.md explains the format.";
                self.paragraph(l, text, x, list_top + 58.0, inner_w, 15.0, TEXT_DIM, 8);
            }
            (Ok(entries), Some(_)) => {
                let visible = (list_h / row_h).floor() as usize;
                let max_scroll = entries.len().saturating_sub(visible);
                if list.contains(mouse_position().into()) {
                    let wheel = mouse_wheel().1;
                    if wheel > 0.0 {
                        self.openings_scroll = self.openings_scroll.saturating_sub(1);
                    } else if wheel < 0.0 {
                        self.openings_scroll += 1;
                    }
                }
                self.openings_scroll = self.openings_scroll.min(max_scroll);
                for (i, e) in entries.iter().enumerate().skip(self.openings_scroll).take(visible) {
                    let y = list_top + (i - self.openings_scroll) as f32 * row_h;
                    let row = l.rect(x - 8.0, y, inner_w + 16.0, row_h);
                    if row.contains(mouse_position().into()) {
                        draw_rectangle(row.x, row.y, row.w, row.h, Color::new(1.0, 1.0, 1.0, 0.06));
                    } else if i % 2 == 1 {
                        draw_rectangle(row.x, row.y, row.w, row.h, Color::new(1.0, 1.0, 1.0, 0.03));
                    }
                    match &e.opening {
                        Ok(o) => {
                            let (title, detail) = (o.name.clone(), {
                                let n = o.branch_count();
                                let branches = if n == 1 { "1 branch".to_string() } else { format!("{n} branches") };
                                format!("Play as {}  \u{00B7}  {branches}", o.side.name())
                            });
                            self.paragraph(l, &title, x, y + 25.0, inner_w, 18.0, TEXT, 1);
                            self.paragraph(l, &detail, x, y + 47.0, inner_w, 14.0, TEXT_DIM, 1);
                        }
                        Err(err) => {
                            self.paragraph(l, &e.file, x, y + 25.0, inner_w, 18.0, TEXT_DIM, 1);
                            self.paragraph(l, err, x, y + 47.0, inner_w, 14.0, ERROR, 1);
                        }
                    }
                    if self.clicked(row) {
                        clicked = Some(i);
                    }
                }
                if max_scroll > 0 {
                    let track = l.rect(x + inner_w + 2.0, list_top + 4.0, 4.0, list_h - 8.0);
                    let thumb_h = track.h * visible as f32 / entries.len() as f32;
                    let thumb_y = track.y + (track.h - thumb_h) * (self.openings_scroll as f32 / max_scroll as f32);
                    draw_rectangle(track.x, thumb_y, track.w, thumb_h, TEXT_DIM);
                }
            }
        }

        // Under the list: a broken file's full error, or the folder in use.
        let below = list_top + list_h + 22.0;
        let detail = self.openings_detail.and_then(|i| {
            let e = self.library.as_ref().ok()?.get(i)?;
            Some(format!("{}: {}", e.file, e.opening.as_ref().err()?))
        });
        match (&detail, &folder) {
            (Some(err), _) => {
                self.paragraph(l, err, x, below, inner_w, 14.0, ERROR, 4);
            }
            (None, Some(dir)) => {
                self.text(l, "Folder", x, below, 14.0, TEXT_DIM);
                self.paragraph(l, dir, x, below + 20.0, inner_w, 13.0, TEXT_DIM, 3);
            }
            (None, None) => {}
        }
        if self.button(l, "Reload", x, 644.0, inner_w, 40.0) {
            self.reload_openings();
            let n = self.library.as_ref().map_or(0, |v| v.len());
            self.notify(format!("Found {n} opening file{}", if n == 1 { "" } else { "s" }), false);
        }

        if let Some(i) = clicked {
            let broken = self.library.as_ref().ok().and_then(|v| v.get(i)).is_some_and(|e| e.opening.is_err());
            if broken {
                self.openings_detail = Some(i);
            } else {
                self.start_lesson(i);
            }
        }
        self.draw_message(l, x);
    }

    /// The side panel during a lesson.
    fn draw_lesson(&mut self, l: &Layout) {
        let Some(ls) = &self.lesson else { return };
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;
        let o = &ls.opening;
        let chapter = ls.current();
        let practice = chapter.mode == Mode::Practice;

        // Header: the opening, the chapter and progress through the lesson.
        self.paragraph(l, &o.name, x, 89.0, inner_w, 24.0, TEXT, 1);
        let mode = if practice { "Practice" } else { "Learn" };
        self.paragraph(l, &format!("{}  \u{00B7}  {mode}", ls.chapter_title()), x, 116.0, inner_w, 15.0, ACCENT, 1);
        let n = ls.chapters.len() as f32;
        let gap = 4.0;
        let seg = (inner_w - (n - 1.0) * gap) / n;
        for i in 0..ls.chapters.len() {
            let done = i < ls.chapter || (i == ls.chapter && ls.phase == Phase::Done);
            let color = if done {
                ACCENT
            } else if i == ls.chapter {
                Color::new(0.35, 0.75, 0.95, 0.45)
            } else {
                Color::new(0.36, 0.37, 0.42, 1.0)
            };
            let r = l.rect(x + i as f32 * (seg + gap), 128.0, seg, 5.0);
            draw_rectangle(r.x, r.y, r.w, r.h, color);
        }

        // The body depends on the phase. Text stops above the big button (briefing and end of a
        // part) or the feedback line (while playing).
        let top = 166.0;
        let fit = |y: f32, limit: f32, size: f32| (((limit - y) / (size * 1.38)).floor() as isize + 1).max(1) as usize;
        let (brief_limit, play_limit) = (350.0, 372.0);
        let mut primary: Option<(&str, u8)> = None; // (label, action) for the big button
        match ls.phase {
            Phase::Briefing => {
                let mut y = top;
                let line = ls.line();
                let opponent = o.side.opposite().name();
                let how = match (chapter.mode, chapter.from_ply) {
                    (Mode::Guided, 0) => format!("Play {}'s moves as the green arrow shows. {opponent}'s replies are played for you.", o.side.name()),
                    (Mode::Guided, from) => format!(
                        "The board is set up after {}. Play the moves the green arrow shows.",
                        o.movetext(&line.steps[..from])
                    ),
                    (Mode::Practice, _) => {
                        "Now play the whole line from the start, from memory. Stuck? Press H for a hint.".to_string()
                    }
                };
                // The instructions always fit; the intros get the space above them.
                let how_h = self.wrap(l, &how, 15.0, inner_w).len().min(4) as f32 * 15.0 * 1.38;
                let intro_limit = brief_limit - how_h - 10.0;
                for intro in [if ls.chapter == 0 { o.intro.as_str() } else { "" }, line.intro.as_str()] {
                    if !intro.is_empty() && y <= intro_limit {
                        y = self.paragraph(l, intro, x, y, inner_w, 16.0, TEXT, fit(y, intro_limit, 16.0)) + 10.0;
                    }
                }
                self.paragraph(l, &how, x, y, inner_w, 15.0, TEXT_DIM, 4);
                primary = Some((if ls.chapter == 0 { "Start lesson  (Enter)" } else { "Start  (Enter)" }, 0));
            }
            Phase::Playing => {
                let mut y = top;
                if let Some(step) = ls.last_played() {
                    let who = o.mover(ls.ply - 1);
                    let head = format!("{} {} {}", who.name(), o.move_label(ls.ply - 1), step.san);
                    self.text(l, &head, x, y, 17.0, TEXT_DIM);
                    y += 22.0;
                    if !step.say.is_empty() && (who != o.side || practice) {
                        y = self.paragraph(l, &step.say, x, y, inner_w, 15.0, TEXT_DIM, 3);
                    }
                    y += 14.0;
                }
                if let Some(step) = ls.expected().filter(|_| ls.student_turn()) {
                    let label = o.move_label(ls.ply);
                    if practice {
                        self.text(l, &format!("Your move: {label} ?"), x, y + 4.0, 22.0, TEXT);
                        y += 32.0;
                        let hint = match ls.hint {
                            0 => "Find the book move. Press H for a hint.".to_string(),
                            1 => format!("Hint: move the {}.", opening::piece_on(self.game.position(), step.mv.from)),
                            _ => format!("Hint: play {}.", step.san),
                        };
                        y = self.paragraph(l, &hint, x, y, inner_w, 15.0, TEXT_DIM, 2);
                    } else {
                        self.text(l, &format!("Play {label} {}", step.san), x, y + 4.0, 22.0, GOOD);
                        y += 32.0;
                        if !step.say.is_empty() {
                            y = self.paragraph(l, &step.say, x, y, inner_w, 16.0, TEXT, fit(y, play_limit - 26.0, 16.0));
                        }
                    }
                } else {
                    self.text(l, &format!("{} replies...", o.side.opposite().name()), x, y + 4.0, 18.0, TEXT_DIM);
                    y += 26.0;
                }
                if let Some((text, is_error)) = &self.lesson_feedback {
                    let y = (y + 12.0).min(play_limit);
                    self.paragraph(l, text, x, y, inner_w, 15.0, if *is_error { ERROR } else { GOOD }, fit(y, 404.0, 15.0));
                }
            }
            Phase::Done => {
                let last = ls.is_last_chapter();
                let title = if last { "Lesson complete!" } else if practice { "Line complete" } else { "Well done" };
                self.text(l, title, x, top + 6.0, 26.0, GOOD);
                let mut y = top + 40.0;
                let summary = if !practice {
                    format!("You've seen the {}.", if chapter.line == 0 { "main line".to_string() } else { ls.line().name.clone() })
                } else if ls.mistakes == 0 && ls.hints_used == 0 {
                    "Perfect - no mistakes and no hints.".to_string()
                } else {
                    let plural = |n: u32, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
                    format!("Done with {} and {}.", plural(ls.mistakes, "mistake"), plural(ls.hints_used, "hint"))
                };
                y = self.paragraph(l, &summary, x, y, inner_w, 16.0, TEXT, 2) + 8.0;
                if let Some(step) = ls.last_played().filter(|s| !s.say.is_empty()) {
                    y = self.paragraph(l, &step.say, x, y, inner_w, 15.0, TEXT_DIM, fit(y, brief_limit - 44.0, 15.0)) + 8.0;
                }
                if !last {
                    let next = ls.chapters[ls.chapter + 1];
                    let what = if next.line == 0 { "the main line".to_string() } else { o.lines[next.line].name.clone() };
                    let text = if next.mode == Mode::Practice {
                        format!("Next: play {what} from memory.")
                    } else {
                        format!("Next: {what}.")
                    };
                    self.paragraph(l, &text, x, y, inner_w, 15.0, TEXT_DIM, 2);
                    primary = Some(("Continue  (Enter)", 0));
                } else {
                    primary = Some(("Restart lesson", 1));
                }
            }
        }

        // Moves on the board so far.
        let moves = ls.line().steps[..ls.ply.min(ls.line().steps.len())].to_vec();
        let movetext = if ls.phase == Phase::Briefing { String::new() } else { o.movetext(&moves) };
        let mut lines = self.wrap(l, &movetext, 15.0, inner_w);
        if lines.len() > 2 {
            lines.drain(..lines.len() - 2);
            lines[0].insert_str(0, "... ");
        }
        for (i, line) in lines.iter().enumerate() {
            self.text(l, line, x, 438.0 + i as f32 * 19.0, 15.0, TEXT_DIM);
        }

        if !self.is_live() && self.choice_button(l, "Back to live", x + inner_w - 104.0, 400.0, 104.0, 25.0, true) {
            self.go_live();
        }

        if let Some((label, action)) = primary {
            if self.button(l, label, x, 372.0, inner_w, 40.0) {
                match action {
                    0 => self.lesson_continue(),
                    _ => self.lesson_restart(),
                }
            }
        }

        let bw = (inner_w - 12.0) / 2.0;
        let bh = 40.0;
        let by = 476.0;
        let x2 = x + bw + 12.0;
        let can_hint = self.lesson.as_ref().is_some_and(|ls| ls.student_turn() && ls.current().mode == Mode::Practice);
        if can_hint {
            if self.button(l, "Hint (H)", x, by, bw, bh) {
                self.lesson_hint();
            }
        } else if self.button(l, "Flip board (F)", x, by, bw, bh) {
            self.flipped = !self.flipped;
        }
        if self.button(l, "Restart part", x2, by, bw, bh) {
            self.lesson_restart_chapter();
        }
        if self.button(l, "Copy PGN", x, by + 52.0, bw, bh) {
            clipboard_set(&self.shown_game().to_pgn());
            self.notify("PGN copied to clipboard", false);
        }
        if self.button(l, "Settings", x2, by + 52.0, bw, bh) {
            self.show_settings = true;
        }
        if self.button(l, "Other openings", x, by + 104.0, inner_w, bh) {
            self.open_openings();
        }
        if self.button(l, "Leave lesson", x, by + 156.0, inner_w, bh) {
            self.leave_lesson();
            self.notify("Left the lesson - the position stays on the board", false);
        }
        self.draw_message(l, x);
    }

    fn draw_message(&self, l: &Layout, x: f32) {
        // Transient message
        if let Some(m) = &self.message {
            let age = get_time() - m.shown_at;
            if age < 4.0 {
                let alpha = (1.0 - ((age - 3.0).max(0.0)) as f32).clamp(0.0, 1.0);
                let color = if m.is_error { ERROR } else { TEXT_DIM };
                let mut text = m.text.clone();
                // Keep long errors inside the panel.
                while text.len() > 4 && self.text_width(l, &text, 16.0) > l.len(PANEL_W - 30.0) {
                    text.truncate(text.len() - 4);
                    text.push_str("...");
                    while !text.is_char_boundary(text.len()) {
                        text.pop();
                    }
                }
                self.text(l, &text, x, BOARD_Y + 8.0 * SQUARE + 40.0, 16.0, Color { a: alpha, ..color });
            }
        }
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    let glyph_font = load_font(&[
        "/System/Library/Fonts/Apple Symbols.ttf",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "C:\\Windows\\Fonts\\seguisym.ttf",
    ]);
    let fonts = Fonts {
        ui: load_font(&[
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/Library/Fonts/Arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
        ]),
    };
    // Debug aid: CHESS_SETTINGS="pieces=merida;board=blue" overrides settings without saving them.
    let (settings, persist) = match std::env::var("CHESS_SETTINGS") {
        Ok(s) => (Settings::parse(&s.replace(';', "\n")), false),
        Err(_) => (Settings::load(), true),
    };
    let mut app = App::new(fonts, PieceArt::new(glyph_font), settings, persist);
    app.show_settings = std::env::var("CHESS_SHOW_SETTINGS").is_ok();
    // Debug aids: CHESS_SHOW_BOT=1 opens the bot panel; CHESS_BOT=1 starts a bot game with the saved choices.
    if std::env::var("CHESS_SHOW_BOT").is_ok() {
        app.open_bot_setup();
    }
    if std::env::var("CHESS_BOT").is_ok() {
        app.start_bot_game();
    }
    if std::env::var("CHESS_MATCH").is_ok() {
        app.start_match();
    }
    // Debug aids for lessons: CHESS_SHOW_OPENINGS=1 opens the openings list. CHESS_LESSON=<file
    // or name> starts a lesson; CHESS_LESSON_CHAPTER=n skips to chapter n (from 0) and starts it;
    // CHESS_LESSON_MOVES=n then plays the line's next n moves; CHESS_LESSON_TRY=<move> tries a move.
    if std::env::var("CHESS_SHOW_OPENINGS").is_ok() {
        app.open_openings();
    }
    if let Ok(want) = std::env::var("CHESS_LESSON") {
        app.reload_openings();
        let index = app.library.as_ref().ok().and_then(|entries| {
            entries.iter().position(|e| {
                e.file == want || e.file.trim_end_matches(".opening") == want || e.opening.as_ref().is_ok_and(|o| o.name == want)
            })
        });
        match index {
            Some(i) => app.start_lesson(i),
            None => app.notify(format!("No opening called {want}"), true),
        }
        let env_num = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<usize>().ok());
        if let Some(chapter) = env_num("CHESS_LESSON_CHAPTER") {
            if let Some(ls) = &mut app.lesson {
                for _ in 0..chapter {
                    ls.next_chapter();
                }
            }
            app.lesson_continue();
        }
        for _ in 0..env_num("CHESS_LESSON_MOVES").unwrap_or(0) {
            let Some(ls) = &mut app.lesson else { break };
            if ls.student_turn() {
                let m = ls.expected().map(|s| s.mv);
                if let Some(m) = m {
                    app.lesson_move(m);
                }
            } else {
                app.lesson_reply_at = 0.0;
                app.update_lesson();
            }
        }
        if let Some(m) = std::env::var("CHESS_LESSON_TRY").ok().and_then(|t| notation::parse_move(app.game.position(), &t).ok()) {
            app.lesson_move(m);
        }
        if std::env::var("CHESS_SCREENSHOT").is_ok() {
            // Keep the reply from being played before the screenshot.
            app.lesson_reply_at = f64::MAX;
        }
    }

    // Debug aid: CHESS_SCREENSHOT=out.png renders one scene, saves it and exits.
    // Optional: CHESS_PGN=<movetext> to play moves first, CHESS_SELECT=<square> to select a piece.
    let screenshot = std::env::var("CHESS_SCREENSHOT").ok();
    // CHESS_SCREENSHOT_AFTER=seconds waits longer before the screenshot (e.g. to let a bot match run).
    let screenshot_after: f64 = std::env::var("CHESS_SCREENSHOT_AFTER").ok().and_then(|v| v.parse().ok()).unwrap_or(2.5);
    if let Ok(pgn) = std::env::var("CHESS_PGN") {
        match Game::from_pgn(&pgn) {
            Ok(g) => app.load_game(g, "PGN"),
            Err(e) => app.notify(e, true),
        }
    }
    app.selected = std::env::var("CHESS_SELECT").ok().and_then(|s| position::parse_square(&s));
    // Debug aid: CHESS_VIEW_PLY=n shows the position after n moves (browsing).
    if let Some(ply) = std::env::var("CHESS_VIEW_PLY").ok().and_then(|v| v.parse().ok()) {
        app.view_at(ply);
    }

    let mut frame = 0;
    loop {
        clear_background(BG);
        let l = Layout::current();
        app.handle_shortcuts();
        app.handle_board_input(&l);
        app.update_bot();
        app.update_match();
        app.update_lesson();
        app.update_analysis();
        app.draw_eval_bar(&l);
        app.draw_board(&l);
        app.draw_panel(&l);
        frame += 1;
        if let Some(path) = &screenshot {
            // Give the engine a moment so the bar shows a real evaluation.
            if frame >= 5 && get_time() > screenshot_after {
                get_screen_data().export_png(path);
                break;
            }
        }
        next_frame().await;
    }
}
