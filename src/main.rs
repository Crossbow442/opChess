mod analysis;
mod bot;
mod engine;
#[cfg(test)]
mod engine_old;
mod game;
mod notation;
mod pieces;
mod position;
mod settings;

use std::cell::RefCell;

use macroquad::miniquad::window::{clipboard_get, clipboard_set};
use macroquad::prelude::*;

use analysis::Analyzer;
use bot::{Bot, Level, SideChoice};
use game::{Game, Outcome};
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

fn window_conf() -> Conf {
    Conf {
        window_title: "Chess".to_owned(),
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
    history_len_seen: usize,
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
    /// The rating slider is being dragged.
    slider_drag: bool,
    /// When Resign was first clicked; a second click within a few seconds confirms.
    resign_armed_at: Option<f64>,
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
            history_len_seen: 0,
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
            slider_drag: false,
            resign_armed_at: None,
        }
    }

    fn notify(&mut self, text: impl Into<String>, is_error: bool) {
        self.message = Some(Message { text: text.into(), is_error, shown_at: get_time() });
    }

    fn reset_interaction(&mut self) {
        self.selected = None;
        self.dragging = false;
        self.pending_promotion = None;
    }

    fn load_game(&mut self, game: Game, what: &str) {
        self.leave_bot_game();
        let n = game.moves().len();
        self.game = game;
        self.reset_interaction();
        self.history_len_seen = usize::MAX; // force scroll to the end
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

    /// False while it is the bot's turn.
    fn human_to_move(&self) -> bool {
        self.bot_game.as_ref().is_none_or(|b| b.human == self.game.position().side_to_move)
    }

    // ------------------------------------------------------------ bot games

    fn open_bot_setup(&mut self) {
        // Start the engine now so it is ready by the time the game starts.
        self.bot.get_or_insert_with(Bot::new);
        self.show_bot_setup = true;
        self.show_settings = false;
    }

    fn start_bot_game(&mut self) {
        let level = self.settings.bot_level;
        let human = self.settings.bot_side.resolve();
        self.bot.get_or_insert_with(Bot::new).cancel();
        let mut game = Game::new();
        let bot_name = format!("opChess bot ({})", level.label());
        game.set_tag("Event", "Game vs bot");
        let (white, black) = if human == Side::White { ("You", bot_name.as_str()) } else { (bot_name.as_str(), "You") };
        game.set_tag("White", white);
        game.set_tag("Black", black);
        self.game = game;
        self.reset_interaction();
        self.history_len_seen = usize::MAX;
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

    /// The evaluation is hidden while a bot game that asked for it is still going.
    fn eval_hidden(&self) -> bool {
        self.bot_game.as_ref().is_some_and(|b| !b.show_eval) && !self.game.is_over()
    }

    // ------------------------------------------------------------ input

    fn try_move(&mut self, from: Square, to: Square) {
        let candidates: Vec<Move> = self.moves_from(from).filter(|m| m.to == to).collect();
        match candidates.as_slice() {
            [] => {}
            [m] => {
                let m = *m;
                self.selected = None;
                if let Err(e) = self.game.play(m) {
                    self.notify(e, true);
                }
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
        let mouse = mouse_position();

        if let Some((from, to)) = self.pending_promotion {
            if is_mouse_button_pressed(MouseButton::Left) {
                let choice = self.promotion_choices(l).into_iter().find(|(_, r)| r.contains(mouse.into()));
                self.pending_promotion = None;
                if let Some((kind, _)) = choice {
                    if let Err(e) = self.game.play(Move { from, to, promotion: Some(kind) }) {
                        self.notify(e, true);
                    }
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
        }
        if self.show_bot_setup {
            let i = self.settings.bot_level.index();
            if is_key_pressed(KeyCode::Left) && i > 0 {
                self.settings.bot_level = Level::from_index(i - 1);
            }
            if is_key_pressed(KeyCode::Right) {
                self.settings.bot_level = Level::from_index(i + 1);
            }
            if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
                self.start_bot_game();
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
        let pos = self.game.position();

        // Frame
        let frame = l.rect(BOARD_X - 6.0, BOARD_Y - 6.0, 8.0 * SQUARE + 12.0, 8.0 * SQUARE + 12.0);
        draw_rectangle(frame.x, frame.y, frame.w, frame.h, Color::new(0.11, 0.11, 0.13, 1.0));

        let theme = self.settings.theme();
        for s in 0..64u8 {
            let r = self.square_rect(l, s);
            let light = (file_of(s) + rank_of(s)) % 2 == 1;
            draw_rectangle(r.x, r.y, r.w, r.h, if light { theme.light } else { theme.dark });
        }

        if let Some(m) = self.game.last_move().filter(|_| self.settings.show_last_move) {
            for s in [m.from, m.to] {
                let r = self.square_rect(l, s);
                draw_rectangle(r.x, r.y, r.w, r.h, LAST_MOVE);
            }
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
        let pos = *self.game.position();
        self.analyzer.poll();
        if self.eval_hidden() {
            // Nothing to show, so don't spend the CPU (the bot needs it).
            if self.analyzed.take().is_some() {
                self.analyzer.stop();
            }
            return;
        }
        if self.analyzed != Some(pos) {
            self.analyzed = Some(pos);
            // A resigned position is still worth evaluating.
            if self.game.is_over() && !matches!(self.game.outcome(), Some(Outcome::Resignation { .. })) {
                self.analyzer.stop();
            } else {
                // The full move list lets the engine know about repetitions.
                self.analyzer.analyze(self.game.start_position(), self.game.moves());
            }
        }
        self.bar_target = match self.game.outcome() {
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
        match self.game.outcome() {
            Some(Outcome::Checkmate { winner } | Outcome::Resignation { winner }) => {
                Some((if winner == Side::White { "1-0" } else { "0-1" }.into(), winner == Side::White))
            }
            Some(_) => Some(("\u{00BD}".into(), true)),
            None => {
                let a = self.analyzer.latest().filter(|a| a.position == *self.game.position())?;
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
        if let Some(o) = self.game.outcome() {
            return (format!("Result {}", o.result()), format!("{name}{switch}"));
        }
        match self.analyzer.latest().filter(|a| a.position == *self.game.position()) {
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
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;

        // Status
        let pos = *self.game.position();
        let (status, status_color) = match self.game.outcome() {
            Some(o) => (o.description(), ACCENT),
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
        if self.game.outcome().is_none() {
            draw_circle(dot.center().x, dot.center().y, dot.w / 2.0, turn_color);
            draw_circle_lines(dot.center().x, dot.center().y, dot.w / 2.0, l.len(1.5), TEXT_DIM);
            self.text(l, &status, x + 26.0, 89.0, 24.0, status_color);
        } else {
            self.text(l, &status, x, 89.0, 22.0, status_color);
        }

        // Engine evaluation (or, against the bot, who is playing)
        let (line1, line2) = match &self.bot_game {
            Some(bg) => {
                let players = format!("You ({}) vs bot {}", bg.human.name(), bg.level.label());
                let eval = if self.eval_hidden() { "Eval hidden until the game ends".to_string() } else { self.eval_lines().0 };
                (players, eval)
            }
            None => self.eval_lines(),
        };
        self.text(l, &line1, x, 120.0, 17.0, TEXT);
        self.text(l, &line2, x, 142.0, 14.0, TEXT_DIM);

        // Move history
        self.text(l, "Moves", x, 176.0, 17.0, TEXT_DIM);
        let list_top = 186.0;
        let list_h = 274.0;
        let row_h = 26.0;
        let list = l.rect(x - 8.0, list_top, inner_w + 16.0, list_h);
        draw_rectangle(list.x, list.y, list.w, list.h, Color::new(0.17, 0.175, 0.2, 1.0));

        let start = self.game.start_position();
        let mut rows: Vec<(u32, String, String)> = Vec::new();
        let mut number = start.fullmove_number;
        let mut white_turn = start.side_to_move == Side::White;
        for san in self.game.san_moves() {
            if white_turn || rows.is_empty() {
                rows.push((number, String::new(), String::new()));
                if !white_turn {
                    rows.last_mut().unwrap().1 = "...".into();
                }
            }
            let row = rows.last_mut().unwrap();
            if white_turn {
                row.1 = san.clone();
            } else {
                row.2 = san.clone();
                number += 1;
            }
            white_turn = !white_turn;
        }

        let visible = (list_h / row_h).floor() as usize;
        let max_scroll = rows.len().saturating_sub(visible);
        let ply = self.game.san_moves().len();
        if ply != self.history_len_seen {
            self.history_len_seen = ply;
            self.history_scroll = max_scroll;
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

        let last_is_white = start.side_to_move == Side::White && ply % 2 == 1 || start.side_to_move == Side::Black && ply % 2 == 0 && ply > 0;
        for (i, (n, w, b)) in rows.iter().enumerate().skip(self.history_scroll).take(visible) {
            let y = list_top + (i - self.history_scroll) as f32 * row_h;
            if i % 2 == 1 {
                let r = l.rect(x - 8.0, y, inner_w + 16.0, row_h);
                draw_rectangle(r.x, r.y, r.w, r.h, Color::new(1.0, 1.0, 1.0, 0.03));
            }
            let base = y + 19.0;
            self.text(l, &format!("{n}."), x, base, 18.0, TEXT_DIM);
            let is_last_row = i + 1 == rows.len();
            let w_color = if is_last_row && last_is_white { ACCENT } else { TEXT };
            let b_color = if is_last_row && !last_is_white && ply > 0 { ACCENT } else { TEXT };
            self.text(l, w, x + 52.0, base, 18.0, w_color);
            self.text(l, b, x + 160.0, base, 18.0, b_color);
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

        // Buttons
        let bw = (inner_w - 12.0) / 2.0;
        let bh = 40.0;
        let by = 476.0;
        let x2 = x + bw + 12.0;
        let in_bot_game = self.bot_game.is_some();
        if !in_bot_game {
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
            clipboard_set(&self.game.position().to_fen());
            self.notify("FEN copied to clipboard", false);
        }
        if self.button(l, "Copy PGN", x + bw + 12.0, by + 52.0, bw, bh) {
            clipboard_set(&self.game.to_pgn());
            self.notify("PGN copied to clipboard", false);
        }
        if in_bot_game {
            if self.button(l, "Flip board (F)", x, by + 104.0, bw, bh) {
                self.flipped = !self.flipped;
            }
        } else if self.button(l, "Paste FEN/PGN", x, by + 104.0, bw, bh) {
            self.paste();
        }
        if self.button(l, "Settings", x2, by + 104.0, bw, bh) {
            self.show_settings = true;
        }
        if in_bot_game {
            if self.button(l, "Leave bot game", x, by + 156.0, inner_w, bh) {
                self.leave_bot_game();
                self.notify("Left the bot game - the position stays on the board", false);
            }
        } else if self.button(l, "Play vs bot", x, by + 156.0, inner_w, bh) {
            self.open_bot_setup();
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

    fn draw_bot_setup(&mut self, l: &Layout) {
        let x = PANEL_X + 20.0;
        let inner_w = PANEL_W - 40.0;

        self.text(l, "Play vs bot", x, 89.0, 24.0, TEXT);
        if self.button(l, "Cancel", x + inner_w - 80.0, 66.0, 80.0, 32.0) {
            self.show_bot_setup = false;
            self.save_settings();
            return;
        }

        // Rating, big, with a rough strength description.
        let level = self.settings.bot_level;
        self.text(l, "Strength", x, 128.0, 15.0, TEXT_DIM);
        self.text(l, &level.label(), x, 172.0, 40.0, TEXT);
        let num_w = self.text_width(l, &level.label(), 40.0) / l.s;
        self.text(l, level.title(), x + num_w + 12.0, 170.0, 17.0, TEXT_DIM);

        // Slider: one stop per 100 points, then Max.
        let stops = Level::STOPS;
        let knob_r = 10.0;
        let track = l.rect(x + knob_r, 198.0, inner_w - 2.0 * knob_r, 6.0);
        let frac = level.index() as f32 / (stops - 1) as f32;
        let knob_x = track.x + track.w * frac;
        let cy = track.center().y;
        draw_rectangle(track.x, track.y, track.w, track.h, Color::new(0.36, 0.37, 0.42, 1.0));
        draw_rectangle(track.x, track.y, knob_x - track.x, track.h, ACCENT);
        draw_circle(knob_x, cy, l.len(knob_r), WHITE);
        draw_circle_lines(knob_x, cy, l.len(knob_r), l.len(2.0), ACCENT);
        let hit = l.rect(x, 198.0 - 14.0, inner_w, 34.0);
        let (mx, _) = mouse_position();
        if self.clicked(hit) {
            self.slider_drag = true;
        }
        if !is_mouse_button_down(MouseButton::Left) {
            self.slider_drag = false;
        }
        if self.slider_drag {
            let t = ((mx - track.x) / track.w).clamp(0.0, 1.0);
            let new = Level::from_index((t * (stops - 1) as f32).round() as usize);
            self.settings.bot_level = new;
        }
        self.text(l, "100", x, 232.0, 13.0, TEXT_DIM);
        let max_w = self.text_width(l, "Max", 13.0) / l.s;
        self.text(l, "Max", x + inner_w - max_w, 232.0, 13.0, TEXT_DIM);
        let hint = "\u{2190} \u{2192} keys";
        let hint_w = self.text_width(l, hint, 13.0) / l.s;
        self.text(l, hint, x + (inner_w - hint_w) / 2.0, 232.0, 13.0, TEXT_DIM);

        // Presets.
        let presets = [
            Level::Rating(100),
            Level::Rating(500),
            Level::Rating(1000),
            Level::Rating(1500),
            Level::Rating(2000),
            Level::Rating(2500),
            Level::Rating(3000),
            Level::Max,
        ];
        let gap = 8.0;
        let pw = (inner_w - 3.0 * gap) / 4.0;
        for (i, p) in presets.into_iter().enumerate() {
            let px = x + (i % 4) as f32 * (pw + gap);
            let py = 250.0 + (i / 4) as f32 * (34.0 + gap);
            if self.choice_button(l, &p.label(), px, py, pw, 34.0, self.settings.bot_level == p) {
                self.settings.bot_level = p;
            }
        }

        // Side.
        self.text(l, "You play", x, 360.0, 15.0, TEXT_DIM);
        let sw = (inner_w - 2.0 * gap) / 3.0;
        for (i, choice) in SideChoice::ALL.into_iter().enumerate() {
            let sx = x + i as f32 * (sw + gap);
            if self.choice_button(l, choice.label(), sx, 370.0, sw, 40.0, self.settings.bot_side == choice) {
                self.settings.bot_side = choice;
            }
        }

        // Options.
        if self.toggle_row(l, "Show eval during the game", self.settings.bot_show_eval, true, x, 430.0, inner_w) {
            self.settings.bot_show_eval = !self.settings.bot_show_eval;
        }
        let eval_note = if self.settings.bot_show_eval {
            "Eval bar and best move stay visible"
        } else {
            "Eval is hidden until the game ends"
        };
        self.text(l, eval_note, x, 478.0, 14.0, TEXT_DIM);

        // Which engine will play.
        if let Some(bot) = &self.bot {
            self.text(l, "Engine", x, 520.0, 15.0, TEXT_DIM);
            self.text(l, &bot.describe(self.settings.bot_level), x, 542.0, 16.0, TEXT);
        }

        if self.button(l, "Start game  (Enter)", x, 632.0, inner_w, 44.0) {
            self.start_bot_game();
            return;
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

    // Debug aid: CHESS_SCREENSHOT=out.png renders one scene, saves it and exits.
    // Optional: CHESS_PGN=<movetext> to play moves first, CHESS_SELECT=<square> to select a piece.
    let screenshot = std::env::var("CHESS_SCREENSHOT").ok();
    if let Ok(pgn) = std::env::var("CHESS_PGN") {
        match Game::from_pgn(&pgn) {
            Ok(g) => app.load_game(g, "PGN"),
            Err(e) => app.notify(e, true),
        }
    }
    app.selected = std::env::var("CHESS_SELECT").ok().and_then(|s| position::parse_square(&s));

    let mut frame = 0;
    loop {
        clear_background(BG);
        let l = Layout::current();
        app.handle_shortcuts();
        app.handle_board_input(&l);
        app.update_bot();
        app.update_analysis();
        app.draw_eval_bar(&l);
        app.draw_board(&l);
        app.draw_panel(&l);
        frame += 1;
        if let Some(path) = &screenshot {
            // Give the engine a moment so the bar shows a real evaluation.
            if frame >= 5 && get_time() > 2.5 {
                get_screen_data().export_png(path);
                break;
            }
        }
        next_frame().await;
    }
}
