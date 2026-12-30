//! Repères prêts d'avance : au chargement, l'audio qui suit chaque repère est décodé avant le reste.
//!
//! Le décodage principal va du début à la fin. Sans cela, un saut lancé juste après le chargement
//! attendrait qu'il arrive jusqu'au repère. Les blocs posés ici sont ceux que la lecture complète
//! aurait produits, à l'échantillon près : aucun raccord ne s'entend quand elle les rejoint. (Seule exception,
//! inaudible : le bruit que certains AAC font tirer au hasard par le décodeur.)

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use symphonia::core::formats::{SeekMode, SeekTo, TrackType};
use symphonia::core::units::Timestamp;

use super::{Decoder, Source, contained};
use crate::Frame;
use crate::buffer::{CHUNK, TrackBuffer};
use crate::dsp::interp::{Resampler, WINDOW_OFFSET};

/// Durée prête après chaque repère : le décodage principal a rejoint la lecture bien avant.
const AHEAD: f64 = 3.0;
/// Trames décodées pour rien avant le repère, le temps qu'un format compressé retrouve son état exact.
const PREROLL: i64 = 16_384;

impl Decoder {
    /// Écart entre l'horodatage du conteneur et le rang des trames. Rien si le format ne permet pas
    /// de viser une trame précise : ses repères attendront le décodage principal.
    fn origin(&mut self) -> Option<i64> {
        let Source::Sym { format, track, .. } = &self.source else { return None };
        let tb = format.default_track(TrackType::Audio).filter(|t| t.id == *track)?.time_base?;
        if tb.numer.get() != 1 || tb.denom.get() != self.sample_rate {
            return None;
        }
        // Le premier paquet peut être rogné (silence ajouté par l'encodeur) : le suivant est sûr.
        let mut out = Vec::new();
        while out.is_empty() {
            self.next(&mut out).ok().filter(|m| *m)?;
        }
        let first = out.len() as i64;
        self.next(&mut out).ok().filter(|m| *m)?;
        Some(self.stamp - first)
    }

    fn seek(&mut self, ts: i64) -> bool {
        let Source::Sym { format, decoder, track, .. } = &mut self.source else { return false };
        let to = SeekTo::Timestamp { ts: Timestamp::new(ts), track_id: *track };
        let ok = contained(|| Ok(format.seek(SeekMode::Accurate, to).is_ok())).unwrap_or(false);
        decoder.reset();
        ok
    }

    /// Les `len` trames natives à partir de `from`, ou moins en fin de fichier.
    fn span(&mut self, origin: i64, from: i64, len: usize) -> Option<Vec<Frame>> {
        if !self.seek((from - PREROLL).max(0) + origin) {
            return None;
        }
        let (mut out, mut packet) = (Vec::with_capacity(len), Vec::new());
        while out.len() < len {
            packet.clear();
            if !self.next(&mut packet).ok()? {
                break;
            }
            let at = self.stamp - origin;
            let want = from + out.len() as i64;
            if at + (packet.len() as i64) <= want {
                continue;
            }
            // Un trou, ou un saut arrivé trop loin : mieux vaut laisser faire le décodage principal.
            let skip = usize::try_from(want - at).ok()?;
            let take = (packet.len() - skip).min(len - out.len());
            out.extend_from_slice(&packet[skip..skip + take]);
        }
        Some(out)
    }
}

/// Décode et publie ce qui suit chaque instant de `secs`. Renvoie le nombre de blocs posés.
pub fn fill(path: &Path, b: &TrackBuffer, secs: &[f64], cancel: &AtomicBool) -> usize {
    let Ok(mut d) = contained(|| Decoder::open_symphonia(path)) else { return 0 };
    let Some(origin) = d.origin() else { return 0 };
    let rate = b.sample_rate();
    let step = d.sample_rate as f64 / rate as f64;
    // Le dernier bloc, incomplet, revient au décodage principal.
    let end = b.len() / CHUNK;
    let count = (AHEAD * rate as f64 / CHUNK as f64).ceil() as usize + 1;
    let mut done = 0;
    for s in secs.iter().filter(|s| s.is_finite() && **s > 0.0) {
        let first = (s * rate as f64) as usize / CHUNK;
        let mut wanted = (first..(first + count).min(end)).skip_while(|i| b.has_chunk(*i));
        // Le tout début est déjà en route.
        let Some(first) = wanted.next().filter(|i| *i > 0) else { continue };
        let last = wanted.last().unwrap_or(first) + 1;
        let start = (first * CHUNK) as f64 * step;
        let from = start as i64 - WINDOW_OFFSET as i64;
        let len = ((last - first) * CHUNK) as f64 * step;
        let Some(raw) = d.span(origin, from, len as usize + 2 * crate::dsp::interp::TAPS) else { continue };
        let mut out = Vec::with_capacity((last - first + 1) * CHUNK);
        Resampler::resumed(d.sample_rate, rate, start.fract()).push(&raw, &mut out);
        if (step - 1.0).abs() < 1e-12 {
            out.drain(..(WINDOW_OFFSET as usize).min(out.len()));
        }
        for (i, c) in (first..last).zip(out.as_chunks::<CHUNK>().0) {
            done += b.publish(i, c) as usize;
        }
        if cancel.load(Ordering::Relaxed) || b.is_complete() {
            break;
        }
    }
    done
}

/// [`fill`] en tâche de fond.
pub fn prepare(path: &Path, b: Arc<TrackBuffer>, secs: Vec<f64>, cancel: Arc<AtomicBool>) {
    let p = path.to_path_buf();
    let r = std::thread::Builder::new().name("odp-cues".into()).spawn(move || {
        let t = std::time::Instant::now();
        let n = fill(&p, &b, &secs, &cancel);
        tracing::debug!(blocs = n, ms = t.elapsed().as_millis() as u64, "repères préparés");
    });
    if let Err(e) = r {
        tracing::warn!(error = %e, "repères non préparés");
    }
}

#[cfg(test)]
mod tests {
    use super::super::{decode_all, ffmpeg_command, ffmpeg_path};
    use super::*;
    use crate::synth;

    /// Chaque bloc préparé est identique à celui de la lecture complète, à la même fréquence et converti.
    #[test]
    fn prepared_cues_join_the_main_decoding_seamlessly() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("src.wav");
        synth::write_wav(&wav, 44_100, &synth::groove(127.0, 20.0, 44_100, 0.0, Some(&[220.0, 277.18, 329.63])))
            .unwrap();
        let mut files = vec![("wav", wav.clone())];
        if ffmpeg_path().is_some() {
            let cases: [(&str, &[&str]); 9] = [
                ("mp3", &["-c:a", "libmp3lame", "-b:a", "320k"]),
                ("vbr.mp3", &["-c:a", "libmp3lame", "-q:a", "2"]),
                ("nu.mp3", &["-c:a", "libmp3lame", "-b:a", "192k", "-write_xing", "0"]),
                ("flac", &["-c:a", "flac"]),
                ("aiff", &["-c:a", "pcm_s16be"]),
                // Sans le bruit de synthèse propre à cet encodeur, tiré au hasard à chaque décodage.
                ("m4a", &["-c:a", "aac", "-b:a", "256k", "-aac_pns", "0"]),
                ("alac.m4a", &["-c:a", "alac"]),
                ("ogg", &["-c:a", "libvorbis", "-q:a", "7"]),
                ("opus", &["-c:a", "libopus", "-b:a", "192k"]),
            ];
            for (ext, args) in cases {
                let p = dir.path().join(format!("t.{ext}"));
                let ok = ffmpeg_command().unwrap().arg("-y").arg("-i").arg(&wav).args(args).arg(&p).status().unwrap();
                assert!(ok.success(), "encodage {ext}");
                files.push((ext, p));
            }
        }
        let no = AtomicBool::new(false);
        for (ext, p) in files {
            for rate in [44_100, 48_000] {
                let all = decode_all(&p, rate, &no).unwrap();
                let b = TrackBuffer::with_capacity(rate, all.len() + CHUNK, all.len(), false);
                let n = fill(&p, &b, &[0.0, 7.31, 12.0, 12.4, 19.5, f64::NAN, 900.0], &no);
                let mut worst = 0f32;
                for i in (0..b.num_chunks()).filter(|i| b.has_chunk(*i)) {
                    for (k, x) in all[i * CHUNK..].iter().take(CHUNK).enumerate() {
                        let y = b.frame((i * CHUNK + k) as isize);
                        worst = worst.max((x[0] - y[0]).abs()).max((x[1] - y[1]).abs());
                    }
                }
                eprintln!("{ext} {rate}: {n} blocs, écart {worst:e}");
                assert!(n >= 30, "{ext} à {rate} Hz : {n} blocs seulement");
                assert!(worst < 1e-3, "{ext} à {rate} Hz : écart {worst}");
            }
        }
    }
}
