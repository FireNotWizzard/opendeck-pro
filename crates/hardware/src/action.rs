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
    Brake {
        deck: u8,
    },
    Backspin {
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
    /// Relatif, en tours de plateau : recherche rapide dans le morceau.
    Search {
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
    /// Effet qui dure tant que le pad est tenu.
    PadFx {
        deck: u8,
        index: u8,
    },
    /// Mode choisi pour les pads du contrôleur (0 hot cues, 1 stems, 2 effets, 3 sampler) : l'écran suit.
    PadMode {
        deck: u8,
        mode: u8,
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
    /// Morceaux qui vont avec ce qui joue.
    Suggest,
    /// Met le morceau choisi de côté pour plus tard.
    Prepare,
    /// Guide de calage au tempo, à l'écran et sur les flèches du contrôleur.
    GuideToggle,

    // Voyants seuls : ces fonctions ne se déclenchent pas.
    /// Flèche de tempo : `up` = ralentir, sinon accélérer.
    TempoArrow {
        deck: u8,
        up: bool,
    },
    /// Flèche de calage : `left` = en retard, pousser le plateau vers l'avant, sinon le retenir.
    BeatArrow {
        deck: u8,
        left: bool,
    },
    /// Fader de tempo au neutre.
    TempoZero {
        deck: u8,
    },
    /// Allumé tant que l'application tourne.
    Power,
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

/// Position actuelle (0..1) des réglages continus, lue à l'instant du geste et jamais depuis une copie en retard.
pub trait Targets: Send + Sync {
    fn target(&self, a: Action) -> Option<f32>;
}

/// Aucun réglage connu : tout geste s'applique tel quel.
impl Targets for () {
    fn target(&self, _: Action) -> Option<f32> {
        None
    }
}

/// Ce que les contrôleurs doivent savoir de l'application pour leurs voyants.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeckView {
    pub loaded: bool,
    pub playing: bool,
    /// Morceau chargé à l'arrêt, posé sur le point CUE.
    pub at_cue: bool,
    /// Fin du morceau : 0 = loin, 1 = moins de 30 s, 2 = moins de 15 s.
    pub ending: u8,
    pub sync: bool,
    pub leader: bool,
    pub keylock: bool,
    pub hotcues: u8,
    pub loop_active: bool,
    pub quantize: bool,
    pub slip: bool,
    pub fx: u8,
    /// Pad d'effet tenu, un bit par pad.
    pub pad_fx: u8,
    /// Bit 0 = grave, 1 = médium, 2 = aigu.
    pub kills: u8,
    pub pfl: bool,
    /// Stems audibles ; zéro quand le morceau n'est pas séparé.
    pub stems: u8,
    /// Flèches du guide : 1 = ralentir, -1 = accélérer, 0 = éteintes.
    pub tempo_arrow: i8,
    /// 1 = en retard (flèche gauche), -1 = en avance (flèche droite), 0 = éteintes.
    pub beat_arrow: i8,
    pub tempo_zero: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AppView {
    pub decks: [DeckView; 4],
    pub recording: bool,
    pub automix: bool,
    pub guide: bool,
    /// Emplacements du sampler en lecture.
    pub sampler: u16,
    /// Première moitié de chaque temps du deck maître.
    pub blink: bool,
    /// Alertes de fin de morceau : une et quatre pulsations par seconde.
    pub slow: bool,
    pub fast: bool,
}
