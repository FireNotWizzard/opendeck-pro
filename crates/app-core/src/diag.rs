//! Mesures en direct, autotest du moteur et rapport de diagnostic anonymisé.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::commands::{BusId, DeckCmd, FxCmd};
use opendeck_engine::deck::LoadedTrack;
use opendeck_engine::dvs::timecode;
use opendeck_engine::encode::{AudioFormat, create};
use opendeck_engine::fx::PRESETS;
use opendeck_engine::{EngineHandle, Frame, NUM_HOTCUES};
use serde::Serialize;
use serde_json::{Value, json};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::{App, Result, text};

pub struct Meters {
    pub quiet_since: Instant,
    pub failed: HashSet<i64>,
    sys: System,
    pub cpu: f32,
    pub ram_mb: u64,
    /// Messages de contrôleurs : pendant la dernière seconde, puis depuis le démarrage.
    pub midi_rate: u32,
    pub midi_total: u64,
    /// Plus longue file d'attente devant le fil des contrôleurs.
    pub midi_queue: u32,
    at: Instant,
}

impl Meters {
    pub fn new() -> Self {
        Self {
            quiet_since: Instant::now(),
            failed: HashSet::new(),
            sys: System::new(),
            cpu: 0.0,
            ram_mb: 0,
            midi_rate: 0,
            midi_total: 0,
            midi_queue: 0,
            at: Instant::now(),
        }
    }

    /// Appelé chaque seconde. `midi` : messages reçus et plus longue file d'attente.
    pub fn refresh(&mut self, midi: Option<(u64, u32)>) {
        let (total, queue) = midi.unwrap_or_default();
        let secs = self.at.elapsed().as_secs_f32().max(0.1);
        // Le compteur repart de zéro quand la recherche de contrôleurs redémarre.
        self.midi_rate = (total.saturating_sub(self.midi_total) as f32 / secs).round() as u32;
        (self.midi_total, self.midi_queue, self.at) = (total, queue, Instant::now());
        let pid = Pid::from_u32(std::process::id());
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        if let Some(p) = self.sys.process(pid) {
            self.cpu = p.cpu_usage();
            self.ram_mb = p.memory() >> 20;
        }
    }
}

/// Résultat de la boucle audio interne.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfTest {
    pub ok: bool,
    /// Écart de niveau d'une sinusoïde à travers toute la chaîne, en dB.
    pub gain_error_db: f32,
    /// Distorsion et bruit, en dB sous le signal.
    pub thdn_db: f32,
    pub latency_samples: usize,
    /// Durée de calcul la plus longue d'un bloc de 256 trames, avec quatre decks et douze effets.
    pub worst_block_ms: f32,
    pub budget_ms: f32,
    pub finite: bool,
}

/// Fait passer un signal connu dans un moteur indépendant : n'interrompt jamais la musique en cours.
pub fn self_test(sr: u32) -> SelfTest {
    let f = 1_000.0f64;
    let sine: Vec<[f32; 2]> = (0..sr as usize * 3)
        .map(|i| [((i as f64 * f / sr as f64).fract() * std::f64::consts::TAU).sin() as f32 * 0.25; 2])
        .collect();
    let (mut e, h) = EngineHandle::new(sr);
    let audio = Arc::new(TrackBuffer::from_frames(sr, &sine));
    let load = |d: usize| {
        h.load(
            d,
            LoadedTrack {
                load_id: 0,
                audio: audio.clone(),
                grid: None,
                stems: None,
                gain_db: 0.0,
                cue_sec: 0.0,
                hotcues: [None; NUM_HOTCUES],
            },
        );
    };
    load(0);
    h.deck(0, DeckCmd::SetKeylock { on: false });
    let mut out: Vec<f32> = vec![];
    let mut buf = vec![0.0f32; 256 * 2];
    for i in 0..(sr as usize / 256) {
        if i == 40 {
            h.deck(0, DeckCmd::Play);
        }
        e.process(&mut buf, 2);
        out.extend(buf.iter().step_by(2));
    }
    let start = out.iter().position(|x| x.abs() > 1e-4).unwrap_or(out.len());
    let latency = start.saturating_sub(40 * 256);
    let seg = &out[(start + sr as usize / 5).min(out.len())..];
    // Un nombre entier de périodes (10 ms en contiennent dix), sinon le reste passerait pour du bruit.
    let seg = &seg[..seg.len() - seg.len() % (sr as usize / 100)];
    // Projection sur la sinusoïde : le reste est distorsion et bruit.
    let (mut s, mut c, mut p) = (0.0f64, 0.0f64, 0.0f64);
    for (i, x) in seg.iter().enumerate() {
        let w = i as f64 * f / sr as f64 * std::f64::consts::TAU;
        s += *x as f64 * w.sin();
        c += *x as f64 * w.cos();
        p += (*x as f64).powi(2);
    }
    let n = seg.len().max(1) as f64;
    let amp = 2.0 * (s * s + c * c).sqrt() / n;
    let signal = amp * amp / 2.0;
    let noise = (p / n - signal).max(1e-16);
    let gain_error_db = (20.0 * (amp / 0.25).max(1e-9).log10()) as f32;
    let thdn_db = (10.0 * (noise / signal.max(1e-16)).log10()) as f32;

    // Charge maximale raisonnable : quatre decks étirés et trois effets chacun.
    for d in 0..4 {
        load(d);
        for (slot, k) in [12, 23, 30].into_iter().enumerate() {
            let bus = BusId::Deck(d as u8);
            h.send(FxCmd::Load { bus, slot: slot as u8, setup: PRESETS[k + d].setup });
            h.send(FxCmd::Enable { bus, slot: slot as u8, on: true });
        }
        h.deck(d, DeckCmd::SetKeylock { on: true });
        h.deck(d, DeckCmd::SetTempo { value: 0.05 });
        h.deck(d, DeckCmd::Play);
    }
    (0..60).for_each(|_| e.process(&mut buf, 2));
    let (mut worst, mut finite) = (0.0f32, out.iter().all(|x| x.is_finite()));
    for _ in 0..200 {
        let t = Instant::now();
        e.process(&mut buf, 2);
        worst = worst.max(t.elapsed().as_secs_f32() * 1_000.0);
        finite &= buf.iter().all(|x| x.is_finite() && x.abs() <= 1.0);
    }
    let budget_ms = 256.0 / sr as f32 * 1_000.0;
    let ok = finite && gain_error_db.abs() < 0.2 && thdn_db < -60.0 && worst < budget_ms;
    SelfTest { ok, gain_error_db, thdn_db, latency_samples: latency, worst_block_ms: worst, budget_ms, finite }
}

impl App {
    /// Rapport exportable : ni chemin, ni titre, ni identifiant de machine, ni secret.
    pub fn diagnostic(&self) -> Result<Value> {
        let st = self.engine.state();
        let s = self.settings();
        let stats = self.lib.stats().map_err(|e| e.to_string())?;
        let (cpu, ram, failed, midi) = {
            let m = self.meters.lock();
            let midi = json!({ "messages": m.midi_total, "perSecond": m.midi_rate, "queueMax": m.midi_queue, "dropped": st.dropped_cmds });
            (m.cpu, m.ram_mb, m.failed.len(), midi)
        };
        let q = self.analysis_status();
        let queue = json!({ "pending": q.pending, "running": q.running, "paused": q.paused });
        let audio = self.audio.lock().as_ref().map(|a| {
            let a = a.status();
            json!({ "mode": a.mode, "channels": a.output_channels, "deviceRate": a.device_rate, "engineRate": a.engine_rate,
                "bufferFrames": a.buffer_frames, "latencyMs": a.latency_ms, "secondCard": a.phones.is_some(), "input": a.input.is_some(),
                "message": a.message })
        });
        let hw: Vec<Value> = self
            .hw
            .lock()
            .devices
            .iter()
            .map(|d| json!({ "transport": d.transport, "connected": d.connected, "profile": d.profile, "problem": d.problem }))
            .collect();
        let stems = self.stems_info();
        Ok(json!({
            "app": { "version": env!("CARGO_PKG_VERSION"), "os": System::long_os_version(), "kernel": System::kernel_version(),
                "arch": std::env::consts::ARCH, "cores": std::thread::available_parallelism().map_or(0, |n| n.get()),
                "lang": s.lang, "processCpu": cpu, "processRamMb": ram },
            "audio": audio,
            "engine": { "callbacks": st.callbacks, "xruns": st.xruns, "overruns": st.overruns, "droppedCommands": st.dropped_cmds,
                "dspLoad": st.dsp_load, "dspPeak": st.dsp_peak, "triggerMs": st.trigger_ms, "triggerPeakMs": st.trigger_peak_ms },
            "selfTest": self_test(self.engine.sample_rate()),
            "library": { "tracks": stats.tracks, "analyzed": stats.analyzed, "missing": stats.missing, "crates": stats.crates,
                "analysisFailures": failed, "analysis": queue, "integrity": self.lib.check_integrity().map(|v| v.len()).unwrap_or(usize::MAX) },
            "hardware": hw,
            "controllerTraffic": midi,
            "stems": { "engine": stems["engine"], "provider": s.stems.provider, "quality": s.stems.quality },
            "ffmpeg": opendeck_engine::decode::ffmpeg_path().is_some(),
        }))
    }
}

impl App {
    /// Quinze minutes au plus : le code de 20 bits se répète au-delà de dix-sept.
    pub(crate) fn write_timecode(self: &Arc<Self>, path: PathBuf, minutes: u32) -> Result<u64> {
        const SR: u32 = 44_100;
        let frames = u64::from(SR) * 60 * u64::from(minutes.clamp(1, 15));
        self.jobs.spawn(&self.bus, "export", "Timecode".into(), move |c| {
            let mut enc = create(&path, AudioFormat::Wav, SR).map_err(text)?;
            let mut code = timecode(f64::from(SR));
            let mut done = 0;
            while done < frames {
                if c.cancelled() {
                    drop(enc);
                    let _ = std::fs::remove_file(&path);
                    return Err("export annulé".into());
                }
                let block: Vec<Frame> = code.by_ref().take(65_536.min((frames - done) as usize)).collect();
                enc.write(&block).map_err(text)?;
                done += block.len() as u64;
                c.progress(done as f32 / frames as f32);
            }
            enc.finish().map_err(text)?;
            Ok(serde_json::json!({ "file": path }))
        })
    }
}
