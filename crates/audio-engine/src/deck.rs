//! Un deck : transport, boucles, slip, sync, time-stretch, stems, EQ et couleur.

use std::sync::Arc;
use std::sync::atomic::Ordering::{Relaxed, Release};

use opendeck_stretch::Stretch;

use crate::buffer::TrackBuffer;
use crate::commands::{ColorMode, CrossSide, DeckCmd, DvsMode, StemFx, StemListen, SyncMode};
use crate::dsp::filter::exp_freq;
use crate::dsp::interp::{Interp, TAPS};
use crate::dsp::reverb::Reverb;
use crate::dsp::{Isolator3, Smoothed, Svf, SvfMode, db_to_lin, sane};
use crate::fx::{FxChain, FxCtx, color_filter};
use crate::grid::BeatGrid;
use crate::shared::{DeckShared, NONE};
use crate::stemset::{DRUMS, INSTRUMENTAL, StemSet, VOCALS};
use crate::synth::Rng;
use crate::{Frame, MAX_BLOCK, NUM_HOTCUES, NUM_STEMS};

/// Morceau prêt à être joué, préparé hors du thread audio.
pub struct LoadedTrack {
    pub load_id: u64,
    pub audio: Arc<TrackBuffer>,
    pub grid: Option<Arc<BeatGrid>>,
    pub stems: Option<Arc<StemSet>>,
    pub gain_db: f32,
    pub cue_sec: f64,
    /// `(position, longueur de boucle)` en secondes ; position < 0 = vide.
    pub hotcues: [Option<(f64, f64)>; NUM_HOTCUES],
}

/// Séquence de sauts enregistrée (« Flip »), en secondes.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FlipSeq {
    pub start: f64,
    pub end: f64,
    pub events: Vec<(f64, f64)>,
}

pub const MAX_FLIP_EVENTS: usize = 128;

/// Événements remontés vers l'application.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RtEvent {
    TrackEnded { deck: u8 },
    FlipEvent { deck: u8, index: u16, from: f64, to: f64 },
    FlipDone { deck: u8, start: f64, end: f64, len: u16 },
}

/// Référence de synchronisation fournie par le moteur à chaque sous-bloc.
#[derive(Clone, Copy, Debug, Default)]
pub struct SyncRef {
    pub valid: bool,
    /// Faux quand la référence est un deck à l'arrêt : son tempo compte, pas sa phase.
    pub live: bool,
    pub beat: f64,
    pub bpm: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DvsReading {
    pub speed: f64,
    pub position: Option<f64>,
    pub quality: f32,
}

#[derive(Clone, Copy, Debug)]
struct LoopRegion {
    active: bool,
    start: f64,
    end: f64,
}

impl LoopRegion {
    const EMPTY: Self = Self { active: false, start: 0.0, end: 0.0 };

    #[inline(always)]
    fn len(&self) -> f64 {
        self.end - self.start
    }

    fn defined(&self) -> bool {
        self.len() > 16.0
    }

    /// Applique le repli de boucle lorsqu'un déplacement franchit une borne.
    #[inline(always)]
    fn wrap(&self, prev: f64, next: f64) -> f64 {
        if !self.active {
            return next;
        }
        if next >= self.end && prev < self.end {
            self.start + (next - self.end) % self.len()
        } else if next < self.start && prev >= self.start {
            self.end - (self.start - next) % self.len()
        } else {
            next
        }
    }
}

/// Vitesse au départ d'un backspin, en multiple de la lecture normale.
const SPIN_BACK: f64 = 5.0;

const HOLD_LOOP: u8 = 1;
const HOLD_SCRATCH: u8 = 2;
const HOLD_CUE: u8 = 4;
const HOLD_ROLL: u8 = 8;
const HOLD_CENSOR: u8 = 16;
const HOLD_SLICER: u8 = 32;
const HOLD_REVERSE: u8 = 64;
const HOLD_SPIN: u8 = 128;

struct StemVoice {
    eq: [Isolator3; NUM_STEMS],
    mix: Smoothed,
}

/// Lecture des échantillons : interpolation, boucles sans clic, mixage des stems.
struct Reader {
    interp: Interp,
    xfade: f64,
    voices: [StemVoice; 2],
    gains: [Smoothed; NUM_STEMS],
    eq_gain: [[Smoothed; 3]; NUM_STEMS],
    fx: StemFx,
    listen: StemListen,
    fx_mute: [Smoothed; NUM_STEMS],
    /// Lignes d'écho : voix, instrumental, batterie (une seconde de source chacune, ou plus).
    echo: [Box<[Frame]>; 3],
    echo_pos: usize,
    echo_active: Option<usize>,
    echo_out: Smoothed,
    brake_offset: f64,
    brake_speed: f64,
    brake_step: f64,
    chain: FxChain,
    chain_mask: u8,
    chain_buf: Box<[Frame]>,
}

impl Reader {
    fn new(sr: f32, cap: usize) -> Self {
        let voice = || StemVoice {
            eq: std::array::from_fn(|_| Isolator3::new(sr)),
            mix: Smoothed::new(0.0, (sr * 0.004) as u32),
        };
        let s = |v: f32| Smoothed::new(v, (sr * 0.006) as u32);
        let line = || vec![[0.0f32; 2]; (sr * 1.5) as usize].into_boxed_slice();
        Self {
            interp: Interp::new(),
            xfade: sr as f64 * 0.002,
            voices: [voice(), voice()],
            gains: [s(1.0); NUM_STEMS],
            eq_gain: [[s(1.0); 3]; NUM_STEMS],
            fx: StemFx::Off,
            listen: StemListen::Auto,
            fx_mute: [s(1.0); NUM_STEMS],
            echo: [line(), line(), line()],
            echo_pos: 0,
            echo_active: None,
            echo_out: s(0.0),
            brake_offset: 0.0,
            brake_speed: 1.0,
            brake_step: 0.0,
            chain: FxChain::new(sr),
            chain_mask: 0,
            chain_buf: vec![[0.0; 2]; cap].into_boxed_slice(),
        }
    }

    fn needs_stems(&self) -> bool {
        match self.listen {
            StemListen::Original => return false,
            StemListen::Sum => return true,
            StemListen::Auto => {}
        }
        self.fx != StemFx::Off
            || self.echo_out.value() > 0.0
            || self.chain_mask != 0
            || self.gains.iter().chain(&self.fx_mute).any(|g| !g.is_settled_at(1.0))
            || self.eq_gain.iter().flatten().any(|g| !g.is_settled_at(1.0))
    }

    #[inline(always)]
    fn fetch(&self, buf: &TrackBuffer, p: f64, bank: usize) -> Frame {
        let i = p.floor();
        let frac = (p - i) as f32;
        if frac == 0.0 && bank == 0 {
            return buf.frame(i as isize);
        }
        let mut w = [[0.0; 2]; TAPS];
        buf.window(i as isize, &mut w);
        self.interp.eval(&w, frac, bank)
    }

    /// Lecture avec fondu enchaîné sur les 2 ms précédant la fin de boucle.
    #[inline(always)]
    fn fetch_looped(&self, buf: &TrackBuffer, p: f64, bank: usize, lp: &LoopRegion, fwd: bool) -> Frame {
        let y = self.fetch(buf, p, bank);
        if !lp.active || !fwd {
            return y;
        }
        let xf = self.xfade.min(lp.len() * 0.25);
        let into = p - (lp.end - xf);
        if into <= 0.0 || p >= lp.end {
            return y;
        }
        let t = (into / xf) as f32;
        let z = self.fetch(buf, p - lp.len(), bank);
        [y[0] + (z[0] - y[0]) * t, y[1] + (z[1] - y[1]) * t]
    }

    /// Lit `out.len()` trames depuis `start`, la vitesse variant linéairement de `r0` à `r1`.
    /// `primary` : cette voix porte les effets de stems. Renvoie la position finale.
    fn read(
        &mut self,
        voice: usize,
        track: &LoadedTrack,
        lp: &LoopRegion,
        start: f64,
        r0: f64,
        r1: f64,
        out: &mut [Frame],
        primary: bool,
        ctx: &FxCtx,
    ) -> f64 {
        let n = out.len();
        let mut p = start;
        let dr = (r1 - r0) / n.max(1) as f64;
        let mut r = r0;
        let fwd = r0 + r1 >= 0.0;
        let bank = Interp::bank_for_rate(r0.abs().max(r1.abs()));
        let stems = track.stems.as_deref().filter(|s| self.needs_stems() && s.is_ready_at(start as isize));
        self.voices[voice].mix.set(if stems.is_some() { 1.0 } else { 0.0 });
        let use_chain = primary && self.chain_mask != 0 && stems.is_some();
        for k in 0..n {
            let m = self.voices[voice].mix.next();
            let main = if m < 1.0 { self.fetch_looped(&track.audio, p, bank, lp, fwd) } else { [0.0; 2] };
            let y = match stems {
                Some(set) if m > 0.0 => {
                    let mut dry = [0.0f32; 2];
                    let mut wet = [0.0f32; 2];
                    let mut groups = [[0.0f32; 2]; 3];
                    for s in 0..NUM_STEMS {
                        let inst = INSTRUMENTAL >> s & 1 == 1;
                        let at = if inst { p - self.brake_offset } else { p };
                        let x = self.fetch_looped(&set.stems[s], at, bank, lp, fwd);
                        let (g, mute, eq) = if primary {
                            (
                                self.gains[s].next(),
                                self.fx_mute[s].next(),
                                std::array::from_fn(|b| self.eq_gain[s][b].next()),
                            )
                        } else {
                            (
                                self.gains[s].value(),
                                self.fx_mute[s].value(),
                                std::array::from_fn(|b| self.eq_gain[s][b].value()),
                            )
                        };
                        let x = if eq == [1.0; 3] { x } else { self.voices[voice].eq[s].process(x, eq) };
                        let x = [x[0] * g, x[1] * g];
                        if primary {
                            for (gi, hit) in [s == VOCALS, inst, s == DRUMS].into_iter().enumerate() {
                                if hit {
                                    groups[gi][0] += x[0];
                                    groups[gi][1] += x[1];
                                }
                            }
                        }
                        let x = [x[0] * mute, x[1] * mute];
                        let dst = if use_chain && self.chain_mask >> s & 1 == 1 { &mut wet } else { &mut dry };
                        dst[0] += x[0];
                        dst[1] += x[1];
                    }
                    if primary {
                        self.advance_brake();
                        let e = self.tick_echo(&groups, ctx);
                        dry[0] += e[0];
                        dry[1] += e[1];
                    }
                    if use_chain {
                        self.chain_buf[k] = [wet[0] * m, wet[1] * m];
                    }
                    dry
                }
                _ => {
                    if use_chain {
                        self.chain_buf[k] = [0.0; 2];
                    }
                    [0.0; 2]
                }
            };
            out[k] = [main[0] * (1.0 - m) + y[0] * m, main[1] * (1.0 - m) + y[1] * m];
            let next = p + r;
            p = lp.wrap(p, next);
            r += dr;
        }
        if use_chain {
            self.chain.process(&mut self.chain_buf[..n], ctx);
            for (o, w) in out.iter_mut().zip(&self.chain_buf[..n]) {
                o[0] += w[0];
                o[1] += w[1];
            }
        }
        p
    }

    #[inline(always)]
    fn advance_brake(&mut self) {
        if self.brake_step > 0.0 {
            self.brake_speed = (self.brake_speed - self.brake_step).max(0.0);
            self.brake_offset += 1.0 - self.brake_speed;
        }
    }

    #[inline(always)]
    fn tick_echo(&mut self, groups: &[Frame; 3], ctx: &FxCtx) -> Frame {
        let n = self.echo[0].len();
        let d = ((0.5 / ctx.beats_per_sample.max(1e-9)) as usize).clamp(64, n - 1);
        let at = (self.echo_pos + n - d) % n;
        let level = self.echo_out.next();
        let mut out = [0.0; 2];
        for (i, line) in self.echo.iter_mut().enumerate() {
            let old = line[at];
            if self.echo_active == Some(i) {
                // Entrée coupée : la dernière demi-mesure se répète en s'éteignant.
                line[self.echo_pos] = [old[0] * 0.68, old[1] * 0.68];
                out = [old[0] * level, old[1] * level];
            } else {
                line[self.echo_pos] = groups[i];
            }
        }
        self.echo_pos = (self.echo_pos + 1) % n;
        out
    }

    fn set_stem_fx(&mut self, fx: StemFx, sr: f32) {
        self.fx = fx;
        let (mask, echo) = match fx {
            StemFx::Off => (0u8, None),
            StemFx::VocalEcho => (1 << VOCALS, Some(0)),
            StemFx::InstrumentalEcho => (INSTRUMENTAL, Some(1)),
            StemFx::DrumsEcho => (1 << DRUMS, Some(2)),
            StemFx::InstrumentalBraker => (0, None),
        };
        for s in 0..NUM_STEMS {
            self.fx_mute[s].set(if mask >> s & 1 == 1 { 0.0 } else { 1.0 });
        }
        if echo.is_some() {
            self.echo_active = echo;
        }
        self.echo_out.set(if echo.is_some() { 0.85 } else { 0.0 });
        if echo.is_none() && self.echo_out.value() == 0.0 {
            self.echo_active = None;
        }
        if fx == StemFx::InstrumentalBraker {
            self.brake_speed = 1.0;
            self.brake_step = 1.0 / (0.9 * sr as f64);
        } else {
            self.brake_step = 0.0;
            self.brake_offset = 0.0;
            self.brake_speed = 1.0;
        }
    }
}

struct Flip {
    recording: bool,
    playing: bool,
    looped: bool,
    start: f64,
    end: f64,
    events: [(f64, f64); MAX_FLIP_EVENTS],
    len: usize,
    idx: usize,
}

struct ColorFx {
    mode: ColorMode,
    value: Smoothed,
    svf: [Svf; 2],
    rng: Rng,
    tick: u64,
    hold: Frame,
    hold_count: f32,
    verb: Reverb,
    echo: Box<[Frame]>,
    echo_pos: usize,
    tail: f32,
}

/// Valeurs calculées par le moteur pour le mixage de ce deck.
#[derive(Clone, Copy)]
pub struct ChannelParams {
    pub fader: Smoothed,
    pub pfl: Smoothed,
    pub side: CrossSide,
    pub cross_gain: Smoothed,
}

/// Frein ou backspin en cours.
#[derive(Clone, Copy)]
struct Spin {
    back: bool,
    /// Avancement et durée, en trames.
    at: f64,
    len: f64,
}

pub struct Deck {
    index: u8,
    sr: f64,
    track: Option<Box<LoadedTrack>>,
    reader: Reader,
    stretch: Stretch,
    feed: f64,
    lead: f64,
    need_seek: bool,
    path: Smoothed,
    feed_buf: Box<[Frame]>,
    planar: [Box<[f32]>; 2],

    pos: f64,
    playing: bool,
    preview: bool,
    preview_from: f64,
    motor: f64,
    inertia: [f32; 2],
    gate: Smoothed,
    seek_allowed: bool,
    seek_done: bool,
    tempo: f64,
    bend: f64,
    nudge: f64,
    rate: f64,
    glide: u32,
    reverse: bool,
    censor: bool,
    keylock: bool,
    key_shift: f32,
    transpose: f32,

    scratching: bool,
    scratch_pending: f64,

    lp: LoopRegion,
    saved_loop: Option<LoopRegion>,
    spin: Option<Spin>,
    slip: bool,
    diverged: bool,
    slip_pos: f64,
    holds: u8,

    quantize: bool,
    quant_step: f64,
    sync: SyncMode,
    align: bool,
    /// Saut demandé par l'utilisateur : on retombe sur le temps tout de suite, sans glisser.
    relock: bool,
    phase_offset: f64,
    sync_tempo: f64,
    /// Écart avec l'horloge maître, en temps dans la mesure (-2 à 2) ; NaN sans référence.
    phase: f64,
    pub leader: bool,

    cue: f64,
    hotcues: [Option<(f64, f64)>; NUM_HOTCUES],
    /// Augmente à chaque modification des hot cues, pour que l'application les enregistre.
    hotcue_version: u32,
    slicer_domain: f64,
    slicer_slice: f64,
    slice_active: Option<u8>,
    flip: Flip,

    dvs_mode: DvsMode,
    dvs: DvsReading,

    // Voie de mixage
    trim_db: f32,
    trim: Smoothed,
    eq: Isolator3,
    eq_gain: [f32; 3],
    eq_kill: u8,
    eq_s: [Smoothed; 3],
    color: ColorFx,
    pub channel: ChannelParams,
    stem_gain: [f32; NUM_STEMS],
    stem_mute: u8,
    stem_solo: u8,

    last_out: Frame,
    declick: Frame,
    jumped: bool,
    peak: [f32; 2],
    rms: f32,
    buffering: bool,
}

impl Deck {
    pub fn new(index: u8, sample_rate: u32) -> Self {
        let sr = sample_rate as f32;
        let stretch = Stretch::new(sample_rate).unwrap_or_else(|| panic!("initialisation du time-stretch impossible"));
        let cap = stretch.max_seek_length() + 2_048;
        let s = |v: f32| Smoothed::new(v, (sr * 0.008) as u32);
        let gate = Smoothed::new(0.0, (sr * 0.003) as u32);
        Self {
            index,
            sr: sample_rate as f64,
            track: None,
            reader: Reader::new(sr, cap),
            stretch,
            feed: 0.0,
            lead: 0.0,
            need_seek: true,
            path: Smoothed::new(0.0, (sr * 0.008) as u32),
            feed_buf: vec![[0.0; 2]; cap].into_boxed_slice(),
            planar: [vec![0.0; cap].into_boxed_slice(), vec![0.0; cap].into_boxed_slice()],
            pos: 0.0,
            playing: false,
            preview: false,
            preview_from: 0.0,
            motor: 0.0,
            inertia: [0.0, 0.0],
            gate,
            seek_allowed: true,
            seek_done: false,
            tempo: 1.0,
            bend: 0.0,
            nudge: 0.0,
            rate: 0.0,
            glide: 0,
            reverse: false,
            censor: false,
            keylock: true,
            key_shift: 0.0,
            transpose: 1.0,
            scratching: false,
            scratch_pending: 0.0,
            lp: LoopRegion::EMPTY,
            saved_loop: None,
            spin: None,
            slip: false,
            diverged: false,
            slip_pos: 0.0,
            holds: 0,
            quantize: true,
            quant_step: 1.0,
            sync: SyncMode::Off,
            align: false,
            relock: false,
            phase_offset: 0.0,
            sync_tempo: 1.0,
            phase: NONE,
            leader: false,
            cue: 0.0,
            hotcues: [None; NUM_HOTCUES],
            hotcue_version: 0,
            slicer_domain: 8.0,
            slicer_slice: 1.0,
            slice_active: None,
            flip: Flip {
                recording: false,
                playing: false,
                looped: false,
                start: 0.0,
                end: 0.0,
                events: [(0.0, 0.0); MAX_FLIP_EVENTS],
                len: 0,
                idx: 0,
            },
            dvs_mode: DvsMode::Internal,
            dvs: DvsReading::default(),
            trim_db: 0.0,
            trim: s(1.0),
            eq: Isolator3::new(sr),
            eq_gain: [1.0; 3],
            eq_kill: 0,
            eq_s: [s(1.0); 3],
            color: ColorFx {
                mode: ColorMode::Filter,
                value: Smoothed::new(0.0, (sr * 0.008) as u32),
                svf: [Svf::new(sr); 2],
                rng: Rng::new(99),
                tick: 0,
                hold: [0.0; 2],
                hold_count: 0.0,
                verb: Reverb::new(sr, 1.2),
                echo: vec![[0.0; 2]; (sr * 2.0) as usize].into_boxed_slice(),
                echo_pos: 0,
                tail: 0.0,
            },
            channel: ChannelParams { fader: s(1.0), pfl: s(0.0), side: CrossSide::Thru, cross_gain: s(1.0) },
            stem_gain: [1.0; NUM_STEMS],
            stem_mute: 0,
            stem_solo: 0,
            last_out: [0.0; 2],
            declick: [0.0; 2],
            jumped: false,
            peak: [0.0; 2],
            rms: 0.0,
            buffering: false,
        }
    }

    // ---- Chargement ----

    /// Installe un morceau et renvoie l'ancien, à libérer hors du thread audio.
    pub fn load(&mut self, track: Option<Box<LoadedTrack>>) -> Option<Box<LoadedTrack>> {
        let old = std::mem::replace(&mut self.track, track);
        self.playing = false;
        self.preview = false;
        self.motor = 0.0;
        self.rate = 0.0;
        self.gate.snap(0.0);
        self.lp = LoopRegion::EMPTY;
        self.saved_loop = None;
        self.holds = 0;
        self.diverged = false;
        self.scratching = false;
        self.spin = None;
        self.scratch_pending = 0.0;
        self.reverse = false;
        self.censor = false;
        self.bend = 0.0;
        self.nudge = 0.0;
        self.align = false;
        self.relock = false;
        self.phase_offset = 0.0;
        self.phase = NONE;
        self.key_shift = 0.0;
        self.slice_active = None;
        self.flip.recording = false;
        self.flip.playing = false;
        self.flip.len = 0;
        self.stem_gain = [1.0; NUM_STEMS];
        self.stem_mute = 0;
        self.stem_solo = 0;
        self.reader.set_stem_fx(StemFx::Off, self.sr as f32);
        self.reader.listen = StemListen::Auto;
        self.apply_stem_gains();
        self.hotcues = [None; NUM_HOTCUES];
        self.cue = 0.0;
        self.trim_db = 0.0;
        if let Some(t) = &self.track {
            self.hotcues = t.hotcues;
            self.cue = if t.cue_sec.is_finite() { t.cue_sec.max(0.0) * self.sr } else { 0.0 };
        }
        self.apply_trim();
        self.pos = self.cue;
        self.slip_pos = self.pos;
        self.mark_jump();
        old
    }

    pub fn set_grid(&mut self, grid: Option<Arc<BeatGrid>>) -> Option<Arc<BeatGrid>> {
        let t = self.track.as_mut()?;
        // Sync demandé avant la fin de l'analyse : il s'applique dès que la grille arrive.
        if t.grid.is_none() && grid.is_some() && self.sync == SyncMode::Smart && self.playing {
            self.align = true;
        }
        std::mem::replace(&mut t.grid, grid)
    }

    pub fn set_stems(&mut self, stems: Option<Arc<StemSet>>) -> Option<Arc<StemSet>> {
        self.track.as_mut().and_then(|t| std::mem::replace(&mut t.stems, stems))
    }

    pub fn set_flip(&mut self, seq: &FlipSeq) {
        self.flip.len = seq.events.len().min(MAX_FLIP_EVENTS);
        for (d, s) in self.flip.events.iter_mut().zip(&seq.events) {
            *d = (s.0 * self.sr, s.1 * self.sr);
        }
        self.flip.start = seq.start * self.sr;
        self.flip.end = seq.end * self.sr;
        self.flip.playing = false;
        self.flip.recording = false;
    }

    pub fn is_loaded(&self) -> bool {
        self.track.is_some()
    }

    pub fn is_playing(&self) -> bool {
        self.track.is_some() && (self.playing || self.preview)
    }

    pub fn load_id(&self) -> u64 {
        self.track.as_ref().map_or(0, |t| t.load_id)
    }

    pub fn fx_chain(&mut self) -> &mut FxChain {
        &mut self.reader.chain
    }

    // ---- Temps musical ----

    fn grid(&self) -> Option<&BeatGrid> {
        self.track.as_ref().and_then(|t| t.grid.as_deref())
    }

    fn local_bpm(&self) -> Option<f64> {
        self.grid().map(|g| g.bpm_at(self.pos / self.sr))
    }

    /// Position en temps, si une grille existe.
    pub fn beat(&self) -> Option<f64> {
        self.grid().map(|g| g.beat_at(self.pos / self.sr))
    }

    /// Temps donné aux autres decks. `None` pendant un scratch ou une boucle plus courte qu'un temps :
    /// l'horloge continue alors seule, au lieu de secouer ceux qui suivent.
    pub fn clock_beat(&self) -> Option<f64> {
        if self.scratching && !self.diverged {
            return None;
        }
        if self.diverged {
            return self.grid().map(|g| g.beat_at(self.slip_pos / self.sr));
        }
        if self.lp.active {
            let g = self.grid()?;
            let beats = g.beat_at(self.lp.end / self.sr) - g.beat_at(self.lp.start / self.sr);
            if (beats - beats.round()).abs() > 0.01 {
                return None;
            }
        }
        self.beat()
    }

    /// Réglage du fader de tempo, sans la synchro : 0 = vitesse d'origine.
    pub fn own_tempo(&self) -> f32 {
        (self.tempo - 1.0) as f32
    }

    pub fn synced(&self) -> bool {
        self.sync != SyncMode::Off
    }

    pub fn effective_bpm(&self) -> Option<f64> {
        self.local_bpm().map(|b| b * self.nominal_tempo())
    }

    fn nominal_tempo(&self) -> f64 {
        if self.sync != SyncMode::Off && !self.leader { self.sync_tempo } else { self.tempo }
    }

    fn snap(&self, frame: f64, step: f64) -> f64 {
        match self.grid() {
            Some(g) if self.quantize => g.snap(frame / self.sr, step) * self.sr,
            _ => frame,
        }
    }

    /// Longueur en trames de `beats` temps à partir de `from`.
    fn beats_to_frames(&self, from: f64, beats: f64) -> f64 {
        match self.grid() {
            Some(g) => {
                let s = from / self.sr;
                (g.pos_at(g.beat_at(s) + beats) - s) * self.sr
            }
            None => beats * 0.5 * self.sr,
        }
    }

    // ---- Sauts et slip ----

    fn mark_jump(&mut self) {
        self.need_seek = true;
        self.jumped = true;
    }

    fn jump(&mut self, to: f64) {
        if !to.is_finite() {
            return;
        }
        let max = self.track.as_ref().map_or(0.0, |t| t.audio.len() as f64);
        self.pos = to.clamp(-60.0 * self.sr, max);
        self.mark_jump();
        if !self.is_playing() && !self.scratching && self.motor == 0.0 {
            // À l'arrêt, rien ne doit être lu après le saut : le fondu de 1,2 ms est assuré par `declick`.
            self.gate.snap(0.0);
        }
        if !self.diverged {
            self.slip_pos = self.pos;
        }
    }

    /// Saut déclenché par l'utilisateur : enregistré dans la séquence Flip.
    fn perform_jump(&mut self, to: f64) {
        if self.flip.recording && self.flip.len < MAX_FLIP_EVENTS {
            self.flip.events[self.flip.len] = (self.pos, to);
            self.flip.len += 1;
        }
        self.jump(to);
        self.relock = self.sync == SyncMode::Smart && self.is_playing();
    }

    /// Saut vers `target` en gardant la phase courante si la quantification est active.
    fn quantized_target(&self, target: f64) -> f64 {
        let Some(g) = self.grid().filter(|_| self.quantize && self.is_playing()) else { return target };
        let step = self.quant_step.min(4.0);
        let b = g.beat_at(self.pos / self.sr);
        let phase = b - (b / step).round() * step;
        target + phase * 60.0 / g.bpm_at(target / self.sr) * self.sr
    }

    fn hold(&mut self, bit: u8, always: bool) {
        if self.slip || always {
            if !self.diverged {
                self.diverged = true;
                self.slip_pos = self.pos;
            }
            self.holds |= bit;
        }
    }

    fn release_hold(&mut self, bit: u8) {
        if self.holds & bit == 0 {
            return;
        }
        self.holds &= !bit;
        if self.holds == 0 && self.diverged {
            self.diverged = false;
            let back = self.slip_pos;
            self.jump(back);
        }
    }

    /// Une boucle part du morceau et le dépasse de dix minutes au plus. Une commande abîmée
    /// enverrait sinon la lecture à l'envers à une position qui n'existe pas.
    fn loop_fits(&self, start: f64, end: f64) -> bool {
        let len = self.track.as_ref().map_or(0.0, |t| t.audio.len() as f64);
        (-60.0 * self.sr..=len).contains(&start) && end >= start && end <= len + 600.0 * self.sr
    }

    fn set_loop(&mut self, start: f64, end: f64, active: bool) {
        if !self.loop_fits(start, end) || end - start < 32.0 {
            return;
        }
        self.lp = LoopRegion { active, start, end };
        if active {
            self.hold(HOLD_LOOP, false);
            if self.pos >= end {
                let p = start + (self.pos - end) % (end - start);
                self.jump(p);
            } else {
                // Le time-stretch a déjà lu au-delà de la position entendue.
                self.need_seek = true;
            }
        }
    }

    fn exit_loop(&mut self) {
        if self.lp.active {
            self.lp.active = false;
            self.need_seek = true;
            self.release_hold(HOLD_LOOP);
        }
    }

    fn temp_loop(&mut self, start: f64, len: f64) {
        if !self.loop_fits(start, start + len.max(64.0)) {
            return;
        }
        if self.saved_loop.is_none() {
            self.saved_loop = Some(self.lp);
        }
        self.lp = LoopRegion { active: true, start, end: start + len.max(64.0) };
        self.need_seek = true;
    }

    fn end_temp_loop(&mut self) {
        if let Some(l) = self.saved_loop.take() {
            self.lp = l;
            self.need_seek = true;
        }
    }

    fn start_play(&mut self) {
        if self.track.is_none() {
            return;
        }
        let was = self.is_playing();
        self.playing = true;
        self.preview = false;
        if !was {
            if self.at_end() {
                let c = self.cue;
                self.jump(c);
            }
            self.align = self.sync == SyncMode::Smart;
            self.phase_offset = 0.0;
            self.need_seek = true;
        }
    }

    fn at_end(&self) -> bool {
        self.track.as_ref().is_some_and(|t| t.audio.is_complete() && self.pos >= t.audio.len() as f64 - 1.0)
    }

    // ---- Commandes ----

    pub fn command(&mut self, cmd: DeckCmd, events: &mut dyn FnMut(RtEvent)) {
        use DeckCmd::*;
        let sr = self.sr;
        let takes_over = matches!(
            cmd,
            Play | Pause
                | TogglePlay
                | CueDown
                | Seek { .. }
                | SeekBy { .. }
                | ScratchBegin
                | HotcuePress { .. }
                | CueLoop { .. }
                | PitchPlay { .. }
                | LoopToggle
                | LoopSet { .. }
                | RollBegin { .. }
                | BeatJump { .. }
                | SlicerPress { .. }
                | CensorBegin
        );
        if takes_over && self.spin.take().is_some() {
            self.release_hold(HOLD_SPIN);
        }
        match cmd {
            Play => self.start_play(),
            Pause => {
                self.playing = false;
                self.preview = false;
            }
            TogglePlay => {
                if self.playing {
                    self.playing = false;
                } else {
                    self.start_play();
                }
            }
            CueDown => {
                if self.track.is_none() {
                    return;
                }
                if self.playing {
                    self.playing = false;
                    self.motor = 0.0;
                    self.exit_loop();
                    let c = self.cue;
                    self.jump(c);
                } else if (self.pos - self.cue).abs() < sr * 0.02 {
                    self.preview = true;
                    self.preview_from = self.cue;
                    self.align = false;
                    let c = self.cue;
                    self.jump(c);
                } else {
                    let p = self.snap(self.pos, self.quant_step.min(1.0));
                    self.cue = p.max(0.0);
                    let c = self.cue;
                    self.jump(c);
                }
            }
            CueUp => self.end_preview(),
            SetCuePoint { sec } => {
                if sec.is_finite() {
                    self.cue = sec.max(0.0) * sr;
                }
            }
            Seek { sec } => {
                if sec.is_finite() {
                    let to = self.quantized_target(sec.max(0.0) * sr);
                    self.perform_jump(to);
                }
            }
            SeekBy { sec } => {
                if sec.is_finite() {
                    self.perform_jump((self.pos + sec * sr).max(0.0));
                }
            }
            AdjustTempo { delta, range } => {
                if delta.is_finite() && range.is_finite() {
                    let r = range.clamp(0.0, 1.0);
                    self.tempo = 1.0 + (self.tempo - 1.0 + delta).clamp(-r, r);
                }
            }
            SetTempo { value } => {
                if value.is_finite() {
                    self.tempo = (1.0 + value.clamp(-1.0, 1.0)).max(0.0);
                }
            }
            Bend { value } => self.bend = if value.is_finite() { value.clamp(-0.5, 0.5) } else { 0.0 },
            Nudge { beats } => {
                if beats.is_finite() {
                    let b = beats.clamp(-1.0, 1.0);
                    self.nudge += self.beats_to_frames(self.pos, b);
                    if self.sync == SyncMode::Smart && !self.leader {
                        self.phase_offset -= b;
                    }
                }
            }
            ScratchBegin => {
                if self.track.is_some() && !self.scratching {
                    self.hold(HOLD_SCRATCH, false);
                    self.scratching = true;
                    self.scratch_pending = 0.0;
                }
            }
            ScratchMove { sec } => {
                if self.scratching && sec.is_finite() {
                    self.scratch_pending += sec.clamp(-2.0, 2.0) * sr;
                }
            }
            ScratchEnd => {
                if self.scratching {
                    self.scratching = false;
                    self.glide = (sr * 0.06) as u32;
                    self.release_hold(HOLD_SCRATCH);
                    if self.sync == SyncMode::Smart && self.playing && !self.slip {
                        self.align = true;
                    }
                }
            }
            SetKeylock { on } => self.keylock = on,
            SetKeyShift { semitones } => {
                if semitones.is_finite() {
                    self.key_shift = semitones.clamp(-12.0, 12.0);
                }
            }
            SetSync { mode } => {
                if mode == SyncMode::Off && self.sync != SyncMode::Off {
                    // La vitesse courante est conservée : pas de saut de tempo en quittant la synchro.
                    self.tempo = self.nominal_tempo();
                } else if self.sync == SyncMode::Off {
                    // Sans référence, le deck garde sa vitesse au lieu de reprendre celle d'une synchro passée.
                    self.sync_tempo = self.tempo;
                }
                self.sync = mode;
                self.phase_offset = 0.0;
                self.align = mode == SyncMode::Smart && self.playing;
            }
            SetLeader => {}
            SetQuantize { on } => self.quantize = on,
            SetQuantizeStep { beats } => {
                if beats.is_finite() {
                    self.quant_step = beats.clamp(1.0 / 16.0, 16.0);
                }
            }
            SetSlip { on } => {
                self.slip = on;
                if !on && self.diverged && self.holds & (HOLD_ROLL | HOLD_CENSOR | HOLD_SLICER) == 0 {
                    self.diverged = false;
                    self.holds = 0;
                }
            }
            HotcueSet { index } => {
                let i = index as usize;
                if i < NUM_HOTCUES && self.track.is_some() {
                    self.hotcues[i] = Some(if self.lp.active {
                        (self.lp.start / sr, self.lp.len() / sr)
                    } else {
                        (self.snap(self.pos, self.quant_step.min(1.0)).max(0.0) / sr, 0.0)
                    });
                    self.hotcue_version = self.hotcue_version.wrapping_add(1);
                }
            }
            HotcueAssign { index, sec, loop_sec } => {
                if (index as usize) < NUM_HOTCUES && sec.is_finite() && loop_sec.is_finite() {
                    self.hotcues[index as usize] = Some((sec.max(0.0), loop_sec.clamp(0.0, 600.0)));
                    self.hotcue_version = self.hotcue_version.wrapping_add(1);
                }
            }
            HotcueClear { index } => {
                if (index as usize) < NUM_HOTCUES {
                    self.hotcues[index as usize] = None;
                    self.hotcue_version = self.hotcue_version.wrapping_add(1);
                }
            }
            HotcuePress { index } => self.press_hotcue(index, None, None, events),
            CueLoop { index, beats } => {
                let beats = if beats.is_finite() { beats.clamp(1.0 / 32.0, 64.0) } else { 4.0 };
                self.press_hotcue(index, None, Some(beats), events);
            }
            PitchPlay { index, semitones } => self.press_hotcue(index, Some(semitones), None, events),
            HotcueRelease { .. } => {
                self.end_preview();
                self.release_hold(HOLD_CUE);
            }
            LoopIn => {
                let p = self.snap(self.pos, self.quant_step.min(1.0));
                self.exit_loop();
                self.lp = LoopRegion { active: false, start: p, end: p };
            }
            LoopOut => {
                let p = self.snap(self.pos, self.quant_step.min(1.0));
                let s = self.lp.start;
                self.set_loop(s, p, true);
            }
            LoopToggle => {
                if self.lp.active {
                    self.exit_loop();
                } else if self.lp.defined() {
                    let l = self.lp;
                    if self.pos < l.start || self.pos >= l.end {
                        let to = l.start;
                        self.jump(to);
                    }
                    self.set_loop(l.start, l.end, true);
                }
            }
            LoopExit => self.exit_loop(),
            AutoLoop { beats } => {
                if !(beats.is_finite() && beats > 0.0) || self.track.is_none() {
                    return;
                }
                let beats = beats.clamp(1.0 / 32.0, 64.0);
                let cur = self.beats_to_frames(self.lp.start, beats);
                if self.lp.active && (cur - self.lp.len()).abs() < 32.0 {
                    self.exit_loop();
                } else if self.lp.active {
                    let s = self.lp.start;
                    self.resize_loop(s, beats);
                } else {
                    let s = self.snap(self.pos, self.quant_step.min(beats).min(1.0));
                    let len = self.beats_to_frames(s, beats);
                    self.set_loop(s, s + len, true);
                }
            }
            LoopScale { factor } => {
                if factor.is_finite() && factor > 0.0 && self.lp.defined() {
                    let len = (self.lp.len() * factor).clamp(sr * 0.005, sr * 120.0);
                    let (s, a) = (self.lp.start, self.lp.active);
                    self.fit_into(s, len, a);
                }
            }
            LoopMove { beats } => {
                if beats.is_finite() && self.lp.defined() {
                    self.move_loop(beats.clamp(-128.0, 128.0));
                }
            }
            LoopSet { start_sec, end_sec, active } => {
                let (start, end) = (start_sec * sr, end_sec * sr);
                if start >= 0.0 && self.loop_fits(start, end) {
                    if active && !(start..end).contains(&self.pos) {
                        self.perform_jump(start);
                    }
                    self.set_loop(start, end, active);
                }
            }
            RollBegin { beats } => {
                if beats.is_finite() && beats > 0.0 && self.track.is_some() {
                    self.hold(HOLD_ROLL, true);
                    let beats = beats.clamp(1.0 / 32.0, 32.0);
                    let base =
                        if self.saved_loop.is_some() { self.lp.start } else { self.snap(self.pos, beats.min(1.0)) };
                    let len = self.beats_to_frames(base, beats);
                    self.temp_loop(base, len);
                    if self.pos >= self.lp.end {
                        let p = self.lp.start + (self.pos - self.lp.start) % self.lp.len();
                        self.jump(p);
                    }
                }
            }
            RollEnd => {
                self.end_temp_loop();
                self.release_hold(HOLD_ROLL);
            }
            BeatJump { beats } => {
                if !beats.is_finite() || self.track.is_none() {
                    return;
                }
                let beats = beats.clamp(-512.0, 512.0);
                if self.lp.active {
                    self.move_loop(beats);
                } else {
                    let d = self.beats_to_frames(self.pos, beats);
                    let to = self.pos + d;
                    self.perform_jump(to);
                }
            }
            SetSlicer { domain_beats, slice_beats } => {
                if domain_beats.is_finite() && slice_beats.is_finite() {
                    self.slicer_domain = domain_beats.clamp(1.0, 64.0);
                    self.slicer_slice = slice_beats.clamp(1.0 / 16.0, 8.0);
                }
            }
            SlicerPress { index } => {
                if self.grid().is_none() || index >= 8 {
                    return;
                }
                self.hold(HOLD_SLICER, true);
                let (domain, slice) = (self.slicer_domain, self.slicer_slice);
                let from = self.slip_pos / sr;
                let Some(g) = self.grid() else { return };
                let b = g.beat_at(from);
                let start_beat = (b / domain).floor() * domain + index as f64 * domain / 8.0;
                let s = g.pos_at(start_beat) * sr;
                let len = (g.pos_at(start_beat + slice) * sr) - s;
                let to = s + (b / slice).rem_euclid(1.0) * len;
                self.slice_active = Some(index);
                self.temp_loop(s, len);
                self.jump(to);
            }
            SlicerRelease => {
                self.slice_active = None;
                self.end_temp_loop();
                self.release_hold(HOLD_SLICER);
            }
            Spin { back, beats } => {
                if self.playing && beats.is_finite() && beats > 0.0 {
                    let bpm = self.grid().map_or(120.0, |g| g.bpm_at(self.pos / sr)) * self.nominal_tempo().max(0.05);
                    self.hold(HOLD_SPIN, false);
                    self.spin = Some(self::Spin { back, at: 0.0, len: beats.min(16.0) * 60.0 / bpm.max(40.0) * sr });
                }
            }
            CensorBegin => {
                self.hold(HOLD_CENSOR, true);
                self.censor = true;
            }
            CensorEnd => {
                self.censor = false;
                self.release_hold(HOLD_CENSOR);
            }
            SetReverse { on } => {
                self.reverse = on;
                if on {
                    self.hold(HOLD_REVERSE, false);
                } else {
                    self.release_hold(HOLD_REVERSE);
                }
            }
            SetInertia { start, stop } => {
                let c = |v: f32| if v.is_finite() { v.clamp(0.0, 10.0) } else { 0.0 };
                self.inertia = [c(start), c(stop)];
            }
            Trim { db } => {
                if db.is_finite() {
                    self.trim_db = db.clamp(-60.0, 18.0);
                    self.apply_trim();
                }
            }
            AutoGain { db } => {
                if let Some(t) = self.track.as_mut().filter(|_| db.is_finite()) {
                    t.gain_db = db.clamp(-24.0, 18.0);
                    self.apply_trim();
                }
            }
            Eq { band, gain } => {
                if band < 3 && gain.is_finite() {
                    self.eq_gain[band as usize] = gain.clamp(0.0, 4.0);
                    self.apply_eq();
                }
            }
            EqKill { band, on } => {
                if band < 3 {
                    self.eq_kill = if on { self.eq_kill | 1 << band } else { self.eq_kill & !(1 << band) };
                    self.apply_eq();
                }
            }
            Color { value } => {
                if value.is_finite() {
                    self.color.value.set(value.clamp(-1.0, 1.0));
                }
            }
            SetColorMode { mode } => self.color.mode = mode,
            Fader { value } => {
                if value.is_finite() {
                    self.channel.fader.set(value.clamp(0.0, 1.0));
                }
            }
            Cue { on } => self.channel.pfl.set(if on { 1.0 } else { 0.0 }),
            Assign { side } => self.channel.side = side,
            StemGain { stem, gain } => {
                if (stem as usize) < NUM_STEMS && gain.is_finite() {
                    self.stem_gain[stem as usize] = gain.clamp(0.0, 2.0);
                    self.apply_stem_gains();
                }
            }
            StemMute { stem, on } => {
                if (stem as usize) < NUM_STEMS {
                    self.stem_mute = if on { self.stem_mute | 1 << stem } else { self.stem_mute & !(1 << stem) };
                    self.apply_stem_gains();
                }
            }
            StemSolo { stem, on } => {
                if (stem as usize) < NUM_STEMS {
                    self.stem_solo = if on { self.stem_solo | 1 << stem } else { self.stem_solo & !(1 << stem) };
                    self.apply_stem_gains();
                }
            }
            StemEq { stem, band, gain } => {
                if (stem as usize) < NUM_STEMS && band < 3 && gain.is_finite() {
                    self.reader.eq_gain[stem as usize][band as usize].set(gain.clamp(0.0, 4.0));
                }
            }
            SetStemFx { fx } => self.reader.set_stem_fx(fx, sr as f32),
            SetStemListen { mode } => self.reader.listen = mode,
            StemFxMask { mask } => self.reader.chain_mask = mask & 0b11111,
            FlipRecord { on } => {
                if on && self.track.is_some() {
                    self.flip.playing = false;
                    self.flip.recording = true;
                    self.flip.len = 0;
                    self.flip.start = self.pos;
                } else if self.flip.recording {
                    self.flip.recording = false;
                    self.flip.end = self.pos;
                    for (i, (a, b)) in self.flip.events[..self.flip.len].iter().enumerate() {
                        events(RtEvent::FlipEvent { deck: self.index, index: i as u16, from: a / sr, to: b / sr });
                    }
                    events(RtEvent::FlipDone {
                        deck: self.index,
                        start: self.flip.start / sr,
                        end: self.flip.end / sr,
                        len: self.flip.len as u16,
                    });
                }
            }
            FlipPlay { on, looped } => {
                self.flip.looped = looped;
                self.flip.playing = on && self.flip.len > 0 && !self.flip.recording;
                if self.flip.playing {
                    self.flip.idx = 0;
                    let s = self.quantized_target(self.flip.start);
                    self.jump(s);
                }
            }
            FlipClear => {
                self.flip.playing = false;
                self.flip.recording = false;
                self.flip.len = 0;
            }
            SetDvs { mode } => {
                self.dvs_mode = mode;
                self.need_seek = true;
            }
        }
    }

    fn end_preview(&mut self) {
        if self.preview {
            self.preview = false;
            self.motor = 0.0;
            let c = self.preview_from;
            self.exit_loop();
            self.jump(c);
        }
    }

    fn press_hotcue(&mut self, index: u8, semis: Option<f32>, beats: Option<f64>, events: &mut dyn FnMut(RtEvent)) {
        let i = index as usize;
        if i >= NUM_HOTCUES || self.track.is_none() {
            return;
        }
        let Some((sec, loop_sec)) = self.hotcues[i] else {
            if semis.is_none() {
                self.command(DeckCmd::HotcueSet { index }, events);
            }
            return;
        };
        if let Some(s) = semis.filter(|s| s.is_finite()) {
            self.key_shift = s.clamp(-12.0, 12.0);
        }
        let target = sec * self.sr;
        let loop_sec = beats.map_or(loop_sec, |b| self.beats_to_frames(target, b) / self.sr);
        self.hold(HOLD_CUE, false);
        if self.lp.active {
            self.lp.active = false;
            self.holds &= !HOLD_LOOP;
        }
        if self.playing {
            let to = self.quantized_target(target);
            self.perform_jump(to);
        } else {
            self.preview = true;
            self.preview_from = target;
            self.align = false;
            self.jump(target);
        }
        if loop_sec > 0.0 {
            self.set_loop(target, target + loop_sec * self.sr, true);
        }
    }

    fn resize_loop(&mut self, start: f64, beats: f64) {
        let len = self.beats_to_frames(start, beats);
        let a = self.lp.active;
        self.fit_into(start, len, a);
    }

    fn fit_into(&mut self, start: f64, len: f64, active: bool) {
        if active && self.pos >= start + len && len > 0.0 && self.loop_fits(start, start + len) {
            let p = start + (self.pos - start) % len;
            self.lp = LoopRegion { active, start, end: start + len };
            self.jump(p);
        } else {
            self.set_loop(start, start + len, active);
        }
    }

    fn move_loop(&mut self, beats: f64) {
        let d = self.beats_to_frames(self.lp.start, beats);
        let l = self.lp;
        if l.start + d < 0.0 || !self.loop_fits(l.start + d, l.end + d) {
            return;
        }
        self.lp = LoopRegion { start: l.start + d, end: l.end + d, ..l };
        if l.active {
            let p = self.pos + d;
            self.jump(p);
        }
    }

    fn apply_trim(&mut self) {
        let auto = self.track.as_ref().map_or(0.0, |t| t.gain_db);
        self.trim.set(db_to_lin(self.trim_db + auto));
    }

    fn apply_eq(&mut self) {
        for b in 0..3 {
            self.eq_s[b].set(if self.eq_kill >> b & 1 == 1 { 0.0 } else { self.eq_gain[b] });
        }
    }

    fn apply_stem_gains(&mut self) {
        for s in 0..NUM_STEMS {
            let on = self.stem_mute >> s & 1 == 0 && (self.stem_solo == 0 || self.stem_solo >> s & 1 == 1);
            self.reader.gains[s].set(if on { self.stem_gain[s] } else { 0.0 });
        }
    }

    pub fn set_dvs_reading(&mut self, r: DvsReading) {
        self.dvs = r;
    }

    pub fn dvs_mode(&self) -> DvsMode {
        self.dvs_mode
    }

    // ---- Rendu ----

    fn update_sync(&mut self, r: &SyncRef) -> f64 {
        self.phase = NONE;
        let relock = std::mem::take(&mut self.relock);
        if self.leader || !r.valid || r.bpm <= 0.0 {
            return 0.0;
        }
        let Some(local) = self.local_bpm() else { return 0.0 };
        // Rapproche les tempos en acceptant demi et double temps.
        let mut mult = 1.0;
        while r.bpm * mult / local > std::f64::consts::SQRT_2 {
            mult *= 0.5;
        }
        while r.bpm * mult / local < std::f64::consts::FRAC_1_SQRT_2 {
            mult *= 2.0;
        }
        if self.sync != SyncMode::Off {
            self.sync_tempo = r.bpm * mult / local;
        }
        let Some(mine) = self.beat().filter(|_| r.live && self.is_playing()) else { return 0.0 };
        let err = r.beat - mine / mult;
        let bar = 4.0;
        self.phase = err - (err / bar).round() * bar;
        if self.sync != SyncMode::Smart || self.scratching || self.spin.is_some() || self.preview || self.diverged {
            return 0.0;
        }
        if self.align {
            self.align = false;
            self.shift_beats(self.phase * mult);
            return 0.0;
        }
        // Pousser le disque est un choix : on ne lutte pas contre la main, et le décalage obtenu reste.
        if self.bend != 0.0 {
            self.phase_offset = self.phase;
            return 0.0;
        }
        if self.lp.active {
            let beats = self.lp.len() / self.sr * local / 60.0;
            if (beats / mult - (beats / mult).round()).abs() > 0.01 {
                return 0.0;
            }
        }
        let err = err - self.phase_offset;
        let err = err - err.round();
        if relock && err.abs() > 0.02 && !self.lp.active {
            self.shift_beats(err * mult);
            return 0.0;
        }
        if err.abs() < 2e-4 {
            return 0.0;
        }
        let secs = err * 60.0 / r.bpm;
        (secs / 0.25).clamp(-0.06, 0.06)
    }

    /// Déplace la lecture de `beats` temps, pour retomber sur le maître.
    fn shift_beats(&mut self, beats: f64) {
        if beats.abs() <= 0.002 {
            return;
        }
        if let Some(to) = self.grid().map(|g| g.pos_at(g.beat_at(self.pos / self.sr) + beats) * self.sr) {
            self.jump(to);
        }
    }

    /// Calcule la vitesse de lecture du sous-bloc.
    fn next_rate(&mut self, n: usize, correction: f64) -> f64 {
        let nf = n as f64;
        if self.dvs_mode != DvsMode::Internal && self.dvs.quality > 0.2 {
            self.playing = self.dvs.speed.abs() > 0.02;
            self.motor = 1.0;
            if self.dvs_mode == DvsMode::Absolute {
                if let Some(p) = self.dvs.position {
                    let err = p * self.sr - self.pos;
                    if err.abs() > 0.15 * self.sr {
                        self.jump(p * self.sr);
                    } else {
                        return self.dvs.speed + (err / (0.4 * self.sr)).clamp(-0.02, 0.02);
                    }
                }
            }
            return self.dvs.speed;
        }
        let run = self.playing || self.preview;
        let (target, inertia) = if run { (1.0, self.inertia[0]) } else { (0.0, self.inertia[1]) };
        if inertia < 0.005 || self.preview {
            self.motor = target;
        } else {
            let step = nf / (inertia as f64 * self.sr);
            self.motor += (target - self.motor).clamp(-step, step);
        }
        if self.scratching {
            let a = 1.0 - (-nf / (0.010 * self.sr)).exp();
            let mv = self.scratch_pending * a;
            self.scratch_pending -= mv;
            return (mv / nf).clamp(-32.0, 32.0);
        }
        if let Some(s) = &mut self.spin {
            s.at += nf;
            let left = (1.0 - s.at / s.len).max(0.0);
            let (done, k) = (left == 0.0, if s.back { -SPIN_BACK * left.powf(1.5) } else { left });
            if done {
                self.spin = None;
                let resumes = self.diverged && self.holds & HOLD_SPIN != 0;
                self.release_hold(HOLD_SPIN);
                if !resumes || self.diverged {
                    self.playing = false;
                    self.motor = 0.0;
                    return 0.0;
                }
            } else {
                return self.nominal_tempo() * k;
            }
        }
        let dir = if self.reverse != self.censor { -1.0 } else { 1.0 };
        let mut rate = self.nominal_tempo() * self.motor * dir;
        if self.motor > 0.0 {
            rate += (self.bend + correction * dir) * self.motor;
        }
        if self.nudge != 0.0 {
            let a = 1.0 - (-nf / (0.045 * self.sr)).exp();
            let mv = (self.nudge * a).clamp(-0.6 * nf, 0.6 * nf);
            self.nudge -= mv;
            if self.nudge.abs() < 0.5 {
                self.nudge = 0.0;
            }
            rate += mv / nf;
        }
        if self.glide > 0 {
            self.glide = self.glide.saturating_sub(n as u32);
            let a = 1.0 - (-nf / (0.018 * self.sr)).exp();
            rate = self.rate + (rate - self.rate) * a;
        }
        rate
    }

    /// Autorise ou non un repositionnement du time-stretch dans le prochain sous-bloc.
    pub fn allow_seek(&mut self, ok: bool) {
        self.seek_allowed = ok;
    }

    /// Un repositionnement a-t-il eu lieu depuis le dernier appel ?
    pub fn take_seek_done(&mut self) -> bool {
        std::mem::take(&mut self.seek_done)
    }

    /// Produit `out.len()` (≤ [`MAX_BLOCK`]) trames avant effets et fader.
    pub fn render(&mut self, out: &mut [Frame], sync: &SyncRef, events: &mut dyn FnMut(RtEvent)) {
        let n = out.len();
        debug_assert!(n <= MAX_BLOCK);
        out.fill([0.0; 2]);
        if self.track.is_none() {
            self.decay_meters(n);
            return;
        }
        let correction = self.update_sync(sync);
        let rate = self.next_rate(n, correction);
        let ready = self.track.as_ref().is_some_and(|t| t.audio.is_ready_at(self.pos as isize));
        self.buffering = !ready && self.is_playing();

        // Portillon anti-clic : à l'arrêt, on laisse finir 3 ms de son avant de figer la position.
        let moving = self.scratching || rate != 0.0;
        let audible = (self.is_playing() || self.motor > 0.0 || self.scratching) && ready;
        self.gate.set(if audible { 1.0 } else { 0.0 });
        let fading = !audible && self.gate.value() > 0.0 && ready;
        let rate = if fading && rate == 0.0 { self.rate } else { rate };

        if (moving || fading) && ready {
            self.render_audio(out, rate, sync);
        }
        self.rate = rate;

        for f in out.iter_mut() {
            let g = self.gate.next();
            f[0] *= g;
            f[1] *= g;
        }
        self.apply_declick(out);

        if self.diverged && self.is_playing() {
            self.slip_pos += self.nominal_tempo() * n as f64;
        } else if !self.diverged {
            self.slip_pos = self.pos;
        }
        self.finish_block(events);
        self.channel_strip(out);
    }

    fn render_audio(&mut self, out: &mut [Frame], rate: f64, sync: &SyncRef) {
        let n = out.len();
        let r0 = if self.jumped { rate } else { self.rate };
        let steady = !self.scratching
            && self.spin.is_none()
            && self.motor >= 1.0
            && self.glide == 0
            && !self.reverse
            && !self.censor;
        let dvs_steady = self.dvs_mode == DvsMode::Internal || (self.dvs.speed - rate).abs() < 0.05;
        let shifted = self.key_shift != 0.0 || (self.keylock && (rate - 1.0).abs() > 1e-6);
        let mut use_stretch = steady && dvs_steady && shifted && (0.25..=3.0).contains(&rate);

        let was = self.path.value() > 0.0;
        if use_stretch && !was {
            self.need_seek = true;
        }
        if self.need_seek && !(use_stretch && self.seek_allowed) {
            // Un repositionnement coûte près d'une milliseconde. Si un autre deck vient d'en faire un
            // dans ce rappel, on lit en direct quelques trames au lieu de risquer un décrochage.
            self.path.snap(0.0);
            self.jumped |= was;
            use_stretch = false;
        }
        self.path.set(if use_stretch { 1.0 } else { 0.0 });
        let run_stretch =
            (use_stretch || self.path.value() > 0.0) && (0.05..=opendeck_stretch::MAX_RATE as f64).contains(&rate);
        let run_direct = !self.path.is_settled_at(1.0);

        let local_bpm = self.local_bpm().unwrap_or(if sync.bpm > 0.0 { sync.bpm } else { 120.0 });
        let beat = self.beat().unwrap_or(0.0);
        // Contexte rythmique dans le domaine source (avant time-stretch).
        let ctx = FxCtx { bpm: local_bpm as f32, beat, beats_per_sample: local_bpm / 60.0 / self.sr };

        let Some(track) = self.track.as_deref() else { return };
        let mut direct = [[0.0f32; 2]; MAX_BLOCK];
        let mut end = self.pos;
        if run_direct {
            end = self.reader.read(
                0,
                track,
                &self.lp,
                self.pos,
                r0,
                rate,
                &mut direct[..n],
                self.path.target() == 0.0 || !run_stretch,
                &ctx,
            );
        } else {
            // Même intégration de position que la voie directe.
            let dr = (rate - r0) / n as f64;
            let mut r = r0;
            for _ in 0..n {
                end = self.lp.wrap(end, end + r);
                r += dr;
            }
        }

        let mut wet_l = [0.0f32; MAX_BLOCK];
        let mut wet_r = [0.0f32; MAX_BLOCK];
        if run_stretch {
            let factor = 2f32.powf(self.key_shift / 12.0) * if self.keylock { 1.0 } else { rate as f32 };
            if (factor - self.transpose).abs() > 1e-4 {
                self.transpose = factor;
                self.stretch.set_transpose(factor, 8_000.0, self.sr as f32);
                self.stretch.set_formant(1.0, self.key_shift != 0.0);
            }
            let primary = self.path.target() == 1.0;
            let (inl, outl) = (self.stretch.input_latency() as f64, self.stretch.output_latency() as f64);
            if self.need_seek {
                // Le repositionnement change les phases du vocodeur : on masque la couture.
                self.jumped |= was;
                let len = self.stretch.seek_length(rate as f32).min(self.feed_buf.len());
                let from = self.pos.round();
                self.feed =
                    self.reader.read(1, track, &self.lp, from, 1.0, 1.0, &mut self.feed_buf[..len], false, &ctx);
                deinterleave(&self.feed_buf[..len], &mut self.planar);
                self.stretch.seek(&self.planar[0][..len], &self.planar[1][..len]);
                self.lead = len as f64 + from - self.pos;
                self.seek_done = true;
            }
            let adv = (r0 + rate) * 0.5 * n as f64;
            let target = inl + rate * outl;
            let want = adv + (target - self.lead) * 0.1;
            let k = (want.round().max(0.0) as usize).min(MAX_BLOCK * 8);
            self.feed =
                self.reader.read(1, track, &self.lp, self.feed, 1.0, 1.0, &mut self.feed_buf[..k], primary, &ctx);
            deinterleave(&self.feed_buf[..k], &mut self.planar);
            self.stretch.process(&self.planar[0][..k], &self.planar[1][..k], &mut wet_l[..n], &mut wet_r[..n]);
            self.lead += k as f64 - adv;
            self.need_seek = false;
        }

        for i in 0..n {
            let m = self.path.next();
            out[i] = if run_stretch {
                [direct[i][0] * (1.0 - m) + wet_l[i] * m, direct[i][1] * (1.0 - m) + wet_r[i] * m]
            } else {
                direct[i]
            };
        }
        self.pos = end;
    }

    /// Étale toute discontinuité due à un saut sur environ 3 ms.
    fn apply_declick(&mut self, out: &mut [Frame]) {
        if self.jumped {
            self.jumped = false;
            self.declick = [self.last_out[0] - out[0][0], self.last_out[1] - out[0][1]];
        }
        if self.declick != [0.0; 2] {
            let k = (-1.0 / (0.0012 * self.sr)).exp() as f32;
            for f in out.iter_mut() {
                f[0] += self.declick[0];
                f[1] += self.declick[1];
                self.declick[0] *= k;
                self.declick[1] *= k;
            }
            if self.declick[0].abs() + self.declick[1].abs() < 1e-6 {
                self.declick = [0.0; 2];
            }
        }
        self.last_out = out[out.len() - 1];
    }

    fn finish_block(&mut self, events: &mut dyn FnMut(RtEvent)) {
        // Séquence Flip
        if self.flip.playing && self.is_playing() {
            if self.flip.idx < self.flip.len {
                let (from, to) = self.flip.events[self.flip.idx];
                if self.pos >= from && self.pos < from + self.sr {
                    self.flip.idx += 1;
                    let over = self.pos - from;
                    self.jump(to + over);
                }
            } else if self.pos >= self.flip.end {
                if self.flip.looped && self.pos < self.flip.end + self.sr {
                    let over = self.pos - self.flip.end;
                    let s = self.flip.start;
                    self.flip.idx = 0;
                    self.jump(s + over);
                } else {
                    self.flip.playing = false;
                }
            }
        }
        // Fin et début du morceau
        if self.at_end() && self.rate > 0.0 && !self.scratching {
            if self.playing {
                events(RtEvent::TrackEnded { deck: self.index });
            }
            self.playing = false;
            self.preview = false;
            self.motor = 0.0;
            self.diverged = false;
            self.holds = 0;
        } else if self.pos < 0.0 && self.rate < 0.0 && !self.diverged && self.dvs_mode == DvsMode::Internal {
            self.pos = 0.0;
            if self.reverse {
                self.playing = false;
                self.motor = 0.0;
            }
        }
    }

    fn channel_strip(&mut self, out: &mut [Frame]) {
        let c = &mut self.color;
        let echo_len = c.echo.len();
        let mut pk = [0.0f32; 2];
        let mut e = 0.0f32;
        for f in out.iter_mut() {
            let g = self.trim.next();
            let eq = [self.eq_s[0].next(), self.eq_s[1].next(), self.eq_s[2].next()];
            let x = self.eq.process([sane(f[0]) * g, sane(f[1]) * g], eq);
            let v = c.value.next();
            let a = v.abs();
            c.tick += 1;
            let y = match c.mode {
                ColorMode::Filter => color_filter(&mut c.svf[0], x, v, 2.2, c.tick),
                ColorMode::Noise => {
                    let y = color_filter(&mut c.svf[0], x, v, 1.6, c.tick);
                    if a > 0.005 {
                        if c.tick & 15 == 0 {
                            c.svf[1].set(exp_freq(if v < 0.0 { 1.0 - a } else { a }, 200.0, 12_000.0), 2.5);
                        }
                        let nz = [c.rng.bipolar(), c.rng.bipolar()];
                        let nz = c.svf[1].process(nz, SvfMode::Band);
                        [y[0] + nz[0] * a * a * 0.35, y[1] + nz[1] * a * a * 0.35]
                    } else {
                        y
                    }
                }
                ColorMode::Crush => {
                    let y = color_filter(&mut c.svf[0], x, v * 0.6, 1.2, c.tick);
                    if a > 0.005 {
                        c.hold_count += 1.0;
                        let step = 1.0 + a * a * 24.0;
                        if c.hold_count >= step {
                            c.hold_count -= step;
                            let q = 2f32.powf(12.0 - a * 9.0);
                            c.hold = [(y[0] * q).round() / q, (y[1] * q).round() / q];
                        }
                        let m = (a * 4.0).min(1.0);
                        [y[0] + (c.hold[0] - y[0]) * m, y[1] + (c.hold[1] - y[1]) * m]
                    } else {
                        y
                    }
                }
                ColorMode::Space | ColorMode::DubEcho => {
                    let y = color_filter(&mut c.svf[0], x, v, 1.2, c.tick);
                    let send = if a > 0.005 { a } else { 0.0 };
                    if send > 0.0 || c.tail > 1e-5 {
                        let w = if c.mode == ColorMode::Space {
                            c.verb.feedback = 0.9;
                            c.verb.process([y[0] * send, y[1] * send])
                        } else {
                            let d = (self.sr * 0.35) as usize % echo_len;
                            let r = c.echo[(c.echo_pos + echo_len - d) % echo_len];
                            c.echo[c.echo_pos] =
                                [(y[0] * send + r[0] * 0.65).tanh(), (y[1] * send + r[1] * 0.65).tanh()];
                            c.echo_pos = (c.echo_pos + 1) % echo_len;
                            r
                        };
                        c.tail = (c.tail * 0.9999).max(w[0].abs()).max(w[1].abs());
                        [y[0] * (1.0 - send * 0.5) + w[0], y[1] * (1.0 - send * 0.5) + w[1]]
                    } else {
                        y
                    }
                }
            };
            *f = [sane(y[0]), sane(y[1])];
            pk = [pk[0].max(f[0].abs()), pk[1].max(f[1].abs())];
            e += f[0] * f[0] + f[1] * f[1];
        }
        self.decay_meters(out.len());
        self.peak = [self.peak[0].max(pk[0]), self.peak[1].max(pk[1])];
        self.rms += (e / (2 * out.len()) as f32 - self.rms) * 0.03;
    }

    fn decay_meters(&mut self, n: usize) {
        let k = (-(n as f32) / (0.25 * self.sr as f32)).exp();
        self.peak = [self.peak[0] * k, self.peak[1] * k];
        if self.track.is_none() {
            self.rms *= k;
        }
    }

    /// Copie l'état visible vers l'interface.
    pub fn publish(&self, s: &DeckShared) {
        let sr = self.sr;
        s.load_id.store(self.load_id(), Relaxed);
        s.playing.store(self.is_playing(), Relaxed);
        s.scratching.store(self.scratching, Relaxed);
        s.position.set(self.pos / sr);
        s.slip_position.set(if self.diverged { self.slip_pos / sr } else { NONE });
        s.duration.set(self.track.as_ref().map_or(0.0, |t| t.audio.len() as f64 / sr));
        s.rate.set(self.rate);
        s.tempo.set(self.nominal_tempo());
        s.bpm.set(self.effective_bpm().unwrap_or(0.0));
        s.beat.set(self.beat().unwrap_or(0.0));
        s.sync.store(self.sync as u8, Relaxed);
        s.is_leader.store(self.leader, Relaxed);
        s.phase.set(self.phase);
        s.keylock.store(self.keylock, Relaxed);
        s.key_shift.set(self.key_shift);
        s.quantize.store(self.quantize, Relaxed);
        s.slip.store(self.slip, Relaxed);
        s.reverse.store(self.reverse != self.censor, Relaxed);
        s.loop_active.store(self.lp.active, Relaxed);
        let has = self.lp.defined();
        s.loop_in.set(if has { self.lp.start / sr } else { NONE });
        s.loop_out.set(if has { self.lp.end / sr } else { NONE });
        s.cue_point.set(self.cue / sr);
        for i in 0..NUM_HOTCUES {
            let (p, l) = self.hotcues[i].unwrap_or((NONE, 0.0));
            s.hotcues[i].set(p);
            s.hotcue_loops[i].set(l);
        }
        // Publié en dernier : qui voit la nouvelle version voit aussi les nouveaux points.
        s.hotcue_version.store(self.hotcue_version, Release);
        s.peak[0].set(self.peak[0]);
        s.peak[1].set(self.peak[1]);
        s.rms.set(self.rms.max(0.0).sqrt());
        s.pfl.store(self.channel.pfl.target() > 0.5, Relaxed);
        s.fader.set(self.channel.fader.target());
        s.trim_db.set(self.trim_db);
        s.auto_gain_db.set(self.track.as_ref().map_or(0.0, |t| t.gain_db));
        for b in 0..3 {
            s.eq[b].set(self.eq_gain[b]);
        }
        s.eq_kill.store(self.eq_kill, Relaxed);
        s.color.set(self.color.value.target());
        s.color_mode.store(self.color.mode as u8, Relaxed);
        s.assign.store(self.channel.side as u8, Relaxed);
        for i in 0..NUM_STEMS {
            s.stem_gains[i].set(self.stem_gain[i]);
        }
        s.stem_mutes.store(self.stem_mute, Relaxed);
        s.stem_solos.store(self.stem_solo, Relaxed);
        s.stem_fx.store(self.reader.fx as u8, Relaxed);
        s.stem_listen.store(self.reader.listen as u8, Relaxed);
        s.stems_loaded.store(self.track.as_ref().is_some_and(|t| t.stems.is_some()), Relaxed);
        s.buffering.store(self.buffering, Relaxed);
        s.flip_recording.store(self.flip.recording, Relaxed);
        s.flip_playing.store(self.flip.playing, Relaxed);
        s.flip_len.store(self.flip.len as u32, Relaxed);
        s.dvs_mode.store(self.dvs_mode as u8, Relaxed);
        s.dvs_quality.set(self.dvs.quality);
        s.dvs_speed.set(self.dvs.speed as f32);
        s.slicer_slice.store(self.slice_active.map_or(0, |i| i + 1), Relaxed);
        s.stretching.store(self.path.target() > 0.5, Relaxed);
    }
}

#[inline]
fn deinterleave(src: &[Frame], dst: &mut [Box<[f32]>; 2]) {
    let [l, r] = dst;
    for ((f, l), r) in src.iter().zip(l.iter_mut()).zip(r.iter_mut()) {
        *l = f[0];
        *r = f[1];
    }
}

impl Deck {
    /// Devient maître (ou cesse de l'être) sans changer de vitesse.
    pub fn set_leader(&mut self, on: bool) {
        if on && !self.leader {
            self.tempo = self.nominal_tempo();
        }
        self.leader = on;
    }
}
