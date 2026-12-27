//! Hercules DJ Console Mk2 (VID 06F8, PID B100) : protocole, logique et simulateur.
//!
//! Le plan des octets et des contrôleurs MIDI est dans `profiles/hercules-mk2.json`, pour rester
//! lisible et corrigible sans toucher au code.

mod driver;
mod protocol;
mod sim;

pub use driver::{ButtonMode, Mk2Config, Mk2Driver};
pub use protocol::{Control, ControlKind, Decoder, Layout, LedState, Mk2Event, layout};
pub use sim::{Mk2Sim, SimInput, SimState};
