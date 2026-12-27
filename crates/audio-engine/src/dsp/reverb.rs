use super::filter::{Svf, SvfMode};

const COMBS: usize = 8;
const COMB_MS: [f32; COMBS] = [25.31, 26.94, 28.96, 30.75, 32.24, 33.81, 35.31, 36.67];
const AP_MS: [f32; 4] = [12.61, 10.0, 7.73, 5.10];
const SPREAD_MS: f32 = 0.52;

struct Line {
    buf: Box<[f32]>,
    pos: usize,
}

impl Line {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)].into_boxed_slice(), pos: 0 }
    }

    #[inline(always)]
    fn read(&self) -> f32 {
        self.buf[self.pos]
    }

    #[inline(always)]
    fn write(&mut self, v: f32) {
        self.buf[self.pos] = v;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
    }
}

/// Réverbération stéréo Schroeder-Moorer (8 peignes amortis + 4 passe-tout par canal).
pub struct Reverb {
    combs: [Vec<Line>; 2],
    damp: [[f32; COMBS]; 2],
    aps: [Vec<Line>; 2],
    hp: Svf,
    pub feedback: f32,
    pub damping: f32,
    pub freeze: bool,
}

impl Reverb {
    /// `scale` agrandit la salle (1 = plaque, 1,6 = hall).
    pub fn new(sr: f32, scale: f32) -> Self {
        let mk = |ms: f32| Line::new((ms * 0.001 * sr * scale) as usize);
        let side = |off: f32| -> (Vec<Line>, Vec<Line>) {
            (COMB_MS.iter().map(|m| mk(m + off)).collect(), AP_MS.iter().map(|m| mk(m + off)).collect())
        };
        let (cl, al) = side(0.0);
        let (cr, ar) = side(SPREAD_MS);
        let mut hp = Svf::new(sr);
        hp.set(120.0, 0.707);
        Self {
            combs: [cl, cr],
            damp: [[0.0; COMBS]; 2],
            aps: [al, ar],
            hp,
            feedback: 0.84,
            damping: 0.25,
            freeze: false,
        }
    }

    #[inline]
    pub fn process(&mut self, x: [f32; 2]) -> [f32; 2] {
        let input = if self.freeze { 0.0 } else { (x[0] + x[1]) * 0.018 };
        let (fb, d) =
            if self.freeze { (1.0, 0.0) } else { (self.feedback.clamp(0.0, 0.985), self.damping.clamp(0.0, 0.95)) };
        let mut y = [0.0; 2];
        for ch in 0..2 {
            let mut s = 0.0;
            for (i, c) in self.combs[ch].iter_mut().enumerate() {
                let o = c.read();
                let lp = &mut self.damp[ch][i];
                *lp = o * (1.0 - d) + *lp * d + 1e-20;
                c.write(input + *lp * fb);
                s += o;
            }
            for a in &mut self.aps[ch] {
                let b = a.read();
                a.write(s + b * 0.5);
                s = b - s;
            }
            y[ch] = s;
        }
        self.hp.process(y, SvfMode::High)
    }

    pub fn reset(&mut self) {
        for ch in 0..2 {
            self.combs[ch].iter_mut().chain(&mut self.aps[ch]).for_each(|l| l.buf.fill(0.0));
        }
        self.damp = [[0.0; COMBS]; 2];
        self.hp.reset();
    }
}
