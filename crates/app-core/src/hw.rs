//! Traduit les gestes des contrôleurs en commandes moteur, et l'état de l'application en voyants.
//!
//! Deux voies. Tout ce qui s'entend passe par [`Live`], qui vit sur le fil des contrôleurs et écrit directement dans
//! le moteur : aucun verrou, aucune attente, l'interface n'est jamais consultée. Le reste (charger, éjecter,
//! enregistrer, parcourir, moniteur) est mis en file et traité par le fil de l'application, dix millisecondes plus
//! tard au pire.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};

use opendeck_engine::NUM_DECKS;
use opendeck_engine::commands::{BusId, DeckCmd, EngineCmd, FxCmd, MixerCmd, PatternCmd, SamplerCmd};
use opendeck_engine::direct::{Direct, HardwarePort, NUM_PARAMS, Param};
use opendeck_engine::fx::iso_gain;
use opendeck_engine::shared::{EngineState, Shared};
use opendeck_hardware::action::{Action, ActionEvent, AppView, DeckView, Targets, Value};
use opendeck_hardware::hub::{DeviceStatus, Hub, HubCmd, HwEvent, Plug, SimTransport, Support};
use opendeck_hardware::mk2::ButtonMode;
use opendeck_library::model::CueKind;
use serde::Serialize;

use crate::boot::Step;
use crate::{App, Event, Level, Result, Settings};

/// Durée d'un tour de vinyle à 33⅓ tr/min.
const TURN_SEC: f64 = 1.8;
/// Recherche rapide : morceau parcouru en un tour de plateau.
const SEARCH_SEC: f64 = 30.0;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HwState {
    pub devices: Vec<DeviceStatus>,
    /// `[(mode des boutons, vinyle, deck visé)]` du Mk2.
    pub mk2: Option<[(ButtonMode, bool, u8); 2]>,
    pub simulator: Option<SimTransport>,
    pub learning: bool,
    pub monitor: bool,
    /// Dernier état du Mk2 virtuel, pour une fenêtre qui s'ouvre après coup.
    #[serde(skip)]
    pub sim: serde_json::Value,
    #[serde(skip)]
    last_view: AppView,
}

impl HwState {
    pub fn view(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

/// Ce que le fil de l'application traite à son rythme.
pub(crate) enum Later {
    Event(HwEvent),
    /// Commande déjà partie vers le moteur, à noter pour l'interface.
    Sent(EngineCmd),
}

/// Partagé entre le fil des contrôleurs et le reste de l'application, sans verrou.
#[derive(Default)]
pub(crate) struct Links {
    /// Plage de pitch de chaque deck, en fraction.
    ranges: [AtomicU64; NUM_DECKS],
    /// Réglages déplacés par un contrôleur depuis le dernier passage, un bit chacun.
    moved: [AtomicU64; NUM_PARAMS.div_ceil(64)],
}

impl Links {
    pub fn set_ranges(&self, percent: &[f64; NUM_DECKS]) {
        for (a, p) in self.ranges.iter().zip(percent) {
            a.store((p / 100.0).to_bits(), Ordering::Relaxed);
        }
    }

    fn range(&self, deck: u8) -> f64 {
        self.ranges.get(deck as usize).map_or(0.1, |a| f64::from_bits(a.load(Ordering::Relaxed)))
    }

    fn mark(&self, p: Param) {
        if let Some(i) = p.index() {
            self.moved[i / 64].fetch_or(1 << (i % 64), Ordering::Release);
        }
    }

    fn take(&self) -> impl Iterator<Item = Param> {
        let words = self.moved.each_ref().map(|w| w.swap(0, Ordering::Acquire));
        (0..NUM_PARAMS).filter(move |i| words[i / 64] >> (i % 64) & 1 == 1).filter_map(Param::from_index)
    }
}

/// Bouton de gain d'égaliseur : centre = 0 dB, gauche = coupure, droite = +6 dB.
pub fn knob_to_eq(v: f32) -> f32 {
    iso_gain(v.clamp(0.0, 1.0))
}
pub fn eq_to_knob(g: f32) -> f32 {
    if g <= 1.0 { g.max(0.0).sqrt() * 0.5 } else { (0.5 + (g - 1.0) * 0.5).min(1.0) }
}
/// Gain d'entrée : centre = 0 dB, extrêmes ±12 dB.
fn knob_to_trim(v: f32) -> f32 {
    (v.clamp(0.0, 1.0) - 0.5) * 24.0
}
fn trim_to_knob(db: f32) -> f32 {
    (db / 24.0 + 0.5).clamp(0.0, 1.0)
}
/// Volume général, cabine ou casque : silence à gauche, 0 dB au centre, +6 dB à droite.
fn knob_to_level(v: f32) -> f32 {
    if v <= 0.0005 { -60.0 } else { 20.0 * (v.min(1.0) * 2.0).log10() }
}
fn level_to_knob(db: f32) -> f32 {
    if db <= -59.0 { 0.0 } else { (10f32.powf(db / 20.0) * 0.5).min(1.0) }
}

/// Réglage continu visé par une fonction.
fn param(a: Action) -> Option<Param> {
    use Action as A;
    let p = match a {
        A::Tempo { deck } => Param::Tempo(deck),
        A::Trim { deck } => Param::Trim(deck),
        A::Eq { deck, band } => Param::Eq(deck, band),
        A::Filter { deck } => Param::Color(deck),
        A::Fader { deck } => Param::Fader(deck),
        A::StemGain { deck, stem } => Param::StemGain(deck, stem),
        A::FxWet { deck, slot } => Param::FxWet(deck, slot),
        A::Crossfader => Param::Crossfader,
        A::MasterGain => Param::Master,
        A::BoothGain => Param::Booth,
        A::PhonesGain => Param::Phones,
        A::PhonesMix => Param::PhonesMix,
        _ => return None,
    };
    p.index().map(|_| p)
}

/// Position de commande vers unité du moteur.
fn to_engine(p: Param, v: f32, range: f64) -> f32 {
    match p {
        Param::Tempo(_) => ((v as f64 * 2.0 - 1.0) * range) as f32,
        Param::Trim(_) => knob_to_trim(v),
        Param::Eq(..) => knob_to_eq(v),
        Param::Color(_) | Param::Crossfader => v * 2.0 - 1.0,
        Param::Master | Param::Booth | Param::Phones => knob_to_level(v),
        Param::Fader(_) | Param::StemGain(..) | Param::FxWet(..) | Param::PhonesMix => v,
    }
}

/// L'inverse exact : où devrait se trouver la commande pour donner cette valeur.
fn to_knob(p: Param, x: f32, range: f64) -> f32 {
    let k = match p {
        Param::Tempo(_) => ((x as f64 / range.max(1e-6) + 1.0) * 0.5) as f32,
        Param::Trim(_) => trim_to_knob(x),
        Param::Eq(..) => eq_to_knob(x),
        Param::Color(_) | Param::Crossfader => (x + 1.0) * 0.5,
        Param::Master | Param::Booth | Param::Phones => level_to_knob(x),
        Param::Fader(_) | Param::StemGain(..) | Param::FxWet(..) | Param::PhonesMix => x,
    };
    k.clamp(0.0, 1.0)
}

/// Valeurs actuelles du moteur, lues à chaque geste pour les modes de reprise.
struct Knobs {
    direct: Arc<Direct>,
    links: Arc<Links>,
}

impl Targets for Knobs {
    fn target(&self, a: Action) -> Option<f32> {
        let p = param(a)?;
        let range = if let Param::Tempo(d) = p { self.links.range(d) } else { 0.0 };
        Some(to_knob(p, self.direct.get(p), range))
    }
}

/// Voie immédiate, sur le fil des contrôleurs.
struct Live {
    shared: Arc<Shared>,
    port: HardwarePort,
    links: Arc<Links>,
    later: Sender<Later>,
}

impl Live {
    fn event(&mut self, e: HwEvent) {
        let e = match e {
            HwEvent::Tick => return self.port.flush(),
            HwEvent::Action(a) if self.act(a) => return,
            e => e,
        };
        let _ = self.later.send(Later::Event(e));
    }

    fn set(&mut self, p: Param, v: f32) {
        self.port.set(p, v);
        self.links.mark(p);
    }

    /// Faux si le geste n'agit pas sur le son : il est alors remis au fil de l'application.
    fn act(&mut self, e: ActionEvent) -> bool {
        use Action as A;
        if let (Some(p), Value::Abs(v)) = (param(e.action), e.value) {
            let range = if let Param::Tempo(d) = p { self.links.range(d) } else { 0.0 };
            self.set(p, to_engine(p, v, range));
            return true;
        }
        let shared = self.shared.clone();
        let deck = |d: u8, c: DeckCmd| (d < 4).then_some(EngineCmd::Deck { deck: d, cmd: c });
        let sh = |d: u8| &shared.decks[d.min(3) as usize];
        let is = |b: &std::sync::atomic::AtomicBool| b.load(Ordering::Relaxed);
        let bits = |b: &std::sync::atomic::AtomicU8, k: u8| b.load(Ordering::Relaxed) >> k.min(7) & 1 == 1;
        let down = e.value == Value::Press;
        let cmd = match (e.action, e.value) {
            (A::Cue { deck: d }, Value::Press) => deck(d, DeckCmd::CueDown),
            (A::Cue { deck: d }, Value::Release) => deck(d, DeckCmd::CueUp),
            (A::Censor { deck: d }, Value::Press) => deck(d, DeckCmd::CensorBegin),
            (A::Censor { deck: d }, Value::Release) => deck(d, DeckCmd::CensorEnd),
            (A::Brake { deck: d }, Value::Press) => deck(d, DeckCmd::Spin { back: false, beats: 2.0 }),
            (A::Backspin { deck: d }, Value::Press) => deck(d, DeckCmd::Spin { back: true, beats: 2.0 }),
            (A::Roll { deck: d, beats }, Value::Press) => deck(d, DeckCmd::RollBegin { beats }),
            (A::Roll { deck: d, .. }, Value::Release) => deck(d, DeckCmd::RollEnd),
            (A::Slicer { deck: d, index }, Value::Press) => deck(d, DeckCmd::SlicerPress { index }),
            (A::Slicer { deck: d, .. }, Value::Release) => deck(d, DeckCmd::SlicerRelease),
            (A::Hotcue { deck: d, index }, Value::Press) => deck(d, DeckCmd::HotcuePress { index }),
            (A::Hotcue { deck: d, index }, Value::Release) => deck(d, DeckCmd::HotcueRelease { index }),
            (A::BendUp { deck: d }, _) => deck(d, DeckCmd::Bend { value: if down { 0.04 } else { 0.0 } }),
            (A::BendDown { deck: d }, _) => deck(d, DeckCmd::Bend { value: if down { -0.04 } else { 0.0 } }),
            (A::ScratchTouch { deck: d }, Value::Press) => deck(d, DeckCmd::ScratchBegin),
            (A::ScratchTouch { deck: d }, Value::Release) => deck(d, DeckCmd::ScratchEnd),
            (A::Sampler { slot }, Value::Press) => Some(SamplerCmd::Press { slot }.into()),
            (A::Sampler { slot }, Value::Release) => Some(SamplerCmd::Release { slot }.into()),
            (A::PadFx { deck, index }, Value::Press | Value::Release) => {
                Some(FxCmd::Pad { deck, index, on: down }.into())
            }

            (A::Jog { deck: d }, Value::Rel(turns)) if is(&sh(d).playing) => {
                deck(d, DeckCmd::Nudge { beats: turns as f64 })
            }
            // À l'arrêt le jog cherche dans le morceau, avec précision.
            (A::Jog { deck: d }, Value::Rel(turns)) => deck(d, DeckCmd::SeekBy { sec: turns as f64 * TURN_SEC * 0.5 }),
            (A::Search { deck: d }, Value::Rel(turns)) => deck(d, DeckCmd::SeekBy { sec: turns as f64 * SEARCH_SEC }),
            (A::Scratch { deck: d }, Value::Rel(turns)) => {
                deck(d, DeckCmd::ScratchMove { sec: turns as f64 * TURN_SEC })
            }
            (A::Tempo { deck: d }, Value::Rel(v)) => {
                let range = self.links.range(d);
                deck(d, DeckCmd::AdjustTempo { delta: v as f64 * 2.0 * range, range })
            }
            // Sur un bouton : bascule entre pré-écoute seule et moitié-moitié.
            (A::PhonesMix, Value::Press) => {
                self.set(Param::PhonesMix, if shared.phones_mix.get() > 0.25 { 0.0 } else { 0.5 });
                return true;
            }
            (_, Value::Release | Value::Abs(_) | Value::Rel(_)) => return false,

            // À partir d'ici : appuis simples.
            (A::Play { deck: d }, _) => deck(d, DeckCmd::TogglePlay),
            (A::Sync { deck: d }, _) => deck(d, DeckCmd::SetSync { mode: sh(d).sync_press() }),
            (A::Leader { deck: d }, _) => deck(d, DeckCmd::SetLeader),
            (A::Keylock { deck: d }, _) => deck(d, DeckCmd::SetKeylock { on: !is(&sh(d).keylock) }),
            (A::Quantize { deck: d }, _) => deck(d, DeckCmd::SetQuantize { on: !is(&sh(d).quantize) }),
            (A::Slip { deck: d }, _) => deck(d, DeckCmd::SetSlip { on: !is(&sh(d).slip) }),
            (A::Reverse { deck: d }, _) => deck(d, DeckCmd::SetReverse { on: !is(&sh(d).reverse) }),
            (A::ToStart { deck: d }, _) => deck(d, DeckCmd::Seek { sec: 0.0 }),
            (A::BeatJump { deck: d, beats }, _) => deck(d, DeckCmd::BeatJump { beats }),
            (A::TempoReset { deck: d }, _) => deck(d, DeckCmd::SetTempo { value: 0.0 }),
            (A::HotcueClear { deck: d, index }, _) => deck(d, DeckCmd::HotcueClear { index }),
            (A::LoopAuto { deck: d, beats }, _) => {
                deck(d, if is(&sh(d).loop_active) { DeckCmd::LoopExit } else { DeckCmd::AutoLoop { beats } })
            }
            (A::LoopIn { deck: d }, _) => deck(d, DeckCmd::LoopIn),
            (A::LoopOut { deck: d }, _) => deck(d, DeckCmd::LoopOut),
            (A::LoopToggle { deck: d }, _) => deck(d, DeckCmd::LoopToggle),
            (A::LoopHalve { deck: d }, _) => deck(d, DeckCmd::LoopScale { factor: 0.5 }),
            (A::LoopDouble { deck: d }, _) => deck(d, DeckCmd::LoopScale { factor: 2.0 }),
            (A::EqKill { deck: d, band }, _) => deck(d, DeckCmd::EqKill { band, on: !bits(&sh(d).eq_kill, band) }),
            (A::Pfl { deck: d }, _) => deck(d, DeckCmd::Cue { on: !is(&sh(d).pfl) }),
            // Sans stems prêts, l'application lance la séparation : voir `later`.
            (A::StemMute { deck: d, stem }, _) if is(&sh(d).stems_loaded) => {
                deck(d, DeckCmd::StemMute { stem, on: !bits(&sh(d).stem_mutes, stem) })
            }
            (A::FxToggle { deck: d, slot }, _) if d < 4 => {
                let c = FxCmd::Enable { bus: BusId::Deck(d), slot, on: !bits(&sh(d).fx_on, slot) }.into();
                let _ = self.later.send(Later::Sent(c));
                Some(c)
            }
            (A::SplitCue, _) => Some(MixerCmd::SplitCue { on: !is(&shared.split_cue) }.into()),
            (A::Mic, _) => Some(MixerCmd::MicOn { on: !is(&shared.mic_on) }.into()),
            (A::Pattern, _) => Some(PatternCmd::Run { on: !is(&shared.pattern_running) }.into()),
            _ => return false,
        };
        if let Some(c) = cmd {
            self.port.push(c);
        }
        true
    }
}

impl App {
    /// Active les contrôleurs dans un traitement par lots, qui démarre sans eux.
    pub fn attach_controllers(self: &Arc<Self>) {
        self.start_hardware(&self.settings());
    }

    pub(crate) fn start_hardware(self: &Arc<Self>, s: &Settings) {
        // L'ancien fil s'arrête avant que le nouveau ne prenne l'entrée directe du moteur.
        *self.hub.lock() = None;
        let (later, rx) = channel();
        *self.hw_later.lock() = Some(rx);
        self.links.set_ranges(&s.decks.pitch_range);
        let mut live = Live {
            shared: self.engine.shared_arc(),
            port: self.engine.hardware_port(),
            links: self.links.clone(),
            later,
        };
        let knobs = Knobs { direct: self.engine.direct().clone(), links: self.links.clone() };
        match Hub::start(Arc::new(knobs), move |e| live.event(e)) {
            Ok(h) => {
                h.send(HubCmd::Prefs(s.controllers.input));
                h.send(HubCmd::Mk2(s.mk2.clone()));
                h.send(HubCmd::Profiles(s.profiles.clone()));
                *self.hub.lock() = Some(h);
            }
            Err(e) => {
                tracing::error!(error = %e, "contrôleurs indisponibles");
                self.boot.end(Step::Controllers, false, e.to_string());
            }
        }
    }

    /// Reprend ce que le fil des contrôleurs a laissé à l'application.
    pub(crate) fn poll_hardware(self: &Arc<Self>) {
        for p in self.links.take() {
            // Les faders des decks reviennent par l'état du moteur ; le reste est à noter.
            if matches!(p, Param::FxWet(..) | Param::Master | Param::Booth | Param::Phones | Param::PhonesMix) {
                self.note_cmd(&p.command(self.engine.direct().get(p)));
            }
        }
        let todo: Vec<Later> = self.hw_later.lock().as_ref().map(|r| r.try_iter().collect()).unwrap_or_default();
        for x in todo {
            match x {
                Later::Sent(c) => self.note_cmd(&c),
                Later::Event(e) => self.hw_event(e),
            }
        }
    }

    fn hw_event(self: &Arc<Self>, e: HwEvent) {
        match e {
            HwEvent::Tick => {}
            HwEvent::Action(a) => {
                if let Err(m) = self.slow_action(a) {
                    self.toast(Level::Warning, m);
                }
            }
            HwEvent::Devices(d) => {
                let old = std::mem::replace(&mut self.hw.lock().devices, d.clone());
                let names: Vec<&str> = d.iter().filter(|x| x.connected).map(|x| x.name.as_str()).collect();
                let none = self.tr("aucun contrôleur branché", "no controller connected");
                let ok = d.iter().all(|x| x.problem.is_none());
                self.boot.end(Step::Controllers, ok, if names.is_empty() { none.into() } else { names.join(", ") });
                for x in d.iter().filter(|x| !old.iter().any(|o| o == *x)) {
                    match &x.problem {
                        Some(p) => self.toast(Level::Warning, format!("{} : {p}", x.name)),
                        // L'interface propose elle-même de le configurer.
                        None if x.support == Support::None => {}
                        None => self.toast(Level::Success, format!("{} {}", x.name, self.tr("connecté", "connected"))),
                    }
                }
                self.touch();
            }
            HwEvent::Learned(d, l) => {
                self.hw.lock().learning = false;
                let j = |v: serde_json::Result<serde_json::Value>| v.unwrap_or_default();
                self.bus.emit(&Event::Learned {
                    device: d.name,
                    usb: d.usb.map(String::from),
                    source: j(serde_json::to_value(l.source)),
                    kind: j(serde_json::to_value(l.kind)),
                });
                self.touch();
            }
            HwEvent::Monitor(frame) => self.bus.emit(&Event::Monitor { frame }),
            HwEvent::Sim(st) => {
                let state = serde_json::to_value(st).unwrap_or_default();
                self.hw.lock().sim = state.clone();
                self.bus.emit(&Event::Sim { state });
            }
            HwEvent::Mk2Mode(m) => {
                self.hw.lock().mk2 = Some(m);
                self.touch();
            }
        }
    }

    /// Branche un contrôleur MIDI simulé de ce nom : essais de bout en bout sans matériel.
    pub fn plug_controller(&self, name: &str) -> Option<Plug> {
        self.hub.lock().as_ref().map(|h| h.plug(name))
    }

    pub(crate) fn hub_send(&self, c: HubCmd) {
        {
            let mut h = self.hw.lock();
            match &c {
                HubCmd::Learn(need) => h.learning = need.is_some(),
                HubCmd::Monitor(on) => h.monitor = *on,
                HubCmd::Simulator(t) => h.simulator = *t,
                _ => {}
            }
        }
        if let Some(h) = &*self.hub.lock() {
            h.send(c);
        }
        self.touch();
    }

    fn ui(&self, action: &'static str, deck: Option<u8>, value: f32) {
        self.bus.emit(&Event::Ui { action, deck, value });
    }

    fn slow_action(self: &Arc<Self>, e: ActionEvent) -> Result<()> {
        use Action as A;
        let down = e.value == Value::Press;
        let mix = |c: MixerCmd| self.engine_cmd(c.into());
        match (e.action, e.value) {
            (A::ScratchMode { deck: d }, _) => {
                let on = if down { self.tr("activé", "on") } else { self.tr("désactivé", "off") };
                self.toast(Level::Info, format!("{} {on} (deck {})", self.tr("Mode vinyle", "Vinyl mode"), d + 1));
            }
            (A::BrowseY, Value::Rel(v)) => self.ui("browse", None, v),
            (A::BrowseX, Value::Rel(v)) => self.ui("pane", None, v),
            (_, Value::Release | Value::Abs(_) | Value::Rel(_)) => {}

            (A::StemMute { deck: d, .. }, _) if d < 4 => {
                self.stems_start(d as usize)?;
                self.toast(
                    Level::Info,
                    self.tr(
                        "Séparation du morceau en cours : le pad agira dès qu'elle sera prête.",
                        "Separating the track: the pad will work as soon as it is ready.",
                    ),
                );
            }
            (A::PadMode { deck: d, mode }, _) => self.ui("padMode", Some(d), mode as f32),
            (A::Load { deck: d }, _) => self.ui("load", Some(d), 0.0),
            (A::Eject { deck: d }, _) if d < 4 => self.eject(d as usize)?,
            (A::CrossfaderReverse, _) => {
                let on = !self.mirror.lock().crossfader_reverse;
                mix(MixerCmd::CrossfaderReverse { on })?;
            }
            (A::Talkover, _) => {
                let depth_db = self.settings.read().mixer.talkover_db;
                mix(MixerCmd::Talkover { on: !self.engine.state().talkover, depth_db })?;
            }
            (A::Record, _) => {
                if self.recording.lock().is_some() {
                    self.record_stop()?;
                } else {
                    self.record_start(None, None)?;
                }
            }
            (A::Automix, _) => {
                let on = self.automix.lock().on;
                self.automix_set(!on)?;
            }
            (A::GuideToggle, _) => {
                let on = !self.settings.read().controllers.guide;
                self.update_settings(serde_json::json!({ "controllers": { "guide": on } }))?;
            }
            (A::BrowseUp, _) => self.ui("browse", None, -1.0),
            (A::BrowseDown, _) => self.ui("browse", None, 1.0),
            (A::BrowseEnter, _) => self.ui("enter", None, 0.0),
            (A::BrowseX, _) => self.ui("pane", None, 1.0),
            (A::Suggest, _) => self.ui("suggest", None, 0.0),
            (A::Prepare, _) => self.ui("prepare", None, 0.0),
            _ => {}
        }
        Ok(())
    }

    /// Envoie aux contrôleurs l'état qui pilote leurs voyants.
    pub(crate) fn push_view(&self, st: &EngineState) {
        let guide = self.settings.read().controllers.guide;
        let ms = self.started.elapsed().as_millis();
        let mut v = AppView {
            recording: self.recording.lock().is_some(),
            automix: self.automix.lock().on,
            guide,
            sampler: st.sampler_playing as u16,
            // Une demi-période par temps ; sans horloge musicale, 120 BPM.
            blink: st.clock_beat.rem_euclid(1.0) < 0.5,
            slow: ms % 1_000 < 500,
            fast: ms % 250 < 125,
            ..Default::default()
        };
        let guides = *self.guide.lock().decks();
        let slots = self.decks.lock();
        for (i, (d, g)) in st.decks.iter().zip(&guides).enumerate() {
            let hot = slots[i]
                .cues
                .iter()
                .filter(|c| c.kind == CueKind::Hot && c.idx < 8)
                .fold(0u8, |a, c| a | 1u8 << (c.idx & 7));
            v.decks[i] = DeckView {
                loaded: d.load_id > 0,
                playing: d.playing,
                at_cue: !d.playing && (d.position - d.cue_point).abs() < 0.01,
                ending: g.ending,
                sync: d.sync > 0,
                leader: d.leader && d.load_id > 0,
                keylock: d.keylock,
                hotcues: hot,
                loop_active: d.loop_active,
                quantize: d.quantize,
                slip: d.slip,
                fx: self.engine.shared().decks[i].fx_on.load(Ordering::Relaxed),
                pad_fx: d.pad_fx,
                kills: d.eq_kill,
                pfl: d.pfl,
                stems: if d.stems_loaded { !d.stem_mutes & 0b11111 } else { 0 },
                tempo_arrow: if guide { g.tempo } else { 0 },
                beat_arrow: if guide { g.beat } else { 0 },
                tempo_zero: (d.tempo - 1.0).abs() < 0.0005,
            };
        }
        drop(slots);
        let mut h = self.hw.lock();
        // Sans contrôleur, les clignotements n'intéressent personne.
        if h.last_view != v && (!h.devices.is_empty() || h.simulator.is_some()) {
            h.last_view = v;
            drop(h);
            if let Some(hub) = &*self.hub.lock() {
                hub.send(HubCmd::View(Box::new(v)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eq_knob_is_reversible() {
        for v in [0.0, 0.1, 0.5, 0.75, 1.0] {
            assert!((eq_to_knob(knob_to_eq(v)) - v).abs() < 1e-5, "{v}");
        }
        assert_eq!(knob_to_eq(0.5), 1.0);
    }

    #[test]
    fn every_knob_can_be_read_back_from_the_engine() {
        for p in (0..NUM_PARAMS).filter_map(Param::from_index) {
            for k in 0..=127 {
                let (v, range) = (k as f32 / 127.0, 0.08);
                let back = to_knob(p, to_engine(p, v, range), range);
                assert!((back - v).abs() < 1e-4, "{p:?} : {v} relu {back}");
            }
        }
        assert_eq!(to_engine(Param::Crossfader, 0.5, 0.0), 0.0);
        assert_eq!(to_engine(Param::Tempo(0), 0.5, 0.1), 0.0);
        assert_eq!(to_engine(Param::Trim(0), 0.5, 0.0), 0.0);
        assert_eq!(to_engine(Param::Master, 0.0, 0.0), -60.0, "à fond à gauche, silence");
    }

    #[test]
    fn moved_settings_are_reported_once() {
        let l = Links::default();
        for p in [Param::Master, Param::FxWet(3, 2), Param::Tempo(0), Param::Master] {
            l.mark(p);
        }
        assert_eq!(l.take().collect::<Vec<_>>(), [Param::Tempo(0), Param::FxWet(3, 2), Param::Master]);
        assert_eq!(l.take().count(), 0);
    }
}
