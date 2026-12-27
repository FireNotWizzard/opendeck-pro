//! Signaux synthétiques libres de droits : percussions du séquenceur et fixtures de test.

use crate::Frame;

/// Générateur pseudo-aléatoire déterministe et sans allocation.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed | 1)
    }

    /// Bruit blanc uniforme dans [-1, 1].
    #[inline(always)]
    pub fn bipolar(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

pub const DRUM_NAMES: [&str; 8] = ["Kick", "Snare", "Clap", "Hat fermé", "Hat ouvert", "Tom", "Rim", "Cowbell"];

fn env(t: f32, decay: f32) -> f32 {
    (-t / decay).exp()
}

/// Synthétise un son de batterie (mono dupliqué en stéréo).
pub fn drum(kind: usize, sr: f32) -> Vec<Frame> {
    use std::f32::consts::TAU;
    let secs = [0.45, 0.28, 0.32, 0.07, 0.38, 0.40, 0.06, 0.28][kind.min(7)];
    let n = (secs * sr) as usize;
    let mut rng = Rng::new(7 + kind as u32 * 131);
    let (mut ph, mut ph2) = (0.0f32, 0.0f32);
    let (mut prev, mut hp) = (0.0f32, 0.0f32);
    (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let noise = rng.bipolar();
            // Passe-haut du premier ordre pour les sons bruités.
            hp = 0.75 * (hp + noise - prev);
            prev = noise;
            let mut v = match kind {
                0 => {
                    ph += TAU * (46.0 + 190.0 * env(t, 0.022)) / sr;
                    ph.sin() * env(t, 0.16) + 0.25 * hp * env(t, 0.004)
                }
                1 => {
                    ph += TAU * (185.0 + 60.0 * env(t, 0.02)) / sr;
                    0.5 * ph.sin() * env(t, 0.07) + 0.65 * hp * env(t, 0.085)
                }
                2 => {
                    let bursts = [0.0, 0.011, 0.022, 0.034];
                    let e: f32 = bursts
                        .iter()
                        .filter(|b| t >= **b)
                        .map(|b| env(t - b, if *b > 0.03 { 0.09 } else { 0.006 }))
                        .sum();
                    0.6 * hp * e
                }
                3 => 0.55 * hp * env(t, 0.016),
                4 => 0.50 * hp * env(t, 0.13),
                5 => {
                    ph += TAU * (110.0 + 70.0 * env(t, 0.05)) / sr;
                    ph.sin() * env(t, 0.13)
                }
                6 => {
                    ph += TAU * 1_720.0 / sr;
                    0.7 * ph.sin() * env(t, 0.008) + 0.2 * noise * env(t, 0.003)
                }
                _ => {
                    ph += TAU * 562.0 / sr;
                    ph2 += TAU * 845.0 / sr;
                    0.35 * (ph.sin().signum() + ph2.sin().signum()) * env(t, 0.08)
                }
            };
            // Fondu final pour éviter tout clic.
            let left = (n - i) as f32 / (0.004 * sr);
            v *= left.min(1.0) * 0.9;
            [v, v]
        })
        .collect()
}

/// Boucle rythmique de test : kick sur chaque temps, clap sur 2 et 4, charleston sur les contretemps,
/// basse et accord optionnels. `bpm` exact, premier temps à `offset` secondes.
pub fn groove(bpm: f64, secs: f64, sr: u32, offset: f64, chord: Option<&[f32]>) -> Vec<Frame> {
    let n = (secs * sr as f64) as usize;
    let mut out = vec![[0.0f32; 2]; n];
    let srf = sr as f32;
    let (kick, clap, hat) = (drum(0, srf), drum(2, srf), drum(3, srf));
    let beat = 60.0 / bpm;
    let mut add = |at: f64, s: &[Frame], g: f32| {
        let p = (at * sr as f64).round() as i64;
        for (i, f) in s.iter().enumerate() {
            let k = p + i as i64;
            if k >= 0 && (k as usize) < n {
                out[k as usize][0] += f[0] * g;
                out[k as usize][1] += f[1] * g;
            }
        }
    };
    let beats = ((secs - offset) / beat).ceil() as i64;
    for b in 0..beats {
        let at = offset + b as f64 * beat;
        add(at, &kick, if b % 4 == 0 { 0.85 } else { 0.7 });
        if b % 2 == 1 {
            add(at, &clap, 0.4);
        }
        add(at + beat * 0.5, &hat, 0.35);
    }
    if let Some(freqs) = chord {
        for (i, f) in out.iter_mut().enumerate() {
            let t = i as f32 / srf;
            if (t as f64) < offset {
                continue;
            }
            // Mise en évidence du premier temps : l'accord est rejoué à chaque mesure.
            let bar = ((t as f64 - offset) / (4.0 * beat)).fract() as f32;
            let e = 0.35 + 0.65 * (-bar * 3.0).exp();
            let v: f32 = freqs
                .iter()
                .map(|fr| {
                    let w = (std::f64::consts::TAU * *fr as f64 * i as f64 / sr as f64) % std::f64::consts::TAU;
                    (w.sin() + 0.3 * (2.0 * w).sin() + 0.12 * (3.0 * w).sin()) as f32
                })
                .sum::<f32>()
                * 0.07
                * e;
            f[0] += v;
            f[1] += v;
        }
    }
    for f in &mut out {
        f[0] = f[0].clamp(-0.99, 0.99);
        f[1] = f[1].clamp(-0.99, 0.99);
    }
    out
}

/// Écrit un WAV 16 bits (fixtures de test).
pub fn write_wav(path: &std::path::Path, sr: u32, frames: &[Frame]) -> Result<(), hound::Error> {
    let spec =
        hound::WavSpec { channels: 2, sample_rate: sr, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec)?;
    for f in frames {
        for c in f {
            w.write_sample((c.clamp(-1.0, 1.0) * 32_767.0) as i16)?;
        }
    }
    w.finalize()
}
