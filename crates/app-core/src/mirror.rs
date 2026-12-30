//! Copie de l'état que le moteur ne republie pas : effets, sampler, motifs, options du mixeur.

use opendeck_engine::commands::{
    ArpMode, BusId, DeckCmd, EngineCmd, FX_SLOTS, FxCmd, JamCmd, MixerCmd, NUM_BUSES, PAD_FX, PatternCmd, SampleMode,
    SamplerCmd,
};
use opendeck_engine::fx::{FxKind, FxSetup, pad_setups};
use opendeck_engine::jam::PATCHES;
use opendeck_engine::pattern::{PATTERNS, PatternData, STEPS, TRACKS, factory_patterns};
use opendeck_engine::{NUM_SAMPLER_BANKS, NUM_SAMPLER_SLOTS};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FxSlot {
    pub setup: FxSetup,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SlotPrefs {
    pub mode: SampleMode,
    pub sync: bool,
    pub gain: f32,
    pub pan: f32,
    pub filter: f32,
}

impl Default for SlotPrefs {
    fn default() -> Self {
        Self { mode: SampleMode::OneShot, sync: true, gain: 1.0, pan: 0.0, filter: 0.0 }
    }
}

/// Réglages du synthétiseur Jam.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JamPrefs {
    pub patch: u8,
    pub arp: ArpMode,
    pub beats: f32,
    pub db: f32,
    pub cutoff: f32,
    pub release: f32,
    pub echo: f32,
}

impl Default for JamPrefs {
    fn default() -> Self {
        Self { patch: 3, arp: ArpMode::Off, beats: 0.25, db: -6.0, cutoff: 0.5, release: 0.4, echo: 0.25 }
    }
}

impl JamPrefs {
    fn commands(&self) -> [JamCmd; 6] {
        [
            JamCmd::Patch { index: self.patch },
            JamCmd::Arp { mode: self.arp, beats: self.beats },
            JamCmd::Gain { db: self.db },
            JamCmd::Cutoff { value: self.cutoff },
            JamCmd::Release { value: self.release },
            JamCmd::Echo { value: self.echo },
        ]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Mirror {
    pub fx: [[FxSlot; FX_SLOTS]; NUM_BUSES],
    /// Effet de chaque pad, le même sur tous les decks.
    pub pad_fx: [FxSetup; PAD_FX],
    /// Par banque puis par emplacement.
    pub slots: Vec<Vec<SlotPrefs>>,
    pub bank: u8,
    pub quantize: f32,
    pub sampler_db: f32,
    pub sampler_cue: bool,
    /// `[motif][piste][pas]`
    pub patterns: Vec<Vec<Vec<u8>>>,
    pub pattern: u8,
    pub track_gains: [f32; TRACKS],
    pub pattern_db: f32,
    pub swing: f32,
    pub crossfader_reverse: bool,
    pub internal_bpm: f64,
    pub jam: JamPrefs,
    /// Stems envoyés dans la chaîne d'effets dédiée de chaque deck (bit = stem).
    pub stem_fx_mask: [u8; 4],
}

fn to_vec(p: &PatternData) -> Vec<Vec<Vec<u8>>> {
    p.iter().map(|t| t.iter().map(|s| s.to_vec()).collect()).collect()
}

impl Default for Mirror {
    fn default() -> Self {
        Self {
            fx: Default::default(),
            pad_fx: pad_setups(),
            slots: vec![vec![SlotPrefs::default(); NUM_SAMPLER_SLOTS]; NUM_SAMPLER_BANKS],
            bank: 0,
            quantize: 0.0,
            sampler_db: 0.0,
            sampler_cue: false,
            patterns: to_vec(&factory_patterns()),
            pattern: 0,
            track_gains: [1.0; TRACKS],
            pattern_db: -6.0,
            swing: 0.0,
            crossfader_reverse: false,
            internal_bpm: 120.0,
            jam: JamPrefs::default(),
            stem_fx_mask: [1; 4],
        }
    }
}

impl Mirror {
    /// Rétablit les dimensions attendues après lecture d'un document modifié à la main.
    pub fn sanitized(mut self) -> Self {
        self.slots.resize_with(NUM_SAMPLER_BANKS, Vec::new);
        self.slots.iter_mut().for_each(|b| b.resize(NUM_SAMPLER_SLOTS, SlotPrefs::default()));
        self.patterns.resize_with(PATTERNS, Vec::new);
        for p in &mut self.patterns {
            p.resize_with(TRACKS, Vec::new);
            p.iter_mut().for_each(|t| t.resize(STEPS, 0));
        }
        self.bank = self.bank.min(NUM_SAMPLER_BANKS as u8 - 1);
        self.pattern = self.pattern.min(PATTERNS as u8 - 1);
        self
    }

    /// Note une commande. Vrai si l'interface doit être prévenue.
    pub fn observe(&mut self, c: &EngineCmd) -> bool {
        let slot = |b: BusId, s: u8| b.index().filter(|_| (s as usize) < FX_SLOTS).map(|i| (i, s as usize));
        match *c {
            EngineCmd::Fx { cmd } => {
                let (bus, s) = match cmd {
                    FxCmd::Load { bus, slot, .. }
                    | FxCmd::Enable { bus, slot, .. }
                    | FxCmd::Wet { bus, slot, .. }
                    | FxCmd::Param { bus, slot, .. }
                    | FxCmd::Beats { bus, slot, .. } => (bus, slot),
                    FxCmd::PadSetup { index, setup } => {
                        let pad = self.pad_fx.get_mut(index as usize);
                        return pad.map(|p| *p = setup).is_some();
                    }
                    FxCmd::Pad { .. } => return false,
                };
                let Some((b, s)) = slot(bus, s) else { return false };
                let f = &mut self.fx[b][s];
                match cmd {
                    FxCmd::Load { setup, .. } => {
                        f.setup = setup;
                        if setup.kind == FxKind::None {
                            f.on = false;
                        }
                    }
                    FxCmd::Enable { on, .. } => f.on = on,
                    FxCmd::Wet { value, .. } => f.setup.wet = value,
                    FxCmd::Param { index, value, .. } => {
                        if let Some(p) = f.setup.params.get_mut(index as usize) {
                            *p = value;
                        }
                    }
                    FxCmd::Beats { value, .. } => f.setup.beats = value,
                    FxCmd::Pad { .. } | FxCmd::PadSetup { .. } => {}
                }
                true
            }
            EngineCmd::Sampler { cmd } => {
                let bank = self.bank as usize;
                let mut at = |s: u8, f: &dyn Fn(&mut SlotPrefs)| {
                    self.slots.get_mut(bank).and_then(|b| b.get_mut(s as usize)).map(f).is_some()
                };
                match cmd {
                    SamplerCmd::Bank { index } if (index as usize) < NUM_SAMPLER_BANKS => self.bank = index,
                    SamplerCmd::Mode { slot, mode } => return at(slot, &|p| p.mode = mode),
                    SamplerCmd::Sync { slot, on } => return at(slot, &|p| p.sync = on),
                    SamplerCmd::Gain { slot, value } => return at(slot, &|p| p.gain = value),
                    SamplerCmd::Pan { slot, value } => return at(slot, &|p| p.pan = value),
                    SamplerCmd::Filter { slot, value } => return at(slot, &|p| p.filter = value),
                    SamplerCmd::Quantize { beats } => self.quantize = beats,
                    _ => return false,
                }
                true
            }
            EngineCmd::Pattern { cmd } => {
                match cmd {
                    PatternCmd::Step { pattern, track, step, velocity } => {
                        let cell = self
                            .patterns
                            .get_mut(pattern as usize)
                            .and_then(|p| p.get_mut(track as usize))
                            .and_then(|t| t.get_mut(step as usize));
                        match cell {
                            Some(c) => *c = velocity.min(127),
                            None => return false,
                        }
                    }
                    PatternCmd::Select { pattern } if (pattern as usize) < PATTERNS => self.pattern = pattern,
                    PatternCmd::Clear { pattern } => {
                        if let Some(p) = self.patterns.get_mut(pattern as usize) {
                            p.iter_mut().for_each(|t| t.fill(0));
                        }
                    }
                    PatternCmd::Gain { db } => self.pattern_db = db,
                    PatternCmd::Swing { value } => self.swing = value,
                    PatternCmd::TrackGain { track, value } => {
                        if let Some(g) = self.track_gains.get_mut(track as usize) {
                            *g = value;
                        }
                    }
                    _ => return false,
                }
                true
            }
            EngineCmd::Jam { cmd } => {
                let j = &mut self.jam;
                match cmd {
                    JamCmd::Patch { index } => j.patch = index.min(PATCHES.len() as u8 - 1),
                    JamCmd::Arp { mode, beats } => (j.arp, j.beats) = (mode, beats),
                    JamCmd::Gain { db } => j.db = db,
                    JamCmd::Cutoff { value } => j.cutoff = value,
                    JamCmd::Release { value } => j.release = value,
                    JamCmd::Echo { value } => j.echo = value,
                    _ => return false,
                }
                true
            }
            EngineCmd::Mixer { cmd } => {
                match cmd {
                    MixerCmd::CrossfaderReverse { on } => self.crossfader_reverse = on,
                    MixerCmd::SamplerGain { db } => self.sampler_db = db,
                    MixerCmd::SamplerCue { on } => self.sampler_cue = on,
                    MixerCmd::InternalBpm { bpm } => self.internal_bpm = bpm,
                    _ => return false,
                }
                true
            }
            EngineCmd::Deck { deck, cmd: DeckCmd::StemFxMask { mask } } if (deck as usize) < 4 => {
                self.stem_fx_mask[deck as usize] = mask & 0b11111;
                true
            }
            EngineCmd::Deck { .. } => false,
        }
    }

    /// Commandes qui remettent le moteur dans cet état.
    pub fn commands(&self) -> Vec<EngineCmd> {
        let mut out: Vec<EngineCmd> = vec![
            SamplerCmd::Quantize { beats: self.quantize }.into(),
            MixerCmd::SamplerGain { db: self.sampler_db }.into(),
            MixerCmd::InternalBpm { bpm: self.internal_bpm }.into(),
            PatternCmd::Gain { db: self.pattern_db }.into(),
            PatternCmd::Swing { value: self.swing }.into(),
        ];
        out.extend(
            self.stem_fx_mask.iter().enumerate().map(|(d, m)| EngineCmd::deck(d, DeckCmd::StemFxMask { mask: *m })),
        );
        out.extend(self.jam.commands().map(EngineCmd::from));
        out.extend(
            self.pad_fx.iter().enumerate().map(|(i, s)| EngineCmd::from(FxCmd::PadSetup { index: i as u8, setup: *s })),
        );
        for (b, bank) in self.slots.iter().enumerate() {
            out.push(SamplerCmd::Bank { index: b as u8 }.into());
            for (s, p) in bank.iter().enumerate().filter(|(_, p)| **p != SlotPrefs::default()) {
                let slot = s as u8;
                out.push(SamplerCmd::Mode { slot, mode: p.mode }.into());
                out.push(SamplerCmd::Sync { slot, on: p.sync }.into());
                out.push(SamplerCmd::Gain { slot, value: p.gain }.into());
                out.push(SamplerCmd::Pan { slot, value: p.pan }.into());
                out.push(SamplerCmd::Filter { slot, value: p.filter }.into());
            }
        }
        out.push(SamplerCmd::Bank { index: self.bank }.into());
        let factory = to_vec(&factory_patterns());
        for (p, pat) in self.patterns.iter().enumerate() {
            for (t, tr) in pat.iter().enumerate() {
                for (s, v) in tr.iter().enumerate().filter(|(s, v)| factory[p][t][*s] != **v) {
                    let (pattern, track, step) = (p as u8, t as u8, s as u8);
                    out.push(PatternCmd::Step { pattern, track, step, velocity: *v }.into());
                }
            }
        }
        out.push(PatternCmd::Select { pattern: self.pattern }.into());
        out.extend(
            self.track_gains
                .iter()
                .enumerate()
                .map(|(t, g)| EngineCmd::from(PatternCmd::TrackGain { track: t as u8, value: *g })),
        );
        out
    }
}
