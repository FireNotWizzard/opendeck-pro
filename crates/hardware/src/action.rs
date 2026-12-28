//! Vocabulaire commun à tous les contrôleurs : ce qu'un geste demande à l'application.

use serde::{Deserialize, Serialize};

/// Fonction déclenchable. `deck` vaut 0 à 3.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Action {
    Play {
        deck: u8,
    },
    Cue {
        deck: u8,
    },
    Sync {
        deck: u8,
    },
    Leader {
        deck: u8,
    },
    Keylock {
        deck: u8,
    },
    Quantize {
        deck: u8,
    },
    Slip {
        deck: u8,
    },
    Reverse {
        deck: u8,
    },
    Censor {
        deck: u8,
    },
    /// Retour au tout début du morceau.
    ToStart {
        deck: u8,
    },
    BeatJump {
        deck: u8,
        beats: f64,
    },
    BendUp {
        deck: u8,
    },
    BendDown {
        deck: u8,
    },
    /// Absolu : 0..1 sur la plage de pitch. Relatif : fraction de la plage.
    Tempo {
        deck: u8,
    },
    TempoReset {
        deck: u8,
    },
    /// Relatif, en tours de plateau.
    Jog {
        deck: u8,
    },
    ScratchTouch {
        deck: u8,
    },
    /// Relatif, en tours de plateau, en mode vinyle.
    Scratch {
        deck: u8,
    },
    ScratchMode {
        deck: u8,
    },
    Hotcue {
        deck: u8,
        index: u8,
    },
    HotcueClear {
        deck: u8,
        index: u8,
    },
    LoopAuto {
        deck: u8,
        beats: f64,
    },
    LoopIn {
        deck: u8,
    },
    LoopOut {
        deck: u8,
    },
    LoopToggle {
        deck: u8,
    },
    LoopHalve {
        deck: u8,
    },
    LoopDouble {
        deck: u8,
    },
    Roll {
        deck: u8,
        beats: f64,
    },
    Slicer {
        deck: u8,
        index: u8,
    },
    Trim {
        deck: u8,
    },
    Fader {
        deck: u8,
    },
    /// 0 = grave, 1 = médium, 2 = aigu.
    Eq {
        deck: u8,
        band: u8,
    },
    EqKill {
        deck: u8,
        band: u8,
    },
    Filter {
        deck: u8,
    },
    Pfl {
        deck: u8,
    },
    FxToggle {
        deck: u8,
        slot: u8,
    },
    FxWet {
        deck: u8,
        slot: u8,
    },
    StemMute {
        deck: u8,
        stem: u8,
    },
    StemGain {
        deck: u8,
        stem: u8,
    },
    Load {
        deck: u8,
    },
    Eject {
        deck: u8,
    },
    Crossfader,
    CrossfaderReverse,
    MasterGain,
    BoothGain,
    PhonesGain,
    PhonesMix,
    SplitCue,
    Talkover,
    Mic,
    Sampler {
        slot: u8,
    },
    Pattern,
    Record,
    Automix,
    /// Déplacement dans la liste, en lignes (relatif) ou une ligne par appui.
    BrowseY,
    /// Changement de panneau (dossiers, liste).
    BrowseX,
    BrowseUp,
    BrowseDown,
    BrowseEnter,
}

/// Valeur produite par un contrôle, déjà mise à l'échelle.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Value {
    Press,
    Release,
    /// 0..1
    Abs(f32),
    /// Unités de l'action (tours, lignes, fraction de plage).
    Rel(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionEvent {
    #[serde(flatten)]
    pub action: Action,
    pub value: Value,
}

impl ActionEvent {
    pub fn new(action: Action, value: Value) -> Self {
        Self { action, value }
    }
    pub fn press(action: Action) -> Self {
        Self::new(action, Value::Press)
    }
    pub fn button(action: Action, down: bool) -> Self {
        Self::new(action, if down { Value::Press } else { Value::Release })
    }
}

/// Ce que les contrôleurs doivent savoir de l'application : voyants et reprise en douceur.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeckView {
    pub loaded: bool,
    pub playing: bool,
    /// Morceau chargé à l'arrêt : le voyant PLAY invite à lancer.
    pub at_cue: bool,
    pub ending: bool,
    pub sync: bool,
    pub keylock: bool,
    pub hotcues: u8,
    pub loop_active: bool,
    pub quantize: bool,
    pub slip: bool,
    pub fx: u8,
    /// Bit 0 = grave, 1 = médium, 2 = aigu.
    pub kills: u8,
    pub pfl: bool,
    pub fader: f32,
    pub trim: f32,
    pub eq: [f32; 3],
    pub filter: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AppView {
    pub decks: [DeckView; 4],
    pub crossfader: f32,
    pub master: f32,
    pub recording: bool,
    /// Pulsation à 2 Hz calée sur le tempo maître, pour les clignotements.
    pub blink: bool,
}

impl AppView {
    /// Position actuelle (0..1) du paramètre visé par une action absolue.
    pub fn current(&self, a: Action) -> Option<f32> {
        let d = |i: u8| self.decks.get(i as usize);
        Some(match a {
            Action::Crossfader => self.crossfader,
            Action::MasterGain => self.master,
            Action::Fader { deck } => d(deck)?.fader,
            Action::Trim { deck } => d(deck)?.trim,
            Action::Filter { deck } => d(deck)?.filter,
            Action::Eq { deck, band } => *d(deck)?.eq.get(band as usize)?,
            _ => return None,
        })
    }
}
