//! Service de séparation : moteur d'inférence, file de travaux, cache et installation des modèles.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::decode::decode_all;
use opendeck_engine::engine::Msg;
use opendeck_engine::stemset::{BASS, DRUMS, MELODY, StemSet};
use opendeck_library::scan::hash_file;
use opendeck_stems::cache::{Cache, Meta};
use opendeck_stems::{
    CATALOG, Model, ModelInfo, Precision, Provider, Quality, Runtime, StemError, Trial, best_package, catalog,
    download, installed_library, open_model, runtime_packages, separate, trials,
};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::config::{StemPrefs, StemQuality};
use crate::decks::StemView;
use crate::{App, Paths, Result, text};

/// En dessous, la qualité maximale prendrait trop de retard sur un morceau en cours de lecture.
const LIVE_MAX_SPEED: f32 = 3.0;

/// Modèle gardé ouvert entre deux morceaux : le charger prend plusieurs secondes.
struct Loaded {
    id: &'static str,
    library: Option<PathBuf>,
    provider: Provider,
    threads: usize,
    model: Box<dyn Model>,
}

pub struct StemService {
    cache: Option<Cache>,
    /// Un seul calcul à la fois : deux séparations simultanées ne feraient que se ralentir.
    model: Mutex<Option<Loaded>>,
    stop: Arc<AtomicBool>,
    /// Essais de chaque modèle sur cette machine, gardés d'un lancement à l'autre.
    trials: Mutex<HashMap<String, Vec<Trial>>>,
    trials_file: PathBuf,
}

fn installed(m: &ModelInfo, dir: &Path) -> bool {
    m.files.iter().all(|f| dir.join(f.name).is_file())
}

/// Ce qui sépare en ce moment, ou ce qui manque pour le faire. Rien ne remplace jamais un modèle absent.
enum Engine {
    Ready { info: &'static ModelInfo, library: Option<PathBuf> },
    NoModel(&'static ModelInfo),
    NoRuntime(&'static ModelInfo),
}

/// Bilan d'un calcul, pour l'affichage et le cache.
struct Done {
    backend: String,
    note: Option<String>,
}

fn backend_text(info: &ModelInfo, label: &str) -> String {
    if label == "CPU" && info.precision == Precision::Int8 { "CPU INT8".into() } else { label.into() }
}

fn trial_key(info: &ModelInfo, library: &Path, threads: usize) -> String {
    format!("{}|{}|{threads}", info.id, library.display())
}

impl StemService {
    pub fn new(p: &Paths) -> Self {
        let cache = Cache::new(&p.stems()).map_err(|e| tracing::warn!(error = %e, "cache de stems indisponible")).ok();
        let trials_file = p.models().join("essais.json");
        let trials = std::fs::read(&trials_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { cache, model: Mutex::new(None), stop: Arc::default(), trials: Mutex::new(trials), trials_file }
    }

    pub fn purge(&self, max_mb: u64) -> usize {
        self.cache.as_ref().map_or(0, |c| c.purge(max_mb << 20))
    }

    pub fn stop_all(&self) {
        self.stop.store(true, Ordering::Release);
    }

    fn remember(&self, key: String, t: Vec<Trial>) {
        let mut g = self.trials.lock();
        g.insert(key, t);
        if let Ok(b) = serde_json::to_vec(&*g)
            && let Err(e) = std::fs::write(&self.trials_file, b)
        {
            tracing::warn!(error = %e, "essais des modèles non enregistrés");
        }
    }

    /// Essai qui vaut pour ces réglages : le meilleur en automatique, celui de l'accélérateur choisi sinon.
    fn trial(&self, info: &ModelInfo, library: &Path, s: &StemPrefs) -> Option<Trial> {
        let g = self.trials.lock();
        let all = g.get(&trial_key(info, library, s.threads))?;
        all.iter().find(|t| t.valid && (s.provider == Provider::Auto || t.provider == s.provider)).copied()
    }
}

impl App {
    /// Bibliothèque d'inférence : celle de l'utilisateur, sinon la variante choisie, sinon une déjà installée.
    fn stem_library(&self, s: &StemPrefs) -> Option<PathBuf> {
        let at = |id: &str| installed_library(&self.paths.runtime().join(id));
        s.library.clone().filter(|p| p.is_file()).or_else(|| match s.runtime.as_str() {
            "auto" => {
                let best = best_package().and_then(|p| at(p.id));
                best.or_else(|| runtime_packages().iter().find_map(|p| at(p.id)))
            }
            id => at(id),
        })
    }

    fn stem_engine(&self, s: &StemPrefs) -> Engine {
        let info = catalog::find(&s.model).unwrap_or(&CATALOG[0]);
        if !info.is_ai() {
            return Engine::Ready { info, library: None };
        }
        match self.stem_library(s) {
            _ if !installed(info, &self.paths.models()) => Engine::NoModel(info),
            None => Engine::NoRuntime(info),
            library => Engine::Ready { info, library },
        }
    }

    /// Modèle utilisable, ou une phrase qui dit quoi installer.
    fn stem_ready(&self, s: &StemPrefs) -> Result<(&'static ModelInfo, Option<PathBuf>)> {
        match self.stem_engine(s) {
            Engine::Ready { info, library } => Ok((info, library)),
            Engine::NoModel(m) => Err(if self.settings.read().lang == crate::config::Lang::En {
                format!("No AI model: download {} in the stem settings.", m.name)
            } else {
                format!("Aucun modèle IA : téléchargez {} dans les réglages des stems.", m.name)
            }),
            Engine::NoRuntime(_) => Err(self
                .tr(
                    "Le moteur de calcul du modèle manque : réinstallez-le dans les réglages des stems.",
                    "The model's compute engine is missing: reinstall it in the stem settings.",
                )
                .into()),
        }
    }

    /// Qualité d'un calcul : en direct elle suit la vitesse mesurée ici, à l'avance elle est toujours maximale.
    fn stem_quality(&self, s: &StemPrefs, info: &ModelInfo, library: Option<&Path>, live: bool) -> Quality {
        match s.quality {
            StemQuality::Fast => Quality::Fast,
            StemQuality::Max => Quality::Max,
            StemQuality::Auto if !live => Quality::Max,
            StemQuality::Auto => {
                let speed = library.and_then(|l| self.stems.trial(info, l, s)).map_or(0.0, |t| t.speed);
                if speed >= LIVE_MAX_SPEED { Quality::Max } else { Quality::Fast }
            }
        }
    }

    /// Modèle dont les stems de ce fichier sont déjà sur le disque.
    pub fn stems_kept(&self, path: &Path) -> Option<&'static str> {
        let c = self.stems.cache.as_ref()?;
        let hash = hash_file(path, &Arc::new(AtomicBool::new(false))).ok()?;
        let kept =
            |m: &&ModelInfo| [Quality::Max, Quality::Fast].iter().any(|q| c.contains(&Cache::key(&hash, m.id, *q)));
        opendeck_stems::catalog::CATALOG.iter().filter(|m| m.is_ai()).find(kept).map(|m| m.name)
    }

    /// Stems déjà calculés avec ce modèle, la meilleure qualité d'abord.
    fn stem_cached(
        &self,
        s: &StemPrefs,
        info: &ModelInfo,
        hash: &[u8],
        rate: u32,
        cancel: &Arc<AtomicBool>,
    ) -> Option<opendeck_stems::cache::Cached> {
        let c = self.stems.cache.as_ref()?;
        let max = c.load(&Cache::key(hash, info.id, Quality::Max), rate, cancel);
        // « Qualité maximale » demandée : un calcul rapide ne suffit pas.
        max.or_else(|| {
            let ok = s.quality != StemQuality::Max;
            ok.then(|| c.load(&Cache::key(hash, info.id, Quality::Fast), rate, cancel)).flatten()
        })
    }

    /// Sépare `audio` dans `set` avec le modèle courant.
    fn run_separation(
        &self,
        audio: &TrackBuffer,
        set: &StemSet,
        (info, library): (&'static ModelInfo, Option<&Path>),
        quality: Quality,
        focus: &dyn Fn() -> f64,
        cancel: &AtomicBool,
        progress: &dyn Fn(f32, f32, &str),
    ) -> Result<Done> {
        let s = self.settings.read().stems.clone();
        // En automatique, l'accélérateur retenu est celui qui a fait ses preuves lors de l'essai.
        let mut provider = match s.provider {
            Provider::Auto => {
                library.and_then(|l| self.stems.trial(info, l, &s)).map_or(Provider::Auto, |t| t.provider)
            }
            p => p,
        };
        // Attente courte et répétée : un travail annulé ne reste pas bloqué derrière un long calcul.
        let mut g = loop {
            if cancel.load(Ordering::Relaxed) || self.stems.stop.load(Ordering::Relaxed) {
                return Err(StemError::Cancelled.to_string());
            }
            if let Some(g) = self.stems.model.try_lock_for(Duration::from_millis(100)) {
                break g;
            }
        };
        let mut note = None;
        loop {
            let same = g.as_ref().is_some_and(|l| {
                l.id == info.id && l.library.as_deref() == library && l.provider == provider && l.threads == s.threads
            });
            if !same {
                *g = None;
                let rt = library.map(Runtime::load).transpose().map_err(text)?;
                let model = open_model(info, &self.paths.models(), rt.as_ref(), provider, s.threads).map_err(text)?;
                let library = library.map(Path::to_path_buf);
                *g = Some(Loaded { id: info.id, library, provider, threads: s.threads, model });
            }
            let Some(l) = g.as_mut() else { return Err("modèle indisponible".into()) };
            let b = l.model.backend();
            if let Some(p) = b.refused {
                note = Some(if self.settings.read().lang == crate::config::Lang::En {
                    format!("{p} is not available on this computer: computed on the CPU.")
                } else {
                    format!("{p} n'est pas disponible sur cet ordinateur : calcul sur le processeur.")
                });
            }
            let backend = backend_text(info, b.label);
            progress(0.0, 0.0, &backend);
            match separate(&mut *l.model, audio, set, quality, focus, cancel, &|p, v| progress(p, v, &backend)) {
                Ok(_) => return Ok(Done { backend, note }),
                // Pilote défaillant : on recommence sur le processeur, et on le dit.
                Err(StemError::Invalid) if s.provider == Provider::Auto && b.label != "CPU" => {
                    provider = Provider::Cpu;
                    note = Some(if self.settings.read().lang == crate::config::Lang::En {
                        format!("{} returned invalid audio: computed on the CPU instead.", b.label)
                    } else {
                        format!("{} a rendu un son invalide : calcul repris sur le processeur.", b.label)
                    });
                }
                Err(e) => return Err(e.to_string()),
            }
        }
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
        let ready = self.stem_ready(&self.settings.read().stems.clone());
        if let Err(e) = ready {
            self.stem_view(deck, id, |v| {
                *v = StemView { state: "missing", message: Some(e.clone()), ..Default::default() }
            });
            return Err(e);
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
        let (load_id, audio, track) = {
            let mut g = self.decks.lock();
            let s = &mut g[deck];
            let (Some(t), Some(a)) = (&s.track, &s.audio) else { return Ok(()) };
            if t.id != id {
                return Ok(());
            }
            let r = (s.load_id, a.clone(), t.clone());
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
        let s = self.settings.read().stems.clone();
        let (info, library) = match self.stem_ready(&s) {
            Ok(x) => x,
            Err(e) => {
                if compute {
                    self.stem_view(deck, id, |v| {
                        *v = StemView { state: "missing", message: Some(e), ..Default::default() };
                    });
                }
                return Ok(());
            }
        };
        let path = if compute { self.whole_file(&track)? } else { PathBuf::from(&track.path) };
        let Ok(hash) = hash_file(&path, &cancel) else { return Ok(()) };
        if let Some(c) = self.stem_cached(&s, info, &hash, self.engine.sample_rate(), &cancel) {
            give(&c.set);
            self.stem_view(deck, id, |v| {
                *v = StemView {
                    state: "ready",
                    progress: 1.0,
                    model: info.name.into(),
                    ai: info.is_ai(),
                    parts: c.meta.parts,
                    backend: c.meta.backend.clone(),
                    cached: true,
                    message: None,
                };
            });
            return Ok(());
        }
        if !compute {
            return Ok(());
        }
        let quality = self.stem_quality(&s, info, library.as_deref(), true);
        self.stem_view(deck, id, |v| {
            *v = StemView {
                state: "working",
                model: info.name.into(),
                ai: info.is_ai(),
                parts: info.parts(),
                ..Default::default()
            };
        });
        while !audio.is_complete() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let set = Arc::new(StemSet::partial(audio.sample_rate(), audio.len(), info.parts()));
        // Donnés tout de suite au moteur : les passages déjà séparés sont utilisables pendant le calcul.
        give(&set);
        let shared = self.engine.shared_arc();
        let focus = move || shared.decks[deck].position.get();
        let slow = |v: f32| {
            (v > 0.0 && v < 1.0).then(|| {
                self.tr(
                    "Ce modèle calcule moins vite que la lecture sur cet ordinateur : préparez vos morceaux à l'avance.",
                    "This model is slower than playback on this computer: prepare your tracks ahead.",
                )
                .to_string()
            })
        };
        let r =
            self.run_separation(&audio, &set, (info, library.as_deref()), quality, &focus, &cancel, &|p, speed, b| {
                self.stem_view(deck, id, |v| {
                    v.progress = p;
                    v.backend = b.into();
                    v.message = slow(speed);
                });
            });
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let done = r.inspect_err(|_| {
            // Un calcul interrompu laisserait des stems à trous : le deck revient au morceau entier.
            self.engine.post(Msg::Stems { deck: deck as u8, load_id, stems: None });
            let mut g = self.decks.lock();
            if g[deck].load_id == load_id {
                g[deck].stem_set = None;
            }
        })?;
        // Rangés avant l'annonce : le même morceau chargé juste après sur un autre deck les trouve.
        self.stems_store(&Cache::key(&hash, info.id, quality), &set, info, &done);
        self.stem_view(deck, id, |v| {
            v.state = "ready";
            v.progress = 1.0;
            v.message = done.note.clone();
        });
        Ok(())
    }

    fn stems_store(&self, key: &str, set: &StemSet, info: &ModelInfo, done: &Done) {
        let Some(c) = &self.stems.cache else { return };
        let v = &set.stems[0];
        let meta = Meta {
            model: info.id.into(),
            backend: done.backend.clone(),
            parts: info.parts(),
            frames: v.len(),
            rate: v.sample_rate(),
        };
        if let Err(e) = c.store(key, set, &meta) {
            tracing::warn!(error = %e, "stems non mis en cache");
        }
        c.purge(self.settings.read().stems.cache_mb << 20);
    }

    /// Stems d'un fichier : cache, sinon calcul complet en qualité maximale. Sert au rendu de timeline et au
    /// pré-calcul. `need` liste les stems indispensables (bit i = stem i).
    pub(crate) fn stems_for(
        &self,
        path: &Path,
        rate: u32,
        need: u8,
        cancel: &Arc<AtomicBool>,
        progress: &dyn Fn(f32),
    ) -> Result<Arc<StemSet>> {
        let s = self.settings.read().stems.clone();
        let (info, library) = self.stem_ready(&s)?;
        // Voix et instrumental seuls ne permettent pas de couper une basse ou une batterie.
        if need & !info.parts() & (1 << DRUMS | 1 << BASS | 1 << MELODY) != 0 {
            return Err(self
                .tr(
                    "Ce montage coupe la batterie, la basse ou la mélodie : choisissez un modèle à 4 stems.",
                    "This edit cuts drums, bass or melody: choose a 4-stem model.",
                )
                .into());
        }
        let hash = hash_file(path, cancel).map_err(text)?;
        if let Some(c) = self.stem_cached(&s, info, &hash, rate, cancel) {
            c.wait().map_err(text)?;
            return Ok(c.set);
        }
        let quality = self.stem_quality(&s, info, library.as_deref(), false);
        let audio = TrackBuffer::from_frames(rate, &decode_all(path, rate, cancel).map_err(text)?);
        let set = Arc::new(StemSet::partial(rate, audio.len(), info.parts()));
        let model = (info, library.as_deref());
        let done = self.run_separation(&audio, &set, model, quality, &|| 0.0, cancel, &|p, _, _| progress(p))?;
        self.stems_store(&Cache::key(&hash, info.id, quality), &set, info, &done);
        Ok(set)
    }

    /// Pré-calcule les stems d'une sélection, pour les avoir instantanément en soirée.
    pub fn stems_prepare(self: &Arc<Self>, ids: Vec<i64>) -> Result<u64> {
        self.stem_ready(&self.settings.read().stems.clone())?;
        let app = self.clone();
        let label = self.tr("Préparation des stems", "Preparing stems").to_string();
        self.jobs.spawn(&self.bus, "stems", label, move |c| {
            let n = ids.len().max(1) as f32;
            let (mut failed, mut why) = (0, None);
            for (i, id) in ids.iter().enumerate() {
                if c.cancelled() {
                    return Err(StemError::Cancelled.to_string());
                }
                let t = app.lib.track(*id).map_err(text)?;
                let r = app.whole_file(&t).and_then(|path| {
                    app.stems_for(&path, app.engine.sample_rate(), 0, &c.cancel, &|p| c.progress((i as f32 + p) / n))
                });
                if let Err(e) = r
                    && !c.cancelled()
                {
                    failed += 1;
                    why.get_or_insert(e);
                }
            }
            Ok(json!({ "done": ids.len() - failed, "failed": failed, "why": why }))
        })
    }

    pub fn stems_info(&self) -> Value {
        let s = self.settings.read().stems.clone();
        let dir = self.paths.models();
        let library = self.stem_library(&s);
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let best = catalog::recommended(cores).id;
        let trial = |m: &ModelInfo| library.as_deref().and_then(|l| self.stems.trial(m, l, &s));
        let models: Vec<Value> = CATALOG
            .iter()
            .map(|m| {
                let t = trial(m);
                json!({ "id": m.id, "name": m.name, "description": m.description, "license": m.license,
                    "source": m.source, "size": m.size(), "installed": installed(m, &dir), "ai": m.is_ai(),
                    "stems": m.stems, "precision": m.precision, "recommended": m.id == best,
                    "speed": t.map(|t| t.speed), "backend": t.map(|t| backend_text(m, t.provider.label())) })
            })
            .collect();
        let runtimes: Vec<Value> = runtime_packages()
            .iter()
            .map(|r| {
                json!({ "id": r.id, "name": r.name, "size": r.size(),
                    "installed": installed_library(&self.paths.runtime().join(r.id)).is_some() })
            })
            .collect();
        let (state, model) = match self.stem_engine(&s) {
            Engine::Ready { info, .. } => ("ready", info),
            Engine::NoModel(m) => ("noModel", m),
            Engine::NoRuntime(m) => ("noRuntime", m),
        };
        let backend = trial(model).map(|t| backend_text(model, t.provider.label()));
        json!({ "models": models, "runtimes": runtimes, "bestRuntime": best_package().map(|p| p.id),
            "engine": { "state": state, "model": model.id, "name": model.name, "stems": model.stems,
                "ai": model.is_ai(), "backend": backend },
            "cacheBytes": self.stems.cache.as_ref().map_or(0, Cache::size) })
    }

    /// Télécharge un modèle et, au besoin, ONNX Runtime, puis l'essaie ici avant de le choisir. Toujours à la
    /// demande de l'utilisateur.
    pub fn stems_install(self: &Arc<Self>, id: &str) -> Result<u64> {
        let m = catalog::find(id).ok_or("modèle inconnu")?;
        let s = self.settings.read().stems.clone();
        let wanted = match s.runtime.as_str() {
            "auto" => best_package(),
            id => runtime_packages().iter().find(|r| r.id == id).or_else(best_package),
        };
        let own = s.library.as_ref().is_some_and(|l| l.is_file());
        if m.is_ai() && wanted.is_none() && !own {
            return Err(self
                .tr(
                    "ONNX Runtime n'est pas publié pour cette plateforme : indiquez votre propre bibliothèque.",
                    "ONNX Runtime is not published for this platform: provide your own library.",
                )
                .into());
        }
        let rt = wanted.filter(|r| m.is_ai() && !own && installed_library(&self.paths.runtime().join(r.id)).is_none());
        let app = self.clone();
        self.jobs.spawn(&self.bus, "model", m.name.to_string(), move |c| {
            // Les derniers centièmes de la barre sont pour l'essai.
            let total = (m.size() + rt.map_or(0, |r| r.size())).max(1) as f32 / 0.9;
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
            let trial = if m.is_ai() { app.stems_try(m, &c.cancel, &|p| c.progress(0.9 + p * 0.1))? } else { None };
            app.update_settings(json!({ "stems": { "model": m.id } }))?;
            app.touch();
            Ok(json!({ "model": m.id, "speed": trial.map(|t| t.speed),
                "backend": trial.map(|t| backend_text(m, t.provider.label())) }))
        })
    }

    /// Essaie un modèle sur le processeur et chaque accélérateur, et retient les résultats.
    fn stems_try(&self, m: &'static ModelInfo, cancel: &AtomicBool, progress: &dyn Fn(f32)) -> Result<Option<Trial>> {
        let s = self.settings.read().stems.clone();
        let library = self.stem_library(&s).ok_or("moteur d'inférence non installé")?;
        // Pas pendant une séparation : les deux mesures seraient fausses.
        let mut g = self.stems.model.lock();
        *g = None;
        let rt = Runtime::load(&library).map_err(text)?;
        let all = trials(m, &self.paths.models(), &rt, s.threads, cancel, progress).map_err(text)?;
        drop(g);
        self.stems.remember(trial_key(m, &library, s.threads), all);
        Ok(self.stems.trial(m, &library, &s))
    }

    /// Refait l'essai du modèle choisi, après un changement de carte graphique ou de réglage.
    pub fn stems_measure(self: &Arc<Self>) -> Result<u64> {
        let (m, _) = self.stem_ready(&self.settings.read().stems.clone())?;
        if !m.is_ai() {
            return Err(self.tr("Les filtres n'ont rien à mesurer.", "Filters have nothing to measure.").into());
        }
        let app = self.clone();
        self.jobs.spawn(&self.bus, "model", m.name.to_string(), move |c| {
            let t = app.stems_try(m, &c.cancel, &|p| c.progress(p))?;
            app.touch();
            Ok(json!({ "model": m.id, "speed": t.map(|t| t.speed),
                "backend": t.map(|t| backend_text(m, t.provider.label())) }))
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
}
