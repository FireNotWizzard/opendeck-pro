//! Feuilles CUE : un mix découpé en morceaux devient des repères, une liste de fichiers une playlist.

use std::path::{Path, PathBuf};

use opendeck_engine::recorder::cue_escape;

use super::{ForeignLibrary, ForeignList, ForeignTrack};
use crate::error::{LibError, Result, reject};
use crate::model::{Cue, CueKind, Track};
use crate::paths::from_file_url;
use crate::validate::clean_text;

const HOT: usize = opendeck_engine::NUM_HOTCUES;

/// Valeur entre guillemets, ou premier mot.
fn value(s: &str) -> &str {
    let s = s.trim();
    match s.strip_prefix('"') {
        Some(r) => r.split('"').next().unwrap_or_default(),
        None => s.split_whitespace().next().unwrap_or_default(),
    }
}

/// `mm:ss:ii`, à 75 images par seconde.
fn stamp(s: &str) -> Option<f64> {
    let mut p = s.trim().split(':').map(|x| x.parse::<f64>().ok());
    let (m, sec, f) = (p.next()??, p.next()??, p.next()??);
    (sec < 60.0 && f < 75.0).then_some(m * 60.0 + sec + f / 75.0)
}

pub fn read(p: &Path) -> Result<ForeignLibrary> {
    if std::fs::metadata(p)?.len() > 4 << 20 {
        return reject("feuille CUE trop volumineuse");
    }
    let raw = std::fs::read(p)?;
    let text = match String::from_utf8(raw) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|b| *b as char).collect(),
    };
    let dir = p.parent().unwrap_or(Path::new("."));
    let mut files: Vec<ForeignTrack> = vec![];
    let mut album = String::new();
    let (mut title, mut artist) = (String::new(), String::new());
    let mut in_track = false;
    for l in text.trim_start_matches('\u{feff}').lines() {
        let (word, rest) = l.trim().split_once(char::is_whitespace).unwrap_or((l.trim(), ""));
        match word.to_ascii_uppercase().as_str() {
            "FILE" => {
                let name = value(rest);
                if name.is_empty() || name.contains('\0') {
                    continue;
                }
                let path = from_file_url(name).unwrap_or_else(|| {
                    dir.join(if cfg!(windows) { name.to_string() } else { name.replace('\\', "/") })
                });
                files.push(ForeignTrack { path, ..Default::default() });
                in_track = false;
            }
            "TRACK" => {
                in_track = true;
                (title, artist) = Default::default();
            }
            "TITLE" if in_track => title = clean_text(value(rest), 200),
            "TITLE" if files.is_empty() => album = clean_text(value(rest), 120),
            "PERFORMER" if in_track => artist = clean_text(value(rest), 200),
            "INDEX" if in_track && rest.trim_start().starts_with("01") => {
                let (Some(f), Some(sec)) = (files.last_mut(), stamp(rest.trim_start().trim_start_matches("01"))) else {
                    continue;
                };
                let name = if artist.is_empty() { title.clone() } else { format!("{artist} - {title}") };
                let (kind, idx) = match f.cues.len() {
                    n if n < HOT => (CueKind::Hot, n),
                    n if n < HOT + 64 => (CueKind::Memory, n - HOT),
                    _ => continue,
                };
                let name = clean_text(&name, 60);
                f.cues.push(Cue { kind, idx: idx as u8, sec, loop_sec: 0.0, name, color: String::new() });
                (f.title, f.artist) = (title.clone(), artist.clone());
            }
            _ => {}
        }
    }
    if files.is_empty() {
        return Err(LibError::Format("ce n'est pas une feuille CUE".into()));
    }
    for f in &mut files {
        if f.cues.len() < 2 {
            // Un fichier par morceau : le titre lui appartient, et un repère au début n'apprend rien.
            f.cues.clear();
        } else {
            (f.title, f.artist) = Default::default();
        }
    }
    let name = if album.is_empty() { p.file_stem().unwrap_or_default().to_string_lossy().into_owned() } else { album };
    let paths: Vec<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
    let lists = if paths.len() > 1 { vec![ForeignList { folders: vec![], name, paths }] } else { vec![] };
    Ok(ForeignLibrary { tracks: files, lists })
}

/// Playlist sous forme de feuille CUE : un fichier par morceau.
pub fn write(p: &Path, name: &str, tracks: &[Track]) -> Result<()> {
    let mut s = format!("TITLE \"{}\"\n", cue_escape(name));
    for (i, t) in tracks.iter().take(99).enumerate() {
        let kind = if t.codec == "mp3" { "MP3" } else { "WAVE" };
        s += &format!(
            "FILE \"{}\" {kind}\n  TRACK {:02} AUDIO\n    TITLE \"{}\"\n    PERFORMER \"{}\"\n    INDEX 01 00:00:00\n",
            cue_escape(&t.path),
            i + 1,
            cue_escape(&t.title),
            cue_escape(&t.artist)
        );
    }
    std::fs::write(p, s).map_err(LibError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_become_cues() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("set.cue");
        std::fs::write(&p, "TITLE \"Soirée\"\nFILE \"set.wav\" WAVE\n  TRACK 01 AUDIO\n    TITLE \"Lagon\"\n    PERFORMER \"Zoé\"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    TITLE \"Forêt\"\n    INDEX 00 05:58:00\n    INDEX 01 62:05:38\n").unwrap();
        let f = read(&p).unwrap();
        assert!(f.lists.is_empty() && f.tracks.len() == 1 && f.tracks[0].title.is_empty());
        assert_eq!(f.tracks[0].path, d.path().join("set.wav"));
        let c = &f.tracks[0].cues;
        assert_eq!((c[0].name.as_str(), c[1].name.as_str(), c.len()), ("Zoé - Lagon", "Forêt", 2));
        assert!((c[1].sec - 3_725.507).abs() < 0.001);
        std::fs::write(&p, "rien").unwrap();
        assert!(read(&p).is_err());
        assert_eq!((stamp("00:61:00"), stamp("1:2"), stamp("00:01:75")), (None, None, None));
    }
}
