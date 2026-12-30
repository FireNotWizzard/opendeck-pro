//! Découpe en segments chevauchants, priorité à la tête de lecture, recomposition à phase exacte.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use opendeck_engine::buffer::{CHUNK, TrackBuffer};
use opendeck_engine::stemset::{OTHER, StemSet};
use opendeck_engine::{Frame, NUM_STEMS};

use crate::resample::Resampler;
use crate::{Result, StemError};

/// Sorties d'un segment, dans l'ordre de `STEM_NAMES`.
pub type StemBlock = [Vec<Frame>; NUM_STEMS];

/// Ce qui calcule réellement, pour l'affichage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backend {
    pub label: &'static str,
    /// Accélérateur demandé mais inutilisable sur cette machine.
    pub refused: Option<&'static str>,
}

pub trait Model: Send {
    fn rate(&self) -> u32;
    /// Longueur d'un segment d'entrée, en trames à [`Model::rate`].
    fn segment(&self) -> usize;
    /// Bord de segment à ignorer (contexte insuffisant).
    fn margin(&self) -> usize;
    fn backend(&self) -> Backend;
    /// Stems produits par le modèle (bit i = stem i), reste compris.
    fn parts(&self) -> u8;
    /// Stem qui reçoit ce que le modèle n'attribue à personne.
    fn rest(&self) -> usize {
        OTHER
    }
    /// Vrai si le réseau attend un morceau centré et réduit (moyenne nulle, écart type 1).
    fn standardized(&self) -> bool {
        false
    }
    /// Passe de qualité supplémentaire, quand le modèle en a une.
    fn refine(&mut self, _on: bool) {}
    /// `input` a toujours la longueur du segment. `out` est déjà dimensionné et mis à zéro.
    fn run(&mut self, input: &[Frame], out: &mut StemBlock, cancel: &AtomicBool) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// Chevauchement de 25 %.
    Fast,
    /// Chevauchement de 50 %, et deuxième passe pour les modèles qui en ont une.
    Max,
}

impl Quality {
    pub fn overlap(self) -> f64 {
        match self {
            Quality::Fast => 0.25,
            Quality::Max => 0.5,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Quality::Fast => "fast",
            Quality::Max => "max",
        }
    }
}

/// Bilan d'une séparation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Report {
    /// Secondes de musique séparées par seconde de calcul. Nul si tout le morceau est silencieux.
    pub speed: f32,
}

struct Pending {
    acc: Vec<[Frame; NUM_STEMS]>,
    weight: Vec<f32>,
    left: u32,
}

/// Moyenne et écart type du morceau ramené en mono.
fn level(src: &TrackBuffer) -> (f32, f32) {
    let n = src.len().max(1) as f64;
    let mono = |i: usize| {
        let f = src.frame(i as isize);
        (f[0] as f64 + f[1] as f64) * 0.5
    };
    let mean = (0..src.len()).map(mono).sum::<f64>() / n;
    let var = (0..src.len()).map(|i| (mono(i) - mean).powi(2)).sum::<f64>() / n;
    (mean as f32, var.sqrt() as f32)
}

/// Sépare `src` dans `dst`. `focus` donne la position de lecture en secondes ; le prochain segment
/// traité est toujours le premier non fait à partir d'elle. `progress` reçoit l'avancement et la vitesse.
pub fn separate(
    model: &mut dyn Model,
    src: &TrackBuffer,
    dst: &StemSet,
    quality: Quality,
    focus: &dyn Fn() -> f64,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32, f32),
) -> Result<Report> {
    let check = || if cancel.load(Ordering::Relaxed) { Err(StemError::Cancelled) } else { Ok(()) };
    let (sr, mr) = (src.sample_rate(), model.rate());
    let ratio = mr as f64 / sr as f64;
    let (seg, margin, rest) = (model.segment(), model.margin(), model.rest());
    let useful_len = seg.saturating_sub(2 * margin);
    // Entre deux segments, un fondu en cosinus relevé sur toute la partie commune.
    let fade = (useful_len as f64 * quality.overlap()) as usize & !1;
    let hop = useful_len - fade;
    if hop == 0 || fade == 0 {
        return Err(StemError::Model("segment trop court".into()));
    }
    // La longueur exacte n'est connue qu'à la fin du décodage, bien plus rapide que la séparation.
    while !src.is_complete() {
        check()?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let len = src.len();
    if len == 0 {
        return Err(StemError::Model("morceau vide".into()));
    }
    model.refine(quality == Quality::Max);
    let (mean, scale) = if model.standardized() { level(src) } else { (0.0, 1.0) };
    let (to_model, to_track) = (Resampler::new(sr, mr), Resampler::new(mr, sr));
    let total_m = (len as f64 * ratio).ceil() as usize;
    let count = total_m.div_ceil(hop).max(1);
    // Le segment k couvre utilement [k*hop - fade/2, (k+1)*hop + fade/2].
    let start_m = |k: usize| (k * hop) as i64 - (margin + fade / 2) as i64;
    let useful = |k: usize| {
        let a = if k == 0 { 0.0 } else { (k * hop) as f64 - fade as f64 / 2.0 };
        let b = if k + 1 == count { f64::MAX } else { ((k + 1) * hop) as f64 + fade as f64 / 2.0 };
        (((a / ratio).ceil() as usize).min(len), ((b / ratio).ceil().min(len as f64)) as usize)
    };
    let weight = |k: usize, pos_m: f64| {
        let ramp = |x: f64| ((0.5 + x / fade as f64).clamp(0.0, 1.0) * std::f64::consts::FRAC_PI_2).sin().powi(2);
        let up = if k == 0 { 1.0 } else { ramp(pos_m - (k * hop) as f64) };
        let down = if k + 1 == count { 1.0 } else { ramp(((k + 1) * hop) as f64 - pos_m) };
        (up * down) as f32
    };
    let mut expected: HashMap<usize, u32> = HashMap::new();
    for k in 0..count {
        let (a, b) = useful(k);
        if a < b {
            (a / CHUNK..=(b - 1) / CHUNK).for_each(|c| *expected.entry(c).or_default() += 1);
        }
    }
    let mut pending: HashMap<usize, Pending> = HashMap::new();
    let mut done = vec![false; count];
    let mut input = vec![[0.0f32; 2]; seg];
    let mut out: StemBlock = std::array::from_fn(|_| vec![[0.0; 2]; seg]);
    let mut res = vec![[0.0f32; 2]; CHUNK];
    let (mut busy, mut ran) = (Duration::ZERO, 0usize);
    let mut speed = 0.0;
    for n in 0..count {
        let at = (focus().max(0.0) * mr as f64) as usize / hop;
        let order = |k: &usize| (*k + count - at.min(count - 1)) % count;
        let k = (0..count).filter(|k| !done[*k]).min_by_key(order).unwrap_or(0);
        done[k] = true;
        let s0 = start_m(k);
        check()?;
        let t0 = Instant::now();
        to_model.run(|i| src.frame(i), s0, &mut input);
        out.iter_mut().for_each(|o| o.iter_mut().for_each(|x| *x = [0.0; 2]));
        // Un silence n'a rien à séparer, et certains réseaux y inventent du souffle.
        let silent = input.iter().all(|f| f[0].abs().max(f[1].abs()) < 1e-5) || scale < 1e-6;
        if !silent {
            if (mean, scale) != (0.0, 1.0) {
                input.iter_mut().for_each(|f| *f = f.map(|x| (x - mean) / scale));
            }
            model.run(&input, &mut out, cancel)?;
            check()?;
            // Une valeur infinie ne se corrige pas : mieux vaut le dire que de livrer un stem troué.
            if out.iter().flatten().any(|f| !(f[0].is_finite() && f[1].is_finite())) {
                return Err(StemError::Invalid);
            }
            if scale != 1.0 {
                out.iter_mut().flatten().for_each(|f| *f = f.map(|x| x * scale));
            }
        }
        // Un stem que le modèle ne produit pas reste nul : inutile de le rééchantillonner.
        let live: [bool; NUM_STEMS] = std::array::from_fn(|s| !silent && out[s].iter().any(|f| *f != [0.0; 2]));
        let (a, b) = useful(k);
        if a < b {
            for c in a / CHUNK..=(b - 1) / CHUNK {
                let (x0, x1) = (a.max(c * CHUNK), b.min((c + 1) * CHUNK));
                let size = CHUNK.min(len - c * CHUNK);
                let p = pending.entry(c).or_insert_with(|| Pending {
                    acc: vec![[[0.0; 2]; NUM_STEMS]; size],
                    weight: vec![0.0; size],
                    left: expected[&c],
                });
                let w: Vec<f32> = (x0..x1).map(|i| weight(k, i as f64 * ratio)).collect();
                p.weight[x0 - c * CHUNK..x1 - c * CHUNK].iter_mut().zip(&w).for_each(|(t, w)| *t += w);
                for s in (0..NUM_STEMS).filter(|s| live[*s]) {
                    let o = &out[s];
                    let get = |i: isize| {
                        usize::try_from(i as i64 - s0).ok().and_then(|i| o.get(i)).copied().unwrap_or([0.0; 2])
                    };
                    let r = &mut res[..x1 - x0];
                    to_track.run(get, x0 as i64, r);
                    for (i, (y, w)) in r.iter().zip(&w).enumerate() {
                        let t = &mut p.acc[x0 + i - c * CHUNK][s];
                        t[0] += y[0] * w;
                        t[1] += y[1] * w;
                    }
                }
                p.left -= 1;
                if p.left == 0
                    && let Some(p) = pending.remove(&c)
                {
                    publish(src, dst, c, p, rest);
                }
            }
        }
        if !silent {
            busy += t0.elapsed();
            ran += 1;
            speed = ((ran * hop) as f64 / mr as f64 / busy.as_secs_f64().max(1e-6)) as f32;
        }
        progress((n + 1) as f32 / count as f32, speed);
    }
    dst.stems.iter().for_each(|s| s.finish(len));
    Ok(Report { speed })
}

/// Le reste (mix moins stems) rejoint le stem `rest` : la somme redonne le morceau à l'échantillon près.
fn publish(src: &TrackBuffer, dst: &StemSet, chunk: usize, p: Pending, rest: usize) {
    let mut acc = p.acc;
    for (i, (f, w)) in acc.iter_mut().zip(&p.weight).enumerate() {
        let mix = src.frame((chunk * CHUNK + i) as isize);
        let k = 1.0 / w.max(1e-6);
        for ch in 0..2 {
            let mut sum = 0.0;
            for s in f.iter_mut() {
                // Les stems gardent 6 dB de marge : on borne avant de calculer le reste.
                s[ch] = (s[ch] * k).clamp(-1.99, 1.99);
                sum += s[ch];
            }
            f[rest][ch] += mix[ch] - sum;
        }
    }
    let mut one = vec![[0.0f32; 2]; acc.len()];
    for (s, t) in dst.stems.iter().enumerate() {
        one.iter_mut().zip(&acc).for_each(|(o, f)| *o = f[s]);
        t.publish(chunk, &one);
    }
}
