//! Démarrage suivi étape par étape. L'écran de chargement ne montre que ce qui se passe vraiment :
//! une étape est « faite » quand son travail l'est, jamais au bout d'un délai.

use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;

use crate::bus::Level;
use crate::{App, Lang, text};

/// Au-delà, le reste de l'application n'attend plus la carte son : elle s'ajoutera quand elle répondra.
pub(crate) const AUDIO_PATIENCE: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Audio,
    Controllers,
    Library,
    Samples,
    Models,
    Session,
}

const STEPS: [&str; 6] = ["audio", "controllers", "library", "samples", "models", "session"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Wait,
    Run,
    Done,
    /// Terminée, ou abandonnée, avec un problème : l'application s'ouvre quand même.
    Warn,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct StepView {
    pub id: &'static str,
    pub state: State,
    pub detail: String,
    /// Temps passé sur l'étape, en millisecondes.
    pub ms: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct BootView {
    pub lang: Option<Lang>,
    /// L'application répond : on peut entrer sans attendre la fin.
    pub ready: bool,
    pub error: Option<String>,
    pub steps: Vec<StepView>,
    pub ms: u32,
}

struct Inner {
    lang: Option<Lang>,
    ready: bool,
    error: Option<String>,
    steps: [(State, String, Option<Instant>, u32); 6],
}

pub struct Boot {
    start: Instant,
    inner: Mutex<Inner>,
}

impl Default for Boot {
    fn default() -> Self {
        let inner = Inner { lang: None, ready: false, error: None, steps: Default::default() };
        Self { start: Instant::now(), inner: Mutex::new(inner) }
    }
}

fn ms(d: Duration) -> u32 {
    d.as_millis().min(u32::MAX as u128) as u32
}

impl Boot {
    pub fn view(&self) -> BootView {
        let g = self.inner.lock();
        let steps = STEPS
            .iter()
            .zip(&g.steps)
            .map(|(id, (state, detail, at, took))| StepView {
                id,
                state: *state,
                detail: detail.clone(),
                ms: if *state == State::Run { at.map_or(0, |t| ms(t.elapsed())) } else { *took },
            })
            .collect();
        BootView { lang: g.lang, ready: g.ready, error: g.error.clone(), steps, ms: ms(self.start.elapsed()) }
    }

    pub(crate) fn begin(&self, s: Step) {
        let e = &mut self.inner.lock().steps[s as usize];
        if e.0 == State::Wait {
            (e.0, e.2) = (State::Run, Some(Instant::now()));
        }
    }

    pub(crate) fn end(&self, s: Step, ok: bool, detail: impl Into<String>) {
        let detail = detail.into();
        let mut g = self.inner.lock();
        let e = &mut g.steps[s as usize];
        // Seule la première fin compte : un contrôleur rebranché plus tard ne rouvre pas le démarrage.
        if e.0 != State::Run {
            return;
        }
        e.3 = e.2.map_or(0, |t| ms(t.elapsed()));
        (e.0, e.1) = (if ok { State::Done } else { State::Warn }, detail);
        tracing::info!(etape = STEPS[s as usize], ms = e.3, ok, detail = %e.1, "démarrage");
    }

    /// Attend la fin d'une étape, au plus `limit`.
    pub(crate) fn wait(&self, s: Step, limit: Duration) {
        let end = Instant::now() + limit;
        while self.inner.lock().steps[s as usize].0 == State::Run && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(crate) fn lang(&self, l: Lang) {
        self.inner.lock().lang = Some(l);
    }

    /// À appeler quand l'interface peut parler à l'application.
    pub fn ready(&self) {
        self.inner.lock().ready = true;
    }

    /// Démarrage impossible : l'écran de chargement dit pourquoi.
    pub fn fail(&self, why: impl Into<String>) {
        self.inner.lock().error = Some(why.into());
    }
}

/// Fait `f` dans un autre fil et n'attend pas plus de `limit`. Un pilote bloqué ne bloque pas l'application.
pub(crate) fn within<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("odp-essai".into())
        .spawn(move || {
            let _ = tx.send(f());
        })
        .ok()?;
    rx.recv_timeout(limit).ok()
}

impl App {
    /// Étapes qui se terminent pendant que l'application répond déjà.
    pub(crate) fn boot_background(self: &Arc<Self>, boot: &Arc<Boot>) {
        let spawn = |name: &str, step: Step, f: fn(&Arc<App>) -> (bool, String)| {
            boot.begin(step);
            let (app, b) = (self.clone(), boot.clone());
            let r = std::thread::Builder::new().name(name.into()).spawn(move || {
                let (ok, detail) = f(&app);
                b.end(step, ok, detail);
            });
            if let Err(e) = r {
                boot.end(step, false, text(e));
            }
        };
        // Des dizaines de samples peuvent prendre plusieurs secondes.
        spawn("odp-samples", Step::Samples, |a| {
            let (n, bad) = a.load_samples();
            let s = a.tr("sons en mémoire", "sounds in memory");
            let b = a.tr("illisibles", "unreadable");
            (bad == 0, if bad > 0 { format!("{n} {s}, {bad} {b}") } else { format!("{n} {s}") })
        });
        spawn("odp-models", Step::Models, |a| (true, a.models_note()));
        spawn("odp-check", Step::Library, |a| {
            let n = a.lib.count().unwrap_or(0);
            let tracks = a.tr("morceaux", "tracks");
            match a.lib.quick_check() {
                Ok(true) => (true, format!("{n} {tracks}")),
                r => {
                    tracing::error!(resultat = ?r, "base abîmée");
                    let m = a.tr(
                        "Bibliothèque abîmée : restaurez une sauvegarde dans les réglages.",
                        "Damaged library: restore a backup from the settings.",
                    );
                    a.toast(Level::Error, m);
                    (false, m.into())
                }
            }
        });
    }

    /// Moteur de stems réellement disponible, et ce qui le calcule.
    fn models_note(&self) -> String {
        let info = self.stems_info();
        let e = &info["engine"];
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        match e["state"].as_str() {
            Some("ready") => {
                let name = e["name"].as_str().unwrap_or_default();
                format!("{name}, {}", e["backend"].as_str().map_or_else(|| format!("CPU × {cores}"), str::to_owned))
            }
            Some("noRuntime") => self.tr("ONNX Runtime à installer", "ONNX Runtime not installed").into(),
            _ => format!("CPU × {cores}, {}", self.tr("aucun modèle IA", "no AI model")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stuck_driver_is_not_waited_for() {
        let t = Instant::now();
        assert_eq!(within(Duration::from_secs(5), || 3), Some(3));
        assert_eq!(within(Duration::from_millis(50), || std::thread::sleep(Duration::from_secs(2))), None);
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn steps_tell_the_truth() {
        let b = Boot::default();
        b.begin(Step::Audio);
        let v = b.view();
        assert_eq!((v.steps[0].id, v.steps[0].state, v.steps[1].state), ("audio", State::Run, State::Wait));
        b.end(Step::Audio, false, "muette");
        let v = b.view();
        assert_eq!((v.steps[0].state, v.steps[0].detail.as_str(), v.ready), (State::Warn, "muette", false));
    }
}
