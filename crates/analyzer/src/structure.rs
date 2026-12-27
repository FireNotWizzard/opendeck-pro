//! Silences, phrases, sections (intro, montée, drop, break, outro) et descripteurs globaux.

use opendeck_engine::Frame;
use opendeck_engine::dsp::Isolator3;
use opendeck_engine::grid::BeatGrid;
use serde::{Deserialize, Serialize};

use crate::spectral::Stft;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SectionKind {
    Intro,
    Verse,
    Build,
    Drop,
    Break,
    Outro,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub start: f64,
    pub end: f64,
    pub bars: u32,
    pub kind: SectionKind,
    /// 0..1, relatif au passage le plus intense.
    pub energy: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Silence {
    /// Fin du silence initial.
    pub head: f64,
    /// Début du silence final.
    pub tail: f64,
}

/// Niveaux RMS par mesure et par bande.
pub struct Bars {
    pub times: Vec<f64>,
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    pub high: Vec<f32>,
}

pub fn silence(f: &[Frame], sr: u32) -> Silence {
    let loud = |x: &Frame| x[0].abs().max(x[1].abs()) > 0.003;
    let head = f.iter().position(loud).unwrap_or(0) as f64 / sr as f64;
    let tail = f.iter().rposition(loud).map_or(f.len(), |i| i + 1) as f64 / sr as f64;
    Silence { head, tail }
}

pub fn bars(f: &[Frame], sr: u32, grid: &BeatGrid) -> Bars {
    let dur = f.len() as f64 / sr as f64;
    // Marge : un premier temps à -0,01 ms ne doit pas faire perdre la première mesure.
    let first = (grid.beat_at(0.0) / 4.0 - 0.02).ceil() as i64;
    let times: Vec<f64> =
        (first..).map(|b| grid.pos_at(b as f64 * 4.0)).take_while(|t| *t < dur).take(20_000).collect();
    let mut iso = Isolator3::with_crossovers(sr as f32, 180.0, 3_000.0);
    let n = times.len();
    let mut acc = vec![[0.0f64; 4]; n];
    let mut bar = 0usize;
    for (i, x) in f.iter().enumerate() {
        let s = iso.split(*x);
        let t = i as f64 / sr as f64;
        while bar + 1 < n && t >= times[bar + 1] {
            bar += 1;
        }
        if n == 0 || t < times[bar] {
            continue;
        }
        for k in 0..3 {
            acc[bar][k] += (s[k][0] * s[k][0] + s[k][1] * s[k][1]) as f64 * 0.5;
        }
        acc[bar][3] += 1.0;
    }
    let col = |k: usize| acc.iter().map(|a| (a[k] / a[3].max(1.0)).sqrt() as f32).collect::<Vec<_>>();
    Bars { low: col(0), mid: col(1), high: col(2), times }
}

fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    s[((s.len() - 1) as f32 * p).round() as usize]
}

/// Découpe en phrases de 8, 16 ou 32 mesures, puis nomme les sections.
pub fn sections(b: &Bars, dur: f64) -> Vec<Section> {
    let n = b.times.len();
    if n < 8 {
        return vec![];
    }
    let refs = [percentile(&b.low, 0.9), percentile(&b.mid, 0.9), percentile(&b.high, 0.9)].map(|v| v.max(1e-5));
    let feat: Vec<[f32; 3]> =
        (0..n).map(|i| [b.low[i] / refs[0], b.mid[i] / refs[1], b.high[i] / refs[2]].map(|v| v.min(1.5))).collect();
    let mean = |a: usize, z: usize| -> [f32; 3] {
        std::array::from_fn(|k| feat[a..z].iter().map(|f| f[k]).sum::<f32>() / (z - a).max(1) as f32)
    };
    let novelty = |i: usize| -> f32 {
        let (p, q) = (mean(i.saturating_sub(4), i), mean(i, (i + 4).min(n)));
        p.iter().zip(&q).map(|(x, y)| (x - y).abs()).sum()
    };
    // Phase des phrases de 8 mesures : celle où tombent les plus grands changements.
    let phase = (0..8)
        .max_by(|x, y| {
            let s = |p: usize| (p..n - 2).step_by(8).filter(|i| *i >= 2).map(|i| novelty(i).powi(2)).sum::<f32>();
            s(*x).total_cmp(&s(*y))
        })
        .unwrap_or(0);
    let mut cuts = vec![0usize];
    for i in (phase..n).step_by(8).filter(|i| *i >= 4 && *i + 4 <= n) {
        if novelty(i) > 0.28 {
            cuts.push(i);
        }
    }
    cuts.push(n);
    // Sections de plus de 32 mesures : recoupées pour garder des repères utiles.
    let mut fine = vec![];
    for w in cuts.windows(2) {
        let mut a = w[0];
        while w[1] - a > 40 {
            fine.push(a);
            a += 32;
        }
        fine.push(a);
    }
    fine.push(n);
    let raw: Vec<(usize, usize, [f32; 3])> = fine.windows(2).map(|w| (w[0], w[1], mean(w[0], w[1]))).collect();
    let energy = |m: &[f32; 3]| 0.5 * m[0] + 0.3 * m[1] + 0.2 * m[2];
    let top = raw.iter().map(|r| energy(&r.2)).fold(1e-3, f32::max);
    let last = raw.len() - 1;
    raw.iter()
        .enumerate()
        .map(|(i, (a, z, m))| {
            let e = energy(m) / top;
            let prev = i.checked_sub(1).map(|k| energy(&raw[k].2) / top);
            let rising = {
                let h = (a + z) / 2;
                z - a >= 4 && energy(&mean(h, *z)) > energy(&mean(*a, h.max(a + 1))) * 1.18
            };
            let kind = if i == 0 && (e < 0.85 || raw.len() == 1) {
                SectionKind::Intro
            } else if i == last && i > 0 && e < 0.9 {
                SectionKind::Outro
            } else if m[0] < 0.45 {
                if rising { SectionKind::Build } else { SectionKind::Break }
            } else if prev.is_some_and(|p| e > p * 1.25) && e > 0.75 {
                SectionKind::Drop
            } else if rising && e < 0.8 {
                SectionKind::Build
            } else {
                SectionKind::Verse
            };
            Section {
                start: b.times[*a],
                end: if *z < n { b.times[*z] } else { dur },
                bars: (z - a) as u32,
                kind,
                energy: e.clamp(0.0, 1.0),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Descriptors {
    /// 1..10.
    pub energy: u8,
    /// 0..100.
    pub danceability: u8,
    /// 0..100, estimation de présence vocale sans séparation de sources.
    pub vocal: u8,
    /// 0 = sombre, 100 = lumineux.
    pub mood: u8,
    pub brightness: f32,
    pub dynamics_db: f32,
}

pub struct DescriptorInput<'a> {
    pub mono: &'a [f32],
    pub sr: u32,
    pub lufs: f32,
    pub bpm: f64,
    pub beat_strength: f32,
    pub minor: bool,
    pub onset_density: f32,
}

pub fn descriptors(d: &DescriptorInput) -> Descriptors {
    let mut st = Stft::new(2_048);
    let bin = d.sr as f32 / 2_048.0;
    let hop = (d.sr / 40) as usize;
    let n = d.mono.len() / hop;
    let (mut cent, mut w) = (0.0f64, 0.0f64);
    // Bande de la voix, pour mesurer la modulation syllabique (3 à 8 Hz) et l'instabilité du timbre.
    let mut voice = Vec::with_capacity(n);
    let mut harmonic = Vec::with_capacity(n);
    for i in 0..n {
        let m = st.at(d.mono, i * hop);
        let (mut num, mut den, mut v, mut flat_l, mut flat_a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut cnt = 0.0f32;
        for (k, a) in m.iter().enumerate().skip(1) {
            let hz = k as f32 * bin;
            num += hz * a;
            den += a;
            if (300.0..3_400.0).contains(&hz) {
                v += a * a;
                flat_l += (a + 1e-9).ln();
                flat_a += a;
                cnt += 1.0;
            }
        }
        if den > 1e-4 {
            cent += (num / den) as f64 * den as f64;
            w += den as f64;
        }
        voice.push(v.sqrt());
        harmonic.push(1.0 - ((flat_l / cnt).exp() / (flat_a / cnt).max(1e-9)).min(1.0));
    }
    let centroid = if w > 0.0 { (cent / w) as f32 } else { 0.0 };
    let brightness = ((centroid - 600.0) / 3_400.0).clamp(0.0, 1.0);

    // Énergie : intensité perçue, densité rythmique et tempo.
    let loud = ((d.lufs + 22.0) / 16.0).clamp(0.0, 1.0);
    let dens = (d.onset_density / 7.0).clamp(0.0, 1.0);
    let tempo = ((d.bpm as f32 - 80.0) / 90.0).clamp(0.0, 1.0);
    let e = 0.42 * loud + 0.22 * dens + 0.16 * tempo + 0.20 * brightness;
    let energy = (1.0 + e * 9.0 * 1.12).round().clamp(1.0, 10.0) as u8;

    let ideal = (-0.5 * ((d.bpm as f32 - 122.0) / 26.0).powi(2)).exp();
    let dance = 0.62 * d.beat_strength + 0.28 * ideal + 0.10 * dens;

    let vocal = vocal_likelihood(&voice, &harmonic, d.bpm);
    let mood = 0.45 * brightness + 0.30 * if d.minor { 0.25 } else { 0.85 } + 0.25 * tempo;
    let mut blocks: Vec<f32> = d
        .mono
        .chunks((d.sr as usize) * 3)
        .map(|c| 10.0 * (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32 + 1e-9).log10())
        .filter(|v| *v > -60.0)
        .collect();
    blocks.sort_by(f32::total_cmp);
    let dynamics_db = if blocks.len() > 4 { blocks[blocks.len() * 19 / 20] - blocks[blocks.len() / 10] } else { 0.0 };
    let pct = |v: f32| (v.clamp(0.0, 1.0) * 100.0).round() as u8;
    Descriptors { energy, danceability: pct(dance), vocal: pct(vocal), mood: pct(mood), brightness, dynamics_db }
}

/// Une voix module la bande 300–3400 Hz entre 3 et 8 Hz de façon irrégulière, là où une boucle
/// instrumentale module à des multiples exacts du tempo.
fn vocal_likelihood(v: &[f32], harmonic: &[f32], bpm: f64) -> f32 {
    let win = 160;
    if v.len() < win * 2 {
        return 0.0;
    }
    let mut scores = Vec::new();
    for (c, h) in v.chunks_exact(win).zip(harmonic.chunks_exact(win)) {
        let mean = c.iter().sum::<f32>() / win as f32;
        if mean < 1e-4 {
            continue;
        }
        let beat = bpm / 60.0;
        let (mut free, mut locked) = (0.0f64, 1e-9f64);
        for k in 1..60 {
            let hz = k as f64 * 40.0 / win as f64;
            if hz > 12.0 {
                break;
            }
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, x) in c.iter().enumerate() {
                let a = std::f64::consts::TAU * hz * i as f64 / 40.0;
                let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / win as f64).cos();
                re += (*x - mean) as f64 * hann * a.cos();
                im += (*x - mean) as f64 * hann * a.sin();
            }
            let p = (re * re + im * im).sqrt() / mean as f64;
            let r = hz / beat;
            let on_grid = (r - r.round()).abs() * beat < 0.4;
            if on_grid {
                locked += p;
            } else if (2.0..=8.5).contains(&hz) {
                free += p;
            }
        }
        let tonal = h.iter().sum::<f32>() / win as f32;
        scores.push((free / (free + locked)) as f32 * (tonal * 1.4).min(1.0));
    }
    if scores.is_empty() {
        return 0.0;
    }
    scores.sort_by(f32::total_cmp);
    // Un refrain suffit : on regarde le quart le plus « vocal ».
    ((scores[scores.len() * 3 / 4] - 0.22) / 0.4).clamp(0.0, 1.0)
}

/// Proposition de genre à partir du tempo et du timbre, uniquement quand les tags n'en donnent pas.
pub fn suggest_genre(bpm: f64, d: &Descriptors, low_ratio: f32) -> &'static str {
    let four = d.danceability >= 55;
    match bpm {
        b if b >= 160.0 => {
            if d.energy >= 8 && four {
                "Hardcore"
            } else {
                "Drum & Bass"
            }
        }
        b if b >= 145.0 => {
            if d.energy >= 8 {
                "Hard Techno"
            } else {
                "Trap"
            }
        }
        b if b >= 136.0 => {
            if four {
                "Trance"
            } else {
                "Dubstep"
            }
        }
        b if b >= 129.0 => "Techno",
        b if b >= 124.0 => {
            if d.brightness > 0.45 {
                "House"
            } else {
                "Tech House"
            }
        }
        b if b >= 117.0 => {
            if d.vocal > 45 {
                "Disco / Funk"
            } else {
                "Deep House"
            }
        }
        b if b >= 104.0 => "Pop / Dance",
        b if b >= 84.0 => {
            if low_ratio > 0.5 {
                "Hip-Hop"
            } else {
                "R&B / Soul"
            }
        }
        _ => "Downtempo",
    }
}
