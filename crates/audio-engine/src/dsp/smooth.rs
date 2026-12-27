/// Paramètre lissé linéairement, pour éviter clics et « zipper noise ».
#[derive(Clone, Copy, Debug)]
pub struct Smoothed {
    current: f32,
    target: f32,
    step: f32,
    remaining: u32,
    ramp: u32,
}

impl Smoothed {
    /// `ramp` : durée du lissage en échantillons.
    pub fn new(value: f32, ramp: u32) -> Self {
        Self { current: value, target: value, step: 0.0, remaining: 0, ramp: ramp.max(1) }
    }

    pub fn set(&mut self, target: f32) {
        if !target.is_finite() || target == self.target {
            return;
        }
        self.target = target;
        self.remaining = self.ramp;
        self.step = (target - self.current) / self.ramp as f32;
    }

    pub fn snap(&mut self, value: f32) {
        self.current = value;
        self.target = value;
        self.remaining = 0;
    }

    #[inline(always)]
    pub fn next(&mut self) -> f32 {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.current = if self.remaining == 0 { self.target } else { self.current + self.step };
        }
        self.current
    }

    /// Avance de `n` échantillons d'un coup (paramètres mis à jour par bloc).
    pub fn advance(&mut self, n: u32) -> f32 {
        if self.remaining > 0 {
            let k = n.min(self.remaining);
            self.remaining -= k;
            self.current = if self.remaining == 0 { self.target } else { self.current + self.step * k as f32 };
        }
        self.current
    }

    pub fn value(&self) -> f32 {
        self.current
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn is_settled(&self) -> bool {
        self.remaining == 0
    }

    pub fn is_settled_at(&self, v: f32) -> bool {
        self.remaining == 0 && self.current == v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramps_without_jumps_and_lands_exactly() {
        let mut s = Smoothed::new(0.0, 100);
        s.set(1.0);
        let mut prev = 0.0;
        for _ in 0..100 {
            let v = s.next();
            assert!((v - prev).abs() < 0.0101);
            prev = v;
        }
        assert_eq!(s.value(), 1.0);
        s.set(f32::NAN);
        assert_eq!(s.target(), 1.0);
    }
}
