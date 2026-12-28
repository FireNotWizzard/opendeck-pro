//! Profils déclaratifs, MIDI ou USB : sources, courbes, encodeurs, reprise en douceur, voyants.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::action::{Action, ActionEvent, AppView, Value};

/// Origine d'un geste, indépendante de sa valeur : message MIDI ou champ d'un rapport USB HID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Source {
    Note {
        channel: u8,
        number: u8,
    },
    Cc {
        channel: u8,
        number: u8,
    },
    /// Contrôleur 14 bits : MSB sur `number`, LSB sur `number + 32`.
    Cc14 {
        channel: u8,
        number: u8,
    },
    PitchBend {
        channel: u8,
    },
    /// Contrôleur sans MIDI : champ de `size` bits, poids faible en premier, à partir du bit `bit` du rapport.
    /// `max` est la butée haute d'une commande absolue, 0 pour un bouton ou un compteur.
    Hid {
        report: u8,
        bit: u16,
        size: u8,
        #[serde(default)]
        max: u32,
    },
}

/// Valeur d'un champ HID ; `None` s'il dépasse du rapport reçu.
pub fn hid_field(data: &[u8], bit: u16, size: u8) -> Option<u32> {
    let (from, size) = (bit as usize, size as usize);
    if size == 0 || size > 32 || from + size > data.len() * 8 {
        return None;
    }
    let raw = data[from / 8..(from + size).div_ceil(8)].iter().rev().fold(0u64, |a, b| a << 8 | *b as u64);
    Some((raw >> (from % 8) & ((1u64 << size) - 1)) as u32)
}

/// Avance d'un compteur sans fin de `size` bits, en passant par zéro au plus court.
pub fn hid_ticks(old: u32, new: u32, size: u8) -> i32 {
    let span = 1i64 << size.min(32);
    let d = (new as i64 - old as i64).rem_euclid(span);
    (if d >= span / 2 { d - span } else { d }) as i32
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Encoder {
    /// 1..63 = +, 65..127 = - (complément à deux).
    #[default]
    TwosComplement,
    /// 65.. = +, 1.. = - (bit de signe).
    SignMagnitude,
    /// 64 = repos.
    Offset64,
}

impl Encoder {
    pub fn decode(self, v: u8) -> i32 {
        let v = v as i32;
        match self {
            Self::TwosComplement => {
                if v < 64 {
                    v
                } else {
                    v - 128
                }
            }
            Self::SignMagnitude => {
                if v >= 64 {
                    v - 64
                } else {
                    -v
                }
            }
            Self::Offset64 => v - 64,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Curve {
    #[default]
    Linear,
    /// Plus de précision en bas de course.
    Slow,
    /// Plus de précision en haut de course.
    Fast,
    /// Précise au centre (EQ, filtre).
    SCurve,
}

impl Curve {
    pub fn apply(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Linear => x,
            Self::Slow => x * x,
            Self::Fast => 1.0 - (1.0 - x) * (1.0 - x),
            Self::SCurve => {
                let c = 2.0 * x - 1.0;
                0.5 + 0.5 * (0.35 * c + 0.65 * c * c * c)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Kind {
    Button {
        #[serde(default)]
        invert: bool,
    },
    Absolute {
        #[serde(default)]
        curve: Curve,
        #[serde(default)]
        invert: bool,
        #[serde(default = "yes")]
        soft_takeover: bool,
    },
    Relative {
        #[serde(default)]
        encoder: Encoder,
        /// Unités de l'action par cran.
        #[serde(default = "tick")]
        step: f32,
    },
}

fn yes() -> bool {
    true
}
fn tick() -> f32 {
    0.01
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub source: Source,
    pub kind: Kind,
    #[serde(flatten)]
    pub action: Action,
    /// Ne réagit que si la touche Shift du profil est dans cet état ; `None` = toujours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<bool>,
}

/// Voyant : message envoyé quand l'état de l'application change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Led {
    #[serde(flatten)]
    pub action: Action,
    pub target: Source,
    #[serde(default = "led_on")]
    pub on: u8,
    #[serde(default)]
    pub off: u8,
}

fn led_on() -> u8 {
    127
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub name: String,
    /// Fragments de nom de port MIDI qui activent ce profil.
    pub ports: Vec<String>,
    /// Contrôleur USB sans MIDI, `fabricant:produit` en hexadécimal. Seuls les appareils nommés ici sont ouverts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usb: Option<UsbId>,
    pub shift: Option<SourceOpt>,
    pub bindings: Vec<Binding>,
    pub leds: Vec<Led>,
    /// Script Rhai facultatif, exécuté en bac à sable.
    pub script: Option<String>,
}

pub type SourceOpt = Source;

/// Identifiant USB, écrit `17cc:1720` dans les profils.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct UsbId {
    pub vendor: u16,
    pub product: u16,
}

impl TryFrom<String> for UsbId {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        let hex = |x: &str| u16::from_str_radix(x, 16).ok().filter(|n| *n > 0);
        s.split_once(':')
            .and_then(|(v, p)| Some(Self { vendor: hex(v)?, product: hex(p)? }))
            .ok_or_else(|| format!("identifiant USB invalide : {s}"))
    }
}

impl From<UsbId> for String {
    fn from(u: UsbId) -> Self {
        format!("{:04x}:{:04x}", u.vendor, u.product)
    }
}

impl Profile {
    /// Lit un profil JSON externe en bornant sa taille et ses valeurs.
    pub fn parse(json: &str) -> Result<Self, String> {
        if json.len() > 2_000_000 {
            return Err("profil trop volumineux".into());
        }
        let p: Self = serde_json::from_str(json).map_err(|e| format!("profil illisible : {e}"))?;
        if p.bindings.len() + p.leds.len() > 4_000 {
            return Err("profil trop long".into());
        }
        for b in &p.bindings {
            if let Kind::Relative { step, .. } = b.kind
                && !(step.is_finite() && step.abs() <= 100.0)
            {
                return Err("pas d'encodeur invalide".into());
            }
            if let Source::Hid { size, .. } = b.source
                && !(1..=32).contains(&size)
            {
                return Err("champ USB invalide".into());
            }
        }
        if let Some(s) = &p.script {
            crate::script::Script::compile(s)?;
        }
        Ok(p)
    }

    pub fn matches(&self, port: &str) -> bool {
        let port = port.to_lowercase();
        self.ports.iter().any(|p| !p.is_empty() && port.contains(&p.to_lowercase()))
    }
}

/// Message MIDI canal décodé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiMsg {
    pub status: u8,
    pub d1: u8,
    pub d2: u8,
}

impl MidiMsg {
    pub fn parse(b: &[u8]) -> Option<Self> {
        match b {
            [s, a, v, ..] if (0x80..0xF0).contains(s) && *a < 128 && *v < 128 => {
                Some(Self { status: *s, d1: *a, d2: *v })
            }
            _ => None,
        }
    }

    pub fn source(self) -> Option<Source> {
        let channel = self.status & 0x0F;
        match self.status & 0xF0 {
            0x80 | 0x90 => Some(Source::Note { channel, number: self.d1 }),
            0xB0 => Some(Source::Cc { channel, number: self.d1 }),
            0xE0 => Some(Source::PitchBend { channel }),
            _ => None,
        }
    }

    pub fn is_down(self) -> bool {
        match self.status & 0xF0 {
            0x80 => false,
            _ => self.d2 > 0,
        }
    }
}

/// Seuil de rattrapage de la reprise en douceur (environ 4 % de la course).
const PICKUP: f32 = 0.04;

/// État d'une reprise en douceur : le contrôle n'agit qu'après avoir croisé la valeur actuelle.
#[derive(Clone, Copy, Debug, Default)]
pub struct Takeover {
    last: Option<f32>,
    engaged: bool,
    sent: f32,
}

impl Takeover {
    pub fn feed(&mut self, v: f32, current: Option<f32>) -> bool {
        let Some(cur) = current else {
            self.last = Some(v);
            return true;
        };
        // La valeur a bougé ailleurs (souris, autre contrôleur) : il faut la rattraper de nouveau.
        if self.engaged && (cur - self.sent).abs() > PICKUP * 1.5 {
            self.engaged = false;
        }
        if !self.engaged {
            let crossed = self.last.is_some_and(|l| (l - cur) * (v - cur) <= 0.0);
            self.engaged = crossed || (v - cur).abs() <= PICKUP;
        }
        self.last = Some(v);
        if self.engaged {
            self.sent = v;
        }
        self.engaged
    }

    pub fn release(&mut self) {
        self.engaged = false;
    }
}

/// Interprète un profil pour un port donné.
pub struct Mapper {
    pub profile: Profile,
    index: HashMap<Source, Vec<usize>>,
    takeover: HashMap<usize, Takeover>,
    msb: HashMap<(u8, u8), u8>,
    shift: bool,
    lit: HashMap<usize, bool>,
    script: Option<crate::script::Script>,
    /// Dernière position transmise de chaque commande HID absolue.
    settled: HashMap<usize, f32>,
    platters: [Platter; 4],
}

/// Plateau d'un deck : la plupart des contrôleurs envoient le même message pour rattraper et pour scratcher.
#[derive(Clone, Copy, Debug, Default)]
struct Platter {
    /// Le profil a un bouton « plateau touché » pour ce deck.
    sensor: bool,
    vinyl: bool,
    touched: bool,
    /// Sans capteur, le scratch dure tant que le plateau bouge.
    moved: Option<Instant>,
}

/// Immobilité qui met fin au scratch d'un plateau sans capteur.
const RELEASE: Duration = Duration::from_millis(120);

/// Bruit d'un potentiomètre HID au repos, en fraction de la course.
const HID_NOISE: f32 = 0.002;

impl Mapper {
    pub fn new(profile: Profile) -> Self {
        let mut index: HashMap<Source, Vec<usize>> = HashMap::new();
        for (i, b) in profile.bindings.iter().enumerate() {
            index.entry(b.source).or_default().push(i);
        }
        let mut platters = [Platter::default(); 4];
        for b in &profile.bindings {
            if let Action::ScratchTouch { deck } = b.action
                && let Some(p) = platters.get_mut(deck as usize)
            {
                *p = Platter { sensor: true, vinyl: true, ..Platter::default() };
            }
        }
        let script = profile.script.as_deref().and_then(|s| {
            crate::script::Script::compile(s).map_err(|e| tracing::warn!(error = %e, "script de profil ignoré")).ok()
        });
        Self {
            index,
            profile,
            takeover: HashMap::new(),
            msb: HashMap::new(),
            shift: false,
            lit: HashMap::new(),
            script,
            settled: HashMap::new(),
            platters,
        }
    }

    /// Un plateau touché scratche, relâché il rattrape. Sans capteur, c'est le mode vinyle qui décide.
    fn spin(&mut self, events: Vec<ActionEvent>) -> Vec<ActionEvent> {
        let mut out = Vec::with_capacity(events.len());
        for e in events {
            let (Action::ScratchTouch { deck }
            | Action::Scratch { deck }
            | Action::Jog { deck }
            | Action::ScratchMode { deck }) = e.action
            else {
                out.push(e);
                continue;
            };
            let Some(p) = self.platters.get_mut(deck as usize) else { continue };
            let touch = |down| ActionEvent::button(Action::ScratchTouch { deck }, down);
            match e.action {
                Action::ScratchTouch { .. } => {
                    let down = e.value == Value::Press && p.vinyl;
                    if down != p.touched {
                        p.touched = down;
                        out.push(e);
                    }
                }
                Action::ScratchMode { .. } if e.value == Value::Press => {
                    p.vinyl = !p.vinyl;
                    if std::mem::take(&mut p.touched) {
                        out.push(touch(false));
                    }
                    p.moved = None;
                    out.push(ActionEvent::button(e.action, p.vinyl));
                }
                Action::ScratchMode { .. } => {}
                _ => {
                    let scratch = p.vinyl || matches!(e.action, Action::Scratch { .. });
                    if !p.sensor && scratch {
                        p.moved = Some(Instant::now());
                        if !p.touched {
                            p.touched = true;
                            out.push(touch(true));
                        }
                    }
                    let action = if p.touched { Action::Scratch { deck } } else { Action::Jog { deck } };
                    out.push(ActionEvent::new(action, e.value));
                }
            }
        }
        out
    }

    /// À appeler régulièrement : relâche les plateaux sans capteur qui ne bougent plus.
    pub fn tick(&mut self) -> Vec<ActionEvent> {
        let mut out = vec![];
        for (deck, p) in (0..).zip(&mut self.platters) {
            if p.moved.is_some_and(|t| t.elapsed() > RELEASE) {
                p.moved = None;
                p.touched = false;
                out.push(ActionEvent::new(Action::ScratchTouch { deck }, Value::Release));
            }
        }
        out
    }

    /// Rapport d'un contrôleur sans MIDI : seuls les champs qui diffèrent du précédent, `old`, produisent une action.
    pub fn hid(&mut self, report: u8, data: &[u8], old: Option<&[u8]>, view: &AppView) -> Vec<ActionEvent> {
        let ev = self.read_hid(report, data, old, view);
        self.spin(ev)
    }

    fn read_hid(&mut self, report: u8, data: &[u8], old: Option<&[u8]>, view: &AppView) -> Vec<ActionEvent> {
        let mut out = vec![];
        let read = |s: Source| match s {
            Source::Hid { report: r, bit, size, max } if r == report => {
                let now = hid_field(data, bit, size)?;
                Some((now, old.and_then(|o| hid_field(o, bit, size)), size, max))
            }
            _ => None,
        };
        if let Some((now, ..)) = self.profile.shift.and_then(&read) {
            self.shift = now > 0;
        }
        for (i, b) in self.profile.bindings.iter().enumerate() {
            let Some((now, was, size, max)) = read(b.source) else { continue };
            if b.shift.is_some_and(|s| s != self.shift) {
                continue;
            }
            match b.kind {
                // Le premier rapport donne l'état de repos : il ne vaut pas un appui.
                Kind::Button { invert } => {
                    if was.is_some_and(|w| (w > 0) != (now > 0)) {
                        out.push(ActionEvent::button(b.action, (now > 0) != invert));
                    }
                }
                Kind::Absolute { curve, invert, soft_takeover } => {
                    let top = if max > 0 { max } else { ((1u64 << size) - 1) as u32 };
                    let x = (now as f32 / top as f32).min(1.0);
                    let still = self.settled.get(&i).is_some_and(|s| (s - x).abs() < HID_NOISE && x > 0.0 && x < 1.0);
                    if was == Some(now) || still {
                        continue;
                    }
                    self.settled.insert(i, x);
                    let v = curve.apply(if invert { 1.0 - x } else { x });
                    if self.takeover.entry(i).or_default().feed(v, view.current(b.action).filter(|_| soft_takeover)) {
                        out.push(ActionEvent::new(b.action, Value::Abs(v)));
                    }
                }
                Kind::Relative { step, .. } => {
                    let t = was.map_or(0, |w| hid_ticks(w, now, size));
                    if t != 0 {
                        out.push(ActionEvent::new(b.action, Value::Rel(t as f32 * step)));
                    }
                }
            }
        }
        out
    }

    pub fn midi(&mut self, m: MidiMsg, view: &AppView) -> Vec<ActionEvent> {
        let ev = self.read_midi(m, view);
        self.spin(ev)
    }

    fn read_midi(&mut self, m: MidiMsg, view: &AppView) -> Vec<ActionEvent> {
        let mut out = vec![];
        let Some(src) = m.source() else { return out };
        if self.profile.shift == Some(src) {
            self.shift = m.is_down();
            return out;
        }
        if let Some(s) = &mut self.script {
            match s.midi(m, self.shift) {
                Ok((ev, handled)) => {
                    out.extend(ev);
                    if handled {
                        return out;
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "script de profil désactivé après une erreur");
                    self.script = None;
                }
            }
        }
        // Contrôleurs 14 bits : le LSB arrive sur number + 32.
        let mut wide = None;
        if let Source::Cc { channel, number } = src {
            if number < 32 && self.index.contains_key(&Source::Cc14 { channel, number }) {
                self.msb.insert((channel, number), m.d2);
                return out;
            }
            if (32..64).contains(&number)
                && let Some(hi) = self.msb.get(&(channel, number - 32))
            {
                let k = Source::Cc14 { channel, number: number - 32 };
                wide = Some((k, ((*hi as u32) << 7 | m.d2 as u32) as f32 / 16_383.0));
            }
        }
        let (key, abs) = match (wide, src) {
            (Some(w), _) => w,
            (None, Source::PitchBend { .. }) => (src, ((m.d2 as u32) << 7 | m.d1 as u32) as f32 / 16_383.0),
            _ => (src, m.d2 as f32 / 127.0),
        };
        for i in self.index.get(&key).cloned().unwrap_or_default() {
            let b = &self.profile.bindings[i];
            if b.shift.is_some_and(|s| s != self.shift) {
                continue;
            }
            match b.kind {
                Kind::Button { invert } => out.push(ActionEvent::button(b.action, m.is_down() != invert)),
                Kind::Absolute { curve, invert, soft_takeover } => {
                    let v = curve.apply(if invert { 1.0 - abs } else { abs });
                    let cur = view.current(b.action).filter(|_| soft_takeover);
                    if self.takeover.entry(i).or_default().feed(v, cur) {
                        out.push(ActionEvent::new(b.action, Value::Abs(v)));
                    }
                }
                Kind::Relative { encoder, step } => {
                    let t = encoder.decode(m.d2);
                    if t != 0 {
                        out.push(ActionEvent::new(b.action, Value::Rel(t as f32 * step)));
                    }
                }
            }
        }
        out
    }

    /// Messages à envoyer pour mettre les voyants à jour (uniquement les changements).
    pub fn leds(&mut self, view: &AppView) -> Vec<[u8; 3]> {
        let mut out = vec![];
        for (i, l) in self.profile.leds.iter().enumerate() {
            // Les voyants d'un contrôleur sans MIDI dépendent de chaque modèle : rien à envoyer.
            if matches!(l.target, Source::Hid { .. }) {
                continue;
            }
            let on = match l.action {
                Action::ScratchMode { deck } => self.platters.get(deck as usize).is_some_and(|p| p.vinyl),
                a => is_lit(a, view),
            };
            if self.lit.insert(i, on) == Some(on) {
                continue;
            }
            let v = if on { l.on } else { l.off } & 0x7F;
            out.push(match l.target {
                Source::Note { channel, number } => [0x90 | (channel & 15), number & 0x7F, v],
                Source::Cc { channel, number } | Source::Cc14 { channel, number } => {
                    [0xB0 | (channel & 15), number & 0x7F, v]
                }
                Source::PitchBend { channel } => [0xE0 | (channel & 15), 0, v],
                Source::Hid { .. } => continue,
            });
        }
        out
    }

    /// Oublie l'état des voyants, par exemple après une reconnexion.
    pub fn reset_leds(&mut self) {
        self.lit.clear();
    }
}

pub fn is_lit(a: Action, v: &AppView) -> bool {
    let d = |i: u8| v.decks.get(i as usize).copied().unwrap_or_default();
    match a {
        Action::Play { deck } => d(deck).playing && !(d(deck).ending && v.blink),
        Action::Cue { deck } => d(deck).loaded && !d(deck).playing,
        Action::Sync { deck } => d(deck).sync,
        Action::Keylock { deck } => d(deck).keylock,
        Action::Hotcue { deck, index } => d(deck).hotcues >> index.min(7) & 1 == 1,
        Action::Quantize { deck } => d(deck).quantize,
        Action::Slip { deck } => d(deck).slip,
        Action::LoopToggle { deck }
        | Action::LoopAuto { deck, .. }
        | Action::LoopIn { deck }
        | Action::LoopOut { deck } => d(deck).loop_active,
        Action::FxToggle { deck, slot } => d(deck).fx >> slot.min(7) & 1 == 1,
        Action::EqKill { deck, band } => d(deck).kills >> band.min(2) & 1 == 1,
        Action::Pfl { deck } => d(deck).pfl,
        Action::Record => v.recording,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHEEL: Source = Source::Cc { channel: 0, number: 6 };
    const TOUCH: Source = Source::Note { channel: 0, number: 6 };
    const VINYL: Source = Source::Note { channel: 0, number: 7 };

    fn mapper(sources: &[(Source, Action)]) -> Mapper {
        let kind = |s| match s {
            Source::Cc { .. } => Kind::Relative { encoder: Encoder::TwosComplement, step: 0.5 },
            _ => Kind::Button { invert: false },
        };
        let bindings =
            sources.iter().map(|(s, a)| Binding { source: *s, kind: kind(*s), action: *a, shift: None }).collect();
        Mapper::new(Profile { bindings, ..Profile::default() })
    }

    fn send(m: &mut Mapper, b: [u8; 3]) -> Vec<ActionEvent> {
        m.midi(MidiMsg::parse(&b).unwrap(), &AppView::default())
    }

    #[test]
    fn a_single_wheel_nudges_and_scratches_when_touched() {
        let (jog, scratch) = (Action::Jog { deck: 0 }, Action::Scratch { deck: 0 });
        let touch = Action::ScratchTouch { deck: 0 };
        let mode = Action::ScratchMode { deck: 0 };
        let mut m = mapper(&[(WHEEL, jog), (TOUCH, touch), (VINYL, mode)]);
        let turn = |a| vec![ActionEvent::new(a, Value::Rel(0.5))];
        assert_eq!(send(&mut m, [0xB0, 6, 1]), turn(jog));
        assert_eq!(send(&mut m, [0x90, 6, 127]), [ActionEvent::press(touch)]);
        assert_eq!(send(&mut m, [0xB0, 6, 1]), turn(scratch));
        // Mode vinyle coupé plateau touché : le deck est relâché tout de suite.
        let off = [ActionEvent::button(touch, false), ActionEvent::button(mode, false)];
        assert_eq!(send(&mut m, [0x90, 7, 127]), off);
        assert_eq!(send(&mut m, [0x90, 7, 0]), []);
        assert_eq!(send(&mut m, [0xB0, 6, 1]), turn(jog));
        assert_eq!(send(&mut m, [0x90, 6, 0]), []);
        assert_eq!(send(&mut m, [0x90, 6, 127]), []);
        assert_eq!(send(&mut m, [0x90, 7, 127]), [ActionEvent::press(mode)]);
        assert_eq!(send(&mut m, [0x90, 6, 0]), []);
    }

    #[test]
    fn a_wheel_without_touch_sensor_scratches_while_it_moves() {
        let mut m = mapper(&[(WHEEL, Action::Jog { deck: 2 }), (VINYL, Action::ScratchMode { deck: 2 })]);
        let touch = |down| ActionEvent::button(Action::ScratchTouch { deck: 2 }, down);
        assert_eq!(send(&mut m, [0xB0, 6, 127]), [ActionEvent::new(Action::Jog { deck: 2 }, Value::Rel(-0.5))]);
        send(&mut m, [0x90, 7, 127]);
        let scratch = ActionEvent::new(Action::Scratch { deck: 2 }, Value::Rel(0.5));
        assert_eq!(send(&mut m, [0xB0, 6, 1]), [touch(true), scratch]);
        assert_eq!(send(&mut m, [0xB0, 6, 1]), [scratch]);
        assert_eq!(m.tick(), []);
        std::thread::sleep(RELEASE + Duration::from_millis(20));
        assert_eq!(m.tick(), [touch(false)]);
        assert_eq!(m.tick(), []);
    }
}
