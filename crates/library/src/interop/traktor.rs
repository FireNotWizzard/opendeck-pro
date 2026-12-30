//! Collections Traktor NML : morceaux, grille, repères, boucles et playlists.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Component, Path, PathBuf};

use opendeck_engine::grid::{Anchor, BeatGrid};
use quick_xml::Writer;
use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, Event};
use sha2::{Digest, Sha256};

use super::rekordbox::{attrs, open, xml};
use super::{ForeignLibrary, ForeignList, ForeignTrack};
use crate::db::Library;
use crate::error::{LibError, Result};
use crate::model::{Cue, CueKind, Track};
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

/// Volume, dossier (`/:Musique/:House/:`) et nom, à la façon de Traktor.
fn split(p: &Path) -> (String, String, String) {
    let mut volume = String::new();
    let mut dirs: Vec<String> = vec![];
    for c in p.components() {
        match c {
            Component::Prefix(x) => volume = x.as_os_str().to_string_lossy().into_owned(),
            Component::Normal(n) => dirs.push(n.to_string_lossy().into_owned()),
            _ => {}
        }
    }
    let file = dirs.pop().unwrap_or_default();
    if dirs.first().is_some_and(|d| d == "Volumes") && dirs.len() > 1 {
        volume = dirs[1].clone();
        dirs.drain(..2);
    }
    let dir = dirs.iter().map(|d| format!("/:{d}")).collect::<String>() + "/:";
    (volume, dir, file)
}

/// Exporte des morceaux et des playlists en collection Traktor, à importer dans Traktor.
pub fn write(lib: &Library, out: &Path, tracks: &[Track], lists: &[(String, Vec<i64>)]) -> Result<()> {
    let io = |e: std::io::Error| LibError::Io(e);
    let mut w = Writer::new_with_indent(BufWriter::new(File::create(out)?), ' ', 2);
    let start = |n: &'static str, a: &[(&str, String)]| {
        let mut e = BytesStart::new(n);
        a.iter().for_each(|(k, v)| e.push_attribute((*k, v.as_str())));
        e
    };
    let mut put = |e: Event| w.write_event(e).map_err(io);
    put(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("no"))))?;
    put(Event::Start(start("NML", &[("VERSION", "19".into())])))?;
    put(Event::Empty(start("HEAD", &[("COMPANY", "OpenDeck".into()), ("PROGRAM", "OpenDeck Pro".into())])))?;
    put(Event::Start(start("COLLECTION", &[("ENTRIES", tracks.len().to_string())])))?;
    let mut keys = std::collections::HashMap::new();
    for t in tracks {
        let (volume, dir, file) = split(Path::new(&t.path));
        keys.insert(t.id, format!("{volume}{dir}{file}"));
        put(Event::Start(start("ENTRY", &[("TITLE", t.title.clone()), ("ARTIST", t.artist.clone())])))?;
        put(Event::Empty(start("LOCATION", &[("DIR", dir), ("FILE", file), ("VOLUME", volume)])))?;
        put(Event::Empty(start("ALBUM", &[("TITLE", t.album.clone())])))?;
        let mut info = vec![
            ("BITRATE", (t.bitrate as u64 * 1_000).to_string()),
            ("GENRE", t.genre.clone()),
            ("LABEL", t.label.clone()),
            ("COMMENT", t.comment.clone()),
            ("PLAYTIME", (t.duration.round() as i64).to_string()),
            ("RANKING", (t.rating as u32 * 51).to_string()),
        ];
        info.extend(t.year.map(|y| ("RELEASE_DATE", format!("{y}/1/1"))));
        info.extend(t.key.map(|k| ("KEY", opendeck_analyzer::Key(k).classical())));
        put(Event::Empty(start("INFO", &info)))?;
        let grid = lib.grid(t.id)?;
        let first = grid.as_ref().and_then(|g| g.anchors().first().copied());
        if let Some(bpm) = first.map(|a| a.bpm).or(t.bpm) {
            put(Event::Empty(start("TEMPO", &[("BPM", format!("{bpm:.6}")), ("BPM_QUALITY", "100.000000".into())])))?;
        }
        if let Some(k) = t.key {
            put(Event::Empty(start("MUSICAL_KEY", &[("VALUE", k.to_string())])))?;
        }
        let mut cue = |name: &str, kind: u8, sec: f64, len: f64, hot: i64| {
            put(Event::Empty(start(
                "CUE_V2",
                &[
                    ("NAME", if name.is_empty() { "n.n.".into() } else { name.to_string() }),
                    ("DISPL_ORDER", "0".into()),
                    ("TYPE", kind.to_string()),
                    ("START", format!("{:.6}", sec.max(0.0) * 1_000.0)),
                    ("LEN", format!("{:.6}", len.max(0.0) * 1_000.0)),
                    ("REPEATS", "-1".into()),
                    ("HOTCUE", hot.to_string()),
                ],
            )))
        };
        if let Some(a) = first {
            // Traktor cale sa grille sur un premier temps : on lui donne le premier du fichier.
            let step = 60.0 / a.bpm;
            let lead = (-a.beat).rem_euclid(4.0);
            let skip = ((-a.pos / step - lead) / 4.0).ceil().max(0.0) * 4.0 + lead;
            cue("AutoGrid", 4, a.pos + skip * step, 0.0, -1)?;
        }
        for c in lib.cues(t.id)?.iter().filter(|c| c.kind != CueKind::Hot || c.idx < 8) {
            let hot = if c.kind == CueKind::Hot { c.idx as i64 } else { -1 };
            cue(&c.name, if c.loop_sec > 0.0 { 5 } else { 0 }, c.sec, c.loop_sec, hot)?;
        }
        put(Event::End(BytesEnd::new("ENTRY")))?;
    }
    put(Event::End(BytesEnd::new("COLLECTION")))?;
    put(Event::Start(start("PLAYLISTS", &[])))?;
    put(Event::Start(start("NODE", &[("TYPE", "FOLDER".into()), ("NAME", "$ROOT".into())])))?;
    put(Event::Start(start("SUBNODES", &[("COUNT", lists.len().to_string())])))?;
    for (name, ids) in lists {
        let uuid: String = Sha256::digest(name.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
        put(Event::Start(start("NODE", &[("TYPE", "PLAYLIST".into()), ("NAME", name.clone())])))?;
        let a = [("ENTRIES", ids.len().to_string()), ("TYPE", "LIST".into()), ("UUID", uuid)];
        put(Event::Start(start("PLAYLIST", &a)))?;
        for k in ids.iter().filter_map(|i| keys.get(i)) {
            put(Event::Start(start("ENTRY", &[])))?;
            put(Event::Empty(start("PRIMARYKEY", &[("TYPE", "TRACK".into()), ("KEY", k.clone())])))?;
            put(Event::End(BytesEnd::new("ENTRY")))?;
        }
        put(Event::End(BytesEnd::new("PLAYLIST")))?;
        put(Event::End(BytesEnd::new("NODE")))?;
    }
    for n in ["SUBNODES", "NODE", "PLAYLISTS", "NML"] {
        put(Event::End(BytesEnd::new(n)))?;
    }
    w.into_inner().flush()?;
    Ok(())
}
