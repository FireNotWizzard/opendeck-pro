//! Simulateur du Mk2 : produit les mêmes octets que le boîtier et décode ses voyants.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::protocol::{ControlKind, LedState, layout};

/// Geste sur le boîtier virtuel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SimInput {
    Button {
        id: String,
        down: bool,
    },
    /// 0..255
    Absolute {
        id: String,
        value: u8,
    },
    Relative {
        id: String,
        ticks: i32,
    },
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SimState {
    pub values: BTreeMap<&'static str, u8>,
    pub leds: BTreeMap<&'static str, bool>,
}

pub struct Mk2Sim {
    report: Vec<u8>,
    leds: LedState,
}

impl Default for Mk2Sim {
    fn default() -> Self {
        Self::new()
    }
}

impl Mk2Sim {
    pub fn new() -> Self {
        let l = layout();
        let mut report = vec![0u8; l.hid.length];
        report[0] = l.hid.report_id;
        // Position de repos crédible : EQ et joystick au centre, volumes ouverts, crossfader au milieu.
        for c in l.controls.iter().filter(|c| c.kind == ControlKind::Absolute) {
            report[c.hid.byte] = if c.id.ends_with("volume") { 255 } else { 128 };
        }
        Self { report, leds: LedState::default() }
    }

    /// Rapport HID courant.
    pub fn report(&self) -> &[u8] {
        &self.report
    }

    /// Applique un geste ; renvoie le rapport HID et, si le contrôle existe en MIDI, le message équivalent.
    pub fn input(&mut self, i: &SimInput) -> Result<(Vec<u8>, Option<[u8; 3]>), String> {
        let l = layout();
        let id = match i {
            SimInput::Button { id, .. } | SimInput::Absolute { id, .. } | SimInput::Relative { id, .. } => id,
        };
        let c = l.control(id).ok_or_else(|| format!("contrôle inconnu : {id}"))?;
        let b = &mut self.report[c.hid.byte];
        let v7 = match (i, c.kind) {
            (SimInput::Button { down, .. }, ControlKind::Button) => {
                if *down {
                    *b |= c.hid.mask
                } else {
                    *b &= !c.hid.mask
                }
                if *down { 0x7F } else { 0 }
            }
            (SimInput::Absolute { value, .. }, ControlKind::Absolute) => {
                *b = *value;
                value >> 1
            }
            (SimInput::Relative { ticks, .. }, ControlKind::Relative) => {
                let t = (*ticks).clamp(-60, 60);
                *b = b.wrapping_add_signed(t as i8);
                (t & 0x7F) as u8
            }
            _ => return Err(format!("geste incompatible avec {id}")),
        };
        Ok((self.report.clone(), c.midi.map(|n| [l.midi.status, n, v7])))
    }

    pub fn led_hid(&mut self, b: &[u8]) {
        self.leds = LedState::from_hid(b);
    }

    pub fn led_midi(&mut self, m: [u8; 3]) {
        for (id, p) in layout().leds() {
            if p.midi == m[1] {
                if m[2] > 0 {
                    self.leds.0.insert(id)
                } else {
                    self.leds.0.remove(id)
                };
            }
        }
    }

    pub fn leds(&self) -> &LedState {
        &self.leds
    }

    pub fn state(&self) -> SimState {
        let values = layout()
            .controls
            .iter()
            .map(|c| {
                let v = self.report[c.hid.byte];
                (c.id.as_str(), if c.kind == ControlKind::Button { u8::from(v & c.hid.mask != 0) } else { v })
            })
            .collect();
        SimState { values, leds: self.leds.as_map() }
    }
}
