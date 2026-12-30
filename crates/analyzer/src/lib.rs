//! Analyse musicale hors ligne d'OpenDeck Pro. Tout se passe en local, sans réseau.

pub mod fingerprint;
pub mod key;
pub mod queue;
pub mod spectral;
pub mod structure;
pub mod tempo;
pub mod vocals;
pub mod waveform;

use std::sync::atomic::{AtomicBool, Ordering};

use opendeck_engine::Frame;
use opendeck_engine::dsp::loudness::Loudness;
use opendeck_engine::grid::BeatGrid;
use serde::{Deserialize, Serialize};

pub use key::Key;
pub use structure::{Descriptors, Section, SectionKind, Silence};
pub use tempo::TempoOptions;
pub use waveform::Waveform;

/// Version de l'algorithme : l'augmenter force une nouvelle analyse des morceaux.
pub const VERSION: u32 = 1;

/// Niveau visé par le gain automatique, avec de la marge avant le limiteur.
pub const TARGET_LUFS: f32 = -14.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub tempo: TempoOptions,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    pub version: u32,
    pub duration: f64,
    pub bpm: Option<f64>,
    pub bpm_confidence: f32,
    pub grid: Option<BeatGrid>,
    pub key: Option<Key>,
    pub key_confidence: f32,
    pub tuning_cents: f32,
    /// Loudness intégrée (LUFS) ; `None` pour un fichier silencieux.
    pub lufs: Option<f32>,
    pub peak: f32,
    pub auto_gain_db: f32,
    pub silence: Silence,
    pub sections: Vec<Section>,
    pub descriptors: Descriptors,
    pub suggested_genre: Option<String>,
}

pub struct Output {
    pub analysis: Analysis,
    pub waveform: Waveform,
    pub fingerprint: Vec<u32>,
}

#[derive(Debug, thiserror::Error)]
pub enum AnalyzeError {
    #[error("analyse annulée")]
    Cancelled,
    #[error("morceau trop court pour être analysé")]
    TooShort,
}

/// Gain appliqué pour atteindre [`TARGET_LUFS`] sans dépasser -0,5 dBFS en crête.
pub fn auto_gain(lufs: f32, peak: f32) -> f32 {
    let room = -0.5 - 20.0 * peak.max(1e-4).log10();
    (TARGET_LUFS - lufs).clamp(-12.0, 12.0).min(room.max(-12.0))
}

/// Analyse complète. `progress` reçoit 0..1.
pub fn analyze(
    frames: &[Frame],
    sr: u32,
    opts: &Options,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Output, AnalyzeError> {
    let stop = || cancel.load(Ordering::Relaxed);
    let check = || if stop() { Err(AnalyzeError::Cancelled) } else { Ok(()) };
    if frames.len() < sr as usize / 2 {
        return Err(AnalyzeError::TooShort);
    }
    let dur = frames.len() as f64 / sr as f64;
    let mono: Vec<f32> = frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
    let silence = structure::silence(frames, sr);
    check()?;

    let mut meter = Loudness::new(sr as f32);
    let mut peak = 0.0f32;
    for f in frames {
        meter.push(*f);
        peak = peak.max(f[0].abs()).max(f[1].abs());
    }
    let lufs = Some(meter.integrated()).filter(|l| l.is_finite() && *l > -70.0);
    progress(0.15);
    check()?;

    let waveform = Waveform::compute(frames, sr);
    progress(0.3);
    check()?;

    let on = spectral::onsets(&mono, sr, &stop).ok_or(AnalyzeError::Cancelled)?;
    let tempo = lufs.and_then(|_| tempo::analyze(&mono, sr, &on, &opts.tempo));
    progress(0.65);
    check()?;

    let key = if lufs.is_some() { key::analyze(&mono, sr, &stop) } else { None };
    progress(0.8);
    check()?;

    let grid = tempo.as_ref().map(|t| t.grid.clone());
    let bpm = tempo.as_ref().map(|t| t.bpm);
    let default_grid = BeatGrid::constant(0.0, 120.0);
    let bars = structure::bars(frames, sr, grid.as_ref().unwrap_or(&default_grid));
    let sections = structure::sections(&bars, dur);
    check()?;
    let density = {
        let mut hits = 0;
        let thr = 1.2;
        for w in on.full.windows(3) {
            if w[1] > thr && w[1] >= w[0] && w[1] > w[2] {
                hits += 1;
            }
        }
        hits as f32 / (dur as f32).max(1.0)
    };
    let descriptors = structure::descriptors(&structure::DescriptorInput {
        mono: &mono,
        sr,
        lufs: lufs.unwrap_or(-60.0),
        bpm: bpm.unwrap_or(100.0),
        beat_strength: tempo.as_ref().map_or(0.0, |t| t.strength * t.confidence.sqrt()),
        minor: key.as_ref().is_some_and(|k| k.key.is_minor()),
        onset_density: density,
    });
    let suggested_genre = bpm.map(|b| {
        let sum = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
        let (l, m, h) = (sum(&bars.low), sum(&bars.mid), sum(&bars.high));
        structure::suggest_genre(b, &descriptors, l / (l + m + h).max(1e-9)).to_string()
    });
    progress(0.92);
    check()?;
    let fingerprint = fingerprint::compute(&mono, sr);
    progress(1.0);

    Ok(Output {
        analysis: Analysis {
            version: VERSION,
            duration: dur,
            bpm,
            bpm_confidence: tempo.as_ref().map_or(0.0, |t| t.confidence),
            grid,
            key: key.as_ref().map(|k| k.key),
            key_confidence: key.as_ref().map_or(0.0, |k| k.confidence),
            tuning_cents: key.as_ref().map_or(0.0, |k| k.tuning_cents),
            lufs,
            peak,
            auto_gain_db: lufs.map_or(0.0, |l| auto_gain(l, peak)),
            silence,
            sections,
            descriptors,
            suggested_genre,
        },
        waveform,
        fingerprint,
    })
}
