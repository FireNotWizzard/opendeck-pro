//! Séparation sans réseau de neurones : percussif/harmonique par filtres médians, puis voix par
//! position centrale et registre. Les masques totalisent 1 dans chaque case temps-fréquence.

use std::sync::atomic::{AtomicBool, Ordering};

use opendeck_engine::Frame;
use opendeck_engine::stemset::{BASS, DRUMS, MELODY, VOCALS};
use realfft::num_complex::Complex32;

use crate::schedule::{Model, StemBlock};
use crate::stft::Stft;
use crate::{Result, StemError};

const N: usize = 4_096;
const HOP: usize = 1_024;
/// Demi-largeur des médianes, en trames et en cases.
const HALF: usize = 8;

pub struct Lite {
    stft: Stft,
}

impl Default for Lite {
    fn default() -> Self {
        Self::new()
    }
}

fn median(v: &mut [f32]) -> f32 {
    let m = v.len() / 2;
    *v.select_nth_unstable_by(m, f32::total_cmp).1
}

fn smoothstep(x: f32, a: f32, b: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Lite {
    pub fn new() -> Self {
        Self { stft: Stft::new(N, HOP) }
    }

    /// Répartit `input` ; avec `vocals = false`, la voix est laissée dans la mélodie.
    pub(crate) fn split(&self, input: &[Frame], out: &mut StemBlock, vocals: bool, cancel: &AtomicBool) -> Result<()> {
        let (bins, frames) = (self.stft.bins(), self.stft.frames(input.len()));
        let mut spec = [vec![Complex32::default(); bins * frames], vec![Complex32::default(); bins * frames]];
        for ch in 0..2 {
            let x: Vec<f32> = input.iter().map(|f| f[ch]).collect();
            let s = &mut spec[ch];
            self.stft.forward(&x, |t, c| s[t * bins..(t + 1) * bins].copy_from_slice(c));
        }
        let mag: Vec<f32> = spec[0].iter().zip(&spec[1]).map(|(l, r)| (l.norm_sqr() + r.norm_sqr()).sqrt()).collect();
        // Quatre masques : voix, batterie, basse, mélodie.
        let mut mask = vec![[0.0f32; 4]; bins * frames];
        let hz = 44_100.0 / N as f32;
        let mut w = [0.0f32; 2 * HALF + 1];
        for t in 0..frames {
            if t % 16 == 0 && cancel.load(Ordering::Relaxed) {
                return Err(StemError::Cancelled);
            }
            for b in 0..bins {
                let i = t * bins + b;
                if mag[i] < 1e-7 {
                    mask[i] = [0.0, 0.0, 0.0, 1.0];
                    continue;
                }
                for (k, x) in w.iter_mut().enumerate() {
                    let u = (t + k).saturating_sub(HALF).min(frames - 1);
                    *x = mag[u * bins + b];
                }
                let harm = median(&mut w);
                for (k, x) in w.iter_mut().enumerate() {
                    *x = mag[t * bins + (b + k).saturating_sub(HALF).min(bins - 1)];
                }
                let perc = median(&mut w);
                let f = b as f32 * hz;
                let (h2, p2) = (harm * harm, perc * perc);
                // Dans le grave une grosse caisse est aussi étroite qu'une note : seul le temps la distingue.
                let excess = 1.0 - (harm / mag[i]).min(1.0).powi(2);
                let drums = (p2 / (h2 + p2 + 1e-12)).max(excess * (1.0 - smoothstep(f, 150.0, 400.0)));
                let rest = 1.0 - drums;
                let bass = rest * (1.0 - smoothstep(f, 150.0, 280.0));
                let left = rest - bass;
                let voice = if vocals {
                    let (l, r) = (spec[0][i], spec[1][i]);
                    let centre = (2.0 * (l * r.conj()).re / (l.norm_sqr() + r.norm_sqr() + 1e-12)).max(0.0);
                    let band = smoothstep(f, 180.0, 320.0) * (1.0 - smoothstep(f, 7_000.0, 11_000.0));
                    left * centre.powi(6) * band
                } else {
                    0.0
                };
                mask[i] = [voice, drums, bass, left - voice];
            }
        }
        let mut y = vec![0.0f32; input.len()];
        for (m, stem) in [VOCALS, DRUMS, BASS, MELODY].into_iter().enumerate() {
            if stem == VOCALS && !vocals {
                continue;
            }
            for ch in 0..2 {
                self.stft.inverse(&mut y, |t, c| {
                    for (b, c) in c.iter_mut().enumerate() {
                        *c = spec[ch][t * bins + b] * mask[t * bins + b][m];
                    }
                });
                out[stem].iter_mut().zip(&y).for_each(|(o, y)| o[ch] = *y);
            }
        }
        Ok(())
    }
}

impl Model for Lite {
    fn rate(&self) -> u32 {
        44_100
    }
    fn segment(&self) -> usize {
        1 << 18
    }
    fn margin(&self) -> usize {
        N + HALF * HOP
    }
    fn backend(&self) -> &str {
        "dsp"
    }
    fn run(&mut self, input: &[Frame], out: &mut StemBlock, cancel: &AtomicBool) -> Result<()> {
        self.split(input, out, true, cancel)
    }
}
