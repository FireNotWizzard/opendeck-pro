//! Commandes envoyées au thread audio. Toutes sont `Copy` : aucune allocation, aucune libération.

use serde::{Deserialize, Serialize};

/// Bus d'effets adressable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "index", rename_all = "camelCase")]
pub enum BusId {
    Deck(u8),
    Master,
    Mic,
    Sampler,
    /// Chaîne appliquée aux seuls stems sélectionnés du deck.
    Stem(u8),
}

pub const NUM_BUSES: usize = 11;
pub const FX_SLOTS: usize = 3;
/// Pads d'effet par deck.
pub const PAD_FX: usize = 8;

impl BusId {
    pub fn index(self) -> Option<usize> {
        match self {
            BusId::Deck(d) if d < 4 => Some(d as usize),
            BusId::Master => Some(4),
            BusId::Mic => Some(5),
            BusId::Sampler => Some(6),
            BusId::Stem(d) if d < 4 => Some(7 + d as usize),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SyncMode {
    #[default]
    Off,
    /// Tempo seul.
    Simple,
    /// Tempo + phase + premier temps de mesure.
    Smart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ColorMode {
    #[default]
    Filter,
    Noise,
    Crush,
    Space,
    DubEcho,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StemFx {
    Off,
    VocalEcho,
    InstrumentalEcho,
    InstrumentalBraker,
    DrumsEcho,
}

/// Ce qu'on écoute quand un morceau est séparé.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum StemListen {
    /// Le morceau tant que rien n'est touché, les stems dès qu'un réglage le demande.
    #[default]
    Auto,
    /// Toujours le morceau d'origine, réglages des stems mis de côté.
    Original,
    /// Toujours la somme des stems, même sans réglage.
    Sum,
}

/// Commandes d'un deck. Les positions sont en secondes, les longueurs musicales en temps.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DeckCmd {
    Play,
    Pause,
    TogglePlay,
    CueDown,
    CueUp,
    SetCuePoint {
        sec: f64,
    },
    Seek {
        sec: f64,
    },
    /// Déplacement relatif, exact même si plusieurs crans d'un contrôleur arrivent dans le même bloc.
    SeekBy {
        sec: f64,
    },
    /// Variation relative du tempo, bornée à ± `range`.
    AdjustTempo {
        delta: f64,
        range: f64,
    },
    /// Tempo relatif : 0 = original, -1..1.
    SetTempo {
        value: f64,
    },
    /// Décalage de vitesse temporaire (pitch bend), tenu tant que non remis à zéro.
    Bend {
        value: f64,
    },
    /// Impulsion de jog en périphérie, exprimée en temps musicaux de décalage de phase.
    Nudge {
        beats: f64,
    },
    ScratchBegin,
    /// Déplacement du disque en secondes de musique.
    ScratchMove {
        sec: f64,
    },
    ScratchEnd,
    SetKeylock {
        on: bool,
    },
    SetKeyShift {
        semitones: f32,
    },
    SetSync {
        mode: SyncMode,
    },
    SetLeader,
    SetQuantize {
        on: bool,
    },
    /// Pas de quantification en temps : 0,0625 (1/16) à 16 (4 mesures).
    SetQuantizeStep {
        beats: f64,
    },
    SetSlip {
        on: bool,
    },
    HotcueSet {
        index: u8,
    },
    HotcueAssign {
        index: u8,
        sec: f64,
        #[serde(default)]
        loop_sec: f64,
    },
    HotcueClear {
        index: u8,
    },
    HotcuePress {
        index: u8,
    },
    HotcueRelease {
        index: u8,
    },
    /// Part d'un hot cue et boucle aussitôt sur `beats` temps.
    CueLoop {
        index: u8,
        beats: f64,
    },
    /// Joue un hot cue transposé (Pitch Play).
    PitchPlay {
        index: u8,
        semitones: f32,
    },
    LoopIn,
    LoopOut,
    LoopToggle,
    LoopExit,
    AutoLoop {
        beats: f64,
    },
    LoopScale {
        factor: f64,
    },
    LoopMove {
        beats: f64,
    },
    LoopSet {
        start_sec: f64,
        end_sec: f64,
        active: bool,
    },
    RollBegin {
        beats: f64,
    },
    RollEnd,
    BeatJump {
        beats: f64,
    },
    SlicerPress {
        index: u8,
    },
    SlicerRelease,
    SetSlicer {
        domain_beats: f64,
        slice_beats: f64,
    },
    /// Le disque freine, ou est relancé en arrière, sur `beats` temps puis s'arrête. Avec Slip, le morceau reprend sa place.
    Spin {
        back: bool,
        beats: f64,
    },
    CensorBegin,
    CensorEnd,
    SetReverse {
        on: bool,
    },
    /// Inerties en secondes pour une course complète 0 → vitesse nominale.
    SetInertia {
        start: f32,
        stop: f32,
    },
    Trim {
        db: f32,
    },
    AutoGain {
        db: f32,
    },
    Eq {
        band: u8,
        gain: f32,
    },
    EqKill {
        band: u8,
        on: bool,
    },
    Color {
        value: f32,
    },
    SetColorMode {
        mode: ColorMode,
    },
    Fader {
        value: f32,
    },
    Cue {
        on: bool,
    },
    Assign {
        side: CrossSide,
    },
    StemGain {
        stem: u8,
        gain: f32,
    },
    StemMute {
        stem: u8,
        on: bool,
    },
    StemSolo {
        stem: u8,
        on: bool,
    },
    StemEq {
        stem: u8,
        band: u8,
        gain: f32,
    },
    SetStemFx {
        fx: StemFx,
    },
    /// Comparaison A/B entre le morceau d'origine et la somme de ses stems.
    SetStemListen {
        mode: StemListen,
    },
    /// Stems envoyés dans la chaîne d'effets `Stem` (bit i = stem i).
    StemFxMask {
        mask: u8,
    },
    FlipRecord {
        on: bool,
    },
    FlipPlay {
        on: bool,
        looped: bool,
    },
    FlipClear,
    /// Prend le contrôle du deck par vinyle timecode.
    SetDvs {
        mode: DvsMode,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DvsMode {
    #[default]
    Internal,
    Relative,
    Absolute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum CrossSide {
    A,
    #[default]
    Thru,
    B,
}

/// Source envoyée sur une paire de sorties physiques.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", content = "index", rename_all = "camelCase")]
pub enum OutSource {
    #[default]
    None,
    Master,
    Booth,
    Phones,
    /// Sortie directe d'un deck (table de mixage externe).
    Deck(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", content = "index", rename_all = "camelCase")]
pub enum InSource {
    #[default]
    None,
    Mic,
    /// Signal timecode du deck donné.
    Dvs(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MixerCmd {
    /// -1 = A, +1 = B.
    Crossfader {
        value: f32,
    },
    /// 0 = fondu doux, 1 = coupe scratch.
    CrossfaderCurve {
        value: f32,
    },
    CrossfaderReverse {
        on: bool,
    },
    MasterGain {
        db: f32,
    },
    BoothGain {
        db: f32,
    },
    PhonesGain {
        db: f32,
    },
    /// 0 = pré-écoute seule, 1 = master seul.
    PhonesMix {
        value: f32,
    },
    SplitCue {
        on: bool,
    },
    LimiterCeiling {
        db: f32,
    },
    Maximizer {
        db: f32,
    },
    MicOn {
        on: bool,
    },
    MicGain {
        db: f32,
    },
    MicEq {
        band: u8,
        db: f32,
    },
    MicReverb {
        value: f32,
    },
    MicGate {
        threshold_db: f32,
    },
    Talkover {
        on: bool,
        depth_db: f32,
    },
    Route {
        pair: u8,
        source: OutSource,
    },
    RouteInput {
        pair: u8,
        source: InSource,
    },
    InternalBpm {
        bpm: f64,
    },
    ResetLoudness,
    Metronome {
        out: MetronomeOut,
    },
    SamplerGain {
        db: f32,
    },
    SamplerCue {
        on: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FxCmd {
    /// Charge un réglage complet dans l'emplacement.
    Load {
        bus: BusId,
        slot: u8,
        setup: crate::fx::FxSetup,
    },
    Enable {
        bus: BusId,
        slot: u8,
        on: bool,
    },
    Wet {
        bus: BusId,
        slot: u8,
        value: f32,
    },
    Param {
        bus: BusId,
        slot: u8,
        index: u8,
        value: f32,
    },
    /// Division rythmique en temps (0,0625 à 16).
    Beats {
        bus: BusId,
        slot: u8,
        value: f32,
    },
    /// Effet joué au pad : actif tant que le pad est tenu, après la chaîne du deck.
    Pad {
        deck: u8,
        index: u8,
        on: bool,
    },
    /// Choisit l'effet d'un pad, le même sur tous les decks.
    PadSetup {
        index: u8,
        setup: crate::fx::FxSetup,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SampleMode {
    #[default]
    OneShot,
    Gate,
    Loop,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SamplerCmd {
    Press {
        slot: u8,
    },
    Release {
        slot: u8,
    },
    Stop {
        slot: u8,
    },
    StopAll,
    Bank {
        index: u8,
    },
    Mode {
        slot: u8,
        mode: SampleMode,
    },
    Sync {
        slot: u8,
        on: bool,
    },
    Gain {
        slot: u8,
        value: f32,
    },
    Pan {
        slot: u8,
        value: f32,
    },
    /// -1 (coupe-haut) à +1 (coupe-bas).
    Filter {
        slot: u8,
        value: f32,
    },
    /// Démarrage aligné sur la division donnée, en temps (0 = immédiat).
    Quantize {
        beats: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PatternCmd {
    Run { on: bool },
    Step { pattern: u8, track: u8, step: u8, velocity: u8 },
    Select { pattern: u8 },
    Clear { pattern: u8 },
    Gain { db: f32 },
    Swing { value: f32 },
    TrackGain { track: u8, value: f32 },
}

/// Où le métronome s'entend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MetronomeOut {
    #[default]
    Off,
    Phones,
    Master,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ArpMode {
    #[default]
    Off,
    Up,
    Down,
    UpDown,
    Random,
}

/// Synthétiseur Jam. Les notes sont des numéros MIDI.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum JamCmd {
    NoteOn { note: u8, velocity: u8 },
    NoteOff { note: u8 },
    AllOff,
    Patch { index: u8 },
    Arp { mode: ArpMode, beats: f32 },
    Gain { db: f32 },
    Cutoff { value: f32 },
    Release { value: f32 },
    Echo { value: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "target", rename_all = "camelCase")]
pub enum EngineCmd {
    Deck { deck: u8, cmd: DeckCmd },
    Mixer { cmd: MixerCmd },
    Fx { cmd: FxCmd },
    Sampler { cmd: SamplerCmd },
    Pattern { cmd: PatternCmd },
    Jam { cmd: JamCmd },
}

impl EngineCmd {
    pub fn deck(deck: usize, cmd: DeckCmd) -> Self {
        Self::Deck { deck: deck as u8, cmd }
    }
}

impl From<MixerCmd> for EngineCmd {
    fn from(cmd: MixerCmd) -> Self {
        Self::Mixer { cmd }
    }
}
impl From<FxCmd> for EngineCmd {
    fn from(cmd: FxCmd) -> Self {
        Self::Fx { cmd }
    }
}
impl From<SamplerCmd> for EngineCmd {
    fn from(cmd: SamplerCmd) -> Self {
        Self::Sampler { cmd }
    }
}
impl From<JamCmd> for EngineCmd {
    fn from(cmd: JamCmd) -> Self {
        Self::Jam { cmd }
    }
}
impl From<PatternCmd> for EngineCmd {
    fn from(cmd: PatternCmd) -> Self {
        Self::Pattern { cmd }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape_is_stable() {
        let c: EngineCmd =
            serde_json::from_str(r#"{"target":"deck","deck":1,"cmd":{"t":"autoLoop","beats":4.0}}"#).unwrap();
        assert_eq!(c, EngineCmd::deck(1, DeckCmd::AutoLoop { beats: 4.0 }));
        let c: EngineCmd = serde_json::from_str(
            r#"{"target":"fx","cmd":{"t":"wet","bus":{"kind":"deck","index":0},"slot":1,"value":0.5}}"#,
        )
        .unwrap();
        assert_eq!(c, FxCmd::Wet { bus: BusId::Deck(0), slot: 1, value: 0.5 }.into());
        assert!(serde_json::from_str::<EngineCmd>(r#"{"target":"deck","deck":1,"cmd":{"t":"nope"}}"#).is_err());
    }
}
