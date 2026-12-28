//! Traduit les gestes des contrôleurs en commandes moteur, et l'état de l'application en voyants.

use std::sync::Arc;

use opendeck_engine::commands::{BusId, DeckCmd, EngineCmd, FxCmd, MixerCmd, PatternCmd, SamplerCmd};
use opendeck_engine::shared::EngineState;
use opendeck_hardware::action::{Action, ActionEvent, AppView, DeckView, Value};
use opendeck_hardware::hub::{DeviceStatus, Hub, HubCmd, HwEvent, SimTransport, Support};
use opendeck_hardware::mk2::ButtonMode;
use opendeck_library::model::CueKind;
use serde::Serialize;

use crate::{App, Event, Level, Result, Settings};

/// Durée d'un tour de vinyle à 33⅓ tr/min.
const TURN_SEC: f64 = 1.8;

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

/// Bouton de gain d'égaliseur : centre = 0 dB, gauche = coupure, droite = +6 dB.
pub fn knob_to_eq(v: f32) -> f32 {
    opendeck_engine::fx::iso_gain(v.clamp(0.0, 1.0))
}
pub fn eq_to_knob(g: f32) -> f32 {
    if g <= 1.0 { g.max(0.0).sqrt() * 0.5 } else { (0.5 + (g - 1.0) * 0.5).min(1.0) }
}
/// Gain d'entrée : centre = 0 dB, extrêmes ±12 dB.
fn knob_to_trim(v: f32) -> f32 {
    (v.clamp(0.0, 1.0) - 0.5) * 24.0
}

impl App {
    /// Active les contrôleurs dans un traitement par lots, qui démarre sans eux.
    pub fn attach_controllers(self: &Arc<Self>) {
        self.start_hardware(&self.settings());
    }

    pub(crate) fn start_hardware(self: &Arc<Self>, s: &Settings) {
        let w = Arc::downgrade(self);
        let hub = Hub::start(move |e| {
            let Some(app) = w.upgrade() else { return };
            match e {
                HwEvent::Action(a) => app.action(a),
                HwEvent::Devices(d) => {
                    let old = std::mem::replace(&mut app.hw.lock().devices, d.clone());
                    for x in d.iter().filter(|x| !old.iter().any(|o| o == *x)) {
                        match &x.problem {
                            Some(p) => app.toast(Level::Warning, format!("{} : {p}", x.name)),
                            // L'interface propose elle-même de le configurer.
                            None if x.support == Support::None => {}
                            None => {
                                app.toast(Level::Success, format!("{} {}", x.name, app.tr("connecté", "connected")))
                            }
                        }
                    }
                    app.touch();
                }
                HwEvent::Learned(d, l) => {
                    app.hw.lock().learning = false;
                    let j = |v: serde_json::Result<serde_json::Value>| v.unwrap_or_default();
                    app.bus.emit(&Event::Learned {
                        device: d.name,
                        usb: d.usb.map(String::from),
                        source: j(serde_json::to_value(l.source)),
                        kind: j(serde_json::to_value(l.kind)),
                    });
                    app.touch();
                }
                HwEvent::Raw(device, bytes) => app.bus.emit(&Event::Raw { device, bytes }),
                HwEvent::Sim(st) => {
                    let state = serde_json::to_value(st).unwrap_or_default();
                    app.hw.lock().sim = state.clone();
                    app.bus.emit(&Event::Sim { state });
                }
                HwEvent::Mk2Mode(m) => {
                    app.hw.lock().mk2 = Some(m);
                    app.touch();
                }
            }
        });
        match hub {
            Ok(h) => {
                h.send(HubCmd::Mk2(s.mk2.clone()));
                h.send(HubCmd::Profiles(s.profiles.clone()));
                *self.hub.lock() = Some(h);
            }
            Err(e) => tracing::error!(error = %e, "contrôleurs indisponibles"),
        }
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

    fn range(&self, deck: usize) -> f64 {
        self.settings.read().decks.pitch_range[deck.min(3)] / 100.0
    }

    pub(crate) fn action(self: &Arc<Self>, e: ActionEvent) {
        if let Err(m) = self.try_action(e) {
            self.toast(Level::Warning, m);
        }
    }

    fn ui(&self, action: &'static str, deck: Option<u8>, value: f32) {
        self.bus.emit(&Event::Ui { action, deck, value });
    }

    fn try_action(self: &Arc<Self>, e: ActionEvent) -> Result<()> {
        use Action as A;
        let down = e.value == Value::Press;
        let deck = |d: u8, c: DeckCmd| {
            if d < 4 {
                self.deck_cmd(d as usize, c);
            }
        };
        let st = |d: u8| self.engine.shared().decks[d.min(3) as usize].snapshot();
        let mix = |c: MixerCmd| self.engine_cmd(c.into());
        match (e.action, e.value) {
            (A::Cue { deck: d }, Value::Press) => deck(d, DeckCmd::CueDown),
            (A::Cue { deck: d }, Value::Release) => deck(d, DeckCmd::CueUp),
            (A::Censor { deck: d }, Value::Press) => deck(d, DeckCmd::CensorBegin),
            (A::Censor { deck: d }, Value::Release) => deck(d, DeckCmd::CensorEnd),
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
            (A::Sampler { slot }, Value::Press) => self.engine_cmd(SamplerCmd::Press { slot }.into())?,
            (A::Sampler { slot }, Value::Release) => self.engine_cmd(SamplerCmd::Release { slot }.into())?,
            (A::ScratchMode { deck: d }, _) => {
                let on = if down { self.tr("activé", "on") } else { self.tr("désactivé", "off") };
                self.toast(Level::Info, format!("{} {on} (deck {})", self.tr("Mode vinyle", "Vinyl mode"), d + 1));
            }

            (A::Jog { deck: d }, Value::Rel(turns)) if d < 4 => {
                let s = st(d);
                if s.playing {
                    deck(d, DeckCmd::Nudge { beats: turns as f64 });
                } else {
                    // À l'arrêt le jog cherche dans le morceau, avec précision.
                    deck(d, DeckCmd::SeekBy { sec: turns as f64 * TURN_SEC * 0.5 });
                }
            }
            (A::Scratch { deck: d }, Value::Rel(turns)) => {
                deck(d, DeckCmd::ScratchMove { sec: turns as f64 * TURN_SEC })
            }
            (A::Tempo { deck: d }, Value::Abs(v)) if d < 4 => {
                deck(d, DeckCmd::SetTempo { value: (v as f64 * 2.0 - 1.0) * self.range(d as usize) })
            }
            (A::Tempo { deck: d }, Value::Rel(v)) if d < 4 => {
                let range = self.range(d as usize);
                deck(d, DeckCmd::AdjustTempo { delta: v as f64 * 2.0 * range, range });
            }
            (A::Eq { deck: d, band }, Value::Abs(v)) => deck(d, DeckCmd::Eq { band, gain: knob_to_eq(v) }),
            (A::Trim { deck: d }, Value::Abs(v)) => deck(d, DeckCmd::Trim { db: knob_to_trim(v) }),
            (A::Fader { deck: d }, Value::Abs(v)) => deck(d, DeckCmd::Fader { value: v }),
            (A::Filter { deck: d }, Value::Abs(v)) => {
                // Petite zone neutre au centre : un potentiomètre n'y revient jamais exactement.
                let x = v * 2.0 - 1.0;
                deck(d, DeckCmd::Color { value: if x.abs() < 0.03 { 0.0 } else { x } });
            }
            (A::FxWet { deck: d, slot }, Value::Abs(value)) => {
                self.engine_cmd(FxCmd::Wet { bus: BusId::Deck(d), slot, value }.into())?;
            }
            (A::StemGain { deck: d, stem }, Value::Abs(v)) => deck(d, DeckCmd::StemGain { stem, gain: v }),
            (A::Crossfader, Value::Abs(v)) => mix(MixerCmd::Crossfader { value: v * 2.0 - 1.0 })?,
            (A::MasterGain, Value::Abs(v)) => mix(MixerCmd::MasterGain { db: knob_to_trim(v) })?,
            (A::BoothGain, Value::Abs(v)) => mix(MixerCmd::BoothGain { db: knob_to_trim(v) })?,
            (A::PhonesGain, Value::Abs(v)) => mix(MixerCmd::PhonesGain { db: knob_to_trim(v) })?,
            (A::PhonesMix, Value::Abs(value)) => mix(MixerCmd::PhonesMix { value })?,
            // Sur un bouton : bascule entre pré-écoute seule et moitié-moitié.
            (A::PhonesMix, Value::Press) => {
                let value = if self.engine.shared().phones_mix.get() > 0.25 { 0.0 } else { 0.5 };
                mix(MixerCmd::PhonesMix { value })?;
            }
            (A::BrowseY, Value::Rel(v)) => self.ui("browse", None, v),
            (A::BrowseX, Value::Rel(v)) => self.ui("pane", None, v),
            (_, Value::Release | Value::Abs(_) | Value::Rel(_)) => {}

            // À partir d'ici : appuis simples.
            (A::Play { deck: d }, _) => deck(d, DeckCmd::TogglePlay),
            (A::Sync { deck: d }, _) => {
                let mode = st(d).sync_press();
                deck(d, DeckCmd::SetSync { mode });
            }
            (A::Leader { deck: d }, _) => deck(d, DeckCmd::SetLeader),
            (A::Keylock { deck: d }, _) => deck(d, DeckCmd::SetKeylock { on: !st(d).keylock }),
            (A::Quantize { deck: d }, _) => deck(d, DeckCmd::SetQuantize { on: !st(d).quantize }),
            (A::Slip { deck: d }, _) => deck(d, DeckCmd::SetSlip { on: !st(d).slip }),
            (A::Reverse { deck: d }, _) => deck(d, DeckCmd::SetReverse { on: !st(d).reverse }),
            (A::ToStart { deck: d }, _) => deck(d, DeckCmd::Seek { sec: 0.0 }),
            (A::BeatJump { deck: d, beats }, _) => deck(d, DeckCmd::BeatJump { beats }),
            (A::TempoReset { deck: d }, _) => deck(d, DeckCmd::SetTempo { value: 0.0 }),
            (A::HotcueClear { deck: d, index }, _) => deck(d, DeckCmd::HotcueClear { index }),
            (A::LoopAuto { deck: d, beats }, _) => {
                deck(d, if st(d).loop_active { DeckCmd::LoopExit } else { DeckCmd::AutoLoop { beats } })
            }
            (A::LoopIn { deck: d }, _) => deck(d, DeckCmd::LoopIn),
            (A::LoopOut { deck: d }, _) => deck(d, DeckCmd::LoopOut),
            (A::LoopToggle { deck: d }, _) => deck(d, DeckCmd::LoopToggle),
            (A::LoopHalve { deck: d }, _) => deck(d, DeckCmd::LoopScale { factor: 0.5 }),
            (A::LoopDouble { deck: d }, _) => deck(d, DeckCmd::LoopScale { factor: 2.0 }),
            (A::EqKill { deck: d, band }, _) => {
                deck(d, DeckCmd::EqKill { band, on: st(d).eq_kill >> band.min(2) & 1 == 0 })
            }
            (A::Pfl { deck: d }, _) => deck(d, DeckCmd::Cue { on: !st(d).pfl }),
            (A::FxToggle { deck: d, slot }, _) => {
                let on = !self.mirror.lock().fx[d.min(3) as usize][slot.min(2) as usize].on;
                self.engine_cmd(FxCmd::Enable { bus: BusId::Deck(d), slot, on }.into())?;
            }
            (A::StemMute { deck: d, stem }, _) => {
                deck(d, DeckCmd::StemMute { stem, on: st(d).stem_mutes >> stem.min(4) & 1 == 0 })
            }
            (A::Load { deck: d }, _) => self.ui("load", Some(d), 0.0),
            (A::Eject { deck: d }, _) if d < 4 => self.eject(d as usize)?,
            (A::CrossfaderReverse, _) => {
                let on = !self.mirror.lock().crossfader_reverse;
                mix(MixerCmd::CrossfaderReverse { on })?;
            }
            (A::SplitCue, _) => mix(MixerCmd::SplitCue { on: !self.engine.state().split_cue })?,
            (A::Talkover, _) => {
                let depth_db = self.settings.read().mixer.talkover_db;
                mix(MixerCmd::Talkover { on: !self.engine.state().talkover, depth_db })?;
            }
            (A::Mic, _) => mix(MixerCmd::MicOn { on: !self.engine.state().mic_on })?,
            (A::Pattern, _) => self
                .engine_cmd(EngineCmd::Pattern { cmd: PatternCmd::Run { on: !self.engine.state().pattern_running } })?,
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
            (A::BrowseUp, _) => self.ui("browse", None, -1.0),
            (A::BrowseDown, _) => self.ui("browse", None, 1.0),
            (A::BrowseEnter, _) => self.ui("enter", None, 0.0),
            _ => {}
        }
        Ok(())
    }

    /// Envoie aux contrôleurs l'état qui pilote voyants et reprise en douceur.
    pub(crate) fn push_view(&self, st: &EngineState) {
        let mut v = AppView {
            crossfader: (st.crossfader + 1.0) * 0.5,
            master: (st.master_db / 24.0 + 0.5).clamp(0.0, 1.0),
            recording: self.recording.lock().is_some(),
            // Une demi-période par temps ; sans horloge musicale, 120 BPM.
            blink: st.clock_beat.rem_euclid(1.0) < 0.5,
            ..Default::default()
        };
        let slots = self.decks.lock();
        let m = self.mirror.lock();
        for (i, d) in st.decks.iter().enumerate() {
            let hot = slots[i]
                .cues
                .iter()
                .filter(|c| c.kind == CueKind::Hot && c.idx < 8)
                .fold(0u8, |a, c| a | 1u8 << (c.idx & 7));
            v.decks[i] = DeckView {
                loaded: d.load_id > 0,
                playing: d.playing,
                at_cue: !d.playing && (d.position - d.cue_point).abs() < 0.01,
                ending: d.playing && d.duration > 0.0 && d.duration - d.position < 20.0 && !d.loop_active,
                sync: d.sync > 0,
                keylock: d.keylock,
                hotcues: hot,
                loop_active: d.loop_active,
                quantize: d.quantize,
                slip: d.slip,
                fx: m.fx[i].iter().enumerate().fold(0, |a, (k, f)| a | u8::from(f.on) << k),
                kills: d.eq_kill,
                pfl: d.pfl,
                fader: d.fader,
                trim: (d.trim_db / 24.0 + 0.5).clamp(0.0, 1.0),
                eq: d.eq.map(eq_to_knob),
                filter: (d.color + 1.0) * 0.5,
            };
        }
        drop((slots, m));
        let mut h = self.hw.lock();
        if h.last_view != v {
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
}
