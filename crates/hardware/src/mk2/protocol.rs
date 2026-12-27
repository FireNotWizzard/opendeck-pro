//! Décodage des rapports HID et des messages MIDI, encodage des voyants.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::mapping::MidiMsg;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ControlKind {
    Button,
    Absolute,
    Relative,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct HidPos {
    pub byte: usize,
    #[serde(default)]
    pub mask: u8,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LedPos {
    pub hid: HidPos,
    pub midi: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Control {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: ControlKind,
    pub hid: HidPos,
    /// `None` : ce contrôle n'existe pas en MIDI.
    pub midi: Option<u8>,
    #[serde(default)]
    pub led: Option<LedPos>,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Usb {
    pub vendor: u16,
    pub products: Vec<u16>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HidInfo {
    pub report_id: u8,
    pub length: usize,
    pub led_length: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MidiInfo {
    pub status: u8,
    pub init: [u8; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExtraLed {
    pub id: String,
    #[serde(flatten)]
    pub pos: LedPos,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub name: String,
    pub usb: Usb,
    pub midi_ports: Vec<String>,
    pub hid: HidInfo,
    pub midi: MidiInfo,
    pub extra_leds: Vec<ExtraLed>,
    pub controls: Vec<Control>,
}

impl Layout {
    pub fn control(&self, id: &str) -> Option<&Control> {
        self.controls.iter().find(|c| c.id == id)
    }

    /// Tous les voyants, dans un ordre stable.
    pub fn leds(&self) -> impl Iterator<Item = (&str, LedPos)> {
        self.controls
            .iter()
            .filter_map(|c| Some((c.id.as_str(), c.led?)))
            .chain(self.extra_leds.iter().map(|l| (l.id.as_str(), l.pos)))
    }
}

pub fn layout() -> &'static Layout {
    static L: OnceLock<Layout> = OnceLock::new();
    L.get_or_init(|| {
        serde_json::from_str(include_str!("../../profiles/hercules-mk2.json"))
            .unwrap_or_else(|e| unreachable!("profil Mk2 embarqué invalide : {e}"))
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Mk2Event {
    Button {
        id: &'static str,
        down: bool,
    },
    /// 0..255 quel que soit le transport.
    Absolute {
        id: &'static str,
        value: u8,
    },
    Relative {
        id: &'static str,
        ticks: i32,
    },
}

/// Transforme les octets reçus en événements. Garde l'état précédent pour ne signaler que les changements.
#[derive(Default)]
pub struct Decoder {
    last: Option<Vec<u8>>,
}

impl Decoder {
    pub fn hid(&mut self, r: &[u8]) -> Vec<Mk2Event> {
        let l = layout();
        let mut out = vec![];
        if r.first() != Some(&l.hid.report_id) || r.len() < l.hid.length {
            return out;
        }
        let prev = self.last.as_deref();
        for c in &l.controls {
            let v = r[c.hid.byte];
            let p = prev.map(|p| p[c.hid.byte]);
            let id = c.id.as_str();
            match c.kind {
                ControlKind::Button => {
                    let down = v & c.hid.mask != 0;
                    if down != p.is_some_and(|p| p & c.hid.mask != 0) {
                        out.push(Mk2Event::Button { id, down });
                    }
                }
                // Le premier rapport donne la position réelle de tous les potentiomètres.
                ControlKind::Absolute if p != Some(v) => out.push(Mk2Event::Absolute { id, value: v }),
                ControlKind::Absolute => {}
                ControlKind::Relative => {
                    // Compteur 8 bits circulaire ; la première valeur ne sert que de référence.
                    if let Some(p) = p {
                        let d = v.wrapping_sub(p) as i8 as i32;
                        if d != 0 {
                            out.push(Mk2Event::Relative { id, ticks: d });
                        }
                    }
                }
            }
        }
        self.last = Some(r[..l.hid.length].to_vec());
        out
    }

    pub fn midi(&mut self, m: MidiMsg) -> Option<Mk2Event> {
        let l = layout();
        if m.status & 0xF0 != l.midi.status {
            return None;
        }
        let c = l.controls.iter().find(|c| c.midi == Some(m.d1))?;
        let id = c.id.as_str();
        Some(match c.kind {
            ControlKind::Button => Mk2Event::Button { id, down: m.d2 > 0 },
            // 7 bits étendus à 8 : 0 -> 0, 127 -> 255.
            ControlKind::Absolute => Mk2Event::Absolute { id, value: m.d2 << 1 | m.d2 >> 6 },
            ControlKind::Relative => {
                let ticks = if m.d2 < 64 { m.d2 as i32 } else { m.d2 as i32 - 128 };
                if ticks == 0 {
                    return None;
                }
                Mk2Event::Relative { id, ticks }
            }
        })
    }
}

/// Ensemble des voyants allumés, désignés par leur identifiant de contrôle.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct LedState(pub BTreeSet<&'static str>);

impl LedState {
    pub fn set(&mut self, id: &'static str, on: bool) {
        if on {
            self.0.insert(id);
        }
    }

    pub fn to_hid(&self) -> Vec<u8> {
        let l = layout();
        let mut out = vec![0u8; l.hid.led_length];
        for (id, p) in l.leds() {
            if self.0.contains(id) {
                out[p.hid.byte] |= p.hid.mask;
            }
        }
        out
    }

    pub fn from_hid(b: &[u8]) -> Self {
        let mut s = Self::default();
        for (id, p) in layout().leds() {
            s.set(id, b.get(p.hid.byte).is_some_and(|v| v & p.hid.mask != 0));
        }
        s
    }

    /// Messages MIDI nécessaires pour passer de `prev` à `self` ; tous si `prev` est inconnu.
    pub fn midi_diff(&self, prev: Option<&Self>) -> Vec<[u8; 3]> {
        let st = layout().midi.status;
        layout()
            .leds()
            .filter(|(id, _)| prev.is_none_or(|p| p.0.contains(id) != self.0.contains(id)))
            .map(|(id, p)| [st, p.midi, if self.0.contains(id) { 0x7F } else { 0 }])
            .collect()
    }

    pub fn as_map(&self) -> BTreeMap<&'static str, bool> {
        layout().leds().map(|(id, _)| (id, self.0.contains(id))).collect()
    }
}
