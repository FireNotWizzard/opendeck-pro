//! Synthétiseur « Jam » et métronome, calés sur l'horloge maître.
//!
//! Dix voix fixes, aucune allocation : l'interface envoie des notes déjà dans la gamme du morceau,
//! l'arpégiateur les rejoue sur les temps.

use std::f32::consts::TAU;

use crate::Frame;
use crate::commands::{ArpMode, JamCmd};
use crate::dsp::filter::exp_freq;
use crate::dsp::{Smoothed, Svf, SvfMode, db_to_lin};
use crate::sampler::ClockRef;
use crate::synth::Rng;

const VOICES: usize = 10;
const HELD: usize = 12;

/// Réglages d'un son. Durées en secondes, niveaux de 0 à 1.
#[derive(Clone, Copy, Debug)]
pub struct Patch {
    pub name: &'static str,
    /// Mélange dent de scie, carré, sinus.
    mix: [f32; 3],
    /// Écart entre les deux oscillateurs, en demi-tons.
    detune: f32,
    sub: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    /// Ouverture de repos du filtre, puis part ajoutée par l'enveloppe.
    cutoff: f32,
    sweep: f32,
    q: f32,
    octave: i32,
    gain: f32,
}

const fn patch(name: &'static str, mix: [f32; 3], detune: f32, sub: f32) -> Patch {
    Patch {
        name,
        mix,
        detune,
        sub,
        attack: 0.004,
        decay: 0.3,
        sustain: 0.6,
        release: 0.18,
        cutoff: 0.5,
        sweep: 0.3,
        q: 1.0,
        octave: 0,
        gain: 0.5,
    }
}

pub const PATCHES: [Patch; 8] = [
    Patch { cutoff: 0.28, sweep: 0.3, q: 2.2, octave: -2, decay: 0.22, ..patch("Basse", [0.7, 0.3, 0.0], 0.06, 0.6) },
    Patch { cutoff: 0.3, sweep: 0.05, octave: -2, sustain: 1.0, gain: 0.7, ..patch("Sub", [0.0, 0.0, 1.0], 0.0, 0.3) },
    Patch { cutoff: 0.55, sweep: 0.25, q: 1.6, sustain: 0.8, ..patch("Lead", [0.8, 0.2, 0.0], 0.12, 0.0) },
    Patch {
        sustain: 0.0,
        release: 0.25,
        cutoff: 0.38,
        sweep: 0.42,
        gain: 0.9,
        q: 1.8,
        ..patch("Pluck", [0.6, 0.4, 0.0], 0.08, 0.0)
    },
    Patch {
        attack: 0.45,
        release: 1.4,
        sustain: 0.9,
        cutoff: 0.42,
        sweep: 0.12,
        gain: 0.4,
        ..patch("Nappe", [1.0, 0.0, 0.0], 0.16, 0.2)
    },
    Patch {
        sustain: 0.0,
        decay: 0.24,
        cutoff: 0.45,
        sweep: 0.35,
        q: 1.3,
        gain: 0.55,
        ..patch("Stab", [1.0, 0.0, 0.0], 0.18, 0.0)
    },
    Patch { sustain: 1.0, release: 0.05, cutoff: 0.7, sweep: 0.0, ..patch("Orgue", [0.0, 0.25, 0.75], 12.0, 0.35) },
    Patch {
        sustain: 0.0,
        decay: 1.1,
        release: 0.9,
        cutoff: 0.8,
        sweep: 0.1,
        octave: 1,
        ..patch("Cloche", [0.0, 0.0, 1.0], 19.02, 0.0)
    },
];

#[derive(Clone, Copy)]
struct Voice {
    note: u8,
    phase: [f32; 3],
    freq: f32,
    env: f32,
    stage: Stage,
    velocity: f32,
    filter: Svf,
    age: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Off,
    Attack,
    Decay,
    Release,
}

pub struct Jam {
    sr: f32,
    voices: [Voice; VOICES],
    patch: usize,
    age: u32,
    gain: Smoothed,
    cutoff: f32,
    release: f32,
    echo: Smoothed,
    line: Box<[Frame]>,
    line_pos: usize,

    held: [(u8, u8); HELD],
    n_held: usize,
    arp: ArpMode,
    arp_beats: f64,
    arp_step: i64,
    arp_index: usize,
    arp_note: Option<u8>,
    rng: Rng,
}

/// Dent de scie adoucie à la discontinuité (PolyBLEP) : pas de repliement audible.
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

fn osc(p: f32, dt: f32, mix: &[f32; 3]) -> f32 {
    let saw = 2.0 * p - 1.0 - blep(p, dt);
    let half = (p + 0.5).fract();
    let square = if p < 0.5 { 1.0 } else { -1.0 } + blep(p, dt) - blep(half, dt);
    mix[0] * saw + mix[1] * square * 0.8 + if mix[2] > 0.0 { mix[2] * (p * TAU).sin() } else { 0.0 }
}

impl Jam {
    pub fn new(sr: f32) -> Self {
        let v = Voice {
            note: 0,
            phase: [0.0; 3],
            freq: 0.0,
            env: 0.0,
            stage: Stage::Off,
            velocity: 0.0,
            filter: Svf::new(sr),
            age: 0,
        };
        Self {
            sr,
            voices: [v; VOICES],
            patch: 0,
            age: 0,
            gain: Smoothed::new(0.5, (sr * 0.01) as u32),
            cutoff: 0.5,
            release: 0.5,
            echo: Smoothed::new(0.0, (sr * 0.02) as u32),
            line: vec![[0.0; 2]; (sr * 2.0) as usize].into_boxed_slice(),
            line_pos: 0,
            held: [(0, 0); HELD],
            n_held: 0,
            arp: ArpMode::Off,
            arp_beats: 0.25,
            arp_step: i64::MIN,
            arp_index: 0,
            arp_note: None,
            rng: Rng::new(4_177),
        }
    }

    pub fn command(&mut self, cmd: JamCmd) {
        let unit = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        match cmd {
            JamCmd::NoteOn { note, velocity } => {
                let v = (note.min(127), velocity.min(127));
                self.forget(note);
                if v.1 == 0 {
                    self.voice_off(note);
                    return;
                }
                if self.n_held < HELD {
                    // Rangées de la plus grave à la plus aiguë : l'arpège monte sans tri à chaque pas.
                    let i = self.held[..self.n_held].partition_point(|h| h.0 < v.0);
                    self.held.copy_within(i..self.n_held, i + 1);
                    self.held[i] = v;
                    self.n_held += 1;
                }
                if self.arp == ArpMode::Off {
                    self.voice_on(v.0, v.1);
                }
            }
            JamCmd::NoteOff { note } => {
                self.forget(note);
                if self.arp == ArpMode::Off {
                    self.voice_off(note);
                }
            }
            JamCmd::AllOff => {
                self.n_held = 0;
                self.arp_note = None;
                self.release_all();
            }
            JamCmd::Patch { index } => {
                self.patch = (index as usize).min(PATCHES.len() - 1);
                self.release_all();
            }
            JamCmd::Arp { mode, beats } => {
                if mode != self.arp {
                    self.release_all();
                    self.arp_note = None;
                    self.arp_index = 0;
                }
                self.arp = mode;
                self.arp_beats = if beats.is_finite() { (beats as f64).clamp(1.0 / 16.0, 4.0) } else { 0.25 };
            }
            JamCmd::Gain { db } => {
                if db.is_finite() {
                    self.gain.set(if db <= -59.0 { 0.0 } else { db_to_lin(db.clamp(-60.0, 6.0)) });
                }
            }
            JamCmd::Cutoff { value } => self.cutoff = unit(value),
            JamCmd::Release { value } => self.release = unit(value),
            JamCmd::Echo { value } => self.echo.set(unit(value)),
        }
    }

    fn forget(&mut self, note: u8) {
        if let Some(i) = self.held[..self.n_held].iter().position(|h| h.0 == note) {
            self.held.copy_within(i + 1..self.n_held, i);
            self.n_held -= 1;
        }
    }

    fn release_all(&mut self) {
        for v in &mut self.voices {
            if v.stage != Stage::Off {
                v.stage = Stage::Release;
            }
        }
    }

    fn voice_on(&mut self, note: u8, velocity: u8) {
        self.age = self.age.wrapping_add(1);
        // Même note, sinon une voix libre, sinon la plus faible : jamais de coupure franche d'une note forte.
        let i = self
            .voices
            .iter()
            .position(|v| v.note == note && v.stage != Stage::Off)
            .or_else(|| self.voices.iter().position(|v| v.stage == Stage::Off))
            .unwrap_or_else(|| {
                let rank = |v: &Voice| (v.stage != Stage::Release, v.age);
                (0..VOICES).min_by_key(|&i| rank(&self.voices[i])).unwrap_or(0)
            });
        let p = &PATCHES[self.patch];
        let v = &mut self.voices[i];
        if v.stage == Stage::Off {
            v.phase = [0.0, 0.33, 0.0];
            v.env = 0.0;
            v.filter.reset();
        }
        v.note = note;
        v.freq = 440.0 * ((note as f32 - 69.0) / 12.0 + p.octave as f32).exp2();
        v.velocity = (velocity as f32 / 127.0).sqrt();
        v.stage = Stage::Attack;
        v.age = self.age;
    }

    fn voice_off(&mut self, note: u8) {
        for v in self.voices.iter_mut().filter(|v| v.note == note && v.stage != Stage::Off) {
            v.stage = Stage::Release;
        }
    }

    /// Prochaine note de l'arpège.
    fn arp_next(&mut self) -> Option<(u8, u8)> {
        let n = self.n_held;
        if n == 0 {
            self.arp_index = 0;
            return None;
        }
        let k = self.arp_index;
        self.arp_index = self.arp_index.wrapping_add(1);
        let i = match self.arp {
            ArpMode::Off => return None,
            ArpMode::Up => k % n,
            ArpMode::Down => n - 1 - k % n,
            ArpMode::UpDown if n > 1 => {
                let c = k % (2 * n - 2);
                if c < n { c } else { 2 * n - 2 - c }
            }
            ArpMode::UpDown => 0,
            ArpMode::Random => ((self.rng.bipolar() * 0.5 + 0.5) * n as f32) as usize,
        };
        Some(self.held[i.min(n - 1)])
    }

    pub fn render(&mut self, out: &mut [Frame], clock: &ClockRef) {
        let idle = self.voices.iter().all(|v| v.stage == Stage::Off);
        if idle && self.n_held == 0 && self.echo.is_settled_at(0.0) {
            return;
        }
        // Les pas d'arpège tombent à l'échantillon près dans le bloc.
        let mut hit = usize::MAX;
        let mut cut = usize::MAX;
        if self.arp != ArpMode::Off && clock.beats_per_sample > 0.0 {
            let step = clock.beat / self.arp_beats;
            let len = out.len() as f64 * clock.beats_per_sample / self.arp_beats;
            let now = (step + len).floor() as i64;
            if now != self.arp_step {
                self.arp_step = now;
                hit = (((now as f64 - step) / len).clamp(0.0, 1.0) * out.len() as f64) as usize;
                hit = hit.min(out.len() - 1);
            }
            // Chaque note dure 60 % du pas.
            let gate = now as f64 + 0.6 - step;
            if (0.0..len).contains(&gate) {
                cut = (gate / len * out.len() as f64) as usize;
            }
        }
        let p = PATCHES[self.patch];
        let dt = 1.0 / self.sr;
        let coef = |secs: f32| 1.0 - (-dt / secs.max(0.001)).exp();
        let (decay, release) = (coef(p.decay), coef(p.release * (0.15 + self.release * 2.0) * 0.4));
        let attack = dt / p.attack;
        let ratio = (p.detune / 12.0).exp2();
        let delay = if clock.bpm > 1.0 { (45.0 / clock.bpm as f32 * self.sr) as usize } else { 1 };
        let delay = delay.clamp(1, self.line.len() - 1);
        for (k, o) in out.iter_mut().enumerate() {
            if k == cut
                && let Some(n) = self.arp_note.take()
            {
                self.voice_off(n);
            }
            if k == hit {
                if let Some(n) = self.arp_note.take() {
                    self.voice_off(n);
                }
                if let Some((n, v)) = self.arp_next() {
                    self.voice_on(n, v);
                    self.arp_note = Some(n);
                }
            }
            let mut mix = [0.0f32; 2];
            for v in self.voices.iter_mut().filter(|v| v.stage != Stage::Off) {
                match v.stage {
                    Stage::Attack => {
                        v.env += attack;
                        if v.env >= 1.0 {
                            v.env = 1.0;
                            v.stage = Stage::Decay;
                        }
                    }
                    Stage::Decay => {
                        v.env += (p.sustain - v.env) * decay;
                        if p.sustain == 0.0 && v.env < 1e-4 {
                            v.stage = Stage::Off;
                        }
                    }
                    Stage::Release => {
                        v.env -= v.env * release;
                        if v.env < 1e-4 {
                            v.stage = Stage::Off;
                        }
                    }
                    Stage::Off => {}
                }
                // Le filtre suit l'enveloppe ; ses coefficients changent toutes les 16 trames.
                if k % 16 == 0 {
                    let c = p.cutoff + p.sweep * v.env + (self.cutoff - 0.5) * 0.9;
                    v.filter.set(exp_freq(c, 60.0, 16_000.0), p.q);
                }
                let f = [v.freq * dt, v.freq * ratio * dt, v.freq * 0.5 * dt];
                let a = osc(v.phase[0], f[0].min(0.45), &p.mix);
                let b = osc(v.phase[1], f[1].min(0.45), &p.mix);
                let sub = if p.sub > 0.0 { (v.phase[2] * TAU).sin() * p.sub } else { 0.0 };
                for (ph, f) in v.phase.iter_mut().zip(f) {
                    *ph = (*ph + f.min(0.45)).fract();
                }
                let g = v.env * v.velocity * p.gain;
                let y = v.filter.process([a * 0.7 + b * 0.4 + sub, a * 0.4 + b * 0.7 + sub], SvfMode::Low);
                mix[0] += y[0] * g;
                mix[1] += y[1] * g;
            }
            // Écho à la croche pointée, croisé d'un côté à l'autre.
            let send = self.echo.next();
            let d = self.line[(self.line_pos + self.line.len() - delay) % self.line.len()];
            self.line[self.line_pos] = [mix[0] * send + d[1] * 0.55 * send, mix[1] * send + d[0] * 0.55 * send];
            self.line_pos = (self.line_pos + 1) % self.line.len();
            let g = self.gain.next() * 0.5;
            o[0] += ((mix[0] + d[0] * 0.8) * g).tanh();
            o[1] += ((mix[1] + d[1] * 0.8) * g).tanh();
        }
    }
}

/// Clic de contrôle des grilles : aigu sur le premier temps de la mesure.
pub struct Metronome {
    sr: f32,
    pos: u32,
    high: bool,
    last: i64,
}

impl Metronome {
    pub fn new(sr: f32) -> Self {
        Self { sr, pos: u32::MAX, high: false, last: i64::MIN }
    }

    pub fn render(&mut self, out: &mut [Frame], clock: &ClockRef) {
        let end = clock.beat + out.len() as f64 * clock.beats_per_sample;
        let beat = end.floor() as i64;
        let mut at = usize::MAX;
        if beat != self.last {
            self.last = beat;
            if clock.beats_per_sample > 0.0 {
                at = ((beat as f64 - clock.beat) / clock.beats_per_sample).max(0.0) as usize;
                at = at.min(out.len() - 1);
                self.high = beat.rem_euclid(4) == 0;
            }
        }
        let len = (self.sr * 0.03) as u32;
        let step = if self.high { 1_760.0 } else { 880.0 } * TAU / self.sr;
        for (k, o) in out.iter_mut().enumerate() {
            if k == at {
                self.pos = 0;
            }
            if self.pos < len {
                let t = self.pos as f32;
                let y = (t * step).sin() * (-t / (self.sr * 0.006)).exp() * 0.5;
                o[0] += y;
                o[1] += y;
                self.pos += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn run(j: &mut Jam, secs: f32, bpm: f64, from: f64) -> Vec<Frame> {
        let bps = bpm / 60.0 / SR as f64;
        let mut v = Vec::new();
        for b in 0..(secs * SR / 64.0) as usize {
            let mut buf = [[0.0; 2]; 64];
            j.render(&mut buf, &ClockRef { beat: from + (b * 64) as f64 * bps, bpm, beats_per_sample: bps });
            v.extend(buf);
        }
        v
    }

    fn rms(v: &[Frame]) -> f32 {
        (v.iter().map(|f| f[0] * f[0]).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }

    /// Fréquence dominante par autocorrélation, entre 30 et 2 000 Hz.
    fn pitch(v: &[Frame]) -> f32 {
        let x: Vec<f32> = v.iter().map(|f| f[0] + f[1]).collect();
        let n = x.len() / 2;
        let power = |l: usize| (0..n).map(|i| x[i + l] * x[i + l]).sum::<f32>();
        // Normalisée : une note qui monte ou qui s'éteint ne doit pas fausser la mesure.
        let ac = |l: usize| (0..n).map(|i| x[i] * x[i + l]).sum::<f32>() / (power(0) * power(l)).sqrt().max(1e-9);
        let best = (24..1_600).map(|l| (l, ac(l))).fold((0, 0.0f32), |a, b| if b.1 > a.1 * 1.02 { b } else { a });
        SR / best.0 as f32
    }

    #[test]
    fn every_patch_plays_in_tune_then_goes_silent() {
        for (i, p) in PATCHES.iter().enumerate() {
            let mut j = Jam::new(SR);
            j.command(JamCmd::Patch { index: i as u8 });
            j.command(JamCmd::NoteOn { note: 69, velocity: 110 });
            let on = run(&mut j, 0.6, 120.0, 0.0);
            // Les sons percussifs s'entendent au début, la nappe à la fin : on garde le meilleur moment.
            let loud = on.chunks(4_800).map(rms).fold(0.0, f32::max);
            assert!(loud > 0.02, "{} muet : {loud}", p.name);
            assert!(on.iter().all(|f| f[0].abs() < 1.0 && f[1].abs() < 1.0), "{} sature", p.name);
            // La hauteur entendue est celle demandée, à l'octave et au quintoiement voulus près.
            let r = (pitch(&on[4_800..12_000]) / 440.0).log2().rem_euclid(1.0);
            assert!(r < 0.03 || r > 0.97 || p.name == "Cloche", "{} : {r}", p.name);
            j.command(JamCmd::NoteOff { note: 69 });
            run(&mut j, 6.0, 120.0, 1.2);
            assert_eq!(rms(&run(&mut j, 0.1, 120.0, 13.2)), 0.0, "{} ne s'éteint pas", p.name);
        }
    }

    #[test]
    fn arpeggio_follows_the_clock_and_the_held_notes() {
        let mut j = Jam::new(SR);
        j.command(JamCmd::Patch { index: 3 });
        j.command(JamCmd::Arp { mode: ArpMode::Up, beats: 0.5 });
        for note in [64, 60, 67] {
            j.command(JamCmd::NoteOn { note, velocity: 100 });
        }
        let (bpm, mut notes) = (120.0, vec![]);
        let bps = bpm / 60.0 / SR as f64;
        for b in 0..4_500usize {
            let mut buf = [[0.0; 2]; 32];
            let at = (b * 32) as f64 * bps;
            j.render(&mut buf, &ClockRef { beat: at, bpm, beats_per_sample: bps });
            if let Some(n) = j.arp_note
                && notes.last().is_none_or(|l: &(u8, f64)| l.0 != n)
            {
                notes.push((n, at));
            }
        }
        let seq: Vec<u8> = notes.iter().map(|n| n.0).take(7).collect();
        assert_eq!(seq, [60, 64, 67, 60, 64, 67, 60]);
        for n in &notes {
            let off = n.1 / 0.5 - (n.1 / 0.5).round();
            assert!(off.abs() < 0.01, "note à {} temps", n.1);
        }
        j.command(JamCmd::AllOff);
        run(&mut j, 3.0, bpm, 20.0);
        assert_eq!(rms(&run(&mut j, 0.5, bpm, 40.0)), 0.0);
    }

    #[test]
    fn stealing_voices_never_breaks_the_sound() {
        let mut j = Jam::new(SR);
        j.command(JamCmd::Patch { index: 4 });
        for n in 40..70 {
            j.command(JamCmd::NoteOn { note: n, velocity: 127 });
            assert!(run(&mut j, 0.02, 128.0, n as f64).iter().all(|f| f[0].is_finite() && f[0].abs() <= 1.0));
        }
        assert_eq!(j.n_held, HELD);
    }

    #[test]
    fn metronome_ticks_on_each_beat_with_an_accent() {
        let mut m = Metronome::new(SR);
        let bps = 120.0 / 60.0 / SR as f64;
        let mut y = vec![];
        for b in 0..1_500usize {
            let mut buf = [[0.0; 2]; 64];
            m.render(&mut buf, &ClockRef { beat: (b * 64) as f64 * bps, bpm: 120.0, beats_per_sample: bps });
            y.extend(buf);
        }
        let mut starts = vec![];
        let mut quiet = 10_000;
        for (i, f) in y.iter().enumerate() {
            if f[0].abs() > 0.01 {
                if quiet > 5_000 {
                    starts.push(i);
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        assert_eq!(starts.len(), 4);
        for (i, s) in starts.iter().enumerate() {
            assert!(s.abs_diff(i * 24_000) < 8, "{starts:?}");
        }
        let zero = |a: usize| y[a..a + 480].windows(2).filter(|w| w[0][0] <= 0.0 && w[1][0] > 0.0).count();
        assert!(zero(0) > zero(24_000) + 5, "le premier temps est plus aigu");
    }
}
