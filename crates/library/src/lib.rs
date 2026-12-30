//! Bibliothèque musicale d'OpenDeck Pro.

pub mod db;
pub mod duplicates;
pub mod error;
pub mod health;
pub mod interop;
pub mod matching;
pub mod model;
pub mod organize;
pub mod paths;
pub mod remote;
pub mod scan;
pub mod schema;
pub mod search;
pub mod smart;
pub mod tags;
pub mod validate;
pub mod wanted;
pub mod watch;

pub use db::{Added, Library, TrackPatch};
pub use error::{LibError, Result};
pub use model::*;
pub use smart::Rule;
