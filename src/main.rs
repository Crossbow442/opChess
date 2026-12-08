mod analysis;
mod bot;
mod eco;
mod engine;
#[cfg(test)]
mod engine_old;
mod game;
mod notation;
mod opening;
mod pieces;
mod position;
mod settings;
mod sound;

use std::cell::RefCell;

use macroquad::miniquad::window::{clipboard_get, clipboard_set};
use macroquad::prelude::*;

use analysis::Analyzer;
use bot::{Bot, Level, Rng, SideChoice};
use game::{Game, Outcome};
use opening::{Category, Goal, Lesson, Mode, Opening, Phase, Plan, Verdict};
use pieces::{PIECE_SETS, PieceArt};
use position::{Color as Side, Kind, Move, Piece, Position, Square, file_of, rank_of, sq};
use settings::{BOARD_THEMES, Settings};
use sound::{Cue, SoundBank};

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

// A warm charcoal club room with one green, the colour of the felt and the board.
const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}
const BG: Color = rgb(38, 36, 33);
const PANEL_BG: Color = rgb(49, 46, 43);
/// Inset surfaces inside the panel: lists, the move history.
const SURFACE: Color = rgb(39, 37, 34);
/// Height of the header row inside the game panel's two bubbles (best moves, moves).
const BUBBLE_HEAD: f32 = 28.0;
const FRAME: Color = rgb(28, 26, 24);
const TEXT: Color = rgb(238, 235, 230);
const TEXT_DIM: Color = rgb(163, 157, 149);
const LAST_MOVE: Color = Color::new(0.97, 0.86, 0.25, 0.42);
const SELECTED: Color = Color::new(0.98, 0.80, 0.18, 0.55);
const CHECK: Color = Color::new(0.9, 0.15, 0.15, 0.6);
const HINT: Color = Color::new(0.08, 0.07, 0.05, 0.22);
const BUTTON: Color = rgb(68, 64, 60);
const BUTTON_HOVER: Color = rgb(86, 81, 76);
/// Toggle tracks, slider rails and other "off" parts.
const TRACK: Color = rgb(78, 74, 69);
const ACCENT: Color = rgb(129, 182, 76);
const ACCENT_HOVER: Color = rgb(149, 201, 92);
/// The darker lip under primary buttons.
const ACCENT_SHADE: Color = rgb(88, 128, 48);
const ERROR: Color = rgb(236, 108, 92);
const GOOD: Color = rgb(156, 210, 100);
/// Lessons: the arrow for the move to play, the author's own arrows, marked squares,
/// and the square of the piece to move (a practice hint).
/// Arrow shaft width, as a fraction of a square.
const ARROW_SHAFT: f32 = 0.17;
const ARROW_MOVE: Color = Color::new(0.2, 0.72, 0.32, 0.82);
const ARROW_NOTE: Color = Color::new(1.0, 0.6, 0.1, 0.82);
const MARK: Color = Color::new(0.92, 0.32, 0.22, 0.5);
const HINT_SQUARE: Color = Color::new(0.2, 0.72, 0.32, 0.5);
/// Seconds before the lesson plays the other side's move.
const LESSON_REPLY_DELAY: f64 = 0.6;
/// How long a move takes to slide across the board.
const ANIM_SECS: f64 = 0.14;
/// Seconds the bot "thinks" before a book move when playing a lesson line.
const BOOK_MOVE_DELAY: f64 = 0.45;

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
    /// Titles and primary buttons.
    bold: Option<Font>,
}

/// A filled rectangle with rounded corners (pixel units).
fn rounded_rect(r: Rect, radius: f32, color: Color) {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    if rad < 0.5 {
        draw_rectangle(r.x, r.y, r.w, r.h, color);
        return;
    }
    // One fan of triangles around the centre: nothing overlaps, so translucent colours stay even.
    const STEPS: usize = 6;
    let corners = [(r.right() - rad, r.bottom() - rad, 0.0), (r.x + rad, r.bottom() - rad, 90.0), (r.x + rad, r.y + rad, 180.0), (r.right() - rad, r.y + rad, 270.0)];
    let mut ring = Vec::with_capacity(4 * (STEPS + 1));
    for (cx, cy, start) in corners {
        for i in 0..=STEPS {
            let a = (start + 90.0 * i as f32 / STEPS as f32).to_radians();
            ring.push(vec2(cx + rad * a.cos(), cy + rad * a.sin()));
        }
    }
    let c = r.center();
    for i in 0..ring.len() {
        draw_triangle(c, ring[i], ring[(i + 1) % ring.len()], color);
    }
}

/// A rounded outline (pixel units).
fn rounded_outline(r: Rect, radius: f32, thickness: f32, color: Color) {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0);
    let t = thickness;
    draw_rectangle(r.x + rad, r.y, r.w - 2.0 * rad, t, color);
    draw_rectangle(r.x + rad, r.bottom() - t, r.w - 2.0 * rad, t, color);
    draw_rectangle(r.x, r.y + rad, t, r.h - 2.0 * rad, color);
    draw_rectangle(r.right() - t, r.y + rad, t, r.h - 2.0 * rad, color);
    let arcs = [(r.x + rad, r.y + rad, 180.0), (r.right() - rad, r.y + rad, 270.0), (r.right() - rad, r.bottom() - rad, 0.0), (r.x + rad, r.bottom() - rad, 90.0)];
    for (cx, cy, start) in arcs {
        draw_arc(cx, cy, 16, rad - t / 2.0, start, t, 90.0, color);
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::new(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, a.a + (b.a - a.a) * t)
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

/// A line of moves from `pos` as SAN with move numbers: "12. Nf3", "Nc6", "13. Bb5", or
/// "12... Nc6" when it starts with Black's move. Stops at a move that is not legal.
fn pv_tokens(pos: &Position, moves: &[Move]) -> Vec<String> {
    let mut p = *pos;
    let mut out = Vec::with_capacity(moves.len());
    for (i, &m) in moves.iter().enumerate() {
        let Some(next) = p.play_if_legal(m) else { break };
        let san = notation::to_san(&p, m);
        out.push(match p.side_to_move {
            Side::White => format!("{}. {san}", p.fullmove_number),
            Side::Black if i == 0 => format!("{}... {san}", p.fullmove_number),
            Side::Black => san,
        });
        p = next;
    }
    out
}

/// A scrolling list's position, in design units from the top of its content. It eases toward
/// `target`, which the wheel, the trackpad and the scrollbar move.
#[derive(Clone, Copy, Default)]
struct Scroll {
    pos: f32,
    target: f32,
    /// While the scrollbar thumb is dragged: where on the thumb it was grabbed (design units).
    grab: Option<f32>,
}

impl Scroll {
    /// Where the scrollbar takes clicks: a strip at the view's right edge (`right`), clear of
    /// the rows' chevrons, reaching into the panel margin beyond it.
    fn hit_area(l: &Layout, right: f32, track_y: f32, track_h: f32) -> Rect {
        l.rect(right - 9.0, track_y, 17.0, track_h)
    }

    /// Read the wheel / trackpad (when the pointer is over `view`) and the scrollbar at the
    /// view's right edge, then ease. `view` is in design units; `content` is the list's full
    /// height. Returns whether the scrollbar took the mouse (so rows ignore that click).
    fn update(&mut self, l: &Layout, view: (f32, f32, f32, f32), content: f32) -> bool {
        let (vx, vy, vw, vh) = view;
        let max = (content - vh).max(0.0);
        let mouse: Vec2 = mouse_position().into();
        let list = l.rect(vx, vy, vw, vh);
        if list.contains(mouse) {
            // Trackpads report how far the fingers moved (logical pixels); a mouse wheel ten
            // pixels a notch. Either way, move by that much.
            let dy = mouse_wheel().1;
            if dy != 0.0 {
                self.target -= dy / l.s;
            }
        }
        let mut took_mouse = false;
        if max > 0.0 {
            let (track_y, track_h) = (vy + 4.0, vh - 8.0);
            let thumb_h = Self::thumb_h(vh, content, track_h);
            let thumb_y = track_y + (track_h - thumb_h) * (self.pos / max);
            let hit = Self::hit_area(l, vx + vw, track_y, track_h);
            let my = (mouse.y - l.oy) / l.s;
            if is_mouse_button_pressed(MouseButton::Left) && hit.contains(mouse) {
                // On the thumb: drag it from there. On the track: jump there, then drag.
                self.grab = Some(if (thumb_y..thumb_y + thumb_h).contains(&my) { my - thumb_y } else { thumb_h / 2.0 });
                took_mouse = true;
            }
            if let Some(grab) = self.grab {
                if is_mouse_button_down(MouseButton::Left) {
                    let frac = ((my - grab - track_y) / (track_h - thumb_h)).clamp(0.0, 1.0);
                    self.target = frac * max;
                    self.pos = self.target;
                    took_mouse = true;
                } else {
                    self.grab = None;
                }
            }
        } else {
            self.grab = None;
        }
        self.target = self.target.clamp(0.0, max);
        let ease = (get_frame_time() * 18.0).min(1.0);
        self.pos += (self.target - self.pos) * ease;
        if (self.target - self.pos).abs() < 0.25 {
            self.pos = self.target;
        }
        self.pos = self.pos.clamp(0.0, max);
        took_mouse
    }

    fn thumb_h(view_h: f32, content: f32, track_h: f32) -> f32 {
        (track_h * view_h / content).clamp(28.0_f32.min(track_h), track_h)
    }

    /// Move the target just enough to show the band `top..bottom` of the content.
    fn reveal(&mut self, top: f32, bottom: f32, view_h: f32) {
        if top < self.target {
            self.target = top;
        } else if bottom > self.target + view_h {
            self.target = bottom - view_h;
        }
    }

    /// Draw the scrollbar thumb at the view's right edge (if the content overflows).
    fn draw_bar(&self, l: &Layout, view: (f32, f32, f32, f32), content: f32) {
        let (vx, vy, vw, vh) = view;
        let max = (content - vh).max(0.0);
        if max <= 0.0 {
            return;
        }
        let (track_y, track_h) = (vy + 4.0, vh - 8.0);
        let thumb_h = Self::thumb_h(vh, content, track_h);
        let thumb_y = track_y + (track_h - thumb_h) * (self.pos / max);
        let hit = Self::hit_area(l, vx + vw, track_y, track_h);
        let active = self.grab.is_some() || hit.contains(mouse_position().into());
        let w = if active { 6.0 } else { 4.0 };
        let thumb = l.rect(vx + vw - 4.0 - w, thumb_y, w, thumb_h);
        rounded_rect(thumb, l.len(w / 2.0), if active { TEXT } else { TEXT_DIM });
    }
}

/// Clip drawing to a screen rect (logical pixels), or stop clipping with `None`.
fn clip_to(r: Option<Rect>) {
    let dpi = screen_dpi_scale();
    let clip = r.map(|r| {
        let (x0, y0) = ((r.x * dpi).floor(), (r.y * dpi).floor());
        let (x1, y1) = (((r.x + r.w) * dpi).ceil(), ((r.y + r.h) * dpi).ceil());
        (x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32)
    });
    unsafe { get_internal_gl() }.quad_gl.scissor(clip);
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
    /// Set for endgame practice: the game started from an endgame position with a goal.
    drill: Option<Drill>,
    /// Set for "play the line": the bot follows a lesson line until it ends or the player
    /// leaves it.
    book: Option<Book>,
    /// When the bot's next book move is due (book moves get a short, human-like pause).
    book_due_at: Option<f64>,
}

/// A lesson line the bot plays from (Play in the Lessons list).
#[derive(Clone)]
struct Book {
    opening: Opening,
    /// The line picked in the Lessons list; `None` means a random line each game.
    choice: Option<usize>,
    /// The line followed in this game.
    line: usize,
    /// Still on the line.
    on_book: bool,
}

impl Book {
    fn moves(&self) -> Vec<Move> {
        self.opening.lines[self.line].steps.iter().map(|s| s.mv).collect()
    }

    fn line_name(&self) -> &str {
        &self.opening.lines[self.line].name
    }
}

/// Endgame practice: an endgame lesson's start position (possibly mirrored or with the colours
/// swapped), played out against the strongest bot.
#[derive(Clone)]
struct Drill {
    name: String,
    goal: Goal,
    start: Position,
    human: Side,
}

impl Drill {
    /// Did the finished game reach the goal?
    fn reached(&self, outcome: Outcome) -> bool {
        match outcome {
            Outcome::Checkmate { winner } | Outcome::Resignation { winner } => winner == self.human,
            _ => self.goal == Goal::Draw,
        }
    }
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

/// What the opening label was computed for: (viewed match game, shown ply, move count, start
/// position, last move shown).
type LabelKey = (Option<usize>, usize, usize, Position, Option<Move>);

/// A move sliding across the board, from `before` to `after`.
struct MoveAnim {
    before: Position,
    after: Position,
    mv: Move,
    start: f64,
}

impl MoveAnim {
    /// Eased progress 0..1, or None once finished.
    fn progress(&self) -> Option<f32> {
        let t = ((get_time() - self.start) / ANIM_SECS) as f32;
        (t < 1.0).then(|| 1.0 - (1.0 - t.max(0.0)).powi(3))
    }

    /// The pieces in flight: (piece, from, to). Castling moves the rook too.
    fn flights(&self) -> Vec<(Piece, Square, Square)> {
        let Some(piece) = self.after.piece_at(self.mv.to) else { return Vec::new() };
        let mut out = vec![(piece, self.mv.from, self.mv.to)];
        if self.before.is_castling(self.mv) {
            let rank = rank_of(self.mv.from);
            let (rf, rt) = if file_of(self.mv.to) > file_of(self.mv.from) { (7, 5) } else { (0, 3) };
            if let Some(rook) = self.after.piece_at(sq(rt, rank)) {
                out.push((rook, sq(rf, rank), sq(rt, rank)));
            }
        }
        out
    }
}

/// A scrap of confetti (design units).
struct Confetti {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    spin: f32,
    angle: f32,
    size: f32,
    color: Color,
    born: f64,
}

/// What the feedback layer saw last frame, to notice new moves, results and lesson steps.
struct Seen {
    start: Position,
    len: usize,
    last: Option<Move>,
    outcome: Option<Outcome>,
    view: (Option<usize>, usize),
    lesson: Option<(usize, Phase)>,
}

/// The sound for a move, chess.com style: check beats everything, then promotion, castling,
/// capture.
fn move_cue(before: &Position, m: Move, after: &Position) -> Cue {
    if after.in_check() {
        Cue::Check
    } else if m.promotion.is_some() {
        Cue::Promote
    } else if before.is_castling(m) {
        Cue::Castle
    } else if before.is_capture(m) || before.is_en_passant(m) {
        Cue::Capture
    } else {
        Cue::Move
    }
}

/// Lesson highlights for the board: tinted squares (under the pieces) and arrows (over them).
#[derive(Default)]
struct Annotations {
    squares: Vec<(Square, Color)>,
    arrows: Vec<(Square, Square, Color)>,
}

/// The colour of an arrow or highlighted square drawn with the right mouse button, picked by
/// the modifier held: none, Shift, Alt/Option or Ctrl/Cmd.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ink {
    Plain,
    Green,
    Blue,
    Yellow,
}

impl Ink {
    fn held() -> Ink {
        let down = |a, b| is_key_down(a) || is_key_down(b);
        if down(KeyCode::LeftShift, KeyCode::RightShift) {
            Ink::Green
        } else if down(KeyCode::LeftAlt, KeyCode::RightAlt) {
            Ink::Blue
        } else if down(KeyCode::LeftControl, KeyCode::RightControl) || down(KeyCode::LeftSuper, KeyCode::RightSuper) {
            Ink::Yellow
        } else {
            Ink::Plain
        }
    }

    fn parse(text: &str) -> Option<Ink> {
        Some(match text {
            "plain" | "" => Ink::Plain,
            "green" => Ink::Green,
            "blue" => Ink::Blue,
            "yellow" => Ink::Yellow,
            _ => return None,
        })
    }

    /// Plain arrows are orange and plain squares red, as on chess.com.
    fn arrow(self) -> Color {
        match self {
            Ink::Plain => Color::new(1.0, 0.67, 0.0, 0.8),
            _ => self.square(),
        }
    }

    fn square(self) -> Color {
        match self {
            Ink::Plain => Color::new(0.92, 0.38, 0.31, 0.8),
            Ink::Green => Color::new(0.62, 0.81, 0.25, 0.8),
            Ink::Blue => Color::new(0.28, 0.76, 0.98, 0.8),
            Ink::Yellow => Color::new(0.98, 0.86, 0.2, 0.8),
        }
    }
}

/// Arrows and highlighted squares you draw on the board with the right mouse button. They
/// belong to the position they were drawn on and are cleared when the board shows another one.
#[derive(Default)]
struct Drawing {
    position: Option<Position>,
    squares: Vec<(Square, Ink)>,
    arrows: Vec<(Square, Square, Ink)>,
}

impl Drawing {
    fn clear(&mut self) {
        *self = Drawing::default();
    }

    /// Start drawing on `pos` (clearing what was drawn on another position).
    fn on(&mut self, pos: Position) -> &mut Drawing {
        if self.position != Some(pos) {
            self.clear();
            self.position = Some(pos);
        }
        self
    }

    /// Highlight a square, or take the highlight off if it already has this colour.
    fn toggle_square(&mut self, s: Square, ink: Ink) {
        let had = self.squares.iter().position(|&(t, _)| t == s).map(|i| self.squares.remove(i));
        if had != Some((s, ink)) {
            self.squares.push((s, ink));
        }
    }

    /// Draw an arrow, or take it off if it is already there in this colour.
    fn toggle_arrow(&mut self, from: Square, to: Square, ink: Ink) {
        let had = self.arrows.iter().position(|&(a, b, _)| (a, b) == (from, to)).map(|i| self.arrows.remove(i));
        if had != Some((from, to, ink)) {
            self.arrows.push((from, to, ink));
        }
    }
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
    history_scroll: Scroll,
    /// The engine line under the pointer in the best-moves bubble: (position, its first move),
    /// drawn as an arrow on the board. Set by the panel, so the board shows it a frame later.
    engine_hover: Option<(Position, Move)>,
    /// Your arrows and highlighted squares (right mouse button).
    drawing: Drawing,
    /// The square a right-button press started on. Nothing is drawn until the button is
    /// released: then it becomes an arrow (or a highlight), or removes one.
    right_drag: Option<Square>,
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
    /// The Lessons list is open in the side panel.
    show_openings: bool,
    /// The openings folder and what was found in it (re-read whenever the list opens).
    library_dir: Option<std::path::PathBuf>,
    library: Result<Vec<opening::Entry>, String>,
    openings_scroll: Scroll,
    /// The tab shown in the Lessons list.
    lessons_tab: Category,
    /// A broken opening file whose error is shown under the list.
    openings_detail: Option<usize>,
    /// The lesson whose page (Learn / Practice / Play) is open in the Lessons list.
    lesson_page: Option<usize>,
    /// The line picked on that page: `None` is "all lines".
    line_choice: Option<usize>,
    /// Playing a lesson line: the bot setup panel shows the line instead of the usual choices.
    play_setup: Option<(Opening, Option<usize>)>,
    lesson: Option<Lesson>,
    /// The lesson plays the other side's move no earlier than this.
    lesson_reply_at: f64,
    /// What the lesson said about the student's last try: (text, is_error).
    lesson_feedback: Option<(String, bool)>,
    /// Eased hover highlights, keyed by widget position.
    hover: RefCell<std::collections::HashMap<(i32, i32), f32>>,
    /// Opening names, and the last one looked up: (what was looked up, the answer).
    names: eco::OpeningNames,
    label_cache: RefCell<Option<(LabelKey, Option<(String, String)>)>>,
    sounds: Option<SoundBank>,
    /// Re-read your sound files on the next frame (the main loop does it; loading is async).
    reload_sounds: bool,
    /// Cues waiting to be played (they land with the sliding piece): (when, cue).
    queued: Vec<(f64, Cue, Option<Square>)>,
    seen: Option<Seen>,
    anim: Option<MoveAnim>,
    confetti: Vec<Confetti>,
    /// The last move was dropped by dragging, so it doesn't slide.
    dropped: bool,
    /// When the current lesson chapter ended (for the title's pop).
    lesson_done_at: Option<f64>,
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
            history_scroll: Scroll::default(),
            engine_hover: None,
            drawing: Drawing::default(),
            right_drag: None,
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
            openings_scroll: Scroll::default(),
            lessons_tab: Category::Opening,
            openings_detail: None,
            lesson_page: None,
            line_choice: None,
            play_setup: None,
            lesson: None,
            lesson_reply_at: 0.0,
            lesson_feedback: None,
            hover: RefCell::new(std::collections::HashMap::new()),
            names: eco::OpeningNames::load(),
            label_cache: RefCell::new(None),
            sounds: None,
            reload_sounds: false,
            queued: Vec::new(),
            seen: None,
            anim: None,
            confetti: Vec::new(),
            dropped: false,
            lesson_done_at: None,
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
        self.cue(Cue::Start);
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
                    self.queued.push((now, Cue::Start, None));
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

    /// The normal bot setup (not for a lesson line).
    fn open_bot_setup_fresh(&mut self) {
        self.play_setup = None;
        self.open_bot_setup();
    }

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
            drill: None,
            book: None,
            book_due_at: None,
        });
        self.show_bot_setup = false;
        self.resign_armed_at = None;
        self.save_settings();
        self.cue(Cue::Start);
        self.notify(format!("New game vs bot {} - you play {}", level.label(), human.name()), false);
    }

    /// Endgame practice on a random endgame from the Lessons list (one that has a goal), at
    /// random mirrored and/or with the colours swapped so the same few positions stay fresh.
    fn start_practice(&mut self) {
        let pool: Vec<Drill> = self
            .library
            .as_ref()
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|e| e.opening.as_ref().ok())
                    .filter(|o| o.category == Category::Endgame)
                    .filter_map(|o| Some(Drill { name: o.name.clone(), goal: o.goal?, start: o.start, human: o.side }))
                    .collect()
            })
            .unwrap_or_default();
        if pool.is_empty() {
            self.notify("No endgames with a goal to practice", true);
            return;
        }
        let mut rng = Rng::seeded();
        // Don't serve the same endgame twice in a row when there is a choice.
        let last = self.bot_game.as_ref().and_then(|b| b.drill.as_ref()).map(|d| d.name.clone());
        let mut pick = rng.below(pool.len());
        if pool.len() > 1 && last.as_deref() == Some(pool[pick].name.as_str()) {
            pick = (pick + 1 + rng.below(pool.len() - 1)) % pool.len();
        }
        let mut drill = pool[pick].clone();
        let (mirror, swap) = (rng.below(2) == 1, rng.below(2) == 1);
        if let Some(p) = opening::transform(&drill.start, mirror, swap) {
            drill.start = p;
            if swap {
                drill.human = drill.human.opposite();
            }
        }
        self.begin_drill(drill);
    }

    /// Play `drill` from its start position against the strongest bot.
    fn begin_drill(&mut self, drill: Drill) {
        self.leave_match();
        self.leave_lesson();
        self.bot.get_or_insert_with(Bot::new).cancel();
        let mut game = Game::from_position(drill.start);
        game.set_tag("Event", &format!("Endgame practice: {}", drill.name));
        let engine = format!("OpenChess bot ({})", Level::Max.label());
        let (white, black) = if drill.human == Side::White { ("You", engine.as_str()) } else { (engine.as_str(), "You") };
        game.set_tag("White", white);
        game.set_tag("Black", black);
        self.game = game;
        self.reset_interaction();
        self.history_key = None;
        self.flipped = drill.human == Side::Black;
        self.notify(format!("Practice: {} as {}", drill.goal.task(), drill.human.name()), false);
        self.bot_game = Some(BotGame {
            level: Level::Max,
            human: drill.human,
            show_eval: false,
            requested_at: None,
            announced: false,
            drill: Some(drill),
            book: None,
            book_due_at: None,
        });
        self.show_openings = false;
        self.show_bot_setup = false;
        self.show_settings = false;
        self.resign_armed_at = None;
        self.cue(Cue::Start);
    }

    /// Play a lesson line against the bot: it plays the line's moves for its side until the
    /// line ends or the player leaves it, then plays on at the chosen strength.
    fn start_line_game(&mut self, opening: Opening, choice: Option<usize>) {
        self.leave_match();
        self.leave_lesson();
        let choices = opening.line_choices();
        if choices.is_empty() {
            return;
        }
        let line = match choice {
            Some(i) => i,
            None => choices[Rng::seeded().below(choices.len())],
        };
        let level = self.settings.bot_level;
        let human = opening.side;
        self.bot.get_or_insert_with(Bot::new).cancel();
        let mut game = Game::from_position(opening.start);
        game.set_tag("Event", &format!("Play the line: {} ({})", opening.name, opening.lines[line].name));
        let bot_name = format!("OpenChess bot ({})", level.label());
        let (white, black) = if human == Side::White { ("You", bot_name.as_str()) } else { (bot_name.as_str(), "You") };
        game.set_tag("White", white);
        game.set_tag("Black", black);
        self.game = game;
        self.reset_interaction();
        self.history_key = None;
        self.flipped = human == Side::Black;
        let book = Book { opening, choice, line, on_book: true };
        self.notify(format!("{}: the bot follows the line", book.line_name()), false);
        self.bot_game = Some(BotGame {
            level,
            human,
            show_eval: self.settings.bot_show_eval,
            requested_at: None,
            announced: false,
            drill: None,
            book: Some(book),
            book_due_at: None,
        });
        self.play_setup = None;
        self.show_bot_setup = false;
        self.show_openings = false;
        self.show_settings = false;
        self.resign_armed_at = None;
        self.save_settings();
        self.cue(Cue::Start);
    }

    /// The bot setup panel, set up for playing a lesson line.
    fn open_play_setup(&mut self, opening: Opening, choice: Option<usize>) {
        self.play_setup = Some((opening, choice));
        self.open_bot_setup();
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
        // Endgame practice uses the 50-move rule, so that a draw can be held and a win must be
        // made in time.
        if bg.drill.is_some() {
            self.game.apply_fifty_move_rule();
        }
        if let Some(o) = self.game.outcome() {
            if !bg.announced {
                bg.announced = true;
                let text = match (&bg.drill, o) {
                    (Some(d), o) if d.reached(o) => "Goal reached - well played!",
                    (Some(_), _) => "Goal missed - try again",
                    (None, Outcome::Checkmate { winner } | Outcome::Resignation { winner }) if winner == bg.human => "You won!",
                    (None, Outcome::Checkmate { .. } | Outcome::Resignation { .. }) => "The bot won",
                    (None, _) => "Draw",
                };
                self.notify(text, false);
            }
            return;
        }
        // Play the line: the bot plays the line's moves while the game follows it.
        let mut book_note = None;
        if let Some(book) = bg.book.as_mut().filter(|b| b.on_book) {
            let line = book.moves();
            let played = self.game.moves();
            let on_line = played.len() <= line.len() && played.iter().zip(&line).all(|(a, b)| a == b);
            if !on_line {
                book.on_book = false;
                book_note = Some("You left the line - the bot plays on its own now");
            } else if played.len() == line.len() {
                book.on_book = false;
                book_note = Some("End of the line - from here it's a real game");
            } else if self.game.position().side_to_move != bg.human {
                let due = *bg.book_due_at.get_or_insert(get_time() + BOOK_MOVE_DELAY);
                if get_time() >= due {
                    bg.book_due_at = None;
                    let m = line[played.len()];
                    if let Err(e) = self.game.play(m) {
                        self.notify(format!("Bot: {e}"), true);
                    }
                }
                return;
            }
        }
        if let Some(note) = book_note {
            self.notify(note, false);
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

    /// ECO code and name of the opening on the board (as shown, so browsing updates it).
    fn opening_label(&self) -> Option<(String, String)> {
        let g = self.shown_game();
        let ply = self.shown_ply().min(g.moves().len());
        let key: LabelKey = (self.view_game, ply, g.moves().len(), *g.start_position(), ply.checked_sub(1).map(|i| g.moves()[i]));
        if let Some((k, v)) = &*self.label_cache.borrow() {
            if *k == key {
                return v.clone();
            }
        }
        let v = self.names.name(g.start_position(), &g.moves()[..ply]).map(|(e, n)| (e.to_string(), n.to_string()));
        *self.label_cache.borrow_mut() = Some((key, v.clone()));
        v
    }

    // ------------------------------------------------------------ sound, motion, celebration

    /// Play a cue (if sound is on): your file for it from the sounds folder, or Felt.
    fn cue(&mut self, cue: Cue) {
        self.cue_on(cue, None);
    }

    /// Play a cue that lands on a square (moves sound like where the piece lands).
    fn cue_on(&mut self, cue: Cue, square: Option<Square>) {
        if let (true, Some(bank)) = (self.settings.sound, self.sounds.as_mut()) {
            bank.play(sound::CUSTOM, cue, square, self.settings.sound_volume);
        }
    }

    /// Show the custom sounds folder in Finder (creating it, with a note on what goes in it)
    /// and re-read it when the app comes back into focus.
    fn open_sounds_folder(&mut self) {
        let Some(dir) = sound::custom_dir() else { return };
        let _ = std::fs::create_dir_all(&dir);
        let readme = dir.join("README.txt");
        if !readme.exists() {
            let names: Vec<String> = Cue::ALL.iter().map(|&c| format!("  {}", sound::file_names(c).join(" or "))).collect();
            let text = format!(
                "Put your own sound files here: OpenChess plays them instead of its built-in sounds.\n\
                 Name each file after the sound it replaces (any of .wav .mp3 .m4a .ogg .flac .aiff):\n\n{}\n\n\
                 Sounds you don't provide use the built-in Felt sounds. Files here stay on this computer.\n",
                names.join("\n")
            );
            let _ = std::fs::write(&readme, text);
        }
        let _ = std::process::Command::new("open").arg(&dir).spawn();
        self.reload_sounds = true;
        self.notify("Add files there, then come back: they're read again automatically", false);
    }

    /// A move, a capture and a check in the current sound.
    fn preview_sound(&mut self) {
        let now = get_time();
        // e4, then a capture on d5, then a check: three different squares.
        self.queued.extend([(now, Cue::Move, Some(28)), (now + 0.32, Cue::Capture, Some(35)), (now + 0.7, Cue::Check, None)]);
    }

    fn cue_later(&mut self, delay: f64, cue: Cue) {
        self.queued.push((get_time() + delay, cue, None));
    }

    /// Confetti bursting up from the bottom corners of the board.
    fn celebrate(&mut self, big: bool) {
        let mut rng = Rng::seeded();
        let colors = [ACCENT, rgb(247, 205, 70), rgb(236, 108, 92), rgb(92, 170, 230), rgb(246, 242, 236), rgb(186, 140, 230)];
        let n = if big { 170 } else { 80 };
        let now = get_time();
        for i in 0..n {
            let left = i % 2 == 0;
            let mut r = || rng.unit() as f32;
            let (x, dir) = if left { (BOARD_X + 10.0, 1.0) } else { (BOARD_X + 8.0 * SQUARE - 10.0, -1.0) };
            self.confetti.push(Confetti {
                x,
                y: BOARD_Y + 8.0 * SQUARE - 10.0,
                vx: dir * (120.0 + 420.0 * r()),
                vy: -(620.0 + 520.0 * r()),
                spin: (r() - 0.5) * 14.0,
                angle: r() * 6.28,
                size: 7.0 + 6.0 * r(),
                color: colors[(r() * colors.len() as f32) as usize % colors.len()],
                born: now + 0.12 * r() as f64,
            });
        }
    }

    /// Notice what changed since the last frame and give it sound and motion: moves slide and
    /// click, games end with a chime, lessons celebrate.
    fn update_feedback(&mut self) {
        let now = get_time();
        let due: Vec<(Cue, Option<Square>)> = self.queued.iter().filter(|(t, _, _)| *t <= now).map(|&(_, c, s)| (c, s)).collect();
        self.queued.retain(|(t, _, _)| *t > now);
        for (c, s) in due {
            self.cue_on(c, s);
        }

        // Confetti physics.
        let dt = get_frame_time().min(0.05);
        for c in &mut self.confetti {
            if now < c.born {
                continue;
            }
            c.vy += 1250.0 * dt;
            c.vx *= 1.0 - 1.2 * dt;
            c.vy *= 1.0 - 0.6 * dt;
            c.x += c.vx * dt;
            c.y += c.vy * dt;
            c.angle += c.spin * dt;
        }
        self.confetti.retain(|c| now - c.born < 3.2 && c.y < DESIGN_H + 40.0);

        let len = self.game.moves().len();
        let start = *self.game.start_position();
        let outcome = self.game.outcome();
        let view = (self.view_game, self.shown_ply());
        let lesson = self.lesson.as_ref().map(|ls| (ls.chapter, ls.phase));
        let last = self.game.moves().last().copied();
        let Some(seen) = self.seen.replace(Seen { start, len, last, outcome, view, lesson }) else { return };

        let same_game = seen.start == start && len >= seen.len && (seen.len == 0 || self.game.moves().get(seen.len - 1).copied() == seen.last);
        let mut delay = 0.0;
        if same_game && len == seen.len + 1 {
            let before = self.game.position_at(len - 1);
            let m = self.game.moves()[len - 1];
            let after = *self.game.position();
            let mut cue = move_cue(&before, m, &after);
            if cue == Cue::Move && self.is_opponent(before.side_to_move) {
                cue = Cue::MoveOpponent;
            }
            if self.is_live() && !self.dropped {
                self.anim = Some(MoveAnim { before, after, mv: m, start: now });
                delay = ANIM_SECS * 0.85;
                self.queued.push((now + delay, cue, Some(m.to)));
            } else {
                self.cue_on(cue, Some(m.to));
            }
        } else if seen.view.0 == view.0 && !self.is_live() || (seen.view != view && seen.len == len) {
            // Browsing: stepping forward slides the move in, stepping back just clicks.
            let game_len = self.shown_game().moves().len();
            if view.1 == seen.view.1 + 1 && view.1 <= game_len {
                let g = self.shown_game();
                let before = g.position_at(view.1 - 1);
                let m = g.moves()[view.1 - 1];
                let after = g.position_at(view.1);
                let cue = move_cue(&before, m, &after);
                self.anim = Some(MoveAnim { before, after, mv: m, start: now });
                self.queued.push((now + ANIM_SECS * 0.85, cue, Some(m.to)));
            } else if view.1 + 1 == seen.view.1 {
                let m = self.shown_game().moves().get(view.1).copied();
                self.cue_on(Cue::Move, m.map(|m| m.from));
            }
        }
        self.dropped = false;

        // A game just ended.
        if same_game && seen.outcome.is_none() {
            if let Some(o) = outcome {
                let ending = if self.lesson.is_some() {
                    None
                } else if let Some(bg) = &self.bot_game {
                    let won = matches!(o, Outcome::Checkmate { winner } | Outcome::Resignation { winner } if winner == bg.human);
                    match &bg.drill {
                        Some(d) if d.reached(o) => Some((Cue::Win, true)),
                        Some(_) => Some((Cue::Fail, false)),
                        None if won => Some((Cue::Win, true)),
                        None => Some((Cue::End, false)),
                    }
                } else {
                    Some((Cue::End, false))
                };
                if let Some((cue, party)) = ending {
                    self.cue_later(delay + 0.22, cue);
                    if party {
                        self.celebrate(false);
                    }
                }
            }
        }

        // Lesson progress.
        if let (Some(ls), Some((_, was))) = (&self.lesson, seen.lesson) {
            if lesson.is_some_and(|(c, _)| Some(c) == seen.lesson.map(|s| s.0)) {
                if was != Phase::Done && ls.phase == Phase::Done {
                    self.lesson_done_at = Some(now);
                }
                match (was, ls.phase) {
                    (Phase::Playing, Phase::Done) if ls.is_last_chapter() => {
                        self.cue_later(delay + 0.2, Cue::Complete);
                        self.celebrate(true);
                    }
                    (Phase::Playing, Phase::Done) => self.cue_later(delay + 0.2, Cue::Chapter),
                    (Phase::Briefing, Phase::Playing) => self.cue(Cue::Start),
                    _ => {}
                }
            }
        }
    }

    /// Whether a move by `side` is the other side's (the bot, the lesson's replies, or either
    /// bot in a match); in free play every move is the player's.
    fn is_opponent(&self, side: Side) -> bool {
        if let Some(ls) = &self.lesson {
            side != ls.opening.side
        } else if let Some(bg) = &self.bot_game {
            side != bg.human
        } else {
            self.bot_match.is_some()
        }
    }

    fn draw_confetti(&self, l: &Layout) {
        let now = get_time();
        for c in &self.confetti {
            if now < c.born {
                continue;
            }
            let age = (now - c.born) as f32;
            let alpha = (1.0 - (age - 2.4).max(0.0) / 0.8).clamp(0.0, 1.0);
            // A flat scrap turning over: its width swings with the angle.
            let w = l.len(c.size) * (0.25 + 0.75 * c.angle.cos().abs());
            let h = l.len(c.size * 0.55);
            draw_rectangle_ex(
                l.x(c.x),
                l.y(c.y),
                w,
                h,
                DrawRectangleParams { offset: vec2(0.5, 0.5), rotation: c.angle * 0.6, color: Color { a: alpha, ..c.color } },
            );
        }
    }

    /// The evaluation is hidden while a bot game that asked for it is still going, and in lessons.
    fn eval_hidden(&self) -> bool {
        (self.bot_game.as_ref().is_some_and(|b| !b.show_eval) && !self.game.is_over()) || self.lesson.is_some()
    }

    // ------------------------------------------------------------ opening lessons

    /// Show the Lessons list, re-reading the folder so edited files show up.
    fn open_openings(&mut self) {
        self.reload_openings();
        self.show_openings = true;
        self.show_settings = false;
        self.show_bot_setup = false;
        self.lesson_page = None;
    }

    fn reload_openings(&mut self) {
        self.library_dir = opening::find_dir();
        self.library = match &self.library_dir {
            Some(dir) => opening::load_dir(dir),
            None => Ok(Vec::new()),
        };
        self.openings_detail = None;
    }

    /// Open the Lessons list on the page of the lesson called `name` (or the list itself).
    fn open_lesson_page(&mut self, name: &str) {
        self.open_openings();
        let index = self.library.as_ref().ok().and_then(|entries| entries.iter().position(|e| e.opening.as_ref().is_ok_and(|o| o.name == name)));
        if let Some(i) = index {
            self.lessons_tab = self.library.as_ref().ok().map_or(Category::Opening, |e| e[i].category);
            self.lesson_page = Some(i);
            self.line_choice = None;
        }
    }

    /// The opening of the `index`th entry of the Lessons list, if it loaded.
    fn library_opening(&self, index: usize) -> Option<Opening> {
        self.library.as_ref().ok()?.get(index)?.opening.as_ref().ok().cloned()
    }

    /// Start a lesson on the `index`th entry of the Lessons list (if it loaded).
    fn start_lesson(&mut self, index: usize, plan: Plan) {
        let Some(o) = self.library_opening(index) else { return };
        self.start_lesson_on(o, plan);
    }

    fn start_lesson_on(&mut self, o: Opening, plan: Plan) {
        self.leave_bot_game();
        self.leave_match();
        self.flipped = o.side == Side::Black;
        self.lessons_tab = o.category;
        self.lesson = Some(Lesson::new(o, plan));
        self.lesson_show_board();
        self.show_openings = false;
        self.show_settings = false;
        self.show_bot_setup = false;
    }

    /// Put the lesson's start position on the board, ready for the current chapter's briefing.
    fn lesson_show_board(&mut self) {
        let Some(ls) = &self.lesson else { return };
        let mut game = Game::from_position(ls.opening.start);
        game.set_tag("Event", &format!("Lesson: {}", ls.opening.name));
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

    /// After learning: practise every line of the same lesson.
    fn lesson_practice_all(&mut self) {
        if let Some(o) = self.lesson.as_ref().map(|ls| ls.opening.clone()) {
            self.start_lesson_on(o, Plan::Practice(None));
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
        if feedback.1 {
            self.cue(Cue::Illegal);
        }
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

    /// Arrows and highlights, chess.com style: right-click a square to highlight it, right-drag
    /// to draw an arrow (again to remove it), with Shift / Alt / Ctrl for other colours. Any
    /// left click on the board clears them, and so does showing another position. Works in
    /// every mode, browsing included.
    fn handle_drawing(&mut self, l: &Layout) {
        let shown = self.shown_position();
        if self.drawing.position.is_some_and(|p| p != shown) {
            self.drawing.clear();
        }
        if self.pending_promotion.is_some() {
            self.right_drag = None;
            return;
        }
        let mouse = mouse_position();
        if is_mouse_button_pressed(MouseButton::Right) {
            self.right_drag = self.square_at(l, mouse);
        }
        if is_mouse_button_released(MouseButton::Right) {
            if let (Some(from), Some(to)) = (self.right_drag.take(), self.square_at(l, mouse)) {
                let ink = Ink::held();
                let d = self.drawing.on(shown);
                if from == to {
                    d.toggle_square(from, ink);
                } else {
                    d.toggle_arrow(from, to, ink);
                }
            }
        }
        if is_mouse_button_pressed(MouseButton::Left) && self.square_at(l, mouse).is_some() {
            self.drawing.clear();
            self.right_drag = None;
        }
    }

    fn handle_board_input(&mut self, l: &Layout) {
        self.handle_drawing(l);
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
                    self.dropped = true;
                    self.try_move(sel, t);
                } else if t != sel && self.game.position().piece_at(t).is_none_or(|p| p.color != self.game.position().side_to_move) {
                    // Dropped on a square it can't go to: buzz.
                    self.cue(Cue::Illegal);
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
            if self.show_openings && self.lesson_page.is_some() && !self.show_settings {
                self.lesson_page = None;
            } else {
                self.show_settings = false;
                self.show_bot_setup = false;
                self.show_openings = false;
                self.play_setup = None;
            }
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
            if !self.settings.bot_match_mode || self.play_setup.is_some() {
                let i = self.settings.bot_level.index();
                if is_key_pressed(KeyCode::Left) && i > 0 {
                    self.settings.bot_level = Level::from_index(i - 1);
                }
                if is_key_pressed(KeyCode::Right) {
                    self.settings.bot_level = Level::from_index(i + 1);
                }
            }
            if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
                if let Some((opening, choice)) = self.play_setup.clone() {
                    self.start_line_game(opening, choice);
                } else if self.settings.bot_match_mode {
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
        rounded_rect(frame, l.len(8.0), FRAME);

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
        let drawn = self.drawing.position.is_some_and(|p| p == *pos);
        let my_squares = self.drawing.squares.iter().filter(|_| drawn).map(|&(s, ink)| (s, ink.square()));
        for (s, color) in notes.squares.iter().copied().chain(my_squares) {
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

        // A move sliding in: its pieces are drawn on their way, not on their squares.
        let flights = match (&self.anim, self.anim.as_ref().and_then(|a| a.progress())) {
            (Some(a), Some(t)) if a.after == *pos => a.flights().into_iter().map(|f| (f, t)).collect(),
            _ => Vec::new(),
        };

        // Pieces (the dragged one is drawn last, under the cursor).
        let dragged = if self.dragging { self.selected } else { None };
        for s in 0..64u8 {
            if let Some(p) = pos.piece_at(s) {
                if flights.iter().any(|((_, _, to), _)| *to == s) {
                    continue;
                }
                let r = self.square_rect(l, s);
                if dragged == Some(s) {
                    self.draw_piece(p, r.center().x, r.center().y, r.w);
                    draw_rectangle(r.x, r.y, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.25));
                    continue;
                }
                self.draw_piece(p, r.center().x, r.center().y, r.w);
            }
        }

        for ((piece, from, to), t) in &flights {
            let (a, b) = (self.square_rect(l, *from).center(), self.square_rect(l, *to).center());
            let p = a + (b - a) * *t;
            self.draw_piece(*piece, p.x, p.y, l.len(SQUARE));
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
        if let Some((_, m)) = self.engine_hover.filter(|(p, _)| p == pos && !self.eval_hidden()) {
            self.draw_arrow(l, m.from, m.to, Color { a: 0.8, ..ACCENT });
        }
        for &(from, to, ink) in self.drawing.arrows.iter().filter(|_| drawn) {
            self.draw_arrow(l, from, to, ink.arrow());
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

    /// An arrow from the centre of one square to another, drawn over the pieces. A knight's
    /// jump is drawn as an L: along the long side first, then the short one.
    fn draw_arrow(&self, l: &Layout, from: Square, to: Square, color: Color) {
        let a = self.square_rect(l, from).center();
        let b = self.square_rect(l, to).center();
        let (df, dr) = (file_of(from).abs_diff(file_of(to)), rank_of(from).abs_diff(rank_of(to)));
        if matches!((df, dr), (1, 2) | (2, 1)) {
            // Files run across the screen and ranks up and down it, flipped or not.
            let corner = if dr == 2 { vec2(a.x, b.y) } else { vec2(b.x, a.y) };
            let half = l.len(SQUARE) * ARROW_SHAFT / 2.0;
            // The first leg covers the corner; the second starts just past it, so the
            // translucent legs never overlap.
            let end = corner + (corner - a).normalize() * half;
            draw_line(a.x, a.y, end.x, end.y, half * 2.0, color);
            self.straight_arrow(l, corner + (b - corner).normalize() * half, b, color);
        } else {
            self.straight_arrow(l, a, b, color);
        }
    }

    /// A straight arrow from screen point `a` to the square centre `b`.
    fn straight_arrow(&self, l: &Layout, a: Vec2, b: Vec2, color: Color) {
        let len = a.distance(b);
        if len < 1.0 {
            return;
        }
        let dir = (b - a) / len;
        let normal = vec2(-dir.y, dir.x);
        let sq = l.len(SQUARE);
        let (shaft, head_len, head_w) = (sq * ARROW_SHAFT, (sq * 0.42).min(len * 0.6), sq * 0.46);
        // The head's tip stops a little short of the centre so it doesn't hide the target piece's middle.
        let tip = b - dir * sq * 0.12;
        let base = tip - dir * head_len;
        if (base - a).dot(dir) > 0.0 {
            draw_line(a.x, a.y, base.x, base.y, shaft, color);
        }
        draw_triangle(tip, base + normal * head_w / 2.0, base - normal * head_w / 2.0, color);
    }

    /// How far (0..1) the hover highlight of the widget at design point (x, y) has faded in.
    /// Widgets ease in and out instead of snapping.
    fn hover_amount(&self, x: f32, y: f32, hover: bool) -> f32 {
        let key = ((x * 2.0) as i32, (y * 2.0) as i32);
        let mut map = self.hover.borrow_mut();
        let v = map.entry(key).or_insert(0.0);
        let speed = (get_frame_time() * 16.0).min(1.0);
        *v += (if hover { 1.0 } else { 0.0 } - *v) * speed;
        *v
    }

    /// Centered label on a widget, nudged down while pressed.
    fn button_label(&self, l: &Layout, r: Rect, label: &str, size: f32, color: Color, bold: bool, pressed: bool) {
        let font = if bold { self.fonts.bold.as_ref().or(self.fonts.ui.as_ref()) } else { self.fonts.ui.as_ref() };
        let fs = l.len(size).round() as u16;
        let d = measure_text(label, font, fs, 1.0);
        let label_w = d.width;
        let mut text = label.to_string();
        if label_w > r.w - l.len(10.0) {
            text = self.fit(l, label, size, (r.w - l.len(12.0)) / l.s);
        }
        let tw = measure_text(&text, font, fs, 1.0).width;
        let push = if pressed { l.len(1.0) } else { 0.0 };
        draw_text_ex(
            &text,
            r.center().x - tw / 2.0,
            r.center().y + d.offset_y / 2.0 - l.len(1.0) + push,
            TextParams { font, font_size: fs, color, ..Default::default() },
        );
    }

    /// A secondary button: the everyday kind.
    fn button(&self, l: &Layout, label: &str, x: f32, y: f32, w: f32, h: f32) -> bool {
        let r = l.rect(x, y, w, h);
        let hover = r.contains(mouse_position().into()) && self.pending_promotion.is_none();
        let pressed = hover && is_mouse_button_down(MouseButton::Left);
        let t = self.hover_amount(x, y, hover);
        let fill = if pressed { mix(BUTTON, BG, 0.3) } else { mix(BUTTON, BUTTON_HOVER, t) };
        rounded_rect(Rect { y: r.y + l.len(2.0), ..r }, l.len(8.0), Color { a: 0.35, ..BLACK });
        rounded_rect(r, l.len(8.0), fill);
        self.button_label(l, r, label, 18.0, TEXT, false, pressed);
        hover && is_mouse_button_pressed(MouseButton::Left)
    }

    /// The main action of a screen: green, bold, with a darker lip like a real key.
    fn primary_button(&self, l: &Layout, label: &str, x: f32, y: f32, w: f32, h: f32) -> bool {
        let r = l.rect(x, y, w, h);
        let hover = r.contains(mouse_position().into()) && self.pending_promotion.is_none();
        let pressed = hover && is_mouse_button_down(MouseButton::Left);
        let t = self.hover_amount(x, y, hover);
        let lip = l.len(if pressed { 1.0 } else { 4.0 });
        let top = Rect { y: r.y + l.len(4.0) - lip, h: r.h - l.len(4.0), ..r };
        rounded_rect(Rect { y: r.y + l.len(4.0), h: r.h - l.len(4.0), ..r }, l.len(9.0), ACCENT_SHADE);
        rounded_rect(top, l.len(9.0), mix(ACCENT, ACCENT_HOVER, t));
        self.button_label(l, top, label, 19.0, WHITE, true, false);
        hover && is_mouse_button_pressed(MouseButton::Left)
    }

    /// A quiet text button for small utilities (copy, back...): no fill until hovered.
    fn quiet_button(&self, l: &Layout, label: &str, x: f32, y: f32, w: f32, h: f32) -> bool {
        let r = l.rect(x, y, w, h);
        let hover = r.contains(mouse_position().into()) && self.pending_promotion.is_none();
        let pressed = hover && is_mouse_button_down(MouseButton::Left);
        let t = self.hover_amount(x, y, hover);
        if t > 0.01 {
            rounded_rect(r, l.len(8.0), Color::new(1.0, 1.0, 1.0, 0.07 * t));
        }
        self.button_label(l, r, label, 16.0, mix(TEXT_DIM, TEXT, t), false, pressed);
        hover && is_mouse_button_pressed(MouseButton::Left)
    }

    /// `text` shortened with "..." to fit `width` design units.
    fn fit(&self, l: &Layout, text: &str, size: f32, width: f32) -> String {
        if self.text_width(l, text, size) <= l.len(width) {
            return text.to_string();
        }
        let mut chars: Vec<char> = text.chars().collect();
        while !chars.is_empty() {
            chars.pop();
            let candidate: String = chars.iter().collect::<String>().trim_end().to_string() + "...";
            if self.text_width(l, &candidate, size) <= l.len(width) {
                return candidate;
            }
        }
        String::new()
    }

    /// A bold title at `size`, made smaller (down to `min`) so the whole of it fits `width`;
    /// only a title too long even at `min` is shortened with "...".
    fn title_fit(&self, l: &Layout, text: &str, x: f32, y: f32, size: f32, min: f32, width: f32) {
        let font = self.fonts.bold.as_ref().or(self.fonts.ui.as_ref());
        let full = measure_text(text, font, l.len(size).round() as u16, 1.0).width;
        let size = if full <= l.len(width) { size } else { (size * l.len(width) / full).floor().max(min) };
        let text = if size > min { text.to_string() } else { self.fit(l, text, size * 1.06, width) };
        self.text_bold(l, &text, x, y, size, TEXT);
    }

    /// Text in the bold face (titles).
    fn text_bold(&self, l: &Layout, text: &str, x: f32, y: f32, size: f32, color: Color) {
        draw_text_ex(
            text,
            l.x(x),
            l.y(y),
            TextParams { font: self.fonts.bold.as_ref().or(self.fonts.ui.as_ref()), font_size: l.len(size).round() as u16, color, ..Default::default() },
        );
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
        rounded_rect(frame, l.len(6.0), FRAME);
        let bar = l.rect(BAR_X, BOARD_Y, BAR_W, 8.0 * SQUARE);
        let black_fill = rgb(64, 61, 57);
        let white_fill = rgb(246, 243, 238);
        draw_rectangle(bar.x, bar.y, bar.w, bar.h, black_fill);
        // White's share grows from White's side of the board (bottom unless flipped).
        let white_h = bar.h * self.bar_shown.clamp(0.0, 1.0);
        let white_y = if self.flipped { bar.y } else { bar.y + bar.h - white_h };
        draw_rectangle(bar.x, white_y, bar.w, white_h, white_fill);
        // Midline marks equality.
        let mid = bar.y + bar.h / 2.0;
        draw_line(bar.x, mid, bar.x + bar.w, mid, l.len(2.0), Color { a: 0.8, ..ERROR });

        if let Some((label, white_side)) = self.bar_label() {
            let size = 13.0;
            let fs = l.len(size).round() as u16;
            let d = measure_text(&label, self.fonts.ui.as_ref(), fs, 1.0);
            let x = bar.center().x - d.width / 2.0;
            let at_bottom = white_side != self.flipped;
            let y = if at_bottom { bar.y + bar.h - l.len(7.0) } else { bar.y + l.len(7.0) + d.offset_y };
            let color = if white_side { rgb(52, 49, 45) } else { rgb(232, 228, 222) };
            draw_text_ex(&label, x, y, TextParams { font: self.fonts.ui.as_ref(), font_size: fs, color, ..Default::default() });
        }
    }

    /// Engine summary for the side panel: (evaluation line, engine line).
    fn eval_lines(&self) -> (String, String) {
        let name = self.analyzer.engine_name();
        let switch = if self.analyzer.can_switch() { "   (E to switch)" } else { "" };
        if let Some(o) = self.shown_outcome() {
            return (format!("Result {}", o.result()), format!("{name}{switch}"));
        }
        match self.analyzer.latest().filter(|a| a.position == self.shown_position()) {
            None => ("Evaluating...".into(), format!("{name}{switch}")),
            Some(a) => (format!("Eval {}", a.score.label()), format!("{name}  \u{00B7}  depth {}{switch}", a.depth)),
        }
    }

    /// The best-moves bubble: the engine's top lines for the shown position, each an eval chip
    /// and the line in SAN. Hovering a line shows its first move as an arrow on the board;
    /// clicking it plays that move when it is your turn on the live board.
    fn draw_engine_lines(&mut self, l: &Layout, x: f32, top: f32, w: f32, h: f32) {
        let bubble = l.rect(x - 8.0, top, w + 16.0, h);
        rounded_rect(bubble, l.len(8.0), SURFACE);
        self.text(l, "Best moves", x, top + 19.0, 14.0, TEXT_DIM);
        let rule = l.rect(x, top + BUBBLE_HEAD - 1.0, w, 1.0);
        draw_rectangle(rule.x, rule.y, rule.w, rule.h, Color::new(1.0, 1.0, 1.0, 0.06));

        let pos = self.shown_position();
        let analysis = self.analyzer.latest().filter(|a| a.position == pos);
        if let Some(a) = &analysis {
            let depth = format!("depth {}", a.depth);
            let dw = self.text_width(l, &depth, 13.0) / l.s;
            self.text(l, &depth, x + w - dw, top + 19.0, 13.0, TEXT_DIM);
        }
        let body_top = top + BUBBLE_HEAD;
        let empty = |app: &Self, msg: &str| app.text(l, msg, x, body_top + 22.0, 16.0, TEXT_DIM);
        if self.shown_outcome().is_some() {
            empty(self, "Game over");
            return;
        }
        let Some(a) = analysis else {
            empty(self, "Evaluating...");
            return;
        };
        let lines: Vec<engine::PvLine> = a.distinct_lines().into_iter().cloned().collect();
        if lines.is_empty() {
            empty(self, "Evaluating...");
            return;
        }

        let can_play = self.is_live() && self.human_to_move() && !self.game.is_over();
        let row_h = ((h - BUBBLE_HEAD - 6.0) / engine::ANALYSIS_LINES as f32).min(34.0);
        let mouse = mouse_position();
        let mut play = None;
        for (i, line) in lines.iter().enumerate() {
            let y = body_top + i as f32 * row_h;
            let row = l.rect(x - 8.0, y, w + 16.0, row_h);
            let hover = row.contains(mouse.into()) && self.pending_promotion.is_none() && !self.dragging;
            let amount = self.hover_amount(x - 8.0, y, hover);
            if amount > 0.01 {
                draw_rectangle(row.x, row.y, row.w, row.h, Color::new(1.0, 1.0, 1.0, 0.06 * amount));
            }
            if hover {
                self.engine_hover = Some((pos, line.moves[0]));
                if can_play && self.clicked(row) {
                    play = Some(line.moves[0]);
                }
            }

            // Eval chip: light when White is better, dark when Black is.
            let (chip_w, chip_h) = (54.0, 22.0);
            let chip = l.rect(x, y + (row_h - chip_h) / 2.0, chip_w, chip_h);
            let white = line.score.white_is_better();
            rounded_rect(chip, l.len(5.0), if white { rgb(238, 235, 230) } else { rgb(28, 26, 24) });
            let label = line.score.label();
            let lw = self.text_width(l, &label, 13.0) / l.s;
            let base = y + row_h / 2.0 + 5.0;
            self.text_bold(l, &label, x + (chip_w - lw) / 2.0, base, 13.0, if white { rgb(40, 38, 35) } else { TEXT });

            // The line: its first move in bold, the continuation dimmer, cut to fit.
            let tokens = pv_tokens(&pos, &line.moves);
            let tx = x + chip_w + 10.0;
            let room = w - chip_w - 10.0;
            let first = &tokens[0];
            self.text_bold(l, first, tx, base + 1.0, 15.0, TEXT);
            let fw = self.text_width(l, first, 15.0) / l.s + 6.0;
            if tokens.len() > 1 && room - fw > 20.0 {
                let rest = self.fit(l, &tokens[1..].join(" "), 15.0, room - fw);
                self.text(l, &rest, tx + fw, base + 1.0, 15.0, TEXT_DIM);
            }
        }
        if let Some(m) = play {
            self.selected = None;
            self.play_user_move(m);
        }
    }

    fn draw_panel(&mut self, l: &Layout) {
        let p = l.rect(PANEL_X, BOARD_Y - 6.0, PANEL_W, 8.0 * SQUARE + 12.0);
        rounded_rect(p, l.len(12.0), PANEL_BG);
        self.engine_hover = None;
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
            self.text_bold(l, &status, x + 26.0, 89.0, if self.is_live() { 23.0 } else { 21.0 }, status_color);
        } else {
            self.text_bold(l, &status, x, 89.0, 21.0, status_color);
        }

        // Engine evaluation, plus who is playing in bot games.
        let shown_index = self.bot_match.as_ref().map(|m| self.view_game.unwrap_or(m.finished.len()));
        let (line1, line2) = if let (Some(m), Some(i)) = (&self.bot_match, shown_index) {
            (self.eval_lines().0, format!("Game {}/{}  \u{00B7}  {}", i + 1, m.games_total, m.score_line()))
        } else if let Some(d) = self.bot_game.as_ref().and_then(|b| b.drill.as_ref()) {
            let goal = match self.game.outcome() {
                Some(o) if d.reached(o) => "Goal reached".to_string(),
                Some(_) => "Goal missed".to_string(),
                None => format!("Goal: {} as {}", d.goal.task(), d.human.name()),
            };
            (format!("Practice: {}", d.name), goal)
        } else if let Some((bg, book)) = self.bot_game.as_ref().and_then(|b| b.book.as_ref().map(|k| (b, k))) {
            let players = format!("You ({}) vs bot {}", bg.human.name(), bg.level.label());
            let state = if book.on_book {
                format!("Following: {}", book.line_name())
            } else if self.eval_hidden() {
                "Off the line  \u{00B7}  eval hidden until the end".to_string()
            } else {
                self.eval_lines().0
            };
            (players, state)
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
        // The opening being played, chess.com style. A long name takes a second line, and the
        // move list moves down to make room (`below`).
        let mut below = 0.0;
        match self.opening_label() {
            Some((eco, name)) => {
                self.text_bold(l, &eco, x, 174.0, 14.0, ACCENT);
                let ew = self.text_width(l, &eco, 14.0) / l.s + 8.0;
                let end = self.paragraph(l, &name, x + ew, 174.0, inner_w - ew, 14.0, TEXT, 2);
                if end > 174.0 + 14.0 * 1.38 * 1.5 {
                    below = 14.0 * 1.38;
                }
            }
            None if self.shown_ply() == 0 && *self.shown_game().start_position() == Position::default() => {
                self.text(l, "Starting position", x, 174.0, 14.0, TEXT_DIM);
            }
            None => {}
        }
        // Two bubbles of equal height share the space down to the buttons: the engine's best
        // moves on top, the game's moves below. While the eval is hidden the moves fill it all.
        let area_top = 186.0 + below;
        let area_bottom = 462.0;
        let gap = 10.0;
        let moves_top = if self.eval_hidden() {
            area_top
        } else {
            let h = (area_bottom - area_top - gap) / 2.0;
            self.draw_engine_lines(l, x, area_top, inner_w, h);
            area_top + h + gap
        };
        let bubble = l.rect(x - 8.0, moves_top, inner_w + 16.0, area_bottom - moves_top);
        rounded_rect(bubble, l.len(8.0), SURFACE);
        self.text(l, &self.fit(l, &header, 14.0, inner_w - 112.0), x, moves_top + 19.0, 14.0, TEXT_DIM);
        if !self.is_live() && self.choice_button(l, "Back to live", x + inner_w - 100.0, moves_top + 4.0, 100.0, 22.0, true) {
            self.go_live();
        }

        // Move list. Each cell is the index of a move; click one to view the position after it.
        let list_top = moves_top + BUBBLE_HEAD;
        let list_h = area_bottom - list_top - 6.0;
        let row_h = 26.0;
        let list = l.rect(x - 8.0, list_top, inner_w + 16.0, list_h);
        let rule = l.rect(x, list_top - 1.0, inner_w, 1.0);
        draw_rectangle(rule.x, rule.y, rule.w, rule.h, Color::new(1.0, 1.0, 1.0, 0.06));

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

        let content = rows.len() as f32 * row_h;
        let view = (x - 8.0, list_top, inner_w + 16.0, list_h);
        // Scroll to the shown move whenever it (or the game) changes.
        let key = (self.view_game, ply, total);
        if self.history_key != Some(key) {
            self.history_key = Some(key);
            match ply.checked_sub(1).map(row_of) {
                _ if self.is_live() => self.history_scroll.target = content,
                None => self.history_scroll.target = 0.0,
                Some(row) => self.history_scroll.reveal(row as f32 * row_h, (row + 1) as f32 * row_h, list_h),
            }
        }
        let on_bar = self.history_scroll.update(l, view, content);
        let offset = self.history_scroll.pos;
        let over_list = list.contains(mouse_position().into()) && !on_bar;

        let current = ply.checked_sub(1);
        let mut clicked_move = None;
        let first = (offset / row_h).floor() as usize;
        let count = (list_h / row_h).ceil() as usize + 1;
        clip_to(Some(list));
        for (i, (n, w, b)) in rows.iter().enumerate().skip(first).take(count) {
            let y = list_top + i as f32 * row_h - offset;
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
                    draw_rectangle(cell.x, cell.y + l.len(2.0), cell.w, cell.h - l.len(4.0), Color { a: 0.2, ..ACCENT });
                } else if over_list && cell.contains(mouse_position().into()) {
                    draw_rectangle(cell.x, cell.y + l.len(2.0), cell.w, cell.h - l.len(4.0), Color::new(1.0, 1.0, 1.0, 0.06));
                }
                self.text(l, &sans[k], cx + 8.0, base, 18.0, if Some(k) == current { ACCENT } else { TEXT });
                if over_list && self.clicked(cell) {
                    clicked_move = Some(k);
                }
            }
        }
        clip_to(None);
        if let Some(k) = clicked_move {
            self.view_at(k + 1);
        }
        if rows.is_empty() {
            self.text(l, "No moves yet", x, list_top + 22.0, 16.0, TEXT_DIM);
        }
        self.history_scroll.draw_bar(l, view, content);

        // Buttons. The top row depends on the mode; under it the quiet utilities; at the bottom
        // the main way on (green).
        let bw = (inner_w - 12.0) / 2.0;
        let bh = 42.0;
        let by = 474.0;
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
            let (drill, book) = self.bot_game.as_ref().map(|b| (b.drill.clone(), b.book.clone())).unwrap_or_default();
            if let Some(d) = drill {
                if self.primary_button(l, "Try again", x, by, bw, bh) {
                    self.begin_drill(d);
                }
                if self.button(l, "Next endgame", x2, by, bw, bh) {
                    self.start_practice();
                }
            } else if let Some(book) = book {
                if self.primary_button(l, "Play again", x, by, bw, bh) {
                    self.start_line_game(book.opening.clone(), book.choice);
                }
                if self.button(l, "Other lines", x2, by, bw, bh) {
                    self.open_lesson_page(&book.opening.name);
                }
            } else {
                if self.primary_button(l, "Rematch", x, by, bw, bh) {
                    self.start_bot_game();
                }
                if self.button(l, "New bot game", x2, by, bw, bh) {
                    self.open_bot_setup_fresh();
                }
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
        let qh = 34.0;
        let qy = by + bh + 8.0;
        if self.quiet_button(l, "Copy FEN", x, qy, bw, qh) {
            clipboard_set(&self.shown_position().to_fen());
            self.notify("FEN copied to clipboard", false);
        }
        if self.quiet_button(l, "Copy PGN", x2, qy, bw, qh) {
            clipboard_set(&self.shown_game().to_pgn());
            self.notify("PGN copied to clipboard", false);
        }
        if in_bot_game || match_over.is_some() {
            if self.quiet_button(l, "Flip board (F)", x, qy + qh, bw, qh) {
                self.flipped = !self.flipped;
            }
        } else if self.quiet_button(l, "Paste game", x, qy + qh, bw, qh) {
            self.paste();
        }
        if self.quiet_button(l, "Settings", x2, qy + qh, bw, qh) {
            self.show_settings = true;
        }
        let my = 638.0;
        let mh = 48.0;
        match match_over {
            Some(false) => {
                if self.button(l, "Stop match", x, my, inner_w, mh) {
                    self.leave_match();
                    self.notify("Match stopped - the position stays on the board", false);
                }
            }
            Some(true) => {
                if self.primary_button(l, "New match", x, my, bw, mh) {
                    self.open_bot_setup_fresh();
                }
                if self.button(l, "Leave match", x2, my, bw, mh) {
                    self.leave_match();
                }
            }
            None if in_bot_game => {
                let practice = self.bot_game.as_ref().is_some_and(|b| b.drill.is_some());
                if self.button(l, if practice { "Leave practice" } else { "Leave game" }, x, my, inner_w, mh) {
                    self.leave_bot_game();
                    self.notify("Left the game - the position stays on the board", false);
                }
            }
            None => {
                if self.primary_button(l, "Play vs bot", x, my, bw, mh) {
                    self.open_bot_setup_fresh();
                }
                if self.primary_button(l, "Lessons", x2, my, bw, mh) {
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
            rounded_rect(row, l.len(6.0), Color::new(1.0, 1.0, 1.0, 0.04));
        }
        self.text(l, label, x, y + 21.0, 16.0, if enabled { TEXT } else { TEXT_DIM });
        // Pill switch on the right.
        let sw = l.rect(x + w - 40.0, y + 5.0, 40.0, 20.0);
        // The knob slides; the track fades to green.
        let t = self.hover_amount(x + 1000.0, y, on && enabled);
        let track = mix(TRACK, ACCENT, t);
        let rad = sw.h / 2.0;
        rounded_rect(sw, rad, track);
        let knob_x = sw.x + rad + (sw.w - 2.0 * rad) * t;
        draw_circle(knob_x, sw.y + rad + l.len(1.0), rad - l.len(2.5), Color { a: 0.25, ..BLACK });
        draw_circle(knob_x, sw.y + rad, rad - l.len(3.0), WHITE);
        enabled && self.clicked(row)
    }

    fn draw_settings(&mut self, l: &Layout) {
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;
        let mouse: Vec2 = mouse_position().into();
        let mut changed = false;

        self.text_bold(l, "Settings", x, 89.0, 24.0, TEXT);
        if self.primary_button(l, "Done", x + inner_w - 84.0, 64.0, 84.0, 38.0) {
            self.show_settings = false;
        }

        // Piece sets: cards with a preview, 4 per row.
        self.text(l, "Pieces", x, 128.0, 15.0, TEXT_DIM);
        let gap = 8.0;
        let per_row = 4;
        let card_w = (inner_w - (per_row - 1) as f32 * gap) / per_row as f32;
        let card_h = 66.0;
        for (i, set) in PIECE_SETS.iter().enumerate() {
            let cx = x + (i % per_row) as f32 * (card_w + gap);
            let cy = 138.0 + (i / per_row) as f32 * (card_h + gap);
            let r = l.rect(cx, cy, card_w, card_h);
            let selected = self.settings.piece_set == i;
            let hover = r.contains(mouse);
            let theme = self.settings.theme();
            let t = self.hover_amount(cx, cy, hover);
            rounded_rect(r, l.len(8.0), if selected { mix(BUTTON, ACCENT, 0.18) } else { mix(BUTTON, BUTTON_HOVER, t) });
            // Two preview squares in the current board colors.
            let sq_size = l.len(29.0);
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
                rounded_outline(r, l.len(8.0), l.len(2.0), ACCENT);
            }
            if self.clicked(r) && !selected {
                self.settings.piece_set = i;
                changed = true;
            }
        }

        // Board colors: swatches with a 2x2 checker.
        let board_y = 138.0 + PIECE_SETS.len().div_ceil(per_row) as f32 * (card_h + gap) + 14.0;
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
        let mut y = board_y + 10.0 + sw + 44.0;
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

        // Sound: the volume beside the heading, off / on, then the sounds folder.
        y += 58.0;
        self.text(l, "Sound", x, y, 15.0, TEXT_DIM);
        if self.settings.sound {
            let before = self.settings.sound_volume;
            let after = self.volume_slider(l, x + 110.0, y - 8.0, inner_w - 110.0, before);
            if after != before {
                self.settings.sound_volume = after;
            }
            if self.slider_drag == Some(9) && is_mouse_button_released(MouseButton::Left) {
                self.cue(Cue::Move);
                changed = true;
            }
        }
        let cw = (inner_w - gap) / 2.0;
        for (k, (on, name)) in [(false, "Off"), (true, "On")].into_iter().enumerate() {
            if self.choice_button(l, name, x + k as f32 * (cw + gap), y + 10.0, cw, 32.0, self.settings.sound == on) && self.settings.sound != on {
                self.settings.sound = on;
                changed = true;
                if on {
                    self.preview_sound();
                }
            }
        }
        // The sounds folder: your files play, Felt fills in for the rest.
        let count = self.sounds.as_ref().map_or(0, |b| b.custom_count());
        let row = y + 50.0;
        let fw = 128.0;
        let what = match count {
            0 => "Felt (built in)".to_string(),
            n => format!("Your sounds ({n})"),
        };
        let what = self.fit(l, &what, 14.0, inner_w - fw - gap);
        self.text(l, &what, x, row + 21.0, 14.0, TEXT_DIM);
        if self.quiet_button(l, "Open folder", x + inner_w - fw, row, fw, 32.0) {
            self.open_sounds_folder();
        }
        if changed {
            self.save_settings();
        }
        self.draw_message(l, x);
    }

    // ------------------------------------------------------------ bot setup

    /// A button that can be shown as selected (green outline and tint).
    fn choice_button(&self, l: &Layout, label: &str, x: f32, y: f32, w: f32, h: f32, selected: bool) -> bool {
        let r = l.rect(x, y, w, h);
        let hover = r.contains(mouse_position().into()) && self.pending_promotion.is_none();
        let pressed = hover && is_mouse_button_down(MouseButton::Left);
        let t = self.hover_amount(x, y, hover);
        let base = if selected { mix(BUTTON, ACCENT, 0.22) } else { mix(BUTTON, BUTTON_HOVER, t) };
        rounded_rect(r, l.len(8.0), if pressed { mix(base, BG, 0.3) } else { base });
        if selected {
            rounded_outline(r, l.len(8.0), l.len(2.0), ACCENT);
        }
        self.button_label(l, r, label, 16.0, if selected { WHITE } else { TEXT }, selected, pressed);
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
        draw_rectangle(track.x, track.y, track.w, track.h, TRACK);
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

    /// A plain 0..1 slider (the sound volume).
    fn volume_slider(&mut self, l: &Layout, x: f32, y: f32, w: f32, value: f32) -> f32 {
        let knob_r = 8.0;
        let track = l.rect(x + knob_r, y, w - 2.0 * knob_r, 5.0);
        let knob_x = track.x + track.w * value;
        let cy = track.center().y;
        rounded_rect(track, track.h / 2.0, TRACK);
        rounded_rect(Rect { w: knob_x - track.x, ..track }, track.h / 2.0, ACCENT);
        draw_circle(knob_x, cy + l.len(1.0), l.len(knob_r), Color { a: 0.3, ..BLACK });
        draw_circle(knob_x, cy, l.len(knob_r), WHITE);
        if self.clicked(l.rect(x, y - 12.0, w, 30.0)) {
            self.slider_drag = Some(9);
        }
        if self.slider_drag != Some(9) {
            return value;
        }
        if !is_mouse_button_down(MouseButton::Left) {
            // Released this frame: the caller still sees Some(9) once, then it clears.
            if !is_mouse_button_released(MouseButton::Left) {
                self.slider_drag = None;
            }
        }
        (((mouse_position().0 - track.x) / track.w).clamp(0.0, 1.0) * 20.0).round() / 20.0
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

        // Playing a lesson line: the line is fixed, only the strength is chosen.
        if let Some((opening, choice)) = self.play_setup.clone() {
            self.text_bold(l, "Play the line", x, 89.0, 24.0, TEXT);
            if self.quiet_button(l, "Cancel", x + inner_w - 80.0, 66.0, 80.0, 32.0) {
                self.show_bot_setup = false;
                self.play_setup = None;
                self.save_settings();
                return;
            }
            let line = match choice {
                Some(i) => opening.lines[i].name.clone(),
                None => "A random line each game".to_string(),
            };
            let name = self.fit(l, &opening.name, 17.0, inner_w);
            self.text(l, &name, x, 124.0, 17.0, TEXT);
            let line = self.fit(l, &line, 14.0, inner_w);
            self.text(l, &line, x, 146.0, 14.0, ACCENT);
            self.draw_play_setup(l, x, inner_w, Some(opening.side));
            if self.primary_button(l, "Start game  (Enter)", x, 632.0, inner_w, 48.0) {
                self.start_line_game(opening, choice);
                return;
            }
            self.draw_message(l, x);
            return;
        }

        self.text_bold(l, if match_mode { "Bot match" } else { "Play vs bot" }, x, 89.0, 24.0, TEXT);
        if self.quiet_button(l, "Cancel", x + inner_w - 80.0, 66.0, 80.0, 32.0) {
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
            if self.primary_button(l, "Start match  (Enter)", x, 632.0, inner_w, 48.0) {
                self.start_match();
                return;
            }
        } else {
            self.draw_play_setup(l, x, inner_w, None);
            if self.primary_button(l, "Start game  (Enter)", x, 632.0, inner_w, 48.0) {
                self.start_bot_game();
                return;
            }
        }
        self.draw_message(l, x);
    }

    /// Setup for a game against the bot. `fixed_side`: the player's side is already decided
    /// (playing a lesson line).
    fn draw_play_setup(&mut self, l: &Layout, x: f32, inner_w: f32, fixed_side: Option<Side>) {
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
        if let Some(side) = fixed_side {
            let note = format!("{}, as in the lesson. The bot plays the line's moves until it ends or you leave it.", side.name());
            self.paragraph(l, &note, x, 432.0, inner_w, 15.0, TEXT, 2);
        } else {
            let sw = (inner_w - 2.0 * gap) / 3.0;
            for (i, choice) in SideChoice::ALL.into_iter().enumerate() {
                let sx = x + i as f32 * (sw + gap);
                if self.choice_button(l, choice.label(), sx, 416.0, sw, 40.0, self.settings.bot_side == choice) {
                    self.settings.bot_side = choice;
                }
            }
        }

        // Options.
        if self.toggle_row(l, "Show eval during the game", self.settings.bot_show_eval, true, x, 474.0, inner_w) {
            self.settings.bot_show_eval = !self.settings.bot_show_eval;
        }
        let eval_note = if self.settings.bot_show_eval {
            "Eval bar and best moves stay visible"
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

    /// A lesson's page in the Lessons list: what it teaches, its lines, and Learn / Practice /
    /// Play. Learn always covers every line; Practice and Play use the line picked here.
    fn draw_lesson_page(&mut self, l: &Layout, index: usize) {
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;
        let Some(o) = self.library_opening(index) else {
            self.lesson_page = None;
            return;
        };
        if self.quiet_button(l, "\u{2039}  All lessons", x - 8.0, 64.0, 132.0, 34.0) {
            self.lesson_page = None;
            return;
        }

        // What it is.
        self.title_fit(l, &o.name, x, 136.0, 26.0, 18.0, inner_w);
        let mut y = 136.0 + 26.0 * 1.38;
        let choices = o.line_choices();
        let lines = if choices.len() == 1 { "1 line".to_string() } else { format!("{} lines", choices.len()) };
        let facts = format!("{}  \u{00B7}  Play as {}  \u{00B7}  {lines}", o.category.title().trim_end_matches('s'), o.side.name());
        self.text(l, &facts, x, y + 2.0, 14.0, ACCENT);
        y += 26.0;
        if !o.intro.is_empty() {
            y = self.paragraph(l, &o.intro, x, y, inner_w, 15.0, TEXT_DIM, 4) + 6.0;
        }

        // The line picker (only when there is a choice).
        if self.line_choice.is_some_and(|c| !choices.contains(&c)) {
            self.line_choice = None;
        }
        if choices.len() > 1 {
            self.text(l, "Lines to practice", x, y + 14.0, 15.0, TEXT);
            let top = y + 24.0;
            let rows: Vec<Option<usize>> = std::iter::once(None).chain(choices.iter().map(|&c| Some(c))).collect();
            let row_h = ((556.0 - top) / rows.len() as f32).clamp(24.0, 34.0);
            let mouse: Vec2 = mouse_position().into();
            for (k, &row) in rows.iter().enumerate() {
                let ry = top + k as f32 * row_h;
                if ry + row_h > 570.0 {
                    break;
                }
                let r = l.rect(x - 8.0, ry, inner_w + 16.0, row_h - 2.0);
                let selected = self.line_choice == row;
                let hover = r.contains(mouse);
                if selected {
                    rounded_rect(r, l.len(6.0), Color { a: 0.16, ..ACCENT });
                } else if hover {
                    rounded_rect(r, l.len(6.0), Color::new(1.0, 1.0, 1.0, 0.05));
                }
                // Radio dot.
                let (cx, cy) = (l.x(x + 4.0), r.center().y);
                draw_circle_lines(cx, cy, l.len(7.0), l.len(1.6), if selected { ACCENT } else { TEXT_DIM });
                if selected {
                    draw_circle(cx, cy, l.len(3.8), ACCENT);
                }
                let name = match row {
                    None => "All lines".to_string(),
                    Some(c) => o.lines[c].name.clone(),
                };
                let base = r.center().y / l.s - l.oy / l.s + 5.0;
                let name = self.fit(l, &name, 15.0, inner_w - 24.0);
                self.text(l, &name, x + 20.0, base, 15.0, if selected { TEXT } else { TEXT_DIM });
                if self.clicked(r) {
                    self.line_choice = row;
                }
            }
        }

        // What happens next.
        let note = match (o.category, self.line_choice) {
            (Category::Opening, None) if choices.len() > 1 => "Learn shows every line. Practice goes through them all; in Play the bot picks one.",
            (Category::Opening, _) if choices.len() > 1 => "Learn shows every line. Practice and Play use the line you picked.",
            (_, None) if choices.len() > 1 => "Learn shows every line. Practice goes through them all from memory.",
            (_, _) if choices.len() > 1 => "Learn shows every line. Practice uses the line you picked.",
            (Category::Opening, _) => "Learn it with arrows, practice it from memory, then play it against the bot.",
            _ => "Learn it with arrows, then practice it from memory.",
        };
        self.paragraph(l, note, x, 588.0 - 4.0 - 15.0 * 1.38, inner_w, 13.0, TEXT_DIM, 2);

        let bh = 44.0;
        if self.primary_button(l, "Learn  (Enter)", x, 594.0, inner_w, bh) || is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
            self.start_lesson(index, Plan::Learn);
            return;
        }
        let play = o.category == Category::Opening;
        let bw = if play { (inner_w - 10.0) / 2.0 } else { inner_w };
        if self.button(l, "Practice", x, 646.0, bw, bh) {
            self.start_lesson(index, Plan::Practice(self.line_choice));
            return;
        }
        if play && self.button(l, "Play vs bot", x + bw + 10.0, 646.0, bw, bh) {
            self.open_play_setup(o, self.line_choice);
            return;
        }
        self.draw_message(l, x);
    }

    /// The Lessons list: a tab per category; pick a lesson to open its page.
    fn draw_openings(&mut self, l: &Layout) {
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;
        if let Some(i) = self.lesson_page {
            self.draw_lesson_page(l, i);
            return;
        }

        self.text_bold(l, "Lessons", x, 89.0, 24.0, TEXT);
        if self.quiet_button(l, "Close", x + inner_w - 80.0, 66.0, 80.0, 32.0) {
            self.show_openings = false;
            return;
        }

        // One tab per category.
        let gap = 6.0;
        let tab_w = (inner_w - 2.0 * gap) / 3.0;
        for (k, c) in Category::ALL.into_iter().enumerate() {
            if self.choice_button(l, c.title(), x + k as f32 * (tab_w + gap), 108.0, tab_w, 34.0, self.lessons_tab == c) {
                if self.lessons_tab != c {
                    self.lessons_tab = c;
                    self.openings_scroll = Scroll::default();
                    self.openings_detail = None;
                }
            }
        }
        let tab = self.lessons_tab;

        let list_top = 152.0;
        let list_h = 406.0;
        let row_h = 58.0;
        let list = l.rect(x - 8.0, list_top, inner_w + 16.0, list_h);
        draw_rectangle(list.x, list.y, list.w, list.h, SURFACE);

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
            (Ok(entries), Some(_)) if !entries.iter().any(|e| e.category == tab) => {
                self.text(l, &format!("No {} yet", tab.title().to_lowercase()), x, list_top + 30.0, 18.0, TEXT);
                let text = format!(
                    "Add .opening files with \"category\": \"{}\" to the folder shown below and press Reload. openings/README.md explains the format.",
                    tab.key()
                );
                self.paragraph(l, &text, x, list_top + 58.0, inner_w, 15.0, TEXT_DIM, 8);
            }
            (Ok(entries), Some(_)) => {
                // Rows: `None` is the endgame practice row, `Some(i)` the i-th entry.
                let practice = tab == Category::Endgame
                    && entries.iter().any(|e| e.opening.as_ref().is_ok_and(|o| o.category == Category::Endgame && o.goal.is_some()));
                let shown: Vec<Option<usize>> = practice
                    .then_some(None)
                    .into_iter()
                    .chain((0..entries.len()).filter(|&i| entries[i].category == tab).map(Some))
                    .collect();
                let content = shown.len() as f32 * row_h;
                let view = (x - 8.0, list_top, inner_w + 16.0, list_h);
                let on_bar = self.openings_scroll.update(l, view, content);
                let offset = self.openings_scroll.pos;
                let over_list = list.contains(mouse_position().into()) && !on_bar && self.openings_scroll.grab.is_none();
                let first = (offset / row_h).floor() as usize;
                let count = (list_h / row_h).ceil() as usize + 1;
                clip_to(Some(list));
                for (k, &row_index) in shown.iter().enumerate().skip(first).take(count) {
                    let y = list_top + k as f32 * row_h - offset;
                    let row = l.rect(x - 8.0, y, inner_w + 16.0, row_h);
                    let hover = over_list && row.contains(mouse_position().into());
                    // Keyed by the row, not its position, so the highlight stays put while scrolling.
                    let t = self.hover_amount(x - 8.0, 2000.0 + k as f32, hover);
                    let inset = Rect { x: row.x + l.len(4.0), y: row.y + l.len(3.0), w: row.w - l.len(8.0), h: row.h - l.len(6.0) };
                    if row_index.is_none() {
                        rounded_rect(inset, l.len(8.0), mix(Color { a: 0.14, ..ACCENT }, Color { a: 0.24, ..ACCENT }, t));
                    } else if t > 0.01 {
                        rounded_rect(inset, l.len(8.0), Color::new(1.0, 1.0, 1.0, 0.07 * t));
                    }
                    // A chevron: rows open a page.
                    let chevron_x = l.x(x + inner_w - 6.0) + l.len(3.0) * t;
                    let cy = row.center().y;
                    let arm = l.len(5.0);
                    let ink = mix(TEXT_DIM, TEXT, t);
                    draw_line(chevron_x - arm, cy - arm, chevron_x, cy, l.len(2.0), ink);
                    draw_line(chevron_x - arm, cy + arm, chevron_x, cy, l.len(2.0), ink);
                    let Some(i) = row_index else {
                        self.text_bold(l, "Random endgame practice", x, y + 25.0, 17.0, ACCENT_HOVER);
                        let detail = "Play a random endgame against the engine";
                        self.paragraph(l, detail, x, y + 47.0, inner_w, 14.0, TEXT_DIM, 1);
                        if hover && self.clicked(row) {
                            clicked = Some(None);
                        }
                        continue;
                    };
                    let e = &entries[i];
                    match &e.opening {
                        Ok(o) => {
                            let (title, detail) = (o.name.clone(), {
                                let branches = match o.branch_count() {
                                    0 => "1 line".to_string(),
                                    1 => "1 branch".to_string(),
                                    n => format!("{n} branches"),
                                };
                                format!("Play as {}  \u{00B7}  {branches}", o.side.name())
                            });
                            let title = self.fit(l, &title, 17.0, inner_w - 20.0);
                            self.text_bold(l, &title, x, y + 25.0, 17.0, TEXT);
                            self.paragraph(l, &detail, x, y + 46.0, inner_w - 20.0, 14.0, TEXT_DIM, 1);
                        }
                        Err(err) => {
                            self.paragraph(l, &e.file, x, y + 25.0, inner_w, 18.0, TEXT_DIM, 1);
                            self.paragraph(l, err, x, y + 47.0, inner_w, 14.0, ERROR, 1);
                        }
                    }
                    if hover && self.clicked(row) {
                        clicked = Some(Some(i));
                    }
                }
                clip_to(None);
                self.openings_scroll.draw_bar(l, view, content);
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
        if self.quiet_button(l, "Reload", x, 648.0, inner_w, 36.0) {
            self.reload_openings();
            let n = self.library.as_ref().map_or(0, |v| v.len());
            self.notify(format!("Found {n} lesson file{}", if n == 1 { "" } else { "s" }), false);
        }

        match clicked {
            Some(None) => self.start_practice(),
            Some(Some(i)) => {
                let broken = self.library.as_ref().ok().and_then(|v| v.get(i)).is_some_and(|e| e.opening.is_err());
                if broken {
                    self.openings_detail = Some(i);
                } else {
                    self.lesson_page = Some(i);
                    self.line_choice = None;
                }
            }
            None => {}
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
        self.title_fit(l, &o.name, x, 89.0, 24.0, 18.0, inner_w);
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
                Color { a: 0.45, ..ACCENT }
            } else {
                TRACK
            };
            let r = l.rect(x + i as f32 * (seg + gap), 128.0, seg, 6.0);
            rounded_rect(r, r.h / 2.0, color);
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
                // The title pops in: a quick overshoot when the chapter ends.
                let pop = self.lesson_done_at.map_or(1.0, |t| ((get_time() - t) / 0.35).min(1.0) as f32);
                let scale = 1.0 + 0.18 * (1.0 - pop) * (pop * 9.0).sin().abs();
                self.text_bold(l, title, x, top + 6.0, 26.0 * scale, GOOD);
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
                } else if ls.plan == Plan::Learn {
                    primary = Some((if ls.opening.line_choices().len() > 1 { "Practice all lines" } else { "Practice from memory" }, 2));
                } else {
                    primary = Some(("Practice again", 1));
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
            if self.primary_button(l, label, x, 368.0, inner_w, 46.0) {
                match action {
                    0 => self.lesson_continue(),
                    2 => self.lesson_practice_all(),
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
        if self.quiet_button(l, "Copy PGN", x, by + 50.0, bw, 34.0) {
            clipboard_set(&self.shown_game().to_pgn());
            self.notify("PGN copied to clipboard", false);
        }
        if self.quiet_button(l, "Settings", x2, by + 50.0, bw, 34.0) {
            self.show_settings = true;
        }
        if self.button(l, "Learn \u{00B7} Practice \u{00B7} Play", x, by + 104.0, inner_w, bh) {
            let name = self.lesson.as_ref().map(|ls| ls.opening.name.clone()).unwrap_or_default();
            self.open_lesson_page(&name);
        }
        if self.quiet_button(l, "Leave lesson", x, by + 160.0, inner_w, 36.0) {
            self.leave_lesson();
            self.notify("Left the lesson - the position stays on the board", false);
        }
        self.draw_message(l, x);
    }

    /// The transient message: a pill under the side panel that slides up and fades.
    fn draw_message(&self, l: &Layout, _x: f32) {
        let Some(m) = &self.message else { return };
        let age = (get_time() - m.shown_at) as f32;
        if age >= 4.0 {
            return;
        }
        let appear = (age / 0.18).min(1.0);
        let alpha = appear.min(1.0 - ((age - 3.4).max(0.0) / 0.6));
        let size = 15.0;
        let text = self.fit(l, &m.text, size, PANEL_W - 58.0);
        let tw = self.text_width(l, &text, size) / l.s;
        let w = tw + 44.0;
        let x = PANEL_X + (PANEL_W - w) / 2.0;
        let y = BOARD_Y + 8.0 * SQUARE + 16.0 + 8.0 * (1.0 - appear);
        let pill = l.rect(x, y, w, 32.0);
        rounded_rect(Rect { y: pill.y + l.len(2.0), ..pill }, pill.h / 2.0, Color::new(0.0, 0.0, 0.0, 0.3 * alpha));
        rounded_rect(pill, pill.h / 2.0, Color { a: alpha, ..BUTTON });
        let dot = if m.is_error { ERROR } else { ACCENT };
        draw_circle(l.x(x + 16.0), pill.center().y, l.len(4.5), Color { a: alpha, ..dot });
        self.text(l, &text, x + 28.0, y + 21.0, size, Color { a: alpha, ..TEXT });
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
        bold: load_font(&[
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/Library/Fonts/Arial Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "C:\\Windows\\Fonts\\arialbd.ttf",
        ]),
    };
    // Debug aid: CHESS_SETTINGS="pieces=merida;board=blue" overrides settings without saving them.
    let (settings, persist) = match std::env::var("CHESS_SETTINGS") {
        Ok(s) => (Settings::parse(&s.replace(';', "\n")), false),
        Err(_) => (Settings::load(), true),
    };
    let mut app = App::new(fonts, PieceArt::new(glyph_font), settings, persist);
    app.sounds = Some(SoundBank::load().await);
    // Debug aid: CHESS_SOUND_DUMP=<folder> writes every sound as a WAV file and exits.
    if let Ok(dir) = std::env::var("CHESS_SOUND_DUMP") {
        match sound::dump(std::path::Path::new(&dir)) {
            Ok(()) => println!("Wrote sounds to {dir}"),
            Err(e) => eprintln!("Could not write sounds: {e}"),
        }
        return;
    }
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
    // Debug aids for lessons: CHESS_SHOW_OPENINGS=1 opens the Lessons list, and
    // CHESS_LESSONS_TAB=opening|trap|endgame picks its tab. CHESS_LESSON=<file
    // or name> starts a lesson; CHESS_LESSON_CHAPTER=n skips to chapter n (from 0) and starts it;
    // CHESS_LESSON_MOVES=n then plays the line's next n moves; CHESS_LESSON_TRY=<move> tries a move.
    if std::env::var("CHESS_SHOW_OPENINGS").is_ok() {
        app.open_openings();
    }
    if let Some(tab) = std::env::var("CHESS_LESSONS_TAB").ok().and_then(|t| Category::from_key(&t)) {
        app.lessons_tab = tab;
    }
    // CHESS_LESSONS_SCROLL=<design units> scrolls the Lessons list that far (as if by the wheel).
    if let Some(px) = std::env::var("CHESS_LESSONS_SCROLL").ok().and_then(|v| v.parse::<f32>().ok()) {
        app.openings_scroll.target = px;
    }
    // CHESS_PLAY_LINE=<lesson file, stem or name>[:<line index>] opens "play the line" for it;
    // CHESS_PLAY_START=1 also starts the game. CHESS_SCREENSHOT_AFTER lets the bot play.
    if let Ok(want) = std::env::var("CHESS_PLAY_LINE") {
        app.reload_openings();
        let (want, line) = match want.rsplit_once(':') {
            Some((w, n)) if n.parse::<usize>().is_ok() => (w.to_string(), n.parse().ok()),
            _ => (want.clone(), None),
        };
        let found = app.library.as_ref().ok().and_then(|entries| {
            entries.iter().find_map(|e| {
                let o = e.opening.as_ref().ok()?;
                (e.file == want || e.file.trim_end_matches(".opening") == want || o.name == want).then(|| o.clone())
            })
        });
        match found {
            Some(o) if std::env::var("CHESS_PLAY_START").is_ok() => app.start_line_game(o, line),
            Some(o) => app.open_play_setup(o, line),
            None => app.notify(format!("No lesson called {want}"), true),
        }
    }
    // CHESS_PRACTICE=1 starts endgame practice on a random endgame; CHESS_PRACTICE=<file, stem
    // or name> on that one, untransformed.
    if let Ok(want) = std::env::var("CHESS_PRACTICE") {
        app.reload_openings();
        let chosen = app.library.as_ref().ok().and_then(|entries| {
            entries.iter().find_map(|e| {
                let o = e.opening.as_ref().ok()?;
                let hit = e.file == want || e.file.trim_end_matches(".opening") == want || o.name == want;
                if !hit {
                    return None;
                }
                Some(Drill { name: o.name.clone(), goal: o.goal?, start: o.start, human: o.side })
            })
        });
        match chosen {
            Some(d) => app.begin_drill(d),
            None => app.start_practice(),
        }
    }
    if let Ok(want) = std::env::var("CHESS_LESSON") {
        app.reload_openings();
        let index = app.library.as_ref().ok().and_then(|entries| {
            entries.iter().position(|e| {
                e.file == want || e.file.trim_end_matches(".opening") == want || e.opening.as_ref().is_ok_and(|o| o.name == want)
            })
        });
        // CHESS_LESSON_PLAN=learn (default), practice or practice:<line index>.
        let plan = match std::env::var("CHESS_LESSON_PLAN").ok().as_deref() {
            Some("practice") => Plan::Practice(None),
            Some(p) if p.starts_with("practice:") => Plan::Practice(p[9..].parse().ok()),
            _ => Plan::Learn,
        };
        match index {
            Some(i) if std::env::var("CHESS_LESSON_PAGE").is_ok() => {
                app.open_openings();
                app.lesson_page = Some(i);
                app.line_choice = std::env::var("CHESS_LESSON_LINE").ok().and_then(|v| v.parse().ok());
            }
            Some(i) => app.start_lesson(i, plan),
            None => app.notify(format!("No lesson called {want}"), true),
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
        // Let the feedback layer see the position first, so the tried move gets its sound,
        // slide and (at the end of a lesson) celebration.
        app.update_feedback();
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
    // Debug aid: CHESS_DRAW=e2e4,d5:green,g1f3:blue draws arrows (two squares) and highlights
    // (one square) as if right-clicked, with an optional colour.
    if let Ok(spec) = std::env::var("CHESS_DRAW") {
        let shown = app.shown_position();
        for item in spec.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            let (squares, ink) = item.split_once(':').unwrap_or((item, ""));
            let Some(ink) = Ink::parse(ink) else { continue };
            let d = app.drawing.on(shown);
            match (squares.get(..2).and_then(position::parse_square), squares.get(2..).filter(|t| !t.is_empty())) {
                (Some(s), None) => d.toggle_square(s, ink),
                (Some(a), Some(t)) => {
                    if let Some(b) = position::parse_square(t) {
                        d.toggle_arrow(a, b, ink);
                    }
                }
                _ => {}
            }
        }
    }

    let mut frame = 0;
    let mut settings_were_open = false;
    loop {
        clear_background(BG);
        let l = Layout::current();
        app.handle_shortcuts();
        app.handle_board_input(&l);
        app.update_bot();
        app.update_match();
        app.update_lesson();
        app.update_analysis();
        app.update_feedback();
        // Your sound files are read again when Settings opens, and on the first click after
        // "Open folder" (you have been away adding files).
        let settings_opened = app.show_settings && !settings_were_open;
        settings_were_open = app.show_settings;
        let back_from_folder = app.reload_sounds && is_mouse_button_pressed(MouseButton::Left);
        if settings_opened || back_from_folder {
            app.reload_sounds = false;
            if let Some(bank) = app.sounds.as_mut() {
                bank.reload_custom().await;
            }
        }
        app.draw_eval_bar(&l);
        app.draw_board(&l);
        app.draw_panel(&l);
        app.draw_confetti(&l);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn practice_goals() {
        let drill = |goal, human| Drill { name: "x".into(), goal, start: Position::default(), human };
        let win = drill(Goal::Win, Side::White);
        assert!(win.reached(Outcome::Checkmate { winner: Side::White }));
        assert!(win.reached(Outcome::Resignation { winner: Side::White }));
        assert!(!win.reached(Outcome::Checkmate { winner: Side::Black }));
        assert!(!win.reached(Outcome::Stalemate));
        assert!(!win.reached(Outcome::FiftyMoveRule));
        let draw = drill(Goal::Draw, Side::Black);
        assert!(draw.reached(Outcome::Stalemate));
        assert!(draw.reached(Outcome::FiftyMoveRule));
        assert!(draw.reached(Outcome::Checkmate { winner: Side::Black }), "winning beats holding the draw");
        assert!(!draw.reached(Outcome::Checkmate { winner: Side::White }));
        assert!(!draw.reached(Outcome::Resignation { winner: Side::White }));
    }

    #[test]
    fn drawing_toggles_and_belongs_to_a_position() {
        let mut d = Drawing::default();
        let start = Position::default();
        d.on(start).toggle_arrow(6, 21, Ink::Plain);
        d.toggle_square(36, Ink::Plain);
        assert_eq!((d.arrows.len(), d.squares.len()), (1, 1));
        // The same arrow or square again in another colour recolours it; in the same colour removes it.
        d.toggle_arrow(6, 21, Ink::Green);
        assert_eq!(d.arrows, [(6, 21, Ink::Green)]);
        d.toggle_arrow(6, 21, Ink::Green);
        assert!(d.arrows.is_empty());
        d.toggle_square(36, Ink::Plain);
        assert!(d.squares.is_empty());
        // The reverse arrow is a different arrow.
        d.toggle_arrow(6, 21, Ink::Plain);
        d.toggle_arrow(21, 6, Ink::Plain);
        assert_eq!(d.arrows.len(), 2);
        // Drawing on another position starts afresh.
        let mut after = start;
        after.make_move(Move { from: 12, to: 28, promotion: None });
        d.on(after).toggle_square(28, Ink::Blue);
        assert_eq!((d.arrows.len(), d.squares.len()), (0, 1));
    }
}
