//! Rééchantillonnage hors temps réel, à rapport rationnel exact.
//!
//! La position d'un échantillon se calcule en nombres entiers depuis le début du morceau : aucune
//! dérive possible, et deux segments calculés dans n'importe quel ordre tombent sur la même phase.

use opendeck_engine::Frame;

/// Passages par zéro de chaque côté du sinus cardinal.
const ZEROS: usize = 64;
/// Bande conservée : plate jusqu'à 20 kHz à 44,1 kHz, coupée avant le repliement.
const CUTOFF: f64 = 0.953;
const BETA: f64 = 9.5;

pub struct Resampler {
    /// Pas d'entrée et de sortie : `sortie n` se trouve à l'entrée `n * num / den`.
    num: i64,
    den: i64,
    taps: usize,
    /// `[phase][point]`, à plat.
    coef: Vec<f32>,
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-14 * sum {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let g = gcd(from.max(1), to.max(1));
        let (num, den) = (from.max(1) / g, to.max(1) / g);
        if num == den {
            return Self { num: 1, den: 1, taps: 1, coef: vec![1.0] };
        }
        // En descendant, le filtre s'élargit d'autant.
        let scale = (to as f64 / from as f64).min(1.0);
        let half = (ZEROS as f64 / scale).ceil() as usize;
        let taps = 2 * half;
        let mut coef = Vec::with_capacity(taps * den as usize);
        let norm = bessel_i0(BETA);
        for p in 0..den {
            let frac = p as f64 / den as f64;
            let row: Vec<f64> = (0..taps)
                .map(|i| {
                    let x = i as f64 - (half as f64 - 1.0) - frac;
                    let a = std::f64::consts::PI * x * scale * CUTOFF;
                    let s = if a.abs() < 1e-12 { 1.0 } else { a.sin() / a };
                    let w = (1.0 - (x / half as f64).powi(2)).max(0.0);
                    s * bessel_i0(BETA * w.sqrt()) / norm
                })
                .collect();
            let sum: f64 = row.iter().sum();
            coef.extend(row.iter().map(|c| (c / sum) as f32));
        }
        Self { num: num as i64, den: den as i64, taps, coef }
    }

    /// Écrit les trames `first..first + out.len()` de la sortie ; `src` lit l'entrée à une position absolue.
    pub fn run(&self, src: impl Fn(isize) -> Frame, first: i64, out: &mut [Frame]) {
        if self.taps == 1 {
            out.iter_mut().enumerate().for_each(|(i, o)| *o = src(first as isize + i as isize));
            return;
        }
        let Some(last) = (out.len() as i64).checked_sub(1).filter(|n| *n >= 0) else { return };
        let half = (self.taps / 2) as i64;
        let at = |n: i64| ((n * self.num).div_euclid(self.den), (n * self.num).rem_euclid(self.den) as usize);
        // Copie contiguë de l'entrée utile : la boucle interne ne fait plus que des produits.
        let base = at(first).0 - half + 1;
        let end = at(first + last).0 + half;
        let x: Vec<Frame> = (base..=end).map(|i| src(i as isize)).collect();
        for (k, o) in out.iter_mut().enumerate() {
            let (i, phase) = at(first + k as i64);
            let s = (i - half + 1 - base) as usize;
            let c = &self.coef[phase * self.taps..(phase + 1) * self.taps];
            let mut y = [0.0f32; 2];
            for (f, c) in x[s..s + self.taps].iter().zip(c) {
                y[0] += f[0] * c;
                y[1] += f[1] * c;
            }
            *o = y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, sr: u32, n: usize) -> Vec<Frame> {
        (0..n).map(|i| [(std::f64::consts::TAU * hz * i as f64 / sr as f64).sin() as f32 * 0.5; 2]).collect()
    }

    fn get(x: &[Frame]) -> impl Fn(isize) -> Frame + '_ {
        |i| usize::try_from(i).ok().and_then(|i| x.get(i)).copied().unwrap_or([0.0; 2])
    }

    #[test]
    fn matches_the_ideal_signal_at_every_rate_without_drift() {
        for sr in [48_000u32, 88_200, 96_000, 192_000] {
            for hz in [40.0, 997.0, 12_345.0, 19_000.0] {
                let x = sine(hz, sr, sr as usize * 4);
                let mut y = vec![[0.0; 2]; 44_100 * 4];
                Resampler::new(sr, 44_100).run(get(&x), 0, &mut y);
                let want = sine(hz, 44_100, y.len());
                let err = y[2_000..y.len() - 2_000].iter().zip(&want[2_000..]).map(|(a, b)| (a[0] - b[0]).abs());
                // Une dérive d'un centième d'échantillon à 19 kHz dépasserait déjà ce seuil.
                let worst = err.fold(0.0, f32::max);
                assert!(worst < 2e-4, "{sr} Hz, {hz} Hz : {worst}");
            }
        }
    }

    #[test]
    fn there_and_back_is_transparent_and_order_independent() {
        let x = sine(3_000.0, 48_000, 48_000 * 3);
        let (down, up) = (Resampler::new(48_000, 44_100), Resampler::new(44_100, 48_000));
        let mut m = vec![[0.0; 2]; 44_100 * 3];
        // Deux morceaux calculés à l'envers : même résultat qu'en une fois.
        let (a, b) = m.split_at_mut(50_001);
        down.run(get(&x), 50_001, b);
        down.run(get(&x), 0, a);
        let mut whole = vec![[0.0; 2]; m.len()];
        down.run(get(&x), 0, &mut whole);
        assert_eq!(m, whole);
        let mut y = vec![[0.0; 2]; x.len()];
        up.run(get(&m), 0, &mut y);
        let err = (4_000..x.len() - 4_000).map(|i| (x[i][0] - y[i][0]).abs()).fold(0.0, f32::max);
        assert!(err < 1e-4, "{err}");
    }

    #[test]
    fn what_cannot_be_represented_is_removed_not_folded() {
        let x = sine(23_500.0, 48_000, 96_000);
        let mut y = vec![[0.0; 2]; 88_200];
        Resampler::new(48_000, 44_100).run(get(&x), 0, &mut y);
        let peak = y[2_000..86_000].iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!(peak < 5e-5, "repliement {peak}");
    }
}
