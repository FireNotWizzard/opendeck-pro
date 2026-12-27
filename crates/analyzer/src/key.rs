//! Tonalité et notations Camelot, Open Key et classique.

use serde::{Deserialize, Serialize};

use crate::spectral::Stft;

/// 0..11 = Do..Si majeur, 12..23 = Do..Si mineur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Key(pub u8);

const NAMES: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

impl Key {
    pub fn new(pc: u8, minor: bool) -> Self {
        Self(pc % 12 + if minor { 12 } else { 0 })
    }

    pub fn is_minor(self) -> bool {
        self.0 >= 12
    }

    pub fn pitch_class(self) -> u8 {
        self.0 % 12
    }

    /// Position 1..12 sur la roue Camelot ; A = mineur, B = majeur.
    pub fn camelot_number(self) -> u8 {
        // Do majeur = 8B, chaque quinte avance d'un cran ; La mineur = 8A.
        let major = if self.is_minor() { (self.pitch_class() + 3) % 12 } else { self.pitch_class() };
        (major * 7 + 7) % 12 + 1
    }

    pub fn camelot(self) -> String {
        format!("{}{}", self.camelot_number(), if self.is_minor() { 'A' } else { 'B' })
    }

    pub fn open_key(self) -> String {
        format!("{}{}", (self.camelot_number() + 4) % 12 + 1, if self.is_minor() { 'm' } else { 'd' })
    }

    pub fn classical(self) -> String {
        format!("{}{}", NAMES[self.pitch_class() as usize], if self.is_minor() { "m" } else { "" })
    }

    pub fn from_camelot(n: u8, minor: bool) -> Option<Self> {
        (0..24).map(Key).find(|k| k.camelot_number() == n && k.is_minor() == minor)
    }

    /// Accepte `8A`, `1m`, `Am`, `A minor`, `F#`, `Gb min`, `Ebmaj`…
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() {
            let n: u8 = digits.parse().ok().filter(|n| (1..=12).contains(n))?;
            return match s[digits.len()..].trim() {
                "A" | "a" => Self::from_camelot(n, true),
                "B" | "b" => Self::from_camelot(n, false),
                "m" => Self::from_camelot((n + 6) % 12 + 1, true),
                "d" => Self::from_camelot((n + 6) % 12 + 1, false),
                _ => None,
            };
        }
        let mut it = s.chars();
        let base: i32 = match it.next()?.to_ascii_uppercase() {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let rest = it.as_str();
        let (acc, rest) = match rest.chars().next() {
            Some('#' | '♯') => (1, &rest[rest.chars().next()?.len_utf8()..]),
            Some('b' | '♭') => (-1, &rest[rest.chars().next()?.len_utf8()..]),
            _ => (0, rest),
        };
        let minor = match rest.trim().to_ascii_lowercase().as_str() {
            "" | "maj" | "major" => false,
            "m" | "min" | "minor" => true,
            _ => return None,
        };
        Some(Self::new((base + acc).rem_euclid(12) as u8, minor))
    }

    /// Transposition en demi-tons.
    pub fn transposed(self, semis: i32) -> Self {
        Self::new((self.pitch_class() as i32 + semis).rem_euclid(12) as u8, self.is_minor())
    }

    /// Compatibilité harmonique 0..1 selon la distance sur la roue.
    pub fn compatibility(self, o: Key) -> f32 {
        let (a, b) = (self.camelot_number() as i32, o.camelot_number() as i32);
        let up = (b - a).rem_euclid(12);
        let same = self.is_minor() == o.is_minor();
        match (up, same) {
            (0, true) => 1.0,
            (0, false) => 0.9,
            (1 | 11, true) => 0.9,
            (1 | 11, false) => 0.6,
            // +7 crans : modulation d'un demi-ton, l'« energy boost » des DJ.
            (7, true) => 0.65,
            (2, true) => 0.55,
            (10, true) => 0.45,
            _ => 0.1,
        }
    }
}

pub struct KeyResult {
    pub key: Key,
    pub confidence: f32,
    /// Écart au diapason 440 Hz, en centièmes de demi-ton.
    pub tuning_cents: f32,
}

// Profils de Temperley (2001), issus de la littérature musicologique.
const MAJOR: [f32; 12] = [5.0, 2.0, 3.5, 2.0, 4.5, 4.0, 2.0, 4.5, 2.0, 3.5, 1.5, 4.0];
const MINOR: [f32; 12] = [5.0, 2.0, 3.5, 4.5, 2.0, 4.0, 2.0, 4.5, 3.5, 2.0, 1.5, 4.0];

fn correlate(c: &[f64; 12], p: &[f32; 12], shift: usize) -> f64 {
    let mc = c.iter().sum::<f64>() / 12.0;
    let mp = p.iter().sum::<f32>() as f64 / 12.0;
    let (mut n, mut a, mut b) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        let (x, y) = (c[(i + shift) % 12] - mc, p[i] as f64 - mp);
        n += x * y;
        a += x * x;
        b += y * y;
    }
    n / (a * b).sqrt().max(1e-12)
}

/// Pics spectraux (fréquence interpolée, amplitude compressée) entre 55 Hz et 2 kHz.
fn peaks(m: &[f32], bin: f32, out: &mut Vec<(f32, f32)>) {
    out.clear();
    let (a, b) = ((55.0 / bin) as usize, ((2_000.0 / bin) as usize).min(m.len() - 2));
    let top = m[a..b].iter().fold(0.0f32, |x, y| x.max(*y));
    if top < 1e-5 {
        return;
    }
    for k in a.max(1)..b {
        if m[k] > m[k - 1] && m[k] >= m[k + 1] && m[k] > top * 0.02 {
            let (l, c, r) = (m[k - 1].max(1e-9).ln(), m[k].ln(), m[k + 1].max(1e-9).ln());
            let d = 0.5 * (l - r) / (l - 2.0 * c + r).min(-1e-9);
            out.push(((k as f32 + d) * bin, m[k].sqrt()));
        }
    }
}

pub fn analyze(x: &[f32], sr: u32, cancelled: &dyn Fn() -> bool) -> Option<KeyResult> {
    let mut st = Stft::new(16_384);
    let bin = sr as f32 / 16_384.0;
    let hop = 8_192;
    let mut all: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut p = Vec::new();
    for i in 0..x.len() / hop {
        if i % 64 == 0 && cancelled() {
            return None;
        }
        peaks(st.at(x, i * hop), bin, &mut p);
        all.push(p.clone());
    }
    // Accordage : moyenne circulaire de l'écart au demi-ton.
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (f, a) in all.iter().flatten() {
        let t = 12.0 * (*f as f64 / 440.0).log2();
        let (s, c) = (t * std::f64::consts::TAU).sin_cos();
        re += c * *a as f64;
        im += s * *a as f64;
    }
    let tuning = if re.hypot(im) > 1e-9 { im.atan2(re) / std::f64::consts::TAU } else { 0.0 };
    let mut chroma = [0.0f64; 12];
    for f in &all {
        let mut c = [0.0f64; 12];
        for (hz, a) in f {
            let t = 12.0 * (*hz as f64 / 440.0).log2() - tuning + 9.0;
            let near = t.round();
            let w = (1.0 - (t - near).abs() * 2.0).max(0.0);
            // Les fondamentales graves portent la tonalité ; les harmoniques aigus la brouillent.
            let reg = 1.0 / (1.0 + (*hz as f64 / 900.0).powi(2));
            c[near.rem_euclid(12.0) as usize] += *a as f64 * w * reg;
        }
        let n = c.iter().fold(0.0f64, |a, b| a.max(*b));
        if n > 1e-6 {
            for (o, v) in chroma.iter_mut().zip(c) {
                *o += v / n;
            }
        }
    }
    if chroma.iter().sum::<f64>() < 1e-6 {
        return None;
    }
    let mut s: Vec<(f64, Key)> = (0..12)
        .flat_map(|k| {
            [
                (correlate(&chroma, &MAJOR, k), Key::new(k as u8, false)),
                (correlate(&chroma, &MINOR, k), Key::new(k as u8, true)),
            ]
        })
        .collect();
    s.sort_by(|a, b| b.0.total_cmp(&a.0));
    let conf = ((s[0].0 - s[1].0) * 6.0 + s[0].0 * 0.4).clamp(0.0, 1.0);
    Some(KeyResult { key: s[0].1, confidence: conf as f32, tuning_cents: (tuning * 100.0) as f32 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notations_agree_with_reference_table() {
        for (name, cam, open) in [
            ("C", "8B", "1d"),
            ("Am", "8A", "1m"),
            ("G", "9B", "2d"),
            ("Em", "9A", "2m"),
            ("F#", "2B", "7d"),
            ("Ebm", "2A", "7m"),
            ("Db", "3B", "8d"),
            ("F", "7B", "12d"),
            ("Bbm", "3A", "8m"),
            ("Abm", "1A", "6m"),
            ("B", "1B", "6d"),
        ] {
            let k = Key::parse(name).unwrap();
            assert_eq!((k.camelot().as_str(), k.open_key().as_str()), (cam, open), "{name}");
            assert_eq!(Key::parse(cam), Some(k));
            assert_eq!(Key::parse(open), Some(k));
            assert_eq!(k.classical(), name);
        }
        assert_eq!(Key::parse("Gb minor"), Key::parse("F#m"));
        for bad in ["", "13A", "H", "0B", "8C", "Cx", "é"] {
            assert_eq!(Key::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn neighbours_on_the_wheel_are_compatible() {
        let k = |s| Key::parse(s).unwrap();
        assert_eq!(k("8A").compatibility(k("8A")), 1.0);
        assert!(k("8A").compatibility(k("9A")) > 0.8 && k("8A").compatibility(k("8B")) > 0.8);
        assert!(k("8A").compatibility(k("3A")) > 0.6, "energy boost +7");
        assert!(k("8A").compatibility(k("2B")) < 0.2);
        assert_eq!(k("8A").transposed(1), k("3A"));
    }
}
