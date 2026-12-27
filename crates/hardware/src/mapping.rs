//! Profils MIDI déclaratifs : sources, courbes, encodeurs, reprise en douceur, voyants.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::action::{Action, ActionEvent, AppView, Value};

/// Origine d'un message MIDI, indépendante de sa valeur.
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
    pub shift: Option<SourceOpt>,
    pub bindings: Vec<Binding>,
    pub leds: Vec<Led>,
    /// Script Rhai facultatif, exécuté en bac à sable.
    pub script: Option<String>,
}

pub type SourceOpt = Source;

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
}

impl Mapper {
    pub fn new(profile: Profile) -> Self {
        let mut index: HashMap<Source, Vec<usize>> = HashMap::new();
        for (i, b) in profile.bindings.iter().enumerate() {
            index.entry(b.source).or_default().push(i);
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
        }
    }

    pub fn midi(&mut self, m: MidiMsg, view: &AppView) -> Vec<ActionEvent> {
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
            let on = is_lit(l.action, view);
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
        Action::LoopToggle { deck } | Action::LoopAuto { deck, .. } => d(deck).loop_active,
        Action::FxToggle { deck, slot } => d(deck).fx >> slot.min(7) & 1 == 1,
        Action::EqKill { deck, band } => d(deck).kills >> band.min(2) & 1 == 1,
        Action::Pfl { deck } => d(deck).pfl,
        Action::Record => v.recording,
        _ => false,
    }
}
