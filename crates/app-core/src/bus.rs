//! Événements vers les interfaces (fenêtre Tauri, navigateur de développement) et travaux de fond.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    /// Instantané du moteur, environ 40 fois par seconde.
    Engine {
        state: Value,
    },
    /// État applicatif complet, à chaque changement.
    App {
        state: Value,
    },
    Toast {
        level: Level,
        text: String,
    },
    /// La bibliothèque a changé : relire la liste affichée.
    Library,
    /// Geste du contrôleur destiné à l'interface.
    Ui {
        action: &'static str,
        deck: Option<u8>,
        value: f32,
    },
    Learned {
        /// Nom de l'appareil manipulé, à enregistrer dans le profil.
        device: String,
        usb: Option<String>,
        source: Value,
        kind: Value,
    },
    /// Moniteur MIDI, soixante images par seconde au plus.
    Monitor {
        frame: Box<opendeck_hardware::hub::MonitorFrame>,
    },
    Sim {
        state: Value,
    },
    Job {
        job: Job,
    },
}

#[derive(Default)]
pub struct Bus {
    subs: Mutex<Vec<Sender<Arc<str>>>>,
}

impl Bus {
    pub fn subscribe(&self) -> Receiver<Arc<str>> {
        let (tx, rx) = bounded(1_024);
        self.subs.lock().push(tx);
        rx
    }

    pub fn emit(&self, e: &Event) {
        let mut s = self.subs.lock();
        if s.is_empty() {
            return;
        }
        let Ok(json) = serde_json::to_string(e) else { return };
        let json: Arc<str> = json.into();
        // Une interface figée perd des messages, elle ne bloque jamais le reste.
        s.retain(|t| !matches!(t.try_send(json.clone()), Err(TrySendError::Disconnected(_))));
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: u64,
    pub kind: &'static str,
    pub label: String,
    pub progress: f32,
    /// `running`, `done`, `failed` ou `cancelled`.
    pub state: &'static str,
    pub message: Option<String>,
    pub result: Option<Value>,
}

struct Entry {
    job: Job,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Jobs {
    next: AtomicU64,
    all: Mutex<BTreeMap<u64, Entry>>,
}

/// Donné au code d'un travail pour signaler sa progression et consulter l'annulation.
pub struct JobCtx {
    pub cancel: Arc<AtomicBool>,
    id: u64,
    jobs: Arc<Jobs>,
    bus: Arc<Bus>,
    last: Mutex<Option<Instant>>,
}

impl JobCtx {
    pub fn progress(&self, p: f32) {
        let mut l = self.last.lock();
        if l.is_some_and(|t| t.elapsed() < Duration::from_millis(100)) && p < 1.0 {
            return;
        }
        *l = Some(Instant::now());
        let mut g = self.jobs.all.lock();
        if let Some(e) = g.get_mut(&self.id) {
            e.job.progress = p.clamp(0.0, 1.0);
            let job = e.job.clone();
            drop(g);
            self.bus.emit(&Event::Job { job });
        }
    }

    pub fn steps(&self, done: usize, total: usize) {
        self.progress(if total == 0 { 1.0 } else { done as f32 / total as f32 });
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

impl Jobs {
    /// Lance `work` dans un fil dédié. Le résultat est annoncé par un événement `Job`.
    pub fn spawn(
        self: &Arc<Self>,
        bus: &Arc<Bus>,
        kind: &'static str,
        label: String,
        work: impl FnOnce(&JobCtx) -> Result<Value, String> + Send + 'static,
    ) -> Result<u64, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let job = Job { id, kind, label, progress: 0.0, state: "running", message: None, result: None };
        {
            let mut g = self.all.lock();
            g.insert(id, Entry { job: job.clone(), cancel: cancel.clone() });
            // Garde les vingt derniers travaux terminés.
            let done: Vec<u64> = g.iter().filter(|e| e.1.job.state != "running").map(|e| *e.0).collect();
            done.iter().take(done.len().saturating_sub(20)).for_each(|k| {
                g.remove(k);
            });
        }
        bus.emit(&Event::Job { job });
        let ctx = JobCtx { cancel, id, jobs: self.clone(), bus: bus.clone(), last: Mutex::new(None) };
        std::thread::Builder::new()
            .name(format!("odp-{kind}"))
            .spawn(move || {
                let r = work(&ctx);
                let mut g = ctx.jobs.all.lock();
                let Some(e) = g.get_mut(&id) else { return };
                match r {
                    Ok(v) => {
                        e.job.state = "done";
                        e.job.progress = 1.0;
                        e.job.result = Some(v);
                    }
                    Err(m) => {
                        e.job.state = if ctx.cancelled() { "cancelled" } else { "failed" };
                        e.job.message = Some(m);
                    }
                }
                let job = e.job.clone();
                drop(g);
                ctx.bus.emit(&Event::Job { job });
            })
            .map_err(|e| e.to_string())?;
        Ok(id)
    }

    pub fn cancel(&self, id: u64) {
        if let Some(e) = self.all.lock().get(&id) {
            e.cancel.store(true, Ordering::Release);
        }
    }

    pub fn cancel_all(&self) {
        self.all.lock().values().for_each(|e| e.cancel.store(true, Ordering::Release));
    }

    pub fn list(&self) -> Vec<Job> {
        self.all.lock().values().map(|e| e.job.clone()).collect()
    }

    pub fn get(&self, id: u64) -> Option<Job> {
        self.all.lock().get(&id).map(|e| e.job.clone())
    }
}
