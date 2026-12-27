use std::f64::consts::PI;

/// Coefficients normalisés d'un biquad.
#[derive(Clone, Copy, Debug)]
pub struct BiquadCoef {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl BiquadCoef {
    pub const IDENTITY: Self = Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    fn norm(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
        }
    }

    fn prep(freq: f64, q: f64, sr: f64) -> (f64, f64) {
        let w = 2.0 * PI * freq.clamp(5.0, sr * 0.49) / sr;
        (w.cos(), w.sin() / (2.0 * q.max(0.05)))
    }

    pub fn lowpass(freq: f64, q: f64, sr: f64) -> Self {
        let (c, a) = Self::prep(freq, q, sr);
        Self::norm((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a)
    }

    pub fn highpass(freq: f64, q: f64, sr: f64) -> Self {
        let (c, a) = Self::prep(freq, q, sr);
        Self::norm((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a)
    }

    pub fn bandpass(freq: f64, q: f64, sr: f64) -> Self {
        let (c, a) = Self::prep(freq, q, sr);
        Self::norm(a, 0.0, -a, 1.0 + a, -2.0 * c, 1.0 - a)
    }

    pub fn allpass(freq: f64, q: f64, sr: f64) -> Self {
        let (c, a) = Self::prep(freq, q, sr);
        Self::norm(1.0 - a, -2.0 * c, 1.0 + a, 1.0 + a, -2.0 * c, 1.0 - a)
    }

    pub fn peak(freq: f64, q: f64, gain_db: f64, sr: f64) -> Self {
        let (c, a) = Self::prep(freq, q, sr);
        let g = 10f64.powf(gain_db / 40.0);
        Self::norm(1.0 + a * g, -2.0 * c, 1.0 - a * g, 1.0 + a / g, -2.0 * c, 1.0 - a / g)
    }

    pub fn high_shelf(freq: f64, q: f64, gain_db: f64, sr: f64) -> Self {
        let (c, a) = Self::prep(freq, q, sr);
        let g = 10f64.powf(gain_db / 40.0);
        let s = 2.0 * g.sqrt() * a;
        Self::norm(
            g * ((g + 1.0) + (g - 1.0) * c + s),
            -2.0 * g * ((g - 1.0) + (g + 1.0) * c),
            g * ((g + 1.0) + (g - 1.0) * c - s),
            (g + 1.0) - (g - 1.0) * c + s,
            2.0 * ((g - 1.0) - (g + 1.0) * c),
            (g + 1.0) - (g - 1.0) * c - s,
        )
    }

    pub fn low_shelf(freq: f64, q: f64, gain_db: f64, sr: f64) -> Self {
        let (c, a) = Self::prep(freq, q, sr);
        let g = 10f64.powf(gain_db / 40.0);
        let s = 2.0 * g.sqrt() * a;
        Self::norm(
            g * ((g + 1.0) - (g - 1.0) * c + s),
            2.0 * g * ((g - 1.0) - (g + 1.0) * c),
            g * ((g + 1.0) - (g - 1.0) * c - s),
            (g + 1.0) + (g - 1.0) * c + s,
            -2.0 * ((g - 1.0) + (g + 1.0) * c),
            (g + 1.0) + (g - 1.0) * c - s,
        )
    }
}

/// Biquad stéréo en forme directe II transposée.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    pub coef: BiquadCoef,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl Biquad {
    pub fn new(coef: BiquadCoef) -> Self {
        Self { coef, z1: [0.0; 2], z2: [0.0; 2] }
    }

    #[inline(always)]
    pub fn process(&mut self, x: [f32; 2]) -> [f32; 2] {
        let c = &self.coef;
        let mut y = [0.0; 2];
        for ch in 0..2 {
            let v = c.b0 * x[ch] + self.z1[ch];
            self.z1[ch] = c.b1 * x[ch] - c.a1 * v + self.z2[ch];
            self.z2[ch] = c.b2 * x[ch] - c.a2 * v;
            y[ch] = v;
        }
        y
    }

    pub fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }
}

const Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Isolateur 3 bandes Linkwitz-Riley 24 dB/oct : somme plate à gain unité, coupure totale à 0.
#[derive(Clone)]
pub struct Isolator3 {
    lp1: [Biquad; 2],
    hp1: [Biquad; 2],
    lp2: [Biquad; 2],
    hp2: [Biquad; 2],
    ap2: Biquad,
}

impl Isolator3 {
    pub const LOW_HZ: f64 = 250.0;
    pub const HIGH_HZ: f64 = 2_500.0;

    pub fn new(sr: f32) -> Self {
        Self::with_crossovers(sr, Self::LOW_HZ, Self::HIGH_HZ)
    }

    pub fn with_crossovers(sr: f32, low: f64, high: f64) -> Self {
        let sr = sr as f64;
        let lp1 = Biquad::new(BiquadCoef::lowpass(low, Q, sr));
        let hp1 = Biquad::new(BiquadCoef::highpass(low, Q, sr));
        let lp2 = Biquad::new(BiquadCoef::lowpass(high, Q, sr));
        let hp2 = Biquad::new(BiquadCoef::highpass(high, Q, sr));
        // LP4 + HP4 de Linkwitz-Riley = passe-tout du second ordre à la même fréquence.
        let ap2 = Biquad::new(BiquadCoef::allpass(high, Q, sr));
        Self { lp1: [lp1; 2], hp1: [hp1; 2], lp2: [lp2; 2], hp2: [hp2; 2], ap2 }
    }

    /// Sépare une trame en `[grave, médium, aigu]`.
    #[inline(always)]
    pub fn split(&mut self, x: [f32; 2]) -> [[f32; 2]; 3] {
        let l = self.lp1[0].process(x);
        let l = self.lp1[1].process(l);
        let low = self.ap2.process(l);
        let r = self.hp1[0].process(x);
        let r = self.hp1[1].process(r);
        let m = self.lp2[0].process(r);
        let mid = self.lp2[1].process(m);
        let h = self.hp2[0].process(r);
        let high = self.hp2[1].process(h);
        [low, mid, high]
    }

    #[inline(always)]
    pub fn process(&mut self, x: [f32; 2], g: [f32; 3]) -> [f32; 2] {
        let b = self.split(x);
        [b[0][0] * g[0] + b[1][0] * g[1] + b[2][0] * g[2], b[0][1] * g[0] + b[1][1] * g[1] + b[2][1] * g[2]]
    }

    pub fn reset(&mut self) {
        for b in self.lp1.iter_mut().chain(&mut self.hp1).chain(&mut self.lp2).chain(&mut self.hp2) {
            b.reset();
        }
        self.ap2.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_db(freq: f64, g: [f32; 3]) -> f64 {
        let sr = 48_000.0;
        let mut eq = Isolator3::new(sr as f32);
        let (mut e_in, mut e_out) = (0.0, 0.0);
        for i in 0..48_000 {
            let x = (2.0 * PI * freq * i as f64 / sr).sin() as f32 * 0.5;
            let y = eq.process([x, x], g);
            if i > 9_600 {
                e_in += (x * x) as f64;
                e_out += (y[0] * y[0]) as f64;
            }
        }
        10.0 * (e_out / e_in).max(1e-15).log10()
    }

    #[test]
    fn unity_gain_is_flat() {
        for f in [30.0, 100.0, 250.0, 700.0, 2_500.0, 6_000.0, 15_000.0] {
            let g = gain_db(f, [1.0; 3]);
            assert!(g.abs() < 0.05, "{f} Hz : {g:+.3} dB");
        }
    }

    #[test]
    fn kill_removes_the_band() {
        assert!(gain_db(60.0, [0.0, 1.0, 1.0]) < -40.0);
        assert!(gain_db(800.0, [1.0, 0.0, 1.0]) < -30.0);
        assert!(gain_db(12_000.0, [1.0, 1.0, 0.0]) < -45.0);
        assert!(gain_db(800.0, [0.0, 0.0, 0.0]) < -140.0);
    }
}
