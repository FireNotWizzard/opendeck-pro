//! Enregistrement du set.

use std::time::Instant;

use opendeck_engine::encode::AudioFormat;
use opendeck_engine::recorder::{RecordConfig, RecordResult, Recording, sanitize_file_name};
use serde_json::{Value, json};

use crate::{App, Level, Result, text};

pub struct Active {
    pub rec: Recording,
    started: Instant,
}

impl Active {
    pub fn view(&self) -> Value {
        json!({ "name": self.rec.config.name, "format": self.rec.config.format, "split": self.rec.config.split,
            "seconds": self.started.elapsed().as_secs_f64() })
    }
}

/// Heure locale, utilisable dans un nom de fichier.
pub fn stamp() -> String {
    jiff::ZonedDateTime::now().strftime("%Y-%m-%d %Hh%Mm%S").to_string()
}

impl App {
    pub fn record_start(&self, format: Option<AudioFormat>, split: Option<bool>) -> Result<()> {
        let mut g = self.recording.lock();
        if g.is_some() {
            return Err(self.tr("Un enregistrement est déjà en cours.", "A recording is already running.").into());
        }
        let p = self.settings.read().record.clone();
        let config = RecordConfig {
            dir: p.dir.unwrap_or_else(|| self.paths.recordings()),
            name: sanitize_file_name(&format!("OpenDeck {}", stamp())),
            format: format.unwrap_or(p.format),
            split: split.unwrap_or(p.split),
        };
        // Les titres déjà à l'antenne ouvrent la tracklist.
        let st = self.engine.state();
        let on_air = |d: usize| crate::decks::audible(&st.decks[d], st.crossfader);
        let decks = self.decks.lock();
        let titles = decks.iter().enumerate().filter(|(d, _)| on_air(*d)).filter_map(|(_, s)| s.track.as_ref());
        let opening = titles.map(|t| (t.title.clone(), t.artist.clone())).collect();
        drop(decks);
        let rec = Recording::start(&self.engine, config, opening).map_err(text)?;
        *g = Some(Active { rec, started: Instant::now() });
        drop(g);
        self.touch();
        Ok(())
    }

    pub fn record_stop(&self) -> Result<Option<RecordResult>> {
        let Some(a) = self.recording.lock().take() else { return Ok(None) };
        let r = a.rec.finish().map_err(text)?;
        self.touch();
        self.toast(
            Level::Success,
            format!("{} ({:.0} s)", self.tr("Enregistrement terminé", "Recording saved"), r.seconds),
        );
        Ok(Some(r))
    }
}
