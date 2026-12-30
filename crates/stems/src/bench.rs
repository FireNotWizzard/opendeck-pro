//! Essai d'un modèle sur cette machine : chaque accélérateur est comparé au processeur, en vitesse et en
//! résultat. Un pilote qui calcule faux ou plus lentement est écarté, au lieu d'être cru sur parole.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use opendeck_engine::synth::groove;
use serde::{Deserialize, Serialize};

use crate::schedule::{Model, Quality, StemBlock};
use crate::{ModelInfo, Provider, Result, Runtime, StemError, open_model};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    pub provider: Provider,
    /// Secondes de musique par seconde de calcul, en qualité rapide.
    pub speed: f32,
    /// Faux si le résultat s'écarte de celui du processeur.
    pub valid: bool,
}

/// Un segment de musique de synthèse, au format du modèle.
fn piece(m: &dyn Model) -> Vec<[f32; 2]> {
    let secs = m.segment() as f64 / m.rate() as f64;
    let mut x = groove(124.0, secs + 0.1, m.rate(), 0.0, Some(&[220.0, 277.2, 329.6]));
    x.resize(m.segment(), [0.0; 2]);
    x
}

fn time(m: &mut dyn Model, x: &[[f32; 2]], warm: bool, cancel: &AtomicBool) -> Result<(StemBlock, f32)> {
    let mut out: StemBlock = std::array::from_fn(|_| vec![[0.0; 2]; x.len()]);
    // Le premier passage sur une carte graphique compile ses programmes : il ne compte pas.
    if warm {
        m.run(x, &mut out, cancel)?;
        out.iter_mut().for_each(|o| o.fill([0.0; 2]));
    }
    let t = Instant::now();
    m.run(x, &mut out, cancel)?;
    let useful = (m.segment() - 2 * m.margin()) as f64 * (1.0 - Quality::Fast.overlap());
    Ok((out, (useful / m.rate() as f64 / t.elapsed().as_secs_f64().max(1e-6)) as f32))
}

/// Rapport signal sur écart entre deux résultats, en dB.
fn agreement(a: &StemBlock, b: &StemBlock) -> f32 {
    let (mut s, mut e) = (1e-12f64, 1e-12f64);
    for (x, y) in a.iter().flatten().zip(b.iter().flatten()) {
        for c in 0..2 {
            s += (x[c] as f64).powi(2);
            e += (x[c] as f64 - y[c] as f64).powi(2);
        }
    }
    if e.is_finite() { (10.0 * (s / e).log10()) as f32 } else { f32::NEG_INFINITY }
}

/// Essaie `model` sur le processeur puis sur chaque accélérateur utilisable ici, le plus rapide valide d'abord.
pub fn trials(
    info: &ModelInfo,
    dir: &Path,
    rt: &Runtime,
    threads: usize,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Vec<Trial>> {
    let n = Provider::accelerators().len() + 1;
    let mut m = open_model(info, dir, Some(rt), Provider::Cpu, threads)?;
    let x = piece(&*m);
    let (want, speed) = time(&mut *m, &x, false, cancel)?;
    if want.iter().flatten().any(|f| !(f[0].is_finite() && f[1].is_finite())) {
        return Err(StemError::Invalid);
    }
    drop(m);
    progress(1.0 / n as f32);
    let mut all = vec![Trial { provider: Provider::Cpu, speed, valid: true }];
    for (i, p) in Provider::accelerators().iter().enumerate() {
        let run = || -> Result<Option<Trial>> {
            let mut m = open_model(info, dir, Some(rt), *p, threads)?;
            if m.backend().refused.is_some() {
                return Ok(None);
            }
            let (got, speed) = time(&mut *m, &x, true, cancel)?;
            Ok(Some(Trial { provider: *p, speed, valid: agreement(&want, &got) > 20.0 }))
        };
        match run() {
            Ok(t) => all.extend(t),
            Err(StemError::Cancelled) => return Err(StemError::Cancelled),
            Err(e) => {
                tracing::warn!(provider = ?p, error = %e, "accélérateur écarté");
                all.push(Trial { provider: *p, speed: 0.0, valid: false });
            }
        }
        progress((i + 2) as f32 / n as f32);
    }
    all.sort_by(|a, b| (b.valid, b.speed).partial_cmp(&(a.valid, a.speed)).unwrap_or(std::cmp::Ordering::Equal));
    Ok(all)
}
