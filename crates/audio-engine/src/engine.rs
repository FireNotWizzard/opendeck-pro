//! Graphe audio complet, appelé depuis le rappel de la carte son.

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

use rtrb::{Consumer, Producer};

use crate::commands::{BusId, CrossSide, EngineCmd, FxCmd, InSource, MixerCmd, OutSource, StemFx, StemListen};
use crate::commands::{DeckCmd, DvsMode, MetronomeOut, PAD_FX, SyncMode};
use crate::deck::{Deck, FlipSeq, LoadedTrack, RtEvent, SyncRef};
use crate::direct::{Direct, DirectReader, Param, now_ns};
use crate::dsp::eq::{Biquad, BiquadCoef};
use crate::dsp::limiter::Limiter;
use crate::dsp::loudness::Loudness;
use crate::dsp::reverb::Reverb;
use crate::dsp::{Smoothed, db_to_lin, sane};
use crate::dvs::{CARRIER_HZ, TimecodeDecoder};
use crate::fx::{FxChain, FxCtx, FxSetup, PadUnit, pad_setups};
use crate::grid::BeatGrid;
use crate::jam::{Jam, Metronome};
use crate::pattern::PatternPlayer;
use crate::sampler::{ClockRef, Sample, Sampler};
use crate::shared::Shared;
use crate::stemset::StemSet;
use crate::{Frame, MAX_BLOCK, NUM_DECKS};

pub const MAX_PAIRS: usize = 8;
/// Entrées : jusqu'à deux paires stéréo (Line/Phono A et B d'un contrôleur).
pub type InFrame = [f32; 4];

/// Message vers le thread audio. Les variantes possédant de la mémoire sont renvoyées
/// par la file de récupération avec l'ancienne valeur, jamais libérées ici.
pub enum Msg {
    Cmd(EngineCmd),
    Load {
        deck: u8,
        track: Option<Box<LoadedTrack>>,
    },
    Grid {
        deck: u8,
        load_id: u64,
        grid: Option<Arc<BeatGrid>>,
    },
    Stems {
        deck: u8,
        load_id: u64,
        stems: Option<Arc<StemSet>>,
    },
    Sample {
        bank: u8,
        slot: u8,
        sample: Option<Arc<Sample>>,
    },
    Flip {
        deck: u8,
        seq: Box<FlipSeq>,
    },
    /// Flux ajouté au master (aperçu de la timeline, lecteur externe).
    MasterStream(Option<Box<Consumer<Frame>>>),
    /// Pré-écoute de la bibliothèque, au casque seulement.
    PreviewStream(Option<Box<Consumer<Frame>>>),
    Recorder(Option<Box<Producer<Frame>>>),
    /// Second flux d'enregistrement (diffusion en direct).
    Broadcast(Option<Box<Producer<Frame>>>),
    /// Casque envoyé à une seconde carte son (mode agrégé).
    PhonesLink(Option<Box<Producer<Frame>>>),
    Input(Option<Box<Consumer<InFrame>>>),
    /// File des gestes des contrôleurs.
    Hardware(Option<Box<Consumer<EngineCmd>>>),
    DvsCalibrate {
        deck: u8,
    },
    DvsCarrier {
        deck: u8,
        hz: f64,
    },
}

struct MicChain {
    on: Smoothed,
    gain: Smoothed,
    gate_db: f32,
    gate: f32,
    env: f32,
    eq: [Biquad; 3],
    hp: Biquad,
    verb: Reverb,
    verb_amt: Smoothed,
    peak: f32,
}

struct Mixer {
    x: Smoothed,
    curve: f32,
    reverse: bool,
    master: Smoothed,
    booth: Smoothed,
    phones: Smoothed,
    phones_mix: Smoothed,
    split: Smoothed,
    master_db: f32,
    booth_db: f32,
    phones_db: f32,
    talkover: bool,
    talk_depth: f32,
    duck: f32,
    sampler_gain: Smoothed,
    sampler_cue: Smoothed,
}

pub struct Engine {
    sr: f64,
    shared: Arc<Shared>,
    rx: Consumer<Msg>,
    garbage: Producer<Msg>,
    events: Producer<RtEvent>,
    hardware: Option<Box<Consumer<EngineCmd>>>,
    direct: DirectReader,

    decks: Vec<Deck>,
    leader: Option<usize>,
    clock: ClockRef,
    internal_bpm: f64,
    /// Longueur du sous-bloc précédent : l'horloge libre avance de ce qui vient d'être joué.
    last_block: usize,

    sampler: Sampler,
    pattern: PatternPlayer,
    jam: Jam,
    metronome: Metronome,
    metronome_out: MetronomeOut,
    deck_fx: Vec<FxChain>,
    pad_fx: Vec<PadUnit>,
    pad_setups: [FxSetup; PAD_FX],
    master_fx: FxChain,
    mic_fx: FxChain,
    sampler_fx: FxChain,

    mixer: Mixer,
    mic: MicChain,
    limiter: Limiter,
    loud: Loudness,
    cue_delay: Box<[Frame]>,
    cue_pos: usize,

    dvs: [TimecodeDecoder; NUM_DECKS],
    routes: [OutSource; MAX_PAIRS],
    in_routes: [InSource; 2],
    input: Option<Box<Consumer<InFrame>>>,
    master_stream: Option<Box<Consumer<Frame>>>,
    preview_stream: Option<Box<Consumer<Frame>>>,
    recorder: Option<Box<Producer<Frame>>>,
    broadcast: Option<Box<Producer<Frame>>>,
    phones_link: Option<Box<Producer<Frame>>>,
    /// Repositionnements de time-stretch encore permis dans ce rappel.
    seek_budget: u32,

    deck_buf: [[Frame; MAX_BLOCK]; NUM_DECKS],
    peaks: [f32; 2],
    phones_peak: f32,
    rms: f32,
    load_avg: f32,
    load_peak: f32,
    limit_db: f32,
}

/// Un deck peut mener s'il joue et que sa grille est connue.
fn usable(d: &Deck) -> bool {
    d.is_playing() && d.beat().is_some()
}

/// Capacités des files : largement au-dessus du débit d'un contrôleur à 1 kHz.
pub const CMD_CAPACITY: usize = 8_192;

impl Engine {
    pub fn build(
        sample_rate: u32,
        shared: Arc<Shared>,
        direct: Arc<Direct>,
        rx: Consumer<Msg>,
        garbage: Producer<Msg>,
        events: Producer<RtEvent>,
    ) -> Self {
        let sr = sample_rate as f32;
        let s = |v: f32| Smoothed::new(v, (sr * 0.008) as u32);
        let limiter = Limiter::new(sr, -0.3);
        let lat = limiter.latency();
        let mut routes = [OutSource::None; MAX_PAIRS];
        routes[0] = OutSource::Master;
        routes[1] = OutSource::Phones;
        Self {
            sr: sample_rate as f64,
            shared,
            rx,
            garbage,
            events,
            hardware: None,
            direct: DirectReader::new(direct),
            decks: (0..NUM_DECKS).map(|i| Deck::new(i as u8, sample_rate)).collect(),
            leader: None,
            clock: ClockRef { beat: 0.0, bpm: 120.0, beats_per_sample: 2.0 / sample_rate as f64 },
            internal_bpm: 120.0,
            last_block: 0,
            sampler: Sampler::new(sr),
            pattern: PatternPlayer::new(sr),
            jam: Jam::new(sr),
            metronome: Metronome::new(sr),
            metronome_out: MetronomeOut::Off,
            deck_fx: (0..NUM_DECKS).map(|_| FxChain::new(sr)).collect(),
            pad_fx: (0..NUM_DECKS).map(|_| PadUnit::new(sr)).collect(),
            pad_setups: pad_setups(),
            master_fx: FxChain::new(sr),
            mic_fx: FxChain::new(sr),
            sampler_fx: FxChain::new(sr),
            mixer: Mixer {
                x: s(0.0),
                curve: 0.3,
                reverse: false,
                master: s(1.0),
                booth: s(1.0),
                phones: s(1.0),
                phones_mix: s(0.0),
                split: s(0.0),
                master_db: 0.0,
                booth_db: 0.0,
                phones_db: 0.0,
                talkover: false,
                talk_depth: -14.0,
                duck: 1.0,
                sampler_gain: s(1.0),
                sampler_cue: s(0.0),
            },
            mic: MicChain {
                on: s(0.0),
                gain: s(1.0),
                gate_db: -50.0,
                gate: 0.0,
                env: 0.0,
                eq: [Biquad::new(BiquadCoef::IDENTITY); 3],
                hp: Biquad::new(BiquadCoef::highpass(80.0, 0.707, sr as f64)),
                verb: Reverb::new(sr, 1.0),
                verb_amt: s(0.0),
                peak: 0.0,
            },
            limiter,
            loud: Loudness::new(sr),
            cue_delay: vec![[0.0; 2]; lat].into_boxed_slice(),
            cue_pos: 0,
            dvs: std::array::from_fn(|_| TimecodeDecoder::new(sample_rate as f64, CARRIER_HZ)),
            routes,
            in_routes: [InSource::None; 2],
            input: None,
            master_stream: None,
            preview_stream: None,
            recorder: None,
            broadcast: None,
            phones_link: None,
            seek_budget: 1,
            deck_buf: [[[0.0; 2]; MAX_BLOCK]; NUM_DECKS],
            peaks: [0.0; 2],
            phones_peak: 0.0,
            rms: 0.0,
            load_avg: 0.0,
            load_peak: 0.0,
            limit_db: 0.0,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sr as u32
    }

    /// Remplit un tampon entrelacé de `channels` canaux.
    pub fn process(&mut self, out: &mut [f32], channels: usize) {
        let t0 = Instant::now();
        let _ftz = crate::dsp::FlushDenormals::new();
        let channels = channels.max(1);
        let frames = out.len() / channels;
        let mut done = 0;
        self.seek_budget = 1;
        while done < frames {
            let n = (frames - done).min(MAX_BLOCK);
            self.drain_messages();
            self.drain_hardware();
            self.block(&mut out[done * channels..(done + n) * channels], channels, n);
            done += n;
        }
        self.publish(frames, t0);
    }

    fn recycle(&mut self, m: Msg) {
        if let Err(rtrb::PushError::Full(m)) = self.garbage.push(m) {
            // File pleine : fuir quelques octets vaut mieux que libérer dans le thread audio.
            std::mem::forget(m);
        }
    }

    fn drain_messages(&mut self) {
        for _ in 0..512 {
            let Ok(m) = self.rx.pop() else { break };
            match m {
                Msg::Cmd(c) => self.command(c),
                Msg::Load { deck, track } => {
                    let Some(d) = self.decks.get_mut(deck as usize) else {
                        self.recycle(Msg::Load { deck, track });
                        continue;
                    };
                    let old = d.load(track);
                    self.direct.settle(Param::Trim(deck), 0.0);
                    for s in 0..crate::NUM_STEMS as u8 {
                        self.direct.settle(Param::StemGain(deck, s), 1.0);
                    }
                    if old.is_some() {
                        self.recycle(Msg::Load { deck, track: old });
                    }
                }
                Msg::Grid { deck, load_id, grid } => {
                    let old = match self.decks.get_mut(deck as usize).filter(|d| d.load_id() == load_id) {
                        Some(d) => d.set_grid(grid),
                        None => grid,
                    };
                    self.recycle(Msg::Grid { deck, load_id, grid: old });
                }
                Msg::Stems { deck, load_id, stems } => {
                    let old = match self.decks.get_mut(deck as usize).filter(|d| d.load_id() == load_id) {
                        Some(d) => d.set_stems(stems),
                        None => stems,
                    };
                    self.recycle(Msg::Stems { deck, load_id, stems: old });
                }
                Msg::Sample { bank, slot, sample } => {
                    let old = self.sampler.set_sample(bank as usize, slot as usize, sample);
                    self.recycle(Msg::Sample { bank, slot, sample: old });
                }
                Msg::Flip { deck, seq } => {
                    if let Some(d) = self.decks.get_mut(deck as usize) {
                        d.set_flip(&seq);
                    }
                    self.recycle(Msg::Flip { deck, seq });
                }
                Msg::MasterStream(s) => {
                    let old = std::mem::replace(&mut self.master_stream, s);
                    self.recycle(Msg::MasterStream(old));
                }
                Msg::PreviewStream(s) => {
                    let old = std::mem::replace(&mut self.preview_stream, s);
                    self.recycle(Msg::PreviewStream(old));
                }
                Msg::Recorder(s) => {
                    let old = std::mem::replace(&mut self.recorder, s);
                    self.recycle(Msg::Recorder(old));
                }
                Msg::Broadcast(s) => {
                    let old = std::mem::replace(&mut self.broadcast, s);
                    self.recycle(Msg::Broadcast(old));
                }
                Msg::PhonesLink(s) => {
                    let old = std::mem::replace(&mut self.phones_link, s);
                    self.recycle(Msg::PhonesLink(old));
                }
                Msg::Input(s) => {
                    let old = std::mem::replace(&mut self.input, s);
                    self.recycle(Msg::Input(old));
                }
                Msg::Hardware(s) => {
                    let old = std::mem::replace(&mut self.hardware, s);
                    self.recycle(Msg::Hardware(old));
                }
                Msg::DvsCalibrate { deck } => {
                    if let Some(d) = self.dvs.get_mut(deck as usize) {
                        d.calibrate();
                    }
                }
                Msg::DvsCarrier { deck, hz } => {
                    if let Some(d) = self.dvs.get_mut(deck as usize) {
                        d.set_carrier(hz);
                    }
                }
            }
        }
    }

    /// Gestes des contrôleurs, puis position de leurs faders et potentiomètres.
    fn drain_hardware(&mut self) {
        if let Some(mut q) = self.hardware.take() {
            let n = q.slots();
            self.shared.hw_queue_peak.fetch_max(n as u32, Relaxed);
            for _ in 0..n {
                let Ok(c) = q.pop() else { break };
                self.command(c);
            }
            self.hardware = Some(q);
        }
        let mut from = 0;
        while let Some((i, p, v)) = self.direct.next(from) {
            self.command(p.command(v));
            from = i + 1;
        }
        let at = self.shared.trigger_at.swap(0, Relaxed);
        if at > 0 {
            let ms = now_ns().saturating_sub(at) as f32 / 1e6;
            // Au-delà d'une seconde, la carte son était arrêtée : ce n'est pas une latence.
            if ms < 1_000.0 {
                self.shared.trigger_ms.set(ms);
                self.shared.trigger_peak_ms.set(self.shared.trigger_peak_ms.get().max(ms));
            }
        }
    }

    fn command(&mut self, c: EngineCmd) {
        match c {
            EngineCmd::Deck { deck, cmd } => {
                let i = deck as usize;
                if i >= NUM_DECKS {
                    return;
                }
                if cmd == DeckCmd::SetLeader {
                    self.set_leader(Some(i));
                    return;
                }
                self.hand_over(i, cmd);
                let ev = &mut self.events;
                self.decks[i].command(cmd, &mut |e| {
                    let _ = ev.push(e);
                });
                if matches!(cmd, DeckCmd::AdjustTempo { .. } | DeckCmd::SetTempo { .. } | DeckCmd::SetSync { .. }) {
                    self.direct.settle(Param::Tempo(deck), self.decks[i].own_tempo());
                }
            }
            EngineCmd::Mixer { cmd } => self.mixer_command(cmd),
            EngineCmd::Fx { cmd } => self.fx_command(cmd),
            EngineCmd::Sampler { cmd } => self.sampler.command(cmd, &self.clock),
            EngineCmd::Pattern { cmd } => self.pattern.command(cmd, &self.clock),
            EngineCmd::Jam { cmd } => self.jam.command(cmd),
        }
    }

    /// Cède la place de maître quand le deck qui mène demande à suivre, ou part en scratch : sans cela,
    /// appuyer sur Sync sur ce deck ne ferait rien, et un scratch entraînerait les autres.
    fn hand_over(&mut self, i: usize, cmd: DeckCmd) {
        let from_synced = match cmd {
            DeckCmd::SetSync { mode } if mode != SyncMode::Off => false,
            DeckCmd::ScratchBegin if self.decks[i].synced() => true,
            _ => return,
        };
        if self.leader != Some(i) {
            return;
        }
        // Un deck qui nous suit déjà est calé : il n'y a rien à céder pour un Sync, mais il prend le relais d'un scratch.
        let next = self.best_deck(|k, d| k != i && usable(d) && d.synced() == from_synced);
        if next.is_some() {
            self.set_leader(next);
        }
    }

    /// Deck au fader le plus ouvert parmi ceux qui conviennent, le plus petit numéro à égalité.
    fn best_deck(&self, ok: impl Fn(usize, &Deck) -> bool) -> Option<usize> {
        let fader = |i: usize| self.decks[i].channel.fader.target();
        (0..NUM_DECKS).filter(|&i| ok(i, &self.decks[i])).max_by(|&a, &b| fader(a).total_cmp(&fader(b)).then(b.cmp(&a)))
    }

    /// Référence de synchro quand rien ne joue : le tempo d'un deck chargé, de préférence un qui ne suit personne.
    fn resting_ref(&self) -> Option<(usize, f64)> {
        let loaded = |d: &Deck| d.effective_bpm().is_some();
        let i = self.best_deck(|_, d| loaded(d) && !d.synced()).or_else(|| self.best_deck(|_, d| loaded(d)))?;
        self.decks[i].effective_bpm().map(|b| (i, b))
    }

    fn set_leader(&mut self, l: Option<usize>) {
        if l == self.leader {
            return;
        }
        self.leader = l;
        for (i, d) in self.decks.iter_mut().enumerate() {
            d.set_leader(Some(i) == l);
            self.direct.settle(Param::Tempo(i as u8), d.own_tempo());
        }
    }

    fn chain(&mut self, bus: BusId) -> Option<&mut FxChain> {
        match bus {
            BusId::Deck(d) => self.deck_fx.get_mut(d as usize),
            BusId::Master => Some(&mut self.master_fx),
            BusId::Mic => Some(&mut self.mic_fx),
            BusId::Sampler => Some(&mut self.sampler_fx),
            BusId::Stem(d) => self.decks.get_mut(d as usize).map(Deck::fx_chain),
        }
    }

    fn fx_command(&mut self, c: FxCmd) {
        let (bus, slot) = match c {
            FxCmd::Load { bus, slot, .. }
            | FxCmd::Enable { bus, slot, .. }
            | FxCmd::Wet { bus, slot, .. }
            | FxCmd::Param { bus, slot, .. }
            | FxCmd::Beats { bus, slot, .. } => (bus, slot as usize),
            FxCmd::Pad { deck, index, on } => {
                if let Some(p) = self.pad_fx.get_mut(deck as usize) {
                    p.press(index, on, &self.pad_setups);
                }
                return;
            }
            FxCmd::PadSetup { index, setup } => {
                if let Some(s) = self.pad_setups.get_mut(index as usize) {
                    *s = setup;
                }
                return;
            }
        };
        let Some(u) = self.chain(bus).and_then(|c| c.slots.get_mut(slot)) else { return };
        match c {
            FxCmd::Load { setup, .. } => {
                u.load(setup);
                if let BusId::Deck(d) = bus {
                    self.direct.settle(Param::FxWet(d, slot as u8), setup.wet);
                }
            }
            FxCmd::Enable { on, .. } => u.set_enabled(on),
            FxCmd::Wet { value, .. } => u.set_wet(value),
            FxCmd::Param { index, value, .. } => u.set_param(index as usize, value),
            FxCmd::Beats { value, .. } => u.set_beats(value),
            FxCmd::Pad { .. } | FxCmd::PadSetup { .. } => {}
        }
    }

    fn mixer_command(&mut self, c: MixerCmd) {
        let m = &mut self.mixer;
        let db = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
        // En dessous de -59 dB le bouton est en butée : silence total.
        let lin = |v: f32| if v <= -59.0 { 0.0 } else { db_to_lin(v) };
        match c {
            MixerCmd::Crossfader { value } => m.x.set(value.clamp(-1.0, 1.0)),
            MixerCmd::CrossfaderCurve { value } => {
                if value.is_finite() {
                    m.curve = value.clamp(0.0, 1.0);
                }
            }
            MixerCmd::CrossfaderReverse { on } => m.reverse = on,
            MixerCmd::MasterGain { db: v } => {
                m.master_db = db(v, -60.0, 12.0);
                m.master.set(lin(m.master_db));
            }
            MixerCmd::BoothGain { db: v } => {
                m.booth_db = db(v, -60.0, 6.0);
                m.booth.set(lin(m.booth_db));
            }
            MixerCmd::PhonesGain { db: v } => {
                m.phones_db = db(v, -60.0, 12.0);
                m.phones.set(lin(m.phones_db));
            }
            MixerCmd::PhonesMix { value } => m.phones_mix.set(value.clamp(0.0, 1.0)),
            MixerCmd::SplitCue { on } => m.split.set(if on { 1.0 } else { 0.0 }),
            MixerCmd::LimiterCeiling { db: v } => self.limiter.set_ceiling_db(db(v, -12.0, 0.0)),
            MixerCmd::Maximizer { db: v } => self.limiter.drive = db_to_lin(db(v, 0.0, 12.0)),
            MixerCmd::MicOn { on } => self.mic.on.set(if on { 1.0 } else { 0.0 }),
            MixerCmd::MicGain { db: v } => self.mic.gain.set(lin(db(v, -60.0, 40.0))),
            MixerCmd::MicEq { band, db: v } => {
                let g = db(v, -24.0, 12.0) as f64;
                match band {
                    0 => self.mic.eq[0].coef = BiquadCoef::low_shelf(200.0, 0.707, g, self.sr),
                    1 => self.mic.eq[1].coef = BiquadCoef::peak(1_200.0, 0.8, g, self.sr),
                    2 => self.mic.eq[2].coef = BiquadCoef::high_shelf(5_000.0, 0.707, g, self.sr),
                    _ => {}
                }
            }
            MixerCmd::MicReverb { value } => self.mic.verb_amt.set(value.clamp(0.0, 1.0)),
            MixerCmd::MicGate { threshold_db } => self.mic.gate_db = db(threshold_db, -90.0, 0.0),
            MixerCmd::Talkover { on, depth_db } => {
                m.talkover = on;
                m.talk_depth = db(depth_db, -40.0, 0.0);
            }
            MixerCmd::Route { pair, source } => {
                if let Some(r) = self.routes.get_mut(pair as usize) {
                    *r = source;
                }
            }
            MixerCmd::RouteInput { pair, source } => {
                if let Some(r) = self.in_routes.get_mut(pair as usize) {
                    *r = source;
                }
            }
            MixerCmd::InternalBpm { bpm } => {
                if bpm.is_finite() {
                    self.internal_bpm = bpm.clamp(40.0, 300.0);
                    if self.leader.is_none() {
                        self.clock.bpm = self.internal_bpm;
                    }
                }
            }
            MixerCmd::Metronome { out } => self.metronome_out = out,
            MixerCmd::ResetLoudness => self.loud.reset_integrated(),
            MixerCmd::SamplerGain { db: v } => m.sampler_gain.set(lin(db(v, -60.0, 12.0))),
            MixerCmd::SamplerCue { on } => m.sampler_cue.set(if on { 1.0 } else { 0.0 }),
        }
    }

    /// Choisit le deck maître et met à jour l'horloge pour ce sous-bloc.
    fn update_clock(&mut self, n: usize) {
        if !self.leader.is_some_and(|l| usable(&self.decks[l])) {
            // Priorité au deck joué qui a le fader ouvert.
            let next = self.best_deck(|_, d| usable(d));
            self.set_leader(next);
        }
        match self.leader {
            Some(l) => {
                let d = &self.decks[l];
                let free =
                    self.clock.beat + self.clock.beats_per_sample * std::mem::replace(&mut self.last_block, n) as f64;
                self.clock.beat = d.clock_beat().unwrap_or(free);
                self.clock.bpm = d.effective_bpm().unwrap_or(self.clock.bpm).max(1.0);
                self.clock.beats_per_sample = self.clock.bpm / 60.0 / self.sr;
                self.internal_bpm = self.clock.bpm;
            }
            None => {
                self.clock.beat += self.clock.beats_per_sample * std::mem::replace(&mut self.last_block, n) as f64;
                self.clock.bpm = self.internal_bpm;
                self.clock.beats_per_sample = self.clock.bpm / 60.0 / self.sr;
            }
        }
    }

    fn cross_gains(&self) -> (f32, f32) {
        let mut x = self.mixer.x.value();
        if self.mixer.reverse {
            x = -x;
        }
        let t = (x + 1.0) * 0.5;
        let knee = self.mixer.curve * 0.97;
        let g = |t: f32| {
            let u = ((t - knee) / (1.0 - knee)).clamp(0.0, 1.0);
            if u >= 1.0 { 0.0 } else { (u * std::f32::consts::FRAC_PI_2).cos() }
        };
        (g(t), g(1.0 - t))
    }

    fn block(&mut self, out: &mut [f32], channels: usize, n: usize) {
        let mut mic_in = [[0.0f32; 2]; MAX_BLOCK];
        self.read_input(&mut mic_in[..n]);

        self.update_clock(n);
        let clock = self.clock;
        let ctx = FxCtx { bpm: clock.bpm as f32, beat: clock.beat, beats_per_sample: clock.beats_per_sample };
        let live = self.leader.is_some();
        let rest = if live { None } else { self.resting_ref() };
        let sync = SyncRef { valid: live, live, beat: clock.beat, bpm: clock.bpm };

        self.mixer.x.advance(n as u32);
        let (ga, gb) = self.cross_gains();
        let mut master = [[0.0f32; 2]; MAX_BLOCK];
        let mut cue = [[0.0f32; 2]; MAX_BLOCK];

        for i in 0..NUM_DECKS {
            let d = &mut self.decks[i];
            if d.dvs_mode() != DvsMode::Internal {
                d.set_dvs_reading(self.dvs[i].reading());
            }
            let buf = &mut self.deck_buf[i][..n];
            let ev = &mut self.events;
            d.allow_seek(self.seek_budget > 0);
            let sync = match rest {
                Some((k, bpm)) if k != i => SyncRef { valid: true, live: false, beat: 0.0, bpm },
                _ => sync,
            };
            d.render(buf, &sync, &mut |e| {
                let _ = ev.push(e);
            });
            if d.take_seek_done() {
                self.seek_budget -= 1;
            }
            self.deck_fx[i].process(buf, &ctx);
            self.pad_fx[i].process(buf, &ctx);
            let ch = &mut d.channel;
            ch.cross_gain.set(match ch.side {
                CrossSide::A => ga,
                CrossSide::B => gb,
                CrossSide::Thru => 1.0,
            });
            for (k, f) in buf.iter_mut().enumerate() {
                let p = ch.pfl.next();
                cue[k][0] += f[0] * p;
                cue[k][1] += f[1] * p;
                // Fader à courbe quadratique, plus précise en bas de course.
                let v = ch.fader.next();
                f[0] *= v * v;
                f[1] *= v * v;
                let g = ch.cross_gain.next();
                master[k][0] += f[0] * g;
                master[k][1] += f[1] * g;
            }
        }

        let mut smp = [[0.0f32; 2]; MAX_BLOCK];
        self.sampler.render(&mut smp[..n], &clock);
        self.pattern.render(&mut smp[..n], &clock);
        self.jam.render(&mut smp[..n], &clock);
        self.sampler_fx.process(&mut smp[..n], &ctx);
        for k in 0..n {
            let g = self.mixer.sampler_gain.next();
            let c = self.mixer.sampler_cue.next();
            master[k][0] += smp[k][0] * g;
            master[k][1] += smp[k][1] * g;
            cue[k][0] += smp[k][0] * c;
            cue[k][1] += smp[k][1] * c;
        }
        match self.metronome_out {
            MetronomeOut::Off => {}
            MetronomeOut::Phones => self.metronome.render(&mut cue[..n], &clock),
            MetronomeOut::Master => self.metronome.render(&mut master[..n], &clock),
        }
        if let Some(s) = &mut self.master_stream {
            mix_stream(s, &mut master[..n]);
        }
        if let Some(s) = &mut self.preview_stream {
            mix_stream(s, &mut cue[..n]);
        }

        self.master_fx.process(&mut master[..n], &ctx);
        self.process_mic(&mut mic_in[..n], &ctx);

        let mut booth = [[0.0f32; 2]; MAX_BLOCK];
        let mut phones = [[0.0f32; 2]; MAX_BLOCK];
        let (mut pk, mut ph_pk, mut e) = ([0.0f32; 2], 0.0f32, 0.0f32);
        let cue_len = self.cue_delay.len();
        let duck_floor = db_to_lin(self.mixer.talk_depth);
        let (att, rel) = ((-1.0 / (0.02 * self.sr as f32)).exp(), (-1.0 / (0.5 * self.sr as f32)).exp());
        for k in 0..n {
            let talking = self.mixer.talkover && self.mic.env > 0.01 && self.mic.on.target() > 0.0;
            let target = if talking { duck_floor } else { 1.0 };
            let c = if target < self.mixer.duck { att } else { rel };
            self.mixer.duck = target + (self.mixer.duck - target) * c;
            let g = self.mixer.master.next();
            let x = [
                (master[k][0] * self.mixer.duck + mic_in[k][0]) * g,
                (master[k][1] * self.mixer.duck + mic_in[k][1]) * g,
            ];
            let y = self.limiter.process(x);
            master[k] = y;
            self.loud.push(y);
            let b = self.mixer.booth.next();
            booth[k] = [y[0] * b, y[1] * b];

            // Le casque est retardé d'autant que le limiteur pour rester en phase avec la salle.
            let c = std::mem::replace(&mut self.cue_delay[self.cue_pos], cue[k]);
            self.cue_pos = (self.cue_pos + 1) % cue_len;
            let mix = self.mixer.phones_mix.next();
            let split = self.mixer.split.next();
            let pg = self.mixer.phones.next();
            let st = [c[0] * (1.0 - mix) + y[0] * mix, c[1] * (1.0 - mix) + y[1] * mix];
            let sp = [(c[0] + c[1]) * 0.5, (y[0] + y[1]) * 0.5];
            let h = [(st[0] + (sp[0] - st[0]) * split) * pg, (st[1] + (sp[1] - st[1]) * split) * pg];
            phones[k] = [sane(h[0]).clamp(-1.0, 1.0), sane(h[1]).clamp(-1.0, 1.0)];
            pk = [pk[0].max(y[0].abs()), pk[1].max(y[1].abs())];
            ph_pk = ph_pk.max(phones[k][0].abs()).max(phones[k][1].abs());
            e += y[0] * y[0] + y[1] * y[1];
        }
        let decay = (-(n as f32) / (0.25 * self.sr as f32)).exp();
        self.peaks = [(self.peaks[0] * decay).max(pk[0]), (self.peaks[1] * decay).max(pk[1])];
        self.phones_peak = (self.phones_peak * decay).max(ph_pk);
        self.rms += (e / (2 * n) as f32 - self.rms) * 0.02;
        self.limit_db = self.limiter.take_reduction_db().min(self.limit_db * decay);

        for r in [&mut self.recorder, &mut self.broadcast].into_iter().flatten() {
            if !push_all(r, &master[..n]) {
                self.shared.record_overflow.fetch_add(1, Relaxed);
            }
        }
        if let Some(l) = &mut self.phones_link {
            push_all(l, &phones[..n]);
        }

        // Écriture vers la carte son.
        if channels == 1 {
            for k in 0..n {
                out[k] = (master[k][0] + master[k][1]) * 0.5;
            }
            return;
        }
        out.fill(0.0);
        for pair in 0..(channels / 2).min(MAX_PAIRS) {
            let src: &[Frame] = match self.routes[pair] {
                OutSource::None => continue,
                OutSource::Master => &master[..n],
                OutSource::Booth => &booth[..n],
                OutSource::Phones => &phones[..n],
                OutSource::Deck(d) if (d as usize) < NUM_DECKS => &self.deck_buf[d as usize][..n],
                OutSource::Deck(_) => continue,
            };
            for (k, f) in src.iter().enumerate() {
                let o = k * channels + pair * 2;
                out[o] = sane(f[0]).clamp(-1.0, 1.0);
                out[o + 1] = sane(f[1]).clamp(-1.0, 1.0);
            }
        }
    }

    fn read_input(&mut self, mic: &mut [Frame]) {
        let Some(inp) = &mut self.input else { return };
        // Si l'entrée a pris de l'avance, on jette l'excédent pour borner la latence.
        let excess = inp.slots().saturating_sub(mic.len() * 8 + 2_048);
        if let Ok(c) = inp.read_chunk(excess) {
            c.commit_all();
        }
        let mut buf = [[0.0f32; 4]; MAX_BLOCK];
        let mut got = 0;
        while got < mic.len() {
            match inp.pop() {
                Ok(f) => {
                    buf[got] = f;
                    got += 1;
                }
                Err(_) => break,
            }
        }
        for pair in 0..2 {
            match self.in_routes[pair] {
                InSource::None => {}
                InSource::Mic => {
                    for (m, f) in mic.iter_mut().zip(&buf[..got]) {
                        m[0] += f[pair * 2];
                        m[1] += f[pair * 2 + 1];
                    }
                }
                InSource::Dvs(d) => {
                    if let Some(dec) = self.dvs.get_mut(d as usize) {
                        let mut t = [[0.0f32; 2]; MAX_BLOCK];
                        for (o, f) in t.iter_mut().zip(&buf[..got]) {
                            *o = [f[pair * 2], f[pair * 2 + 1]];
                        }
                        dec.push(&t[..got]);
                    }
                }
            }
        }
    }

    fn process_mic(&mut self, buf: &mut [Frame], ctx: &FxCtx) {
        let m = &mut self.mic;
        if m.on.is_settled_at(0.0) {
            m.env = 0.0;
            m.peak = 0.0;
            buf.fill([0.0; 2]);
            return;
        }
        let thr = db_to_lin(m.gate_db);
        let k_att = 1.0 - (-1.0 / (0.002 * self.sr as f32)).exp();
        let k_rel = 1.0 - (-1.0 / (0.12 * self.sr as f32)).exp();
        let mut pk = 0.0f32;
        for f in buf.iter_mut() {
            let g = m.gain.next() * m.on.next();
            let mut x = m.hp.process([sane(f[0]) * g, sane(f[1]) * g]);
            for e in &mut m.eq {
                x = e.process(x);
            }
            let a = x[0].abs().max(x[1].abs());
            m.env += (a - m.env) * if a > m.env { k_att } else { k_rel };
            let open = if m.env > thr { 1.0 } else { 0.0 };
            m.gate += (open - m.gate) * if open > m.gate { k_att } else { k_rel };
            let x = [x[0] * m.gate, x[1] * m.gate];
            let amt = m.verb_amt.next();
            let w = if amt > 0.0 { m.verb.process([x[0] * amt, x[1] * amt]) } else { [0.0; 2] };
            *f = [x[0] + w[0], x[1] + w[1]];
            pk = pk.max(f[0].abs()).max(f[1].abs());
        }
        m.peak = (m.peak * 0.98).max(pk);
        self.mic_fx.process(buf, ctx);
    }

    fn publish(&mut self, frames: usize, t0: Instant) {
        let s = &self.shared;
        for (((d, fx), pads), sh) in self.decks.iter().zip(&self.deck_fx).zip(&self.pad_fx).zip(&s.decks) {
            d.publish(sh);
            let on = fx.slots.iter().enumerate().fold(0, |a, (k, u)| a | u8::from(u.enabled()) << k);
            sh.fx_on.store(on, Relaxed);
            sh.pad_fx.store(pads.bits(), Relaxed);
        }
        self.sampler.publish(s);
        self.pattern.publish(s);
        s.clock_bpm.set(self.clock.bpm);
        s.clock_beat.set(self.clock.beat);
        s.crossfader.set(self.mixer.x.target());
        s.master_peak[0].set(self.peaks[0]);
        s.master_peak[1].set(self.peaks[1]);
        s.master_rms.set(self.rms.max(0.0).sqrt());
        s.phones_peak.set(self.phones_peak);
        s.mic_peak.set(self.mic.peak);
        s.mic_on.store(self.mic.on.target() > 0.5, Relaxed);
        s.lufs_m.set(self.loud.momentary());
        s.lufs_s.set(self.loud.short_term());
        s.lufs_i.set(self.loud.integrated());
        s.limiter_db.set(self.limit_db);
        s.master_db.set(self.mixer.master_db);
        s.booth_db.set(self.mixer.booth_db);
        s.phones_db.set(self.mixer.phones_db);
        s.phones_mix.set(self.mixer.phones_mix.target());
        s.split_cue.store(self.mixer.split.target() > 0.5, Relaxed);
        s.talkover.store(self.mixer.talkover, Relaxed);
        s.metronome.store(self.metronome_out as u8, Relaxed);
        s.callbacks.fetch_add(1, Relaxed);
        s.frames.fetch_add(frames as u64, Relaxed);
        s.buffer_frames.store(frames as u32, Relaxed);
        if frames > 0 {
            let budget = frames as f64 / self.sr;
            let load = (t0.elapsed().as_secs_f64() / budget) as f32;
            self.load_avg += (load - self.load_avg) * 0.05;
            self.load_peak = (self.load_peak * 0.995).max(load);
            if load > 1.0 {
                s.overruns.fetch_add(1, Relaxed);
            }
            s.dsp_load.set(self.load_avg);
            s.dsp_peak.set(self.load_peak);
        }
    }
}

fn mix_stream(s: &mut Consumer<Frame>, out: &mut [Frame]) {
    for o in out {
        let Ok(f) = s.pop() else { return };
        o[0] += f[0];
        o[1] += f[1];
    }
}

fn push_all(p: &mut Producer<Frame>, src: &[Frame]) -> bool {
    match p.write_chunk_uninit(src.len()) {
        Ok(c) => {
            c.fill_from_iter(src.iter().copied());
            true
        }
        Err(_) => false,
    }
}

/// Vérifie à la compilation que les commandes restent copiables (donc sans mémoire à libérer).
const _: fn() = || {
    fn copy<T: Copy>() {}
    copy::<EngineCmd>();
    copy::<StemFx>();
    copy::<StemListen>();
};
