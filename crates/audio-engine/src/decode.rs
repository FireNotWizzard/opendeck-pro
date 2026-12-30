//! Décodage multi-format en arrière-plan (Symphonia, libopus, FFmpeg isolé en repli).

pub mod cues;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
pub use symphonia::core::io::MediaSource;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::Frame;
use crate::buffer::{CHUNK, TrackBuffer};
use crate::dsp::interp::Resampler;
use crate::dsp::sane;

#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("fichier illisible : {0}")]
    Io(#[from] std::io::Error),
    #[error("format non reconnu ou fichier endommagé : {0}")]
    Unsupported(String),
    #[error("aucune piste audio dans ce fichier")]
    NoAudio,
    #[error("morceau trop long ({0} s, limite {MAX_SECS} s)")]
    TooLong(u64),
    #[error("décodage annulé")]
    Cancelled,
    /// Flux distant : le texte s'adresse déjà à l'utilisateur.
    #[error("{0}")]
    Stream(String),
}

/// Durée maximale acceptée : protège la mémoire contre un fichier malveillant.
pub const MAX_SECS: u64 = 4 * 3_600;

fn codecs() -> &'static CodecRegistry {
    static R: OnceLock<CodecRegistry> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        r.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        r
    })
}

/// Source de trames stéréo à la fréquence native du fichier.
enum Source {
    Sym { format: Box<dyn FormatReader>, decoder: Box<dyn AudioDecoder>, track: u32, scratch: Vec<f32> },
    Ffmpeg(FfmpegPipe),
}

pub struct Decoder {
    source: Source,
    pub sample_rate: u32,
    /// Nombre de trames annoncé par le conteneur, s'il est connu.
    pub num_frames: Option<u64>,
    /// Horodatage du dernier paquet décodé, dans l'unité du conteneur.
    stamp: i64,
}

/// Un fichier piégé peut faire paniquer un décodeur tiers : la panne reste limitée à ce fichier.
fn contained<T>(f: impl FnOnce() -> Result<T, DecodeError>) -> Result<T, DecodeError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err(DecodeError::Unsupported("fichier corrompu".into())))
}

impl Decoder {
    pub fn open(path: &Path) -> Result<Self, DecodeError> {
        match contained(|| Self::open_symphonia(path)) {
            Ok(d) => Ok(d),
            Err(DecodeError::Io(e)) => Err(DecodeError::Io(e)),
            Err(e) => match FfmpegPipe::spawn(path) {
                Some(p) => {
                    tracing::info!("format pris en charge par FFmpeg isolé");
                    Ok(Self { source: Source::Ffmpeg(p), sample_rate: FFMPEG_RATE, num_frames: None, stamp: 0 })
                }
                None => Err(e),
            },
        }
    }

    /// Vrai si le fichier s'ouvre sans l'aide de FFmpeg.
    pub fn is_native(path: &Path) -> bool {
        contained(|| Self::open_symphonia(path)).is_ok()
    }

    fn open_symphonia(path: &Path) -> Result<Self, DecodeError> {
        let file = std::fs::File::open(path)?;
        Self::open_media(Box::new(file), path.extension().and_then(|e| e.to_str()).unwrap_or_default())
    }

    /// Ouvre un flux en cours de réception. `ext` : extension annoncée, simple indice de format.
    pub fn open_stream(media: Box<dyn MediaSource>, ext: &str) -> Result<Self, DecodeError> {
        contained(|| Self::open_media(media, ext))
    }

    fn open_media(media: Box<dyn MediaSource>, ext: &str) -> Result<Self, DecodeError> {
        let mss = MediaSourceStream::new(media, Default::default());
        let mut hint = Hint::new();
        if !ext.is_empty() {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        let track = format.default_track(TrackType::Audio).ok_or(DecodeError::NoAudio)?;
        let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or(DecodeError::NoAudio)?;
        let sample_rate = params.sample_rate.unwrap_or(44_100);
        if !(4_000..=768_000).contains(&sample_rate) {
            return Err(DecodeError::Unsupported(format!("fréquence {sample_rate} Hz")));
        }
        let decoder = codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        // Zéro : durée illisible (flux enchaînés), à traiter comme inconnue.
        let (id, num_frames) = (track.id, track.num_frames.filter(|n| *n > 0));
        Ok(Self {
            source: Source::Sym { format, decoder, track: id, scratch: Vec::new() },
            sample_rate,
            num_frames,
            stamp: 0,
        })
    }

    /// Ajoute le paquet suivant à `out`. Renvoie `false` en fin de fichier.
    pub fn next(&mut self, out: &mut Vec<Frame>) -> Result<bool, DecodeError> {
        contained(|| self.packet(out))
    }

    fn packet(&mut self, out: &mut Vec<Frame>) -> Result<bool, DecodeError> {
        match &mut self.source {
            Source::Ffmpeg(p) => Ok(p.next(out)?),
            Source::Sym { format, decoder, track, scratch } => loop {
                let packet = match format.next_packet() {
                    Ok(Some(p)) => p,
                    Ok(None) => return Ok(false),
                    // Fichier tronqué : on garde ce qui a été décodé.
                    Err(SymError::IoError(_)) => return Ok(false),
                    // Ogg enchaîné (webradio enregistrée) : le flux suivant a son propre décodeur.
                    Err(SymError::ResetRequired) => {
                        let Some(t) = format.default_track(TrackType::Audio) else { return Ok(false) };
                        let Some(p) = t.codec_params.as_ref().and_then(|p| p.audio()) else { return Ok(false) };
                        if p.sample_rate != Some(self.sample_rate) {
                            return Ok(false);
                        }
                        *track = t.id;
                        *decoder = codecs()
                            .make_audio_decoder(p, &AudioDecoderOptions::default())
                            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
                        continue;
                    }
                    Err(e) => return Err(DecodeError::Unsupported(e.to_string())),
                };
                if packet.track_id != *track {
                    continue;
                }
                match decoder.decode(&packet) {
                    Ok(buf) => {
                        self.stamp = packet.pts.get();
                        let ch = buf.spec().channels().count().max(1);
                        scratch.resize(buf.samples_interleaved(), 0.0);
                        buf.copy_to_slice_interleaved(&mut *scratch);
                        // Un WAV flottant peut contenir des NaN : un seul rendrait muets les filtres du mixeur.
                        scratch.iter_mut().for_each(|x| *x = sane(*x));
                        out.extend(scratch.chunks_exact(ch).map(downmix));
                        return Ok(true);
                    }
                    // Paquet corrompu : on saute sans interrompre la lecture.
                    Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
                    Err(e) => return Err(DecodeError::Unsupported(e.to_string())),
                }
            },
        }
    }
}

/// Réduit N canaux en stéréo (ordre WAVE : L R C LFE Ls Rs).
#[inline]
fn downmix(c: &[f32]) -> Frame {
    match c.len() {
        1 => [c[0], c[0]],
        2 => [c[0], c[1]],
        3 => [c[0] + 0.707 * c[2], c[1] + 0.707 * c[2]],
        4 => [c[0] + 0.707 * c[2], c[1] + 0.707 * c[3]],
        5 => [c[0] + 0.707 * (c[2] + c[3]), c[1] + 0.707 * (c[2] + c[4])],
        _ => [c[0] + 0.707 * (c[2] + c[4]), c[1] + 0.707 * (c[2] + c[5])],
    }
}

const FFMPEG_RATE: u32 = 48_000;

/// Chemin de FFmpeg si l'utilisateur l'a installé.
pub fn ffmpeg_path() -> Option<PathBuf> {
    static P: OnceLock<Option<PathBuf>> = OnceLock::new();
    P.get_or_init(|| {
        let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        std::env::var_os("PATH")
            .into_iter()
            .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
            // Lancée depuis le Dock, une application macOS ne reçoit pas le PATH du terminal.
            .chain(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from))
            // Jamais de résolution relative : un `ffmpeg` déposé dans le dossier courant serait exécuté.
            .filter(|d| d.is_absolute())
            .map(|d| d.join(name))
            .find(|p| p.is_file())
    })
    .clone()
}

/// Prépare une commande FFmpeg sans shell, sans réseau et sans héritage d'environnement superflu.
pub fn ffmpeg_command() -> Option<Command> {
    let mut c = Command::new(ffmpeg_path()?);
    // Aucun bloc de plus de 512 Mio : un en-tête piégé ne peut pas épuiser la mémoire.
    c.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-max_alloc", "536870912"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Some(c)
}

struct FfmpegPipe {
    child: std::process::Child,
    pending: Vec<u8>,
    started: Instant,
    frames: u64,
}

impl FfmpegPipe {
    fn spawn(path: &Path) -> Option<Self> {
        // Chemin absolu : il ne peut ni commencer par « - » ni être pris pour une URL.
        let abs = dunce::canonicalize(path).ok()?;
        let child = ffmpeg_command()?
            .args(["-protocol_whitelist", "file,pipe", "-threads", "1", "-i"])
            .arg(&abs)
            .args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "2", "-ar"])
            .arg(FFMPEG_RATE.to_string())
            .args(["-t"])
            .arg(MAX_SECS.to_string())
            .args(["-f", "f32le", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut p = Self { child, pending: Vec::new(), started: Instant::now(), frames: 0 };
        // Un premier bloc prouve que FFmpeg comprend réellement le fichier.
        let mut probe = Vec::new();
        match p.next(&mut probe) {
            Ok(true) if !probe.is_empty() => {
                for f in &probe {
                    p.pending.extend(f[0].to_le_bytes());
                    p.pending.extend(f[1].to_le_bytes());
                }
                p.frames = 0;
                Some(p)
            }
            _ => None,
        }
    }

    fn next(&mut self, out: &mut Vec<Frame>) -> std::io::Result<bool> {
        let mut take = std::mem::take(&mut self.pending);
        if take.len() < 8 {
            let Some(so) = self.child.stdout.as_mut() else { return Ok(false) };
            let mut buf = [0u8; 32_768];
            let n = so.read(&mut buf)?;
            if n == 0 {
                return Ok(false);
            }
            take.extend_from_slice(&buf[..n]);
        }
        let whole = take.len() / 8 * 8;
        out.extend(
            take[..whole]
                .as_chunks::<8>()
                .0
                .iter()
                .map(|b| [[b[0], b[1], b[2], b[3]], [b[4], b[5], b[6], b[7]]].map(|x| sane(f32::from_le_bytes(x)))),
        );
        self.frames += (whole / 8) as u64;
        self.pending = take[whole..].to_vec();
        // Garde-fou : un processus qui ne produit presque rien est abandonné.
        Ok(self.started.elapsed() <= Duration::from_secs(600))
    }
}

impl Drop for FfmpegPipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Décode tout le fichier à la fréquence demandée.
pub fn decode_all(path: &Path, rate: u32, cancel: &AtomicBool) -> Result<Vec<Frame>, DecodeError> {
    let mut out = Vec::new();
    decode_with(path, rate, cancel, |f| {
        out.extend_from_slice(f);
        Ok(())
    })?;
    Ok(out)
}

/// Décode en flux : `sink` reçoit les trames rééchantillonnées. Renvoie le nombre total de trames.
pub fn decode_with(
    path: &Path,
    rate: u32,
    cancel: &AtomicBool,
    sink: impl FnMut(&[Frame]) -> Result<(), DecodeError>,
) -> Result<u64, DecodeError> {
    pump(Decoder::open(path)?, rate, cancel, sink)
}

fn pump(
    mut d: Decoder,
    rate: u32,
    cancel: &AtomicBool,
    mut sink: impl FnMut(&[Frame]) -> Result<(), DecodeError>,
) -> Result<u64, DecodeError> {
    let mut rs = Resampler::new(d.sample_rate, rate);
    let (mut raw, mut conv) = (Vec::new(), Vec::new());
    let mut total = 0u64;
    let limit = MAX_SECS * rate as u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(DecodeError::Cancelled);
        }
        raw.clear();
        conv.clear();
        let more = d.next(&mut raw)?;
        if more {
            rs.push(&raw, &mut conv);
        } else {
            rs.finish(&mut conv);
        }
        total += conv.len() as u64;
        if total > limit {
            return Err(DecodeError::TooLong(total / rate as u64));
        }
        sink(&conv)?;
        if !more {
            return Ok(total);
        }
    }
}

/// Décodage progressif en tâche de fond : le tampon est jouable dès le premier bloc.
pub struct StreamingLoad {
    pub buffer: Arc<TrackBuffer>,
    pub cancel: Arc<AtomicBool>,
    pub result: std::sync::mpsc::Receiver<Result<u64, DecodeError>>,
}

/// Ouvre un fichier et lance son décodage. L'erreur d'ouverture est immédiate ; la suite est
/// signalée par `result`.
pub fn stream_load(path: &Path, rate: u32) -> Result<StreamingLoad, DecodeError> {
    let probe = Decoder::open(path)?;
    let est = probe.num_frames.map(|n| (n as f64 * rate as f64 / probe.sample_rate as f64) as u64);
    drop(probe);
    let p = path.to_path_buf();
    spawn_load(move || Decoder::open(&p), est, rate)
}

/// Même chose pour un morceau qui arrive du réseau : rend la main tout de suite, `open` peut attendre.
/// `secs` : durée annoncée, qui dimensionne le tampon et l'affichage.
pub fn stream_load_live(
    open: impl FnOnce() -> Result<Decoder, DecodeError> + Send + 'static,
    secs: Option<f64>,
    rate: u32,
) -> Result<StreamingLoad, DecodeError> {
    spawn_load(open, secs.filter(|s| s.is_finite() && *s > 0.0).map(|s| (s * rate as f64) as u64), rate)
}

fn spawn_load(
    open: impl FnOnce() -> Result<Decoder, DecodeError> + Send + 'static,
    est: Option<u64>,
    rate: u32,
) -> Result<StreamingLoad, DecodeError> {
    let limit = MAX_SECS * rate as u64;
    if let Some(n) = est.filter(|n| *n > limit) {
        return Err(DecodeError::TooLong(n / rate as u64));
    }
    // Marge pour les en-têtes imprécis ; sans durée connue on réserve la limite (table de pointeurs seulement).
    let capacity = est.map_or(limit, |n| n + n / 50 + 10 * rate as u64) as usize;
    let estimate = est.unwrap_or(0) as usize;
    let buffer = Arc::new(TrackBuffer::with_capacity(rate, capacity, estimate, false));
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let (b, c) = (buffer.clone(), cancel.clone());
    std::thread::Builder::new().name("odp-decode".into()).spawn(move || {
        let mut acc: Vec<Frame> = Vec::with_capacity(CHUNK * 2);
        let mut index = 0;
        let r = open().and_then(|d| {
            if est.is_none() {
                b.announce(d.num_frames.map_or(0, |n| (n as f64 * rate as f64 / d.sample_rate as f64) as usize));
            }
            pump(d, rate, &c, |f| {
                acc.extend_from_slice(f);
                while acc.len() >= CHUNK {
                    b.publish(index, &acc[..CHUNK]);
                    acc.drain(..CHUNK);
                    index += 1;
                }
                Ok(())
            })
        });
        if !acc.is_empty() {
            b.publish(index, &acc);
        }
        b.finish(index * CHUNK + acc.len());
        let _ = tx.send(r);
    })?;
    Ok(StreamingLoad { buffer, cancel, result: rx })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth;

    fn rms_diff(a: &[Frame], b: &[Frame]) -> f64 {
        let n = a.len().min(b.len());
        (a.iter().zip(b).map(|(x, y)| ((x[0] - y[0]) as f64).powi(2)).sum::<f64>() / n as f64).sqrt()
    }

    #[test]
    fn wav_round_trip_and_streaming() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        let src = synth::groove(128.0, 6.0, 48_000, 0.0, None);
        synth::write_wav(&p, 48_000, &src).unwrap();
        let out = decode_all(&p, 48_000, &AtomicBool::new(false)).unwrap();
        assert_eq!(out.len(), src.len());
        assert!(rms_diff(&out, &src) < 1e-4);
        let s = stream_load(&p, 48_000).unwrap();
        s.result.recv().unwrap().unwrap();
        assert!(s.buffer.is_complete());
        assert_eq!(s.buffer.len(), src.len());
        assert_eq!(s.buffer.frame(100_000), out[100_000]);
    }

    /// Tous les formats exigés, encodés par FFmpeg puis relus par le moteur.
    #[test]
    fn every_required_format_decodes() {
        if ffmpeg_path().is_none() {
            eprintln!("FFmpeg absent : test des formats ignoré");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("src.wav");
        let src = synth::groove(120.0, 4.0, 44_100, 0.0, Some(&[220.0, 277.18, 329.63]));
        synth::write_wav(&wav, 44_100, &src).unwrap();
        let cases: [(&str, &[&str]); 9] = [
            ("mp3", &["-c:a", "libmp3lame", "-b:a", "256k"]),
            ("flac", &["-c:a", "flac"]),
            ("aiff", &["-c:a", "pcm_s16be"]),
            ("m4a", &["-c:a", "aac", "-b:a", "256k"]),
            ("alac.m4a", &["-c:a", "alac"]),
            ("ogg", &["-c:a", "libvorbis", "-q:a", "7"]),
            ("opus", &["-c:a", "libopus", "-b:a", "192k"]),
            ("wma", &["-c:a", "wmav2"]),
            ("mp4", &["-c:a", "aac"]),
        ];
        for (ext, args) in cases {
            let p = dir.path().join(format!("t.{ext}"));
            let ok = ffmpeg_command().unwrap().arg("-y").arg("-i").arg(&wav).args(args).arg(&p).status().unwrap();
            assert!(ok.success(), "encodage {ext}");
            let out = decode_all(&p, 44_100, &AtomicBool::new(false)).unwrap_or_else(|e| panic!("{ext}: {e}"));
            let secs = out.len() as f64 / 44_100.0;
            assert!((secs - 4.0).abs() < 0.12, "{ext} : {secs} s");
            let e = |f: &[Frame]| (f.iter().map(|x| (x[0] * x[0]) as f64).sum::<f64>() / f.len() as f64).sqrt();
            let ratio = e(&out) / e(&src);
            assert!((0.85..1.15).contains(&ratio), "{ext} : énergie x{ratio:.2}");
        }
    }

    #[test]
    fn garbage_and_truncated_files_fail_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bad.mp3");
        std::fs::write(&p, b"<html>pas un morceau</html>").unwrap();
        assert!(Decoder::open(&p).is_err());
        std::fs::write(&p, b"").unwrap();
        assert!(Decoder::open(&p).is_err());
        assert!(matches!(Decoder::open(&dir.path().join("absent.wav")), Err(DecodeError::Io(_))));
        let w = dir.path().join("t.wav");
        synth::write_wav(&w, 48_000, &synth::groove(120.0, 2.0, 48_000, 0.0, None)).unwrap();
        let bytes = std::fs::read(&w).unwrap();
        std::fs::write(&w, &bytes[..bytes.len() / 2]).unwrap();
        let out = decode_all(&w, 48_000, &AtomicBool::new(false)).unwrap();
        assert!((40_000..=50_000).contains(&out.len()), "{}", out.len());
    }

    #[test]
    fn cancellation_stops_the_decoder() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        synth::write_wav(&p, 48_000, &vec![[0.1; 2]; 480_000]).unwrap();
        assert!(matches!(decode_all(&p, 48_000, &AtomicBool::new(true)), Err(DecodeError::Cancelled)));
    }

    /// Une webradio enregistrée contient un flux Ogg par titre, mis bout à bout.
    #[test]
    fn chained_ogg_streams_are_read_to_the_end() {
        let d = tempfile::tempdir().unwrap();
        let mut all = vec![];
        for (k, secs) in [1.0f64, 2.0].into_iter().enumerate() {
            let p = d.path().join(format!("{k}.ogg"));
            let f = crate::synth::groove(120.0, secs, 44_100, 0.0, None);
            crate::encode::encode_file(&p, crate::encode::AudioFormat::Ogg, 44_100, &f).unwrap();
            all.extend(std::fs::read(p).unwrap());
        }
        let p = d.path().join("radio.ogg");
        std::fs::write(&p, all).unwrap();
        let n = decode_all(&p, 44_100, &AtomicBool::new(false)).unwrap().len();
        assert!((n as f64 / 44_100.0 - 3.0).abs() < 0.05, "{n}");
        let l = stream_load(&p, 44_100).unwrap();
        l.result.recv().unwrap().unwrap();
        assert!((l.buffer.len() as f64 / 44_100.0 - 3.0).abs() < 0.05, "{}", l.buffer.len());
    }
}
