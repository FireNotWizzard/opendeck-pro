//! Profils fournis avec l'application, écrits d'après les listes de messages MIDI publiées par les fabricants.
//!
//! Aucun n'a été essayé sur le vrai appareil : `docs/CONTROLLERS.md` le dit pour chaque modèle.

use std::sync::LazyLock;

use crate::action::Action as A;
use crate::mapping::{Binding, Curve, Encoder, Kind, Led, Profile, Source};

#[derive(Clone, Debug)]
pub struct Model {
    pub maker: &'static str,
    pub name: &'static str,
    pub profile: Profile,
}

/// Contrôleurs reconnus dès le branchement, en plus de ceux que l'utilisateur configure.
pub fn models() -> &'static [Model] {
    static ALL: LazyLock<Vec<Model>> = LazyLock::new(|| {
        vec![
            pioneer("DDJ-FLX4", Pads { decks: [7, 9], shifted: Shifted::NextChannel }, true),
            pioneer("DDJ-400", Pads { decks: [7, 9], shifted: Shifted::NextChannel }, true),
            pioneer("DDJ-200", Pads { decks: [7, 9], shifted: Shifted::NextChannel }, false),
            pioneer("DDJ-SB3", Pads { decks: [7, 8], shifted: Shifted::PlusEight }, true),
            inpulse("DJControl Inpulse 200", &["Inpulse 200"], 4, false),
            inpulse("DJControl Inpulse 300", &["Inpulse 300"], 8, true),
            inpulse("DJControl Inpulse 500", &["Inpulse 500"], 8, true),
        ]
    });
    &ALL
}

/// (fabricant, modèle) de tout ce qui marche sans réglage, pilote dédié compris.
pub fn recognised() -> Vec<(&'static str, &'static str)> {
    let driver = ("Hercules", "DJ Console Mk2");
    models().iter().map(|m| (m.maker, m.name)).chain([driver]).collect()
}

/// Le nom le plus précis l'emporte.
pub fn find(port: &str) -> Option<&'static Model> {
    models().iter().find(|m| m.profile.matches(port))
}

struct Build(Profile);

impl Build {
    fn new(name: &str, ports: &[&str]) -> Self {
        let ports = ports.iter().map(|p| (*p).to_string()).collect();
        Self(Profile { name: name.into(), ports, ..Profile::default() })
    }
    fn bind(&mut self, source: Source, kind: Kind, action: A) {
        self.0.bindings.push(Binding { source, kind, action, shift: None });
    }
    fn key(&mut self, channel: u8, number: u8, action: A) {
        self.bind(Source::Note { channel, number }, Kind::Button { invert: false }, action);
    }
    /// Bouton dont le voyant répond au même message.
    fn lit(&mut self, channel: u8, number: u8, action: A) {
        self.key(channel, number, action);
        self.0.leds.push(Led { action, target: Source::Note { channel, number }, on: 127, off: 0 });
    }
    fn pot(&mut self, channel: u8, number: u8, action: A, invert: bool) {
        let kind = Kind::Absolute { curve: Curve::Linear, invert, soft_takeover: true };
        self.bind(Source::Cc14 { channel, number }, kind, action);
    }
    fn wheel(&mut self, channel: u8, number: u8, action: A, encoder: Encoder, step: f32) {
        self.bind(Source::Cc { channel, number }, Kind::Relative { encoder, step }, action);
    }
}

#[derive(Clone, Copy)]
enum Shifted {
    NextChannel,
    PlusEight,
}

#[derive(Clone, Copy)]
struct Pads {
    decks: [u8; 2],
    shifted: Shifted,
}

/// Contrôleurs deux voies de Pioneer DJ et AlphaTheta : ils partagent le même plan de messages.
/// Sources : « DDJ-FLX4 MIDI message list » et « DDJ-SB3 MIDI message list », AlphaTheta.
fn pioneer(name: &'static str, pads: Pads, full: bool) -> Model {
    let mut b = Build::new(&format!("Pioneer DJ {name}"), &[name]);
    // Plateau : 720 crans par tour ; la mesure « un tour complet » des réglages corrige si besoin.
    let turn = 1.0 / 720.0;
    for deck in 0..2u8 {
        let c = deck;
        b.lit(c, 0x0B, A::Play { deck });
        b.lit(c, 0x0C, A::Cue { deck });
        b.key(c, 0x48, A::ToStart { deck });
        b.key(c, 0x47, A::Censor { deck });
        b.lit(c, 0x58, A::Sync { deck });
        b.lit(c, 0x54, A::Pfl { deck });
        b.key(c, 0x36, A::ScratchTouch { deck });
        b.wheel(c, 0x22, A::Scratch { deck }, Encoder::Offset64, turn);
        for side in [0x21, 0x23] {
            b.wheel(c, side, A::Jog { deck }, Encoder::Offset64, turn);
        }
        // Le curseur envoie zéro en haut, côté « moins ».
        b.pot(c, 0x00, A::Tempo { deck }, false);
        b.pot(c, 0x04, A::Trim { deck }, false);
        for (n, band) in [(0x07, 2), (0x0B, 1), (0x0F, 0)] {
            b.pot(c, n, A::Eq { deck, band }, false);
        }
        b.pot(c, 0x13, A::Fader { deck }, false);
        b.pot(6, 0x17 + deck, A::Filter { deck }, false);
        if full {
            b.key(6, 0x46 + deck, A::Load { deck });
        }
        if name != "DDJ-SB3" && full {
            b.lit(c, 0x10, A::LoopIn { deck });
            b.lit(c, 0x11, A::LoopOut { deck });
            b.lit(c, 0x4D, A::LoopToggle { deck });
            b.key(c, 0x51, A::LoopHalve { deck });
            b.key(c, 0x53, A::LoopDouble { deck });
        }
        let p = pads.decks[deck as usize];
        for index in 0..8u8 {
            b.lit(p, index, A::Hotcue { deck, index });
            let (sc, sn) = match pads.shifted {
                Shifted::NextChannel => (p + 1, index),
                Shifted::PlusEight => (p, index + 8),
            };
            b.key(sc, sn, A::HotcueClear { deck, index });
        }
    }
    b.pot(6, 0x1F, A::Crossfader, false);
    if full {
        b.pot(6, 0x08, A::MasterGain, false);
        b.pot(6, 0x0D, A::PhonesGain, false);
        b.wheel(6, 0x40, A::BrowseY, Encoder::TwosComplement, 1.0);
        b.key(6, 0x41, A::BrowseEnter);
    }
    if name == "DDJ-FLX4" || name == "DDJ-400" {
        b.pot(6, 0x0C, A::PhonesMix, false);
    }
    Model { maker: "Pioneer DJ", name, profile: b.0 }
}

/// Famille DJControl Inpulse d'Hercules, un canal par deck.
/// Sources : « List of MIDI commands » des Inpulse 200, 300 et 500, Guillemot Corporation.
fn inpulse(name: &'static str, ports: &[&str], pads: u8, mid: bool) -> Model {
    let mut b = Build::new(&format!("Hercules {name}"), ports);
    let turn = 1.0 / 400.0;
    for deck in 0..2u8 {
        let c = deck + 1;
        b.lit(c, 0x07, A::Play { deck });
        b.lit(c, 0x06, A::Cue { deck });
        b.lit(c, 0x05, A::Sync { deck });
        b.lit(c, 0x0C, A::Pfl { deck });
        b.key(c, 0x0D, A::Load { deck });
        b.lit(c, 0x09, A::LoopIn { deck });
        b.lit(c, 0x0A, A::LoopOut { deck });
        if mid {
            b.lit(c, 0x01, A::Slip { deck });
            b.lit(c, 0x02, A::Quantize { deck });
            b.pot(c, 0x03, A::Eq { deck, band: 1 }, false);
        }
        b.key(c, 0x08, A::ScratchTouch { deck });
        b.wheel(c, 0x09, A::Jog { deck }, Encoder::TwosComplement, turn);
        b.wheel(c, 0x0A, A::Scratch { deck }, Encoder::TwosComplement, turn);
        b.pot(c, 0x00, A::Fader { deck }, false);
        b.pot(c, 0x01, A::Filter { deck }, false);
        b.pot(c, 0x02, A::Eq { deck, band: 0 }, false);
        b.pot(c, 0x04, A::Eq { deck, band: 2 }, false);
        b.pot(c, 0x05, A::Trim { deck }, false);
        b.pot(c, 0x08, A::Tempo { deck }, false);
        // Premier mode des pads : les hot cues ; huit notes plus loin quand Shift est tenu.
        for index in 0..pads {
            b.lit(5 + c, index, A::Hotcue { deck, index });
            b.key(5 + c, 8 + index, A::HotcueClear { deck, index });
        }
        // Avec Shift, le contrôleur change lui-même de canal.
        b.key(c + 3, 0x07, A::Censor { deck });
        b.key(c + 3, 0x06, A::ToStart { deck });
        b.key(c + 3, 0x05, A::Leader { deck });
    }
    b.pot(0, 0x00, A::Crossfader, false);
    b.pot(0, 0x03, A::MasterGain, false);
    b.pot(0, 0x04, A::PhonesGain, false);
    b.wheel(0, 0x01, A::BrowseY, Encoder::TwosComplement, 1.0);
    b.key(0, 0x00, A::BrowseEnter);
    Model { maker: "Hercules", name, profile: b.0 }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::action::{ActionEvent, AppView, Value};
    use crate::mapping::{Mapper, MidiMsg};

    #[test]
    fn every_model_covers_the_essentials_without_conflict() {
        let mut names = HashSet::new();
        for m in models() {
            let p = &m.profile;
            assert!(names.insert(m.name), "{} en double", m.name);
            for deck in 0..2 {
                for a in [
                    A::Play { deck },
                    A::Cue { deck },
                    A::Sync { deck },
                    A::Fader { deck },
                    A::Tempo { deck },
                    A::Eq { deck, band: 0 },
                    A::Eq { deck, band: 2 },
                    A::Filter { deck },
                    A::Pfl { deck },
                    A::Jog { deck },
                    A::Scratch { deck },
                    A::ScratchTouch { deck },
                    A::Hotcue { deck, index: 3 },
                ] {
                    assert!(p.bindings.iter().any(|b| b.action == a), "{} : {a:?} manque", m.name);
                }
            }
            let mut used = HashSet::new();
            for b in &p.bindings {
                assert!(used.insert(b.source), "{} : {:?} a deux fonctions", m.name, b.source);
                // Un réglage fin occupe aussi le numéro + 32 : rien d'autre ne doit s'y trouver.
                if let Source::Cc14 { channel, number } = b.source {
                    for n in [number, number + 32] {
                        assert!(
                            !p.bindings.iter().any(|o| o.source == Source::Cc { channel, number: n }),
                            "{}",
                            m.name
                        );
                    }
                }
            }
            let json = serde_json::to_string(p).unwrap();
            assert_eq!(&Profile::parse(&json).unwrap(), p, "{}", m.name);
        }
    }

    #[test]
    fn ports_are_recognised_on_every_system() {
        for (port, name) in [
            ("DDJ-FLX4:DDJ-FLX4 MIDI 1 24:0", "DDJ-FLX4"),
            ("DDJ-400", "DDJ-400"),
            ("2- DDJ-SB3", "DDJ-SB3"),
            ("DJControl Inpulse 300 MK2", "DJControl Inpulse 300"),
            ("DJControl Inpulse 500 MIDI 1", "DJControl Inpulse 500"),
        ] {
            assert_eq!(find(port).map(|m| m.name), Some(name), "{port}");
        }
        assert!(find("nanoKONTROL2").is_none());
    }

    #[test]
    fn documented_messages_do_what_they_say() {
        let run = |model: &str, msgs: &[[u8; 3]]| -> Vec<ActionEvent> {
            let mut m = Mapper::new(find(model).unwrap().profile.clone());
            let v = AppView::default();
            msgs.iter().flat_map(|b| m.midi(MidiMsg::parse(b).unwrap(), &v)).collect()
        };
        assert_eq!(run("DDJ-FLX4", &[[0x91, 0x0B, 0x7F]]), [ActionEvent::press(A::Play { deck: 1 })]);
        // Platine tournée vers la droite : 0x41, vers la gauche : 0x3F.
        let j = run("DDJ-FLX4", &[[0x90, 0x36, 0x7F], [0xB0, 0x22, 0x41], [0xB0, 0x22, 0x3F]]);
        assert_eq!(j[1].action, A::Scratch { deck: 0 });
        assert!(matches!(j[1].value, Value::Rel(x) if x > 0.0) && matches!(j[2].value, Value::Rel(x) if x < 0.0));
        let f = run("DDJ-400", &[[0xB6, 0x1F, 0x7F], [0xB6, 0x3F, 0x7F]]);
        assert_eq!((f.len(), f.first().map(|e| e.action)), (0, None), "reprise douce : la butée est loin de la valeur");
        let f = run("DDJ-400", &[[0xB6, 0x1F, 0], [0xB6, 0x3F, 0], [0xB6, 0x1F, 0x7F], [0xB6, 0x3F, 0x7F]]);
        assert_eq!(f.last(), Some(&ActionEvent::new(A::Crossfader, Value::Abs(1.0))));
        assert_eq!(run("Inpulse 300", &[[0x97, 0x05, 0x7F]]), [ActionEvent::press(A::Hotcue { deck: 1, index: 5 })]);
        let j = run("Inpulse 200", &[[0x91, 0x08, 0x7F], [0xB1, 0x0A, 0x7F]]);
        assert!(matches!(j[1], ActionEvent { action: A::Scratch { deck: 0 }, value: Value::Rel(x) } if x < 0.0));
    }
}
