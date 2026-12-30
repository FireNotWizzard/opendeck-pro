//! Où l'on chante dans un morceau : des plages de temps, d'après le stem de voix s'il existe, sinon estimées.

use opendeck_engine::Frame;

use crate::spectral::Stft;

/// Mesures par seconde des enveloppes.
const RATE: usize = 40;
/// Fenêtre d'estimation : quatre secondes, la durée d'un vers.
const WINDOW: usize = 4 * RATE;

/// Plages `[début, fin]` en secondes, dans l'ordre et sans recouvrement.
pub type Spans = Vec<[f32; 2]>;

/// Seuils haut et bas, puis trous comblés et miettes retirées.
fn spans(score: &[f32], step: f32, on: f32, off: f32) -> Spans {
    let mut v: Spans = vec![];
    let mut open: Option<usize> = None;
    for (i, s) in score.iter().chain([&0.0]).enumerate() {
        match open {
            None if *s >= on => open = Some(i),
            Some(a) if *s < off => {
                let (a, b) = (a as f32 * step, i as f32 * step);
                match v.last_mut() {
                    Some(l) if a - l[1] < 1.0 => l[1] = b,
                    _ => v.push([a, b]),
                }
                open = None;
            }
            _ => {}
        }
    }
    v.retain(|s| s[1] - s[0] >= 0.8);
    v
}

/// D'après le stem de voix : là où il s'entend.
pub fn from_stem(len: usize, sr: u32, frame: impl Fn(usize) -> Frame) -> Spans {
    let hop = sr as usize / 8;
    let level: Vec<f32> = (0..len / hop.max(1))
        .map(|i| {
            // Une trame sur quatre suffit pour un niveau.
            let e: f32 = (i * hop..(i + 1) * hop).step_by(4).map(&frame).map(|f| f[0] * f[0] + f[1] * f[1]).sum();
            (e / (hop as f32 / 2.0)).sqrt()
        })
        .collect();
    let mut sorted = level.clone();
    sorted.sort_by(f32::total_cmp);
    let loud = sorted.get(sorted.len() * 19 / 20).copied().unwrap_or(0.0);
    if loud < 0.004 {
        return vec![];
    }
    let v: Vec<f32> = level.iter().map(|l| l / loud).collect();
    spans(&v, 0.125, 0.16, 0.08)
}

/// Sans séparation : une voix fait varier la bande 300–3400 Hz de 2 à 8 fois par seconde, hors du rythme,
/// là où une boucle instrumentale varie sur des multiples exacts du tempo.
pub fn estimate(len: usize, sr: u32, bpm: f64, mono: impl Fn(usize) -> f32) -> Spans {
    const SIZE: usize = 1_024;
    let mut st = Stft::new(SIZE);
    let hop = sr as usize / RATE;
    let bin = sr as f32 / SIZE as f32;
    let range = (300.0 / bin) as usize..((3_400.0 / bin) as usize).min(SIZE / 2);
    let mut buf = vec![0.0f32; SIZE];
    let (mut voice, mut tonal) = (vec![], vec![]);
    for i in 0..len / hop.max(1) {
        for (k, b) in buf.iter_mut().enumerate() {
            let at = i * hop + k;
            *b = if at < len { mono(at) } else { 0.0 };
        }
        let m = &st.at(&buf, SIZE / 2)[range.clone()];
        let n = m.len() as f32;
        let geo = (m.iter().map(|a| (a + 1e-9).ln()).sum::<f32>() / n).exp();
        let mean = (m.iter().sum::<f32>() / n).max(1e-9);
        voice.push(m.iter().map(|a| a * a).sum::<f32>().sqrt());
        tonal.push(1.0 - (geo / mean).min(1.0));
    }
    let step = RATE / 2;
    let score: Vec<f32> = (0..voice.len().saturating_sub(WINDOW) / step + usize::from(voice.len() > WINDOW))
        .map(|i| voiced(&voice[i * step..i * step + WINDOW], &tonal[i * step..i * step + WINDOW], bpm))
        .collect();
    // Chaque note vaut pour le milieu de sa fenêtre.
    let mut v = spans(&score, 0.5, 0.55, 0.35);
    v.iter_mut().flatten().for_each(|t| *t += WINDOW as f32 / RATE as f32 / 2.0 - 0.25);
    v
}

fn voiced(c: &[f32], tonal: &[f32], bpm: f64) -> f32 {
    let mean = c.iter().sum::<f32>() / c.len() as f32;
    if mean < 1e-3 {
        return 0.0;
    }
    let beat = bpm.max(40.0) / 60.0;
    let (mut free, mut locked) = (0.0f64, 1e-9f64);
    for k in 1..=48 {
        let hz = (k * RATE) as f64 / WINDOW as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, x) in c.iter().enumerate() {
            let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / WINDOW as f64).cos();
            let (s, co) = (std::f64::consts::TAU * hz * i as f64 / RATE as f64).sin_cos();
            re += (*x - mean) as f64 * hann * co;
            im += (*x - mean) as f64 * hann * s;
        }
        let p = (re * re + im * im).sqrt() / mean as f64;
        let r = hz / beat;
        if (r - r.round()).abs() * beat < 0.4 {
            locked += p;
        } else if (2.0..=8.5).contains(&hz) {
            free += p;
        }
    }
    let t = tonal.iter().sum::<f32>() / tonal.len() as f32;
    (((free / (free + locked)) as f32 * (t * 1.4).min(1.0) - 0.22) / 0.4).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use opendeck_engine::synth::groove;

    const SR: u32 = 44_100;

    /// Voyelles chantées : un fondamental qui glisse, ses harmoniques, des syllabes de durées inégales.
    fn sing(at: f64) -> f32 {
        let syllable = (at * 4.3 + (at * 1.7).sin() * 0.9 + (at * 0.61).cos() * 1.3).fract().abs();
        let env = (std::f64::consts::PI * syllable).sin().powi(2);
        let phase = std::f64::consts::TAU * 220.0 * at - 60.0 * (at * 0.9).cos();
        ((2..14).map(|k| (phase * k as f64).sin() / k as f64).sum::<f64>() * env * 0.5) as f32
    }

    #[test]
    fn a_voice_is_found_where_it_sings() {
        let drums = groove(124.0, 40.0, SR, 0.0, None);
        let mix = |i: usize| {
            let t = i as f64 / SR as f64;
            let v = if (14.0..28.0).contains(&t) { sing(t) } else { 0.0 };
            (drums[i][0] + drums[i][1]) * 0.25 + v
        };
        let v = estimate(drums.len(), SR, 124.0, mix);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!((v[0][0] - 14.0).abs() < 2.5 && (v[0][1] - 28.0).abs() < 2.5, "{v:?}");
        assert!(estimate(drums.len(), SR, 124.0, |i| drums[i][0]).is_empty(), "une batterie ne chante pas");
        assert!(estimate(100, SR, 124.0, |_| 0.0).is_empty());
    }

    #[test]
    fn the_vocal_stem_gives_exact_spans() {
        let frame = |i: usize| {
            let t = i as f64 / SR as f64;
            let v = if (5.0..9.0).contains(&t) || (9.5..12.0).contains(&t) { sing(t) } else { 0.0005 };
            [v, v]
        };
        let v = from_stem(20 * SR as usize, SR, frame);
        assert_eq!(v.len(), 1, "une respiration ne coupe pas la phrase : {v:?}");
        assert!((v[0][0] - 5.0).abs() < 0.4 && (v[0][1] - 12.0).abs() < 0.4, "{v:?}");
        assert!(from_stem(20 * SR as usize, SR, |_| [0.0005; 2]).is_empty());
    }
}
