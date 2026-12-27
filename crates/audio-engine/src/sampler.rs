//! Sampler 16 emplacements × 4 banques (Remix Decks).

use std::sync::Arc;

use crate::commands::{SampleMode, SamplerCmd};
use crate::dsp::interp::{Interp, TAPS, WINDOW_OFFSET};
use crate::dsp::{Smoothed, Svf};
use crate::fx::color_filter;
use crate::shared::Shared;
use crate::{Frame, NUM_SAMPLER_BANKS, NUM_SAMPLER_SLOTS};

/// Son chargé dans un emplacement, entièrement en mémoire.
pub struct Sample {
    pub frames: Box<[Frame]>,
    /// Tempo d'origine (0 = inconnu, pas de synchronisation possible).
    pub bpm: f64,
}

struct Slot {
    sample: Option<Arc<Sample>>,
    mode: SampleMode,
    sync: bool,
    gain: Smoothed,
    pan: Smoothed,
    filter: Smoothed,
    svf: Svf,
    pos: f64,
    playing: bool,
    /// Temps d'horloge auquel démarrer (quantification).
    pending: Option<f64>,
    env: Smoothed,
    tick: u64,
}

pub struct Sampler {
    slots: Vec<Slot>,
    bank: usize,
    quantize: f64,
    interp: Interp,
}

/// Horloge maître d'un sous-bloc.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClockRef {
    pub beat: f64,
    pub bpm: f64,
    pub beats_per_sample: f64,
}

impl Sampler {
    pub fn new(sr: f32) -> Self {
        let s = |v: f32| Smoothed::new(v, (sr * 0.008) as u32);
        let slots = (0..NUM_SAMPLER_SLOTS * NUM_SAMPLER_BANKS)
            .map(|_| Slot {
                sample: None,
                mode: SampleMode::OneShot,
                sync: false,
                gain: s(1.0),
                pan: s(0.0),
                filter: s(0.0),
                svf: Svf::new(sr),
                pos: 0.0,
                playing: false,
                pending: None,
                env: Smoothed::new(0.0, (sr * 0.003) as u32),
                tick: 0,
            })
            .collect();
        Self { slots, bank: 0, quantize: 0.0, interp: Interp::new() }
    }

    /// Remplace le son d'un emplacement et renvoie l'ancien.
    pub fn set_sample(&mut self, bank: usize, slot: usize, sample: Option<Arc<Sample>>) -> Option<Arc<Sample>> {
        let Some(s) = self.slots.get_mut(bank * NUM_SAMPLER_SLOTS + slot) else { return sample };
        s.playing = false;
        s.pending = None;
        s.env.snap(0.0);
        s.pos = 0.0;
        std::mem::replace(&mut s.sample, sample)
    }

    fn slot(&mut self, i: u8) -> Option<&mut Slot> {
        let b = self.bank * NUM_SAMPLER_SLOTS;
        if (i as usize) < NUM_SAMPLER_SLOTS { self.slots.get_mut(b + i as usize) } else { None }
    }

    pub fn command(&mut self, cmd: SamplerCmd, clock: &ClockRef) {
        let q = self.quantize;
        match cmd {
            SamplerCmd::Press { slot } => {
                let Some(s) = self.slot(slot) else { return };
                if s.sample.is_none() {
                    return;
                }
                if s.mode == SampleMode::Loop && (s.playing || s.pending.is_some()) {
                    s.playing = false;
                    s.pending = None;
                } else if q > 0.0 && clock.beats_per_sample > 0.0 {
                    let next = (clock.beat / q).ceil() * q;
                    // Tolérance : une frappe à peine en retard part tout de suite.
                    let late = clock.beat - (clock.beat / q).floor() * q;
                    if late < 0.06 { s.start() } else { s.pending = Some(next) }
                } else {
                    s.start();
                }
            }
            SamplerCmd::Release { slot } => {
                if let Some(s) = self.slot(slot).filter(|s| s.mode == SampleMode::Gate) {
                    s.playing = false;
                    s.pending = None;
                }
            }
            SamplerCmd::Stop { slot } => {
                if let Some(s) = self.slot(slot) {
                    s.playing = false;
                    s.pending = None;
                }
            }
            SamplerCmd::StopAll => {
                for s in &mut self.slots {
                    s.playing = false;
                    s.pending = None;
                }
            }
            SamplerCmd::Bank { index } => self.bank = (index as usize).min(NUM_SAMPLER_BANKS - 1),
            SamplerCmd::Mode { slot, mode } => {
                if let Some(s) = self.slot(slot) {
                    s.mode = mode;
                }
            }
            SamplerCmd::Sync { slot, on } => {
                if let Some(s) = self.slot(slot) {
                    s.sync = on;
                }
            }
            SamplerCmd::Gain { slot, value } => {
                if let Some(s) = self.slot(slot) {
                    s.gain.set(value.clamp(0.0, 2.0));
                }
            }
            SamplerCmd::Pan { slot, value } => {
                if let Some(s) = self.slot(slot) {
                    s.pan.set(value.clamp(-1.0, 1.0));
                }
            }
            SamplerCmd::Filter { slot, value } => {
                if let Some(s) = self.slot(slot) {
                    s.filter.set(value.clamp(-1.0, 1.0));
                }
            }
            SamplerCmd::Quantize { beats } => {
                self.quantize = if beats.is_finite() { beats.clamp(0.0, 16.0) as f64 } else { 0.0 }
            }
        }
    }

    pub fn render(&mut self, out: &mut [Frame], clock: &ClockRef) {
        for s in &mut self.slots {
            if s.sample.is_none() || (!s.playing && s.pending.is_none() && s.env.is_settled_at(0.0)) {
                continue;
            }
            s.render(out, clock, &self.interp);
        }
    }

    pub fn publish(&self, sh: &Shared) {
        use std::sync::atomic::Ordering::Relaxed;
        let mut mask = 0u32;
        for i in 0..NUM_SAMPLER_SLOTS {
            let s = &self.slots[self.bank * NUM_SAMPLER_SLOTS + i];
            if s.playing {
                mask |= 1 << i;
            } else if s.pending.is_some() {
                mask |= 1 << (16 + i);
            }
            let len = s.sample.as_ref().map_or(0, |x| x.frames.len());
            sh.sampler_pos[i].set(if len > 0 && s.playing { (s.pos / len as f64) as f32 } else { 0.0 });
        }
        sh.sampler_playing.store(mask, Relaxed);
        sh.sampler_bank.store(self.bank as u8, Relaxed);
    }
}

impl Slot {
    fn start(&mut self) {
        self.pos = 0.0;
        self.playing = true;
        self.pending = None;
        self.env.snap(1.0);
        self.svf.reset();
    }

    fn render(&mut self, out: &mut [Frame], clock: &ClockRef, interp: &Interp) {
        let rate = match &self.sample {
            Some(s) if self.sync && s.bpm > 0.0 && clock.bpm > 0.0 => {
                let r = clock.bpm / s.bpm;
                // Repli d'octave : jamais plus vite que ×1,41 ni plus lent que ÷1,41.
                if r > std::f64::consts::SQRT_2 {
                    r / 2.0
                } else if r < std::f64::consts::FRAC_1_SQRT_2 {
                    r * 2.0
                } else {
                    r
                }
            }
            _ => 1.0,
        };
        for (i, o) in out.iter_mut().enumerate() {
            if let Some(at) = self.pending {
                if clock.beat + i as f64 * clock.beats_per_sample >= at {
                    self.start();
                }
            }
            let Some(sample) = &self.sample else { return };
            let len = sample.frames.len();
            self.env.set(if self.playing { 1.0 } else { 0.0 });
            let e = self.env.next();
            if e == 0.0 && !self.playing {
                continue;
            }
            let ip = self.pos.floor();
            let frac = (self.pos - ip) as f32;
            let x = if frac == 0.0 {
                sample.frames.get(ip as usize).copied().unwrap_or([0.0; 2])
            } else {
                let mut w = [[0.0; 2]; TAPS];
                for (k, v) in w.iter_mut().enumerate() {
                    let j = ip as isize - WINDOW_OFFSET + k as isize;
                    let j = if self.mode == SampleMode::Loop && len > 0 { j.rem_euclid(len as isize) } else { j };
                    if j >= 0 {
                        *v = sample.frames.get(j as usize).copied().unwrap_or([0.0; 2]);
                    }
                }
                interp.eval(&w, frac, Interp::bank_for_rate(rate))
            };
            self.tick += 1;
            let y = color_filter(&mut self.svf, x, self.filter.next(), 1.5, self.tick);
            let g = self.gain.next() * e;
            let p = self.pan.next();
            o[0] += y[0] * g * (1.0 - p).min(1.0);
            o[1] += y[1] * g * (1.0 + p).min(1.0);
            self.pos += rate;
            if self.pos >= len as f64 {
                if self.mode == SampleMode::Loop && len > 0 {
                    self.pos %= len as f64;
                } else {
                    self.playing = false;
                    self.env.snap(0.0);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(i: usize) -> ClockRef {
        let bps = 2.0 / 48_000.0;
        ClockRef { beat: i as f64 * bps, bpm: 120.0, beats_per_sample: bps }
    }

    #[test]
    fn quantized_start_lands_on_the_beat() {
        let mut s = Sampler::new(48_000.0);
        s.set_sample(0, 3, Some(Arc::new(Sample { frames: vec![[1.0; 2]; 4_800].into(), bpm: 0.0 })));
        s.command(SamplerCmd::Quantize { beats: 1.0 }, &clock(0));
        s.command(SamplerCmd::Press { slot: 3 }, &clock(10_000));
        let mut first = None;
        for b in 0..400 {
            let at = 10_000 + b * 64;
            let mut buf = [[0.0; 2]; 64];
            s.render(&mut buf, &clock(at));
            if let Some(k) = buf.iter().position(|f| f[0] > 0.0) {
                first = first.or(Some(at + k));
            }
        }
        assert!((first.unwrap() as i64 - 24_000).abs() <= 1);
    }

    #[test]
    fn gate_loop_and_one_shot_modes() {
        let mut s = Sampler::new(48_000.0);
        let smp = Arc::new(Sample { frames: vec![[0.5; 2]; 1_000].into(), bpm: 0.0 });
        s.set_sample(0, 0, Some(smp));
        let c = clock(0);
        let run = |s: &mut Sampler, blocks: usize| {
            let mut last = 0.0;
            for _ in 0..blocks {
                let mut b = [[0.0; 2]; 64];
                s.render(&mut b, &c);
                last = b[63][0];
            }
            last
        };
        s.command(SamplerCmd::Press { slot: 0 }, &c);
        assert!(run(&mut s, 5) > 0.4);
        assert_eq!(run(&mut s, 20), 0.0, "le one-shot s'arrête seul");
        s.command(SamplerCmd::Mode { slot: 0, mode: SampleMode::Loop }, &c);
        s.command(SamplerCmd::Press { slot: 0 }, &c);
        assert!(run(&mut s, 100) > 0.4);
        s.command(SamplerCmd::Press { slot: 0 }, &c);
        assert_eq!(run(&mut s, 10), 0.0);
        s.command(SamplerCmd::Mode { slot: 0, mode: SampleMode::Gate }, &c);
        s.command(SamplerCmd::Press { slot: 0 }, &c);
        assert!(run(&mut s, 5) > 0.4);
        s.command(SamplerCmd::Release { slot: 0 }, &c);
        assert_eq!(run(&mut s, 5), 0.0);
        s.command(SamplerCmd::Press { slot: 200 }, &c);
    }
}
