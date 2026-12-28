//! Base VirtualDJ (`database.xml`), et ses listes voisines (`Playlists`, `Folders`, `MyLists`).

use std::path::{Path, PathBuf};

use opendeck_engine::grid::{Anchor, BeatGrid};
use quick_xml::events::Event;

use super::rekordbox::{attrs, open, xml};
use super::{ForeignLibrary, ForeignList, ForeignTrack, m3u};
use crate::error::{LibError, Result};
use crate::model::{Cue, CueKind};
use crate::validate::clean_text;

const MAX_LISTS: usize = 5_000;

/// VirtualDJ note le tempo en secondes par temps ; les plus vieilles versions en BPM.
fn tempo(v: f64) -> Option<f64> {
    let b = if v > 0.0 && v < 10.0 { 60.0 / v } else { v };
    (20.0..=400.0).contains(&b).then_some(b)
}

/// Couleur ARGB en décimal.
fn color(v: f64) -> String {
    if v >= 1.0 && v <= f64::from(u32::MAX) { format!("#{:06x}", v as u32 & 0xff_ffff) } else { String::new() }
}

fn songs(p: &Path) -> Result<Vec<ForeignTrack>> {
    let mut r = open(p)?;
    let mut buf = Vec::new();
    let mut out = vec![];
    let mut cur: Option<ForeignTrack> = None;
    let (mut bpm, mut anchor) = (None::<f64>, None::<f64>);
    let (mut valid, mut in_comment) = (false, false);
    loop {
        buf.clear();
        match r.read_event_into(&mut buf).map_err(xml)? {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => {
                let a = attrs(&e);
                let get = |k: &str| a.get(k).cloned().unwrap_or_default();
                let num =
                    |k: &str| a.get(k).and_then(|v| v.replace(',', ".").parse::<f64>().ok()).filter(|v| v.is_finite());
                match (e.name().as_ref(), &mut cur) {
                    ("VirtualDJ_Database", _) => valid = true,
                    ("Song", _) => {
                        cur = Some(ForeignTrack { path: PathBuf::from(get("FilePath")), ..Default::default() });
                        (bpm, anchor, in_comment) = (None, None, false);
                    }
                    ("Tags", Some(t)) => {
                        t.title = get("Title");
                        t.artist = get("Author");
                        t.album = get("Album");
                        t.genre = get("Genre");
                        t.year = num("Year").map(|y| y as i32).filter(|y| *y > 1000);
                        t.rating = num("Stars").map(|s| s.clamp(0.0, 5.0) as u8);
                        t.key = Some(get("Key")).filter(|k| !k.is_empty());
                        let remix = get("Remix");
                        if !remix.is_empty() && !t.title.contains(&remix) {
                            t.title = format!("{} ({remix})", t.title);
                        }
                        bpm = bpm.or(num("Bpm").and_then(tempo));
                    }
                    ("Scan", Some(t)) => {
                        bpm = num("Bpm").and_then(tempo).or(bpm);
                        t.key = t.key.take().or(Some(get("Key")).filter(|k| !k.is_empty()));
                    }
                    ("Comment", Some(_)) => in_comment = true,
                    ("Poi", Some(t)) => {
                        let Some(sec) = num("Pos") else { continue };
                        let kind = get("Type");
                        let n = num("Num").unwrap_or(0.0) as i64;
                        let name = clean_text(&get("Name"), 60);
                        match kind.as_str() {
                            "beatgrid" => anchor = anchor.or(Some(sec)),
                            "cue" | "" | "loop" => {
                                let beats = if kind == "loop" { num("Size").unwrap_or(0.0).max(0.0) } else { 0.0 };
                                let loop_sec = beats * bpm.map_or(0.0, |b| 60.0 / b);
                                let (k, idx) = match n {
                                    1..=16 if kind != "loop" => (CueKind::Hot, n as u8 - 1),
                                    _ if kind == "loop" => (
                                        CueKind::Loop,
                                        t.cues.iter().filter(|c| c.kind == CueKind::Loop).count().min(63) as u8,
                                    ),
                                    _ => (
                                        CueKind::Memory,
                                        t.cues.iter().filter(|c| c.kind == CueKind::Memory).count().min(63) as u8,
                                    ),
                                };
                                if k == CueKind::Loop && loop_sec <= 0.0 {
                                    continue;
                                }
                                let color = num("Color").map(color).unwrap_or_default();
                                t.cues.push(Cue { kind: k, idx, sec, loop_sec, name, color });
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(x) if in_comment => {
                if let Some(t) = &mut cur {
                    t.comment.push_str(&x);
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "Comment" => in_comment = false,
                "Song" => {
                    if let Some(mut t) = cur.take().filter(|t| !t.path.as_os_str().is_empty()) {
                        if let (Some(bpm), Some(pos)) = (bpm, anchor) {
                            t.grid = BeatGrid::new(vec![Anchor { pos, beat: 0.0, bpm }]);
                        }
                        out.push(t);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    if !valid {
        return Err(LibError::Format("ce n'est pas une base VirtualDJ".into()));
    }
    Ok(out)
}

/// Dossier virtuel : `<VirtualFolder><song path="…" idx="0"/></VirtualFolder>`.
fn folder(p: &Path) -> Result<Vec<PathBuf>> {
    let mut r = open(p)?;
    let (mut buf, mut out) = (Vec::new(), vec![]);
    loop {
        buf.clear();
        match r.read_event_into(&mut buf).map_err(xml)? {
            Event::Eof => return Ok(out),
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == "song" => {
                if let Some(p) = attrs(&e).get("path").filter(|p| !p.is_empty()) {
                    out.push(PathBuf::from(p));
                }
            }
            _ => {}
        }
    }
}

pub fn read(p: &Path) -> Result<ForeignLibrary> {
    let mut lib = ForeignLibrary { tracks: songs(p)?, lists: vec![] };
    let Some(base) = p.parent() else { return Ok(lib) };
    for d in ["Playlists", "Folders", "MyLists"] {
        let root = base.join(d);
        // `follow_links` reste désactivé : un lien ne doit pas faire parcourir tout le disque.
        for e in walkdir::WalkDir::new(&root).max_depth(6).into_iter().flatten().filter(|e| e.file_type().is_file()) {
            let ext = e.path().extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            let paths = match ext.as_str() {
                "m3u" | "m3u8" => m3u::read(e.path()),
                "vdjfolder" => folder(e.path()),
                _ => continue,
            };
            let Ok(paths) = paths else { continue };
            if paths.is_empty() || lib.lists.len() >= MAX_LISTS {
                continue;
            }
            let folders = e
                .path()
                .parent()
                .and_then(|d| d.strip_prefix(&root).ok())
                .map(|r| r.components().map(|c| clean_text(&c.as_os_str().to_string_lossy(), 120)).collect())
                .unwrap_or_default();
            let name = e.path().file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            lib.lists.push(ForeignList { folders, name, paths });
        }
    }
    Ok(lib)
}
