//! Tempo, grille rythmique et premier temps.

use opendeck_engine::grid::{Anchor, BeatGrid};
use serde::{Deserialize, Serialize};

use crate::spectral::{Onsets, Stft, autocorrelation};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TempoOptions {
    pub min_bpm: f64,
    pub max_bpm: f64,
    /// Autorise une grille à tempo variable (batteurs humains, vieux vinyles).
    pub flexible: bool,
}

impl Default for TempoOptions {
    fn default() -> Self {
        Self { min_bpm: 78.0, max_bpm: 180.0, flexible: true }
    }
}

pub struct Tempo {
    pub grid: BeatGrid,
    pub bpm: f64,
    /// 0..1 : netteté de la pulsation.
    pub confidence: f32,
    /// Régularité du rythme, utilisée pour la dansabilité.
    pub strength: f32,
}

fn lerp(v: &[f32], x: f64) -> f32 {
    let i = x.floor();
    if i < 0.0 {
        return 0.0;
    }
    let (a, k) = (i as usize, (x - i) as f32);
    match (v.get(a), v.get(a + 1)) {
        (Some(p), Some(q)) => p + (q - p) * k,
        _ => 0.0,
    }
}

/// Maximum local autour d'un décalage, pour tolérer un pas de grille grossier.
fn peak(v: &[f32], x: f64) -> f32 {
    (-2..=2).map(|d| lerp(v, x + d as f64 * 0.5)).fold(0.0, f32::max)
}

/// Estimation grossière par autocorrélation à plusieurs échelles.
fn coarse(on: &Onsets, o: &TempoOptions) -> Option<(f64, f32)> {
    let lag = |bpm: f64| on.rate * 60.0 / bpm;
    let max = (lag(o.min_bpm) * 8.0) as usize + 8;
    let full = autocorrelation(&on.full, max);
    let low = autocorrelation(&on.low, max);
    let score = |b: f64| -> f32 {
        let l = lag(b);
        // Temps, demi-mesure, mesure et double mesure doivent tous se répéter.
        [(1.0, 1.0), (2.0, 0.8), (4.0, 1.0), (8.0, 0.6)]
            .iter()
            .map(|(k, w)| (peak(&full, l * k) + peak(&low, l * k)) * w)
            .sum::<f32>()
            / 6.8
    };
    let prior = |b: f64| (-0.5 * ((b / 125.0).log2() / 1.1).powi(2)).exp() as f32;
    let steps = ((o.max_bpm / o.min_bpm).ln() / 0.004) as usize;
    let mut best = (0.0, 0.0f32);
    for i in 0..=steps {
        let b = o.min_bpm * (i as f64 * 0.004).exp();
        let s = score(b) * prior(b);
        if s > best.1 {
            best = (b, s);
        }
    }
    if best.1 <= 0.02 {
        return None;
    }
    let mut b = best.0;
    // Octave : la pulsation la plus rapide dont chaque coup est réellement marqué dans le grave.
    let beat = |b: f64| peak(&low, lag(b)).max(0.6 * peak(&full, lag(b)));
    let two = |b: f64| peak(&low, 2.0 * lag(b)).max(0.6 * peak(&full, 2.0 * lag(b))).max(1e-3);
    while b * 2.0 <= o.max_bpm * 1.005 && beat(b * 2.0) >= 0.62 * two(b * 2.0) && score(b * 2.0) > 0.0 {
        b *= 2.0;
    }
    while b * 0.5 >= o.min_bpm * 0.995 && beat(b) < 0.22 * two(b) {
        b *= 0.5;
    }
    Some((b, score(b).clamp(0.0, 1.0)))
}

/// Énergie de l'enveloppe à la fréquence de battement et ses harmoniques.
fn comb(env: &[f32], rate: f64, bpm: f64) -> f64 {
    let mut total = 0.0;
    for (h, w) in [(1.0, 1.0), (2.0, 0.7), (4.0, 0.5)] {
        let step = std::f64::consts::TAU * h * bpm / 60.0 / rate;
        let (sn, cs) = step.sin_cos();
        let (mut c, mut s) = (1.0f64, 0.0f64);
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in env.iter().enumerate() {
            re += *v as f64 * c;
            im += *v as f64 * s;
            (c, s) = (c * cs - s * sn, s * cs + c * sn);
            if i % 4_096 == 0 {
                let k = 1.0 / (c * c + s * s).sqrt();
                (c, s) = (c * k, s * k);
            }
        }
        total += (re * re + im * im).sqrt() * w;
    }
    total
}

fn refine(on: &Onsets, bpm: f64) -> f64 {
    let secs = on.full.len() as f64 / on.rate;
    let mix: Vec<f32> = on.full.iter().zip(&on.low).map(|(a, b)| a + b).collect();
    let step = (60.0 / secs / 5.0).clamp(0.01, 0.5);
    let half = ((bpm * 0.012 / step).ceil() as i32).min(400);
    let mut best = (bpm, 0.0);
    for i in -half..=half {
        let b = bpm + i as f64 * step;
        let s = comb(&mix, on.rate, b);
        if s > best.1 {
            best = (b, s);
        }
    }
    let (a, c) = (comb(&mix, on.rate, best.0 - step), comb(&mix, on.rate, best.0 + step));
    let den = a - 2.0 * best.1 + c;
    best.0 + if den.abs() > 1e-12 { (0.5 * (a - c) / den).clamp(-1.0, 1.0) * step } else { 0.0 }
}

/// Suivi de pulsation par programmation dynamique (Ellis, 2007) autour d'un tempo donné.
fn track_beats(on: &Onsets, bpm: f64) -> Vec<f64> {
    let env: Vec<f32> = on.full.iter().zip(&on.low).map(|(a, b)| 0.5 * a + 0.5 * b).collect();
    let period = on.rate * 60.0 / bpm;
    let (lo, hi) = ((period * 0.7) as usize, (period * 1.4) as usize + 1);
    let cost: Vec<f32> = (lo..=hi).map(|t| -400.0 * ((t as f64 / period).ln() as f32).powi(2)).collect();
    let n = env.len();
    let mut score = vec![0.0f32; n];
    let mut back = vec![u32::MAX; n];
    for t in 0..n {
        let mut best = (0.0f32, u32::MAX);
        for (k, c) in cost.iter().enumerate() {
            let Some(p) = t.checked_sub(lo + k) else { break };
            let s = score[p] + c;
            if s > best.0 {
                best = (s, p as u32);
            }
        }
        score[t] = env[t] + best.0;
        back[t] = best.1;
    }
    let tail = n.saturating_sub(period as usize * 2);
    let Some(mut t) = (tail..n).max_by(|a, b| score[*a].total_cmp(&score[*b])) else { return vec![] };
    let mut beats = vec![];
    loop {
        beats.push(t as f64 / on.rate);
        if back[t] == u32::MAX {
            break;
        }
        t = back[t] as usize;
    }
    beats.reverse();
    beats
}

/// Énergie par milliseconde, pour dater précisément les attaques.
struct Attack {
    e: Vec<f32>,
}

impl Attack {
    fn new(x: &[f32], sr: u32) -> Self {
        let hop = sr as f64 / 1_000.0;
        let n = (x.len() as f64 / hop) as usize;
        // Dérivée première : favorise les transitoires sans perdre les kicks.
        let mut e = Vec::with_capacity(n);
        for i in 0..n {
            let (a, b) = ((i as f64 * hop) as usize, (((i + 1) as f64 * hop) as usize).min(x.len()));
            let s: f32 = x[a..b].iter().map(|v| v * v).sum();
            e.push(s / (b - a).max(1) as f32);
        }
        Self { e }
    }

    /// Instant de la plus forte montée d'énergie à ±`w` ms de `t`, avec son intensité.
    fn near(&self, t: f64, w: i64) -> Option<(f64, f32)> {
        let c = (t * 1_000.0).round() as i64;
        let sum = |a: i64, b: i64| -> f32 {
            (a..b).map(|i| if i >= 0 { self.e.get(i as usize).copied().unwrap_or(0.0) } else { 0.0 }).sum()
        };
        let mut best = (0i64, 0.0f32);
        for d in -w..=w {
            let k = c + d;
            if k < 0 || k as usize + 6 >= self.e.len() {
                continue;
            }
            let (before, after) = (sum(k - 8, k) / 8.0, sum(k, k + 6) / 6.0);
            let rise = (after + 1e-7).ln() - (before + 1e-7).ln();
            // Pondéré par le niveau : une montée de bruit de fond ne compte pas.
            let s = rise.max(0.0) * after.sqrt();
            if s > best.1 * 1.02 {
                best = (k, s);
            }
        }
        if best.1 <= 0.0 {
            return None;
        }
        // Milieu de la montée : on affine là où l'énergie franchit la moitié de son palier.
        let k = best.0;
        let top = sum(k, k + 6) / 6.0;
        let mut j = k - 3;
        while j < k + 6 && sum(j, j + 1) < top * 0.25 {
            j += 1;
        }
        Some((j as f64 / 1_000.0, best.1))
    }
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Droite robuste `t = a + b·i` par moindres carrés élagués.
fn fit(p: &[(f64, f64)]) -> Option<(f64, f64)> {
    let mut keep: Vec<(f64, f64)> = p.to_vec();
    let mut ab = None;
    for _ in 0..6 {
        let n = keep.len() as f64;
        if keep.len() < 4 {
            return ab;
        }
        let (mx, my) = (keep.iter().map(|q| q.0).sum::<f64>() / n, keep.iter().map(|q| q.1).sum::<f64>() / n);
        let den: f64 = keep.iter().map(|q| (q.0 - mx).powi(2)).sum();
        if den < 1e-9 {
            return ab;
        }
        let b = keep.iter().map(|q| (q.0 - mx) * (q.1 - my)).sum::<f64>() / den;
        let a = my - b * mx;
        ab = Some((a, b));
        let mut r: Vec<f64> = keep.iter().map(|q| (q.1 - a - b * q.0).abs()).collect();
        let lim = (median(&mut r) * 3.0).max(0.002);
        let next: Vec<_> = keep.iter().copied().filter(|q| (q.1 - a - b * q.0).abs() <= lim).collect();
        if next.len() == keep.len() {
            break;
        }
        keep = next;
    }
    ab
}

/// Premier temps : indice 0..3 du temps le plus « lourd » de la mesure.
fn downbeat(x: &[f32], sr: u32, beats: &[f64]) -> usize {
    if beats.len() < 12 {
        return 0;
    }
    // Vecteur de caractéristiques par temps : grave + chroma grossier + bandes.
    let mut st = Stft::new(4_096);
    let bin = sr as f32 / 4_096.0;
    let feats: Vec<(f32, [f32; 24])> = beats
        .windows(2)
        .map(|w| {
            let mid = (w[0] + (w[1] - w[0]) * 0.35) * sr as f64;
            let m = st.at(x, mid.max(0.0) as usize);
            let mut f = [0.0f32; 24];
            let mut low = 0.0;
            for (k, v) in m.iter().enumerate().skip(2) {
                let hz = k as f32 * bin;
                if hz < 130.0 {
                    low += v * v;
                }
                if (60.0..4_000.0).contains(&hz) {
                    let pc = (12.0 * (hz / 440.0).log2()).round().rem_euclid(12.0) as usize;
                    f[pc] += v;
                }
                let band = ((hz / 60.0).max(1.0).log2() * 1.5) as usize;
                f[12 + band.min(11)] += v;
            }
            for part in [0..12, 12..24] {
                let n = f[part.clone()].iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
                f[part].iter_mut().for_each(|v| *v /= n);
            }
            (low.sqrt(), f)
        })
        .collect();
    let n = feats.len();
    let mean = |a: usize, b: usize| {
        let mut m = [0.0f32; 24];
        for f in &feats[a..b] {
            for (o, v) in m.iter_mut().zip(&f.1) {
                *o += v / (b - a) as f32;
            }
        }
        m
    };
    let dist = |a: &[f32; 24], b: &[f32; 24]| a.iter().zip(b).map(|(p, q)| (p - q).powi(2)).sum::<f32>().sqrt();
    // Accent grave et changement d'harmonie d'une mesure à l'autre, moyennés par position dans la mesure.
    let mut low = [0.0f32; 4];
    let mut harmony = [0.0f32; 4];
    let mut change = [0.0f32; 4];
    let mut count = [0.0f32; 4];
    for i in 4..n.saturating_sub(3) {
        let (p, q) = (mean(i - 4, i), mean(i, i + 4));
        harmony[i % 4] += p[..12].iter().zip(&q[..12]).map(|(a, b)| (a - b).powi(2)).sum::<f32>();
        low[i % 4] += feats[i].0;
        change[i % 4] += dist(&feats[i].1, &feats[i - 1].1);
        count[i % 4] += 1.0;
    }
    // Un changement de section tombe presque toujours sur un premier temps : chaque rupture vote.
    let mut vote = [0.0f32; 4];
    let w = 16.min(n / 3);
    let nov: Vec<f32> = (0..n)
        .map(|i| if i >= w && i + w <= n { dist(&mean(i - w, i), &mean(i, i + w)).powi(2) } else { 0.0 })
        .collect();
    let top = nov.iter().copied().fold(0.0, f32::max);
    for i in 0..n {
        let around = &nov[i.saturating_sub(w / 2)..(i + w / 2 + 1).min(n)];
        if nov[i] > top * 0.3 && around.iter().all(|v| *v <= nov[i]) {
            vote[i % 4] += nov[i];
        }
    }
    let share = |v: [f32; 4]| {
        let s = v.iter().sum::<f32>().max(1e-9);
        v.map(|x| x / s)
    };
    let per = |v: [f32; 4]| share(std::array::from_fn(|k| v[k] / count[k].max(1.0)));
    let moves = (harmony.iter().sum::<f32>() / count.iter().sum::<f32>().max(1.0) / 0.03).min(1.0);
    let (low, harmony, change, vote) = (per(low), per(harmony), per(change), share(vote));
    // Une boucle qui ne change jamais n'a ni section ni harmonie : ses micro-écarts ne votent pas, on se fie
    // alors à l'accord rejoué en début de mesure.
    let sure = (top / 0.25).min(1.0);
    let back = backbeat(x, sr, beats);
    let total = |k: usize| {
        let parity = if k.is_multiple_of(2) { back } else { -back };
        1.5 * low[k] + 2.0 * moves * harmony[k] + sure * vote[k] + (1.0 - sure) * 2.0 * change[k] + 1.2 * parity
    };
    (0..4).max_by(|a, b| total(*a).total_cmp(&total(*b))).unwrap_or(0)
}

/// Caisse claire et claps tombent sur les temps 2 et 4 : positif si les temps impairs de la liste sont
/// les plus brillants, donc si le premier temps est pair.
fn backbeat(x: &[f32], sr: u32, beats: &[f64]) -> f32 {
    let k = 1.0 - (-std::f32::consts::TAU * 1_500.0 / sr as f32).exp();
    let mut sum = [0.0f32; 2];
    for (i, t) in beats.iter().enumerate() {
        let a = (*t * sr as f64).max(0.0) as usize;
        let b = (a + sr as usize * 80 / 1_000).min(x.len());
        if a >= b {
            continue;
        }
        let mut lp = x[a];
        let e: f32 = x[a..b]
            .iter()
            .map(|v| {
                lp += k * (v - lp);
                (v - lp).powi(2)
            })
            .sum();
        // Racine : quelques coups très forts ne décident pas pour tout le morceau.
        sum[i % 2] += (e / (b - a) as f32).sqrt();
    }
    (sum[1] - sum[0]) / (sum[0] + sum[1]).max(1e-6)
}

/// Vrai si la grosse caisse et les attaques lourdes tombent entre les temps de la grille proposée.
/// On compare des énergies réelles : les enveloppes d'attaque, normalisées, donnent autant de poids à
/// un charleston qu'à une grosse caisse.
fn off_beat(x: &[f32], sr: u32, atk: &Attack, phase: f64, period: f64) -> bool {
    let k = 1.0 - (-std::f32::consts::TAU * 110.0 / sr as f32).exp();
    let hop = (sr / 1_000).max(1) as usize;
    let (mut a, mut b) = (0.0f32, 0.0f32);
    let low: Vec<f32> = x
        .chunks(hop)
        .map(|c| {
            let e: f32 = c
                .iter()
                .map(|v| {
                    a += k * (v - a);
                    b += k * (a - b);
                    b * b
                })
                .sum();
            e / c.len() as f32
        })
        .collect();
    let rise = |e: &[f32], t: f64, after: usize, before: usize| -> f64 {
        let c = (t * 1_000.0).max(0.0) as usize;
        if c < before || c + after >= e.len() {
            return 0.0;
        }
        let m = |r: &[f32]| r.iter().sum::<f32>() / r.len() as f32;
        (m(&e[c..c + after]) - m(&e[c - before..c])).max(0.0) as f64
    };
    let n = ((low.len() as f64 / 1_000.0 - phase) / period) as usize;
    let score = |shift: f64| {
        (0..n).fold((0.0, 0.0), |s, i| {
            let t = phase + (i as f64 + shift) * period;
            (s.0 + rise(&low, t, 60, 30), s.1 + rise(&atk.e, t - 0.003, 20, 12))
        })
    };
    let (on, off) = (score(0.0), score(0.5));
    let part = |a: f64, b: f64| if a + b > 1e-9 { b / (a + b) } else { 0.5 };
    0.65 * part(on.0, off.0) + 0.35 * part(on.1, off.1) > 0.56
}

pub fn analyze(x: &[f32], sr: u32, on: &Onsets, o: &TempoOptions) -> Option<Tempo> {
    let (rough, conf) = coarse(on, o)?;
    let mut bpm = refine(on, rough);
    let atk = Attack::new(x, sr);
    let dur = x.len() as f64 / sr as f64;
    let tracked = track_beats(on, bpm);

    // Grille constante : phase puis régression sur les attaques réelles.
    let mut period = 60.0 / bpm;
    let mut phase = {
        let bins = 200usize;
        let mut h = vec![0.0f64; bins];
        for (i, (f, l)) in on.full.iter().zip(&on.low).enumerate() {
            let p = (i as f64 / on.rate / period).fract();
            h[((p * bins as f64) as usize).min(bins - 1)] += (*f + 1.5 * *l) as f64;
        }
        let sm = |i: usize| (0..5).map(|k| h[(i + bins + k - 2) % bins]).sum::<f64>();
        let b = (0..bins).max_by(|a, b| sm(*a).total_cmp(&sm(*b))).unwrap_or(0);
        (b as f64 + 0.5) / bins as f64 * period
    };
    for w in [28i64, 14, 10] {
        let count = ((dur - phase) / period) as usize;
        let hits: Vec<(f64, f64, f32)> =
            (0..count).filter_map(|i| atk.near(phase + i as f64 * period, w).map(|(t, s)| (i as f64, t, s))).collect();
        let mut s: Vec<f64> = hits.iter().map(|h| h.2 as f64).collect();
        let gate = median(&mut s) * 0.5;
        let pts: Vec<_> = hits.iter().filter(|h| h.2 as f64 >= gate).map(|h| (h.0, h.1)).collect();
        if let Some((a, b)) = fit(&pts).filter(|f| (f.1 / period - 1.0).abs() < 0.01) {
            (phase, period) = (a, b);
        }
    }
    // Charleston ouvert ou basse à contretemps : l'attaque la plus nette n'est pas toujours le temps.
    if off_beat(x, sr, &atk, phase, period) {
        phase = (phase + period * 0.5).rem_euclid(period);
        let count = ((dur - phase) / period) as usize;
        let pts: Vec<(f64, f64)> =
            (0..count).filter_map(|i| atk.near(phase + i as f64 * period, 10).map(|(t, _)| (i as f64, t))).collect();
        let mut err: Vec<f64> = pts.iter().map(|(i, t)| t - phase - i * period).collect();
        if err.len() > 8 {
            phase += median(&mut err);
        }
    }
    bpm = 60.0 / period;
    // Les productions électroniques sont presque toujours à un tempo rond.
    for (unit, tol) in [(1.0, 0.045), (0.5, 0.02)] {
        let r = (bpm / unit).round() * unit;
        let slip = (60.0 / r - 60.0 / bpm).abs() * (dur / period);
        if (r - bpm).abs() < tol && slip < 0.030 {
            let mid = (dur * 0.5 / period).round();
            phase += mid * (period - 60.0 / r);
            period = 60.0 / r;
            bpm = r;
            break;
        }
    }
    phase = phase.rem_euclid(period);
    if period - phase < 0.004 {
        phase -= period;
    }

    // La grille constante est-elle fidèle à la pulsation suivie ?
    let off = |step: f64| {
        let far = tracked.iter().filter(|t| {
            let b = (**t - phase) / step;
            ((b - b.round()) * step).abs() > 0.035
        });
        far.count() as f64 / tracked.len().max(1) as f64
    };
    // Pendant une pause sans grosse caisse, le suivi s'accroche souvent aux contretemps : décalé d'un
    // demi-temps, il reste au même tempo. Seul un écart qui n'est ni sur le temps ni sur le contretemps
    // trahit un tempo réellement variable.
    let flexible = o.flexible && tracked.len() > 32 && off(period) > 0.25 && off(period * 0.5) > 0.25;
    let beats: Vec<f64> = if flexible {
        refine_tracked(&atk, &tracked)
    } else {
        (0..((dur - phase) / period) as usize).map(|i| phase + i as f64 * period).collect()
    };
    let db = downbeat(x, sr, &beats);
    let grid = if flexible { flexible_grid(&beats, db)? } else { BeatGrid::constant(phase + db as f64 * period, bpm) };
    let strength = {
        let at = |t: f64| {
            lerp(&on.full, t * on.rate).max(lerp(&on.full, t * on.rate + 1.0)).max(lerp(&on.full, t * on.rate - 1.0))
        };
        let on_beat = beats.iter().map(|t| at(*t)).sum::<f32>() / beats.len().max(1) as f32;
        let mean = on.full.iter().sum::<f32>() / on.full.len().max(1) as f32;
        (1.0 - mean / on_beat.max(mean + 1e-6)).clamp(0.0, 1.0)
    };
    let bpm = grid.base_bpm();
    Some(Tempo { grid, bpm, confidence: (conf * 1.3).clamp(0.0, 1.0), strength })
}

/// Recale chaque temps suivi sur l'attaque la plus proche puis lisse les écarts isolés.
fn refine_tracked(atk: &Attack, t: &[f64]) -> Vec<f64> {
    let raw: Vec<f64> = t.iter().map(|b| atk.near(*b, 22).map_or(*b, |h| h.0)).collect();
    (0..raw.len())
        .map(|i| {
            if i < 2 || i + 2 >= raw.len() {
                return raw[i];
            }
            let mut around = [raw[i], (raw[i - 1] + raw[i + 1]) * 0.5, (raw[i - 2] + raw[i + 2]) * 0.5];
            around.sort_by(f64::total_cmp);
            around[1]
        })
        .collect()
}

/// Simplifie une suite de temps en segments à tempo constant (tolérance 10 ms).
fn flexible_grid(beats: &[f64], db: usize) -> Option<BeatGrid> {
    let mut keep = vec![0usize];
    let mut a = 0;
    while a < beats.len() - 1 {
        let mut b = (a + 4).min(beats.len() - 1);
        loop {
            let next = b + 4;
            if next >= beats.len() || next - a > 256 {
                break;
            }
            let step = (beats[next] - beats[a]) / (next - a) as f64;
            if (a..next).any(|i| (beats[a] + (i - a) as f64 * step - beats[i]).abs() > 0.010) {
                break;
            }
            b = next;
        }
        keep.push(b);
        a = b;
    }
    let anchors: Vec<Anchor> = keep
        .iter()
        .map(|i| {
            let step = if *i + 1 < beats.len() { beats[i + 1] - beats[*i] } else { beats[*i] - beats[i - 1] };
            Anchor { pos: beats[*i], beat: *i as f64 - db as f64, bpm: 60.0 / step.max(0.1) }
        })
        .collect();
    let last_bpm = {
        let k = beats.len().saturating_sub(17);
        60.0 * (beats.len() - 1 - k) as f64 / (beats[beats.len() - 1] - beats[k])
    };
    let mut anchors = anchors;
    if let Some(l) = anchors.last_mut() {
        l.bpm = last_bpm;
    }
    BeatGrid::new(anchors)
}
