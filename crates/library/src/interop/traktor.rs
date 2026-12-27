//! Collections Traktor NML : morceaux, grille, repères, boucles et playlists.

use std::path::{Path, PathBuf};

use opendeck_engine::grid::{Anchor, BeatGrid};
use quick_xml::events::Event;

use super::rekordbox::{attrs, open, xml};
use super::{ForeignLibrary, ForeignList, ForeignTrack};
use crate::error::{LibError, Result};
use crate::model::{Cue, CueKind};
use crate::validate::clean_text;

/// `VOLUME="C:" DIR="/:Musique/:House/:" FILE="x.mp3"`
fn location(volume: &str, dir: &str, file: &str) -> PathBuf {
    let d = dir.replace("/:", "/");
    let win = volume.len() == 2 && volume.ends_with(':');
    let mac = !win && !volume.is_empty() && Path::new("/Volumes").join(volume).is_dir();
    let base = if win {
        format!("{volume}{d}")
    } else if mac {
        format!("/Volumes/{volume}{d}")
    } else {
        d
    };
    PathBuf::from(format!("{}/{file}", base.trim_end_matches('/')))
}

/// Clé de playlist : `Volume/:dossier/:fichier.mp3`.
fn from_key(k: &str) -> PathBuf {
    match k.split_once("/:") {
        Some((v, r)) => {
            let r = format!("/:{r}");
            let i = r.rfind("/:").unwrap_or(0);
            location(v, &r[..i + 2], &r[i + 2..])
        }
        None => PathBuf::from(k),
    }
}

pub fn read(p: &Path) -> Result<ForeignLibrary> {
    let mut r = open(p)?;
    let mut buf = Vec::new();
    let mut lib = ForeignLibrary::default();
    let mut cur: Option<ForeignTrack> = None;
    let (mut bpm, mut grid) = (None::<f64>, None::<f64>);
    let mut in_collection = false;
    let mut valid = false;
    let mut stack: Vec<(String, bool)> = vec![];
    loop {
        buf.clear();
        let ev = r.read_event_into(&mut buf).map_err(xml)?;
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => {
                let a = attrs(&e);
                let get = |k: &str| a.get(k).cloned().unwrap_or_default();
                let num =
                    |k: &str| a.get(k).and_then(|v| v.replace(',', ".").parse::<f64>().ok()).filter(|v| v.is_finite());
                match e.name().as_ref() {
                    "NML" => valid = true,
                    "COLLECTION" => in_collection = true,
                    "ENTRY" if in_collection => {
                        cur = Some(ForeignTrack { title: get("TITLE"), artist: get("ARTIST"), ..Default::default() });
                        (bpm, grid) = (None, None);
                    }
                    "LOCATION" => {
                        if let Some(t) = &mut cur {
                            t.path = location(&get("VOLUME"), &get("DIR"), &get("FILE"));
                        }
                    }
                    "ALBUM" => {
                        if let Some(t) = &mut cur {
                            t.album = get("TITLE");
                        }
                    }
                    "INFO" => {
                        if let Some(t) = &mut cur {
                            t.genre = get("GENRE");
                            t.comment = get("COMMENT");
                            t.year = get("RELEASE_DATE")
                                .split('/')
                                .next()
                                .and_then(|y| y.parse().ok())
                                .filter(|y| *y > 1000);
                            t.rating = num("RANKING").map(|r| (r / 51.0).round().clamp(0.0, 5.0) as u8);
                            t.key = Some(get("KEY")).filter(|k| !k.is_empty()).or(t.key.take());
                        }
                    }
                    "TEMPO" => bpm = num("BPM"),
                    "MUSICAL_KEY" => {
                        // 0–11 majeur, 12–23 mineur : même convention que la nôtre. Prioritaire sur le texte.
                        if let (Some(t), Some(v)) = (&mut cur, num("VALUE").filter(|v| (0.0..24.0).contains(v))) {
                            t.key = Some(opendeck_analyzer::Key(v as u8).classical());
                        }
                    }
                    "CUE_V2" => {
                        if let (Some(t), Some(ms)) = (&mut cur, num("START")) {
                            let (kind, len) = (num("TYPE").unwrap_or(0.0) as i64, num("LEN").unwrap_or(0.0) / 1_000.0);
                            let hot = num("HOTCUE").unwrap_or(-1.0) as i64;
                            if kind == 4 {
                                grid.get_or_insert(ms / 1_000.0);
                            }
                            let name = clean_text(&get("NAME"), 60);
                            let name = if name == "n.n." { String::new() } else { name };
                            let (k, idx) = match hot {
                                0..=7 => (CueKind::Hot, hot as u8),
                                _ if kind == 4 => continue,
                                _ => (
                                    CueKind::Memory,
                                    t.cues.iter().filter(|c| c.kind == CueKind::Memory).count().min(63) as u8,
                                ),
                            };
                            let loop_sec = if kind == 5 { len.max(0.0) } else { 0.0 };
                            t.cues.push(Cue { kind: k, idx, sec: ms / 1_000.0, loop_sec, name, color: String::new() });
                        }
                    }
                    "NODE" => {
                        let folder = get("TYPE") != "PLAYLIST";
                        let name = clean_text(&get("NAME"), 120);
                        if !folder {
                            let folders = stack.iter().filter(|s| s.1 && s.0 != "$ROOT").map(|s| s.0.clone()).collect();
                            lib.lists.push(ForeignList { folders, name: name.clone(), paths: vec![] });
                        }
                        if !empty {
                            stack.push((name, folder));
                        }
                    }
                    "PRIMARYKEY" if get("TYPE") == "TRACK" => {
                        if let Some(l) = lib.lists.last_mut() {
                            l.paths.push(from_key(&get("KEY")));
                        }
                    }
                    _ => {}
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "COLLECTION" => in_collection = false,
                "NODE" => {
                    stack.pop();
                }
                "ENTRY" if in_collection => {
                    if let Some(mut t) = cur.take() {
                        if let (Some(b), Some(g)) = (bpm, grid) {
                            t.grid = BeatGrid::new(vec![Anchor { pos: g, beat: 0.0, bpm: b }]);
                        }
                        lib.tracks.push(t);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    if !valid {
        return Err(LibError::Format("ce n'est pas une collection Traktor (NML)".into()));
    }
    // Traktor exporte parfois des playlists système vides.
    lib.lists.retain(|l| !l.paths.is_empty() && !l.name.starts_with('_'));
    Ok(lib)
}
