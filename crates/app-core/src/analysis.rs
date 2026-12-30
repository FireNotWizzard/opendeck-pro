//! Analyse en tâche de fond, dossiers surveillés et analyse pendant les temps morts.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use opendeck_analyzer::queue::{JobQueue, Priority, QueueStatus};
use opendeck_analyzer::{Options, analyze};
use opendeck_engine::decode::{DecodeError, decode_all};
use opendeck_engine::shared::EngineState;
use opendeck_library::watch::FolderWatcher;
use serde_json::json;

use crate::diag::Meters;
use crate::{App, Event, Level, Result, Settings, text};

const RATE: u32 = 44_100;
/// Délai sans lecture avant d'analyser le reste de la bibliothèque.
const QUIET: Duration = Duration::from_secs(60);

impl App {
    pub(crate) fn start_analysis(self: &Arc<Self>, workers: usize) {
        let w = Arc::downgrade(self);
        let q = JobQueue::new("odp-analyse", workers, move |id: &i64, (), cancel: &AtomicBool| {
            let Some(app) = w.upgrade() else { return };
            match app.analyze_one(*id, cancel) {
                Ok(()) => {}
                Err(_) if cancel.load(std::sync::atomic::Ordering::Relaxed) => {}
                Err(e) => {
                    tracing::warn!(track = id, error = %e, "analyse impossible");
                    app.meters.lock().failed.insert(*id);
                }
            }
            app.touch();
        });
        // L'ancienne file est arrêtée après le remplacement, hors du verrou.
        let old = self.analysis.lock().replace(q);
        drop(old);
    }

    /// Nombre d'analyses simultanées pour cette exécution, sans changer le réglage enregistré.
    pub fn set_workers(self: &Arc<Self>, n: usize) {
        self.start_analysis(n.clamp(1, 64));
    }

    fn analyze_one(self: &Arc<Self>, id: i64, cancel: &AtomicBool) -> Result<()> {
        let t = self.lib.track(id).map_err(text)?;
        let tempo = self.settings.read().library.tempo;
        let frames = decode_all(&self.whole_file(&t)?, RATE, cancel).map_err(|e: DecodeError| text(e))?;
        let out = analyze(&frames, RATE, &Options { tempo }, cancel, &|_| {}).map_err(text)?;
        drop(frames);
        self.lib.save_analysis(id, &out).map_err(text)?;
        self.meters.lock().failed.remove(&id);
        self.refresh_decks(id);
        self.organize_new(id, &t.source);
        self.bus.emit(&Event::Library);
        Ok(())
    }

    pub fn analyze_tracks(&self, ids: &[i64], p: Priority) {
        if let Some(q) = &*self.analysis.lock() {
            ids.iter().for_each(|id| q.push(*id, p, ()));
        }
        self.touch();
    }

    pub fn cancel_analysis(&self) {
        if let Some(q) = &*self.analysis.lock() {
            q.cancel_all();
        }
        self.touch();
    }

    pub(crate) fn analysis_status(&self) -> QueueStatus {
        self.analysis.lock().as_ref().map(JobQueue::status).unwrap_or_default()
    }

    /// Attend la fin des analyses en cours (outil en ligne de commande, tests).
    pub fn wait_analysis(&self) {
        while {
            let s = self.analysis_status();
            s.pending + s.running > 0
        } {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub(crate) fn idle_analysis(&self, st: &EngineState) {
        let busy = st.decks.iter().any(|d| d.playing) || self.recording.lock().is_some();
        let mut m = self.meters.lock();
        if busy {
            m.quiet_since = Instant::now();
        }
        // Processeur audio très chargé : les analyses attendent.
        let hot = st.dsp_load > 0.75;
        let due = !busy && m.quiet_since.elapsed() > QUIET;
        let failed = m.failed.clone();
        drop(m);
        if let Some(q) = &*self.analysis.lock() {
            if q.status().paused != hot {
                q.set_paused(hot);
            }
            if due && self.settings.read().library.analyze_idle && q.status().pending == 0 {
                match self.lib.unanalyzed() {
                    Ok(ids) => {
                        ids.iter().filter(|i| !failed.contains(i)).take(8).for_each(|i| q.push(*i, Priority::Idle, ()))
                    }
                    Err(e) => tracing::warn!(error = %e, "liste à analyser illisible"),
                }
            }
        }
    }

    pub(crate) fn start_watch(self: &Arc<Self>, s: &Settings) {
        let roots: Vec<PathBuf> = s.library.watch.iter().filter(|p| p.is_dir()).cloned().collect();
        let old = self.watcher.lock().take();
        drop(old);
        if roots.is_empty() {
            return;
        }
        let w = Arc::downgrade(self);
        match FolderWatcher::start(&roots, Duration::from_secs(2), move |changes| {
            let Some(app) = w.upgrade() else { return };
            let new: Vec<PathBuf> = changes.iter().filter(|c| c.1).map(|c| c.0.clone()).collect();
            if changes.iter().any(|c| !c.1) {
                let _ = app.lib.check_missing();
            }
            app.import_quietly(&new, "watch");
        }) {
            Ok(f) => *self.watcher.lock() = Some(f),
            Err(e) => self.toast(Level::Warning, e.to_string()),
        }
        // Ce qui a été déposé pendant que l'application était fermée.
        let w = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("odp-watch-scan".into()).spawn(move || {
            if let Some(a) = w.upgrade() {
                a.import_quietly(&roots, "watch");
            }
        });
    }

    /// Même travail que la surveillance, à la demande : un disque réseau ne prévient pas toujours de ses changements.
    pub fn refresh(self: &Arc<Self>) -> Result<()> {
        let app = self.clone();
        let label = self.tr("Relecture des dossiers", "Rescanning folders").to_string();
        self.jobs.spawn(&self.bus, "refresh", label, move |_| {
            app.lib.check_missing().map_err(text)?;
            let roots: Vec<PathBuf> =
                app.settings.read().library.watch.iter().filter(|p| p.is_dir()).cloned().collect();
            app.import_quietly(&roots, "watch");
            app.bus.emit(&Event::Library);
            Ok(serde_json::Value::Null)
        })?;
        Ok(())
    }

    pub(crate) fn import_quietly(self: &Arc<Self>, paths: &[PathBuf], source: &str) {
        match self.lib.import(paths, source, &AtomicBool::new(false), &|_, _| {}) {
            Ok(r) => {
                if self.settings.read().library.analyze_new {
                    self.analyze_tracks(&r.added, Priority::Normal);
                }
                if !r.added.is_empty() || !r.updated.is_empty() {
                    self.settle_wanted();
                    self.bus.emit(&Event::Library);
                }
            }
            Err(e) => tracing::warn!(error = %e, "import automatique interrompu"),
        }
    }

    /// Import demandé par l'utilisateur, avec progression.
    pub fn import(self: &Arc<Self>, paths: Vec<PathBuf>, source: &'static str) -> Result<u64> {
        let app = self.clone();
        let label = self.tr("Import de musique", "Importing music").to_string();
        self.jobs.spawn(&self.bus, "import", label, move |c| {
            let r = app.lib.import(&paths, source, &c.cancel, &|n, t| c.steps(n, t)).map_err(text)?;
            if app.settings.read().library.analyze_new {
                app.analyze_tracks(&r.added, Priority::Normal);
            }
            app.settle_wanted();
            app.bus.emit(&Event::Library);
            app.touch();
            // Fichiers désignés un par un, dans l'ordre : l'interface les charge là où on les a déposés.
            let files: Vec<i64> = paths
                .iter()
                .take(200)
                .filter_map(|p| opendeck_library::paths::absolute(p).ok())
                .filter_map(|p| app.lib.track_by_path(&p.to_string_lossy()).ok().flatten())
                .map(|t| t.id)
                .collect();
            Ok(json!({ "files": files, "added": r.added.len(), "updated": r.updated.len(), "unchanged": r.unchanged,
                "rejected": r.rejected, "rejectedCount": r.rejected_count, "ids": r.added }))
        })
    }

    fn organize_new(&self, id: i64, source: &str) {
        let s = self.settings.read().library.clone();
        let Some(root) = s.organize_root.filter(|_| s.organize_new && source == "watch") else { return };
        let r = self
            .lib
            .organize_preview(&[id], &root, &s.template)
            .and_then(|m| self.lib.organize_apply(&m, &root, &|_, _| {}));
        if let Err(e) = r {
            tracing::warn!(error = %e, "rangement automatique impossible");
        }
    }
}

impl Default for Meters {
    fn default() -> Self {
        Self::new()
    }
}
