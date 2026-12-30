//! Enregistrement du set : fichier continu, découpe par titre, CUE et tracklist horodatée.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use rtrb::{Consumer, RingBuffer};
use serde::{Deserialize, Serialize};

use crate::Frame;
use crate::control::EngineHandle;
use crate::encode::{AudioFormat, EncodeError, Encoder, create};
use crate::engine::Msg;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub sec: f64,
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Debug)]
pub struct RecordConfig {
    pub dir: PathBuf,
    /// Nom de base sans extension, déjà assaini.
    pub name: String,
    pub format: AudioFormat,
    pub split: bool,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RecordResult {
    pub file: PathBuf,
    pub cue: Option<PathBuf>,
    pub tracklist: Option<PathBuf>,
    pub tracks: Vec<PathBuf>,
    pub seconds: f64,
}

enum Ctl {
    Mark { title: String, artist: String },
    Stop,
}

pub struct Recording {
    tx: Sender<Ctl>,
    thread: Option<JoinHandle<Result<RecordResult, EncodeError>>>,
    handle: EngineHandle,
    pub config: RecordConfig,
}

impl Recording {
    /// `opening` : titre et artiste des morceaux déjà à l'antenne, placés à zéro.
    pub fn start(
        handle: &EngineHandle,
        config: RecordConfig,
        opening: Vec<(String, String)>,
    ) -> Result<Self, EncodeError> {
        std::fs::create_dir_all(&config.dir)?;
        let sr = handle.sample_rate();
        let file = config.dir.join(format!("{}.{}", config.name, config.format.extension()));
        let main = create(&file, config.format, sr)?;
        // Six secondes de marge : un disque lent ne perd pas de son.
        let (p, c) = RingBuffer::new(sr as usize * 6);
        let (tx, rx) = channel();
        for (title, artist) in opening {
            let _ = tx.send(Ctl::Mark { title, artist });
        }
        let cfg = config.clone();
        let thread =
            std::thread::Builder::new().name("odp-record".into()).spawn(move || writer(cfg, file, main, c, rx, sr))?;
        handle.post(Msg::Recorder(Some(Box::new(p))));
        Ok(Self { tx, thread: Some(thread), handle: handle.clone(), config })
    }

    /// Signale un nouveau titre à cet instant.
    pub fn mark(&self, title: &str, artist: &str) {
        let _ = self.tx.send(Ctl::Mark { title: title.into(), artist: artist.into() });
    }

    pub fn finish(mut self) -> Result<RecordResult, EncodeError> {
        self.handle.post(Msg::Recorder(None));
        // Laisse le thread audio rendre l'émetteur avant de vider la file.
        std::thread::sleep(Duration::from_millis(60));
        let _ = self.tx.send(Ctl::Stop);
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(r)) => r,
            _ => Err(EncodeError::Io(std::io::Error::other("le fil d'enregistrement s'est interrompu"))),
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let Some(t) = self.thread.take() {
            self.handle.post(Msg::Recorder(None));
            let _ = self.tx.send(Ctl::Stop);
            let _ = t.join();
        }
    }
}

struct Split {
    enc: Box<dyn Encoder>,
}

fn writer(
    cfg: RecordConfig,
    file: PathBuf,
    mut main: Box<dyn Encoder>,
    mut rx: Consumer<Frame>,
    ctl: Receiver<Ctl>,
    sr: u32,
) -> Result<RecordResult, EncodeError> {
    let mut markers: Vec<Marker> = Vec::new();
    let mut tracks = Vec::new();
    let mut split: Option<Split> = None;
    let mut written = 0u64;
    let mut stopping = false;
    let mut buf: Vec<Frame> = Vec::with_capacity(65_536);
    loop {
        // Les titres d'abord : ceux donnés au départ tombent ainsi sur la toute première trame.
        loop {
            match ctl.try_recv() {
                Ok(Ctl::Mark { title, artist }) => {
                    markers.push(Marker { sec: written as f64 / sr as f64, title, artist });
                    if cfg.split {
                        if let Some(s) = split.take() {
                            s.enc.finish()?;
                        }
                        let m = &markers[markers.len() - 1];
                        let base = sanitize_file_name(&format!("{:02} - {} - {}", markers.len(), m.artist, m.title));
                        let dir = cfg.dir.join(&cfg.name);
                        std::fs::create_dir_all(&dir)?;
                        let p = dir.join(format!("{base}.{}", cfg.format.extension()));
                        split = Some(Split { enc: create(&p, cfg.format, sr)? });
                        tracks.push(p);
                    }
                }
                Ok(Ctl::Stop) | Err(TryRecvError::Disconnected) => {
                    stopping = true;
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        buf.clear();
        let n = rx.slots().min(65_536);
        if let Ok(c) = rx.read_chunk(n) {
            let (a, b) = c.as_slices();
            buf.extend_from_slice(a);
            buf.extend_from_slice(b);
            c.commit_all();
        }
        if !buf.is_empty() {
            main.write(&buf)?;
            if let Some(s) = &mut split {
                s.enc.write(&buf)?;
            }
            written += buf.len() as u64;
        }
        if buf.is_empty() {
            if stopping {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    main.finish()?;
    if let Some(s) = split {
        s.enc.finish()?;
    }
    let seconds = written as f64 / sr as f64;
    let mut result = RecordResult { file: file.clone(), tracks, seconds, ..Default::default() };
    if !markers.is_empty() {
        let audio_name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let cue = cfg.dir.join(format!("{}.cue", cfg.name));
        std::fs::write(&cue, cue_sheet(&cfg.name, &audio_name, cfg.format, &markers))?;
        let txt = cfg.dir.join(format!("{}.txt", cfg.name));
        std::fs::write(&txt, tracklist_text(&markers))?;
        result.cue = Some(cue);
        result.tracklist = Some(txt);
    }
    Ok(result)
}

/// Retire tout caractère dangereux ou interdit d'un nom de fichier, sur tous les systèmes.
pub fn sanitize_file_name(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            // Contrôles et marques d'inversion de sens d'écriture (usurpation d'extension).
            c if c.is_control() || ('\u{202A}'..='\u{202E}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c) => {
                '_'
            }
            c => c,
        })
        .collect();
    // Limite en octets (255 sur la plupart des systèmes), avec de la place pour l'extension.
    while out.len() > 180 {
        out.pop();
    }
    // Windows refuse un nom qui finit par un point ou une espace.
    out = out.trim_matches(|c: char| c.is_whitespace() || c == '.').to_string();
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    if out.is_empty() || reserved { format!("_{out}") } else { out }
}

pub fn cue_escape(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c == '"' {
                '\''
            } else if c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Feuille CUE standard (75 images par seconde).
pub fn cue_sheet(title: &str, file: &str, format: AudioFormat, markers: &[Marker]) -> String {
    let kind = if format == AudioFormat::Mp3 { "MP3" } else { "WAVE" };
    let mut s = format!("TITLE \"{}\"\nFILE \"{}\" {kind}\n", cue_escape(title), cue_escape(file));
    for (i, m) in markers.iter().enumerate() {
        let f = (m.sec.max(0.0) * 75.0).round() as u64;
        s += &format!(
            "  TRACK {:02} AUDIO\n    TITLE \"{}\"\n    PERFORMER \"{}\"\n    INDEX 01 {:02}:{:02}:{:02}\n",
            i + 1,
            cue_escape(&m.title),
            cue_escape(&m.artist),
            f / 75 / 60,
            f / 75 % 60,
            f % 75
        );
    }
    s
}

pub fn format_time(sec: f64) -> String {
    let s = sec.max(0.0) as u64;
    if s >= 3_600 {
        format!("{}:{:02}:{:02}", s / 3_600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

pub fn tracklist_text(markers: &[Marker]) -> String {
    markers
        .iter()
        .enumerate()
        .map(|(i, m)| format!("{:02}. [{}] {} - {}\n", i + 1, format_time(m.sec), m.artist, m.title))
        .collect()
}

/// Vérifie qu'un chemin d'enregistrement est bien sous le dossier autorisé.
pub fn is_inside(root: &Path, candidate: &Path) -> bool {
    match (root.canonicalize(), candidate.parent().map(Path::canonicalize)) {
        (Ok(r), Some(Ok(p))) => p.starts_with(r),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names_are_neutralised() {
        assert_eq!(sanitize_file_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(sanitize_file_name("CON"), "_CON");
        assert_eq!(sanitize_file_name("lpt1.txt"), "_lpt1.txt");
        assert_eq!(sanitize_file_name("  ..  "), "_");
        assert_eq!(sanitize_file_name("a\u{202E}gpj.exe\n"), "a_gpj.exe_");
        assert!(sanitize_file_name(&"é".repeat(500)).len() <= 180);
        assert_eq!(sanitize_file_name(&format!("{} . fin", "a".repeat(178))), "a".repeat(178));
    }

    #[test]
    fn cue_sheet_has_valid_indexes() {
        let m = [
            Marker { sec: 0.0, title: "Un \"test\"".into(), artist: "A".into() },
            Marker { sec: 3_725.5, title: "Deux".into(), artist: "B".into() },
        ];
        let s = cue_sheet("Set", "set.wav", AudioFormat::Wav, &m);
        assert!(s.contains("TITLE \"Un 'test'\""));
        assert!(s.contains("INDEX 01 62:05:38"), "{s}");
        assert!(tracklist_text(&m).contains("[1:02:05] B - Deux"));
    }
}
