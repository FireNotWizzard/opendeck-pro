//! Encodeurs en flux : WAV 24 bits, FLAC 24 bits (natif), Ogg Vorbis (natif), MP3 (FFmpeg).

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::num::{NonZeroU8, NonZeroU32};
use std::path::Path;
use std::process::{Child, Stdio};

use serde::{Deserialize, Serialize};

use crate::Frame;
use crate::decode::ffmpeg_command;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    #[default]
    Wav,
    Flac,
    Ogg,
    Mp3,
}

impl AudioFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
            Self::Mp3 => "mp3",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("écriture impossible : {0}")]
    Io(#[from] io::Error),
    #[error("WAV : {0}")]
    Wav(#[from] hound::Error),
    #[error("Vorbis : {0}")]
    Vorbis(#[from] vorbis_rs::VorbisError),
    #[error("le MP3 nécessite FFmpeg, qui n'est pas installé sur cet ordinateur")]
    NeedsFfmpeg,
    #[error("FFmpeg a signalé une erreur d'encodage")]
    Ffmpeg,
}

pub trait Encoder: Send {
    fn write(&mut self, frames: &[Frame]) -> Result<(), EncodeError>;
    fn finish(self: Box<Self>) -> Result<(), EncodeError>;
}

/// Ouvre un encodeur vers un fichier.
pub fn create(path: &Path, format: AudioFormat, sr: u32) -> Result<Box<dyn Encoder>, EncodeError> {
    Ok(match format {
        AudioFormat::Wav => Box::new(Wav::new(path, sr)?),
        AudioFormat::Flac => Box::new(FlacEncoder::new(BufWriter::new(File::create(path)?), sr)?),
        AudioFormat::Ogg => Box::new(Vorbis::new(BufWriter::new(File::create(path)?), sr, &[])?),
        AudioFormat::Mp3 => Box::new(Mp3::new(path, sr)?),
    })
}

struct Wav(hound::WavWriter<BufWriter<File>>);

impl Wav {
    fn new(path: &Path, sr: u32) -> Result<Self, EncodeError> {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: sr,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        Ok(Self(hound::WavWriter::create(path, spec)?))
    }
}

#[inline(always)]
fn to_i24(x: f32) -> i32 {
    (x.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32
}

impl Encoder for Wav {
    fn write(&mut self, frames: &[Frame]) -> Result<(), EncodeError> {
        for f in frames {
            self.0.write_sample(to_i24(f[0]))?;
            self.0.write_sample(to_i24(f[1]))?;
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), EncodeError> {
        Ok(self.0.finalize()?)
    }
}

struct Vorbis<W: Write + Send>(vorbis_rs::VorbisEncoder<W>);

// SAFETY: l'encodeur libvorbis n'utilise que sa mémoire propre, sans variable globale ni locale au
// fil ; il est déplacé d'un fil à l'autre mais jamais partagé (toutes les méthodes prennent `&mut self`).
unsafe impl<W: Write + Send> Send for Vorbis<W> {}

impl<W: Write + Send> Vorbis<W> {
    fn new(sink: W, sr: u32, tags: &[(&str, &str)]) -> Result<Self, EncodeError> {
        let sr = NonZeroU32::new(sr).ok_or_else(|| io::Error::other("fréquence nulle"))?;
        let ch = NonZeroU8::new(2).ok_or_else(|| io::Error::other("canaux"))?;
        let enc = vorbis_rs::VorbisEncoderBuilder::new(sr, ch, sink)?
            .comment_tags(tags.iter().copied())?
            .bitrate_management_strategy(vorbis_rs::VorbisBitrateManagementStrategy::QualityVbr { target_quality: 0.7 })
            .build()?;
        Ok(Self(enc))
    }
}

impl<W: Write + Send> Encoder for Vorbis<W> {
    fn write(&mut self, frames: &[Frame]) -> Result<(), EncodeError> {
        for c in frames.chunks(4_096) {
            let l: Vec<f32> = c.iter().map(|f| f[0]).collect();
            let r: Vec<f32> = c.iter().map(|f| f[1]).collect();
            self.0.encode_audio_block([l, r])?;
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), EncodeError> {
        self.0.finish()?.flush()?;
        Ok(())
    }
}

/// Encode un signal complet en une fois.
pub fn encode_file(path: &Path, format: AudioFormat, sr: u32, frames: &[Frame]) -> Result<(), EncodeError> {
    let mut e = create(path, format, sr)?;
    for c in frames.chunks(8_192) {
        e.write(c)?;
    }
    e.finish()
}

/// Encodeur Ogg Vorbis vers un flux quelconque, avec ses commentaires (`TITLE`, `ARTIST`).
pub fn vorbis_stream<W: Write + Send + 'static>(
    sink: W,
    sr: u32,
    tags: &[(&str, &str)],
) -> Result<Box<dyn Encoder>, EncodeError> {
    Ok(Box::new(Vorbis::new(sink, sr, tags)?))
}

struct Mp3 {
    child: Child,
}

impl Mp3 {
    fn new(path: &Path, sr: u32) -> Result<Self, EncodeError> {
        // Crée le fichier nous-mêmes : FFmpeg ne reçoit qu'un chemin absolu validé.
        File::create(path)?;
        let abs = std::fs::canonicalize(path)?;
        let child = ffmpeg_command()
            .ok_or(EncodeError::NeedsFfmpeg)?
            .args(["-y", "-f", "f32le", "-ac", "2", "-ar"])
            .arg(sr.to_string())
            .args(["-i", "pipe:0", "-c:a", "libmp3lame", "-b:a", "320k", "-f", "mp3"])
            .arg(&abs)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Self { child })
    }
}

impl Encoder for Mp3 {
    fn write(&mut self, frames: &[Frame]) -> Result<(), EncodeError> {
        let mut b = Vec::with_capacity(frames.len() * 8);
        for f in frames {
            b.extend(f[0].to_le_bytes());
            b.extend(f[1].to_le_bytes());
        }
        self.child.stdin.as_mut().ok_or(EncodeError::Ffmpeg)?.write_all(&b)?;
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), EncodeError> {
        drop(self.child.stdin.take());
        if self.child.wait()?.success() { Ok(()) } else { Err(EncodeError::Ffmpeg) }
    }
}

impl Drop for Mp3 {
    fn drop(&mut self) {
        if self.child.stdin.is_some() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

// ---- FLAC ----

const BLOCK: usize = 4_096;

struct BitWriter {
    buf: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn put(&mut self, v: u64, bits: u32) {
        let mut left = bits;
        while left > 0 {
            let take = left.min(56 - self.n);
            let part = (v >> (left - take)) & ((1u64 << take) - 1);
            self.acc = self.acc << take | part;
            self.n += take;
            left -= take;
            while self.n >= 8 {
                self.n -= 8;
                self.buf.push((self.acc >> self.n) as u8);
            }
        }
    }

    fn unary(&mut self, mut q: u32) {
        while q >= 32 {
            self.put(0, 32);
            q -= 32;
        }
        self.put(1, q + 1);
    }

    fn align(&mut self) {
        if self.n > 0 {
            let pad = 8 - self.n;
            self.put(0, pad);
        }
    }
}

fn crc8(d: &[u8]) -> u8 {
    d.iter().fold(0u8, |mut c, b| {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { c << 1 ^ 0x07 } else { c << 1 };
        }
        c
    })
}

fn crc16(d: &[u8]) -> u16 {
    d.iter().fold(0u16, |mut c, b| {
        c ^= (*b as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 { c << 1 ^ 0x8005 } else { c << 1 };
        }
        c
    })
}

/// Encodeur FLAC 24 bits stéréo : prédicteurs fixes d'ordre 0 à 4 et codage de Rice partitionné.
/// Écrit en flux continu ; l'en-tête est complété à la fermeture.
pub struct FlacEncoder<W: Write + Seek + Send> {
    out: W,
    sr: u32,
    pending: Vec<Frame>,
    frame_no: u64,
    total: u64,
    min_frame: u32,
    max_frame: u32,
}

impl<W: Write + Seek + Send> FlacEncoder<W> {
    pub fn new(mut out: W, sr: u32) -> Result<Self, EncodeError> {
        out.write_all(b"fLaC")?;
        out.write_all(&[0x80, 0, 0, 34])?;
        out.write_all(&[0; 34])?;
        Ok(Self { out, sr, pending: Vec::new(), frame_no: 0, total: 0, min_frame: u32::MAX, max_frame: 0 })
    }

    fn streaminfo(&self) -> Vec<u8> {
        let mut w = BitWriter { buf: Vec::new(), acc: 0, n: 0 };
        w.put(BLOCK as u64, 16);
        w.put(BLOCK as u64, 16);
        w.put(if self.max_frame == 0 { 0 } else { self.min_frame as u64 }, 24);
        w.put(self.max_frame as u64, 24);
        w.put(self.sr as u64, 20);
        w.put(1, 3);
        w.put(23, 5);
        w.put(self.total, 36);
        w.buf.extend([0u8; 16]); // empreinte MD5 non calculée : valeur nulle autorisée par la norme
        w.buf
    }

    fn encode_frame(&mut self, frames: &[Frame]) -> Result<(), EncodeError> {
        let l: Vec<i64> = frames.iter().map(|f| to_i24(f[0]) as i64).collect();
        let r: Vec<i64> = frames.iter().map(|f| to_i24(f[1]) as i64).collect();
        let mid: Vec<i64> = l.iter().zip(&r).map(|(a, b)| (a + b) >> 1).collect();
        let side: Vec<i64> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
        let cost = |x: &[i64]| best_order(x).1;
        let (cl, cr, cm, cs) = (cost(&l), cost(&r), cost(&mid), cost(&side));
        // 1 = L/R indépendants, 10 = mid/side.
        let ms = cm + cs < cl + cr;
        let mut w = BitWriter { buf: Vec::with_capacity(frames.len() * 6), acc: 0, n: 0 };
        w.put(0b1111_1111_1111_1000, 16);
        w.put(0b0111, 4); // taille de bloc sur 16 bits en fin d'en-tête
        w.put(0, 4); // fréquence lue dans STREAMINFO
        w.put(if ms { 0b1010 } else { 0b0001 }, 4);
        w.put(0b110, 3); // 24 bits
        w.put(0, 1);
        for b in utf8_number(self.frame_no) {
            w.put(b as u64, 8);
        }
        w.put(frames.len() as u64 - 1, 16);
        let c = crc8(&w.buf);
        w.put(c as u64, 8);
        let (a, b, bps_b) = if ms { (&mid, &side, 25) } else { (&l, &r, 24) };
        subframe(&mut w, a, 24);
        subframe(&mut w, b, bps_b);
        w.align();
        let c = crc16(&w.buf);
        w.put(c as u64, 16);
        self.out.write_all(&w.buf)?;
        self.min_frame = self.min_frame.min(w.buf.len() as u32);
        self.max_frame = self.max_frame.max(w.buf.len() as u32);
        self.frame_no += 1;
        self.total += frames.len() as u64;
        Ok(())
    }
}

fn utf8_number(n: u64) -> Vec<u8> {
    if n < 0x80 {
        return vec![n as u8];
    }
    let mut extra = 1;
    while n >= 1u64 << (6 * extra + 6 - extra) {
        extra += 1;
    }
    let lead = (0xFF00u32 >> (extra + 1)) as u8;
    let mut v = vec![lead | (n >> (6 * extra)) as u8];
    for i in (0..extra).rev() {
        v.push(0x80 | (n >> (6 * i) & 0x3F) as u8);
    }
    v
}

fn residual(x: &[i64], order: usize) -> Vec<i64> {
    let mut r = x.to_vec();
    for o in 0..order {
        for i in (o + 1..r.len()).rev() {
            r[i] -= r[i - 1];
        }
    }
    r
}

/// Meilleur ordre de prédiction et coût estimé (somme des résidus absolus).
fn best_order(x: &[i64]) -> (usize, u64) {
    let mut best = (0, u64::MAX);
    let mut r = x.to_vec();
    for o in 0..=4usize.min(x.len().saturating_sub(1)) {
        if o > 0 {
            for i in (o..r.len()).rev() {
                r[i] -= r[i - 1];
            }
        }
        let c: u64 = r[o..].iter().map(|v| v.unsigned_abs()).sum();
        if c < best.1 {
            best = (o, c);
        }
    }
    best
}

fn subframe(w: &mut BitWriter, x: &[i64], bps: u32) {
    let mask = (1u64 << bps) - 1;
    if x.iter().all(|v| *v == x[0]) {
        w.put(0, 8);
        w.put(x[0] as u64 & mask, bps);
        return;
    }
    let (order, _) = best_order(x);
    let res = residual(x, order);
    w.put(0, 1);
    w.put(0b001000 | order as u64, 6);
    w.put(0, 1);
    for v in &x[..order] {
        w.put(*v as u64 & mask, bps);
    }
    // Partitions de 256 échantillons quand la taille du bloc le permet.
    let po = if x.len() == BLOCK { 4u32 } else { 0 };
    let part = x.len() >> po;
    w.put(1, 2); // Rice à paramètre sur 5 bits (24 bits)
    w.put(po as u64, 4);
    let mut i = order;
    for p in 0..1usize << po {
        let end = (p + 1) * part;
        let seg = &res[i..end];
        let sum: u64 = seg.iter().map(|v| v.unsigned_abs() * 2).sum();
        let mean = sum / seg.len().max(1) as u64;
        let k = (64 - mean.leading_zeros()).saturating_sub(1).min(30);
        w.put(k as u64, 5);
        for v in seg {
            let z = ((v << 1) ^ (v >> 63)) as u64;
            w.unary((z >> k) as u32);
            w.put(z & ((1u64 << k) - 1), k);
        }
        i = end;
    }
}

impl<W: Write + Seek + Send> Encoder for FlacEncoder<W> {
    fn write(&mut self, frames: &[Frame]) -> Result<(), EncodeError> {
        self.pending.extend_from_slice(frames);
        while self.pending.len() >= BLOCK {
            let b: Vec<Frame> = self.pending.drain(..BLOCK).collect();
            self.encode_frame(&b)?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), EncodeError> {
        if !self.pending.is_empty() {
            let b = std::mem::take(&mut self.pending);
            self.encode_frame(&b)?;
        }
        let info = self.streaminfo();
        self.out.seek(SeekFrom::Start(8))?;
        self.out.write_all(&info)?;
        self.out.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::decode::{decode_all, ffmpeg_path};
    use crate::synth;

    #[test]
    fn flac_is_lossless_and_accepted_by_ffmpeg() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.flac");
        let mut src = synth::groove(140.0, 5.0, 44_100, 0.1, Some(&[110.0, 164.8]));
        // Cas limites : silence, pleine échelle, stéréo différente.
        src.extend(vec![[0.0; 2]; 9_000]);
        src.extend((0..5_000).map(|i| if i % 2 == 0 { [1.0, -1.0] } else { [-1.0, 1.0] }));
        let mut e = create(&p, AudioFormat::Flac, 44_100).unwrap();
        for c in src.chunks(1_013) {
            e.write(c).unwrap();
        }
        e.finish().unwrap();
        let out = decode_all(&p, 44_100, &AtomicBool::new(false)).unwrap();
        assert_eq!(out.len(), src.len());
        for (a, b) in out.iter().zip(&src) {
            assert!((a[0] - b[0]).abs() < 3e-7 && (a[1] - b[1]).abs() < 3e-7, "{a:?} {b:?}");
        }
        let raw = src.len() as u64 * 6;
        assert!(std::fs::metadata(&p).unwrap().len() < raw * 9 / 10);
        if ffmpeg_path().is_some() {
            let o =
                ffmpeg_command().unwrap().args(["-xerror", "-i"]).arg(&p).args(["-f", "null", "-"]).output().unwrap();
            assert!(o.status.success() && o.stderr.is_empty(), "{}", String::from_utf8_lossy(&o.stderr));
        }
    }

    #[test]
    fn every_format_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let src = synth::groove(120.0, 3.0, 48_000, 0.0, Some(&[330.0]));
        for f in [AudioFormat::Wav, AudioFormat::Flac, AudioFormat::Ogg, AudioFormat::Mp3] {
            if f == AudioFormat::Mp3 && ffmpeg_path().is_none() {
                assert!(matches!(create(&dir.path().join("n.mp3"), f, 48_000), Err(EncodeError::NeedsFfmpeg)));
                continue;
            }
            let p = dir.path().join(format!("o.{}", f.extension()));
            let mut e = create(&p, f, 48_000).unwrap();
            e.write(&src).unwrap();
            e.finish().unwrap();
            let out = decode_all(&p, 48_000, &AtomicBool::new(false)).unwrap();
            assert!((out.len() as i64 - src.len() as i64).abs() < 3_000, "{f:?} {}", out.len());
        }
    }

    #[test]
    fn frame_numbers_use_flac_utf8() {
        assert_eq!(utf8_number(0x7F), [0x7F]);
        assert_eq!(utf8_number(0x80), [0xC2, 0x80]);
        assert_eq!(utf8_number(0x7FF), [0xDF, 0xBF]);
        assert_eq!(utf8_number(0x800), [0xE0, 0xA0, 0x80]);
        assert_eq!(utf8_number(0x1_0000), [0xF0, 0x90, 0x80, 0x80]);
    }
}
