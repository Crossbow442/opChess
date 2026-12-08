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
    Move,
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
    pub const ALL: [Cue; 12] = [
        Cue::Move,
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
            Cue::Move | Cue::Capture => 3,
            _ => 1,
        }
    }
}

pub struct Design {
    /// Saved in the settings file.
    pub id: &'static str,
    pub name: &'static str,
    pub blurb: &'static str,
}

pub const DESIGNS: [Design; 3] = [
    Design { id: "wood", name: "Wood", blurb: "Wooden pieces on a wooden board" },
    Design { id: "felt", name: "Felt", blurb: "Soft and muted, for late nights" },
    Design { id: "glass", name: "Glass", blurb: "Bright clicks and bell tones" },
];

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

    /// Decaying sine modes: the body of something struck. Each mode is (Hz, amplitude, decay s).
    fn modes(&mut self, at: f32, modes: &[(f32, f32, f32)]) {
        for &(freq, amp, decay) in modes {
            let len = decay * 7.0;
            self.each(at, len, |t| amp * (-t / decay).exp() * (std::f32::consts::TAU * freq * t).sin());
        }
    }

    /// A short burst of filtered noise: the contact click. `tone` 0..1 runs from dull to bright.
    fn burst(&mut self, at: f32, amp: f32, decay: f32, tone: f32, seed: u32) {
        let mut noise = Noise(seed | 1);
        let mut low = 0.0f32;
        self.each(at, decay * 8.0, |t| {
            let n = noise.next();
            low += (n - low) * (0.05 + 0.9 * tone * tone);
            let shaped = if tone > 0.6 { n - low * 0.6 } else { low };
            amp * (-t / decay).exp() * shaped
        });
    }

    /// A soft "pop": a sine whose pitch falls quickly, like felt on wood.
    fn pop(&mut self, at: f32, from_hz: f32, to_hz: f32, amp: f32, decay: f32) {
        let mut phase = 0.0f32;
        self.each(at, decay * 7.0, |t| {
            let f = to_hz + (from_hz - to_hz) * (-t / 0.012).exp();
            phase += std::f32::consts::TAU * f / RATE as f32;
            amp * (-t / decay).exp() * phase.sin()
        });
    }

    /// A tuned note with a few partials: (ratio, amplitude, decay s).
    fn note(&mut self, at: f32, freq: f32, amp: f32, partials: &[(f32, f32, f32)]) {
        let attack = 0.004;
        for &(ratio, a, decay) in partials {
            let f = freq * ratio;
            if f > RATE as f32 / 2.2 {
                continue;
            }
            self.each(at, decay * 6.0 + attack, |t| {
                let env = (t / attack).min(1.0) * (-t / decay).exp();
                amp * a * env * (std::f32::consts::TAU * f * t).sin()
            });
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
const C6: i32 = 84;
const E6: i32 = 88;
const G4: i32 = 67;
const A4: i32 = 69;
const F4: i32 = 65;
const B5: i32 = 83;
const D6: i32 = 86;

/// The tuned instrument each design uses for its chimes.
fn instrument(design: usize) -> &'static [(f32, f32, f32)] {
    match design {
        // Marimba: strong fundamental, a quick 4th harmonic.
        0 => &[(1.0, 1.0, 0.42), (3.93, 0.32, 0.07), (9.2, 0.08, 0.02)],
        // Kalimba: round, warm, long-ish.
        1 => &[(1.0, 1.0, 0.6), (2.01, 0.12, 0.18), (5.9, 0.05, 0.04)],
        // Glockenspiel: bright inharmonic bell.
        _ => &[(1.0, 1.0, 0.9), (2.76, 0.45, 0.32), (5.4, 0.22, 0.12), (8.93, 0.08, 0.05)],
    }
}

/// A struck piece landing on the board, in each design's voice. `v` shifts the pitch a little.
fn land(b: &mut Buf, design: usize, at: f32, v: f32, heavy: f32) {
    match design {
        0 => {
            // Wood: hollow board body plus a sharp contact click.
            let f = 1.0 + 0.04 * v - 0.12 * heavy;
            b.modes(at, &[(185.0 * f, 1.0, 0.032), (420.0 * f, 0.62, 0.019), (1040.0 * f, 0.36, 0.008), (2350.0 * f, 0.16, 0.004)]);
            b.burst(at, 0.55 + 0.2 * heavy, 0.0028, 0.45, 7 + (v * 100.0) as u32);
        }
        1 => {
            // Felt: a rounded pop with only a whisper of click.
            let f = 1.0 + 0.05 * v - 0.18 * heavy;
            b.pop(at, 290.0 * f, 150.0 * f, 1.0, 0.045 + 0.015 * heavy);
            b.burst(at, 0.12, 0.002, 0.25, 11 + (v * 100.0) as u32);
        }
        _ => {
            // Glass: a short bright click with a ringing tick.
            let f = 1.0 + 0.05 * v - 0.15 * heavy;
            b.modes(at, &[(1250.0 * f, 0.8, 0.012), (2650.0 * f, 0.55, 0.007), (4100.0 * f, 0.3, 0.004)]);
            b.burst(at, 0.7 + 0.3 * heavy, 0.0016, 0.85, 13 + (v * 100.0) as u32);
        }
    }
}

/// One piece knocking another off: a quick high clack before the landing.
fn clack(b: &mut Buf, design: usize, at: f32, v: f32) {
    match design {
        0 => {
            b.modes(at, &[(780.0, 0.5, 0.012), (1900.0, 0.4, 0.006), (3300.0, 0.25, 0.003)]);
            b.burst(at, 0.6, 0.002, 0.8, 21 + (v * 100.0) as u32);
        }
        1 => b.pop(at, 420.0, 230.0, 0.6, 0.03),
        _ => {
            b.modes(at, &[(3200.0, 0.5, 0.006), (5100.0, 0.3, 0.003)]);
            b.burst(at, 0.9, 0.0012, 0.95, 23 + (v * 100.0) as u32);
        }
    }
}

/// A run of notes on the design's instrument.
fn melody(b: &mut Buf, design: usize, at: f32, step: f32, notes: &[i32], amp: f32) {
    for (i, &n) in notes.iter().enumerate() {
        b.note(at + i as f32 * step, midi(n), amp, instrument(design));
    }
}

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
    let level = if design == 1 { 0.72 } else { 0.9 };
    match cue {
        Cue::Move => {
            let mut b = Buf::new(0.3);
            land(&mut b, design, 0.0, v, 0.0);
            b.finish(0.8 * level)
        }
        Cue::Capture => {
            let mut b = Buf::new(0.35);
            clack(&mut b, design, 0.0, v);
            land(&mut b, design, 0.028, v, 1.0);
            b.finish(0.95 * level)
        }
        Cue::Castle => {
            let mut b = Buf::new(0.4);
            land(&mut b, design, 0.0, 0.0, 0.0);
            land(&mut b, design, 0.09, -1.0, 0.3);
            b.finish(0.85 * level)
        }
        Cue::Check => {
            let mut b = Buf::new(0.6);
            land(&mut b, design, 0.0, 1.0, 0.0);
            let ping = midi(if design == 1 { C6 } else { E6 });
            b.note(0.012, ping, 0.55, instrument(design));
            b.note(0.012, ping * 1.5, 0.18, instrument(design));
            b.finish(0.85 * level)
        }
        Cue::Promote => {
            let mut b = Buf::new(0.9);
            land(&mut b, design, 0.0, 0.0, 0.0);
            melody(&mut b, design, 0.05, 0.075, &[G5, B5, D6], 0.45);
            b.finish(0.85 * level)
        }
        Cue::Illegal => {
            let mut b = Buf::new(0.35);
            // Two dull bumps, low and short: "not that one".
            b.pop(0.0, 160.0, 95.0, 1.0, 0.04);
            b.pop(0.11, 150.0, 85.0, 0.8, 0.045);
            b.burst(0.0, 0.15, 0.003, 0.1, 31);
            b.finish(0.6 * level)
        }
        Cue::Start => {
            let mut b = Buf::new(1.0);
            melody(&mut b, design, 0.0, 0.11, &[G4, C5], 0.5);
            b.finish(0.6 * level)
        }
        Cue::End => {
            let mut b = Buf::new(1.4);
            melody(&mut b, design, 0.0, 0.14, &[C5, G4], 0.5);
            b.finish(0.6 * level)
        }
        Cue::Win => {
            let mut b = Buf::new(1.6);
            melody(&mut b, design, 0.0, 0.085, &[C5, E5, G5, C6], 0.5);
            b.finish(0.7 * level)
        }
        Cue::Chapter => {
            let mut b = Buf::new(1.4);
            melody(&mut b, design, 0.0, 0.07, &[E5, G5, C6], 0.5);
            b.note(0.21, midi(E6), 0.18, instrument(design));
            b.finish(0.62 * level)
        }
        Cue::Complete => {
            let mut b = Buf::new(2.6);
            // A rising run, then the full chord rings out with a sprinkle of high sparkles.
            melody(&mut b, design, 0.0, 0.075, &[C5, E5, G5, C6, E6], 0.42);
            for n in [C5, E5, G5, C6] {
                b.note(0.42, midi(n), 0.3, instrument(design));
            }
            let mut sparkle = Noise(99);
            for i in 0..7 {
                let at = 0.5 + i as f32 * 0.11 + 0.03 * sparkle.next();
                let n = [C6, E6, G5 + 12, C6 + 12][(sparkle.next().abs() * 3.99) as usize];
                b.note(at, midi(n), 0.1, instrument(2));
            }
            b.finish(0.75 * level)
        }
        Cue::Fail => {
            let mut b = Buf::new(1.2);
            melody(&mut b, design, 0.0, 0.16, &[A4, F4], 0.45);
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

// ---------------------------------------------------------------- playback

/// Every cue of every design, ready to play.
pub struct SoundBank {
    /// [design][cue][variant]
    sounds: Vec<Vec<Vec<Sound>>>,
    take: u32,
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
        SoundBank { sounds, take: 0 }
    }

    /// Play a cue in a design at a volume (0..1).
    pub fn play(&mut self, design: usize, cue: Cue, volume: f32) {
        let i = Cue::ALL.iter().position(|&c| c == cue).unwrap_or(0);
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
