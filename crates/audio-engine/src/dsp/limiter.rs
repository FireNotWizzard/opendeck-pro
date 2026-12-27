/// Limiteur à anticipation : le signal ne dépasse jamais le plafond, sans écrêtage dur.
///
/// Gain cible → minimum glissant sur la fenêtre d'anticipation → relâchement exponentiel →
/// moyenne glissante de même longueur. Chaque étape ne peut que baisser le gain sous la valeur
/// requise, donc la garantie de plafond est exacte (à l'arrondi flottant près).
pub struct Limiter {
    ceiling: f32,
    look: usize,
    delay: Box<[[f32; 2]]>,
    pos: usize,
    // Minimum glissant (file monotone à capacité fixe).
    mq_val: Box<[f32]>,
    mq_idx: Box<[u64]>,
    mq_head: usize,
    mq_len: usize,
    n: u64,
    rel: f32,
    rel_coef: f32,
    box_buf: Box<[f32]>,
    box_sum: f64,
    min_gain: f32,
    pub drive: f32,
}

impl Limiter {
    pub fn new(sr: f32, ceiling_db: f32) -> Self {
        let look = ((sr * 0.004) as usize).max(8);
        Self {
            ceiling: super::db_to_lin(ceiling_db),
            look,
            delay: vec![[0.0; 2]; look].into_boxed_slice(),
            pos: 0,
            mq_val: vec![1.0; look + 1].into_boxed_slice(),
            mq_idx: vec![0; look + 1].into_boxed_slice(),
            mq_head: 0,
            mq_len: 0,
            n: 0,
            rel: 1.0,
            rel_coef: 1.0 - (-1.0 / (sr * 0.080)).exp(),
            box_buf: vec![1.0; look].into_boxed_slice(),
            box_sum: look as f64,
            min_gain: 1.0,
            drive: 1.0,
        }
    }

    pub fn latency(&self) -> usize {
        self.look
    }

    pub fn set_ceiling_db(&mut self, db: f32) {
        self.ceiling = super::db_to_lin(db.clamp(-24.0, 0.0));
    }

    #[inline]
    pub fn process(&mut self, x: [f32; 2]) -> [f32; 2] {
        let x = [super::sane(x[0]) * self.drive, super::sane(x[1]) * self.drive];
        let peak = x[0].abs().max(x[1].abs());
        let want = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };

        // Minimum glissant sur look+1 échantillons.
        let cap = self.mq_val.len();
        while self.mq_len > 0 {
            let tail = (self.mq_head + self.mq_len - 1) % cap;
            if self.mq_val[tail] >= want {
                self.mq_len -= 1;
            } else {
                break;
            }
        }
        let slot = (self.mq_head + self.mq_len) % cap;
        self.mq_val[slot] = want;
        self.mq_idx[slot] = self.n;
        self.mq_len += 1;
        while self.mq_idx[self.mq_head] + (self.look as u64) < self.n + 1 {
            self.mq_head = (self.mq_head + 1) % cap;
            self.mq_len -= 1;
        }
        let m = self.mq_val[self.mq_head];
        self.n += 1;

        self.rel = m.min(self.rel + (1.0 - self.rel) * self.rel_coef);

        self.box_sum += (self.rel - self.box_buf[self.pos]) as f64;
        self.box_buf[self.pos] = self.rel;
        let gain = (self.box_sum / self.look as f64) as f32;

        let d = self.delay[self.pos];
        self.delay[self.pos] = x;
        self.pos += 1;
        if self.pos == self.look {
            self.pos = 0;
            // Recalage périodique : supprime la dérive d'arrondi de la somme glissante.
            self.box_sum = self.box_buf.iter().map(|v| *v as f64).sum();
        }
        self.min_gain = self.min_gain.min(gain);
        let c = self.ceiling;
        [(d[0] * gain).clamp(-c, c), (d[1] * gain).clamp(-c, c)]
    }

    /// Réduction maximale (dB, ≤ 0) depuis le dernier appel.
    pub fn take_reduction_db(&mut self) -> f32 {
        let g = std::mem::replace(&mut self.min_gain, 1.0);
        super::lin_to_db(g.min(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_exceeds_ceiling_even_on_brutal_input() {
        let mut l = Limiter::new(48_000.0, -0.3);
        let ceil = super::super::db_to_lin(-0.3);
        let mut seed = 1u32;
        for i in 0..96_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 16) as f32 / 32_768.0 - 1.0;
            let burst = if (i / 4_800) % 2 == 0 { 8.0 } else { 0.1 };
            let y = l.process([noise * burst, -noise * burst]);
            assert!(y[0].abs() <= ceil && y[1].abs() <= ceil);
        }
    }

    #[test]
    fn the_hard_clamp_is_only_a_rounding_guard() {
        // Sans le clamp final, le dépassement doit rester sous 0,001 dB.
        let mut l = Limiter::new(48_000.0, -1.0);
        let c = l.ceiling;
        let mut worst = 0f32;
        for i in 0..48_000 {
            let x = (i as f32 * 0.13).sin() * if i % 7_000 < 200 { 6.0 } else { 0.9 };
            let at = l.pos;
            let d = l.delay[at];
            let _ = l.process([x, x]);
            let gain = (l.box_buf.iter().map(|v| *v as f64).sum::<f64>() / l.look as f64) as f32;
            worst = worst.max((d[0] * gain).abs() / c);
        }
        assert!(worst < 1.0002, "{worst}");
    }

    #[test]
    fn transparent_below_ceiling() {
        let mut l = Limiter::new(48_000.0, -0.3);
        let lat = l.latency();
        let src: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.05).sin() * 0.8).collect();
        for (i, &x) in src.iter().enumerate() {
            let y = l.process([x, x]);
            if i >= lat {
                assert!((y[0] - src[i - lat]).abs() < 1e-5);
            }
        }
        assert!(l.take_reduction_db() > -1e-3);
    }

    #[test]
    fn nan_input_is_neutralised() {
        let mut l = Limiter::new(48_000.0, -0.3);
        for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30] {
            for _ in 0..1000 {
                let y = l.process([x, 0.5]);
                assert!(y[0].is_finite() && y[1].is_finite());
            }
        }
    }
}
