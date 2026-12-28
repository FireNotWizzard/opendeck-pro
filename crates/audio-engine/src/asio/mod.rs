//! Cartes son ASIO sous Windows, sans le kit de Steinberg : l'application parle directement aux pilotes installés,
//! au travers de leur objet COM. Présentées à `cpal` comme un hôte personnalisé, elles passent par le même chemin que
//! les autres cartes.
//!
//! ASIO est une marque déposée de Steinberg Media Technologies GmbH.

mod driver;
#[cfg(not(windows))]
mod fake;
mod host;
mod stream;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
use fake as os;
#[cfg(windows)]
use windows as os;

use std::fmt;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{
    BufferSize, Data, DeviceDescription, DeviceDescriptionBuilder, DeviceId, Error, ErrorKind, InputCallbackInfo,
    InputStreamTimestamp, OutputCallbackInfo, OutputStreamTimestamp, SampleFormat, StreamConfig, StreamInstant,
    SupportedBufferSize, SupportedStreamConfig, SupportedStreamConfigRange,
};
use parking_lot::Mutex;

use host::{Caps, MAX_INPUTS, MAX_OUTPUTS};
use stream::{Dir, Hook};

/// Début des identifiants de carte : `asio:Nom du pilote`.
pub const PREFIX: &str = "asio:";
pub const HOST: &str = "ASIO";

/// Pilote installé. Ses voies et fréquences ne sont connues qu'après une première ouverture.
pub struct Installed {
    pub name: String,
    pub label: String,
    pub known: Option<Known>,
}

#[derive(Default)]
pub struct Known {
    pub inputs: u16,
    pub outputs: u16,
    pub rates: Vec<u32>,
}

pub fn installed() -> Vec<Installed> {
    let known = |c: Caps| Known { inputs: c.inputs, outputs: c.outputs, rates: c.rates };
    os::drivers()
        .into_iter()
        .map(|e| Installed { known: host::seen(&e.name).map(known), name: e.name, label: e.label })
        .collect()
}

pub fn find(name: &str) -> Option<cpal::Device> {
    let e = os::drivers().into_iter().find(|e| e.name == name)?;
    Some(cpal::platform::CustomDevice::from_device(Device { name: e.name.into(), label: e.label.into() }).into())
}

/// Demande au pilote d'ouvrir sa fenêtre de réglages.
pub fn control_panel(name: &str) -> Result<(), String> {
    let name = name.to_string();
    let open = move |h: &mut host::Host| {
        if let Err(e) = h.panel(&name) {
            tracing::warn!(reason = %e, "fenêtre du pilote ASIO");
        }
    };
    host::post(open).map_err(|e| e.to_string())
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Device {
    name: Arc<str>,
    label: Arc<str>,
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIX}{}", self.name)
    }
}

impl fmt::Display for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// Pilote ouvert, partagé entre la sortie et l'entrée d'une même carte. Refermé avec le dernier flux.
struct Session {
    name: Arc<str>,
    rate: u32,
    frames: u32,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Attendre la fermeture permet de rouvrir aussitôt la même carte.
        let _ = host::run(host::Host::close);
    }
}

static SESSION: Mutex<Weak<Session>> = Mutex::new(Weak::new());

impl Device {
    fn caps(&self) -> Result<Caps, Error> {
        let name = self.name.clone();
        host::run(move |h| h.caps(&name))?
    }

    fn ranges(&self, channels: impl Fn(&Caps) -> u16) -> Result<std::vec::IntoIter<SupportedStreamConfigRange>, Error> {
        let c = self.caps()?;
        let ch = channels(&c);
        let size = SupportedBufferSize::Range { min: c.buffers.min, max: c.buffers.max };
        let range = |r: &u32| SupportedStreamConfigRange::new(ch, *r, *r, size, SampleFormat::F32);
        Ok(c.rates.iter().filter(|_| ch > 0).map(range).collect::<Vec<_>>().into_iter())
    }

    fn default(&self, channels: impl Fn(&Caps) -> u16) -> Result<SupportedStreamConfig, Error> {
        let c = self.caps()?;
        let size = SupportedBufferSize::Range { min: c.buffers.min, max: c.buffers.max };
        match channels(&c) {
            0 => Err(ErrorKind::UnsupportedConfig.into()),
            ch => Ok(SupportedStreamConfig::new(ch, c.rate, size, SampleFormat::F32)),
        }
    }

    fn build(
        &self,
        dir: Dir,
        cfg: StreamConfig,
        f: SampleFormat,
        hook: Hook,
        on_error: host::OnError,
    ) -> Result<Stream, Error> {
        let refuse = |k, m: &str| Err(Error::with_message(k, m.to_string()));
        if f != SampleFormat::F32 {
            return refuse(ErrorKind::UnsupportedConfig, "le pilote ASIO attend des échantillons flottants");
        }
        let mut current = SESSION.lock();
        let session = match current.upgrade() {
            Some(s) if s.name != self.name => {
                return refuse(ErrorKind::DeviceBusy, "un seul pilote ASIO peut tourner à la fois");
            }
            Some(s) => {
                if stream::hooked(dir) {
                    return refuse(
                        ErrorKind::DeviceBusy,
                        "cette carte ASIO est déjà la sortie principale : le casque passe par ses autres sorties",
                    );
                }
                let same = dir == Dir::Input || host::run(host::Host::outputs)?? == cfg.channels;
                if s.rate != cfg.sample_rate || !same {
                    return refuse(
                        ErrorKind::UnsupportedConfig,
                        "la carte ASIO est déjà ouverte avec d'autres réglages",
                    );
                }
                s
            }
            None => {
                let (name, rate) = (self.name.clone(), cfg.sample_rate);
                // Une entrée seule ouvre aussi une paire de sorties, muettes : des pilotes refusent de tourner sans.
                let outputs = if dir == Dir::Output { cfg.channels } else { 2 };
                let size = match cfg.buffer_size {
                    BufferSize::Fixed(n) => Some(n),
                    BufferSize::Default => None,
                };
                let frames = host::run(move |h| h.open(&name, outputs, rate, size))??;
                let s = Arc::new(Session { name: self.name.clone(), rate, frames });
                *current = Arc::downgrade(&s);
                s
            }
        };
        // `Stream` reprend ce verrou en se fermant, y compris si la suite échoue.
        drop(current);
        let s = Stream { session: Some(session), dir, epoch: Instant::now() };
        stream::hook(dir, Some(hook)).map_err(|m| Error::with_message(ErrorKind::StreamInvalidated, m))?;
        host::run(move |h| h.listen(dir, on_error))??;
        Ok(s)
    }
}

fn instant(epoch: Instant) -> StreamInstant {
    let d = epoch.elapsed();
    StreamInstant::new(d.as_secs(), d.subsec_nanos())
}

impl DeviceTrait for Device {
    type SupportedInputConfigs = std::vec::IntoIter<SupportedStreamConfigRange>;
    type SupportedOutputConfigs = std::vec::IntoIter<SupportedStreamConfigRange>;
    type Stream = Stream;

    fn description(&self) -> Result<DeviceDescription, Error> {
        Ok(DeviceDescriptionBuilder::new(&self.label).driver(&self.name).build())
    }

    fn id(&self) -> Result<DeviceId, Error> {
        Ok(DeviceId::new(cpal::HostId::Custom, &self.name))
    }

    fn supported_input_configs(&self) -> Result<Self::SupportedInputConfigs, Error> {
        self.ranges(|c| c.inputs.min(MAX_INPUTS))
    }

    fn supported_output_configs(&self) -> Result<Self::SupportedOutputConfigs, Error> {
        self.ranges(|c| c.outputs.min(MAX_OUTPUTS))
    }

    fn default_input_config(&self) -> Result<SupportedStreamConfig, Error> {
        self.default(|c| c.inputs.min(MAX_INPUTS))
    }

    fn default_output_config(&self) -> Result<SupportedStreamConfig, Error> {
        self.default(|c| c.outputs.min(MAX_OUTPUTS))
    }

    fn build_input_stream_raw<D, E>(
        &self,
        config: StreamConfig,
        format: SampleFormat,
        mut data: D,
        error: E,
        _: Option<Duration>,
    ) -> Result<Stream, Error>
    where
        D: FnMut(&Data, &InputCallbackInfo) + Send + 'static,
        E: FnMut(Error) + Send + 'static,
    {
        let epoch = Instant::now();
        let hook = move |b: &mut [f32]| {
            // SAFETY : `b` décrit exactement cette mémoire, empruntée le temps de l'appel.
            let d = unsafe { Data::from_parts(b.as_mut_ptr().cast(), b.len(), SampleFormat::F32) };
            let now = instant(epoch);
            data(&d, &InputCallbackInfo::new(InputStreamTimestamp { callback: now, capture: now }));
        };
        self.build(Dir::Input, config, format, Box::new(hook), Box::new(error))
    }

    fn build_output_stream_raw<D, E>(
        &self,
        config: StreamConfig,
        format: SampleFormat,
        mut data: D,
        error: E,
        _: Option<Duration>,
    ) -> Result<Stream, Error>
    where
        D: FnMut(&mut Data, &OutputCallbackInfo) + Send + 'static,
        E: FnMut(Error) + Send + 'static,
    {
        let epoch = Instant::now();
        let hook = move |b: &mut [f32]| {
            // SAFETY : comme pour l'entrée.
            let mut d = unsafe { Data::from_parts(b.as_mut_ptr().cast(), b.len(), SampleFormat::F32) };
            let now = instant(epoch);
            data(&mut d, &OutputCallbackInfo::new(OutputStreamTimestamp { callback: now, playback: now }));
        };
        self.build(Dir::Output, config, format, Box::new(hook), Box::new(error))
    }
}

pub struct Stream {
    /// Toujours présent, sauf pendant la fermeture.
    session: Option<Arc<Session>>,
    dir: Dir,
    epoch: Instant,
}

impl StreamTrait for Stream {
    fn play(&self) -> Result<(), Error> {
        host::run(host::Host::start)?
    }

    /// L'arrêt vaut pour la carte entière : l'entrée et la sortie ont la même horloge.
    fn pause(&self) -> Result<(), Error> {
        host::run(host::Host::pause)?
    }

    fn now(&self) -> StreamInstant {
        instant(self.epoch)
    }

    fn buffer_size(&self) -> Result<u32, Error> {
        self.session.as_ref().map(|s| s.frames).ok_or_else(|| ErrorKind::StreamInvalidated.into())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Le traitement est rendu tout de suite, même si le pilote ne répond plus : il contient le moteur audio.
        let _ = stream::hook(self.dir, None);
        let _open = SESSION.lock();
        self.session = None;
    }
}

#[cfg(all(test, not(windows)))]
mod tests;
