//! État publié par le thread audio, lu par l'interface sans jamais le bloquer.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

use serde::Serialize;

use crate::commands::SyncMode;
use crate::{NUM_DECKS, NUM_HOTCUES, NUM_SAMPLER_SLOTS, NUM_STEMS};

#[derive(Default)]
pub struct AF32(AtomicU32);
impl AF32 {
    #[inline(always)]
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed);
    }
    #[inline(always)]
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
}

#[derive(Default)]
pub struct AF64(AtomicU64);
impl AF64 {
    #[inline(always)]
    pub fn set(&self, v: f64) {
        self.0.store(v.to_bits(), Relaxed);
    }
    #[inline(always)]
    pub fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Relaxed))
    }
}

/// Position ou longueur absente.
pub const NONE: f64 = -1.0e9;

#[derive(Default)]
pub struct DeckShared {
    /// Identifiant du morceau chargé (0 = vide), incrémenté à chaque chargement.
    pub load_id: AtomicU64,
    pub playing: AtomicBool,
    pub scratching: AtomicBool,
    pub position: AF64,
    pub slip_position: AF64,
    pub duration: AF64,
    pub rate: AF64,
    pub tempo: AF64,
    pub bpm: AF64,
    pub beat: AF64,
    pub sync: AtomicU8,
    pub is_leader: AtomicBool,
    pub phase: AF64,
    pub keylock: AtomicBool,
    pub key_shift: AF32,
    pub quantize: AtomicBool,
    pub slip: AtomicBool,
    pub reverse: AtomicBool,
    pub loop_active: AtomicBool,
    pub loop_in: AF64,
    pub loop_out: AF64,
    pub cue_point: AF64,
    pub hotcues: [AF64; NUM_HOTCUES],
    pub hotcue_loops: [AF64; NUM_HOTCUES],
    pub hotcue_version: AtomicU32,
    pub peak: [AF32; 2],
    pub rms: AF32,
    pub pfl: AtomicBool,
    pub fader: AF32,
    pub trim_db: AF32,
    pub auto_gain_db: AF32,
    pub eq: [AF32; 3],
    pub eq_kill: AtomicU8,
    pub color: AF32,
    pub color_mode: AtomicU8,
    pub assign: AtomicU8,
    pub stem_gains: [AF32; NUM_STEMS],
    pub stem_mutes: AtomicU8,
    pub stem_solos: AtomicU8,
    pub stem_fx: AtomicU8,
    pub stem_listen: AtomicU8,
    pub stems_loaded: AtomicBool,
    pub buffering: AtomicBool,
    pub flip_recording: AtomicBool,
    pub flip_playing: AtomicBool,
    pub flip_len: AtomicU32,
    pub dvs_mode: AtomicU8,
    pub dvs_quality: AF32,
    pub dvs_speed: AF32,
    pub slicer_slice: AtomicU8,
    pub stretching: AtomicBool,
    /// Effets allumés, un bit par emplacement.
    pub fx_on: AtomicU8,
    /// Pads d'effet tenus, un bit chacun.
    pub pad_fx: AtomicU8,
}

#[derive(Default)]
pub struct Shared {
    pub sample_rate: AtomicU32,
    pub decks: [DeckShared; NUM_DECKS],
    pub clock_bpm: AF64,
    pub clock_beat: AF64,
    pub crossfader: AF32,
    pub master_peak: [AF32; 2],
    pub master_rms: AF32,
    pub phones_peak: AF32,
    pub mic_peak: AF32,
    pub mic_on: AtomicBool,
    pub lufs_m: AF32,
    pub lufs_s: AF32,
    pub lufs_i: AF32,
    pub limiter_db: AF32,
    pub master_db: AF32,
    pub booth_db: AF32,
    pub phones_db: AF32,
    pub phones_mix: AF32,
    pub split_cue: AtomicBool,
    pub talkover: AtomicBool,
    pub metronome: AtomicU8,
    pub sampler_playing: AtomicU32,
    pub sampler_bank: AtomicU8,
    pub sampler_pos: [AF32; NUM_SAMPLER_SLOTS],
    pub pattern_running: AtomicBool,
    pub pattern_step: AtomicU8,
    pub pattern_index: AtomicU8,
    // Supervision
    pub callbacks: AtomicU64,
    pub frames: AtomicU64,
    pub xruns: AtomicU64,
    /// Rappels dont le calcul a dépassé la durée du tampon.
    pub overruns: AtomicU64,
    pub dsp_load: AF32,
    pub dsp_peak: AF32,
    pub buffer_frames: AtomicU32,
    pub dropped_cmds: AtomicU64,
    pub record_overflow: AtomicU64,
    /// Plus longue file de gestes trouvée par le moteur au début d'un bloc.
    pub hw_queue_peak: AtomicU32,
    /// Gestes perdus parce que le moteur était arrêté trop longtemps.
    pub hw_dropped: AtomicU64,
    /// Instant du plus ancien déclenchement pas encore pris en compte, 0 = aucun.
    pub trigger_at: AtomicU64,
    /// Attente entre la réception d'un déclenchement et son calcul, en millisecondes : dernière et pire.
    pub trigger_ms: AF32,
    pub trigger_peak_ms: AF32,
}

impl Shared {
    pub fn new(sample_rate: u32) -> Self {
        let s = Self::default();
        s.sample_rate.store(sample_rate, Relaxed);
        for d in &s.decks {
            d.loop_in.set(NONE);
            d.loop_out.set(NONE);
            d.cue_point.set(0.0);
            for h in &d.hotcues {
                h.set(NONE);
            }
        }
        s
    }
}

impl Shared {
    pub(crate) fn stamp_trigger(&self) {
        let _ = self.trigger_at.compare_exchange(0, crate::direct::now_ns(), Relaxed, Relaxed);
    }
}

fn opt(v: f64) -> Option<f64> {
    (v > NONE / 2.0).then_some(v)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotcueState {
    pub sec: f64,
    pub loop_sec: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckState {
    pub load_id: u64,
    pub playing: bool,
    pub scratching: bool,
    pub position: f64,
    pub slip_position: Option<f64>,
    pub duration: f64,
    pub rate: f64,
    pub tempo: f64,
    pub bpm: f64,
    pub beat: f64,
    pub sync: u8,
    pub leader: bool,
    /// Écart avec le deck maître, en temps dans la mesure (-2 à 2) : zéro, les premiers temps tombent ensemble.
    pub phase: Option<f64>,
    pub keylock: bool,
    pub key_shift: f32,
    pub quantize: bool,
    pub slip: bool,
    pub reverse: bool,
    pub loop_active: bool,
    pub loop_in: Option<f64>,
    pub loop_out: Option<f64>,
    pub cue_point: f64,
    pub hotcues: Vec<Option<HotcueState>>,
    pub peak: [f32; 2],
    pub rms: f32,
    pub pfl: bool,
    pub fader: f32,
    pub trim_db: f32,
    pub auto_gain_db: f32,
    pub eq: [f32; 3],
    pub eq_kill: u8,
    pub color: f32,
    pub color_mode: u8,
    pub assign: u8,
    pub stem_gains: [f32; NUM_STEMS],
    pub stem_mutes: u8,
    pub stem_solos: u8,
    pub stem_fx: u8,
    /// 0 : automatique, 1 : morceau d'origine, 2 : somme des stems.
    pub stem_listen: u8,
    pub stems_loaded: bool,
    pub buffering: bool,
    pub flip_recording: bool,
    pub flip_playing: bool,
    pub flip_len: u32,
    pub dvs_mode: u8,
    pub dvs_quality: f32,
    pub dvs_speed: f32,
    pub slicer_slice: i32,
    pub stretching: bool,
    /// Pads d'effet tenus, un bit chacun.
    pub pad_fx: u8,
}

/// Mode à demander sur un appui SYNC : un deck libre ou décalé se cale, un deck déjà calé se libère.
fn sync_press(sync: u8, playing: bool, phase: Option<f64>) -> SyncMode {
    let drifted = sync == 2 && playing && phase.is_some_and(|p| p.abs() > 0.03);
    if sync == 0 || drifted { SyncMode::Smart } else { SyncMode::Off }
}

impl DeckState {
    pub fn sync_press(&self) -> SyncMode {
        sync_press(self.sync, self.playing, self.phase)
    }
}

impl DeckShared {
    pub fn sync_press(&self) -> SyncMode {
        sync_press(self.sync.load(Relaxed), self.playing.load(Relaxed), opt(self.phase.get()))
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineState {
    pub sample_rate: u32,
    pub decks: Vec<DeckState>,
    pub clock_bpm: f64,
    pub clock_beat: f64,
    pub crossfader: f32,
    pub master_peak: [f32; 2],
    pub master_rms: f32,
    pub phones_peak: f32,
    pub mic_peak: f32,
    pub mic_on: bool,
    pub lufs_m: f32,
    pub lufs_s: f32,
    pub lufs_i: f32,
    pub limiter_db: f32,
    pub master_db: f32,
    pub booth_db: f32,
    pub phones_db: f32,
    pub phones_mix: f32,
    pub split_cue: bool,
    pub talkover: bool,
    /// 0 = coupé, 1 = casque, 2 = salle.
    pub metronome: u8,
    pub sampler_playing: u32,
    pub sampler_bank: u8,
    pub sampler_pos: Vec<f32>,
    pub pattern_running: bool,
    pub pattern_step: u8,
    pub pattern_index: u8,
    pub callbacks: u64,
    pub frames: u64,
    pub xruns: u64,
    pub overruns: u64,
    pub dsp_load: f32,
    pub dsp_peak: f32,
    pub buffer_frames: u32,
    pub dropped_cmds: u64,
    /// Attente du dernier pad avant son calcul, et la pire, en millisecondes.
    pub trigger_ms: f32,
    pub trigger_peak_ms: f32,
}

impl Shared {
    pub fn snapshot(&self) -> EngineState {
        EngineState {
            sample_rate: self.sample_rate.load(Relaxed),
            decks: self.decks.iter().map(DeckShared::snapshot).collect(),
            clock_bpm: self.clock_bpm.get(),
            clock_beat: self.clock_beat.get(),
            crossfader: self.crossfader.get(),
            master_peak: [self.master_peak[0].get(), self.master_peak[1].get()],
            master_rms: self.master_rms.get(),
            phones_peak: self.phones_peak.get(),
            mic_peak: self.mic_peak.get(),
            mic_on: self.mic_on.load(Relaxed),
            lufs_m: self.lufs_m.get(),
            lufs_s: self.lufs_s.get(),
            lufs_i: self.lufs_i.get(),
            limiter_db: self.limiter_db.get(),
            master_db: self.master_db.get(),
            booth_db: self.booth_db.get(),
            phones_db: self.phones_db.get(),
            phones_mix: self.phones_mix.get(),
            split_cue: self.split_cue.load(Relaxed),
            talkover: self.talkover.load(Relaxed),
            metronome: self.metronome.load(Relaxed),
            sampler_playing: self.sampler_playing.load(Relaxed),
            sampler_bank: self.sampler_bank.load(Relaxed),
            sampler_pos: self.sampler_pos.iter().map(AF32::get).collect(),
            pattern_running: self.pattern_running.load(Relaxed),
            pattern_step: self.pattern_step.load(Relaxed),
            pattern_index: self.pattern_index.load(Relaxed),
            callbacks: self.callbacks.load(Relaxed),
            frames: self.frames.load(Relaxed),
            xruns: self.xruns.load(Relaxed),
            overruns: self.overruns.load(Relaxed),
            dsp_load: self.dsp_load.get(),
            dsp_peak: self.dsp_peak.get(),
            buffer_frames: self.buffer_frames.load(Relaxed),
            dropped_cmds: self.dropped_cmds.load(Relaxed) + self.hw_dropped.load(Relaxed),
            trigger_ms: self.trigger_ms.get(),
            trigger_peak_ms: self.trigger_peak_ms.get(),
        }
    }
}

impl DeckShared {
    pub fn snapshot(&self) -> DeckState {
        let slice = self.slicer_slice.load(Relaxed);
        DeckState {
            load_id: self.load_id.load(Relaxed),
            playing: self.playing.load(Relaxed),
            scratching: self.scratching.load(Relaxed),
            position: self.position.get(),
            slip_position: opt(self.slip_position.get()),
            duration: self.duration.get(),
            rate: self.rate.get(),
            tempo: self.tempo.get(),
            bpm: self.bpm.get(),
            beat: self.beat.get(),
            sync: self.sync.load(Relaxed),
            leader: self.is_leader.load(Relaxed),
            phase: opt(self.phase.get()),
            keylock: self.keylock.load(Relaxed),
            key_shift: self.key_shift.get(),
            quantize: self.quantize.load(Relaxed),
            slip: self.slip.load(Relaxed),
            reverse: self.reverse.load(Relaxed),
            loop_active: self.loop_active.load(Relaxed),
            loop_in: opt(self.loop_in.get()),
            loop_out: opt(self.loop_out.get()),
            cue_point: self.cue_point.get(),
            hotcues: (0..NUM_HOTCUES)
                .map(|i| {
                    opt(self.hotcues[i].get()).map(|sec| HotcueState { sec, loop_sec: self.hotcue_loops[i].get() })
                })
                .collect(),
            peak: [self.peak[0].get(), self.peak[1].get()],
            rms: self.rms.get(),
            pfl: self.pfl.load(Relaxed),
            fader: self.fader.get(),
            trim_db: self.trim_db.get(),
            auto_gain_db: self.auto_gain_db.get(),
            eq: [self.eq[0].get(), self.eq[1].get(), self.eq[2].get()],
            eq_kill: self.eq_kill.load(Relaxed),
            color: self.color.get(),
            color_mode: self.color_mode.load(Relaxed),
            assign: self.assign.load(Relaxed),
            stem_gains: std::array::from_fn(|i| self.stem_gains[i].get()),
            stem_mutes: self.stem_mutes.load(Relaxed),
            pad_fx: self.pad_fx.load(Relaxed),
            stem_solos: self.stem_solos.load(Relaxed),
            stem_fx: self.stem_fx.load(Relaxed),
            stem_listen: self.stem_listen.load(Relaxed),
            stems_loaded: self.stems_loaded.load(Relaxed),
            buffering: self.buffering.load(Relaxed),
            flip_recording: self.flip_recording.load(Relaxed),
            flip_playing: self.flip_playing.load(Relaxed),
            flip_len: self.flip_len.load(Relaxed),
            dvs_mode: self.dvs_mode.load(Relaxed),
            dvs_quality: self.dvs_quality.get(),
            dvs_speed: self.dvs_speed.get(),
            slicer_slice: if slice == 0 { -1 } else { slice as i32 - 1 },
            stretching: self.stretching.load(Relaxed),
        }
    }
}
