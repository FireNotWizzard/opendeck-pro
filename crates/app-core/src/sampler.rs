//! Banques de samples : fichiers, capture depuis une boucle, sons d'usine synthétisés.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use opendeck_engine::decode::decode_all;
use opendeck_engine::engine::Msg;
use opendeck_engine::sampler::Sample;
use opendeck_engine::synth;
use opendeck_engine::{Frame, NUM_SAMPLER_BANKS, NUM_SAMPLER_SLOTS};
use opendeck_library::validate::clean_text;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::mirror::Mirror;
use crate::{App, Result, text};

/// Un sample trop long sature la mémoire : dix minutes suffisent largement.
const MAX_SECS: usize = 600;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SampleMeta {
    pub name: String,
    pub bpm: f64,
    pub seconds: f64,
    pub color: String,
}

pub(crate) type Meta = Vec<Vec<Option<SampleMeta>>>;

fn check(bank: u8, slot: u8) -> Result<()> {
    if (bank as usize) < NUM_SAMPLER_BANKS && (slot as usize) < NUM_SAMPLER_SLOTS {
        Ok(())
    } else {
        Err("emplacement de sampler inconnu".into())
    }
}

impl App {
    fn sample_path(&self, bank: usize, slot: usize) -> PathBuf {
        self.paths.samples().join(format!("b{bank}s{slot}.wav"))
    }

    fn sampler_meta(&self) -> Meta {
        let mut m: Meta = self
            .lib
            .doc("state", "sampler")
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        m.resize_with(NUM_SAMPLER_BANKS, Vec::new);
        m.iter_mut().for_each(|b| b.resize(NUM_SAMPLER_SLOTS, None));
        m
    }

    pub(crate) fn sampler_view(&self) -> Value {
        json!(self.sampler_meta())
    }

    /// Remet effets, motifs et samples dans l'état de la dernière session.
    /// Retrouve les réglages du dernier passage ; [`Self::send_performance`] les donne au moteur.
    pub(crate) fn restore_performance(&self) {
        let saved = self.lib.doc("state", "performance").ok().flatten();
        let m = saved.and_then(|j| serde_json::from_str::<Mirror>(&j).ok()).unwrap_or_default().sanitized();
        *self.mirror.lock() = m;
        let first = matches!(self.lib.doc("state", "sampler"), Ok(None));
        if first && let Err(e) = self.factory_samples() {
            tracing::warn!(error = %e, "sons d'usine non installés");
        }
    }

    pub(crate) fn send_performance(&self) {
        let cmds = self.mirror.lock().commands();
        if !self.engine.send_all(cmds) {
            tracing::warn!("effets et motifs partiellement restaurés");
        }
    }

    /// Tous les sons de toutes les banques, en mémoire : combien sont prêts, combien sont illisibles.
    pub(crate) fn load_samples(&self) -> (usize, usize) {
        let (mut ready, mut bad) = (0, 0);
        for (b, bank) in self.sampler_meta().iter().enumerate() {
            for (s, meta) in bank.iter().enumerate() {
                let Some(meta) = meta else { continue };
                match decode_all(&self.sample_path(b, s), self.engine.sample_rate(), &AtomicBool::new(false)) {
                    Ok(f) => {
                        self.give_sample(b, s, Some((f, meta.bpm)));
                        ready += 1;
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, bank = b, slot = s, "sample illisible");
                        bad += 1;
                    }
                }
            }
        }
        (ready, bad)
    }

    pub(crate) fn save_performance(&self) {
        let j = serde_json::to_string(&*self.mirror.lock());
        if let Ok(j) = j
            && let Err(e) = self.lib.save_doc("state", "performance", &j)
        {
            tracing::warn!(error = %e, "état des effets non enregistré");
        }
    }

    fn factory_samples(&self) -> Result<()> {
        let sr = self.engine.sample_rate();
        for (k, name) in synth::DRUM_NAMES.iter().enumerate() {
            self.store_sample(0, k, name, 0.0, &synth::drum(k, sr as f32), false)?;
        }
        Ok(())
    }

    fn give_sample(&self, bank: usize, slot: usize, s: Option<(Vec<Frame>, f64)>) {
        let sample = s.map(|(f, bpm)| Arc::new(Sample { frames: f.into_boxed_slice(), bpm }));
        self.engine.post(Msg::Sample { bank: bank as u8, slot: slot as u8, sample });
    }

    fn store_sample(&self, bank: usize, slot: usize, name: &str, bpm: f64, f: &[Frame], give: bool) -> Result<()> {
        std::fs::create_dir_all(self.paths.samples()).map_err(text)?;
        let sr = self.engine.sample_rate();
        synth::write_wav(&self.sample_path(bank, slot), sr, f).map_err(text)?;
        let mut m = self.sampler_meta();
        m[bank][slot] = Some(SampleMeta {
            name: clean_text(name, 60),
            bpm,
            seconds: f.len() as f64 / sr as f64,
            color: String::new(),
        });
        self.save_meta(&m)?;
        if give {
            self.give_sample(bank, slot, Some((f.to_vec(), bpm)));
        }
        Ok(())
    }

    fn save_meta(&self, m: &Meta) -> Result<()> {
        self.lib.save_doc("state", "sampler", &serde_json::to_string(m).map_err(text)?).map_err(text)?;
        self.touch();
        Ok(())
    }

    /// Charge un fichier audio ou un morceau de la bibliothèque.
    pub fn sampler_load(&self, bank: u8, slot: u8, path: &Path, bpm: f64, name: &str) -> Result<()> {
        check(bank, slot)?;
        opendeck_library::validate::check_audio(path, opendeck_library::validate::MAX_AUDIO).map_err(text)?;
        let sr = self.engine.sample_rate();
        let f = decode_all(path, sr, &AtomicBool::new(false)).map_err(text)?;
        if f.len() > MAX_SECS * sr as usize {
            return Err(self.tr("Ce fichier dépasse dix minutes.", "This file is longer than ten minutes.").into());
        }
        let bpm = if bpm.is_finite() && (20.0..=400.0).contains(&bpm) { bpm } else { 0.0 };
        self.store_sample(bank as usize, slot as usize, name, bpm, &f, true)
    }

    /// Capture en direct la boucle active d'un deck (ou quatre temps à défaut).
    pub fn sampler_capture(&self, deck: usize, bank: u8, slot: u8) -> Result<()> {
        check(bank, slot)?;
        let st = self.engine.shared().decks[deck].snapshot();
        let (audio, grid, title) = {
            let g = self.decks.lock();
            let s = &g[deck];
            (s.audio.clone(), s.grid.clone(), s.track.as_ref().map(|t| t.title.clone()).unwrap_or_default())
        };
        let audio = audio.ok_or_else(|| self.tr("Aucun morceau sur ce deck.", "No track on this deck.").to_string())?;
        let bpm = grid.as_ref().map_or(0.0, |g| g.bpm_at(st.position));
        let (a, b) = match (st.loop_active, st.loop_in, st.loop_out, &grid) {
            (true, Some(a), Some(b), _) => (a, b),
            (_, _, _, Some(g)) => {
                let from = g.beat_at(st.position).floor();
                (g.pos_at(from), g.pos_at(from + 4.0))
            }
            _ => (st.position, st.position + 2.0),
        };
        let sr = audio.sample_rate() as f64;
        let start = (a.max(0.0) * sr) as usize;
        let len = (((b - a) * sr) as usize).min(MAX_SECS * sr as usize).min(audio.len().saturating_sub(start));
        if len < 64 || !(start..start + len).step_by(4_096).all(|i| audio.is_ready_at(i as isize)) {
            return Err(self.tr("Rien à capturer ici.", "Nothing to capture here.").into());
        }
        let mut f = audio.copy_range(start, len);
        // Fondus de 2 ms : pas de clic si la coupe ne tombe pas sur un zéro.
        let n = (sr * 0.002) as usize;
        for i in 0..n.min(len / 2) {
            let g = i as f32 / n as f32;
            f[i] = f[i].map(|x| x * g);
            f[len - 1 - i] = f[len - 1 - i].map(|x| x * g);
        }
        self.store_sample(bank as usize, slot as usize, &title, bpm, &f, true)
    }

    pub fn sampler_clear(&self, bank: u8, slot: u8) -> Result<()> {
        check(bank, slot)?;
        let mut m = self.sampler_meta();
        m[bank as usize][slot as usize] = None;
        self.save_meta(&m)?;
        self.give_sample(bank as usize, slot as usize, None);
        let _ = std::fs::remove_file(self.sample_path(bank as usize, slot as usize));
        Ok(())
    }

    pub fn sampler_edit(&self, bank: u8, slot: u8, name: Option<String>, color: Option<String>) -> Result<()> {
        check(bank, slot)?;
        let mut m = self.sampler_meta();
        let Some(s) = &mut m[bank as usize][slot as usize] else {
            return Err(self.tr("Emplacement vide.", "Empty slot.").into());
        };
        if let Some(n) = name {
            s.name = clean_text(&n, 60);
        }
        if let Some(c) = color {
            s.color = opendeck_library::model::clean_color(&c);
        }
        self.save_meta(&m)
    }
}
