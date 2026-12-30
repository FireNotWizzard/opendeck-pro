//! Instantanés envoyés à l'interface.

use std::sync::atomic::Ordering;

use opendeck_engine::shared::EngineState;
use opendeck_library::model::Track;
use serde::Serialize;
use serde_json::{Value, json};

use crate::decks::{FlipInfo, StemView};
use crate::{App, Event};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeckInfo<'a> {
    load_id: u64,
    track: Option<&'a Track>,
    decoding: bool,
    anchors: Vec<opendeck_engine::grid::Anchor>,
    sections: &'a [opendeck_analyzer::Section],
    cues: &'a [opendeck_library::model::Cue],
    vocals: &'a [[f32; 2]],
    stems: &'a StemView,
    flips: &'a [FlipInfo],
    flip_ready: bool,
    has_video: bool,
    has_lyrics: bool,
}

impl App {
    pub fn app_state(&self) -> Value {
        let decks: Vec<Value> = {
            let g = self.decks.lock();
            g.iter()
                .map(|s| {
                    let path = s.track.as_ref().map(|t| std::path::Path::new(&t.path));
                    let info = DeckInfo {
                        load_id: s.load_id,
                        track: s.track.as_ref(),
                        decoding: s.audio.as_ref().is_some_and(|a| !a.is_complete()),
                        anchors: s.grid.as_ref().map(|g| g.anchors().to_vec()).unwrap_or_default(),
                        sections: s.analysis.as_ref().map_or(&[], |a| &a.sections),
                        cues: &s.cues,
                        vocals: &s.vocals,
                        stems: &s.stems,
                        flips: &s.flips,
                        flip_ready: s.flip_ready,
                        has_video: path.is_some_and(crate::video::is_video),
                        has_lyrics: path.is_some_and(|p| crate::video::cdg_path(p).is_some()),
                    };
                    serde_json::to_value(info).unwrap_or(Value::Null)
                })
                .collect()
        };
        let q = self.analysis_status();
        let audio = self.audio.lock().as_ref().map(|a| a.status().clone());
        let hw = self.hw.lock().view();
        let recording = self.recording.lock().as_ref().map(|r| r.view());
        let broadcast = self.broadcast.lock().as_ref().map(|b| b.status());
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "revision": self.version.load(Ordering::Relaxed),
            "decks": decks,
            "mirror": &*self.mirror.lock(),
            "sampler": self.sampler_view(),
            "automix": self.automix.lock().view(),
            "analysis": { "pending": q.pending, "running": q.running, "paused": q.paused },
            "audio": audio,
            "hardware": hw,
            "recording": recording,
            "broadcast": broadcast,
            "timeline": self.preview.lock().view(),
            "portal": self.portal.lock().as_ref().map(|p| p.view()),
            "session": self.session.load(Ordering::Relaxed),
            "sessionAt": self.session_at.load(Ordering::Relaxed),
            "jobs": self.jobs.list(),
            "settings": &*self.settings.read(),
        })
    }

    /// Instantané du moteur, complété par la pré-écoute et la charge du processus.
    pub(crate) fn engine_json(&self, st: &EngineState) -> Value {
        let mut v = serde_json::to_value(st).unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            let (cpu, ram, rate, total) = {
                let m = self.meters.lock();
                (m.cpu, m.ram_mb, m.midi_rate, m.midi_total)
            };
            o.insert("previewSec".into(), json!(self.preview.lock().position()));
            o.insert("cpu".into(), json!(cpu.round()));
            o.insert("ramMb".into(), json!(ram));
            o.insert("midiRate".into(), json!(rate));
            o.insert("midiTotal".into(), json!(total));
            o.insert("guide".into(), json!(self.guide.lock().decks()));
        }
        v
    }

    pub(crate) fn push_engine(&self, st: &EngineState) {
        self.bus.emit(&Event::Engine { state: self.engine_json(st) });
    }
}
