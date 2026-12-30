use std::sync::OnceLock;

/// Nombre de points de l'interpolateur sinc.
pub const TAPS: usize = 16;
const HALF: usize = TAPS / 2;
const PHASES: usize = 256;
/// Fréquences de coupure relatives : évite le repliement quand la lecture accélère.
const CUTOFFS: [f32; 5] = [0.97, 0.66, 0.48, 0.30, 0.16];

struct Table {
    /// `[coupure][phase][point]`, avec une phase supplémentaire pour l'interpolation.
    coef: Vec<[f32; TAPS]>,
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let mut coef = Vec::with_capacity(CUTOFFS.len() * (PHASES + 1));
        for fc in CUTOFFS {
            for p in 0..=PHASES {
                let frac = p as f64 / PHASES as f64;
                let mut row = [0f64; TAPS];
                for (i, c) in row.iter_mut().enumerate() {
                    let x = i as f64 - (HALF as f64 - 1.0) - frac;
                    let s = if x.abs() < 1e-9 {
                        1.0
                    } else {
                        let a = std::f64::consts::PI * x * fc as f64;
                        a.sin() / a
                    };
                    *c = s * kaiser(x / HALF as f64, 8.0);
                }
                let sum: f64 = row.iter().sum();
                coef.push(row.map(|c| (c / sum) as f32));
            }
        }
        Table { coef }
    })
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-12 * sum {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

fn kaiser(x: f64, beta: f64) -> f64 {
    if x.abs() >= 1.0 { 0.0 } else { bessel_i0(beta * (1.0 - x * x).sqrt()) / bessel_i0(beta) }
}

/// Interpolateur : référence vers une table partagée, calculée hors du thread audio.
#[derive(Clone, Copy)]
pub struct Interp {
    table: &'static Table,
}

impl Default for Interp {
    fn default() -> Self {
        Self::new()
    }
}

impl Interp {
    pub fn new() -> Self {
        Self { table: table() }
    }

    /// Choisit la table anti-repliement selon la vitesse de lecture.
    #[inline(always)]
    pub fn bank_for_rate(rate: f64) -> usize {
        let r = rate.abs();
        if r <= 1.12 {
            0
        } else if r <= 1.6 {
            1
        } else if r <= 2.4 {
            2
        } else if r <= 4.0 {
            3
        } else {
            4
        }
    }

    /// Interpole à la fraction `frac` entre `win[7]` et `win[8]`.
    #[inline(always)]
    pub fn eval(&self, win: &[[f32; 2]; TAPS], frac: f32, bank: usize) -> [f32; 2] {
        let fp = frac * PHASES as f32;
        let p = (fp as usize).min(PHASES - 1);
        let t = fp - p as f32;
        let base = bank * (PHASES + 1) + p;
        let (a, b) = (&self.table.coef[base], &self.table.coef[base + 1]);
        let (mut l, mut r) = (0.0, 0.0);
        for i in 0..TAPS {
            let c = a[i] + (b[i] - a[i]) * t;
            l += win[i][0] * c;
            r += win[i][1] * c;
        }
        [l, r]
    }
}

/// Décalage entre la partie entière de la position et le premier point de la fenêtre.
pub const WINDOW_OFFSET: isize = HALF as isize - 1;

/// Convertit un signal stéréo de `from` Hz vers `to` Hz (hors temps réel).
pub struct Resampler {
    interp: Interp,
    step: f64,
    pos: f64,
    bank: usize,
    hist: Vec<[f32; 2]>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = from as f64 / to as f64;
        Self {
            interp: Interp::new(),
            step,
            pos: WINDOW_OFFSET as f64,
            bank: Interp::bank_for_rate(step),
            hist: vec![[0.0; 2]; WINDOW_OFFSET as usize],
        }
    }

    /// Reprend au milieu d'un morceau : `frac` est la partie décimale de la position de départ, et
    /// l'entrée commence `WINDOW_OFFSET` trames avant elle.
    pub(crate) fn resumed(from: u32, to: u32, frac: f64) -> Self {
        Self { pos: WINDOW_OFFSET as f64 + frac, hist: Vec::new(), ..Self::new(from, to) }
    }

    pub fn push(&mut self, input: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        if (self.step - 1.0).abs() < 1e-12 {
            out.extend_from_slice(input);
            return;
        }
        self.hist.extend_from_slice(input);
        loop {
            let i = self.pos.floor() as usize;
            let start = i - WINDOW_OFFSET as usize;
            if start + TAPS > self.hist.len() {
                break;
            }
            let win: &[[f32; 2]; TAPS] = self.hist[start..start + TAPS].try_into().unwrap_or(&[[0.0; 2]; TAPS]);
            out.push(self.interp.eval(win, (self.pos - i as f64) as f32, self.bank));
            self.pos += self.step;
        }
        let drop = (self.pos.floor() as usize).saturating_sub(WINDOW_OFFSET as usize).min(self.hist.len());
        self.hist.drain(..drop);
        self.pos -= drop as f64;
    }

    /// Vide la mémoire du filtre en fin de fichier.
    pub fn finish(&mut self, out: &mut Vec<[f32; 2]>) {
        if (self.step - 1.0).abs() >= 1e-12 {
            self.push(&[[0.0; 2]; HALF], out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_positions_are_nearly_transparent() {
        let it = Interp::new();
        let mut win = [[0.0; 2]; TAPS];
        win[HALF - 1] = [1.0, -1.0];
        let y = it.eval(&win, 0.0, 0);
        assert!((y[0] - 1.0).abs() < 0.05);
    }

    #[test]
    fn resampling_a_sine_keeps_it_clean() {
        let (from, to) = (44_100u32, 48_000u32);
        let f = 1_000.0f64;
        let src: Vec<[f32; 2]> = (0..44_100)
            .map(|i| {
                let v = (std::f64::consts::TAU * f * i as f64 / from as f64).sin() as f32;
                [v, v]
            })
            .collect();
        let mut rs = Resampler::new(from, to);
        let mut out = Vec::new();
        for c in src.chunks(777) {
            rs.push(c, &mut out);
        }
        rs.finish(&mut out);
        assert!((out.len() as i64 - 48_000).abs() <= 2, "{}", out.len());
        let err = out[100..47_800]
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let t = (std::f64::consts::TAU * f * (i + 100) as f64 / to as f64).sin() as f32;
                (v[0] - t).abs()
            })
            .fold(0.0, f32::max);
        assert!(err < 0.002, "erreur max {err}");
    }
}
