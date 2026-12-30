//! Tampons de morceaux partagés entre décodeur et thread audio, sans verrou.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::Frame;
use crate::dsp::interp::{TAPS, WINDOW_OFFSET};

pub const CHUNK_BITS: usize = 13;
/// Trames par bloc (0,17 s à 48 kHz) : la lecture peut commencer dès le premier bloc décodé.
pub const CHUNK: usize = 1 << CHUNK_BITS;
const MASK: usize = CHUNK - 1;

/// Stockage d'un bloc : flottant pour le morceau, 16 bits pour les stems (5 pistes par deck).
enum Chunk {
    F32(Box<[Frame]>),
    I16(Box<[[i16; 2]]>),
}

/// Audio stéréo découpé en blocs publiés un par un par le décodeur.
///
/// Le thread audio lit via `OnceLock::get`, un simple chargement atomique.
pub struct TrackBuffer {
    sample_rate: u32,
    chunks: Box<[OnceLock<Chunk>]>,
    frames: AtomicUsize,
    ready: AtomicUsize,
    complete: AtomicBool,
    compact: bool,
}

impl TrackBuffer {
    /// Réserve la table des blocs pour au plus `capacity` trames ; `estimate` sert à l'affichage.
    pub fn with_capacity(sample_rate: u32, capacity: usize, estimate: usize, compact: bool) -> Self {
        let n = capacity.div_ceil(CHUNK).max(1);
        Self {
            sample_rate,
            chunks: (0..n).map(|_| OnceLock::new()).collect(),
            frames: AtomicUsize::new(estimate.min(capacity)),
            ready: AtomicUsize::new(0),
            complete: AtomicBool::new(false),
            compact,
        }
    }

    pub fn from_frames(sample_rate: u32, frames: &[Frame]) -> Self {
        let b = Self::with_capacity(sample_rate, frames.len(), frames.len(), false);
        for (i, c) in frames.chunks(CHUNK).enumerate() {
            b.publish(i, c);
        }
        b.finish(frames.len());
        b
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Longueur en trames (estimée tant que [`Self::is_complete`] est faux).
    pub fn len(&self) -> usize {
        self.frames.load(Ordering::Acquire)
    }

    /// Longueur apprise après coup : un serveur ne l'annonce pas toujours, le fichier la dit dès son début.
    pub fn announce(&self, frames: usize) {
        if !self.is_complete() {
            self.frames.fetch_max(frames.min(self.chunks.len() * CHUNK), Ordering::AcqRel);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_complete(&self) -> bool {
        self.complete.load(Ordering::Acquire)
    }

    /// Nombre de trames déjà publiées (pour la barre de progression).
    pub fn ready_frames(&self) -> usize {
        self.ready.load(Ordering::Acquire).min(self.len())
    }

    pub fn num_chunks(&self) -> usize {
        self.chunks.len()
    }

    /// Publie le bloc `index` (complété par du silence). Faux si l'index est hors capacité ou déjà rempli.
    pub fn publish(&self, index: usize, frames: &[Frame]) -> bool {
        let Some(slot) = self.chunks.get(index) else { return false };
        let take = frames.len().min(CHUNK);
        let chunk = if self.compact {
            let mut v = vec![[0i16; 2]; CHUNK];
            for (d, s) in v.iter_mut().zip(&frames[..take]) {
                *d = [quantize(s[0]), quantize(s[1])];
            }
            Chunk::I16(v.into_boxed_slice())
        } else {
            let mut v = vec![[0f32; 2]; CHUNK];
            for (d, s) in v.iter_mut().zip(&frames[..take]) {
                *d = crate::dsp::sane_frame(*s);
            }
            Chunk::F32(v.into_boxed_slice())
        };
        let ok = slot.set(chunk).is_ok();
        if ok {
            self.ready.fetch_add(take, Ordering::AcqRel);
        }
        ok
    }

    /// Fixe la longueur définitive.
    pub fn finish(&self, frames: usize) {
        self.frames.store(frames.min(self.chunks.len() * CHUNK), Ordering::Release);
        self.complete.store(true, Ordering::Release);
    }

    pub fn has_chunk(&self, index: usize) -> bool {
        self.chunks.get(index).is_some_and(|c| c.get().is_some())
    }

    /// Vrai si l'audio autour de `frame` est disponible (ou hors du morceau).
    #[inline]
    pub fn is_ready_at(&self, frame: isize) -> bool {
        if frame < 0 || frame as usize >= self.len() {
            return true;
        }
        self.has_chunk(frame as usize >> CHUNK_BITS)
    }

    #[inline(always)]
    pub fn frame(&self, i: isize) -> Frame {
        if i < 0 {
            return [0.0; 2];
        }
        let i = i as usize;
        match self.chunks.get(i >> CHUNK_BITS).and_then(|c| c.get()) {
            Some(Chunk::F32(c)) => c[i & MASK],
            Some(Chunk::I16(c)) => dequantize(c[i & MASK]),
            None => [0.0; 2],
        }
    }

    /// Copie la fenêtre d'interpolation autour de la trame entière `i`.
    #[inline(always)]
    pub fn window(&self, i: isize, out: &mut [Frame; TAPS]) {
        let start = i - WINDOW_OFFSET;
        if start >= 0 {
            let s = start as usize;
            let off = s & MASK;
            if off + TAPS <= CHUNK {
                match self.chunks.get(s >> CHUNK_BITS).and_then(|c| c.get()) {
                    Some(Chunk::F32(c)) => out.copy_from_slice(&c[off..off + TAPS]),
                    Some(Chunk::I16(c)) => {
                        for (o, v) in out.iter_mut().zip(&c[off..off + TAPS]) {
                            *o = dequantize(*v);
                        }
                    }
                    None => *out = [[0.0; 2]; TAPS],
                }
                return;
            }
        }
        for (k, o) in out.iter_mut().enumerate() {
            *o = self.frame(start + k as isize);
        }
    }

    /// Copie une plage (hors temps réel : analyse, capture, export).
    pub fn copy_range(&self, start: usize, len: usize) -> Vec<Frame> {
        (start..start.saturating_add(len).min(self.len())).map(|i| self.frame(i as isize)).collect()
    }
}

#[inline(always)]
fn quantize(x: f32) -> i16 {
    // Marge de 6 dB : les stems peuvent dépasser légèrement 0 dBFS.
    if x.is_finite() { (x * 16_384.0).round().clamp(-32_768.0, 32_767.0) as i16 } else { 0 }
}

#[inline(always)]
fn dequantize(v: [i16; 2]) -> Frame {
    [v[0] as f32 / 16_384.0, v[1] as f32 / 16_384.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_cross_chunk_boundaries() {
        let frames: Vec<Frame> = (0..CHUNK * 2 + 100).map(|i| [i as f32 / 100_000.0, 0.0]).collect();
        let b = TrackBuffer::from_frames(48_000, &frames);
        let mut w = [[0.0; 2]; TAPS];
        for i in [0isize, 3, CHUNK as isize - 4, CHUNK as isize, (CHUNK * 2 + 95) as isize] {
            b.window(i, &mut w);
            for k in 0..TAPS {
                let j = i - WINDOW_OFFSET + k as isize;
                let want = if j < 0 || j as usize >= frames.len() { 0.0 } else { frames[j as usize][0] };
                assert_eq!(w[k][0], want, "i={i} k={k}");
            }
        }
    }

    #[test]
    fn chunks_can_be_published_out_of_order() {
        let b = TrackBuffer::with_capacity(48_000, CHUNK * 4, CHUNK * 4, true);
        assert!(!b.is_ready_at(CHUNK as isize * 2));
        assert!(b.publish(2, &[[0.5, -0.5]; CHUNK]));
        assert!(!b.publish(2, &[[0.1, 0.1]; CHUNK]), "un bloc publié est immuable");
        assert!(!b.publish(9, &[[0.1, 0.1]; CHUNK]));
        assert!(b.is_ready_at(CHUNK as isize * 2 + 5));
        assert_eq!(b.frame(CHUNK as isize * 2 + 5), [0.5, -0.5]);
        assert_eq!(b.frame(5), [0.0, 0.0]);
    }
}
