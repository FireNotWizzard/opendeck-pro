//! Profils fournis avec l'application, écrits d'après les listes de messages MIDI publiées par les fabricants.
//!
//! Aucun n'a été essayé par nous sur le vrai appareil : `docs/CONTROLLERS.md` le dit pour chaque modèle.

use std::sync::LazyLock;

use crate::action::Action as A;
use crate::mapping::{Binding, Curve, Encoder, Kind, Led, Profile, SamePad, ShiftLayer, Source};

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
            // Avant le modèle de 2019 : son nom de port contient aussi « Inpulse 200 ».
            inpulse_200_mk2(),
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
        self.lamp(channel, number, action, 127);
    }
    fn lamp(&mut self, channel: u8, number: u8, action: A, on: u8) {
        self.0.leds.push(Led { action, target: Source::Note { channel, number }, on, off: 0 });
    }
    fn pot(&mut self, channel: u8, number: u8, action: A, invert: bool) {
        let kind = Kind::Absolute { curve: Curve::Linear, invert, takeover: None };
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
        // Zéro en butée basse, comme les autres faders de la marque, donc côté « plus vite ».
        b.pot(c, 0x08, A::Tempo { deck }, true);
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

/// Hercules DJControl Inpulse 200 MK2 (2023), USB 06F8:B130.
///
/// Hercules ne publie pas la liste de ses messages. Sources : la liste officielle de l'Inpulse 200 d'origine, le
/// manuel du MK2, et les numéros relevés par un possesseur du MK2 dans son réglage pour djay Pro (port
/// « DJControl Inpulse 200 Mk2 »), qui concordent. L'écran « Tester et corriger » permet de changer un numéro si une
/// autre version du micrologiciel diffère.
///
/// Les boutons MASTER et HEADPHONES (CC 3 et 4) et la touche casque MASTER (note 2) agissent dans la carte son du
/// contrôleur : les suivre aussi dans l'application réglerait deux fois le volume. Ils restent donc sans effet ici.
fn inpulse_200_mk2() -> Model {
    let name = "DJControl Inpulse 200 MK2";
    let mut b = Build::new(&format!("Hercules {name}"), &["Inpulse 200 MK2", "Inpulse 200 MKII"]);
    let turn = 1.0 / 400.0;
    for deck in 0..2u8 {
        let c = deck + 1;
        // Avec Shift, le contrôleur envoie la même note sur un autre canal ; pour les pads, huit plus loin.
        let (sc, pads) = (c + 3, c + 5);
        b.0.layers.push(ShiftLayer { channel: sc, base: c, bits: 0 });
        b.0.layers.push(ShiftLayer { channel: pads, base: pads, bits: 8 });
        b.0.same_pad.push(SamePad { channel: pads, mask: 0x07 });

        b.lit(c, 0x07, A::Play { deck });
        b.lit(c, 0x06, A::Cue { deck });
        b.lit(c, 0x05, A::Sync { deck });
        b.lit(c, 0x0C, A::Pfl { deck });
        b.key(c, 0x0D, A::Load { deck });
        b.lit(c, 0x03, A::LoopAuto { deck, beats: 4.0 });
        b.key(c, 0x09, A::LoopHalve { deck });
        b.key(c, 0x0A, A::LoopDouble { deck });
        for n in [0x09, 0x0A] {
            b.lamp(c, n, A::LoopToggle { deck }, 127);
        }
        b.key(sc, 0x07, A::Censor { deck });
        b.key(sc, 0x06, A::ToStart { deck });
        b.key(sc, 0x05, A::Leader { deck });
        b.key(sc, 0x0C, A::Keylock { deck });
        b.key(sc, 0x0D, A::Eject { deck });
        b.key(sc, 0x03, A::ScratchMode { deck });
        b.key(sc, 0x09, A::LoopIn { deck });
        b.key(sc, 0x0A, A::LoopOut { deck });

        b.key(c, 0x08, A::ScratchTouch { deck });
        b.wheel(c, 0x09, A::Jog { deck }, Encoder::TwosComplement, turn);
        b.wheel(c, 0x0A, A::Scratch { deck }, Encoder::TwosComplement, turn);
        for n in [0x09, 0x0A] {
            b.wheel(sc, n, A::Search { deck }, Encoder::TwosComplement, turn);
        }

        for (n, a, invert) in [
            (0x00, A::Fader { deck }, false),
            (0x01, A::Filter { deck }, false),
            (0x02, A::Eq { deck, band: 0 }, false),
            (0x04, A::Eq { deck, band: 2 }, false),
            (0x05, A::Trim { deck }, false),
            (0x08, A::Tempo { deck }, true),
        ] {
            b.pot(c, n, a, invert);
            // La même commande garde son effet quand Shift est tenu par mégarde. Le tempo aussi : le lâcher
            // d'un seul coup au retour ferait sauter la vitesse.
            b.pot(sc, n, a, invert);
        }

        for mode in 0..4u8 {
            b.key(c, 0x0F + mode, A::PadMode { deck, mode });
        }
        // Voix, mélodie, basse, batterie : l'ordre imprimé dans le manuel, traduit vers celui de l'application.
        for (pad, stem) in [0u8, 3, 2, 1].into_iter().enumerate() {
            let index = pad as u8;
            b.lit(pads, index, A::Hotcue { deck, index });
            b.key(pads, 0x08 + index, A::HotcueClear { deck, index });
            b.lit(pads, 0x10 + index, A::StemMute { deck, stem });
            b.lit(pads, 0x20 + index, A::PadFx { deck, index });
            b.key(pads, 0x28 + index, A::PadFx { deck, index: index + 4 });
            let slot = deck * 4 + index;
            b.lit(pads, 0x30 + index, A::Sampler { slot });
            b.key(pads, 0x38 + index, A::Sampler { slot: slot + 8 });
        }

        // Deux jeux de numéros pour les mêmes flèches, selon que le guide est actif ou non dans le contrôleur.
        for (n, a) in [
            (0x1C, A::BeatArrow { deck, left: true }),
            (0x1D, A::BeatArrow { deck, left: false }),
            (0x1E, A::TempoArrow { deck, up: true }),
            (0x1F, A::TempoArrow { deck, up: false }),
        ] {
            b.lamp(c, n, a, 127);
            b.lamp(c, n + 5, a, 127);
        }
    }
    b.pot(0, 0x00, A::Crossfader, false);
    b.wheel(0, 0x01, A::BrowseY, Encoder::TwosComplement, 1.0);
    b.key(0, 0x00, A::BrowseEnter);
    b.key(3, 0x00, A::BrowseX);
    b.key(0, 0x01, A::GuideToggle);
    b.lit(0, 0x03, A::Suggest);
    b.key(3, 0x03, A::Prepare);
    b.0.layers.push(ShiftLayer { channel: 3, base: 0, bits: 0 });
    // Anneau du sélecteur : blanc, bleu quand le deck 1 mène, rouge quand c'est le deck 2.
    b.lamp(0, 0x05, A::Power, 0x7F);
    b.lamp(0, 0x05, A::Leader { deck: 0 }, 0x0B);
    b.lamp(0, 0x05, A::Leader { deck: 1 }, 0x60);
    // Demande la position des faders et des potentiomètres.
    b.0.init.push([0xB0, 0x7F, 0x7F]);
    Model { maker: "Hercules", name, profile: b.0 }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::action::{ActionEvent, AppView, DeckView, Targets, Value};
    use crate::mapping::{Mapper, MidiMsg, TakeoverMode};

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
            ("DJControl Inpulse 200", "DJControl Inpulse 200"),
            ("DJControl Inpulse 200 Mk2", "DJControl Inpulse 200 MK2"),
            ("2- DJControl Inpulse 200 MK2", "DJControl Inpulse 200 MK2"),
            ("DJControl Inpulse 200 Mk2:DJControl Inpulse 200 Mk2 MIDI 1 28:0", "DJControl Inpulse 200 MK2"),
            ("DJControl Inpulse 500 MIDI 1", "DJControl Inpulse 500"),
        ] {
            assert_eq!(find(port).map(|m| m.name), Some(name), "{port}");
        }
        assert!(find("nanoKONTROL2").is_none());
        // L'ancienne DJ Console Mk2 de 2005 a son pilote : aucun des deux ne doit prendre la place de l'autre.
        let old = &crate::mk2::layout().midi_ports;
        assert!(!old.iter().any(|p| "djcontrol inpulse 200 mk2".contains(&p.to_lowercase())));
    }

    #[test]
    fn documented_messages_do_what_they_say() {
        let run = |model: &str, msgs: &[[u8; 3]]| -> Vec<ActionEvent> {
            let mut m = Mapper::new(find(model).unwrap().profile.clone());
            msgs.iter().flat_map(|b| m.midi(MidiMsg::parse(b).unwrap(), &())).collect()
        };
        assert_eq!(run("DDJ-FLX4", &[[0x91, 0x0B, 0x7F]]), [ActionEvent::press(A::Play { deck: 1 })]);
        // Platine tournée vers la droite : 0x41, vers la gauche : 0x3F.
        let j = run("DDJ-FLX4", &[[0x90, 0x36, 0x7F], [0xB0, 0x22, 0x41], [0xB0, 0x22, 0x3F]]);
        assert_eq!(j[1].action, A::Scratch { deck: 0 });
        assert!(matches!(j[1].value, Value::Rel(x) if x > 0.0) && matches!(j[2].value, Value::Rel(x) if x < 0.0));
        let f = run("DDJ-400", &[[0xB6, 0x1F, 0], [0xB6, 0x3F, 0], [0xB6, 0x1F, 0x7F], [0xB6, 0x3F, 0x7F]]);
        assert_eq!(f.last(), Some(&ActionEvent::new(A::Crossfader, Value::Abs(1.0))));
        assert_eq!(run("Inpulse 300", &[[0x97, 0x05, 0x7F]]), [ActionEvent::press(A::Hotcue { deck: 1, index: 5 })]);
        let j = run("Inpulse 200", &[[0x91, 0x08, 0x7F], [0xB1, 0x0A, 0x7F]]);
        assert!(matches!(j[1], ActionEvent { action: A::Scratch { deck: 0 }, value: Value::Rel(x) } if x < 0.0));
    }
    struct Mk2(Mapper);
    impl Mk2 {
        fn new() -> Self {
            Self(Mapper::new(find("DJControl Inpulse 200 Mk2").unwrap().profile.clone()))
        }
        fn send(&mut self, b: [u8; 3]) -> Vec<ActionEvent> {
            self.0.midi(MidiMsg::parse(&b).unwrap(), &())
        }
        /// Appui puis relâchement.
        fn tap(&mut self, status: u8, note: u8) -> A {
            let down = self.send([status, note, 0x7F]);
            assert_eq!(down.len(), 1, "{status:02x} {note:02x}");
            assert_eq!(self.send([status, note, 0]), [ActionEvent::button(down[0].action, false)]);
            down[0].action
        }
    }

    #[test]
    fn inpulse_200_mk2_buttons_match_the_panel() {
        let mut m = Mk2::new();
        for deck in 0..2u8 {
            let (c, s, p) = (0x91 + deck, 0x94 + deck, 0x96 + deck);
            for (status, note, a) in [
                (c, 0x07, A::Play { deck }),
                (c, 0x06, A::Cue { deck }),
                (c, 0x05, A::Sync { deck }),
                (s, 0x05, A::Leader { deck }),
                (c, 0x03, A::LoopAuto { deck, beats: 4.0 }),
                (s, 0x03, A::ScratchMode { deck }),
                (c, 0x09, A::LoopHalve { deck }),
                (s, 0x09, A::LoopIn { deck }),
                (c, 0x0A, A::LoopDouble { deck }),
                (s, 0x0A, A::LoopOut { deck }),
                (c, 0x0C, A::Pfl { deck }),
                (c, 0x0D, A::Load { deck }),
                (p, 0x03, A::Hotcue { deck, index: 3 }),
                (p, 0x0B, A::HotcueClear { deck, index: 3 }),
                (p, 0x10, A::StemMute { deck, stem: 0 }),
                (p, 0x13, A::StemMute { deck, stem: 1 }),
                (p, 0x21, A::PadFx { deck, index: 1 }),
                (p, 0x32, A::Sampler { slot: deck * 4 + 2 }),
            ] {
                if let A::ScratchMode { .. } = a {
                    // Bascule : le relâchement ne dit rien.
                    assert_eq!(m.send([status, note, 0x7F]), [ActionEvent::button(a, false)]);
                    assert_eq!(m.send([status, note, 0]), []);
                    m.send([status, note, 0x7F]);
                    m.send([status, note, 0]);
                    std::thread::sleep(std::time::Duration::from_millis(9));
                    continue;
                }
                assert_eq!(m.tap(status, note), a);
                std::thread::sleep(std::time::Duration::from_millis(9));
            }
        }
        assert_eq!(m.tap(0x90, 0x01), A::GuideToggle);
        assert_eq!(m.tap(0x90, 0x00), A::BrowseEnter);
        // Volumes gérés par la carte son du contrôleur : rien ne doit bouger dans l'application.
        for (b, n) in [(0xB0, 0x03), (0xB0, 0x23), (0xB0, 0x04), (0xB0, 0x24), (0x90, 0x02)] {
            assert_eq!(m.send([b, n, 0x40]), [], "{n:02x}");
        }
    }

    #[test]
    fn a_pad_released_after_shift_is_never_stuck() {
        let mut m = Mk2::new();
        let up = |a| [ActionEvent::button(a, false)];
        m.send([0x91, 0x06, 0x7F]);
        assert_eq!(m.send([0x94, 0x06, 0]), up(A::Cue { deck: 0 }));
        m.send([0x96, 0x20, 0x7F]);
        assert_eq!(m.send([0x96, 0x28, 0]), up(A::PadFx { deck: 0, index: 0 }));
        // Plateau touché, Shift pressé, plateau lâché.
        m.send([0x92, 0x08, 0x7F]);
        assert_eq!(m.send([0x95, 0x08, 0]), up(A::ScratchTouch { deck: 1 }));
        let j = m.send([0xB5, 0x0A, 0x02]);
        assert!(matches!(j[..], [ActionEvent { action: A::Search { deck: 1 }, value: Value::Rel(x) }] if x > 0.0));
    }

    #[test]
    fn a_firmware_that_repeats_itself_presses_once() {
        let mut m = Mk2::new();
        let play = A::Play { deck: 0 };
        assert_eq!(m.send([0x91, 0x07, 0x7F]), [ActionEvent::press(play)]);
        assert_eq!(m.send([0x91, 0x07, 0x7F]), []);
        // Le même pad annoncé dans deux modes à la fois.
        assert_eq!(m.send([0x96, 0x01, 0x7F]), [ActionEvent::press(A::Hotcue { deck: 0, index: 1 })]);
        assert_eq!(m.send([0x96, 0x11, 0x7F]), []);
        assert_eq!(m.send([0x96, 0x02, 0x7F]).len(), 1, "un autre pad au même instant compte");
        // Sans filtre, tout passe.
        m.0.prefs.double_ms = 0;
        assert_eq!(m.send([0x91, 0x07, 0x7F]).len(), 1);
        assert_eq!(m.send([0x91, 0x07, 0x7F]).len(), 1);
    }

    #[test]
    fn inpulse_200_mk2_lights_follow_the_application() {
        let mut m = Mk2::new();
        let mut v = AppView::default();
        let first = m.0.leds(&v);
        assert!(first.contains(&[0x90, 0x05, 0x7F]) && first.contains(&[0x91, 0x07, 0]));
        assert_eq!(m.0.leds(&v), Vec::<[u8; 3]>::new(), "rien n'a changé, rien n'est envoyé");
        let wait = || std::thread::sleep(std::time::Duration::from_millis(16));
        wait();
        // Deck 1 à l'arrêt, chargé : PLAY bat le temps. Deck 2 mène, le deck 1 est trop rapide et en retard.
        v.decks[0] = DeckView { loaded: true, tempo_arrow: 1, beat_arrow: 1, ..DeckView::default() };
        v.decks[1] = DeckView { loaded: true, playing: true, leader: true, stems: 0b01001, ..DeckView::default() };
        v.blink = true;
        let l = m.0.leds(&v);
        for on in [[0x91, 0x07], [0x92, 0x07], [0x91, 0x1E], [0x91, 0x23], [0x91, 0x1C], [0x91, 0x21], [0x97, 0x11]] {
            assert!(l.contains(&[on[0], on[1], 0x7F]), "{on:02x?} dans {l:02x?}");
        }
        assert!(l.contains(&[0x90, 0x05, 0x60]) && !l.iter().any(|x| x[1] == 0x1F));
        // Un clignotement trop rapide attend : jamais deux messages en moins de 15 ms vers la même lampe.
        v.blink = false;
        assert_eq!(m.0.leds(&v), Vec::<[u8; 3]>::new());
        wait();
        assert_eq!(m.0.leds(&v), [[0x91, 0x07, 0]]);
        assert!(m.0.dark().contains(&[0x92, 0x07, 0]));
    }

    struct Fixed(f32);
    impl Targets for Fixed {
        fn target(&self, _: A) -> Option<f32> {
            Some(self.0)
        }
    }

    #[test]
    fn fast_moves_always_take_over() {
        let last = |mode, target: f32, moves: &[u8]| {
            let mut m = Mk2::new();
            m.0.prefs.takeover = mode;
            let mut at = target;
            let mut sent = vec![];
            for v in moves {
                for b in [[0xB1, 0x00, *v], [0xB1, 0x20, *v]] {
                    for e in m.0.midi(MidiMsg::parse(&b).unwrap(), &Fixed(at)) {
                        let Value::Abs(x) = e.value else { panic!() };
                        at = x;
                        sent.push(x);
                    }
                }
            }
            sent.last().copied()
        };
        use TakeoverMode::*;
        for mode in [Jump, Cross, Relative] {
            // Trois sauts d'une butée à l'autre, valeur affichée n'importe où au milieu.
            assert_eq!(last(mode, 0.37, &[0, 60, 127]), Some(1.0), "{mode:?}");
            assert_eq!(last(mode, 0.37, &[127, 60, 0]), Some(0.0), "{mode:?}");
        }
        // Croisement : sans passer par la valeur affichée, rien ne bouge ; ni saut, ni blocage ensuite.
        assert_eq!(last(Cross, 0.9, &[0, 20, 40, 60]), None);
        assert_eq!(last(Cross, 0.9, &[0, 126, 10]), Some(last(Jump, 0.0, &[10]).unwrap()));
        // Relatif : la valeur affichée suit le mouvement, sans sauter à la position de la commande.
        let half = last(Relative, 0.8, &[127, 64]).unwrap();
        assert!((half - 0.4).abs() < 0.01, "{half}");
        // Shift pressé en plein mouvement : c'est toujours le même fader.
        let mut m = Mk2::new();
        m.0.prefs.takeover = Cross;
        let mut go = |b: [u8; 3], at| m.0.midi(MidiMsg::parse(&b).unwrap(), &Fixed(at)).len();
        assert_eq!((go([0xB1, 0, 10], 0.2), go([0xB1, 0, 40], 0.2), go([0xB4, 0, 50], 40.0 / 128.0)), (0, 1, 1));
    }
}
