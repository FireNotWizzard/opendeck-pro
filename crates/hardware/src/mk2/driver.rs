//! Comportement du Mk2 : modes des boutons, Shift, jogs, pitch, joystick et voyants.
//!
//! Les jogs du Mk2 ne sont pas tactiles : l'appareil n'envoie que des crans. Le pitch bend et le
//! scratch ne peuvent donc pas être distingués par la zone touchée ; on bascule en mode vinyle avec
//! un appui long sur MASTER TEMPO.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::protocol::{LedState, Mk2Event};
use crate::action::{Action, ActionEvent, AppView, Value};
use crate::mapping::Takeover;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ButtonMode {
    #[default]
    Fx,
    Cue,
    Loop,
    /// EQ Kill : les trois voyants montrent aigu, médium et grave.
    Kill,
}

impl ButtonMode {
    fn next(self) -> Self {
        match self {
            Self::Fx => Self::Cue,
            Self::Cue => Self::Loop,
            Self::Loop => Self::Kill,
            Self::Kill => Self::Fx,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Mk2Config {
    /// Crans par tour de plateau, mesurables avec l'assistant de calibration.
    pub jog_ticks: f32,
    pub jog_sensitivity: f32,
    /// 0 = réponse immédiate, 1 = jog très lourd.
    pub jog_inertia: f32,
    /// Un cran isolé en sens inverse dans ce délai est ignoré (rebond mécanique).
    pub jog_debounce_ms: u32,
    /// Silence du jog au bout duquel le disque est « lâché » en mode vinyle.
    pub scratch_release_ms: u32,
    /// Crans de l'encodeur de pitch pour parcourir toute la plage.
    pub pitch_ticks: f32,
    pub crossfader_reverse: bool,
    pub soft_takeover: bool,
    pub beat_jump: f64,
    pub auto_loop: f64,
    pub long_press_ms: u32,
}

impl Default for Mk2Config {
    fn default() -> Self {
        Self {
            jog_ticks: 128.0,
            jog_sensitivity: 1.0,
            jog_inertia: 0.25,
            jog_debounce_ms: 40,
            scratch_release_ms: 110,
            pitch_ticks: 200.0,
            crossfader_reverse: false,
            soft_takeover: true,
            beat_jump: 4.0,
            auto_loop: 4.0,
            long_press_ms: 400,
        }
    }
}

impl Mk2Config {
    /// Borne les réglages venant de l'interface ou du disque.
    pub fn sanitized(mut self) -> Self {
        let c = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        self.jog_ticks = c(self.jog_ticks, 8.0, 8_192.0, 128.0);
        self.jog_sensitivity = c(self.jog_sensitivity, 0.05, 10.0, 1.0);
        self.jog_inertia = c(self.jog_inertia, 0.0, 1.0, 0.25);
        self.jog_debounce_ms = self.jog_debounce_ms.min(500);
        self.scratch_release_ms = self.scratch_release_ms.clamp(30, 1_000);
        self.pitch_ticks = c(self.pitch_ticks, 10.0, 10_000.0, 200.0);
        self.long_press_ms = self.long_press_ms.clamp(150, 2_000);
        if !(self.beat_jump.is_finite() && (0.03..=128.0).contains(&self.beat_jump)) {
            self.beat_jump = 4.0;
        }
        if !(self.auto_loop.is_finite() && (0.03..=128.0).contains(&self.auto_loop)) {
            self.auto_loop = 4.0;
        }
        self
    }
}

#[derive(Default)]
struct Jog {
    /// Crans reçus mais pas encore restitués (inertie).
    pending: f32,
    dir: i32,
    last_ms: u64,
    /// Cran inverse en attente de confirmation.
    held: i32,
    scratching: bool,
}

#[derive(Default)]
struct Side {
    mode: ButtonMode,
    /// Faux : deck 1 ou 2. Vrai : deck 3 ou 4.
    second: bool,
    vinyl: bool,
    jog: Jog,
    /// Instant d'appui sur MASTER TEMPO, `None` une fois l'appui long traité.
    tempo_down: Option<u64>,
    takeover: [Takeover; 4],
}

pub struct Mk2Driver {
    pub config: Mk2Config,
    sides: [Side; 2],
    held: HashSet<&'static str>,
    cross: Takeover,
    joy: [i32; 2],
    joy_acc: f32,
    joy_x_next: Option<u64>,
    now: u64,
    /// Actions en cours par bouton : le relâchement vise la même action que l'appui, même si le
    /// mode ou le deck a changé entre-temps.
    down: Vec<(&'static str, Action)>,
}

const LOW: u8 = 0;
const MID: u8 = 1;
const HIGH: u8 = 2;

impl Mk2Driver {
    pub fn new(config: Mk2Config) -> Self {
        Self {
            config: config.sanitized(),
            sides: Default::default(),
            held: HashSet::new(),
            cross: Takeover::default(),
            joy: [0; 2],
            joy_acc: 0.0,
            joy_x_next: None,
            now: 0,
            down: vec![],
        }
    }

    pub fn deck(&self, side: usize) -> u8 {
        side as u8 + if self.sides[side].second { 2 } else { 0 }
    }

    pub fn mode(&self, side: usize) -> ButtonMode {
        self.sides[side].mode
    }

    pub fn vinyl(&self, side: usize) -> bool {
        self.sides[side].vinyl
    }

    fn shift(&self, side: usize) -> bool {
        self.held.contains(["a.source", "b.source"][side])
    }

    pub fn event(&mut self, e: &Mk2Event, now_ms: u64, view: &AppView) -> Vec<ActionEvent> {
        self.now = self.now.max(now_ms);
        let mut out = vec![];
        match e {
            Mk2Event::Button { id, down } => self.button(id, *down, &mut out),
            Mk2Event::Absolute { id, value } => self.absolute(id, *value, view, &mut out),
            Mk2Event::Relative { id, ticks } => self.relative(id, *ticks, &mut out),
        }
        out
    }

    fn split(id: &'static str) -> (Option<usize>, &'static str) {
        match id.split_once('.') {
            Some(("a", r)) => (Some(0), r),
            Some(("b", r)) => (Some(1), r),
            _ => (None, id),
        }
    }

    fn button(&mut self, id: &'static str, down: bool, out: &mut Vec<ActionEvent>) {
        if down {
            self.held.insert(id)
        } else {
            self.held.remove(id)
        };
        let (side, name) = Self::split(id);
        let Some(s) = side else {
            match name {
                "split" => {
                    if down {
                        out.push(ActionEvent::press(Action::SplitCue));
                    }
                }
                "mix" if down => out.push(ActionEvent::new(Action::PhonesMix, Value::Abs(0.5))),
                _ => {}
            }
            return;
        };
        let shift = self.shift(s);
        let deck = self.deck(s);
        if name == "source" {
            return;
        }
        if name == "masterTempo" {
            if down {
                self.sides[s].tempo_down = Some(self.now);
            } else if self.sides[s].tempo_down.take().is_some() {
                out.push(ActionEvent::press(if shift {
                    Action::TempoReset { deck }
                } else {
                    Action::Keylock { deck }
                }));
            }
            return;
        }
        if name == "mode" {
            if down {
                if shift {
                    self.toggle_layer(s, out);
                } else {
                    self.sides[s].mode = self.sides[s].mode.next();
                }
            }
            return;
        }
        if !down {
            // Relâche ce qui avait été enfoncé, quel que soit le mode actuel.
            while let Some(i) = self.down.iter().position(|x| x.0 == id) {
                out.push(ActionEvent::new(self.down.swap_remove(i).1, Value::Release));
            }
            return;
        }
        let jump = self.config.beat_jump;
        let action = match (name, shift) {
            ("play", false) => Action::Play { deck },
            ("play", true) => Action::Censor { deck },
            ("cue", false) => Action::Cue { deck },
            ("cue", true) => Action::ToStart { deck },
            ("sync", false) => Action::Sync { deck },
            ("sync", true) => Action::Leader { deck },
            ("prev", false) => Action::BeatJump { deck, beats: -jump },
            ("prev", true) => Action::BeatJump { deck, beats: -jump * 8.0 },
            ("next", false) => Action::BeatJump { deck, beats: jump },
            ("next", true) => Action::BeatJump { deck, beats: jump * 8.0 },
            ("bendUp", _) => Action::BendUp { deck },
            ("bendDown", _) => Action::BendDown { deck },
            ("load", false) => Action::Load { deck },
            ("load", true) => Action::Eject { deck },
            ("pfl", _) => Action::Pfl { deck },
            ("btn1" | "btn2" | "btn3", _) => {
                let i = name.as_bytes()[3] - b'1';
                match (self.sides[s].mode, shift) {
                    (ButtonMode::Fx, false) => Action::FxToggle { deck, slot: i },
                    (ButtonMode::Fx, true) => Action::StemMute { deck, stem: i },
                    (ButtonMode::Cue, false) => Action::Hotcue { deck, index: i },
                    (ButtonMode::Cue, true) => Action::HotcueClear { deck, index: i },
                    (ButtonMode::Loop, false) => match i {
                        0 => Action::LoopAuto { deck, beats: self.config.auto_loop },
                        1 => Action::LoopHalve { deck },
                        _ => Action::LoopDouble { deck },
                    },
                    (ButtonMode::Loop, true) => Action::Roll { deck, beats: [0.5, 0.25, 0.125][i as usize] },
                    // Ordre des voyants du boîtier : aigu, médium, grave.
                    (ButtonMode::Kill, false) => Action::EqKill { deck, band: [HIGH, MID, LOW][i as usize] },
                    (ButtonMode::Kill, true) => Action::Slicer { deck, index: i * 2 + 1 },
                }
            }
            _ => return,
        };
        self.down.push((id, action));
        out.push(ActionEvent::press(action));
    }

    fn toggle_layer(&mut self, s: usize, out: &mut Vec<ActionEvent>) {
        if self.sides[s].jog.scratching {
            out.push(ActionEvent::new(Action::ScratchTouch { deck: self.deck(s) }, Value::Release));
        }
        let side = &mut self.sides[s];
        side.second = !side.second;
        side.jog = Jog::default();
        // Les potentiomètres ne correspondent plus au nouveau deck : reprise en douceur.
        side.takeover.iter_mut().for_each(Takeover::release);
    }

    fn absolute(&mut self, id: &'static str, v: u8, view: &AppView, out: &mut Vec<ActionEvent>) {
        let x = v as f32 / 255.0;
        let soft = self.config.soft_takeover;
        match Self::split(id) {
            (None, "crossfader") => {
                let x = if self.config.crossfader_reverse { 1.0 - x } else { x };
                if self.cross.feed(x, view.current(Action::Crossfader).filter(|_| soft)) {
                    out.push(ActionEvent::new(Action::Crossfader, Value::Abs(x)));
                }
            }
            (None, "joyX") => self.joy[0] = v as i32 - 128,
            (None, "joyY") => self.joy[1] = v as i32 - 128,
            (Some(s), n) => {
                let deck = self.deck(s);
                let (slot, a) = match n {
                    "low" => (0, Action::Eq { deck, band: LOW }),
                    "mid" => (1, Action::Eq { deck, band: MID }),
                    "high" => (2, Action::Eq { deck, band: HIGH }),
                    "volume" if self.shift(s) => {
                        out.push(ActionEvent::new(Action::Trim { deck }, Value::Abs(x)));
                        return;
                    }
                    "volume" => (3, Action::Fader { deck }),
                    _ => return,
                };
                // Shift + aigu pilote le filtre, sans déranger l'égaliseur.
                if slot == 2 && self.shift(s) {
                    out.push(ActionEvent::new(Action::Filter { deck }, Value::Abs(x)));
                    return;
                }
                if self.sides[s].takeover[slot].feed(x, view.current(a).filter(|_| soft)) {
                    out.push(ActionEvent::new(a, Value::Abs(x)));
                }
            }
            _ => {}
        }
    }

    fn relative(&mut self, id: &'static str, ticks: i32, out: &mut Vec<ActionEvent>) {
        let (Some(s), n) = Self::split(id) else { return };
        let deck = self.deck(s);
        let shift = self.shift(s);
        if n == "pitch" {
            let fine = if shift { 0.1 } else { 1.0 };
            out.push(ActionEvent::new(
                Action::Tempo { deck },
                Value::Rel(ticks as f32 * fine / self.config.pitch_ticks),
            ));
            return;
        }
        let Some(t) = self.debounce(s, ticks) else { return };
        let turns = t as f32 / self.config.jog_ticks;
        let vinyl = self.sides[s].vinyl;
        let jog = &mut self.sides[s].jog;
        if vinyl {
            if !jog.scratching {
                jog.scratching = true;
                out.push(ActionEvent::press(Action::ScratchTouch { deck }));
            }
            out.push(ActionEvent::new(Action::Scratch { deck }, Value::Rel(turns)));
        } else {
            jog.pending += turns * self.config.jog_sensitivity * if shift { 8.0 } else { 1.0 };
        }
    }

    /// Filtre les rebonds : un cran isolé à contresens attend confirmation.
    fn debounce(&mut self, s: usize, ticks: i32) -> Option<i32> {
        let now = self.now;
        let lim = self.config.jog_debounce_ms as u64;
        let j = &mut self.sides[s].jog;
        let quick = now.saturating_sub(j.last_ms) <= lim;
        j.last_ms = now;
        let dir = ticks.signum();
        if quick && j.dir != 0 && dir != j.dir && ticks.abs() == 1 && j.held == 0 {
            j.held = ticks;
            return None;
        }
        // Le sens inverse est confirmé (on rend le cran retenu) ou c'était un rebond (on l'oublie).
        let back = std::mem::take(&mut j.held);
        let extra = if back.signum() == dir { back } else { 0 };
        j.dir = dir;
        Some(ticks + extra)
    }

    /// À appeler toutes les 5 ms environ : inertie, lâcher du disque, appuis longs, joystick.
    pub fn tick(&mut self, now_ms: u64) -> Vec<ActionEvent> {
        let dt = now_ms.saturating_sub(self.now).min(200) as f32 / 1_000.0;
        self.now = self.now.max(now_ms);
        let mut out = vec![];
        for s in 0..2 {
            let deck = self.deck(s);
            let cfg = &self.config;
            let side = &mut self.sides[s];
            if side.tempo_down.is_some_and(|t| now_ms.saturating_sub(t) >= cfg.long_press_ms as u64) {
                side.tempo_down = None;
                side.vinyl = !side.vinyl;
                out.push(ActionEvent::button(Action::ScratchMode { deck }, side.vinyl));
            }
            let j = &mut side.jog;
            if j.scratching && now_ms.saturating_sub(j.last_ms) >= cfg.scratch_release_ms as u64 {
                j.scratching = false;
                j.dir = 0;
                out.push(ActionEvent::new(Action::ScratchTouch { deck }, Value::Release));
            }
            if j.pending != 0.0 {
                // Constante de temps de 0 à 160 ms selon l'inertie choisie.
                let tau = cfg.jog_inertia * 0.16;
                let k = if tau < 0.002 { 1.0 } else { 1.0 - (-dt / tau).exp() };
                let mut mv = j.pending * k;
                if (j.pending - mv).abs() < 0.0002 {
                    mv = j.pending;
                }
                if mv != 0.0 {
                    j.pending -= mv;
                    out.push(ActionEvent::new(Action::Jog { deck }, Value::Rel(mv)));
                }
            }
        }
        self.joystick(now_ms, dt, &mut out);
        out
    }

    fn joystick(&mut self, now: u64, dt: f32, out: &mut Vec<ActionEvent>) {
        const DEAD: i32 = 28;
        let [x, y] = self.joy;
        if y.abs() > DEAD {
            // De 4 à 40 lignes par seconde selon l'inclinaison ; première ligne immédiate.
            let f = (y.abs() - DEAD) as f32 / (127 - DEAD) as f32;
            if self.joy_acc == 0.0 {
                self.joy_acc = y.signum() as f32;
            } else {
                self.joy_acc += y.signum() as f32 * dt * (4.0 + 36.0 * f * f);
            }
            let whole = self.joy_acc.trunc();
            if whole != 0.0 {
                self.joy_acc -= whole;
                if self.joy_acc == 0.0 {
                    self.joy_acc = f32::MIN_POSITIVE.copysign(y as f32);
                }
                out.push(ActionEvent::new(Action::BrowseY, Value::Rel(whole)));
            }
        } else {
            self.joy_acc = 0.0;
        }
        if x.abs() > DEAD * 2 {
            if self.joy_x_next.is_none_or(|t| now >= t) {
                self.joy_x_next = Some(now + 450);
                out.push(ActionEvent::new(Action::BrowseX, Value::Rel(x.signum() as f32)));
            }
        } else {
            self.joy_x_next = None;
        }
    }

    /// Voyants à allumer pour l'état courant de l'application.
    pub fn leds(&self, v: &AppView) -> LedState {
        const IDS: [[&str; 8]; 2] = [
            ["a.play", "a.cue", "a.sync", "a.masterTempo", "a.btn1", "a.btn2", "a.btn3", "a.playBlink"],
            ["b.play", "b.cue", "b.sync", "b.masterTempo", "b.btn1", "b.btn2", "b.btn3", "b.playBlink"],
        ];
        let mut l = LedState::default();
        for s in 0..2 {
            let d = v.decks[self.deck(s) as usize];
            let side = &self.sides[s];
            let ids = &IDS[s];
            l.set(ids[0], d.playing);
            // Clignotement matériel : morceau prêt à partir, ou fin imminente.
            l.set(ids[7], d.loaded && (!d.playing || d.ending));
            l.set(ids[1], d.loaded && d.at_cue);
            l.set(ids[2], d.sync);
            // Fixe = Master Tempo. En mode vinyle le voyant pulse pour rappeler que le jog scratche.
            l.set(ids[3], if side.vinyl { v.blink } else { d.keylock });
            match side.mode {
                ButtonMode::Fx => l.set(ids[4], true),
                ButtonMode::Cue => l.set(ids[5], true),
                ButtonMode::Loop => l.set(ids[6], !d.loop_active || v.blink),
                ButtonMode::Kill => {
                    for (i, band) in [HIGH, MID, LOW].into_iter().enumerate() {
                        l.set(ids[4 + i], d.kills >> band & 1 == 0);
                    }
                }
            }
        }
        l
    }
}
