//! Thread propriétaire du pilote : il le charge, l'ouvre, le surveille et fait tourner la boucle de messages dont ses
//! fenêtres ont besoin.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use cpal::{Error, ErrorKind};
use parking_lot::Mutex;

use super::driver::{BufferInfo, Buffers, Driver};
use super::os::{self, Signal};
use super::stream::{self, CALLBACKS, Dir, Format, OVERLOADS, Port, RESET, Stream, TICKS};

/// Au-delà, l'interface n'a pas d'usage pour les voies et le pilote travaillerait pour rien.
pub const MAX_OUTPUTS: u16 = 16;
/// Deux platines à timecode, ou un micro.
pub const MAX_INPUTS: u16 = 4;
const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
/// Un pilote muet plus longtemps est considéré comme débranché.
const SILENT: Duration = Duration::from_secs(2);
/// Un pilote interrogé puis inutilisé est rendu aux autres logiciels.
const IDLE: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(15);

pub type OnError = Box<dyn FnMut(Error) + Send>;

#[derive(Clone, Debug)]
pub struct Caps {
    pub inputs: u16,
    pub outputs: u16,
    pub rates: Vec<u32>,
    pub rate: u32,
    pub buffers: Buffers,
}

fn err(kind: ErrorKind, m: impl Into<String>) -> Error {
    Error::with_message(kind, m.into())
}

struct Running {
    rate: u32,
    frames: u32,
    outputs: u16,
    started: bool,
    ticks: u32,
    overloads: u32,
    alive: Instant,
    told: bool,
    on_error: Vec<(Dir, OnError)>,
}

struct Loaded {
    name: String,
    driver: Driver,
    running: Option<Running>,
    used: Instant,
}

#[derive(Default)]
pub struct Host {
    loaded: Option<Loaded>,
}

impl Host {
    fn load(&mut self, name: &str) -> Result<&mut Loaded, Error> {
        match &mut self.loaded {
            Some(l) if l.name == name => l.used = Instant::now(),
            Some(l) if l.running.is_some() => {
                let m = format!("un seul pilote ASIO peut tourner à la fois, et « {} » est en service", l.name);
                return Err(err(ErrorKind::DeviceBusy, m));
            }
            _ => {
                self.loaded = None;
                let entry = os::drivers().into_iter().find(|e| e.name == name);
                let entry = entry
                    .ok_or_else(|| err(ErrorKind::DeviceNotAvailable, format!("pilote ASIO « {name} » introuvable")))?;
                let driver = os::load(&entry)
                    .map_err(|m| err(ErrorKind::DeviceNotAvailable, format!("pilote ASIO « {name} » : {m}")))?;
                self.loaded = Some(Loaded { name: name.into(), driver, running: None, used: Instant::now() });
            }
        }
        self.loaded.as_mut().ok_or_else(|| ErrorKind::DeviceNotAvailable.into())
    }

    pub fn caps(&mut self, name: &str) -> Result<Caps, Error> {
        let l = self.load(name)?;
        let refused = |m| err(ErrorKind::DeviceNotAvailable, m);
        let (inputs, outputs) = l.driver.channels().map_err(refused)?;
        let mut buffers = l.driver.buffers().map_err(refused)?;
        // Un flux qui tourne impose ses réglages au second.
        let (rates, rate) = match &l.running {
            Some(r) => {
                buffers = Buffers { min: r.frames, max: r.frames, preferred: r.frames, step: 0 };
                (vec![r.rate], r.rate)
            }
            None => {
                let mut rates: Vec<_> = RATES.into_iter().filter(|r| l.driver.accepts_rate(*r)).collect();
                let rate = l.driver.rate().or(rates.first().copied()).unwrap_or(48_000);
                if rates.is_empty() {
                    rates.push(rate);
                }
                (rates, rate)
            }
        };
        let running = l.running.is_some();
        let caps = Caps { inputs, outputs, rates, rate, buffers };
        if !running {
            SEEN.lock().insert(name.to_string(), caps.clone());
        }
        Ok(caps)
    }

    /// Prépare un flux, encore arrêté et muet. Renvoie la taille de tampon obtenue.
    pub fn open(&mut self, name: &str, outputs: u16, rate: u32, frames: Option<u32>) -> Result<u32, Error> {
        let l = self.load(name)?;
        if l.running.is_some() {
            return Err(err(ErrorKind::DeviceBusy, "ce pilote ASIO est déjà ouvert"));
        }
        let bad = |m| err(ErrorKind::UnsupportedConfig, m);
        let d = &l.driver;
        let (ins, outs) = d.channels().map_err(bad)?;
        let (ins, outs) = (ins.min(MAX_INPUTS), outs.min(outputs));
        d.set_rate(rate).map_err(bad)?;
        // Changer de fréquence peut changer les tailles possibles : on ne les demande qu'ensuite.
        let sizes = d.buffers().map_err(bad)?;
        let wanted = frames.map_or(sizes.preferred, |n| sizes.nearest(n));
        let blank = |is_input: bool, channel: u16| BufferInfo {
            is_input: is_input as i32,
            channel: channel as i32,
            buffers: [std::ptr::null_mut(); 2],
        };
        let mut infos: Vec<_> = (0..ins).map(|c| blank(true, c)).chain((0..outs).map(|c| blank(false, c))).collect();
        let frames = match d.create_buffers(&mut infos, wanted, &CALLBACKS) {
            Ok(()) => wanted,
            // Certains pilotes n'acceptent que la taille choisie dans leur propre fenêtre.
            Err(_) if wanted != sizes.preferred => {
                d.create_buffers(&mut infos, sizes.preferred, &CALLBACKS).map_err(bad)?;
                sizes.preferred
            }
            Err(m) => return Err(bad(m)),
        };
        let port = |i: &BufferInfo| {
            let (input, buffers) = (i.is_input != 0, i.buffers);
            let code = d.sample_type(input, i.channel as u16)?;
            let format = Format::from_code(code).ok_or_else(|| format!("format audio {code} non pris en charge"))?;
            let [Some(a), Some(b)] = buffers.map(std::ptr::NonNull::new) else {
                return Err("tampon absent".to_string());
            };
            Ok(Port { halves: [a, b], format })
        };
        let ready = d.wants_ready().then(|| d.raw());
        let built = infos.iter().map(port).collect::<Result<Vec<_>, _>>().and_then(|mut ports| {
            let outs = ports.split_off(ins as usize);
            stream::install(Some(Stream::new(frames, ports, outs, ready)), rate)
        });
        if let Err(m) = built {
            d.dispose_buffers();
            return Err(bad(m));
        }
        l.running = Some(Running {
            rate,
            frames,
            outputs: outs,
            started: false,
            ticks: TICKS.load(Ordering::Acquire),
            overloads: OVERLOADS.load(Ordering::Relaxed),
            alive: Instant::now(),
            told: false,
            on_error: Vec::new(),
        });
        Ok(frames)
    }

    fn running(&mut self) -> Result<(&Driver, &mut Running), Error> {
        match &mut self.loaded {
            Some(Loaded { driver, running: Some(r), .. }) => Ok((driver, r)),
            _ => Err(err(ErrorKind::StreamInvalidated, "le flux ASIO est fermé")),
        }
    }

    pub fn outputs(&mut self) -> Result<u16, Error> {
        self.running().map(|(_, r)| r.outputs)
    }

    pub fn listen(&mut self, d: Dir, f: OnError) -> Result<(), Error> {
        self.running()?.1.on_error.push((d, f));
        Ok(())
    }

    pub fn start(&mut self) -> Result<(), Error> {
        let (driver, r) = self.running()?;
        if !r.started {
            driver.start().map_err(|m| err(ErrorKind::DeviceNotAvailable, m))?;
            r.started = true;
            r.alive = Instant::now();
        }
        Ok(())
    }

    pub fn pause(&mut self) -> Result<(), Error> {
        let (driver, r) = self.running()?;
        if std::mem::take(&mut r.started) {
            driver.stop();
        }
        Ok(())
    }

    pub fn close(&mut self) {
        let _ = self.pause();
        if let Ok((driver, _)) = self.running() {
            if let Err(m) = stream::install(None, 0) {
                // Un rappel est encore en cours : libérer ses tampons ferait planter l'application.
                tracing::error!(%m, "pilote ASIO abandonné");
                std::mem::forget(self.loaded.take());
                return;
            }
            driver.dispose_buffers();
        }
        self.loaded = None;
    }

    /// Ouvre la fenêtre de réglages du pilote. Elle peut rester ouverte longtemps : ne pas attendre la réponse.
    pub fn panel(&mut self, name: &str) -> Result<(), Error> {
        let l = self.load(name)?;
        let r = l.driver.control_panel().map_err(|m| err(ErrorKind::UnsupportedOperation, m));
        l.used = Instant::now();
        r
    }

    /// Passage régulier. Renvoie le délai avant le prochain.
    fn watch(&mut self) -> Option<Duration> {
        let l = self.loaded.as_mut()?;
        let Some(r) = &mut l.running else {
            if l.used.elapsed() >= IDLE {
                self.loaded = None;
                return None;
            }
            return Some(IDLE);
        };
        let ticks = TICKS.load(Ordering::Acquire);
        if ticks != r.ticks || !r.started {
            (r.ticks, r.alive) = (ticks, Instant::now());
        }
        let overloads = OVERLOADS.load(Ordering::Relaxed);
        let lost = overloads.wrapping_sub(std::mem::replace(&mut r.overloads, overloads));
        if let Some((_, f)) = r.on_error.iter_mut().find(|(d, _)| *d == Dir::Output) {
            (0..lost.min(100)).for_each(|_| f(ErrorKind::Xrun.into()));
        }
        let cause = if RESET.swap(false, Ordering::AcqRel) {
            Some((ErrorKind::StreamInvalidated, "le pilote ASIO demande à être rouvert"))
        } else if r.alive.elapsed() >= SILENT {
            Some((ErrorKind::DeviceNotAvailable, "la carte ASIO ne répond plus"))
        } else {
            None
        };
        if let Some((kind, m)) = cause.filter(|_| !r.told) {
            r.told = true;
            r.on_error.iter_mut().for_each(|(_, f)| f(err(kind, m)));
        }
        Some(Duration::from_millis(250))
    }
}

/// Ce que l'on sait des pilotes déjà ouverts. Les interroger tous d'avance couperait le son de ceux qui prennent la
/// main sur leur carte, et certains affichent une fenêtre si elle est absente.
static SEEN: Mutex<BTreeMap<String, Caps>> = Mutex::new(BTreeMap::new());

pub fn seen(name: &str) -> Option<Caps> {
    SEEN.lock().get(name).cloned()
}

type Job = Box<dyn FnOnce(&mut Host) + Send>;

struct Worker {
    jobs: Mutex<Sender<Job>>,
    signal: Arc<Signal>,
}

fn work(jobs: Receiver<Job>, signal: &Signal) {
    let _com = os::Session::start();
    let mut host = Host::default();
    loop {
        os::pump();
        while let Ok(job) = jobs.try_recv() {
            job(&mut host);
        }
        signal.wait(host.watch());
    }
}

fn worker() -> Result<&'static Worker, Error> {
    static WORKER: OnceLock<Option<Worker>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (tx, rx) = channel();
            let signal = Arc::new(Signal::new()?);
            let s = signal.clone();
            std::thread::Builder::new().name("asio".into()).spawn(move || work(rx, &s)).ok()?;
            Some(Worker { jobs: Mutex::new(tx), signal })
        })
        .as_ref()
        .ok_or_else(|| err(ErrorKind::HostUnavailable, "ASIO indisponible sur cet ordinateur"))
}

/// Confie une tâche au thread ASIO sans attendre.
pub fn post(f: impl FnOnce(&mut Host) + Send + 'static) -> Result<(), Error> {
    let w = worker()?;
    let sent = w.jobs.lock().send(Box::new(f));
    w.signal.set();
    sent.map_err(|_| ErrorKind::HostUnavailable.into())
}

/// Confie une tâche au thread ASIO et attend son résultat.
pub fn run<R: Send + 'static>(f: impl FnOnce(&mut Host) -> R + Send + 'static) -> Result<R, Error> {
    let (tx, rx) = sync_channel(1);
    post(move |h| {
        // Réponse tardive : plus personne ne se servira de ce flux.
        if tx.send(f(h)).is_err() && h.running().is_ok_and(|(_, r)| !r.started) {
            h.close();
        }
    })?;
    rx.recv_timeout(ANSWER).map_err(|_| {
        let m = "le pilote ASIO ne répond pas : fermez sa fenêtre de réglages, ou redémarrez l'application";
        err(ErrorKind::DeviceBusy, m)
    })
}
