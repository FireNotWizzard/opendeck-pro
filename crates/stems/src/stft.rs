//! STFT à trames centrées et bords réfléchis (mêmes conventions que PyTorch), fenêtre de Hann périodique ou plate.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

pub struct Stft {
    pub n: usize,
    pub hop: usize,
    window: Vec<f32>,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
}

impl Stft {
    pub fn new(n: usize, hop: usize) -> Self {
        let hann = |i: usize| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos()) as f32;
        Self::with_window(hop, (0..n).map(hann).collect())
    }

    /// Fenêtre plate : ce qu'attendent les réseaux entraînés sans fenêtre.
    pub fn flat(n: usize, hop: usize) -> Self {
        Self::with_window(hop, vec![1.0; n])
    }

    fn with_window(hop: usize, window: Vec<f32>) -> Self {
        let (mut p, n) = (RealFftPlanner::new(), window.len());
        Self { n, hop, window, fwd: p.plan_fft_forward(n), inv: p.plan_fft_inverse(n) }
    }

    pub fn bins(&self) -> usize {
        self.n / 2 + 1
    }

    pub fn frames(&self, len: usize) -> usize {
        len / self.hop + 1
    }

    /// Appelle `f(trame, spectre)` pour chaque trame.
    pub fn forward(&self, x: &[f32], mut f: impl FnMut(usize, &[Complex32])) {
        let half = self.n / 2;
        let last = x.len() as isize - 1;
        let at = |i: isize| {
            let i = i.abs();
            let i = if i > last { 2 * last - i } else { i };
            x.get(i.max(0) as usize).copied().unwrap_or(0.0)
        };
        let mut buf = self.fwd.make_input_vec();
        let mut spec = self.fwd.make_output_vec();
        let mut scratch = self.fwd.make_scratch_vec();
        for t in 0..self.frames(x.len()) {
            let s = (t * self.hop) as isize - half as isize;
            if s >= 0 && s as usize + self.n <= x.len() {
                buf.iter_mut().zip(&x[s as usize..]).zip(&self.window).for_each(|((b, x), w)| *b = x * w);
            } else {
                buf.iter_mut().enumerate().for_each(|(i, b)| *b = at(s + i as isize) * self.window[i]);
            }
            if self.fwd.process_with_scratch(&mut buf, &mut spec, &mut scratch).is_ok() {
                f(t, &spec);
            }
        }
    }

    /// `f(trame, spectre)` remplit chaque trame ; le signal reconstruit est écrit dans `out`.
    pub fn inverse(&self, out: &mut [f32], mut f: impl FnMut(usize, &mut [Complex32])) {
        let half = self.n / 2;
        let mut acc = vec![0.0f32; out.len() + self.n];
        let mut norm = vec![0.0f32; out.len() + self.n];
        let mut spec = self.inv.make_input_vec();
        let mut buf = self.inv.make_output_vec();
        let mut scratch = self.inv.make_scratch_vec();
        for t in 0..self.frames(out.len()) {
            f(t, &mut spec);
            // Les composantes continue et de Nyquist sont réelles par définition.
            spec[0].im = 0.0;
            if let Some(l) = spec.last_mut() {
                l.im = 0.0;
            }
            if self.inv.process_with_scratch(&mut spec, &mut buf, &mut scratch).is_err() {
                continue;
            }
            let s = t * self.hop;
            for i in 0..self.n.min(acc.len() - s) {
                acc[s + i] += buf[i] * self.window[i];
                norm[s + i] += self.window[i] * self.window[i];
            }
        }
        let k = 1.0 / self.n as f32;
        for (i, o) in out.iter_mut().enumerate() {
            *o = acc[i + half] * k / norm[i + half].max(1e-6);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_is_transparent() {
        let x: Vec<f32> = (0..20_000).map(|i| ((i * i) as f32 * 1e-4).sin() * 0.7).collect();
        for s in [Stft::new(4096, 1024), Stft::new(6144, 1024), Stft::flat(4096, 1024), Stft::new(2048, 441)] {
            let n = s.n;
            let mut sp = vec![];
            s.forward(&x, |_, c| sp.push(c.to_vec()));
            let mut y = vec![0.0; x.len()];
            s.inverse(&mut y, |t, c| c.copy_from_slice(&sp[t]));
            let err = x.iter().zip(&y).take(19_000).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(err < 1e-4, "{n}: {err}");
        }
    }
}
