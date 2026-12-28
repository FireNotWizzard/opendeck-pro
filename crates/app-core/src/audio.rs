//! Sortie audio : vraies cartes son avec la fonctionnalité `hardware`, sortie virtuelle sinon (tests,
//! serveur de développement, machine sans audio).

use opendeck_engine::nulldev::NullDevice;
use opendeck_engine::{Engine, EngineHandle};

#[cfg(feature = "hardware")]
use opendeck_engine::device;
#[cfg(feature = "hardware")]
pub use opendeck_engine::device::{DeviceConfig, DeviceInfo, DeviceStatus};

#[cfg(not(feature = "hardware"))]
pub use types::{DeviceConfig, DeviceInfo, DeviceStatus};

/// Mêmes structures que `opendeck_engine::device`, disponibles sans la dépendance à cpal.
#[cfg(not(feature = "hardware"))]
mod types {
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    pub struct DeviceConfig {
        pub output: Option<String>,
        pub phones: Option<String>,
        pub input: Option<String>,
        pub sample_rate: Option<u32>,
        pub buffer_frames: Option<u32>,
    }

    #[derive(Clone, Debug, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DeviceInfo {
        pub host: String,
        pub id: String,
        pub name: String,
        pub known: bool,
        pub outputs: u16,
        pub inputs: u16,
        pub default_output: bool,
        pub default_input: bool,
        pub sample_rates: Vec<u32>,
    }

    #[derive(Clone, Debug, Default, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DeviceStatus {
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
}

pub fn list_devices() -> Vec<DeviceInfo> {
    #[cfg(feature = "hardware")]
    return device::list_devices();
    #[cfg(not(feature = "hardware"))]
    vec![]
}

/// Fenêtre de réglages du pilote d'une carte ASIO.
pub fn control_panel(id: &str) -> Result<(), String> {
    #[cfg(feature = "hardware")]
    return device::control_panel(id);
    #[cfg(not(feature = "hardware"))]
    Err(format!("la carte {id} n'est pas accessible"))
}

pub struct Virtual {
    cfg: DeviceConfig,
    dev: Option<NullDevice>,
    status: DeviceStatus,
}

impl Virtual {
    fn start(engine: Engine, cfg: DeviceConfig) -> Self {
        let n = cfg.buffer_frames.unwrap_or(256).clamp(32, 4_096);
        let sr = engine.sample_rate();
        let mut status = DeviceStatus {
            mode: "virtual".into(),
            output: "Sortie virtuelle".into(),
            output_channels: 4,
            device_rate: sr,
            engine_rate: sr,
            buffer_frames: n,
            latency_ms: n as f32 / sr as f32 * 1_000.0,
            ..Default::default()
        };
        let dev = NullDevice::start(engine, n as usize, 4).map_err(|e| status.message = Some(e.to_string())).ok();
        Self { cfg, dev, status }
    }
}

pub enum AudioIo {
    Virtual(Box<Virtual>),
    #[cfg(feature = "hardware")]
    Real(Box<device::AudioIo>),
}

impl AudioIo {
    pub fn preferred_rate(cfg: &DeviceConfig) -> u32 {
        #[cfg(feature = "hardware")]
        return device::AudioIo::preferred_rate(cfg);
        #[cfg(not(feature = "hardware"))]
        cfg.sample_rate.filter(|r| (44_100..=192_000).contains(r)).unwrap_or(48_000)
    }

    #[cfg_attr(not(feature = "hardware"), allow(unused_variables))]
    pub fn start(engine: Engine, handle: EngineHandle, cfg: DeviceConfig, force_virtual: bool) -> Self {
        #[cfg(feature = "hardware")]
        if !force_virtual {
            return Self::Real(Box::new(device::AudioIo::start(engine, handle, cfg)));
        }
        Self::Virtual(Box::new(Virtual::start(engine, cfg)))
    }

    pub fn status(&self) -> &DeviceStatus {
        match self {
            Self::Virtual(v) => &v.status,
            #[cfg(feature = "hardware")]
            Self::Real(r) => r.status(),
        }
    }

    pub fn reconfigure(&mut self, cfg: DeviceConfig) -> Result<(), String> {
        match self {
            Self::Virtual(v) => {
                if v.cfg != cfg {
                    let e = v.dev.take().and_then(NullDevice::stop).ok_or("moteur audio injoignable")?;
                    **v = Virtual::start(e, cfg);
                }
                Ok(())
            }
            #[cfg(feature = "hardware")]
            Self::Real(r) => r.reconfigure(cfg),
        }
    }

    pub fn supervise(&mut self) -> bool {
        match self {
            Self::Virtual(_) => false,
            #[cfg(feature = "hardware")]
            Self::Real(r) => r.supervise(),
        }
    }
}
