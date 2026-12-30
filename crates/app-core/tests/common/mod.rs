//! Outils communs : une application complète, sortie audio virtuelle, dans un dossier temporaire.
#![allow(dead_code)]

pub mod net;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use opendeck_core::{App, Options, Paths};
use opendeck_engine::shared::{DeckState, EngineState};
use opendeck_engine::synth::{groove, write_wav};
use serde_json::{Value, json};

pub const SR: u32 = 44_100;
const CHORD: [f32; 3] = [220.0, 277.2, 329.6];

pub struct Rig {
    pub app: Arc<App>,
    pub dir: Arc<tempfile::TempDir>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        // Sur une machine d'intégration, cet état est tout ce qui reste pour comprendre un délai dépassé.
        if std::thread::panicking() {
            let st = self.st();
            for (i, d) in st.decks.iter().enumerate().filter(|(_, d)| d.load_id != 0) {
                eprintln!("deck {i} : {}", serde_json::to_string(d).unwrap_or_default());
            }
            eprintln!(
                "horloge {} BPM, {} trames, charge {:.2}, XRUN {}",
                st.clock_bpm, st.frames, st.dsp_load, st.xruns
            );
        }
        self.app.shutdown();
    }
}

pub fn wait<T>(what: &str, secs: f64, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "délai dépassé : {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn until(what: &str, secs: f64, mut f: impl FnMut() -> bool) {
    wait(what, secs, || f().then_some(()));
}

pub fn track(dir: &Path, name: &str, bpm: f64, secs: f64) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join(name);
    write_wav(&p, SR, &groove(bpm, secs, SR, 0.0, Some(&CHORD))).unwrap();
    p
}

impl Rig {
    pub fn new() -> Self {
        let _ = tracing_subscriber::fmt().with_max_level(tracing::Level::WARN).with_test_writer().try_init();
        Self::at(Arc::new(tempfile::tempdir().unwrap()), "app")
    }

    pub fn at(dir: Arc<tempfile::TempDir>, name: &str) -> Self {
        let app = App::start(
            Paths::within(&dir.path().join(name)),
            Options { virtual_audio: true, volatile_secrets: true, ..Default::default() },
        );
        Self { app: app.unwrap(), dir }
    }

    pub fn restart(self, name: &str) -> Self {
        let dir = self.dir.clone();
        drop(self);
        Self::at(dir, name)
    }

    pub fn path(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    pub fn try_call(&self, v: Value) -> Result<Value, String> {
        self.app.call(serde_json::from_value(v).map_err(|e| e.to_string())?)
    }

    pub fn call(&self, v: Value) -> Value {
        let s = v.to_string();
        self.try_call(v).unwrap_or_else(|e| panic!("{s} : {e}"))
    }

    pub fn deck_cmd(&self, deck: u8, cmd: Value) {
        self.call(json!({ "op": "engine", "cmds": [{ "target": "deck", "deck": deck, "cmd": cmd }] }));
    }

    pub fn st(&self) -> EngineState {
        self.app.engine.state()
    }

    pub fn deck(&self, d: usize) -> DeckState {
        self.app.engine.shared().decks[d].snapshot()
    }

    pub fn state(&self) -> Value {
        self.app.app_state()
    }

    /// Attend la fin d'un travail de fond et renvoie son résultat.
    pub fn job(&self, id: Value) -> Result<Value, String> {
        self.job_within(id, 90.0)
    }

    pub fn job_within(&self, id: Value, secs: f64) -> Result<Value, String> {
        let id = id.as_u64().unwrap();
        let j = wait("travail de fond", secs, || self.app.jobs.get(id).filter(|j| j.state != "running"));
        if j.state == "done" { Ok(j.result.unwrap_or(Value::Null)) } else { Err(j.message.unwrap_or_default()) }
    }

    pub fn import(&self, files: &[PathBuf]) -> Vec<i64> {
        let r = self.job(self.call(json!({ "op": "import", "paths": files }))).unwrap();
        self.app.wait_analysis();
        // L'ordre d'import suit celui de la liste.
        let ids: Vec<i64> = serde_json::from_value(r["ids"].clone()).unwrap();
        assert_eq!(ids.len(), files.len(), "{r}");
        ids
    }

    pub fn load(&self, deck: usize, id: i64) {
        self.call(json!({ "op": "load", "deck": deck, "id": id }));
        let want = self.state()["decks"][deck]["loadId"].as_u64().unwrap();
        until("chargement", 5.0, || self.deck(deck).load_id == want && self.deck(deck).bpm > 0.0);
        until("décodage", 20.0, || self.state()["decks"][deck]["decoding"] == false);
    }
}
