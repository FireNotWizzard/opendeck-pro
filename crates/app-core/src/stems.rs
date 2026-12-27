//! Service de séparation : moteur d'inférence, file de travaux, cache et installation des modèles.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::decode::{decode_all, stream_load};
use opendeck_engine::engine::Msg;
use opendeck_engine::stemset::StemSet;
use opendeck_library::scan::hash_file;
use opendeck_stems::cache::Cache;
use opendeck_stems::{
    CATALOG, Model, ModelInfo, ModelKind, Provider, Runtime, StemError, catalog, download, installed_library,
    open_model, runtime_packages, separate,
};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::config::StemPrefs;
use crate::decks::StemView;
use crate::{App, Level, Paths, Result, text};

/// Modèle gardé ouvert entre deux morceaux : le charger prend plusieurs secondes.
struct Loaded {
    id: &'static str,
    provider: Provider,
    threads: usize,
    model: Box<dyn Model>,
}

pub struct StemService {
    cache: Option<Cache>,
    /// Un seul calcul à la fois : deux séparations simultanées ne feraient que se ralentir.
    model: Mutex<Option<Loaded>>,
    stop: Arc<AtomicBool>,
}

fn installed(m: &ModelInfo, dir: &Path) -> bool {
    m.files.iter().all(|f| dir.join(f.name).is_file())
}

impl StemService {
    pub fn new(p: &Paths) -> Self {
        let cache = Cache::new(&p.stems()).map_err(|e| tracing::warn!(error = %e, "cache de stems indisponible")).ok();
        Self { cache, model: Mutex::new(None), stop: Arc::default() }
    }

    pub fn purge(&self, max_mb: u64) -> usize {
        self.cache.as_ref().map_or(0, |c| c.purge(max_mb << 20))
    }

    pub fn stop_all(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl App {
    /// Modèle demandé, ou `lite` si ses fichiers ou le moteur d'inférence manquent.
    fn usable_model(&self, s: &StemPrefs) -> (&'static ModelInfo, Option<PathBuf>, bool) {
        let lite = &CATALOG[0];
        let want = catalog::find(&s.model).unwrap_or(lite);
        if want.kind == ModelKind::Lite {
            return (lite, None, false);
        }
        let lib = s
            .library
            .clone()
            .filter(|p| p.is_file())
            .or_else(|| installed_library(&self.paths.runtime().join(&s.runtime)));
        if installed(want, &self.paths.models()) && lib.is_some() { (want, lib, false) } else { (lite, None, true) }
    }

    /// Sépare `audio` dans `set` avec le modèle courant.
    fn run_separation(
        &self,
        audio: &TrackBuffer,
        set: &StemSet,
        focus: &dyn Fn() -> f64,
        cancel: &AtomicBool,
        progress: &dyn Fn(f32, &str),
    ) -> Result<()> {
        let s = self.settings.read().stems.clone();
        let (info, lib, _) = self.usable_model(&s);
        // Attente courte et répétée : un travail annulé ne reste pas bloqué derrière un long calcul.
        let mut g = loop {
            if cancel.load(Ordering::Relaxed) || self.stems.stop.load(Ordering::Relaxed) {
                return Err(StemError::Cancelled.to_string());
            }
            if let Some(g) = self.stems.model.try_lock_for(Duration::from_millis(100)) {
                break g;
            }
        };
        let same = g.as_ref().is_some_and(|l| l.id == info.id && l.provider == s.provider && l.threads == s.threads);
        if !same {
            *g = None;
            let rt = lib.map(|l| Runtime::load(&l)).transpose().map_err(text)?;
            let model = open_model(info, &self.paths.models(), rt.as_ref(), s.provider, s.threads).map_err(text)?;
            *g = Some(Loaded { id: info.id, provider: s.provider, threads: s.threads, model });
        }
        let Some(l) = g.as_mut() else { return Err("modèle indisponible".into()) };
        let backend = l.model.backend().to_string();
        progress(0.0, &backend);
        separate(&mut *l.model, audio, set, focus, cancel, &|p| progress(p, &backend)).map_err(text)
    }

    pub(crate) fn stems_on_load(self: &Arc<Self>, deck: usize, id: i64, auto: bool) {
        let app = self.clone();
        let _ = std::thread::Builder::new().name("odp-stems".into()).spawn(move || {
            if let Err(e) = app.stems_work(deck, id, auto) {
                app.stem_view(deck, id, |v| {
                    v.state = "failed";
                    v.message = Some(e);
                });
            }
        });
    }

    /// Demande explicite de séparation pour le morceau d'un deck.
    pub fn stems_start(self: &Arc<Self>, deck: usize) -> Result<()> {
        let id = {
            let g = self.decks.lock();
            let s = &g[deck];
            if s.stems.state == "working" || s.stems.state == "ready" {
                return Ok(());
            }
            s.track.as_ref().map(|t| t.id)
        };
        let id = id.ok_or_else(|| self.tr("Aucun morceau sur ce deck.", "No track on this deck.").to_string())?;
        let s = self.settings.read().stems.clone();
        if self.usable_model(&s).2 {
            self.toast(
                Level::Warning,
                self.tr("Modèle non installé : mode Lite utilisé.", "Model not installed: using Lite mode."),
            );
        }
        self.stems_on_load(deck, id, true);
        Ok(())
    }

    /// Applique `f` à l'état affiché, si le deck porte toujours ce morceau.
    fn stem_view(&self, deck: usize, id: i64, f: impl FnOnce(&mut StemView)) -> bool {
        let mut g = self.decks.lock();
        let ok = g[deck].track.as_ref().is_some_and(|t| t.id == id);
        if ok {
            f(&mut g[deck].stems);
            self.touch();
        }
        ok
    }

    fn stems_work(self: &Arc<Self>, deck: usize, id: i64, compute: bool) -> Result<()> {
        let cancel = Arc::new(AtomicBool::new(false));
        let (load_id, audio, path) = {
            let mut g = self.decks.lock();
            let s = &mut g[deck];
            let (Some(t), Some(a)) = (&s.track, &s.audio) else { return Ok(()) };
            if t.id != id {
                return Ok(());
            }
            let r = (s.load_id, a.clone(), PathBuf::from(&t.path));
            if let Some(old) = s.stem_cancel.replace(cancel.clone()) {
                old.store(true, Ordering::Release);
            }
            r
        };
        let give = |set: &Arc<StemSet>| {
            self.engine.post(Msg::Stems { deck: deck as u8, load_id, stems: Some(set.clone()) });
            let mut g = self.decks.lock();
            if g[deck].load_id == load_id {
                g[deck].stem_set = Some(set.clone());
            }
        };
        let model = self.usable_model(&self.settings.read().stems).0;
        let Ok(hash) = hash_file(&path, &cancel) else { return Ok(()) };
        let key = Cache::key(&hash, model.id);
        if let Some(c) = self.stems.cache.as_ref().and_then(|c| c.load(&key, self.engine.sample_rate())) {
            give(&c.set);
            self.stem_view(deck, id, |v| {
                *v = StemView {
                    state: "ready",
                    progress: 1.0,
                    model: model.name.into(),
                    backend: "cache".into(),
                    message: None,
                };
            });
            return Ok(());
        }
        if !compute {
            return Ok(());
        }
        self.stem_view(deck, id, |v| {
            *v = StemView { state: "working", model: model.name.into(), ..Default::default() };
        });
        while !audio.is_complete() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let set = Arc::new(StemSet::new(audio.sample_rate(), audio.len()));
        // Donnés tout de suite au moteur : les passages déjà séparés sont utilisables pendant le calcul.
        give(&set);
        let shared = self.engine.shared_arc();
        let focus = move || shared.decks[deck].position.get();
        let r = self.run_separation(&audio, &set, &focus, &cancel, &|p, b| {
            self.stem_view(deck, id, |v| {
                v.progress = p;
                v.backend = b.into();
            });
        });
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        r?;
        self.stem_view(deck, id, |v| {
            v.state = "ready";
            v.progress = 1.0;
        });
        self.stems_store(&key, &set);
        Ok(())
    }

    fn stems_store(&self, key: &str, set: &StemSet) {
        let Some(c) = &self.stems.cache else { return };
        if let Err(e) = c.store(key, set) {
            tracing::warn!(error = %e, "stems non mis en cache");
        }
        c.purge(self.settings.read().stems.cache_mb << 20);
    }

    /// Stems d'un fichier : cache, sinon calcul complet. Sert au rendu de timeline et au pré-calcul.
    pub(crate) fn stems_for(
        &self,
        path: &Path,
        rate: u32,
        cancel: &AtomicBool,
        progress: &dyn Fn(f32),
    ) -> Result<Arc<StemSet>> {
        let model = self.usable_model(&self.settings.read().stems).0;
        let key = Cache::key(&hash_file(path, cancel).map_err(text)?, model.id);
        if let Some(c) = self.stems.cache.as_ref().and_then(|c| c.load(&key, rate)) {
            for l in &c.loads {
                l.result.recv().map_err(text)?.map_err(text)?;
            }
            return Ok(c.set);
        }
        let audio = TrackBuffer::from_frames(rate, &decode_all(path, rate, cancel).map_err(text)?);
        let set = Arc::new(StemSet::new(rate, audio.len()));
        self.run_separation(&audio, &set, &|| 0.0, cancel, &|p, _| progress(p))?;
        self.stems_store(&key, &set);
        Ok(set)
    }

    /// Pré-calcule les stems d'une sélection, pour les avoir instantanément en soirée.
    pub fn stems_prepare(self: &Arc<Self>, ids: Vec<i64>) -> Result<u64> {
        let app = self.clone();
        let label = self.tr("Préparation des stems", "Preparing stems").to_string();
        self.jobs.spawn(&self.bus, "stems", label, move |c| {
            let n = ids.len().max(1) as f32;
            let mut failed = 0;
            for (i, id) in ids.iter().enumerate() {
                if c.cancelled() {
                    return Err(StemError::Cancelled.to_string());
                }
                let path = app.lib.track(*id).map_err(text)?.path;
                let r = app.stems_for(Path::new(&path), app.engine.sample_rate(), &c.cancel, &|p| {
                    c.progress((i as f32 + p) / n)
                });
                if r.is_err() && !c.cancelled() {
                    failed += 1;
                }
            }
            Ok(json!({ "done": ids.len() - failed, "failed": failed }))
        })
    }

    pub fn stems_info(&self) -> Value {
        let s = self.settings.read().stems.clone();
        let dir = self.paths.models();
        let models: Vec<Value> = CATALOG
            .iter()
            .map(|m| {
                json!({ "id": m.id, "name": m.name, "description": m.description, "license": m.license,
                    "size": m.size(), "installed": installed(m, &dir), "needsRuntime": m.kind != ModelKind::Lite })
            })
            .collect();
        let runtimes: Vec<Value> = runtime_packages()
            .iter()
            .map(|r| {
                json!({ "id": r.id, "name": r.name, "size": r.size(),
                    "installed": installed_library(&self.paths.runtime().join(r.id)).is_some() })
            })
            .collect();
        let (active, _, fallback) = self.usable_model(&s);
        json!({ "models": models, "runtimes": runtimes, "active": active.id, "fallback": fallback,
            "cacheBytes": self.stems.cache.as_ref().map_or(0, Cache::size) })
    }

    /// Télécharge un modèle et, au besoin, ONNX Runtime. Toujours à la demande de l'utilisateur.
    pub fn stems_install(self: &Arc<Self>, id: &str) -> Result<u64> {
        let m = catalog::find(id).ok_or("modèle inconnu")?;
        let s = self.settings.read().stems.clone();
        let rt = runtime_packages().iter().find(|r| r.id == s.runtime).or_else(|| runtime_packages().first());
        let need_rt = m.kind != ModelKind::Lite
            && s.library.as_ref().is_none_or(|l| !l.is_file())
            && rt.is_some_and(|r| installed_library(&self.paths.runtime().join(r.id)).is_none());
        if m.kind != ModelKind::Lite && rt.is_none() && s.library.is_none() {
            return Err(
                "ONNX Runtime n'est pas publié pour cette plateforme : indiquez votre propre bibliothèque".into()
            );
        }
        let rt = rt.filter(|_| need_rt);
        let app = self.clone();
        self.jobs.spawn(&self.bus, "model", m.name.to_string(), move |c| {
            let total = (m.size() + rt.map_or(0, |r| r.size())).max(1) as f32;
            let mirror = s.mirror.as_deref();
            let mut base = 0u64;
            if let Some(r) = rt {
                r.install(&app.paths.runtime(), mirror, &c.cancel, &|n, _| c.progress(n as f32 / total))
                    .map_err(text)?;
                base += r.size();
            }
            for f in m.files {
                download::fetch(f, &app.paths.models(), mirror, &c.cancel, &|n, _| {
                    c.progress((base + n) as f32 / total)
                })
                .map_err(text)?;
                base += f.size;
            }
            app.touch();
            Ok(json!({ "model": m.id }))
        })
    }

    pub fn stems_remove(&self, id: &str) -> Result<()> {
        let m = catalog::find(id).ok_or("modèle inconnu")?;
        let dir = self.paths.models();
        // Un fichier partagé avec un autre modèle complet est conservé.
        let shared = |name: &str| {
            CATALOG.iter().any(|o| {
                o.id != m.id
                    && o.files.len() > m.files.len()
                    && installed(o, &dir)
                    && o.files.iter().any(|f| f.name == name)
            })
        };
        if let Some(mut g) = self.stems.model.try_lock_for(Duration::from_secs(2)) {
            *g = None;
        }
        for f in m.files.iter().filter(|f| !shared(f.name)) {
            let p = dir.join(f.name);
            if p.is_file() {
                std::fs::remove_file(p).map_err(text)?;
            }
        }
        self.touch();
        Ok(())
    }

    /// Décodage en continu réutilisable (pré-écoute).
    pub(crate) fn open_stream(&self, path: &Path) -> Result<opendeck_engine::decode::StreamingLoad> {
        stream_load(path, self.engine.sample_rate()).map_err(text)
    }
}
