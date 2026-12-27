//! Dossiers surveillés : les nouveaux fichiers sont importés dès que leur copie est terminée.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::error::{LibError, Result};
use crate::validate::has_audio_extension;

pub struct FolderWatcher {
    watcher: Option<RecommendedWatcher>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub roots: Vec<PathBuf>,
}

impl FolderWatcher {
    /// `on_change` reçoit des fichiers audio stables depuis au moins `settle` (copie finie) ;
    /// les fichiers disparus sont signalés avec `false`.
    pub fn start(
        roots: &[PathBuf],
        settle: Duration,
        on_change: impl Fn(Vec<(PathBuf, bool)>) + Send + 'static,
    ) -> Result<Self> {
        let io = |e: notify::Error| LibError::Rejected(format!("surveillance impossible : {e}"));
        let (tx, rx) = channel::<PathBuf>();
        let mut w = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
            if let Ok(ev) = ev
                && !matches!(ev.kind, EventKind::Access(_))
            {
                for p in ev.paths.into_iter().filter(|p| has_audio_extension(p) || p.is_dir()) {
                    let _ = tx.send(p);
                }
            }
        })
        .map_err(io)?;
        for r in roots {
            w.watch(r, RecursiveMode::Recursive).map_err(io)?;
        }
        let thread = std::thread::Builder::new().name("odp-watch".into()).spawn(move || {
            let mut pending: HashMap<PathBuf, (Instant, u64)> = HashMap::new();
            loop {
                match rx.recv_timeout(settle / 4) {
                    Ok(p) if p.is_dir() => {
                        for f in crate::scan::audio_files(&p) {
                            let n = size(&f);
                            pending.insert(f, (Instant::now(), n));
                        }
                    }
                    Ok(p) => {
                        let n = size(&p);
                        pending.insert(p, (Instant::now(), n));
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                let mut ready = vec![];
                pending.retain(|p, (t, n)| {
                    let now = size(p);
                    if now != *n {
                        (*t, *n) = (Instant::now(), now);
                    }
                    let ok = t.elapsed() >= settle;
                    if ok {
                        ready.push((p.clone(), p.is_file()));
                    }
                    !ok
                });
                if !ready.is_empty() {
                    on_change(ready);
                }
            }
        })?;
        Ok(Self { watcher: Some(w), thread: Some(thread), roots: roots.to_vec() })
    }
}

fn size(p: &Path) -> u64 {
    p.metadata().map_or(0, |m| m.len())
}

impl Drop for FolderWatcher {
    fn drop(&mut self) {
        // Fermer l'émetteur réveille puis termine le fil.
        self.watcher.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
