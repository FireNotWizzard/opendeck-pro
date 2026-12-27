//! Transformée de Fourier à court terme et enveloppes d'attaque.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};

pub struct Stft {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    spec: Vec<Complex32>,
    scratch: Vec<Complex32>,
    pub mags: Vec<f32>,
}

impl Stft {
    pub fn new(size: usize) -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(size);
        let window =
            (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos()).collect::<Vec<_>>();
        Self {
            input: fft.make_input_vec(),
            spec: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            mags: vec![0.0; size / 2 + 1],
            fft,
            window,
        }
    }

    pub fn size(&self) -> usize {
        self.window.len()
    }

    /// Module du spectre d'une fenêtre centrée sur `center`, avec des zéros hors du signal.
    pub fn at(&mut self, x: &[f32], center: usize) -> &[f32] {
        let n = self.size();
        let start = center as isize - (n / 2) as isize;
        for i in 0..n {
            let k = start + i as isize;
            let v = if k >= 0 { x.get(k as usize).copied().unwrap_or(0.0) } else { 0.0 };
            self.input[i] = v * self.window[i];
        }
        if self.fft.process_with_scratch(&mut self.input, &mut self.spec, &mut self.scratch).is_err() {
            self.mags.fill(0.0);
            return &self.mags;
        }
        let g = 4.0 / n as f32;
        for (m, c) in self.mags.iter_mut().zip(&self.spec) {
            *m = c.norm() * g;
        }
        &self.mags
    }
}

/// Enveloppes d'attaque à cadence fixe.
pub struct Onsets {
    /// Trames d'enveloppe par seconde.
    pub rate: f64,
    pub full: Vec<f32>,
    pub low: Vec<f32>,
}

/// Flux spectral positif, large bande et grave, normalisé localement.
pub fn onsets(x: &[f32], sr: u32, cancelled: &dyn Fn() -> bool) -> Option<Onsets> {
    let hop = (sr as f64 / 187.5).round() as usize;
    let mut st = Stft::new(1_024);
    let bin = sr as f32 / 1_024.0;
    let lo = ((170.0 / bin).round() as usize).max(2);
    let hi = ((11_000.0 / bin) as usize).min(512);
    let n = x.len() / hop;
    let mut prev = vec![0.0f32; 513];
    let (mut full, mut low) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for i in 0..n {
        if i % 2_048 == 0 && cancelled() {
            return None;
        }
        let m = st.at(x, i * hop);
        let (mut f, mut l) = (0.0, 0.0);
        for k in 1..hi {
            let v = (1.0 + 200.0 * m[k]).ln();
            let d = (v - prev[k]).max(0.0);
            prev[k] = v;
            if k <= lo {
                l += d;
            }
            f += d;
        }
        full.push(f / hi as f32);
        low.push(l / lo as f32);
    }
    let rate = sr as f64 / hop as f64;
    normalize(&mut full, (rate * 0.4) as usize);
    normalize(&mut low, (rate * 0.4) as usize);
    Some(Onsets { rate, full, low })
}

/// Retire la moyenne locale puis divise par l'écart-type global.
fn normalize(e: &mut [f32], half: usize) {
    let mut acc = vec![0.0f64; e.len() + 1];
    for (i, v) in e.iter().enumerate() {
        acc[i + 1] = acc[i] + *v as f64;
    }
    let n = e.len();
    for (i, v) in e.iter_mut().enumerate() {
        let (a, b) = (i.saturating_sub(half), (i + half + 1).min(n));
        *v = (*v - ((acc[b] - acc[a]) / (b - a) as f64) as f32).max(0.0);
    }
    let var = e.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / n.max(1) as f64;
    if var > 1e-12 {
        let k = (1.0 / var.sqrt()) as f32;
        e.iter_mut().for_each(|v| *v *= k);
    }
}

/// Autocorrélation non biaisée, normalisée à 1 au décalage nul.
pub fn autocorrelation(e: &[f32], max_lag: usize) -> Vec<f32> {
    let n = (e.len() + max_lag + 1).next_power_of_two();
    let mut pl = RealFftPlanner::<f32>::new();
    let (f, b) = (pl.plan_fft_forward(n), pl.plan_fft_inverse(n));
    let mut x = f.make_input_vec();
    let mean = e.iter().sum::<f32>() / e.len().max(1) as f32;
    for (d, s) in x.iter_mut().zip(e) {
        *d = s - mean;
    }
    let mut s = f.make_output_vec();
    if f.process(&mut x, &mut s).is_err() {
        return vec![0.0; max_lag + 1];
    }
    for c in &mut s {
        *c = Complex32::new(c.norm_sqr(), 0.0);
    }
    let mut y = b.make_output_vec();
    if b.process(&mut s, &mut y).is_err() {
        return vec![0.0; max_lag + 1];
    }
    let z = y[0].max(1e-9);
    (0..=max_lag.min(n - 1))
        .map(|l| y[l] / z * (e.len() as f32 / (e.len().saturating_sub(l)).max(1) as f32).min(4.0))
        .collect()
}
