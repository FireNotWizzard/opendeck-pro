use super::eq::{Biquad, BiquadCoef};

/// Pondération K (ITU-R BS.1770-4) recalculée pour toute fréquence d'échantillonnage.
#[derive(Clone)]
pub struct KWeight {
    shelf: Biquad,
    hp: Biquad,
}

impl KWeight {
    pub fn new(sr: f64) -> Self {
        // Paramètres analogiques équivalents aux coefficients publiés à 48 kHz.
        let (f0, g, q) = (1_681.974_450_955_533, 3.999_843_853_973_347, 0.707_175_236_955_419_6);
        let k = (std::f64::consts::PI * f0 / sr).tan();
        let vh = 10f64.powf(g / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        let shelf = BiquadCoef {
            b0: ((vh + vb * k / q + k * k) / a0) as f32,
            b1: (2.0 * (k * k - vh) / a0) as f32,
            b2: ((vh - vb * k / q + k * k) / a0) as f32,
            a1: (2.0 * (k * k - 1.0) / a0) as f32,
            a2: ((1.0 - k / q + k * k) / a0) as f32,
        };
        let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
        let k = (std::f64::consts::PI * f0 / sr).tan();
        let a0 = 1.0 + k / q + k * k;
        let hp = BiquadCoef {
            b0: 1.0,
            b1: -2.0,
            b2: 1.0,
            a1: (2.0 * (k * k - 1.0) / a0) as f32,
            a2: ((1.0 - k / q + k * k) / a0) as f32,
        };
        Self { shelf: Biquad::new(shelf), hp: Biquad::new(hp) }
    }

    #[inline(always)]
    pub fn process(&mut self, x: [f32; 2]) -> [f32; 2] {
        let y = self.shelf.process(x);
        self.hp.process(y)
    }
}

const BINS: usize = 1_000; // -70..+30 LUFS par pas de 0,1 LU

/// Mesure LUFS momentanée, court terme et intégrée (EBU R128), à mémoire constante.
pub struct Loudness {
    k: KWeight,
    block: usize,
    acc: f64,
    count: usize,
    /// Énergie des 30 derniers pas de 100 ms.
    ring: [f64; 30],
    ring_pos: usize,
    filled: usize,
    hist_count: Box<[u64]>,
    hist_energy: Box<[f64]>,
    momentary: f32,
    short_term: f32,
}

fn lufs(energy: f64) -> f32 {
    if energy <= 1e-10 { -100.0 } else { (-0.691 + 10.0 * energy.log10()) as f32 }
}

impl Loudness {
    pub fn new(sr: f32) -> Self {
        Self {
            k: KWeight::new(sr as f64),
            block: (sr * 0.1) as usize,
            acc: 0.0,
            count: 0,
            ring: [0.0; 30],
            ring_pos: 0,
            filled: 0,
            hist_count: vec![0; BINS].into_boxed_slice(),
            hist_energy: vec![0.0; BINS].into_boxed_slice(),
            momentary: -100.0,
            short_term: -100.0,
        }
    }

    pub fn reset_integrated(&mut self) {
        self.hist_count.fill(0);
        self.hist_energy.fill(0.0);
    }

    #[inline]
    pub fn push(&mut self, x: [f32; 2]) {
        let y = self.k.process(x);
        self.acc += (y[0] * y[0] + y[1] * y[1]) as f64;
        self.count += 1;
        if self.count >= self.block {
            self.ring[self.ring_pos] = self.acc / self.count as f64;
            self.ring_pos = (self.ring_pos + 1) % 30;
            self.filled = (self.filled + 1).min(30);
            self.acc = 0.0;
            self.count = 0;
            self.update();
        }
    }

    fn mean_last(&self, n: usize) -> f64 {
        let n = n.min(self.filled).max(1);
        (0..n).map(|i| self.ring[(self.ring_pos + 30 - 1 - i) % 30]).sum::<f64>() / n as f64
    }

    fn update(&mut self) {
        let m = self.mean_last(4);
        self.momentary = lufs(m);
        self.short_term = lufs(self.mean_last(30));
        if self.filled >= 4 && self.momentary > -70.0 {
            let bin = (((self.momentary + 70.0) * 10.0) as usize).min(BINS - 1);
            self.hist_count[bin] += 1;
            self.hist_energy[bin] += m;
        }
    }

    pub fn momentary(&self) -> f32 {
        self.momentary
    }

    pub fn short_term(&self) -> f32 {
        self.short_term
    }

    /// Sonie intégrée avec porte absolue (-70 LUFS) et relative (-10 LU).
    pub fn integrated(&self) -> f32 {
        let (n, e) = self.gated_from(0);
        if n == 0 {
            return -100.0;
        }
        let gate = lufs(e / n as f64) - 10.0;
        let from = ((gate + 70.0) * 10.0).max(0.0) as usize;
        let (n, e) = self.gated_from(from.min(BINS - 1));
        if n == 0 { -100.0 } else { lufs(e / n as f64) }
    }

    fn gated_from(&self, from: usize) -> (u64, f64) {
        (self.hist_count[from..].iter().sum(), self.hist_energy[from..].iter().sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(sr: f32, amp_db: f32, freq: f32) -> f32 {
        let mut l = Loudness::new(sr);
        let a = 10f32.powf(amp_db / 20.0);
        for i in 0..(sr as usize * 10) {
            let v = (std::f64::consts::TAU * freq as f64 * i as f64 / sr as f64).sin() as f32 * a;
            l.push([v, v]);
        }
        l.integrated()
    }

    #[test]
    fn ebu_tech_3341_reference_tones() {
        // Cas 1 et 2 d'EBU Tech 3341 : sinus 1 kHz stéréo à -23 et -33 dBFS.
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            assert!((measure(sr, -23.0, 1_000.0) + 23.0).abs() < 0.1, "{sr}");
            assert!((measure(sr, -33.0, 1_000.0) + 33.0).abs() < 0.1, "{sr}");
        }
    }

    #[test]
    fn relative_gate_ignores_quiet_passages() {
        // Cas 3 : 10 s à -36, 60 s à -23, 10 s à -36 dBFS doit donner -23 LUFS.
        let sr = 48_000.0;
        let mut l = Loudness::new(sr);
        let mut i = 0usize;
        for (secs, db) in [(10, -36.0f32), (60, -23.0), (10, -36.0)] {
            let a = 10f32.powf(db / 20.0);
            for _ in 0..secs * sr as usize {
                let v = (std::f64::consts::TAU * 1_000.0 * i as f64 / sr as f64).sin() as f32 * a;
                l.push([v, v]);
                i += 1;
            }
        }
        assert!((l.integrated() + 23.0).abs() < 0.1, "{}", l.integrated());
    }
}
