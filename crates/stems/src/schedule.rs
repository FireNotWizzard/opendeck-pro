//! Découpe en segments chevauchants, priorité à la tête de lecture, recomposition à phase exacte.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use opendeck_engine::buffer::{CHUNK, TrackBuffer};
use opendeck_engine::dsp::interp::{Interp, TAPS, WINDOW_OFFSET};
use opendeck_engine::stemset::{OTHER, StemSet};
use opendeck_engine::{Frame, NUM_STEMS};

use crate::{Result, StemError};

/// Sorties d'un segment, dans l'ordre de `STEM_NAMES`.
pub type StemBlock = [Vec<Frame>; NUM_STEMS];

pub trait Model: Send {
    fn rate(&self) -> u32;
    /// Longueur d'un segment d'entrée, en trames à [`Model::rate`].
    fn segment(&self) -> usize;
    /// Bord de segment à ignorer (contexte insuffisant).
    fn margin(&self) -> usize;
    /// Accélérateur utilisé, pour l'affichage.
    fn backend(&self) -> &str;
    /// `input` a toujours la longueur du segment. `out` est déjà dimensionné et mis à zéro.
    fn run(&mut self, input: &[Frame], out: &mut StemBlock, cancel: &AtomicBool) -> Result<()>;
}

/// Rééchantillonnage à accès direct : la phase ne dépend que de la position absolue.
fn resample(src: impl Fn(isize) -> Frame, ratio: f64, start: f64, out: &mut [Frame]) {
    let interp = Interp::new();
    let bank = Interp::bank_for_rate(ratio);
    for (n, o) in out.iter_mut().enumerate() {
        let p = start + n as f64 * ratio;
        let i = p.floor();
        let mut w = [[0.0f32; 2]; TAPS];
        for (k, x) in w.iter_mut().enumerate() {
            *x = src(i as isize - WINDOW_OFFSET + k as isize);
        }
        *o = interp.eval(&w, (p - i) as f32, bank);
    }
}

struct Pending {
    acc: Vec<[Frame; NUM_STEMS]>,
    left: u32,
}

/// Sépare `src` dans `dst`. `focus` donne la position de lecture en secondes ; le prochain segment
/// traité est toujours le premier non fait à partir d'elle.
pub fn separate(
    model: &mut dyn Model,
    src: &TrackBuffer,
    dst: &StemSet,
    focus: &dyn Fn() -> f64,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<()> {
    let check = || if cancel.load(Ordering::Relaxed) { Err(StemError::Cancelled) } else { Ok(()) };
    let sr = src.sample_rate() as f64;
    let mr = model.rate() as f64;
    let (seg, margin) = (model.segment(), model.margin());
    // Entre deux segments : `margin` ignoré, fondu de même longueur, puis `margin` ignoré.
    let fade = margin.max(1_024);
    let hop = seg
        .checked_sub(2 * margin + fade)
        .filter(|h| *h > 0)
        .ok_or_else(|| StemError::Model("segment trop court".into()))?;
    // La longueur exacte n'est connue qu'à la fin du décodage, bien plus rapide que la séparation.
    while !src.is_complete() {
        check()?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let len = src.len();
    if len == 0 {
        return Err(StemError::Model("morceau vide".into()));
    }
    let total_m = (len as f64 * mr / sr).ceil() as usize;
    let count = total_m.div_ceil(hop).max(1);
    // Le segment k couvre utilement [k*hop - fade/2, (k+1)*hop + fade/2].
    let start_m = |k: usize| (k * hop) as isize - (margin + fade / 2) as isize;
    let useful = |k: usize| {
        let a = if k == 0 { 0.0 } else { (k * hop) as f64 - fade as f64 / 2.0 };
        let b = if k + 1 == count { f64::MAX } else { ((k + 1) * hop) as f64 + fade as f64 / 2.0 };
        (((a * sr / mr).ceil() as usize).min(len), ((b * sr / mr).ceil().min(len as f64)) as usize)
    };
    let weight = |k: usize, pos_m: f64| {
        let ramp = |x: f64| (0.5 + x / fade as f64).clamp(0.0, 1.0);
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
    for n in 0..count {
        let at = (focus().max(0.0) * mr) as usize / hop;
        let order = |k: &usize| (*k + count - at.min(count - 1)) % count;
        let k = (0..count).filter(|k| !done[*k]).min_by_key(order).unwrap_or(0);
        done[k] = true;
        let s0 = start_m(k);
        check()?;
        if mr == sr {
            input.iter_mut().enumerate().for_each(|(i, x)| *x = src.frame(s0 + i as isize));
        } else {
            resample(|i| src.frame(i), sr / mr, s0 as f64 * sr / mr, &mut input);
        }
        out.iter_mut().for_each(|o| o.iter_mut().for_each(|x| *x = [0.0; 2]));
        model.run(&input, &mut out, cancel)?;
        check()?;
        let (a, b) = useful(k);
        if a < b {
            for c in a / CHUNK..=(b - 1) / CHUNK {
                let (x0, x1) = (a.max(c * CHUNK), b.min((c + 1) * CHUNK));
                let size = CHUNK.min(len - c * CHUNK);
                let p = pending
                    .entry(c)
                    .or_insert_with(|| Pending { acc: vec![[[0.0; 2]; NUM_STEMS]; size], left: expected[&c] });
                for s in 0..NUM_STEMS {
                    let o = &out[s];
                    let get = |i: isize| if i >= 0 && (i as usize) < seg { o[i as usize] } else { [0.0; 2] };
                    let r = &mut res[..x1 - x0];
                    if mr == sr {
                        r.iter_mut().enumerate().for_each(|(i, y)| *y = get((x0 + i) as isize - s0));
                    } else {
                        resample(get, mr / sr, x0 as f64 * mr / sr - s0 as f64, r);
                    }
                    for (i, y) in r.iter().enumerate() {
                        let w = weight(k, (x0 + i) as f64 * mr / sr);
                        let t = &mut p.acc[x0 + i - c * CHUNK][s];
                        t[0] += y[0] * w;
                        t[1] += y[1] * w;
                    }
                }
                p.left -= 1;
                if p.left == 0
                    && let Some(p) = pending.remove(&c)
                {
                    publish(src, dst, c, p.acc);
                }
            }
        }
        progress((n + 1) as f32 / count as f32);
    }
    dst.stems.iter().for_each(|s| s.finish(len));
    Ok(())
}

/// Le reste (mix moins stems) rejoint `other` : la somme redonne le morceau à l'échantillon près.
fn publish(src: &TrackBuffer, dst: &StemSet, chunk: usize, mut acc: Vec<[Frame; NUM_STEMS]>) {
    for (i, f) in acc.iter_mut().enumerate() {
        let mix = src.frame((chunk * CHUNK + i) as isize);
        for ch in 0..2 {
            let mut sum = 0.0;
            for s in f.iter_mut() {
                if !s[ch].is_finite() {
                    s[ch] = 0.0;
                }
                // Les stems sont stockés sur 16 bits : on borne avant de calculer le reste.
                s[ch] = s[ch].clamp(-0.999, 0.999);
                sum += s[ch];
            }
            f[OTHER][ch] += mix[ch] - sum;
        }
    }
    let mut one = vec![[0.0f32; 2]; acc.len()];
    for (s, t) in dst.stems.iter().enumerate() {
        one.iter_mut().zip(&acc).for_each(|(o, f)| *o = f[s]);
        t.publish(chunk, &one);
    }
}
