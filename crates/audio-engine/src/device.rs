//! Cartes son réelles via cpal : WASAPI, CoreAudio, ALSA/PipeWire/JACK, et ASIO par notre propre module.
//!
//! Le moteur est déplacé dans le rappel audio puis récupéré à la fermeture du flux : on peut donc
//! changer de carte, ou survivre à un débranchement, sans perdre l'état des decks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, Sample, SampleFormat, SizedSample, StreamConfig, SupportedBufferSize};
use rtrb::{Consumer, RingBuffer};
use serde::{Deserialize, Serialize};

use crate::Frame;
#[cfg(any(all(windows, target_pointer_width = "64"), all(test, not(windows))))]
use crate::asio;
use crate::control::EngineHandle;
use crate::dsp::interp::{Interp, TAPS};
use crate::engine::{Engine, InFrame, Msg};
use crate::nulldev::NullDevice;
use crate::shared::Shared;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub host: String,
    pub id: String,
    pub name: String,
    /// Faux pour une carte ASIO jamais ouverte : ses voies ne sont pas encore connues.
    pub known: bool,
    pub outputs: u16,
    pub inputs: u16,
    pub default_output: bool,
    pub default_input: bool,
    pub sample_rates: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceConfig {
    /// Identifiant de la carte principale ; vide = carte par défaut du système.
    pub output: Option<String>,
    /// Seconde carte dédiée au casque (mode agrégé, horloges indépendantes).
    pub phones: Option<String>,
    /// Entrée micro ou platines timecode.
    pub input: Option<String>,
    pub sample_rate: Option<u32>,
    pub buffer_frames: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStatus {
    /// `real`, `virtual` (aucune carte) ou `lost` (carte débranchée).
    pub mode: String,
    pub output: String,
    pub output_channels: u16,
    pub device_rate: u32,
    pub engine_rate: u32,
    pub buffer_frames: u32,
    pub latency_ms: f32,
    pub phones: Option<String>,
    pub input: Option<String>,
    pub message: Option<String>,
}

const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

pub fn list_devices() -> Vec<DeviceInfo> {
    let mut v = Vec::new();
    for hid in cpal::available_hosts() {
        let Ok(host) = cpal::host_from_id(hid) else { continue };
        let def_out = host.default_output_device().and_then(|d| d.id().ok());
        let def_in = host.default_input_device().and_then(|d| d.id().ok());
        let Ok(devs) = host.devices() else { continue };
        for d in devs {
            let Ok(id) = d.id() else { continue };
            let mut rates = Vec::new();
            let mut max = |cfg: Option<Vec<cpal::SupportedStreamConfigRange>>| {
                let mut ch = 0;
                for c in cfg.into_iter().flatten() {
                    ch = ch.max(c.channels());
                    rates.extend(RATES.iter().copied().filter(|r| c.contains_rate(*r)));
                }
                ch
            };
            let outputs = max(d.supported_output_configs().ok().map(Iterator::collect));
            let inputs = max(d.supported_input_configs().ok().map(Iterator::collect));
            if outputs + inputs == 0 {
                continue;
            }
            rates.sort_unstable();
            rates.dedup();
            v.push(DeviceInfo {
                host: hid.name().to_string(),
                name: d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| id.to_string()),
                default_output: def_out.as_ref() == Some(&id),
                default_input: def_in.as_ref() == Some(&id),
                known: true,
                id: id.to_string(),
                outputs: outputs.min(64),
                inputs: inputs.min(64),
                sample_rates: rates,
            });
        }
    }
    #[cfg(any(all(windows, target_pointer_width = "64"), all(test, not(windows))))]
    v.extend(asio::installed().into_iter().map(|d| {
        let (known, k) = (d.known.is_some(), d.known.unwrap_or_default());
        DeviceInfo {
            host: asio::HOST.into(),
            id: format!("{}{}", asio::PREFIX, d.name),
            name: d.label,
            known,
            outputs: k.outputs.min(64),
            inputs: k.inputs.min(64),
            default_output: false,
            default_input: false,
            sample_rates: k.rates,
        }
    }));
    v
}

/// Ouvre la fenêtre de réglages d'une carte ASIO : taille de tampon, choix de l'appareil…
pub fn control_panel(id: &str) -> Result<(), String> {
    #[cfg(any(all(windows, target_pointer_width = "64"), all(test, not(windows))))]
    if let Some(name) = id.strip_prefix(asio::PREFIX) {
        return asio::control_panel(name);
    }
    Err(format!("la carte {id} n'a pas de fenêtre de réglages"))
}

fn find(id: Option<&str>, output: bool) -> Result<cpal::Device, String> {
    match id.filter(|s| !s.is_empty()) {
        #[cfg(any(all(windows, target_pointer_width = "64"), all(test, not(windows))))]
        Some(s) if s.starts_with(asio::PREFIX) => {
            asio::find(&s[asio::PREFIX.len()..]).ok_or_else(|| format!("pilote ASIO introuvable : {s}"))
        }
        Some(s) => {
            let id: cpal::DeviceId = s.parse().map_err(|_| format!("identifiant de carte invalide : {s}"))?;
            let host = cpal::host_from_id(id.host()).map_err(|e| e.to_string())?;
            host.device_by_id(&id).ok_or_else(|| format!("carte introuvable : {s}"))
        }
        None => {
            let h = cpal::default_host();
            if output { h.default_output_device() } else { h.default_input_device() }
                .ok_or_else(|| "aucune carte son par défaut".to_string())
        }
    }
}

fn label(d: &cpal::Device) -> String {
    d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| "carte son".into())
}

fn format_rank(f: SampleFormat) -> u8 {
    match f {
        SampleFormat::F32 => 0,
        SampleFormat::I32 => 1,
        SampleFormat::I24 => 2,
        SampleFormat::I16 => 3,
        SampleFormat::U16 => 4,
        _ => 9,
    }
}

struct Choice {
    cfg: StreamConfig,
    format: SampleFormat,
}

/// Choisit la meilleure configuration : fréquence voulue d'abord, puis nombre de canaux, puis format.
fn choose(
    ranges: impl Iterator<Item = cpal::SupportedStreamConfigRange>,
    default: Option<cpal::SupportedStreamConfig>,
    want_rate: u32,
    want_ch: u16,
    buffer: Option<u32>,
) -> Result<Choice, String> {
    let mut best: Option<((u32, u32, u8), Choice)> = None;
    for r in ranges {
        let rank = format_rank(r.sample_format());
        if rank == 9 || r.channels() == 0 {
            continue;
        }
        let rate = if r.contains_rate(want_rate) {
            want_rate
        } else {
            *RATES
                .iter()
                .filter(|x| r.contains_rate(**x))
                .min_by_key(|x| x.abs_diff(want_rate))
                .unwrap_or(&r.max_sample_rate())
        };
        let ch_cost = if r.channels() >= want_ch {
            (r.channels() - want_ch) as u32
        } else {
            1_000 + (want_ch - r.channels()) as u32
        };
        let key = (rate.abs_diff(want_rate), ch_cost, rank);
        if best.as_ref().is_some_and(|(k, _)| *k <= key) {
            continue;
        }
        let buffer_size = match (buffer, r.buffer_size()) {
            (Some(b), SupportedBufferSize::Range { min, max }) => BufferSize::Fixed(b.clamp(*min, (*max).max(*min))),
            _ => BufferSize::Default,
        };
        best = Some((
            key,
            Choice {
                cfg: StreamConfig { channels: r.channels(), sample_rate: rate, buffer_size },
                format: r.sample_format(),
            },
        ));
    }
    match (best, default) {
        (Some((_, c)), _) => Ok(c),
        (None, Some(d)) if format_rank(d.sample_format()) < 9 => {
            Ok(Choice { cfg: d.config(), format: d.sample_format() })
        }
        _ => Err("aucun format audio compatible".into()),
    }
}

/// Rend le moteur à son propriétaire quand le flux est détruit.
struct Slot {
    engine: Option<Engine>,
    back: Sender<Engine>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(e) = self.engine.take() {
            let _ = self.back.send(e);
        }
    }
}

const SCRATCH: usize = 256;

/// Convertit la fréquence du moteur vers celle de la carte, sur N canaux.
struct RateAdapter {
    step: f64,
    frac: f64,
    channels: usize,
    interp: Interp,
    bank: usize,
    /// Fenêtres glissantes par paire de canaux.
    win: Vec<[Frame; TAPS]>,
    buf: Vec<f32>,
    at: usize,
}

impl RateAdapter {
    fn new(engine_rate: u32, device_rate: u32, channels: usize) -> Self {
        let step = engine_rate as f64 / device_rate as f64;
        Self {
            step,
            frac: 0.0,
            channels,
            interp: Interp::new(),
            bank: Interp::bank_for_rate(step),
            win: vec![[[0.0; 2]; TAPS]; channels.div_ceil(2)],
            buf: vec![0.0; SCRATCH * channels],
            at: SCRATCH,
        }
    }

    fn fill(&mut self, e: &mut Engine, out: &mut [f32]) {
        for f in out.chunks_exact_mut(self.channels) {
            self.frac += self.step;
            while self.frac >= 1.0 {
                self.frac -= 1.0;
                if self.at == SCRATCH {
                    e.process(&mut self.buf, self.channels);
                    self.at = 0;
                }
                let s = &self.buf[self.at * self.channels..(self.at + 1) * self.channels];
                self.at += 1;
                for (p, w) in self.win.iter_mut().enumerate() {
                    w.copy_within(1.., 0);
                    w[TAPS - 1] = [s[p * 2], s.get(p * 2 + 1).copied().unwrap_or(0.0)];
                }
            }
            for (p, w) in self.win.iter().enumerate() {
                let y = self.interp.eval(w, self.frac as f32, self.bank);
                f[p * 2] = y[0].clamp(-1.0, 1.0);
                if let Some(r) = f.get_mut(p * 2 + 1) {
                    *r = y[1].clamp(-1.0, 1.0);
                }
            }
        }
    }
}

/// Lecture d'une file avec rattrapage de dérive d'horloge entre deux cartes.
pub struct DriftReader {
    rx: Consumer<Frame>,
    interp: Interp,
    win: [Frame; TAPS],
    ratio: f64,
    frac: f64,
    target: f64,
    fill: f64,
    integ: f64,
    primed: bool,
}

impl DriftReader {
    /// `target` : remplissage visé de la file, en trames d'entrée.
    pub fn new(rx: Consumer<Frame>, in_rate: u32, out_rate: u32, target: usize) -> Self {
        Self {
            rx,
            interp: Interp::new(),
            win: [[0.0; 2]; TAPS],
            ratio: in_rate as f64 / out_rate as f64,
            frac: 0.0,
            target: target as f64,
            fill: target as f64,
            integ: 0.0,
            primed: false,
        }
    }

    pub fn read(&mut self, out: &mut [Frame]) {
        let have = self.rx.slots() as f64;
        if !self.primed {
            if have < self.target {
                out.fill([0.0; 2]);
                return;
            }
            self.primed = true;
            self.fill = have;
        }
        // Retard excessif (carte suspendue) : on recale d'un coup plutôt que d'accélérer longtemps.
        if have > self.target * 4.0 {
            if let Ok(c) = self.rx.read_chunk((have - self.target) as usize) {
                c.commit_all();
            }
            self.fill = self.target;
        }
        self.fill += (have - self.fill) * 0.02;
        let err = ((self.fill - self.target) / self.target).clamp(-1.0, 1.0);
        self.integ = (self.integ + err * 2e-6).clamp(-0.002, 0.002);
        let step = self.ratio * (1.0 + err * 0.002 + self.integ);
        for o in out {
            self.frac += step;
            while self.frac >= 1.0 {
                self.frac -= 1.0;
                self.win.copy_within(1.., 0);
                self.win[TAPS - 1] = match self.rx.pop() {
                    Ok(f) => f,
                    Err(_) => {
                        self.primed = false;
                        [0.0; 2]
                    }
                };
            }
            *o = self.interp.eval(&self.win, self.frac as f32, 0);
        }
    }

    pub fn drift_ppm(&self) -> f64 {
        self.integ * 1e6
    }
}

fn on_error(shared: Arc<Shared>, lost: Arc<AtomicBool>) -> impl FnMut(cpal::Error) + Send + 'static {
    move |e| match e.kind() {
        ErrorKind::Xrun => {
            shared.xruns.fetch_add(1, Ordering::Relaxed);
        }
        ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => tracing::info!(kind = ?e.kind(), "flux audio"),
        k => {
            tracing::warn!(kind = ?k, "flux audio interrompu");
            lost.store(true, Ordering::Release);
        }
    }
}

macro_rules! by_format {
    ($fmt:expr, $f:ident ( $($a:expr),* )) => {
        match $fmt {
            SampleFormat::F32 => $f::<f32>($($a),*),
            SampleFormat::I32 => $f::<i32>($($a),*),
            SampleFormat::I24 => $f::<cpal::I24>($($a),*),
            SampleFormat::I16 => $f::<i16>($($a),*),
            SampleFormat::U16 => $f::<u16>($($a),*),
            f => Err(format!("format {f} non pris en charge")),
        }
    };
}

type Lost = Arc<AtomicBool>;

fn main_stream<T: SizedSample + FromSample<f32>>(
    d: &cpal::Device,
    cfg: StreamConfig,
    mut slot: Slot,
    shared: Arc<Shared>,
    lost: Lost,
) -> Result<cpal::Stream, String> {
    let ch = cfg.channels as usize;
    let engine_rate = slot.engine.as_ref().map_or(cfg.sample_rate, Engine::sample_rate);
    let mut adapter = (engine_rate != cfg.sample_rate).then(|| RateAdapter::new(engine_rate, cfg.sample_rate, ch));
    let mut scratch = vec![0.0f32; SCRATCH * ch];
    d.build_output_stream(
        cfg,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let Some(e) = slot.engine.as_mut() else { return };
            for chunk in data.chunks_mut(SCRATCH * ch) {
                let buf = &mut scratch[..chunk.len()];
                match &mut adapter {
                    Some(a) => a.fill(e, buf),
                    None => e.process(buf, ch),
                }
                for (o, s) in chunk.iter_mut().zip(buf.iter()) {
                    *o = T::from_sample(*s);
                }
            }
        },
        on_error(shared, lost),
        None,
    )
    .map_err(|e| e.to_string())
}

fn phones_stream<T: SizedSample + FromSample<f32>>(
    d: &cpal::Device,
    cfg: StreamConfig,
    mut rd: DriftReader,
    shared: Arc<Shared>,
    lost: Lost,
) -> Result<cpal::Stream, String> {
    let ch = cfg.channels as usize;
    let mut buf = vec![[0.0f32; 2]; SCRATCH];
    d.build_output_stream(
        cfg,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            for chunk in data.chunks_mut(SCRATCH * ch) {
                let n = chunk.len() / ch;
                rd.read(&mut buf[..n]);
                for (o, s) in chunk.chunks_mut(ch).zip(&buf) {
                    o.fill(T::EQUILIBRIUM);
                    if ch == 1 {
                        o[0] = T::from_sample(((s[0] + s[1]) * 0.5).clamp(-1.0, 1.0));
                    } else {
                        o[0] = T::from_sample(s[0].clamp(-1.0, 1.0));
                        o[1] = T::from_sample(s[1].clamp(-1.0, 1.0));
                    }
                }
            }
        },
        on_error(shared, lost),
        None,
    )
    .map_err(|e| e.to_string())
}

fn input_stream<T: SizedSample>(
    d: &cpal::Device,
    cfg: StreamConfig,
    mut tx: rtrb::Producer<InFrame>,
    engine_rate: u32,
    shared: Arc<Shared>,
    lost: Lost,
) -> Result<cpal::Stream, String>
where
    f32: FromSample<T>,
{
    let ch = cfg.channels as usize;
    let step = cfg.sample_rate as f64 / engine_rate as f64;
    let interp = Interp::new();
    let bank = Interp::bank_for_rate(step);
    let mut win = [[[0.0f32; 2]; TAPS]; 2];
    let mut frac = 0.0f64;
    d.build_input_stream(
        cfg,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            for f in data.chunks_exact(ch) {
                let s = |i: usize| f.get(i).map_or(0.0, |v| f32::from_sample(*v));
                // Une entrée mono alimente les deux voies.
                let x: InFrame = [s(0), if ch == 1 { s(0) } else { s(1) }, s(2), s(3)];
                if step == 1.0 {
                    let _ = tx.push(x);
                    continue;
                }
                win[0].copy_within(1.., 0);
                win[1].copy_within(1.., 0);
                win[0][TAPS - 1] = [x[0], x[1]];
                win[1][TAPS - 1] = [x[2], x[3]];
                while frac < 1.0 {
                    let a = interp.eval(&win[0], frac as f32, bank);
                    let b = interp.eval(&win[1], frac as f32, bank);
                    let _ = tx.push([a[0], a[1], b[0], b[1]]);
                    frac += step;
                }
                frac -= 1.0;
            }
        },
        on_error(shared, lost),
        None,
    )
    .map_err(|e| e.to_string())
}

struct RealIo {
    main: cpal::Stream,
    phones: Option<cpal::Stream>,
    input: Option<cpal::Stream>,
    back: Receiver<Engine>,
    lost: Lost,
    aux_lost: Lost,
}

enum Backend {
    Real(Box<RealIo>),
    Virtual(NullDevice),
}

/// Sortie audio active. Bascule seule sur une sortie virtuelle si la carte disparaît.
pub struct AudioIo {
    handle: EngineHandle,
    cfg: DeviceConfig,
    backend: Option<Backend>,
    status: DeviceStatus,
    retry_in: u32,
}

impl AudioIo {
    /// Fréquence native de la carte demandée, pour créer le moteur sans conversion.
    pub fn preferred_rate(cfg: &DeviceConfig) -> u32 {
        if let Some(r) = cfg.sample_rate.filter(|r| (44_100..=192_000).contains(r)) {
            return r;
        }
        find(cfg.output.as_deref(), true)
            .ok()
            .and_then(|d| d.default_output_config().ok())
            .map(|c| c.sample_rate())
            .filter(|r| (44_100..=96_000).contains(r))
            .unwrap_or(48_000)
    }

    pub fn start(engine: Engine, handle: EngineHandle, cfg: DeviceConfig) -> Self {
        let mut io = Self { handle, cfg, backend: None, status: DeviceStatus::default(), retry_in: 0 };
        io.open(engine);
        io
    }

    pub fn status(&self) -> &DeviceStatus {
        &self.status
    }

    pub fn config(&self) -> &DeviceConfig {
        &self.cfg
    }

    /// Change de carte en conservant l'état du moteur.
    pub fn reconfigure(&mut self, cfg: DeviceConfig) -> Result<(), String> {
        let e = self.close().ok_or("moteur audio injoignable, redémarrez l'application")?;
        self.cfg = cfg;
        self.open(e);
        match (&self.status.message, self.status.mode.as_str()) {
            (Some(m), "virtual" | "lost") => Err(m.clone()),
            _ => Ok(()),
        }
    }

    fn close(&mut self) -> Option<Engine> {
        self.handle.post(Msg::PhonesLink(None));
        self.handle.post(Msg::Input(None));
        match self.backend.take()? {
            Backend::Virtual(n) => n.stop(),
            Backend::Real(io) => {
                let RealIo { main, phones, input, back, .. } = *io;
                drop((phones, input));
                let _ = main.pause();
                drop(main);
                back.recv_timeout(Duration::from_secs(5)).ok()
            }
        }
    }

    fn open(&mut self, engine: Engine) {
        let engine_rate = engine.sample_rate();
        match self.try_real(engine) {
            Ok(()) => self.retry_in = 0,
            Err(failed) => {
                let (engine, msg) = *failed;
                tracing::warn!(reason = %msg, "pas de carte son utilisable, sortie virtuelle");
                self.status = DeviceStatus {
                    mode: "virtual".into(),
                    output: "Sortie virtuelle (silencieuse)".into(),
                    output_channels: 4,
                    device_rate: engine_rate,
                    engine_rate,
                    buffer_frames: 256,
                    latency_ms: 256_000.0 / engine_rate as f32,
                    message: Some(msg),
                    ..DeviceStatus::default()
                };
                self.backend = NullDevice::start(engine, 256, 4).ok().map(Backend::Virtual);
            }
        }
    }

    fn try_real(&mut self, engine: Engine) -> Result<(), Box<(Engine, String)>> {
        let engine_rate = engine.sample_rate();
        let shared = self.handle.shared_arc();
        let prepared = (|| {
            let d = find(self.cfg.output.as_deref(), true)?;
            let ranges = d.supported_output_configs().map_err(|e| e.to_string())?;
            let want = self.cfg.sample_rate.unwrap_or(engine_rate);
            let c = choose(ranges, d.default_output_config().ok(), want, 4, self.cfg.buffer_frames)?;
            Ok::<_, String>((d, c))
        })();
        let (d, c) = match prepared {
            Ok(x) => x,
            Err(m) => return Err(Box::new((engine, m))),
        };
        let (back_tx, back) = channel();
        let lost = Lost::default();
        let aux_lost = Lost::default();
        let slot = Slot { engine: Some(engine), back: back_tx };
        let built = by_format!(c.format, main_stream(&d, c.cfg, slot, shared.clone(), lost.clone()));
        // En cas d'échec, `Slot::drop` a déjà renvoyé le moteur dans le canal.
        let recover = |m: String| match back.recv_timeout(Duration::from_secs(5)) {
            Ok(e) => Box::new((e, m)),
            Err(_) => {
                // Le pilote n'a pas rendu le moteur : on repart avec un moteur neuf, décks vides.
                tracing::error!("moteur perdu par le pilote audio");
                Box::new((EngineHandle::new(engine_rate).0, m))
            }
        };
        let main = match built {
            Ok(s) => s,
            Err(m) => return Err(recover(m)),
        };
        if let Err(e) = main.play() {
            drop(main);
            return Err(recover(e.to_string()));
        }
        let buffer_frames = main.buffer_size().unwrap_or(match c.cfg.buffer_size {
            BufferSize::Fixed(n) => n,
            BufferSize::Default => 0,
        });
        let mut st = DeviceStatus {
            mode: "real".into(),
            output: label(&d),
            output_channels: c.cfg.channels,
            device_rate: c.cfg.sample_rate,
            engine_rate,
            buffer_frames,
            latency_ms: buffer_frames as f32 * 1_000.0 / c.cfg.sample_rate as f32,
            ..DeviceStatus::default()
        };
        let mut notes = Vec::new();
        let phones = self.cfg.phones.clone().filter(|s| !s.is_empty()).and_then(|id| {
            match self.open_phones(&id, engine_rate, buffer_frames.max(256), &aux_lost) {
                Ok((s, name)) => {
                    st.phones = Some(name);
                    Some(s)
                }
                Err(m) => {
                    notes.push(format!("casque : {m}"));
                    None
                }
            }
        });
        let input = self.cfg.input.clone().filter(|s| !s.is_empty()).and_then(|id| {
            match self.open_input(&id, engine_rate, &aux_lost) {
                Ok((s, name)) => {
                    st.input = Some(name);
                    Some(s)
                }
                Err(m) => {
                    notes.push(format!("entrée : {m}"));
                    None
                }
            }
        });
        st.message = (!notes.is_empty()).then(|| notes.join(" ; "));
        self.status = st;
        self.backend = Some(Backend::Real(Box::new(RealIo { main, phones, input, back, lost, aux_lost })));
        Ok(())
    }

    fn open_phones(&self, id: &str, engine_rate: u32, buf: u32, lost: &Lost) -> Result<(cpal::Stream, String), String> {
        let d = find(Some(id), true)?;
        let ranges = d.supported_output_configs().map_err(|e| e.to_string())?;
        let c = choose(ranges, d.default_output_config().ok(), engine_rate, 2, self.cfg.buffer_frames)?;
        let (tx, rx) = RingBuffer::new(engine_rate as usize);
        let rd = DriftReader::new(rx, engine_rate, c.cfg.sample_rate, (buf as usize * 3).max(1_024));
        let s = by_format!(c.format, phones_stream(&d, c.cfg, rd, self.handle.shared_arc(), lost.clone()))?;
        s.play().map_err(|e| e.to_string())?;
        self.handle.post(Msg::PhonesLink(Some(Box::new(tx))));
        Ok((s, label(&d)))
    }

    fn open_input(&self, id: &str, engine_rate: u32, lost: &Lost) -> Result<(cpal::Stream, String), String> {
        let d = find(Some(id), false)?;
        let ranges = d.supported_input_configs().map_err(|e| e.to_string())?;
        let c = choose(ranges, d.default_input_config().ok(), engine_rate, 4, self.cfg.buffer_frames)?;
        let (tx, rx) = RingBuffer::new(engine_rate as usize / 2);
        let s = by_format!(c.format, input_stream(&d, c.cfg, tx, engine_rate, self.handle.shared_arc(), lost.clone()))?;
        s.play().map_err(|e| e.to_string())?;
        self.handle.post(Msg::Input(Some(Box::new(rx))));
        Ok((s, label(&d)))
    }

    /// À appeler environ deux fois par seconde : gère le débranchement et la reconnexion à chaud.
    /// Renvoie `true` si l'état a changé.
    pub fn supervise(&mut self) -> bool {
        match &self.backend {
            Some(Backend::Real(io)) => {
                let (lost, aux_lost) = (&io.lost, &io.aux_lost);
                if lost.load(Ordering::Acquire) || aux_lost.swap(false, Ordering::AcqRel) {
                    let main_gone = lost.load(Ordering::Acquire);
                    if let Some(e) = self.close() {
                        self.open(e);
                    }
                    if main_gone && self.status.mode == "virtual" {
                        self.status.mode = "lost".into();
                        self.status.message =
                            Some("Carte son débranchée. Lecture maintenue, reconnexion automatique.".into());
                        self.retry_in = 4;
                    }
                    return true;
                }
                false
            }
            Some(Backend::Virtual(_)) => {
                // Pas de carte au démarrage, ou carte perdue : nouvel essai toutes les 2 s.
                if self.retry_in > 0 {
                    self.retry_in -= 1;
                    return false;
                }
                self.retry_in = 4;
                if find(self.cfg.output.as_deref(), true).is_err() {
                    return false;
                }
                let (mode, message) = (self.status.mode.clone(), self.status.message.clone());
                if let Some(e) = self.close() {
                    self.open(e);
                }
                if self.status.mode == "real" {
                    return true;
                }
                self.status.mode = mode;
                self.status.message = message;
                self.retry_in = 20;
                false
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::DeckCmd;

    #[test]
    fn engine_survives_device_changes_without_hardware() {
        let (e, h) = EngineHandle::new(48_000);
        h.deck(0, DeckCmd::Fader { value: 0.25 });
        let mut io = AudioIo::start(
            e,
            h.clone(),
            DeviceConfig { output: Some("alsa:carte_absente".into()), ..Default::default() },
        );
        assert_eq!(io.status().mode, "virtual");
        std::thread::sleep(Duration::from_millis(60));
        assert!(io.reconfigure(DeviceConfig { output: Some("n'importe quoi".into()), ..Default::default() }).is_err());
        std::thread::sleep(Duration::from_millis(60));
        assert!((h.state().decks[0].fader - 0.25).abs() < 1e-6, "l'état survit au changement");
        assert!(h.state().frames > 2_000);
        for _ in 0..10 {
            io.supervise();
        }
        assert!(list_devices().len() < 1_000);
    }

    #[test]
    fn rate_adapter_keeps_pitch() {
        for dev in [44_100u32, 96_000] {
            let (mut e, h) = EngineHandle::new(48_000);
            let tone: Vec<Frame> = (0..48_000 * 3)
                .map(|i| {
                    let v = (std::f64::consts::TAU * 1_000.0 * i as f64 / 48_000.0).sin() as f32 * 0.5;
                    [v, v]
                })
                .collect();
            h.load(
                0,
                crate::deck::LoadedTrack {
                    load_id: 0,
                    audio: Arc::new(crate::buffer::TrackBuffer::from_frames(48_000, &tone)),
                    grid: None,
                    stems: None,
                    gain_db: 0.0,
                    cue_sec: 0.0,
                    hotcues: [None; crate::NUM_HOTCUES],
                },
            );
            h.deck(0, DeckCmd::Play);
            let mut a = RateAdapter::new(48_000, dev, 2);
            let mut out = vec![0.0; dev as usize * 4];
            a.fill(&mut e, &mut out);
            let l: Vec<f32> = out.chunks(2).skip(dev as usize / 2).map(|f| f[0]).collect();
            let up = l.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f64;
            let hz = up / (l.len() as f64 / dev as f64);
            assert!((hz - 1_000.0).abs() < 2.0, "{dev} : {hz}");
        }
    }

    #[test]
    fn drift_reader_tracks_a_foreign_clock() {
        // La seconde carte tourne 200 ppm plus vite que la première pendant 5 minutes simulées.
        let (mut tx, rx) = RingBuffer::new(48_000);
        let mut r = DriftReader::new(rx, 48_000, 48_000, 1_536);
        let mut due = 0.0f64;
        let mut out = [[0.0f32; 2]; 256];
        let mut gaps = 0;
        for i in 0..56_250u32 {
            for k in 0..256u32 {
                let v = (0.05 * (i as f32 * 256.0 + k as f32) % std::f32::consts::TAU).sin();
                let _ = tx.push([v, v]);
            }
            due += 256.0 * 1.0002;
            while due >= 256.0 {
                due -= 256.0;
                r.read(&mut out);
                if i > 200 && !r.primed {
                    gaps += 1;
                }
            }
        }
        assert_eq!(gaps, 0);
        assert!((r.fill - 1_536.0).abs() < 800.0, "{}", r.fill);
    }
}
