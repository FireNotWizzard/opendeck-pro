//! Cœur applicatif : un seul objet [`App`], piloté par des requêtes typées ([`api::Request`]) et qui
//! publie son état par événements. La fenêtre Tauri et le serveur de développement ne sont que des
//! transports vers lui.

mod analysis;
pub mod api;
pub mod audio;
pub mod automix;
pub mod boot;
pub mod broadcast;
mod browse;
mod bus;
pub mod cloud;
pub mod config;
mod decks;
pub mod diag;
pub mod dmx;
mod guide;
mod hw;
pub mod logs;
pub mod lyrics;
mod mirror;
pub mod portal;
mod record;
mod remote;
mod sampler;
pub mod secrets;
pub mod sources;
mod state;
mod stems;
pub mod suggest;
mod timeline;
pub mod video;
mod vocals;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use opendeck_analyzer::queue::JobQueue;
use opendeck_engine::commands::{DeckCmd, EngineCmd, MixerCmd, SamplerCmd};
use opendeck_engine::{Engine, EngineHandle, NUM_DECKS};
use opendeck_hardware::hub::{Hub, HubCmd};
use opendeck_library::Library;
use opendeck_library::watch::FolderWatcher;
use parking_lot::{Mutex, RwLock};

pub use boot::Boot;
use boot::{AUDIO_PATIENCE, Step, within};
pub use bus::{Bus, Event, Job, JobCtx, Jobs, Level};
pub use config::{Lang, Paths, Settings};

/// Erreur destinée à l'utilisateur : un texte, jamais de détail interne sensible.
pub type Result<T> = std::result::Result<T, String>;

pub(crate) fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Sortie audio virtuelle même si une carte est présente.
    pub virtual_audio: bool,
    /// Ne touche pas au trousseau du système.
    pub volatile_secrets: bool,
    /// Traitement par lots : ni contrôleurs, ni surveillance de dossiers, ni sauvegarde de fermeture.
    pub batch: bool,
    /// Essais : la carte son virtuelle ne répond qu'après ce nombre de secondes.
    pub stalled_audio: u8,
}

pub struct App {
    pub paths: Paths,
    pub lib: Arc<Library>,
    pub engine: EngineHandle,
    pub bus: Arc<Bus>,
    pub jobs: Arc<Jobs>,
    pub secrets: Arc<secrets::Secrets>,
    pub(crate) settings: RwLock<Settings>,
    pub(crate) audio: Mutex<Option<audio::AudioIo>>,
    pub(crate) decks: Mutex<[decks::DeckSlot; NUM_DECKS]>,
    pub(crate) mirror: Mutex<mirror::Mirror>,
    pub(crate) analysis: Mutex<Option<JobQueue<i64, ()>>>,
    pub(crate) stems: stems::StemService,
    pub(crate) sources: sources::Sources,
    pub(crate) hub: Mutex<Option<Hub>>,
    pub(crate) hw: Mutex<hw::HwState>,
    pub(crate) plug: Mutex<Option<opendeck_hardware::Plug>>,
    pub(crate) hw_later: Mutex<Option<std::sync::mpsc::Receiver<hw::Later>>>,
    pub(crate) links: Arc<hw::Links>,
    pub(crate) guide: Mutex<guide::BeatmatchGuideEngine>,
    pub(crate) started: Instant,
    pub(crate) automix: Mutex<automix::Automix>,
    pub(crate) recording: Mutex<Option<record::Active>>,
    pub(crate) broadcast: Mutex<Option<broadcast::Broadcast>>,
    pub(crate) preview: Mutex<timeline::Preview>,
    pub(crate) portal: Mutex<Option<portal::Portal>>,
    pub(crate) dmx: Mutex<dmx::Dmx>,
    pub(crate) video: video::Videos,
    pub(crate) watcher: Mutex<Option<FolderWatcher>>,
    pub(crate) session: AtomicI64,
    /// Début du set, en secondes Unix ; 0 tant que rien n'a joué.
    pub(crate) session_at: AtomicI64,
    pub(crate) meters: Mutex<diag::Meters>,
    dirty: AtomicBool,
    version: AtomicU64,
    stop: AtomicBool,
    options: Options,
    pub(crate) boot: Arc<Boot>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl App {
    pub fn start(paths: Paths, options: Options) -> Result<Arc<Self>> {
        let boot = Arc::<Boot>::default();
        let app = Self::start_watched(paths, options, boot.clone())?;
        boot.wait(Step::Audio, AUDIO_PATIENCE);
        Ok(app)
    }

    /// Démarre en rendant compte de chaque étape. Rend la main dès que l'application répond : la suite
    /// (samples, contrôleurs, contrôle de la base) se termine derrière.
    pub fn start_watched(paths: Paths, options: Options, boot: Arc<Boot>) -> Result<Arc<Self>> {
        boot.begin(Step::Library);
        paths.create().map_err(text)?;
        cloud::apply_pending_restore(&paths)?;
        let lib = Library::open(&paths.database()).map_err(|e| format!("bibliothèque illisible : {e}"))?;
        // Un rangement interrompu (coupure de courant) est terminé ou annulé avant tout le reste.
        match lib.recover_organize() {
            Ok(n) if n > 0 => tracing::info!(files = n, "rangement interrompu réparé"),
            Ok(_) => {}
            Err(e) => tracing::error!(error = %e, "réparation du rangement impossible"),
        }
        let settings: Settings = match lib.setting::<serde_json::Value>("settings") {
            Ok(Some(v)) => Settings::default().patched(v).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "réglages illisibles, valeurs par défaut");
                Settings::default()
            }),
            _ => Settings::default().sanitized(),
        };
        boot.lang(settings.lang);
        if let Err(e) = lib.prune_sessions(settings.library.sessions) {
            tracing::warn!(error = %e, "historique non purgé");
        }
        boot.begin(Step::Audio);
        let rate = if options.virtual_audio {
            settings.audio.sample_rate.unwrap_or(48_000)
        } else {
            let cfg = settings.audio.clone();
            within(AUDIO_PATIENCE, move || audio::AudioIo::preferred_rate(&cfg)).unwrap_or(48_000)
        };
        let (engine, handle) = EngineHandle::new(rate);
        let app = Arc::new(Self {
            stems: stems::StemService::new(&paths),
            sources: sources::Sources::new(&paths, &lib),
            paths,
            lib: Arc::new(lib),
            engine: handle.clone(),
            bus: Arc::default(),
            jobs: Arc::default(),
            secrets: Arc::new(secrets::Secrets::new(options.volatile_secrets)),
            settings: RwLock::new(settings.clone()),
            audio: Mutex::new(None),
            decks: Mutex::new(Default::default()),
            mirror: Mutex::new(mirror::Mirror::default()),
            analysis: Mutex::new(None),
            hub: Mutex::new(None),
            hw: Mutex::new(hw::HwState::default()),
            plug: Mutex::new(None),
            hw_later: Mutex::new(None),
            links: Arc::default(),
            guide: Mutex::default(),
            started: Instant::now(),
            automix: Mutex::new(automix::Automix::default()),
            recording: Mutex::new(None),
            broadcast: Mutex::new(None),
            preview: Mutex::new(timeline::Preview::default()),
            portal: Mutex::new(None),
            dmx: Mutex::new(dmx::Dmx::default()),
            video: video::Videos::default(),
            watcher: Mutex::new(None),
            session: AtomicI64::new(0),
            session_at: AtomicI64::new(0),
            meters: Mutex::new(diag::Meters::default()),
            dirty: AtomicBool::new(true),
            version: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            options,
            boot: boot.clone(),
            thread: Mutex::new(None),
        });
        app.restore_performance();
        app.open_sound(engine, handle);
        app.start_analysis(settings.library.workers);
        app.boot_background(&boot);
        if !options.batch {
            boot.begin(Step::Controllers);
            app.start_hardware(&settings);
            app.start_watch(&settings);
        }
        let w = Arc::downgrade(&app);
        let t = std::thread::Builder::new()
            .name("odp-app".into())
            .spawn(move || {
                let mut due = Cadence::default();
                while let Some(a) = w.upgrade().filter(|a| !a.stop.load(Ordering::Acquire)) {
                    a.tick(&mut due);
                    drop(a);
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
            .map_err(text)?;
        *app.thread.lock() = Some(t);
        tracing::info!(version = env!("CARGO_PKG_VERSION"), rate, "OpenDeck Pro démarré");
        Ok(app)
    }

    /// Ouvre la carte son, puis remet effets, motifs et mixage dans le moteur, qui les consomme au fil de l'eau.
    /// Un pilote bloqué n'empêche pas d'entrer : le son s'ajoute quand il répond.
    fn open_sound(self: &Arc<Self>, engine: Engine, handle: EngineHandle) {
        let (weak, o) = (Arc::downgrade(self), self.options);
        let cfg = self.settings().audio;
        let run = move || {
            if o.virtual_audio && o.stalled_audio > 0 {
                std::thread::sleep(Duration::from_secs(o.stalled_audio as u64));
            }
            let mut io = audio::AudioIo::start(engine, handle, cfg.clone(), o.virtual_audio);
            let Some(app) = weak.upgrade() else { return };
            // Une autre carte a pu être choisie pendant l'attente.
            let now = app.settings().audio;
            if now != cfg
                && let Err(e) = io.reconfigure(now)
            {
                tracing::warn!(error = %e, "réglage audio non appliqué");
            }
            let st = io.status().clone();
            *app.audio.lock() = Some(io);
            app.boot.begin(Step::Session);
            app.apply_mixer(&app.settings());
            app.send_performance();
            app.apply_quantize(app.settings().decks.grid_step);
            app.boot.end(Step::Session, true, "");
            let ms = st.latency_ms;
            app.boot.end(
                Step::Audio,
                st.message.is_none(),
                match &st.message {
                    Some(m) => m.clone(),
                    None => format!(
                        "{}, {ms:.1} ms",
                        if st.mode == "virtual" { app.tr("sortie virtuelle", "virtual output") } else { &st.output }
                    ),
                },
            );
            app.touch();
            drop(app);
            // Les objets audio de Windows vivent avec le fil qui les a créés : il reste là jusqu'à l'arrêt.
            while weak.upgrade().is_some_and(|a| !a.stop.load(Ordering::Acquire)) {
                std::thread::park_timeout(Duration::from_millis(500));
            }
        };
        if let Err(e) = std::thread::Builder::new().name("odp-audio".into()).spawn(run) {
            self.boot.end(Step::Audio, false, e.to_string());
        }
    }

    /// Arrêt propre : ferme l'enregistrement en cours, sauvegarde la base, coupe l'audio.
    pub fn shutdown(self: &Arc<Self>) {
        if self.stop.swap(true, Ordering::AcqRel) {
            return;
        }
        self.jobs.cancel_all();
        if let Some(t) = self.thread.lock().take()
            && t.thread().id() != std::thread::current().id()
        {
            let _ = t.join();
        }
        let _ = self.record_stop();
        *self.broadcast.lock() = None;
        *self.portal.lock() = None;
        self.preview.lock().stop(&self.engine);
        *self.watcher.lock() = None;
        *self.plug.lock() = None;
        *self.hub.lock() = None;
        *self.analysis.lock() = None;
        self.stems.stop_all();
        if !self.options.batch {
            (0..NUM_DECKS).for_each(|d| self.persist_deck(d));
            self.save_performance();
            let keep = self.settings.read().library.backups;
            if let Err(e) = self.lib.backup(&self.paths.backups(), keep) {
                tracing::warn!(error = %e, "sauvegarde de fermeture impossible");
            }
        }
        *self.audio.lock() = None;
        tracing::info!("OpenDeck Pro arrêté");
    }

    /// Signale que l'état applicatif a changé.
    pub(crate) fn touch(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().clone()
    }

    /// Le public entend quelque chose, ou un enregistrement tourne : ni veille, ni fermeture par erreur.
    pub fn on_air(&self) -> bool {
        self.engine.state().decks.iter().any(|d| d.playing)
            || self.recording.lock().is_some()
            || self.broadcast.lock().is_some()
    }

    pub fn tr<'a>(&self, fr: &'a str, en: &'a str) -> &'a str {
        match self.settings.read().lang {
            Lang::Fr => fr,
            Lang::En => en,
        }
    }

    pub fn toast(&self, level: Level, text: impl Into<String>) {
        self.bus.emit(&Event::Toast { level, text: text.into() });
    }

    fn tick(self: &Arc<Self>, due: &mut Cadence) {
        self.poll_engine();
        self.poll_hardware();
        self.poll_loads();
        self.poll_vocals();
        let st = self.engine.state();
        self.automix_tick(&st);
        // Toutes les 20 ms : l'interface extrapole la position entre deux instantanés.
        if due.every(0, 20).is_some() {
            self.guide.lock().update(&st);
            self.push_view(&st);
            self.push_engine(&st);
        }
        if due.every(1, 40).is_some() {
            self.dmx_tick(&st);
        }
        if self.dirty.swap(false, Ordering::AcqRel) {
            self.version.fetch_add(1, Ordering::Relaxed);
            self.bus.emit(&Event::App { state: self.app_state() });
        }
        if let Some(secs) = due.every(2, 250) {
            self.follow_audience(&st, secs);
        }
        if due.every(3, 500).is_some() {
            let changed = self.audio.lock().as_mut().is_some_and(audio::AudioIo::supervise);
            if changed {
                self.touch();
            }
            self.housekeeping(&st);
        }
        if due.every(4, 1_000).is_some() {
            let midi = self.hub.lock().as_ref().map(|h| (h.traffic().received(), h.traffic().queue()));
            self.meters.lock().refresh(midi);
        }
    }

    /// Commande moteur venant de l'interface ou d'un contrôleur : mémorisée puis transmise.
    pub fn engine_cmd(&self, c: EngineCmd) -> Result<()> {
        self.note_cmd(&c);
        if self.engine.send(c) { Ok(()) } else { Err("le moteur audio est saturé".into()) }
    }

    /// Garde trace d'une commande pour l'interface et le prochain démarrage.
    pub(crate) fn note_cmd(&self, c: &EngineCmd) {
        if self.mirror.lock().observe(c) {
            self.touch();
        }
        self.remember(c);
    }

    pub(crate) fn deck_cmd(&self, deck: usize, c: DeckCmd) {
        let _ = self.engine_cmd(EngineCmd::deck(deck, c));
    }

    /// Reporte dans les réglages ce qui doit survivre au redémarrage.
    fn remember(&self, c: &EngineCmd) {
        let EngineCmd::Mixer { cmd } = c else { return };
        let mut s = self.settings.write();
        let m = &mut s.mixer;
        match *cmd {
            MixerCmd::CrossfaderCurve { value } => m.curve = value,
            MixerCmd::MasterGain { db } => m.master_db = db,
            MixerCmd::BoothGain { db } => m.booth_db = db,
            MixerCmd::PhonesGain { db } => m.phones_db = db,
            MixerCmd::PhonesMix { value } => m.phones_mix = value,
            MixerCmd::MicGain { db } => m.mic_gain_db = db,
            MixerCmd::MicEq { band, db } if band < 3 => m.mic_eq[band as usize] = db,
            MixerCmd::MicReverb { value } => m.mic_reverb = value,
            _ => return,
        }
        drop(s);
        self.touch();
    }

    /// Envoie au moteur tout ce qui dépend des réglages.
    /// Un seul réglage pour les decks et le sampler ; chaque deck peut ensuite s'en écarter.
    fn apply_quantize(&self, beats: f32) {
        for d in 0..NUM_DECKS {
            self.deck_cmd(d, DeckCmd::SetQuantize { on: beats > 0.0 });
            if beats > 0.0 {
                self.deck_cmd(d, DeckCmd::SetQuantizeStep { beats: beats as f64 });
            }
        }
        let c = EngineCmd::from(SamplerCmd::Quantize { beats });
        self.note_cmd(&c);
        self.engine.send(c);
    }

    fn apply_mixer(&self, s: &Settings) {
        let m = &s.mixer;
        let mut cmds = vec![
            MixerCmd::CrossfaderCurve { value: m.curve },
            MixerCmd::MasterGain { db: m.master_db },
            MixerCmd::BoothGain { db: m.booth_db },
            MixerCmd::PhonesGain { db: m.phones_db },
            MixerCmd::PhonesMix { value: m.phones_mix },
            MixerCmd::LimiterCeiling { db: m.ceiling_db },
            MixerCmd::Maximizer { db: m.maximizer_db },
            MixerCmd::MicGain { db: m.mic_gain_db },
            MixerCmd::MicReverb { value: m.mic_reverb },
            MixerCmd::MicGate { threshold_db: m.mic_gate_db },
        ];
        cmds.extend(m.mic_eq.iter().enumerate().map(|(b, db)| MixerCmd::MicEq { band: b as u8, db: *db }));
        cmds.extend(m.outputs.iter().enumerate().map(|(p, s)| MixerCmd::Route { pair: p as u8, source: *s }));
        cmds.extend(m.inputs.iter().enumerate().map(|(p, s)| MixerCmd::RouteInput { pair: p as u8, source: *s }));
        for c in cmds {
            self.engine.send(c);
        }
        for d in 0..NUM_DECKS {
            self.engine.deck(d, DeckCmd::Assign { side: s.decks.assign[d] });
            self.engine.deck(d, DeckCmd::SetColorMode { mode: s.decks.color_mode });
            self.engine.deck(d, DeckCmd::SetInertia { start: s.decks.start_time, stop: s.decks.brake_time });
        }
    }

    /// Applique un correctif de réglages ; seules les parties modifiées sont relancées.
    pub fn update_settings(self: &Arc<Self>, patch: serde_json::Value) -> Result<Settings> {
        let old = self.settings();
        let new = old.patched(patch).map_err(|e| format!("réglage refusé : {e}"))?;
        for f in &new.library.watch {
            if !old.library.watch.contains(f) && !f.is_dir() {
                return Err(self.tr("Ce dossier n'existe pas.", "This folder does not exist.").into());
            }
        }
        *self.settings.write() = new.clone();
        self.lib.set_setting("settings", &new).map_err(text)?;
        if new.mixer != old.mixer || new.decks != old.decks {
            self.apply_mixer(&new);
            for d in 0..NUM_DECKS {
                if new.decks.keylock != old.decks.keylock {
                    self.deck_cmd(d, DeckCmd::SetKeylock { on: new.decks.keylock });
                }
            }
            if new.decks.grid_step != old.decks.grid_step {
                self.apply_quantize(new.decks.grid_step);
            }
        }
        self.links.set_ranges(&new.decks.pitch_range);
        if new.library.workers != old.library.workers {
            self.start_analysis(new.library.workers);
        }
        if new.library.watch != old.library.watch {
            self.start_watch(&new);
        }
        if let Some(h) = &*self.hub.lock() {
            if new.controllers.input != old.controllers.input {
                h.send(HubCmd::Prefs(new.controllers.input));
            }
            if new.mk2 != old.mk2 {
                h.send(HubCmd::Mk2(new.mk2.clone()));
            }
            if new.profiles != old.profiles {
                h.send(HubCmd::Profiles(new.profiles.clone()));
            }
        }
        if new.stems.cache_mb < old.stems.cache_mb {
            self.stems.purge(new.stems.cache_mb);
        }
        if new.sources.cache_mb < old.sources.cache_mb {
            self.trim_source_cache(new.sources.cache_mb);
        }
        self.touch();
        if new.audio != old.audio {
            self.reconfigure_audio(&new)?;
        }
        Ok(new)
    }

    fn reconfigure_audio(&self, s: &Settings) -> Result<()> {
        let mut g = self.audio.lock();
        let r = g.as_mut().map_or(Ok(()), |a| a.reconfigure(s.audio.clone()));
        drop(g);
        self.touch();
        r
    }

    /// Tâches lentes : une fois par demi-seconde.
    fn housekeeping(self: &Arc<Self>, st: &opendeck_engine::shared::EngineState) {
        self.idle_analysis(st);
        if self.portal.lock().as_ref().is_some_and(portal::Portal::expired) {
            *self.portal.lock() = None;
            self.touch();
        }
    }
}

/// Tâches périodiques cadencées sur l'horloge et non sur le nombre de tours de boucle : macOS et Windows
/// peuvent réveiller un fil bien après les 10 ms demandées.
#[derive(Default)]
struct Cadence([Option<Instant>; 5]);

impl Cadence {
    /// Secondes réellement écoulées depuis le dernier passage, si la période est échue.
    fn every(&mut self, slot: usize, ms: u64) -> Option<f32> {
        let now = Instant::now();
        let secs = match self.0[slot] {
            // Un réveil légèrement en avance sur l'échéance ne doit pas coûter un tour complet.
            Some(t) if now - t + Duration::from_millis(2) < Duration::from_millis(ms) => return None,
            Some(t) => (now - t).as_secs_f32(),
            None => 0.0,
        };
        self.0[slot] = Some(now);
        Some(secs)
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadence_measures_real_time() {
        let mut c = Cadence::default();
        assert_eq!(c.every(0, 60), Some(0.0), "premier passage immédiat");
        assert_eq!(c.every(0, 60), None);
        // Un réveil très en retard : la durée rendue est la vraie, pas la période demandée.
        std::thread::sleep(Duration::from_millis(150));
        let secs = c.every(0, 60).unwrap();
        assert!(secs >= 0.15, "{secs}");
        assert_eq!(c.every(1, 60), Some(0.0), "tâches indépendantes");
    }
}
