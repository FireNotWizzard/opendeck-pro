use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvfMode {
    Low,
    High,
    Band,
    Notch,
}

/// Filtre à variables d'état (TPT), stable sous modulation rapide de la coupure.
#[derive(Clone, Copy, Debug)]
pub struct Svf {
    g: f32,
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    ic1: [f32; 2],
    ic2: [f32; 2],
    sr: f32,
}

impl Svf {
    pub fn new(sr: f32) -> Self {
        let mut s = Self { g: 0.0, k: 1.4, a1: 0.0, a2: 0.0, a3: 0.0, ic1: [0.0; 2], ic2: [0.0; 2], sr };
        s.set(1_000.0, 0.707);
        s
    }

    pub fn set(&mut self, freq: f32, q: f32) {
        let f = freq.clamp(10.0, self.sr * 0.48);
        self.g = (PI * f / self.sr).tan();
        self.k = 1.0 / q.clamp(0.3, 20.0);
        self.a1 = 1.0 / (1.0 + self.g * (self.g + self.k));
        self.a2 = self.g * self.a1;
        self.a3 = self.g * self.a2;
    }

    #[inline(always)]
    pub fn process(&mut self, x: [f32; 2], mode: SvfMode) -> [f32; 2] {
        let mut y = [0.0; 2];
        for c in 0..2 {
            let v3 = x[c] - self.ic2[c];
            let v1 = self.a1 * self.ic1[c] + self.a2 * v3;
            let v2 = self.ic2[c] + self.a2 * self.ic1[c] + self.a3 * v3;
            self.ic1[c] = 2.0 * v1 - self.ic1[c];
            self.ic2[c] = 2.0 * v2 - self.ic2[c];
            y[c] = match mode {
                SvfMode::Low => v2,
                SvfMode::Band => v1 * self.k,
                SvfMode::High => x[c] - self.k * v1 - v2,
                SvfMode::Notch => x[c] - self.k * v1,
            };
        }
        y
    }

    pub fn reset(&mut self) {
        self.ic1 = [0.0; 2];
        self.ic2 = [0.0; 2];
    }
}

/// Fréquence exponentielle entre `lo` et `hi` pour un réglage normalisé 0..1.
#[inline(always)]
pub fn exp_freq(t: f32, lo: f32, hi: f32) -> f32 {
    lo * (hi / lo).powf(t.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_stable_when_swept_at_audio_rate() {
        let mut f = Svf::new(44_100.0);
        let mut peak = 0f32;
        for i in 0..88_200 {
            let t = 0.5 + 0.5 * (i as f32 * 0.05).sin();
            f.set(exp_freq(t, 30.0, 18_000.0), 8.0);
            let x = if (i / 50) % 2 == 0 { 0.5 } else { -0.5 };
            let y = f.process([x, x], SvfMode::Low);
            assert!(y[0].is_finite());
            peak = peak.max(y[0].abs());
        }
        assert!(peak < 12.0);
    }
}
