//! Moteur audio temps réel d'OpenDeck Pro.
//!
//! Règle d'or : tout ce qui est appelé depuis [`engine::Engine::process`] est sans allocation,
//! sans verrou, sans E/S et sans appel système bloquant. Les échanges avec le reste de
//! l'application passent par des files sans verrou (`rtrb`) et des atomiques ([`shared`]).

#[cfg(all(feature = "device", any(all(windows, target_pointer_width = "64"), all(test, not(windows)))))]
mod asio;
pub mod buffer;
pub mod commands;
pub mod control;
pub mod deck;
pub mod decode;
#[cfg(feature = "device")]
pub mod device;
pub mod direct;
pub mod dsp;
pub mod dvs;
pub mod encode;
pub mod engine;
pub mod fx;
pub mod grid;
pub mod jam;
pub mod nulldev;
pub mod pattern;
pub mod recorder;
pub mod sampler;
pub mod shared;
pub mod stemset;
pub mod synth;
pub mod timeline;

/// Trame stéréo.
pub type Frame = [f32; 2];

/// Taille maximale d'un sous-bloc de traitement interne.
pub const MAX_BLOCK: usize = 128;
pub const NUM_DECKS: usize = 4;
pub const NUM_STEMS: usize = 5;
pub const NUM_HOTCUES: usize = 16;
pub const NUM_SAMPLER_SLOTS: usize = 16;
pub const NUM_SAMPLER_BANKS: usize = 4;

pub use commands::{BusId, DeckCmd, EngineCmd, MixerCmd};
pub use control::EngineHandle;
pub use direct::{Direct, HardwarePort, Param};
pub use engine::Engine;
