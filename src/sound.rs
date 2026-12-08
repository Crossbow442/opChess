//! Sound effects, synthesized in code: there are no audio files to license or ship.
//!
//! Each `Design` is a complete set of cues (moves, captures, checks, lesson chimes...) with its
//! own character. Synthesis is plain Rust and testable; `SoundBank` turns the samples into
//! macroquad sounds once at startup and plays them.

use macroquad::audio::{PlaySoundParams, Sound, load_sound_from_bytes, play_sound};

pub const RATE: u32 = 44100;

/// Something the app wants to be heard.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Cue {
    /// A move by the player (or by anyone, in free play).
    Move,
    /// A move by the bot or the lesson's other side.
    MoveOpponent,
    Capture,
    Castle,
    Check,
    Promote,
    /// A wrong move in a lesson.
    Illegal,
    /// A game, match game, lesson or practice starts.
    Start,
    /// A game ended (lost or drawn, or a game the user only watched).
    End,
    /// The user won a game or reached a practice goal.
    Win,
    /// A lesson chapter is done.
    Chapter,
    /// The whole lesson is done: the big, happy one.
    Complete,
    /// A practice goal was missed.
    Fail,
}

impl Cue {
    pub const ALL: [Cue; 13] = [
        Cue::Move,
        Cue::MoveOpponent,
        Cue::Capture,
        Cue::Castle,
        Cue::Check,
        Cue::Promote,
        Cue::Illegal,
        Cue::Start,
        Cue::End,
        Cue::Win,
        Cue::Chapter,
        Cue::Complete,
        Cue::Fail,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Cue::Move => "move",
            Cue::MoveOpponent => "move-opponent",
            Cue::Capture => "capture",
            Cue::Castle => "castle",
            Cue::Check => "check",
            Cue::Promote => "promote",
            Cue::Illegal => "illegal",
            Cue::Start => "start",
            Cue::End => "end",
            Cue::Win => "win",
            Cue::Chapter => "chapter",
            Cue::Complete => "complete",
            Cue::Fail => "fail",
        }
    }

    /// Cues heard many times in a row get slightly different takes, so they don't sound
    /// mechanical.
    pub fn variants(self) -> u32 {
        match self {
            Cue::Move | Cue::MoveOpponent | Cue::Capture => 3,
            _ => 1,
        }
    }
}

pub struct Design {
    /// Names the files `CHESS_SOUND_DUMP` writes.
    pub id: &'static str,
}

/// The built-in sound set: felt-bottomed pieces on a wooden board, soft and muted. It plays
/// for every cue that has no file in the sounds folder (see `CUSTOM`).
pub const DESIGNS: [Design; 1] = [Design { id: "felt" }];

// ---------------------------------------------------------------- synthesis

/// A deterministic noise source (the same sound every run).
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// A buffer of mono samples that sounds are mixed into.
struct Buf(Vec<f32>);

impl Buf {
    fn new(seconds: f32) -> Buf {
        Buf(vec![0.0; (seconds * RATE as f32) as usize])
    }

    fn each(&mut self, at: f32, seconds: f32, mut f: impl FnMut(f32) -> f32) {
        let start = (at * RATE as f32) as usize;
        let len = (seconds * RATE as f32) as usize;
        for i in 0..len {
            let Some(s) = self.0.get_mut(start + i) else { break };
            *s += f(i as f32 / RATE as f32);
        }
    }

    /// A short, clean "blip": a sine that snaps onto its pitch from slightly above, with a
    /// touch of second harmonic, dying away in `decay` seconds. Not an instrument: a UI tone.
    fn blip(&mut self, at: f32, freq: f32, amp: f32, decay: f32) {
        let attack = 0.003;
        let mut phase = 0.0f32;
        self.each(at, decay * 6.0 + attack, |t| {
            let f = freq * (1.0 + 0.025 * (-t / 0.012).exp());
            phase += std::f32::consts::TAU * f / RATE as f32;
            let env = (t / attack).min(1.0) * (-t / decay).exp();
            amp * env * (phase.sin() + 0.12 * (2.0 * phase).sin() * (-t / (decay * 0.4)).exp())
        });
    }

    /// A catchy little motif: (note, start s, decay s) blips.
    fn motif(&mut self, notes: &[(i32, f32, f32)], amp: f32) {
        for &(n, at, decay) in notes {
            self.blip(at, midi(n), amp, decay);
        }
    }

    /// Scale to a peak level, with short fades so nothing clicks.
    fn finish(mut self, peak: f32) -> Vec<f32> {
        let max = self.0.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        if max > 0.0 {
            let gain = peak / max;
            for s in &mut self.0 {
                *s *= gain;
            }
        }
        let fade = (0.004 * RATE as f32) as usize;
        let n = self.0.len();
        for i in 0..fade.min(n) {
            self.0[n - 1 - i] *= i as f32 / fade as f32;
        }
        // Trim trailing silence.
        while self.0.last().is_some_and(|s| s.abs() < 1e-4) {
            self.0.pop();
        }
        self.0
    }
}

/// Equal-tempered pitch of a note name's MIDI number.
fn midi(n: i32) -> f32 {
    440.0 * 2f32.powf((n - 69) as f32 / 12.0)
}

const C5: i32 = 72;
const E5: i32 = 76;
const G5: i32 = 79;
const A5: i32 = 81;
const C6: i32 = 84;
const D6: i32 = 86;
const E6: i32 = 88;
const G6: i32 = 91;
const B6: i32 = 95;

// ---------------------------------------------------------------- physical model of a move
//
// A piece landing is simulated rather than imitated. The piece's base presses into the board
// for a fraction of a millisecond (a Hertzian contact pulse: harder and faster impacts are
// shorter, so brighter). That force drives the vibration modes of the board, a thin plate
// whose ~50 modes are each excited according to where the piece lands (so every square
// sounds a little different, as on a real board) and decay faster the higher they are (the
// frequency-dependent loss of wood). The piece rings too, briefly and high, and usually
// touches down twice as it settles. A table thump under the board and a small room finish it.

/// What a set of pieces and its board are made of.
#[derive(Clone, Copy)]
struct Material {
    /// Lowest plate mode, Hz.
    plate_f0: f32,
    /// Stiffness along the grain over across it (1 for glass).
    grain: f32,
    /// Loss factor: a mode at f Hz rings for 1 / (pi f loss + floor) seconds, so highs die first.
    loss: f32,
    /// Extra damping from the table and the board's feet (1/s), mostly felt by the low modes.
    floor: f32,
    /// Highest plate mode kept, Hz.
    top: f32,
    /// How long the base stays in contact at normal speed, s. Felt is slow and soft.
    contact: f32,
    /// The piece's own ringing: (Hz, gain, decay s).
    piece: [(f32, f32, f32); 4],
    piece_gain: f32,
    /// The second, smaller touch as the piece settles.
    bounce: f32,
    /// The table under the board: (Hz, gain, decay s).
    table: (f32, f32, f32),
    /// Share of small-room reverb.
    room: f32,
    /// Microphone and air roll-off, Hz.
    air: f32,
}

const MATERIALS: [Material; 1] = [
    // Felt: felt-bottomed pieces, a heavier, more damped board.
    Material {
        plate_f0: 118.0,
        grain: 2.0,
        loss: 0.022,
        floor: 75.0,
        top: 5000.0,
        contact: 0.0009,
        piece: [(2100.0, 1.0, 0.008), (3300.0, 0.6, 0.005), (4700.0, 0.3, 0.003), (6200.0, 0.15, 0.002)],
        piece_gain: 0.3,
        bounce: 0.18,
        table: (74.0, 0.06, 0.025),
        room: 0.08,
        air: 6000.0,
    },
];

impl Material {
    /// The same set, every resonance scaled by `pitch` (a slightly different piece, board
    /// spot and force), so repeated moves don't sound identical.
    fn pitched(&self, pitch: f32) -> Material {
        let mut m = *self;
        m.plate_f0 *= pitch;
        m.table.0 *= pitch;
        for p in &mut m.piece {
            p.0 *= pitch;
        }
        m.contact /= pitch.sqrt();
        m
    }
}

/// The modes of the board struck at (x, y), both 0..1 across the plate: (Hz, gain, decay s).
fn plate_modes(m: &Material, x: f32, y: f32) -> Vec<(f32, f32, f32)> {
    use std::f32::consts::PI;
    let k = m.grain.sqrt();
    let mut out = Vec::new();
    for i in 1..=14 {
        for j in 1..=14 {
            let f = m.plate_f0 * ((i * i) as f32 * k + (j * j) as f32 / k) / (k + 1.0 / k);
            if f > m.top {
                continue;
            }
            // How much this point moves in this mode. The sound pressure follows the plate's
            // acceleration (rising with frequency), and a small plate radiates its low modes
            // poorly; very high modes are smeared out by the size of the contact.
            let shape = (PI * i as f32 * x).sin() * (PI * j as f32 * y).sin();
            let radiation = (f / 1000.0) * (f / (f + 700.0)) / (1.0 + (f / 5500.0).powi(2));
            let decay = 1.0 / (PI * f * m.loss + m.floor);
            out.push((f, shape * radiation, decay));
        }
    }
    out
}

/// Add a Hertzian contact pulse (force over the contact time) to an excitation signal.
fn contact(e: &mut [f32], at: f32, duration: f32, strength: f32) {
    let start = (at * RATE as f32) as usize;
    let n = ((duration * RATE as f32) as usize).max(2);
    for k in 0..n {
        let t = (k as f32 + 0.5) / n as f32;
        if let Some(s) = e.get_mut(start + k) {
            *s += strength * (std::f32::consts::PI * t).sin().powf(1.5) / n as f32 * 12.0;
        }
    }
}

/// Drive a set of modes (two-pole resonators) with an excitation, adding into `out`.
fn resonate(out: &mut [f32], e: &[f32], modes: &[(f32, f32, f32)]) {
    let last_force = e.iter().rposition(|x| *x != 0.0).unwrap_or(0);
    for &(f, gain, decay) in modes {
        let w = std::f32::consts::TAU * f / RATE as f32;
        if w >= std::f32::consts::PI * 0.95 || gain == 0.0 {
            continue;
        }
        let r = (-1.0 / (decay * RATE as f32)).exp();
        let (a1, a2, b) = (2.0 * r * w.cos(), r * r, gain * w.sin());
        let (mut y1, mut y2) = (0.0f32, 0.0f32);
        let end = (last_force + (decay * 8.0 * RATE as f32) as usize).min(out.len());
        for n in 0..end {
            let y = a1 * y1 - a2 * y2 + b * e[n];
            out[n] += y;
            y2 = y1;
            y1 = y;
        }
    }
}

/// Where a square's centre is on the plate (0..1), inside the board's frame.
fn plate_point(square: u8) -> (f32, f32) {
    let at = |i: u8| 0.09 + 0.82 * (i as f32 + 0.5) / 8.0;
    (at(square % 8), at(square / 8))
}

/// A piece landing on `square` at `at` seconds: board, table and piece, driven by the contact.
/// `velocity` is about 1; `seed` varies the small details from take to take.
fn strike(out: &mut [f32], m: &Material, at: f32, square: u8, velocity: f32, seed: u32) {
    let mut jit = Noise(seed.wrapping_mul(2654435761) | 1);
    let mut j = |amount: f32| 1.0 + amount * jit.next();
    let (x, y) = plate_point(square);
    let (x, y) = (x + 0.006 * (j(1.0) - 1.0), y + 0.006 * (j(1.0) - 1.0));
    let v = velocity * j(0.06);
    // Hertz: contact time shrinks slowly with speed.
    let tc = m.contact * v.powf(-0.2) * j(0.1);
    let mut e = vec![0.0f32; out.len()];
    contact(&mut e, at, tc, v);
    let settle = at + 0.004 + 0.005 * (j(1.0) - 0.0).abs().min(1.0);
    contact(&mut e, settle, tc * 0.8, v * m.bounce * j(0.3));

    let mut modes = plate_modes(m, x, y);
    modes.push((m.table.0 * j(0.05), m.table.1, m.table.2));
    let detune = j(0.04);
    modes.extend(m.piece.iter().map(|&(f, g, d)| (f * detune, g * m.piece_gain, d)));
    resonate(out, &e, &modes);
}

/// One piece knocking against another (a capture): hard, short, almost all piece.
fn knock(out: &mut [f32], m: &Material, at: f32, seed: u32) {
    let mut jit = Noise(seed.wrapping_mul(40503) | 1);
    let mut e = vec![0.0f32; out.len()];
    contact(&mut e, at, (m.contact * 0.4).max(0.00012), 0.9);
    let (d1, d2) = (1.0 + 0.05 * jit.next(), 0.93 + 0.05 * jit.next());
    let modes: Vec<(f32, f32, f32)> =
        m.piece.iter().flat_map(|&(f, g, d)| [(f * d1, g, d * 1.2), (f * d2, g * 0.8, d)]).collect();
    resonate(out, &e, &modes);
}

/// A small room: four damped combs and two allpasses (Schroeder), mixed under the dry sound,
/// then the air's high roll-off and a DC blocker.
fn room_and_air(dry: &[f32], m: &Material) -> Vec<f32> {
    let mut wet = vec![0.0f32; dry.len()];
    for (ms, g) in [(11.3f32, 0.74f32), (13.9, 0.72), (16.1, 0.7), (18.7, 0.68)] {
        let d = (ms / 1000.0 * RATE as f32) as usize;
        let mut buf = vec![0.0f32; d];
        let (mut i, mut low) = (0, 0.0f32);
        for n in 0..dry.len() {
            let out = buf[i];
            low += (out - low) * 0.45;
            buf[i] = dry[n] + g * low;
            wet[n] += out * 0.25;
            i = (i + 1) % d;
        }
    }
    for ms in [3.1f32, 1.3] {
        let d = (ms / 1000.0 * RATE as f32) as usize;
        let mut buf = vec![0.0f32; d];
        let mut i = 0;
        for x in wet.iter_mut() {
            let delayed = buf[i];
            let v = *x + 0.6 * delayed;
            buf[i] = v;
            *x = delayed - 0.6 * v;
            i = (i + 1) % d;
        }
    }
    let a = 1.0 - (-std::f32::consts::TAU * m.air / RATE as f32).exp();
    let (mut low, mut prev_in, mut prev_out) = (0.0f32, 0.0f32, 0.0f32);
    dry.iter()
        .zip(&wet)
        .map(|(d, w)| {
            low += (d + m.room * w - low) * a;
            // DC blocker (~20 Hz).
            let out = low - prev_in + 0.997 * prev_out;
            prev_in = low;
            prev_out = out;
            out
        })
        .collect()
}

/// Squares that sound alike (mirror images on the board) share a key, 0..16.
pub fn square_key(square: u8) -> u8 {
    let (f, r) = (square % 8, square / 8);
    f.min(7 - f) + 4 * r.min(7 - r)
}

/// A representative square for a key (on the a1 quarter of the board).
fn key_square(key: u8) -> u8 {
    (key % 4) + 8 * (key / 4)
}

/// Cues that sound different on every square: a move, the opponent's move, a capture and
/// castling (keyed by the king's landing square).
pub fn is_positional(cue: Cue) -> bool {
    matches!(cue, Cue::Move | Cue::MoveOpponent | Cue::Capture | Cue::Castle)
}

/// A move-like cue landing on `square`, rendered through the physical model.
pub fn synth_at(design: usize, cue: Cue, square: u8) -> Vec<f32> {
    synth_at_pitch(design, cue, square, 1.0)
}

/// `synth_at` with every resonance scaled by `pitch` (about 0.97..1.03 for variety).
pub fn synth_at_pitch(design: usize, cue: Cue, square: u8, pitch: f32) -> Vec<f32> {
    let design = design.min(DESIGNS.len() - 1);
    let m = &MATERIALS[design].pitched(pitch);
    let seed = square as u32 * 31 + cue as u32 * 7 + 1;
    let mut out = vec![0.0f32; (0.42 * RATE as f32) as usize];
    let peak = match cue {
        Cue::MoveOpponent => {
            strike(&mut out, m, 0.002, square, 0.82, seed);
            0.68
        }
        Cue::Capture => {
            knock(&mut out, m, 0.002, seed);
            strike(&mut out, m, 0.024, square, 1.25, seed + 3);
            0.9
        }
        Cue::Castle => {
            let rank = square / 8;
            let rook = if square % 8 >= 4 { 5 + 8 * rank } else { 3 + 8 * rank };
            strike(&mut out, m, 0.002, square, 1.0, seed);
            strike(&mut out, m, 0.1, rook, 0.85, seed + 5);
            0.82
        }
        _ => {
            strike(&mut out, m, 0.002, square, 1.0, seed);
            0.78
        }
    };
    let level = 0.8;
    Buf(room_and_air(&out, m)).finish(peak * level)
}

/// The squares the non-positional takes of move-like cues land on: e4, d5, f3.
const TAKE_SQUARES: [u8; 3] = [28, 35, 21];

/// The samples (mono, `RATE` Hz, -1..1) for one cue in one design. `variant` picks one of the
/// cue's takes (see `Cue::variants`).
pub fn synth(design: usize, cue: Cue, variant: u32) -> Vec<f32> {
    let design = design.min(DESIGNS.len() - 1);
    let v = match variant % 3 {
        0 => 0.0,
        1 => -1.0,
        _ => 1.0,
    };
    // Felt is quieter overall; chimes sit a little under the move sounds.
    let level = 0.72;
    let _ = v;
    match cue {
        Cue::Move | Cue::MoveOpponent | Cue::Capture => synth_at(design, cue, TAKE_SQUARES[variant as usize % 3]),
        Cue::Castle => synth_at(design, cue, 6),
        Cue::Check => {
            let mut b = Buf(vec![0.0; (0.6 * RATE as f32) as usize]);
            strike(&mut b.0, &MATERIALS[design], 0.002, 28, 1.1, 77);
            // The knock, then a quick two-note "tik-tik" up high.
            b.motif(&[(G6, 0.03, 0.035), (B6, 0.1, 0.05)], 0.3);
            b.finish(0.85 * level)
        }
        Cue::Promote => {
            let mut b = Buf::new(0.9);
            strike(&mut b.0, &MATERIALS[design], 0.002, 60, 1.0, 91);
            b.motif(&[(G5, 0.05, 0.05), (D6, 0.12, 0.09)], 0.4);
            b.finish(0.85 * level)
        }
        Cue::Illegal => {
            // A little buzz: a soft square-ish tone (odd harmonics) with a quick flutter.
            let mut b = Buf::new(0.3);
            let len = 0.17;
            b.each(0.0, len, |t| {
                let env = (t / 0.008).min(1.0) * (1.0 - t / len).max(0.0).powf(1.3);
                let flutter = 0.75 + 0.25 * (std::f32::consts::TAU * 38.0 * t).sin();
                let f = 138.0;
                let tone: f32 = [1.0f32, 3.0, 5.0, 7.0, 9.0]
                    .iter()
                    .map(|&k| (std::f32::consts::TAU * f * k * t).sin() / k * (-(k - 1.0) * 0.18).exp())
                    .sum();
                env * flutter * tone
            });
            b.finish(0.5 * level)
        }
        Cue::Start => {
            let mut b = Buf::new(0.6);
            // "Let's go": up a fourth.
            b.motif(&[(G5, 0.0, 0.05), (C6, 0.1, 0.1)], 0.5);
            b.finish(0.6 * level)
        }
        Cue::End => {
            let mut b = Buf::new(0.7);
            // Down a fourth: settled.
            b.motif(&[(C6, 0.0, 0.06), (G5, 0.12, 0.14)], 0.5);
            b.finish(0.6 * level)
        }
        Cue::Win => {
            let mut b = Buf::new(0.8);
            // Quick up-up-up, the last one held a moment.
            b.motif(&[(C6, 0.0, 0.04), (E6, 0.08, 0.04), (G6, 0.16, 0.16)], 0.5);
            b.finish(0.7 * level)
        }
        Cue::Chapter => {
            let mut b = Buf::new(0.6);
            // "Ding-ding": a cheerful hop up a fourth.
            b.motif(&[(E6, 0.0, 0.045), (A5 + 12, 0.09, 0.11)], 0.5);
            b.finish(0.62 * level)
        }
        Cue::Complete => {
            let mut b = Buf::new(1.0);
            // "Ta-da-daaa": two pickups and a longer top note, doubled an octave up.
            b.motif(&[(G5, 0.0, 0.05), (C6, 0.1, 0.05), (E6, 0.2, 0.28), (E6 + 12, 0.2, 0.12)], 0.45);
            b.finish(0.75 * level)
        }
        Cue::Fail => {
            let mut b = Buf::new(0.7);
            // "Uh-oh": down a third, softer.
            b.motif(&[(E5, 0.0, 0.06), (C5, 0.14, 0.13)], 0.45);
            b.finish(0.55 * level)
        }
    }
}

/// A 16-bit mono WAV file holding `samples`.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

// ---------------------------------------------------------------- your own sound files

/// The design meaning "the sounds folder, with Felt for any cue it has no file for" (one past
/// the built-in designs). The app always plays this one.
pub const CUSTOM: usize = DESIGNS.len();

/// The folder your own sound files are read from: `$CHESS_SOUNDS`, or
/// `~/Library/Application Support/OpenChess/sounds`. It is outside the app and the repository,
/// so whatever is put there stays on this computer.
pub fn custom_dir() -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("CHESS_SOUNDS") {
        return Some(dir.into());
    }
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join("Library/Application Support/OpenChess/sounds"))
}

/// File names (without extension) a cue accepts, best first. The common names used by sound
/// packs are understood (move-self, move-opponent, move-check, game-start, ...).
pub fn file_names(cue: Cue) -> &'static [&'static str] {
    match cue {
        Cue::Move => &["move-self", "move"],
        Cue::MoveOpponent => &["move-opponent", "move-self", "move"],
        Cue::Capture => &["capture"],
        Cue::Castle => &["castle"],
        Cue::Check => &["move-check", "check"],
        Cue::Promote => &["promote"],
        Cue::Illegal => &["illegal"],
        Cue::Start => &["game-start", "start"],
        Cue::End => &["game-end", "end"],
        Cue::Win => &["win", "game-win"],
        Cue::Chapter => &["chapter", "notify"],
        Cue::Complete => &["lesson-complete", "complete"],
        Cue::Fail => &["fail", "game-lose"],
    }
}

const EXTENSIONS: [&str; 8] = ["wav", "mp3", "m4a", "aac", "ogg", "flac", "aiff", "caf"];

/// Your sound files for each cue that has one, as checked 16-bit WAV data. Files are converted
/// with macOS's `afconvert` (so MP3, M4A and the rest work); without it only WAV files are used.
/// Anything that doesn't convert or doesn't check out is skipped, never loaded.
pub fn read_custom(dir: &std::path::Path) -> Vec<(Cue, Vec<u8>)> {
    let afconvert = std::path::Path::new("/usr/bin/afconvert");
    let work = std::env::temp_dir().join(format!("openchess-sounds-{}", std::process::id()));
    let mut out = Vec::new();
    for cue in Cue::ALL {
        let found = file_names(cue).iter().find_map(|name| {
            EXTENSIONS.iter().map(|ext| dir.join(format!("{name}.{ext}"))).find(|p| p.is_file())
        });
        let Some(path) = found else { continue };
        let bytes = if afconvert.exists() {
            let _ = std::fs::create_dir_all(&work);
            let wav = work.join(format!("{}.wav", cue.key()));
            let ok = std::process::Command::new(afconvert)
                .args(["-f", "WAVE", "-d", "LEI16@44100"])
                .arg(&path)
                .arg(&wav)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if ok { std::fs::read(&wav).ok() } else { None }
        } else if path.extension().is_some_and(|e| e == "wav") {
            std::fs::read(&path).ok()
        } else {
            None
        };
        if let Some(bytes) = bytes.filter(|b| is_playable_wav(b)) {
            out.push((cue, bytes));
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    out
}

/// A WAV file the player can read: PCM or float, 1 or 2 channels, some audio data.
pub fn is_playable_wav(b: &[u8]) -> bool {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return false;
    }
    let (mut at, mut format_ok, mut has_data) = (12usize, false, false);
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let len = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        let body = &b[at + 8..b.len().min(at + 8 + len)];
        if id == b"fmt " && body.len() >= 16 {
            let format = u16::from_le_bytes([body[0], body[1]]);
            let channels = u16::from_le_bytes([body[2], body[3]]);
            let bits = u16::from_le_bytes([body[14], body[15]]);
            format_ok = matches!(format, 1 | 3 | 0xFFFE) && matches!(channels, 1 | 2) && matches!(bits, 8 | 16 | 24 | 32);
        }
        if id == b"data" && len > 0 {
            has_data = true;
        }
        at += 8 + len + (len & 1);
    }
    format_ok && has_data
}

// ---------------------------------------------------------------- playback

/// Every cue of every design, ready to play, plus your own files if there are any.
pub struct SoundBank {
    /// [design][cue][variant]
    sounds: Vec<Vec<Vec<Sound>>>,
    /// Move-like cues per landing square (see `square_key`): (design, cue, key) -> sound.
    positional: std::collections::HashMap<(usize, Cue, u8), Sound>,
    /// [cue]: your file for it, if there is one.
    custom: Vec<Option<Sound>>,
    /// Pitch-shifted takes of positional sounds, made on first use:
    /// (design, cue, key, pitch step) -> sound.
    pitched: std::collections::HashMap<(usize, Cue, u8, usize), Sound>,
    last_step: usize,
    take: u32,
}

/// The pitch steps a move can land at (`PITCH_STEPS[CENTRE_STEP]` is the original).
const PITCH_STEPS: [f32; 5] = [0.97, 0.985, 1.0, 1.015, 1.03];
const CENTRE_STEP: usize = 2;

/// Run a future that is already complete (sound loading is, outside the web) without an async
/// context; `None` if it would have to wait.
fn ready_now<T>(f: impl std::future::Future<Output = T>) -> Option<T> {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => Some(v),
        std::task::Poll::Pending => None,
    }
}

impl SoundBank {
    pub async fn load() -> SoundBank {
        let mut sounds = Vec::new();
        for design in 0..DESIGNS.len() {
            let mut cues = Vec::new();
            for cue in Cue::ALL {
                let mut takes = Vec::new();
                for v in 0..cue.variants() {
                    if let Ok(s) = load_sound_from_bytes(&wav(&synth(design, cue, v))).await {
                        takes.push(s);
                    }
                }
                cues.push(takes);
            }
            sounds.push(cues);
        }
        // Every square's own landing sound (mirror-image squares share one). Castling only
        // ever lands the king on the c- or g-file.
        let mut positional = std::collections::HashMap::new();
        for design in 0..DESIGNS.len() {
            for cue in [Cue::Move, Cue::MoveOpponent, Cue::Capture, Cue::Castle] {
                let keys: Vec<u8> = if cue == Cue::Castle { vec![square_key(6), square_key(2)] } else { (0..16).collect() };
                for key in keys {
                    let square = if cue == Cue::Castle { if key == square_key(6) { 6 } else { 2 } } else { key_square(key) };
                    if let Ok(s) = load_sound_from_bytes(&wav(&synth_at(design, cue, square))).await {
                        positional.insert((design, cue, key), s);
                    }
                }
            }
        }
        let mut bank = SoundBank { sounds, positional, custom: Vec::new(), pitched: std::collections::HashMap::new(), last_step: CENTRE_STEP, take: 0 };
        bank.reload_custom().await;
        bank
    }

    /// Read your sound files again (from `custom_dir`).
    pub async fn reload_custom(&mut self) {
        let mut custom: Vec<Option<Sound>> = Cue::ALL.iter().map(|_| None).collect();
        if let Some(dir) = custom_dir() {
            for (cue, bytes) in read_custom(&dir) {
                if let (Some(i), Ok(s)) = (Cue::ALL.iter().position(|&c| c == cue), load_sound_from_bytes(&bytes).await) {
                    custom[i] = Some(s);
                }
            }
        }
        self.custom = custom;
    }

    /// How many cues have a file of yours.
    pub fn custom_count(&self) -> usize {
        self.custom.iter().filter(|s| s.is_some()).count()
    }

    /// Play a cue in a design at a volume (0..1). Move-like cues sound like the square they land
    /// on (`square`). With `CUSTOM`, your file for the cue plays, or the Felt sound
    /// where you have none.
    pub fn play(&mut self, design: usize, cue: Cue, square: Option<u8>, volume: f32) {
        let i = Cue::ALL.iter().position(|&c| c == cue).unwrap_or(0);
        let params = PlaySoundParams { looped: false, volume: volume.clamp(0.0, 1.0) };
        if design == CUSTOM {
            if let Some(Some(sound)) = self.custom.get(i) {
                play_sound(sound, params);
                return;
            }
        }
        let design = if design == CUSTOM { 0 } else { design };
        if let Some(sq) = square.filter(|_| is_positional(cue)) {
            let key = square_key(sq);
            // A random pitch step, never the same as the last move's.
            self.take = self.take.wrapping_mul(1103515245).wrapping_add(12345 + sq as u32);
            let mut step = (self.take >> 16) as usize % PITCH_STEPS.len();
            if step == self.last_step {
                step = (step + 1 + (self.take >> 8) as usize % (PITCH_STEPS.len() - 1)) % PITCH_STEPS.len();
            }
            self.last_step = step;
            if step != CENTRE_STEP && !self.pitched.contains_key(&(design, cue, key, step)) {
                let square = if cue == Cue::Castle { sq } else { key_square(key) };
                let samples = synth_at_pitch(design, cue, square, PITCH_STEPS[step]);
                if let Some(Ok(s)) = ready_now(load_sound_from_bytes(&wav(&samples))) {
                    self.pitched.insert((design, cue, key, step), s);
                }
            }
            let sound = if step == CENTRE_STEP { None } else { self.pitched.get(&(design, cue, key, step)) };
            if let Some(sound) = sound.or_else(|| self.positional.get(&(design, cue, key))) {
                play_sound(sound, params);
                return;
            }
        }
        let Some(takes) = self.sounds.get(design).and_then(|d| d.get(i)).filter(|t| !t.is_empty()) else { return };
        self.take = self.take.wrapping_add(1);
        let sound = &takes[(self.take as usize * 7 + 3) % takes.len()];
        play_sound(sound, PlaySoundParams { looped: false, volume: volume.clamp(0.0, 1.0) });
    }
}

/// Write every cue of every design to `dir` as WAV files, for listening outside the app.
pub fn dump(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (d, design) in DESIGNS.iter().enumerate() {
        for (name, sq) in [("a1", 0u8), ("e4", 28), ("b7", 49), ("h5", 39)] {
            std::fs::write(dir.join(format!("{}-move-{name}.wav", design.id)), wav(&synth_at(d, Cue::Move, sq)))?;
        }
        for (i, pitch) in PITCH_STEPS.iter().enumerate() {
            std::fs::write(dir.join(format!("{}-move-e4-pitch{}.wav", design.id, i + 1)), wav(&synth_at_pitch(d, Cue::Move, 28, *pitch)))?;
        }
    }
    for (d, design) in DESIGNS.iter().enumerate() {
        for cue in Cue::ALL {
            std::fs::write(dir.join(format!("{}-{}.wav", design.id, cue.key())), wav(&synth(d, cue, 0)))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cue_is_clean() {
        for d in 0..DESIGNS.len() {
            for cue in Cue::ALL {
                for v in 0..cue.variants() {
                    let s = synth(d, cue, v);
                    let secs = s.len() as f32 / RATE as f32;
                    let peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                    let what = format!("{} {}", DESIGNS[d].id, cue.key());
                    assert!(s.iter().all(|x| x.is_finite()), "{what}: not finite");
                    assert!(peak > 0.2 && peak <= 0.95, "{what}: peak {peak}");
                    assert!(secs > 0.03 && secs < 3.0, "{what}: {secs} s");
                    // Short cues must be short: moves can come quickly one after another.
                    if matches!(cue, Cue::Move | Cue::Capture | Cue::Castle) {
                        assert!(secs < 0.45, "{what}: {secs} s");
                    }
                }
            }
        }
    }

    #[test]
    fn wav_check() {
        assert!(is_playable_wav(&wav(&synth(0, Cue::Move, 0))));
        assert!(!is_playable_wav(b"RIFF....WAVEjunk"));
        assert!(!is_playable_wav(b"ID3 an mp3 file"));
        assert!(!is_playable_wav(&wav(&[])), "no audio data");
    }

    #[test]
    fn reads_a_folder_of_files() {
        let dir = std::env::temp_dir().join(format!("openchess-custom-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("move-self.wav"), wav(&synth(0, Cue::Move, 0))).unwrap();
        std::fs::write(dir.join("capture.wav"), b"not really a wav").unwrap();
        std::fs::write(dir.join("notes.txt"), b"ignored").unwrap();
        let found: Vec<Cue> = read_custom(&dir).into_iter().map(|(c, _)| c).collect();
        // move-self also stands in for the opponent's moves; the broken capture is skipped.
        assert_eq!(found, vec![Cue::Move, Cue::MoveOpponent]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn squares_sound_different() {
        // The board is struck at a different point, so its modes mix differently.
        let corner = synth_at(0, Cue::Move, 0);
        let centre = synth_at(0, Cue::Move, 27);
        assert_ne!(corner, centre);
        // Mirror-image squares share a key; distinct ones don't.
        assert_eq!(square_key(0), square_key(63));
        assert_eq!(square_key(27), square_key(36));
        assert_ne!(square_key(0), square_key(27));
        assert!((0..64).all(|sq| square_key(sq) < 16 && square_key(key_square(square_key(sq))) == square_key(sq)));
    }

    #[test]
    fn pitch_steps_differ() {
        let low = synth_at_pitch(0, Cue::Move, 28, PITCH_STEPS[0]);
        let mid = synth_at_pitch(0, Cue::Move, 28, 1.0);
        assert_ne!(low, mid);
        assert_eq!(mid, synth_at(0, Cue::Move, 28));
        assert!(ready_now(async { 5 }) == Some(5));
    }

    #[test]
    fn variants_differ() {
        assert_ne!(synth(0, Cue::Move, 0), synth(0, Cue::Move, 1));
    }

    #[test]
    fn wav_header() {
        let w = wav(&[0.0, 0.5, -0.5]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), RATE);
    }
}
