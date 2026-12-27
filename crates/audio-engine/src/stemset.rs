//! Jeu de stems d'un morceau, rempli progressivement par le moteur de séparation.

use std::sync::Arc;

use crate::NUM_STEMS;
use crate::buffer::TrackBuffer;

/// Ordre des stems partout dans l'application.
pub const STEM_NAMES: [&str; NUM_STEMS] = ["vocals", "drums", "bass", "melody", "other"];
pub const VOCALS: usize = 0;
pub const DRUMS: usize = 1;
pub const BASS: usize = 2;
pub const MELODY: usize = 3;
pub const OTHER: usize = 4;

/// Masque des stems instrumentaux (tout sauf la voix).
pub const INSTRUMENTAL: u8 = 0b11110;

pub struct StemSet {
    pub stems: [Arc<TrackBuffer>; NUM_STEMS],
}

impl StemSet {
    pub fn new(sample_rate: u32, frames: usize) -> Self {
        Self { stems: std::array::from_fn(|_| Arc::new(TrackBuffer::with_capacity(sample_rate, frames, frames, true))) }
    }

    /// Vrai quand les cinq stems sont disponibles autour de la position.
    #[inline]
    pub fn is_ready_at(&self, frame: isize) -> bool {
        self.stems.iter().all(|s| s.is_ready_at(frame))
    }

    pub fn ready_ratio(&self) -> f32 {
        let s = &self.stems[NUM_STEMS - 1];
        if s.is_empty() { 0.0 } else { s.ready_frames() as f32 / s.len() as f32 }
    }
}
