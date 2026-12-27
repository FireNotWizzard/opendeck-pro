//! Séquenceur 16 pas × 8 pistes, calé sur l'horloge maître à l'échantillon près.

use crate::Frame;
use crate::commands::PatternCmd;
use crate::dsp::{Smoothed, db_to_lin};
use crate::sampler::ClockRef;
use crate::shared::Shared;

pub const TRACKS: usize = 8;
pub const STEPS: usize = 16;
pub const PATTERNS: usize = 8;

pub type PatternData = [[[u8; STEPS]; TRACKS]; PATTERNS];

struct Voice {
    pos: usize,
    gain: f32,
    active: bool,
}

pub struct PatternPlayer {
    kit: Vec<Vec<Frame>>,
    data: Box<PatternData>,
    voices: [Voice; TRACKS],
    track_gain: [f32; TRACKS],
    gain: Smoothed,
    running: bool,
    current: usize,
    swing: f64,
    last_step: i64,
}

/// Motifs d'usine : house, breakbeat, techno, trap, puis quatre motifs vides.
pub fn factory_patterns() -> PatternData {
    let row = |s: &str| -> [u8; STEPS] {
        let mut r = [0; STEPS];
        for (d, c) in r.iter_mut().zip(s.chars()) {
            *d = match c {
                'X' => 120,
                'x' => 90,
                'o' => 55,
                _ => 0,
            };
        }
        r
    };
    let mut p = [[[0; STEPS]; TRACKS]; PATTERNS];
    p[0][0] = row("X...X...X...X...");
    p[0][2] = row("....x.......x...");
    p[0][4] = row("..x...x...x...x.");
    p[0][3] = row("o..oo..oo..oo..o");
    p[1][0] = row("X.........X.....");
    p[1][1] = row("....X..o.o..X..o");
    p[1][3] = row("x.x.x.x.x.x.x.x.");
    p[2][0] = row("X...X...X...X...");
    p[2][3] = row("..x...x...x...x.");
    p[2][6] = row("...o..o....o..o.");
    p[2][5] = row(".......o......x.");
    p[3][0] = row("X......x..X.....");
    p[3][1] = row("........X.......");
    p[3][3] = row("x.x.x.xxx.x.xxxx");
    p[3][7] = row("..............o.");
    p
}

impl PatternPlayer {
    pub fn new(sr: f32) -> Self {
        Self {
            kit: (0..TRACKS).map(|k| crate::synth::drum(k, sr)).collect(),
            data: Box::new(factory_patterns()),
            voices: std::array::from_fn(|_| Voice { pos: 0, gain: 0.0, active: false }),
            track_gain: [1.0; TRACKS],
            gain: Smoothed::new(0.7, (sr * 0.01) as u32),
            running: false,
            current: 0,
            swing: 0.0,
            last_step: i64::MIN,
        }
    }

    pub fn command(&mut self, cmd: PatternCmd, clock: &ClockRef) {
        match cmd {
            PatternCmd::Run { on } => {
                if on && !self.running {
                    // Démarre au prochain pas, sans rejouer celui en cours.
                    self.last_step = (clock.beat * 4.0 - 1e-6).floor() as i64;
                }
                self.running = on;
            }
            PatternCmd::Step { pattern, track, step, velocity } => {
                if let Some(v) = self
                    .data
                    .get_mut(pattern as usize)
                    .and_then(|p| p.get_mut(track as usize))
                    .and_then(|t| t.get_mut(step as usize))
                {
                    *v = velocity.min(127);
                }
            }
            PatternCmd::Select { pattern } => self.current = (pattern as usize).min(PATTERNS - 1),
            PatternCmd::Clear { pattern } => {
                if let Some(p) = self.data.get_mut(pattern as usize) {
                    *p = [[0; STEPS]; TRACKS];
                }
            }
            PatternCmd::Gain { db } => {
                if db.is_finite() {
                    self.gain.set(db_to_lin(db.clamp(-60.0, 6.0)));
                }
            }
            PatternCmd::Swing { value } => {
                if value.is_finite() {
                    self.swing = value.clamp(0.0, 1.0) as f64;
                }
            }
            PatternCmd::TrackGain { track, value } => {
                if (track as usize) < TRACKS && value.is_finite() {
                    self.track_gain[track as usize] = value.clamp(0.0, 2.0);
                }
            }
        }
    }

    /// Instant (en temps) du pas absolu `s`, swing compris : les pas impairs sont retardés.
    fn step_beat(&self, s: i64) -> f64 {
        s as f64 * 0.25 + if s.rem_euclid(2) == 1 { self.swing * 0.25 / 3.0 * 2.0 * 0.5 } else { 0.0 }
    }

    pub fn render(&mut self, out: &mut [Frame], clock: &ClockRef) {
        let mut offs = [(usize::MAX, 0i64); 4];
        let mut n_off = 0;
        if self.running && clock.beats_per_sample > 0.0 {
            let end = clock.beat + out.len() as f64 * clock.beats_per_sample;
            let now = (clock.beat * 4.0).floor() as i64;
            // Saut d'horloge (nouveau morceau maître) : on se recale sans rafale de pas.
            if (now - self.last_step).abs() > 3 {
                self.last_step = now - 1;
            }
            while n_off < offs.len() {
                let s = self.last_step + 1;
                let at = self.step_beat(s);
                if at >= end {
                    break;
                }
                let k = ((at - clock.beat) / clock.beats_per_sample).max(0.0) as usize;
                offs[n_off] = (k.min(out.len() - 1), s);
                n_off += 1;
                self.last_step = s;
            }
        }
        let mut next = 0;
        for (i, o) in out.iter_mut().enumerate() {
            while next < n_off && offs[next].0 <= i {
                let step = offs[next].1.rem_euclid(STEPS as i64) as usize;
                for t in 0..TRACKS {
                    let v = self.data[self.current][t][step];
                    if v > 0 {
                        self.voices[t] = Voice { pos: 0, gain: (v as f32 / 127.0).powi(2), active: true };
                    }
                }
                next += 1;
            }
            let g = self.gain.next();
            for t in 0..TRACKS {
                let v = &mut self.voices[t];
                if v.active {
                    match self.kit[t].get(v.pos) {
                        Some(f) => {
                            let g = g * v.gain * self.track_gain[t];
                            o[0] += f[0] * g;
                            o[1] += f[1] * g;
                            v.pos += 1;
                        }
                        None => v.active = false,
                    }
                }
            }
        }
    }

    pub fn publish(&self, sh: &Shared) {
        use std::sync::atomic::Ordering::Relaxed;
        sh.pattern_running.store(self.running, Relaxed);
        sh.pattern_step.store(if self.running { self.last_step.rem_euclid(STEPS as i64) as u8 } else { 255 }, Relaxed);
        sh.pattern_index.store(self.current as u8, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kicks_fall_exactly_on_beats() {
        let sr = 48_000.0;
        let mut p = PatternPlayer::new(sr);
        p.command(PatternCmd::Clear { pattern: 0 }, &ClockRef::default());
        for s in [0, 4, 8, 12] {
            p.command(PatternCmd::Step { pattern: 0, track: 0, step: s, velocity: 127 }, &ClockRef::default());
        }
        let bps = 125.0 / 60.0 / sr as f64;
        p.command(PatternCmd::Run { on: true }, &ClockRef { beat: 0.0, bpm: 125.0, beats_per_sample: bps });
        let (mut starts, mut quiet) = (Vec::new(), 1_000);
        for b in 0..1_500usize {
            let mut buf = [[0.0; 2]; 64];
            let at = b * 64;
            p.render(&mut buf, &ClockRef { beat: at as f64 * bps, bpm: 125.0, beats_per_sample: bps });
            for (k, f) in buf.iter().enumerate() {
                if f[0].abs() < 1e-6 {
                    quiet += 1;
                } else {
                    if quiet > 500 {
                        starts.push(at + k);
                    }
                    quiet = 0;
                }
            }
        }
        let period = (sr as f64 * 60.0 / 125.0) as usize;
        assert_eq!(starts.len(), 5);
        for (i, s) in starts.iter().enumerate() {
            assert!((*s as i64 - (i * period) as i64).abs() <= 2, "{starts:?}");
        }
    }
}
