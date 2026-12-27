//! Vinyle timecode (DVS) : suivi de vitesse et de direction par porteuse en quadrature,
//! et position absolue pour le timecode libre OpenDeck.
//!
//! Le timecode OpenDeck est une sinusoïde stéréo (canaux déphasés de 90°) dont l'amplitude de
//! chaque cycle code un bit d'un registre à décalage (LFSR) de 20 bits : 20 cycles consécutifs
//! suffisent à retrouver la position. Les vinyles du commerce fonctionnent en mode relatif
//! (porteuse seule), leur code absolu étant propriétaire.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::Frame;
use crate::deck::DvsReading;

pub const CODE_BITS: u32 = 20;
/// Porteuse du timecode OpenDeck, en Hz à vitesse nominale.
pub const CARRIER_HZ: f64 = 1_000.0;
const LOW_AMP: f32 = 0.72;

/// LFSR maximal x^20 + x^3 + 1.
#[inline(always)]
fn lfsr_next(s: u32) -> u32 {
    let b = (s ^ (s >> 3)) & 1;
    (s >> 1) | b << (CODE_BITS - 1)
}

/// Table inverse : état du registre → numéro de cycle.
struct CodeTable {
    index: HashMap<u32, u32>,
}

fn table() -> Arc<CodeTable> {
    static T: OnceLock<Arc<CodeTable>> = OnceLock::new();
    T.get_or_init(|| {
        // 15 minutes de face suffisent : 900 000 cycles à 1 kHz.
        let n = 900_000u32;
        let mut index = HashMap::with_capacity(n as usize);
        let mut s = 1u32;
        for i in 0..n {
            index.insert(s, i);
            s = lfsr_next(s);
        }
        Arc::new(CodeTable { index })
    })
    .clone()
}

/// Génère le signal timecode OpenDeck (à graver sur CD ou presser), éventuellement à vitesse variable.
pub fn generate(sr: f64, secs: f64, speed: impl Fn(f64) -> f64) -> Vec<Frame> {
    let n = (sr * secs) as usize;
    let mut bits = Vec::with_capacity((secs * CARRIER_HZ * 2.0) as usize + 32);
    let mut s = 1u32;
    for _ in 0..bits.capacity() {
        bits.push(s & 1 == 1);
        s = lfsr_next(s);
    }
    let mut cyc = 0.0f64;
    (0..n)
        .map(|i| {
            let k = cyc.floor().max(0.0) as usize;
            let a = if bits.get(k).copied().unwrap_or(false) { 1.0 } else { LOW_AMP } * 0.5;
            let w = std::f64::consts::TAU * cyc;
            let f = [w.sin() as f32 * a, -(w.cos() as f32) * a];
            cyc += CARRIER_HZ / sr * speed(i as f64 / sr);
            f
        })
        .collect()
}

/// Même signal à vitesse nominale, produit trame par trame : de quoi écrire un long fichier sans tout garder en mémoire.
pub fn timecode(sr: f64) -> impl Iterator<Item = Frame> {
    let (mut code, mut cycle, mut i) = (1u32, 0u64, 0u64);
    std::iter::from_fn(move || {
        let cyc = i as f64 * CARRIER_HZ / sr;
        i += 1;
        while (cyc.floor() as u64) > cycle {
            code = lfsr_next(code);
            cycle += 1;
        }
        let a = if code & 1 == 1 { 1.0 } else { LOW_AMP } * 0.5;
        let w = std::f64::consts::TAU * cyc.fract();
        Some([w.sin() as f32 * a, -(w.cos() as f32) * a])
    })
}

/// Décodeur temps réel, un par deck.
pub struct TimecodeDecoder {
    sr: f64,
    carrier: f64,
    table: Arc<CodeTable>,
    prev_phase: f64,
    speed: f64,
    level: f32,
    noise_floor: f32,
    /// Calibration : gain et décalage par canal.
    gain: [f32; 2],
    dc: [f32; 2],
    // Décodage absolu
    cycle_phase: f64,
    cycle_peak: f32,
    peak_avg: f32,
    code: u32,
    code_len: u32,
    last_abs: Option<u32>,
    streak: u32,
    abs_cycles: Option<f64>,
    calibrating: Option<Calib>,
}

#[derive(Default, Clone, Copy)]
struct Calib {
    n: u32,
    sum: [f64; 2],
    sq: [f64; 2],
}

impl TimecodeDecoder {
    pub fn new(sr: f64, carrier: f64) -> Self {
        Self {
            sr,
            carrier,
            table: table(),
            prev_phase: 0.0,
            speed: 0.0,
            level: 0.0,
            noise_floor: 0.004,
            gain: [1.0; 2],
            dc: [0.0; 2],
            cycle_phase: 0.0,
            cycle_peak: 0.0,
            peak_avg: 0.0,
            code: 0,
            code_len: 0,
            last_abs: None,
            streak: 0,
            abs_cycles: None,
            calibrating: None,
        }
    }

    pub fn set_carrier(&mut self, hz: f64) {
        if hz.is_finite() {
            self.carrier = hz.clamp(200.0, 5_000.0);
        }
    }

    /// Démarre la calibration automatique (balance, décalage continu, seuil de bruit) sur une seconde.
    pub fn calibrate(&mut self) {
        self.calibrating = Some(Calib::default());
    }

    pub fn push(&mut self, input: &[Frame]) {
        let dt = 1.0 / self.sr;
        for f in input {
            if let Some(c) = &mut self.calibrating {
                c.n += 1;
                for ch in 0..2 {
                    c.sum[ch] += f[ch] as f64;
                    c.sq[ch] += (f[ch] * f[ch]) as f64;
                }
                if c.n as f64 >= self.sr {
                    let c = *c;
                    self.finish_calibration(&c);
                }
            }
            let x = (f[0] - self.dc[0]) * self.gain[0];
            let y = (f[1] - self.dc[1]) * self.gain[1];
            let mag = (x * x + y * y).sqrt();
            self.level += (mag - self.level) * 0.002;
            if self.level < self.noise_floor {
                self.speed *= 0.995;
                self.code_len = 0;
                self.abs_cycles = None;
                continue;
            }
            // Vecteur (sin, -cos) : l'angle croît quand le disque avance.
            let ph = (x as f64).atan2(-(y as f64));
            let mut d = ph - self.prev_phase;
            if d > std::f64::consts::PI {
                d -= std::f64::consts::TAU;
            } else if d < -std::f64::consts::PI {
                d += std::f64::consts::TAU;
            }
            self.prev_phase = ph;
            let cycles = d / std::f64::consts::TAU;
            let inst = cycles / (self.carrier * dt);
            self.speed += (inst - self.speed) * 0.02;
            self.track_code(cycles, mag);
        }
    }

    fn track_code(&mut self, cycles: f64, mag: f32) {
        if let Some(a) = &mut self.abs_cycles {
            *a += cycles;
        }
        if cycles <= 0.0 {
            // Lecture arrière : la position absolue continue par intégration.
            if self.speed < 0.0 {
                self.code_len = 0;
            }
            self.cycle_phase += cycles;
            return;
        }
        self.cycle_phase += cycles;
        let frac = self.prev_phase.rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
        // Échantillonne l'amplitude au milieu du cycle, loin des transitions.
        if (0.3..0.7).contains(&frac) {
            self.cycle_peak = self.cycle_peak.max(mag);
        }
        if frac < 0.25 && self.cycle_phase > 0.6 {
            self.cycle_phase = 0.0;
            let p = std::mem::replace(&mut self.cycle_peak, 0.0);
            if p <= 0.0 {
                self.code_len = 0;
                return;
            }
            self.peak_avg = if self.peak_avg == 0.0 { p } else { self.peak_avg + (p - self.peak_avg) * 0.05 };
            let bit = (p > self.peak_avg) as u32;
            self.code = (self.code >> 1) | bit << (CODE_BITS - 1);
            self.code_len = (self.code_len + 1).min(CODE_BITS + 1);
            if self.code_len > CODE_BITS {
                let hit = self.table.index.get(&self.code).copied();
                match (hit, self.last_abs) {
                    (Some(i), Some(l)) if i == l.wrapping_add(1) => self.streak += 1,
                    _ => self.streak = 0,
                }
                self.last_abs = hit;
                // Huit lectures consécutives cohérentes avant de faire confiance au code.
                if let Some(i) = hit.filter(|_| self.streak >= 8) {
                    self.abs_cycles = Some(i as f64 + CODE_BITS as f64 + frac);
                }
            }
        }
    }

    fn finish_calibration(&mut self, c: &Calib) {
        let n = c.n as f64;
        let mean = [c.sum[0] / n, c.sum[1] / n];
        let rms = [0, 1].map(|i| (c.sq[i] / n - mean[i] * mean[i]).max(0.0).sqrt());
        if rms[0] > 1e-3 && rms[1] > 1e-3 {
            let avg = (rms[0] + rms[1]) / 2.0;
            self.gain = [(avg / rms[0]) as f32, (avg / rms[1]) as f32];
            self.dc = [mean[0] as f32, mean[1] as f32];
            self.noise_floor = (avg as f32 * 0.08).max(0.001);
        }
        self.calibrating = None;
    }

    pub fn is_calibrating(&self) -> bool {
        self.calibrating.is_some()
    }

    pub fn reading(&self) -> DvsReading {
        let q = (self.level / (self.noise_floor * 6.0)).clamp(0.0, 1.0);
        DvsReading {
            speed: if q > 0.05 { self.speed } else { 0.0 },
            position: self.abs_cycles.map(|c| c / self.carrier),
            quality: q,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    #[test]
    fn lfsr_period_is_long_enough_and_unique() {
        assert_eq!(table().index.len(), 900_000);
    }

    #[test]
    fn follows_speed_and_direction() {
        for speed in [1.0, 0.92, 1.08, 0.5, 1.8, -1.0, -0.4] {
            let sig = generate(SR, 1.0, |_| speed);
            let mut d = TimecodeDecoder::new(SR, CARRIER_HZ);
            d.push(&sig);
            let r = d.reading();
            assert!((r.speed - speed).abs() < 0.01, "attendu {speed}, lu {}", r.speed);
            assert!(r.quality > 0.9);
        }
    }

    #[test]
    fn absolute_position_is_recovered() {
        let sig: Vec<Frame> = timecode(SR).take((SR * 6.0) as usize).collect();
        let mut d = TimecodeDecoder::new(SR, CARRIER_HZ);
        // L'aiguille est posée au milieu : on commence à 3 s.
        d.push(&sig[(3.0 * SR) as usize..(4.5 * SR) as usize]);
        let p = d.reading().position.expect("position absolue");
        assert!((p - 4.5).abs() < 0.003, "{p}");
    }

    #[test]
    fn survives_noise_and_unbalanced_channels() {
        let mut rng = crate::synth::Rng::new(5);
        let sig: Vec<Frame> = generate(SR, 4.0, |_| 1.0)
            .iter()
            .map(|f| [f[0] * 0.5 + 0.02 + rng.bipolar() * 0.008, f[1] * 0.62 - 0.01 + rng.bipolar() * 0.008])
            .collect();
        let mut d = TimecodeDecoder::new(SR, CARRIER_HZ);
        d.calibrate();
        d.push(&sig[..60_000]);
        assert!(!d.is_calibrating());
        d.push(&sig[60_000..]);
        let r = d.reading();
        assert!((r.speed - 1.0).abs() < 0.03, "{}", r.speed);
        assert!((r.position.expect("position") - 4.0).abs() < 0.005);
    }

    #[test]
    fn silence_means_stopped() {
        let mut d = TimecodeDecoder::new(SR, CARRIER_HZ);
        d.push(&generate(SR, 0.5, |_| 1.0));
        d.push(&vec![[0.0; 2]; 48_000]);
        let r = d.reading();
        assert_eq!(r.speed, 0.0);
        assert!(r.quality < 0.05);
    }
}
