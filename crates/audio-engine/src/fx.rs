//! Rack d'effets : 32 algorithmes, 64 préréglages, chaînes de 3 emplacements par bus.
//!
//! Chaque emplacement réserve sa mémoire à la création ; changer d'effet ne fait que remettre
//! les états à zéro, sans allocation.

use serde::{Deserialize, Serialize};

use crate::Frame;
use crate::commands::PAD_FX;
use crate::dsp::filter::exp_freq;
use crate::dsp::reverb::Reverb;
use crate::dsp::{Biquad, BiquadCoef, Isolator3, Smoothed, Svf, SvfMode, sane_frame, soft_clip};
use crate::synth::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FxKind {
    #[default]
    None,
    LowPass,
    HighPass,
    BandPass,
    ColorFilter,
    AutoFilter,
    Isolator,
    Echo,
    TapeEcho,
    PingPong,
    Delay,
    EchoOut,
    Reverb,
    Hall,
    Shimmer,
    ReverbDrop,
    Flanger,
    Phaser,
    Chorus,
    Bitcrusher,
    Gate,
    TranceGate,
    PitchShift,
    BeatMasher,
    ReverseRoll,
    NoiseRiser,
    VinylBrake,
    Backspin,
    Distortion,
    Saturation,
    RingMod,
    AutoPan,
    Tremolo,
    CombResonator,
}

/// Réglage complet d'un emplacement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FxSetup {
    pub kind: FxKind,
    /// Trois paramètres normalisés 0..1, voir [`param_names`].
    pub params: [f32; 3],
    pub wet: f32,
    /// Division rythmique en temps.
    pub beats: f32,
}

/// Noms des trois paramètres (clés d'interface).
pub fn param_names(kind: FxKind) -> [&'static str; 3] {
    use FxKind::*;
    match kind {
        None => ["", "", ""],
        LowPass | HighPass | BandPass => ["cutoff", "resonance", "drive"],
        ColorFilter => ["sweep", "resonance", "drive"],
        AutoFilter => ["center", "resonance", "depth"],
        Isolator => ["low", "mid", "high"],
        Echo | Delay | EchoOut => ["feedback", "tone", "spread"],
        TapeEcho => ["feedback", "tone", "wow"],
        PingPong => ["feedback", "tone", "width"],
        Reverb | Hall => ["decay", "damping", "tone"],
        Shimmer => ["decay", "damping", "octave"],
        ReverbDrop => ["decay", "sweep", "freeze"],
        Flanger => ["depth", "feedback", "offset"],
        Phaser => ["depth", "feedback", "center"],
        Chorus => ["depth", "rate", "width"],
        Bitcrusher => ["bits", "downsample", "tone"],
        Gate => ["duty", "attack", "depth"],
        TranceGate => ["pattern", "attack", "depth"],
        PitchShift => ["pitch", "grain", "feedback"],
        BeatMasher => ["length", "pitch", "fade"],
        ReverseRoll => ["length", "tone", "fade"],
        NoiseRiser => ["sweep", "resonance", "color"],
        VinylBrake => ["time", "tone", "curve"],
        Backspin => ["speed", "tone", "curve"],
        Distortion => ["drive", "tone", "bias"],
        Saturation => ["drive", "tone", "warmth"],
        RingMod => ["frequency", "lfo", "tone"],
        AutoPan => ["width", "shape", "phase"],
        Tremolo => ["depth", "shape", "phase"],
        CombResonator => ["pitch", "feedback", "tone"],
    }
}

/// Préréglage d'usine.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FxPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub setup: FxSetup,
}

macro_rules! presets {
    ($(($id:literal, $name:literal, $cat:literal, $kind:ident, [$a:literal, $b:literal, $c:literal], $wet:literal, $beats:literal)),* $(,)?) => {
        &[$(FxPreset { id: $id, name: $name, category: $cat,
            setup: FxSetup { kind: FxKind::$kind, params: [$a, $b, $c], wet: $wet, beats: $beats } }),*]
    };
}

pub const PRESETS: &[FxPreset] = presets![
    ("lpf", "Low Pass", "filter", LowPass, [0.55, 0.3, 0.0], 1.0, 1.0),
    ("lpf-res", "Low Pass Resonant", "filter", LowPass, [0.45, 0.75, 0.1], 1.0, 1.0),
    ("lpf-deep", "Deep Under Water", "filter", LowPass, [0.28, 0.2, 0.2], 1.0, 1.0),
    ("hpf", "High Pass", "filter", HighPass, [0.45, 0.3, 0.0], 1.0, 1.0),
    ("hpf-res", "High Pass Resonant", "filter", HighPass, [0.4, 0.75, 0.1], 1.0, 1.0),
    ("bpf", "Band Pass", "filter", BandPass, [0.55, 0.4, 0.0], 1.0, 1.0),
    ("bpf-phone", "Telephone", "filter", BandPass, [0.62, 0.55, 0.5], 1.0, 1.0),
    ("color", "Color Filter", "filter", ColorFilter, [0.5, 0.45, 0.0], 1.0, 1.0),
    ("autofilter", "Auto Filter 1/1", "filter", AutoFilter, [0.55, 0.55, 0.6], 1.0, 4.0),
    ("wobble", "Wobble 1/4", "filter", AutoFilter, [0.4, 0.7, 0.8], 1.0, 1.0),
    ("iso-bass", "Isolator Bass Only", "filter", Isolator, [0.5, 0.0, 0.0], 1.0, 1.0),
    ("iso-nobass", "Isolator No Bass", "filter", Isolator, [0.0, 0.5, 0.5], 1.0, 1.0),
    ("echo-1", "Echo 1/1", "delay", Echo, [0.55, 0.6, 0.2], 0.5, 1.0),
    ("echo-12", "Echo 1/2", "delay", Echo, [0.55, 0.6, 0.2], 0.5, 0.5),
    ("echo-34", "Echo 3/4", "delay", Echo, [0.6, 0.55, 0.3], 0.5, 0.75),
    ("dub-echo", "Dub Echo", "delay", TapeEcho, [0.75, 0.35, 0.4], 0.5, 0.75),
    ("tape-echo", "Tape Echo", "delay", TapeEcho, [0.6, 0.5, 0.3], 0.5, 0.5),
    ("pingpong", "Ping Pong", "delay", PingPong, [0.6, 0.6, 1.0], 0.5, 0.5),
    ("pingpong-34", "Ping Pong 3/4", "delay", PingPong, [0.65, 0.5, 1.0], 0.5, 0.75),
    ("slapback", "Slapback", "delay", Delay, [0.1, 0.7, 0.1], 0.4, 0.125),
    ("long-delay", "Long Delay 2/1", "delay", Delay, [0.5, 0.5, 0.2], 0.5, 2.0),
    ("echo-out", "Echo Out", "delay", EchoOut, [0.8, 0.5, 0.2], 1.0, 1.0),
    ("echo-out-34", "Echo Out 3/4", "delay", EchoOut, [0.82, 0.45, 0.3], 1.0, 0.75),
    ("reverb", "Reverb", "reverb", Reverb, [0.55, 0.35, 0.5], 0.4, 1.0),
    ("reverb-plate", "Bright Plate", "reverb", Reverb, [0.45, 0.1, 0.8], 0.35, 1.0),
    ("hall", "Hall", "reverb", Hall, [0.75, 0.35, 0.5], 0.45, 1.0),
    ("cathedral", "Cathedral", "reverb", Hall, [0.95, 0.25, 0.4], 0.5, 1.0),
    ("shimmer", "Shimmer", "reverb", Shimmer, [0.85, 0.2, 0.6], 0.5, 1.0),
    ("epic-drop", "Epic Reverb Drop", "reverb", ReverbDrop, [0.9, 0.5, 0.0], 0.8, 8.0),
    ("freeze", "Reverb Freeze", "reverb", ReverbDrop, [0.95, 0.2, 1.0], 0.9, 8.0),
    ("flanger", "Flanger", "modulation", Flanger, [0.6, 0.6, 0.3], 0.5, 4.0),
    ("jet", "Jet Flanger", "modulation", Flanger, [0.9, 0.85, 0.1], 0.5, 16.0),
    ("phaser", "Phaser", "modulation", Phaser, [0.7, 0.6, 0.5], 0.5, 4.0),
    ("phaser-slow", "Slow Phaser", "modulation", Phaser, [0.9, 0.7, 0.4], 0.5, 16.0),
    ("chorus", "Chorus", "modulation", Chorus, [0.5, 0.3, 1.0], 0.5, 1.0),
    ("ensemble", "Ensemble", "modulation", Chorus, [0.8, 0.5, 1.0], 0.6, 1.0),
    ("autopan", "Auto Pan 1/2", "modulation", AutoPan, [0.8, 0.2, 0.0], 1.0, 2.0),
    ("tremolo", "Tremolo 1/8", "modulation", Tremolo, [0.8, 0.3, 0.0], 1.0, 0.5),
    ("ringmod", "Ring Mod", "modulation", RingMod, [0.4, 0.0, 0.6], 0.5, 1.0),
    ("robot", "Robot", "modulation", RingMod, [0.15, 0.1, 0.7], 0.8, 1.0),
    ("comb", "Comb Resonator", "modulation", CombResonator, [0.5, 0.8, 0.5], 0.5, 1.0),
    ("bitcrusher", "Bitcrusher", "distortion", Bitcrusher, [0.5, 0.4, 0.8], 0.8, 1.0),
    ("8bit", "8-Bit Console", "distortion", Bitcrusher, [0.35, 0.65, 1.0], 1.0, 1.0),
    ("distortion", "Distortion", "distortion", Distortion, [0.5, 0.6, 0.0], 0.7, 1.0),
    ("fuzz", "Fuzz", "distortion", Distortion, [0.85, 0.45, 0.4], 0.6, 1.0),
    ("saturation", "Warm Saturation", "distortion", Saturation, [0.4, 0.6, 0.6], 1.0, 1.0),
    ("tube", "Tube Drive", "distortion", Saturation, [0.7, 0.5, 0.8], 1.0, 1.0),
    ("gate-18", "Gate 1/8", "rhythm", Gate, [0.5, 0.05, 1.0], 1.0, 0.5),
    ("gate-116", "Chop 1/16", "rhythm", Gate, [0.4, 0.02, 1.0], 1.0, 0.25),
    ("transformer", "Transformer 1/4", "rhythm", Gate, [0.5, 0.0, 1.0], 1.0, 1.0),
    ("trance-gate", "Trance Gate", "rhythm", TranceGate, [0.1, 0.05, 1.0], 1.0, 0.25),
    ("trance-gate-2", "Trance Gate Off-Beat", "rhythm", TranceGate, [0.45, 0.05, 1.0], 1.0, 0.25),
    ("masher-1", "Beatmasher 1/1", "rhythm", BeatMasher, [1.0, 0.5, 0.0], 1.0, 1.0),
    ("masher-14", "Beatmasher 1/4", "rhythm", BeatMasher, [1.0, 0.5, 0.0], 1.0, 0.25),
    ("stutter", "Stutter 1/16", "rhythm", BeatMasher, [1.0, 0.5, 0.3], 1.0, 0.125),
    ("reverse-roll", "Reverse Roll", "rhythm", ReverseRoll, [1.0, 1.0, 0.1], 1.0, 1.0),
    ("pitch-up", "Pitch +12", "pitch", PitchShift, [1.0, 0.5, 0.0], 1.0, 1.0),
    ("pitch-down", "Pitch -12", "pitch", PitchShift, [0.0, 0.5, 0.0], 1.0, 1.0),
    ("pitch-fifth", "Fifth Harmony", "pitch", PitchShift, [0.7916667, 0.5, 0.0], 0.5, 1.0),
    ("pitch-spiral", "Pitch Spiral", "pitch", PitchShift, [0.5833333, 0.6, 0.7], 0.5, 1.0),
    ("riser", "Noise Riser", "transition", NoiseRiser, [1.0, 0.5, 0.5], 0.5, 16.0),
    ("riser-short", "Short Riser", "transition", NoiseRiser, [1.0, 0.7, 0.7], 0.5, 4.0),
    ("brake", "Vinyl Brake", "transition", VinylBrake, [0.4, 1.0, 0.5], 1.0, 2.0),
    ("brake-long", "Long Brake", "transition", VinylBrake, [0.9, 1.0, 0.5], 1.0, 4.0),
    ("backspin", "Backspin", "transition", Backspin, [0.6, 0.8, 0.5], 1.0, 2.0),
    ("backspin-fast", "Fast Backspin", "transition", Backspin, [1.0, 0.9, 0.7], 1.0, 1.0),
];

/// Effets des huit pads avant tout choix de l'utilisateur, par ordre d'usage.
pub fn pad_setups() -> [FxSetup; PAD_FX] {
    ["echo-34", "hall", "masher-14", "flanger", "gate-18", "bitcrusher", "riser-short", "brake"]
        .map(|id| PRESETS.iter().find(|p| p.id == id).map(|p| p.setup).unwrap_or_default())
}

/// Contexte rythmique d'un sous-bloc.
#[derive(Clone, Copy, Debug)]
pub struct FxCtx {
    pub bpm: f32,
    /// Position en temps au début du bloc.
    pub beat: f64,
    pub beats_per_sample: f64,
}

struct Delay {
    buf: Box<[Frame]>,
    pos: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self { buf: vec![[0.0; 2]; len.max(16)].into_boxed_slice(), pos: 0 }
    }

    #[inline(always)]
    fn write(&mut self, f: Frame) {
        self.buf[self.pos] = f;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
    }

    /// Lit `d` échantillons dans le passé (interpolation linéaire).
    #[inline(always)]
    fn read(&self, d: f32) -> Frame {
        let n = self.buf.len();
        let d = d.clamp(1.0, n as f32 - 2.0);
        let i = d as usize;
        let t = d - i as f32;
        let a = self.buf[(self.pos + n - i) % n];
        let b = self.buf[(self.pos + n - i - 1) % n];
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }
}

/// Un emplacement d'effet, avec toute sa mémoire préallouée.
pub struct FxUnit {
    sr: f32,
    setup: FxSetup,
    pending: Option<FxSetup>,
    enabled: bool,
    was_enabled: bool,
    /// Enveloppe d'activation (0..1), sert aussi au fondu lors d'un changement d'effet.
    on: Smoothed,
    wet: Smoothed,
    p: [Smoothed; 3],
    line: Delay,
    svf: [Svf; 2],
    tone: Biquad,
    iso: Isolator3,
    plate: Reverb,
    hall: Reverb,
    ap: [[f32; 2]; 6],
    fb: Frame,
    phase: f64,
    lp_state: Frame,
    hold: Frame,
    hold_count: f32,
    grain: [f32; 2],
    rng: Rng,
    /// Compteur d'échantillons depuis l'activation.
    age: u64,
    cap_len: usize,
    read_back: f64,
    speed: f64,
    delay_smooth: f32,
    tail: f32,
}

const MAX_DELAY_SECS: f32 = 4.2;

impl FxUnit {
    pub fn new(sr: f32) -> Self {
        let ramp = (sr * 0.01) as u32;
        Self {
            sr,
            setup: FxSetup::default(),
            pending: None,
            enabled: false,
            was_enabled: false,
            on: Smoothed::new(0.0, (sr * 0.006) as u32),
            wet: Smoothed::new(0.5, ramp),
            p: [Smoothed::new(0.5, ramp); 3],
            line: Delay::new((sr * MAX_DELAY_SECS) as usize),
            svf: [Svf::new(sr); 2],
            tone: Biquad::new(BiquadCoef::IDENTITY),
            iso: Isolator3::new(sr),
            plate: Reverb::new(sr, 1.0),
            hall: Reverb::new(sr, 1.6),
            ap: [[0.0; 2]; 6],
            fb: [0.0; 2],
            phase: 0.0,
            lp_state: [0.0; 2],
            hold: [0.0; 2],
            hold_count: 0.0,
            grain: [0.0, 0.5],
            rng: Rng::new(0x5EED),
            age: 0,
            cap_len: 1,
            read_back: 0.0,
            speed: 1.0,
            delay_smooth: 0.0,
            tail: 0.0,
        }
    }

    pub fn setup(&self) -> FxSetup {
        self.setup
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn load(&mut self, mut s: FxSetup) {
        for p in &mut s.params {
            *p = if p.is_finite() { p.clamp(0.0, 1.0) } else { 0.5 };
        }
        s.wet = if s.wet.is_finite() { s.wet.clamp(0.0, 1.0) } else { 0.5 };
        s.beats = clamp_beats(s.beats);
        if s.kind == self.setup.kind {
            self.setup = s;
            self.wet.set(s.wet);
            for (d, v) in self.p.iter_mut().zip(s.params) {
                d.set(v);
            }
        } else {
            self.pending = Some(s);
        }
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
    }

    pub fn set_wet(&mut self, v: f32) {
        if v.is_finite() {
            let v = v.clamp(0.0, 1.0);
            self.setup.wet = v;
            self.wet.set(v);
            if let Some(p) = &mut self.pending {
                p.wet = v;
            }
        }
    }

    pub fn set_param(&mut self, i: usize, v: f32) {
        if i < 3 && v.is_finite() {
            let v = v.clamp(0.0, 1.0);
            self.setup.params[i] = v;
            self.p[i].set(v);
            if let Some(p) = &mut self.pending {
                p.params[i] = v;
            }
        }
    }

    pub fn set_beats(&mut self, b: f32) {
        self.setup.beats = clamp_beats(b);
        if let Some(p) = &mut self.pending {
            p.beats = self.setup.beats;
        }
    }

    fn apply_pending(&mut self) {
        let Some(s) = self.pending.take() else { return };
        self.setup = s;
        self.wet.snap(s.wet);
        for (d, v) in self.p.iter_mut().zip(s.params) {
            d.snap(v);
        }
        self.svf.iter_mut().for_each(Svf::reset);
        self.tone.reset();
        self.iso.reset();
        self.ap = [[0.0; 2]; 6];
        self.fb = [0.0; 2];
        self.lp_state = [0.0; 2];
        self.hold = [0.0; 2];
        self.hold_count = 0.0;
        self.grain = [0.0, 0.5];
        self.phase = 0.0;
        self.age = 0;
        self.tail = 0.0;
        self.delay_smooth = 0.0;
        self.speed = 1.0;
        self.plate.freeze = false;
        self.hall.freeze = false;
        match s.kind {
            FxKind::Reverb => self.plate.reset(),
            FxKind::Hall | FxKind::Shimmer | FxKind::ReverbDrop => self.hall.reset(),
            _ => {}
        }
        // La ligne à retard n'est relue qu'après réécriture ; on l'efface pour ne rien laisser fuir.
        self.line.buf.fill([0.0; 2]);
    }

    /// Effets dont la queue doit survivre à l'extinction.
    fn has_tail(kind: FxKind) -> bool {
        use FxKind::*;
        matches!(kind, Echo | TapeEcho | PingPong | Delay | EchoOut | Reverb | Hall | Shimmer | ReverbDrop)
    }

    /// Effets rythmiques qui capturent l'audio passé : la ligne doit être alimentée en permanence.
    fn captures(kind: FxKind) -> bool {
        use FxKind::*;
        matches!(kind, BeatMasher | ReverseRoll | VinylBrake | Backspin)
    }

    /// Vrai si le traitement peut être sauté.
    fn idle(&self) -> bool {
        self.pending.is_none()
            && (self.setup.kind == FxKind::None
                || (!self.enabled
                    && self.on.is_settled_at(0.0)
                    && self.tail < 1e-5
                    && !Self::captures(self.setup.kind)))
    }

    pub fn process(&mut self, buf: &mut [Frame], ctx: &FxCtx) {
        if self.idle() {
            self.was_enabled = false;
            return;
        }
        if self.pending.is_some() {
            // Fondu de l'ancien effet avant de charger le nouveau.
            self.on.set(0.0);
            if self.on.is_settled_at(0.0) {
                self.apply_pending();
            }
        }
        if self.pending.is_none() {
            self.on.set(if self.enabled { 1.0 } else { 0.0 });
            if self.enabled && !self.was_enabled {
                self.trigger(ctx);
            }
            self.was_enabled = self.enabled;
        }
        let beat_len = 60.0 / ctx.bpm.clamp(20.0, 400.0) * self.sr;
        let kind = self.setup.kind;
        let has_tail = Self::has_tail(kind);
        self.prepare(kind, buf.len());
        let mut peak = 0.0f32;
        for (i, f) in buf.iter_mut().enumerate() {
            let x = *f;
            let on = self.on.next();
            let wet = self.wet.next();
            let p = [self.p[0].next(), self.p[1].next(), self.p[2].next()];
            let beat = ctx.beat + i as f64 * ctx.beats_per_sample;
            let send = if has_tail { [x[0] * on, x[1] * on] } else { x };
            let y = sane_frame(self.sample(kind, send, p, beat, beat_len, on));
            if has_tail {
                // Départ/retour : le signal direct garde son niveau jusqu'à 50 % de mélange.
                let dry = if kind == FxKind::EchoOut || kind == FxKind::ReverbDrop {
                    1.0 - on * wet
                } else {
                    1.0 - on * (1.0 - (2.0 * (1.0 - wet)).min(1.0))
                };
                let w = (2.0 * wet).min(1.0);
                *f = [x[0] * dry + y[0] * w, x[1] * dry + y[1] * w];
            } else {
                let m = on * wet;
                *f = [x[0] + (y[0] - x[0]) * m, x[1] + (y[1] - x[1]) * m];
            }
            peak = peak.max(y[0].abs()).max(y[1].abs());
            self.age += 1;
        }
        self.tail = if has_tail { peak.max(self.tail * 0.98) } else { 0.0 };
    }

    fn trigger(&mut self, ctx: &FxCtx) {
        self.age = 0;
        self.speed = 1.0;
        self.read_back = 1.0;
        let beat_len = 60.0 / ctx.bpm.clamp(20.0, 400.0) * self.sr;
        self.cap_len = ((beat_len * self.setup.beats) as usize).clamp(32, self.line.buf.len() - 2);
        if self.setup.kind == FxKind::NoiseRiser {
            self.svf.iter_mut().for_each(Svf::reset);
        }
    }

    /// Coefficients recalculés une fois par bloc.
    fn prepare(&mut self, kind: FxKind, n: usize) {
        use FxKind::*;
        let sr = self.sr as f64;
        let ahead = |s: &Smoothed| {
            let mut c = *s;
            c.advance(n as u32)
        };
        let p = [ahead(&self.p[0]), ahead(&self.p[1]), ahead(&self.p[2])];
        match kind {
            Echo | Delay | EchoOut | TapeEcho | PingPong | Distortion | Saturation | RingMod | CombResonator
            | Reverb | Hall | ReverseRoll | VinylBrake | Backspin | Bitcrusher => {
                let t = match kind {
                    Reverb | Hall | RingMod | CombResonator | Bitcrusher => p[2],
                    _ => p[1],
                };
                self.tone.coef = BiquadCoef::lowpass(exp_freq(t, 400.0, 18_000.0) as f64, 0.707, sr);
            }
            _ => {}
        }
        match kind {
            Reverb => {
                self.plate.feedback = 0.70 + p[0] * 0.27;
                self.plate.damping = p[1];
            }
            Hall | Shimmer | ReverbDrop => {
                self.hall.feedback = 0.76 + p[0] * 0.22;
                self.hall.damping = if kind == ReverbDrop { 0.2 } else { p[1] };
                self.hall.freeze =
                    kind == ReverbDrop && p[2] > 0.5 && self.age > (self.sr * 0.5) as u64 && self.enabled;
            }
            _ => {}
        }
    }

    #[inline(always)]
    fn onepole(&mut self, x: Frame, a: f32) -> Frame {
        for c in 0..2 {
            self.lp_state[c] += (x[c] - self.lp_state[c]) * a;
        }
        self.lp_state
    }

    /// Retard avec glissement doux quand le tempo ou la division change.
    #[inline(always)]
    fn glide(&mut self, target: f32) -> f32 {
        if self.delay_smooth == 0.0 {
            self.delay_smooth = target;
        }
        self.delay_smooth += (target - self.delay_smooth) * 0.0006;
        self.delay_smooth
    }

    #[inline(always)]
    fn sample(&mut self, kind: FxKind, x: Frame, p: [f32; 3], beat: f64, beat_len: f32, on: f32) -> Frame {
        use FxKind::*;
        use std::f32::consts::TAU;
        let max_d = self.line.buf.len() as f32 - 4.0;
        let beats = self.setup.beats;
        let lfo_phase = ((beat / beats as f64).rem_euclid(1.0)) as f32;
        match kind {
            None => x,
            LowPass | HighPass | BandPass => {
                if self.age & 15 == 0 {
                    let f = exp_freq(p[0], 30.0, 18_000.0);
                    let q = 0.6 + p[1] * p[1] * 11.0;
                    self.svf[0].set(f, q);
                }
                let d = 1.0 + p[2] * 4.0;
                let mode = match kind {
                    LowPass => SvfMode::Low,
                    HighPass => SvfMode::High,
                    _ => SvfMode::Band,
                };
                let y = self.svf[0].process([x[0] * d, x[1] * d], mode);
                if p[2] > 0.0 { [soft_clip(y[0]) / d.sqrt(), soft_clip(y[1]) / d.sqrt()] } else { y }
            }
            ColorFilter => color_filter(&mut self.svf[0], x, p[0] * 2.0 - 1.0, 0.7 + p[1] * p[1] * 8.0, self.age),
            AutoFilter => {
                if self.age & 15 == 0 {
                    let l = 0.5 - 0.5 * (TAU * lfo_phase).cos();
                    let c = p[0] + (l - 0.5) * p[2];
                    self.svf[0].set(exp_freq(c, 40.0, 16_000.0), 0.7 + p[1] * p[1] * 9.0);
                }
                self.svf[0].process(x, SvfMode::Low)
            }
            Isolator => self.iso.process(x, p.map(iso_gain)),
            Echo | Delay | EchoOut => {
                let d = self.glide((beat_len * beats).min(max_d));
                let spread = p[2] * 0.012 * self.sr;
                let (a, b) = (self.line.read(d), self.line.read((d - spread).max(1.0)));
                let t = self.tone.process([a[0], b[1]]);
                let fb = p[0] * 0.98;
                let y = [x[0] + t[0] * fb, x[1] + t[1] * fb];
                self.line.write([soft_limit(y[0]), soft_limit(y[1])]);
                t
            }
            TapeEcho => {
                self.phase = (self.phase + 0.7 / self.sr as f64).fract();
                let wow = (TAU * self.phase as f32).sin() * p[2] * 0.0022 * self.sr;
                let d = self.glide((beat_len * beats).min(max_d - 200.0)) + wow;
                let r = self.line.read(d);
                let t = self.tone.process(r);
                let hp = self.onepole(t, 0.012);
                let t = [t[0] - hp[0] * 0.7, t[1] - hp[1] * 0.7];
                let fb = p[0] * 1.05;
                self.line.write([soft_clip(x[0] + t[0] * fb), soft_clip(x[1] + t[1] * fb)]);
                t
            }
            PingPong => {
                let d = self.glide((beat_len * beats).min(max_d));
                let r = self.tone.process(self.line.read(d));
                let mono = (x[0] + x[1]) * 0.5;
                let fb = p[0] * 0.98;
                let w = p[2];
                let inl = x[0] + (mono * 1.4 - x[0]) * w;
                let inr = x[1] * (1.0 - w);
                self.line.write([soft_limit(inl + r[1] * fb), soft_limit(inr + r[0] * fb)]);
                r
            }
            Reverb => {
                let y = self.plate.process(x);
                self.tone.process(y)
            }
            Hall => {
                let y = self.hall.process(x);
                self.tone.process(y)
            }
            Shimmer => {
                let oct = self.granular(self.fb, 2.0, 0.09 * self.sr);
                let g = p[2] * 0.55;
                let y = self.hall.process([x[0] + oct[0] * g * 14.0, x[1] + oct[1] * g * 14.0]);
                self.fb = [soft_limit(y[0] * 0.25), soft_limit(y[1] * 0.25)];
                y
            }
            ReverbDrop => {
                let y = self.hall.process(x);
                if self.age & 15 == 0 {
                    // Le coupe-bas monte pendant toute la durée choisie.
                    let t = (self.age as f32 / (beat_len * beats)).min(1.0) * on;
                    self.svf[0].set(exp_freq(t * p[1], 40.0, 4_000.0), 0.8);
                }
                self.svf[0].process(y, SvfMode::High)
            }
            Flanger => {
                let l = 0.5 - 0.5 * (TAU * lfo_phase).cos();
                let l2 = 0.5 - 0.5 * (TAU * (lfo_phase + 0.15)).cos();
                let base = (0.0004 + p[2] * 0.003) * self.sr;
                let depth = p[0] * 0.0065 * self.sr;
                let (a, b) = (self.line.read(base + l * depth), self.line.read(base + l2 * depth));
                let y = [a[0], b[1]];
                let fb = p[1] * 0.93;
                self.line.write([soft_limit(x[0] + y[0] * fb), soft_limit(x[1] + y[1] * fb)]);
                [(x[0] + y[0]) * 0.8, (x[1] + y[1]) * 0.8]
            }
            Phaser => {
                let l = 0.5 - 0.5 * (TAU * lfo_phase).cos();
                let f = exp_freq((p[2] + (l - 0.5) * p[0]).clamp(0.0, 1.0), 120.0, 7_000.0);
                let w = (std::f32::consts::PI * f / self.sr).tan();
                let a = (w - 1.0) / (w + 1.0);
                let mut s = [x[0] + self.fb[0] * p[1] * 0.85, x[1] + self.fb[1] * p[1] * 0.85];
                for st in &mut self.ap {
                    for c in 0..2 {
                        let y = a * s[c] + st[c];
                        st[c] = s[c] - a * y;
                        s[c] = y;
                    }
                }
                self.fb = [soft_limit(s[0]), soft_limit(s[1])];
                [(x[0] + s[0]) * 0.7, (x[1] + s[1]) * 0.7]
            }
            Chorus => {
                self.phase = (self.phase + (0.1 + p[1] as f64 * 2.4) / self.sr as f64).fract();
                self.line.write(x);
                let mut y = [0.0; 2];
                for v in 0..3 {
                    let ph = self.phase as f32 + v as f32 / 3.0;
                    let d = (0.012 + 0.004 * v as f32) * self.sr;
                    let m = p[0] * 0.0045 * self.sr;
                    let a = self.line.read(d + m * (TAU * ph).sin());
                    let b = self.line.read(d + m * (TAU * (ph + 0.25 * p[2])).sin());
                    y[0] += a[0] * 0.42;
                    y[1] += b[1] * 0.42;
                }
                y
            }
            Bitcrusher => {
                self.hold_count += 1.0;
                let step = 1.0 + p[1] * p[1] * 40.0;
                if self.hold_count >= step {
                    self.hold_count -= step;
                    let q = 2f32.powf(1.0 + p[0] * 15.0);
                    self.hold = [(x[0] * q).round() / q, (x[1] * q).round() / q];
                }
                self.tone.process(self.hold)
            }
            Gate | TranceGate => {
                let step = beat / beats as f64;
                let ph = step.rem_euclid(1.0) as f32;
                let open = if kind == Gate {
                    ph < p[0].clamp(0.05, 0.95)
                } else {
                    const PATTERNS: [u16; 8] = [
                        0b1011_0110_1011_0110,
                        0b0110_1101_1011_0110,
                        0b1110_1110_1110_1110,
                        0b0101_0101_0101_0101,
                        0b1001_0010_0100_1001,
                        0b1111_0000_1111_0000,
                        0b1101_1011_0110_1101,
                        0b1010_1111_1010_1111,
                    ];
                    let s = (step.floor() as i64).rem_euclid(16) as u32;
                    PATTERNS[(p[0] * 7.99) as usize] >> s & 1 == 1 && ph < 0.85
                };
                let k = 1.0 / (1.0 + (0.0005 + p[1] * 0.03) * self.sr);
                let target = if open { 1.0 } else { 1.0 - p[2] };
                self.lp_state[0] += (target - self.lp_state[0]) * k;
                [x[0] * self.lp_state[0], x[1] * self.lp_state[0]]
            }
            PitchShift => {
                let ratio = 2f32.powf((p[0] * 24.0 - 12.0).round() / 12.0);
                let input = [x[0] + self.fb[0] * p[2] * 0.8, x[1] + self.fb[1] * p[2] * 0.8];
                let y =
                    self.granular([soft_limit(input[0]), soft_limit(input[1])], ratio, (0.03 + p[1] * 0.09) * self.sr);
                self.fb = y;
                y
            }
            BeatMasher => {
                if on <= 0.0 {
                    self.line.write(x);
                    return x;
                }
                // La ligne est figée : on rejoue le dernier fragment en boucle.
                let len = (self.cap_len as f32 * (0.125 + 0.875 * p[0])).max(32.0);
                let rate = 2f32.powf((p[1] * 2.0 - 1.0).clamp(-1.0, 1.0));
                let rate = if (rate - 1.0).abs() < 0.03 { 1.0 } else { rate };
                let k = (self.age as f32 * rate) % len;
                let edge = (k.min(len - k) / (0.002 * self.sr)).min(1.0);
                let f = self.line.read(self.cap_len as f32 - k);
                let cycles = (self.age as f32 * rate / len).floor();
                let g = edge * (1.0 - p[2] * 0.25).powf(cycles);
                [f[0] * g, f[1] * g]
            }
            ReverseRoll => {
                self.line.write(x);
                let len = (self.cap_len as f32 * (0.125 + 0.875 * p[0])).max(32.0);
                let k = (self.age as f32) % len;
                let edge = (k.min(len - k) / (0.003 * self.sr)).min(1.0);
                let f = self.line.read((2.0 * k + 1.0).min(max_d));
                let g = edge * (1.0 - p[2] * k / len);
                self.tone.process([f[0] * g, f[1] * g])
            }
            NoiseRiser => {
                let t = (self.age as f32 / (beat_len * beats)).min(1.0);
                if self.age & 15 == 0 {
                    self.svf[0].set(exp_freq(t * p[0], 200.0, 14_000.0), 0.8 + p[1] * p[1] * 9.0);
                }
                let n = [self.rng.bipolar(), self.rng.bipolar()];
                let mode = if p[2] < 0.5 { SvfMode::Band } else { SvfMode::Low };
                let y = self.svf[0].process(n, mode);
                let g = 0.05 + 0.45 * t * t;
                let w = 1.0 / self.setup.wet.max(0.05);
                // Le bruit s'ajoute au signal au lieu de le remplacer.
                [x[0] + y[0] * g * w * self.setup.wet, x[1] + y[1] * g * w * self.setup.wet]
            }
            VinylBrake => {
                self.line.write(x);
                if on <= 0.0 {
                    self.read_back = 1.0;
                    return x;
                }
                let total = beat_len * beats * (0.15 + p[0] * 0.85);
                let t = (self.age as f32 / total).min(1.0);
                self.speed = (1.0 - t).powf(0.5 + p[2]) as f64;
                self.read_back = (self.read_back + 1.0 - self.speed).min(max_d as f64);
                let f = self.line.read(self.read_back as f32);
                let g = (self.speed as f32 * 12.0).min(1.0);
                self.tone.process([f[0] * g, f[1] * g])
            }
            Backspin => {
                self.line.write(x);
                if on <= 0.0 {
                    self.read_back = 1.0;
                    return x;
                }
                let total = beat_len * beats;
                let t = (self.age as f32 / total).min(1.0);
                let v = (1.0 + p[0] * 5.0) * (1.0 - t).powf(0.6 + p[2] * 1.6);
                self.read_back = (self.read_back + 1.0 + v as f64).min(max_d as f64);
                let f = self.line.read(self.read_back as f32);
                let edge = (self.age as f32 / (0.004 * self.sr)).min(1.0);
                let g = (v * 3.0).min(1.0) * (1.0 - t * 0.3) * edge;
                self.tone.process([f[0] * g, f[1] * g])
            }
            Distortion => {
                let d = 1.0 + p[0] * p[0] * 60.0;
                let bias = p[2] * 0.4;
                let off = (bias * 1.5).tanh();
                let comp = 0.75 / (0.45 + p[0] * 0.55);
                let y = x.map(|v| ((v * d + bias).tanh() - off) * comp);
                self.tone.process(y)
            }
            Saturation => {
                let d = 1.0 + p[0] * 5.0;
                let low = self.onepole(x, 0.03);
                let y = [0, 1].map(|c| {
                    let v = x[c] + low[c] * p[2] * 0.5;
                    soft_clip(v * d) / d.powf(0.75)
                });
                self.tone.process(y)
            }
            RingMod => {
                let f = exp_freq(p[0], 20.0, 4_000.0) * (1.0 + p[1] * 0.8 * (TAU * lfo_phase).sin());
                self.phase = (self.phase + f as f64 / self.sr as f64).fract();
                let m = (TAU * self.phase as f32).sin();
                self.tone.process([x[0] * m, x[1] * m])
            }
            AutoPan | Tremolo => {
                let ph = (lfo_phase + p[2]).fract();
                let s = (TAU * ph).sin();
                let sq = (s * (1.0 + p[1] * 20.0)).clamp(-1.0, 1.0);
                if kind == AutoPan {
                    let pan = sq * p[0];
                    [x[0] * (1.0 - pan).min(1.0), x[1] * (1.0 + pan).min(1.0)]
                } else {
                    let g = 1.0 - p[0] * (0.5 - 0.5 * sq);
                    [x[0] * g, x[1] * g]
                }
            }
            CombResonator => {
                let f = 440.0 * 2f32.powf(((p[0] * 48.0).round() - 36.0) / 12.0);
                let r = self.line.read((self.sr / f).min(max_d));
                let r = self.tone.process(r);
                let fb = 0.5 + p[1] * 0.48;
                self.line.write([soft_limit(x[0] + r[0] * fb), soft_limit(x[1] + r[1] * fb)]);
                [r[0] * 0.7, r[1] * 0.7]
            }
        }
    }

    /// Transposition granulaire à deux têtes de lecture croisées.
    #[inline(always)]
    fn granular(&mut self, x: Frame, ratio: f32, grain: f32) -> Frame {
        self.line.write(x);
        let step = (1.0 - ratio) / grain;
        let mut y = [0.0; 2];
        for g in &mut self.grain {
            *g = (*g + step).rem_euclid(1.0);
            let w = (std::f32::consts::PI * *g).sin();
            let w = w * w;
            let f = self.line.read(2.0 + *g * grain);
            y[0] += f[0] * w;
            y[1] += f[1] * w;
        }
        y
    }
}

/// Gain d'isolateur : 0 = coupure totale, 0,5 = 0 dB, 1 = +6 dB.
#[inline(always)]
pub fn iso_gain(v: f32) -> f32 {
    if v <= 0.5 { (v * 2.0).powi(2) } else { 1.0 + (v - 0.5) * 2.0 }
}

#[inline(always)]
fn soft_limit(x: f32) -> f32 {
    if x.abs() < 1.0 { x } else { x.signum() * (1.0 + (x.abs() - 1.0).tanh() * 0.5) }
}

fn clamp_beats(b: f32) -> f32 {
    if b.is_finite() { b.clamp(1.0 / 32.0, 64.0) } else { 1.0 }
}

/// Filtre bipolaire : négatif = coupe-haut, positif = coupe-bas, 0 = neutre.
#[inline(always)]
pub fn color_filter(svf: &mut Svf, x: Frame, v: f32, q: f32, tick: u64) -> Frame {
    let a = v.abs();
    if a < 0.005 {
        // Garde l'état du filtre chaud pour une entrée sans clic.
        svf.set(20_000.0, 0.7);
        svf.process(x, SvfMode::Low);
        return x;
    }
    if tick & 7 == 0 {
        let f = if v < 0.0 { exp_freq(1.0 - a, 60.0, 20_000.0) } else { exp_freq(a, 18.0, 8_000.0) };
        svf.set(f, 0.7 + (q - 0.7) * a.min(1.0));
    }
    let y = svf.process(x, if v < 0.0 { SvfMode::Low } else { SvfMode::High });
    let m = (a / 0.04).min(1.0);
    [x[0] + (y[0] - x[0]) * m, x[1] + (y[1] - x[1]) * m]
}

/// Chaîne de trois emplacements en série.
pub struct FxChain {
    pub slots: [FxUnit; crate::commands::FX_SLOTS],
}

impl FxChain {
    pub fn new(sr: f32) -> Self {
        Self { slots: std::array::from_fn(|_| FxUnit::new(sr)) }
    }

    pub fn process(&mut self, buf: &mut [Frame], ctx: &FxCtx) {
        for s in &mut self.slots {
            s.process(buf, ctx);
        }
    }
}

/// Effet joué au pad. Un seul sonne à la fois : le dernier pad enfoncé.
pub struct PadUnit {
    unit: FxUnit,
    /// Pads tenus, du plus ancien au plus récent.
    held: [u8; PAD_FX],
    count: usize,
}

impl PadUnit {
    pub fn new(sr: f32) -> Self {
        Self { unit: FxUnit::new(sr), held: [0; PAD_FX], count: 0 }
    }

    pub fn press(&mut self, index: u8, on: bool, setups: &[FxSetup; PAD_FX]) {
        if index as usize >= PAD_FX {
            return;
        }
        let before = self.current();
        // Retire le pad de la liste, puis le remet en tête s'il est enfoncé.
        let mut n = 0;
        for k in 0..self.count {
            if self.held[k] != index {
                self.held[n] = self.held[k];
                n += 1;
            }
        }
        if on {
            self.held[n] = index;
            n += 1;
        }
        self.count = n;
        match self.current() {
            Some(i) if before != Some(i) => {
                self.unit.load(setups[i as usize]);
                self.unit.set_enabled(true);
            }
            Some(_) => {}
            None => self.unit.set_enabled(false),
        }
    }

    fn current(&self) -> Option<u8> {
        self.count.checked_sub(1).map(|k| self.held[k])
    }

    /// Pads tenus, un bit chacun.
    pub fn bits(&self) -> u8 {
        self.held[..self.count].iter().fold(0, |a, i| a | 1 << i)
    }

    pub fn process(&mut self, buf: &mut [Frame], ctx: &FxCtx) {
        self.unit.process(buf, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn ctx(i: usize) -> FxCtx {
        let bps = 128.0 / 60.0 / SR as f64;
        FxCtx { bpm: 128.0, beat: i as f64 * bps, beats_per_sample: bps }
    }

    fn run(u: &mut FxUnit, input: impl Fn(usize) -> f32, from: usize, n: usize) -> Vec<Frame> {
        let mut out = Vec::with_capacity(n);
        let mut i = from;
        while i < from + n {
            let mut b: Vec<Frame> = (i..i + 64).map(|k| [input(k), input(k)]).collect();
            u.process(&mut b, &ctx(i));
            out.extend(b);
            i += 64;
        }
        out
    }

    fn music(i: usize) -> f32 {
        let t = i as f32 / SR;
        0.4 * (std::f32::consts::TAU * 110.0 * t).sin() + 0.25 * (std::f32::consts::TAU * 1_330.0 * t).sin()
    }

    #[test]
    fn the_last_pad_held_wins_and_none_stays_stuck() {
        let setups = pad_setups();
        assert!(setups.iter().all(|s| s.kind != FxKind::None));
        let mut p = PadUnit::new(SR);
        let mut on = |i, down| {
            p.press(i, down, &setups);
            (p.bits(), p.current(), p.unit.enabled())
        };
        assert_eq!(on(1, true), (0b10, Some(1), true));
        assert_eq!(on(4, true), (0b10010, Some(4), true));
        assert_eq!(on(4, true), (0b10010, Some(4), true), "un appui répété ne compte qu'une fois");
        assert_eq!(on(1, false), (0b10000, Some(4), true));
        assert_eq!(on(2, true), (0b10100, Some(2), true));
        assert_eq!(on(2, false), (0b10000, Some(4), true), "le pad encore tenu reprend");
        assert_eq!(on(4, false), (0, None, false));
        assert_eq!(on(9, true), (0, None, false));
    }

    #[test]
    fn at_least_fifty_presets_with_unique_ids() {
        let mut ids: Vec<_> = PRESETS.iter().map(|p| p.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), PRESETS.len());
        assert!(PRESETS.len() >= 50, "{}", PRESETS.len());
    }

    #[test]
    fn every_preset_is_audible_finite_and_bounded() {
        for p in PRESETS {
            let mut u = FxUnit::new(SR);
            u.load(p.setup);
            u.set_wet(1.0);
            run(&mut u, music, 0, 24_000);
            u.set_enabled(true);
            let y = run(&mut u, music, 24_000, 96_000);
            let mut diff = 0.0f64;
            for (k, f) in y.iter().enumerate() {
                assert!(f[0].is_finite() && f[1].is_finite(), "{}", p.id);
                assert!(f[0].abs() < 4.0 && f[1].abs() < 4.0, "{} : {f:?}", p.id);
                diff += ((f[0] - music(24_000 + k)) as f64).powi(2);
            }
            let rms = (diff / y.len() as f64).sqrt();
            // `color` à 0,5 est neutre par définition.
            if p.id != "color" {
                assert!(rms > 0.005, "{} ne change pas le son ({rms})", p.id);
            }
        }
    }

    #[test]
    fn disabled_unit_is_bit_transparent() {
        for p in PRESETS {
            let mut u = FxUnit::new(SR);
            u.load(p.setup);
            run(&mut u, music, 0, 4_800);
            let y = run(&mut u, music, 4_800, 4_800);
            for (k, f) in y.iter().enumerate() {
                assert_eq!(f[0], music(4_800 + k), "{}", p.id);
            }
        }
    }

    #[test]
    fn hostile_input_and_params_never_produce_nan() {
        for p in PRESETS {
            let mut u = FxUnit::new(SR);
            u.load(FxSetup { params: [f32::NAN, 9.0, -4.0], wet: f32::INFINITY, beats: f32::NAN, ..p.setup });
            u.set_enabled(true);
            for i in 0..200 {
                let mut b = vec![[if i % 7 == 0 { 8.0 } else { -8.0 }, 1e-30]; 64];
                u.process(&mut b, &ctx(i * 64));
                assert!(b.iter().flatten().all(|v| v.is_finite() && v.abs() < 40.0), "{}", p.id);
            }
        }
    }

    #[test]
    fn echo_is_locked_to_the_beat() {
        let mut u = FxUnit::new(SR);
        u.load(FxSetup { kind: FxKind::Echo, params: [0.5, 1.0, 0.0], wet: 1.0, beats: 1.0 });
        u.set_enabled(true);
        run(&mut u, |_| 0.0, 0, 9_600);
        let y = run(&mut u, |i| if i == 9_600 { 1.0 } else { 0.0 }, 9_600, 40_000);
        let (k, _) = y.iter().enumerate().skip(100).max_by(|a, b| a.1[0].abs().total_cmp(&b.1[0].abs())).unwrap();
        let want = 60.0 / 128.0 * SR;
        assert!((k as f32 - want).abs() < 6.0, "écho à {k}, attendu {want}");
    }

    #[test]
    fn echo_tail_survives_switch_off_then_stops() {
        let mut u = FxUnit::new(SR);
        u.load(FxSetup { kind: FxKind::Echo, params: [0.5, 0.8, 0.0], wet: 0.5, beats: 0.5 });
        u.set_enabled(true);
        run(&mut u, music, 0, 48_000);
        u.set_enabled(false);
        let y = run(&mut u, |_| 0.0, 48_000, 24_000);
        assert!(y[12_000..].iter().any(|f| f[0].abs() > 0.02), "la queue doit continuer");
        run(&mut u, |_| 0.0, 72_000, 48_000 * 12);
        assert!(u.idle(), "l'effet doit finir par se rendormir");
    }

    #[test]
    fn isolator_total_kill() {
        let mut u = FxUnit::new(SR);
        u.load(FxSetup { kind: FxKind::Isolator, params: [0.0; 3], wet: 1.0, beats: 1.0 });
        u.set_enabled(true);
        run(&mut u, music, 0, 24_000);
        let y = run(&mut u, music, 24_000, 24_000);
        assert!(y.iter().all(|f| f[0].abs() < 1e-6));
    }
}
