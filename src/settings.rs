//! User settings (piece set, board colors, display options), saved between launches in
//! ~/Library/Application Support/OpenChess/settings.txt as simple `key=value` lines.
//! Settings saved by older versions under `.../Chess/settings.txt` are still read.

use std::path::PathBuf;

use macroquad::prelude::Color;

use crate::bot::{Level, SideChoice};
use crate::pieces::PIECE_SETS;
use crate::sound::{CUSTOM, DESIGNS};

pub struct BoardTheme {
    pub name: &'static str,
    pub light: Color,
    pub dark: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

pub const BOARD_THEMES: [BoardTheme; 6] = [
    BoardTheme { name: "Green", light: rgb(235, 236, 208), dark: rgb(115, 149, 82) },
    BoardTheme { name: "Brown", light: rgb(237, 217, 184), dark: rgb(176, 135, 99) },
    BoardTheme { name: "Blue", light: rgb(222, 227, 230), dark: rgb(140, 162, 173) },
    BoardTheme { name: "Slate", light: rgb(214, 219, 224), dark: rgb(120, 130, 145) },
    BoardTheme { name: "Purple", light: rgb(232, 226, 240), dark: rgb(150, 125, 182) },
    BoardTheme { name: "Coral", light: rgb(242, 228, 214), dark: rgb(204, 120, 98) },
];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Index into `PIECE_SETS`.
    pub piece_set: usize,
    /// Index into `BOARD_THEMES`.
    pub board_theme: usize,
    pub show_legal_moves: bool,
    pub show_last_move: bool,
    pub show_coordinates: bool,
    pub show_eval_bar: bool,
    /// Prefer Stockfish when it is installed.
    pub use_stockfish: bool,
    /// The last bot game's choices, offered again next time.
    pub bot_level: Level,
    pub bot_side: SideChoice,
    pub bot_show_eval: bool,
    /// The bot panel is in bot-vs-bot mode.
    pub bot_match_mode: bool,
    /// Bot match: the bot that has White in game 1, its opponent, and the number of games.
    pub match_a: Level,
    pub match_b: Level,
    pub match_games: usize,
    /// The sound design (an index into `sound::DESIGNS`, or `sound::CUSTOM` for your own
    /// files), or `None` for no sound.
    pub sound: Option<usize>,
    /// 0..1
    pub sound_volume: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            piece_set: 0,
            board_theme: 0,
            show_legal_moves: true,
            show_last_move: true,
            show_coordinates: true,
            show_eval_bar: true,
            use_stockfish: true,
            bot_level: Level::Rating(1200),
            bot_side: SideChoice::White,
            bot_show_eval: false,
            bot_match_mode: false,
            match_a: Level::Rating(1200),
            match_b: Level::Rating(2000),
            match_games: 1,
            sound: Some(0),
            sound_volume: 0.8,
        }
    }
}

/// `~/Library/Application Support/<folder>/settings.txt`.
fn settings_file(folder: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support").join(folder).join("settings.txt"))
}

fn settings_path() -> Option<PathBuf> {
    settings_file("OpenChess")
}

/// Where versions from before the OpenChess name kept their settings.
fn legacy_settings_path() -> Option<PathBuf> {
    settings_file("Chess")
}

impl Settings {
    pub fn theme(&self) -> &'static BoardTheme {
        &BOARD_THEMES[self.board_theme.min(BOARD_THEMES.len() - 1)]
    }

    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim(), value.trim());
            let flag = value == "true";
            match key {
                "pieces" => {
                    if let Some(i) = PIECE_SETS.iter().position(|p| p.id == value) {
                        s.piece_set = i;
                    }
                }
                "board" => {
                    if let Some(i) = BOARD_THEMES.iter().position(|t| t.name.eq_ignore_ascii_case(value)) {
                        s.board_theme = i;
                    }
                }
                "legal_moves" => s.show_legal_moves = flag,
                "last_move" => s.show_last_move = flag,
                "coordinates" => s.show_coordinates = flag,
                "eval_bar" => s.show_eval_bar = flag,
                "engine" => s.use_stockfish = value != "builtin",
                "bot_level" => s.bot_level = Level::parse(value).unwrap_or(s.bot_level),
                "bot_side" => s.bot_side = SideChoice::parse(value).unwrap_or(s.bot_side),
                "bot_eval" => s.bot_show_eval = flag,
                "bot_mode" => s.bot_match_mode = value == "match",
                "match_a" => s.match_a = Level::parse(value).unwrap_or(s.match_a),
                "match_b" => s.match_b = Level::parse(value).unwrap_or(s.match_b),
                // "wood" and "glass" were built-in sets once; they now mean Felt.
                "sound" => {
                    s.sound = match value {
                        "off" => None,
                        "custom" => Some(CUSTOM),
                        v => Some(DESIGNS.iter().position(|d| d.id == v).unwrap_or(0)),
                    }
                }
                "sound_volume" => {
                    if let Ok(v) = value.parse::<f32>() {
                        s.sound_volume = v.clamp(0.0, 1.0);
                    }
                }
                "match_games" => {
                    if let Ok(n) = value.parse::<usize>() {
                        s.match_games = n.clamp(1, 100);
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        format!(
            "pieces={}\nboard={}\nlegal_moves={}\nlast_move={}\ncoordinates={}\neval_bar={}\nengine={}\nbot_level={}\nbot_side={}\nbot_eval={}\nbot_mode={}\nmatch_a={}\nmatch_b={}\nmatch_games={}\nsound={}\nsound_volume={:.2}\n",
            PIECE_SETS[self.piece_set].id,
            self.theme().name.to_lowercase(),
            self.show_legal_moves,
            self.show_last_move,
            self.show_coordinates,
            self.show_eval_bar,
            if self.use_stockfish { "stockfish" } else { "builtin" },
            self.bot_level.key(),
            self.bot_side.key(),
            self.bot_show_eval,
            if self.bot_match_mode { "match" } else { "play" },
            self.match_a.key(),
            self.match_b.key(),
            self.match_games,
            match self.sound {
                None => "off",
                Some(CUSTOM) => "custom",
                Some(i) => DESIGNS[i.min(DESIGNS.len() - 1)].id,
            },
            self.sound_volume,
        )
    }

    pub fn load() -> Settings {
        [settings_path(), legacy_settings_path()]
            .into_iter()
            .flatten()
            .find_map(|p| std::fs::read_to_string(p).ok())
            .map(|t| Settings::parse(&t))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = settings_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.serialize());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = Settings {
            piece_set: 3,
            board_theme: 2,
            show_legal_moves: false,
            show_last_move: true,
            show_coordinates: false,
            show_eval_bar: false,
            use_stockfish: false,
            bot_level: Level::Max,
            bot_side: SideChoice::Random,
            bot_show_eval: true,
            bot_match_mode: true,
            match_a: Level::Rating(300),
            match_b: Level::Max,
            match_games: 10,
            sound: Some(0),
            sound_volume: 0.5,
        };
        assert_eq!(Settings::parse(&s.serialize()), s);
        let s = Settings { bot_level: Level::Rating(700), bot_side: SideChoice::Black, ..Settings::default() };
        assert_eq!(Settings::parse(&s.serialize()), s);
    }

    #[test]
    fn tolerates_junk() {
        let s = Settings::parse("pieces=nonexistent\nboard=???\nrandom line\n=\neval_bar=false");
        assert_eq!(s.piece_set, 0);
        assert_eq!(s.board_theme, 0);
        assert!(!s.show_eval_bar);
        assert_eq!(Settings::parse("sound=off").sound, None);
        assert_eq!(Settings::parse("sound=wood").sound, Some(0), "old sets become Felt");
        let custom = Settings { sound: Some(CUSTOM), ..Settings::default() };
        assert_eq!(Settings::parse(&custom.serialize()), custom);
        assert_eq!(Settings::parse("sound=felt\nsound_volume=7").sound_volume, 1.0);
    }
}
