//! rekordbox XML (« DJ_PLAYLISTS ») : lecture et écriture.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use opendeck_engine::grid::{Anchor, BeatGrid};
use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, Event};
use quick_xml::{Reader, Writer};

use super::{ForeignLibrary, ForeignList, ForeignTrack, MAX_COLLECTION};
use crate::db::Library;
use crate::error::{LibError, Result, reject};
use crate::model::{Cue, CueKind, Track};
use crate::paths::{from_file_url, to_file_url};
use crate::validate::clean_text;

pub(crate) fn attrs(e: &BytesStart) -> HashMap<String, String> {
    e.attributes()
        .with_checks(false)
        .filter_map(|a| a.ok())
        .map(|a| {
            let v = quick_xml::escape::unescape(&a.value).map_or_else(|_| a.value.to_string(), |c| c.into_owned());
            (a.key.as_ref().to_string(), v)
        })
        .collect()
}

pub(crate) fn open(p: &Path) -> Result<Reader<BufReader<File>>> {
    if std::fs::metadata(p)?.len() > MAX_COLLECTION {
        return reject("collection trop volumineuse");
    }
    let mut r = Reader::from_reader(BufReader::with_capacity(1 << 16, File::open(p)?));
    r.config_mut().check_end_names = false;
    Ok(r)
}

pub(crate) fn xml(e: impl std::fmt::Display) -> LibError {
    LibError::Format(format!("XML : {e}"))
}

pub fn read(p: &Path) -> Result<ForeignLibrary> {
    let mut r = open(p)?;
    let mut buf = Vec::new();
    let mut lib = ForeignLibrary::default();
    let mut by_id: HashMap<String, PathBuf> = HashMap::new();
    let mut cur: Option<(ForeignTrack, Vec<(f64, f64, i64)>)> = None;
    let mut in_lists = false;
    // Pile des nœuds PLAYLISTS : (nom, est un dossier).
    let mut stack: Vec<(String, bool)> = vec![];
    let mut valid = false;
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
                    "DJ_PLAYLISTS" => valid = true,
                    "PLAYLISTS" => in_lists = true,
                    "TRACK" if in_lists => {
                        if let Some(p) = by_id.get(&get("Key"))
                            && let Some(l) = lib.lists.last_mut()
                        {
                            l.paths.push(p.clone());
                        }
                    }
                    "TRACK" => {
                        let Some(path) = from_file_url(&get("Location")) else { continue };
                        by_id.insert(get("TrackID"), path.clone());
                        let t = ForeignTrack {
                            path,
                            title: get("Name"),
                            artist: get("Artist"),
                            album: get("Album"),
                            genre: get("Genre"),
                            comment: get("Comments"),
                            year: num("Year").map(|y| y as i32).filter(|y| *y > 0),
                            // 0, 51, 102, 153, 204, 255 pour 0 à 5 étoiles.
                            rating: num("Rating").map(|r| (r / 51.0).round().clamp(0.0, 5.0) as u8),
                            key: Some(get("Tonality")).filter(|k| !k.is_empty()),
                            ..Default::default()
                        };
                        cur = Some((t, vec![]));
                        if empty && let Some((t, g)) = cur.take() {
                            lib.tracks.push(finish(t, g));
                        }
                    }
                    "TEMPO" => {
                        if let (Some((_, g)), Some(at), Some(bpm)) = (cur.as_mut(), num("Inizio"), num("Bpm")) {
                            g.push((at, bpm, num("Battito").unwrap_or(1.0) as i64));
                        }
                    }
                    "POSITION_MARK" => {
                        if let (Some((t, _)), Some(sec)) = (cur.as_mut(), num("Start")) {
                            let n = num("Num").unwrap_or(-1.0) as i64;
                            let end = num("End");
                            let is_loop = num("Type") == Some(4.0);
                            let rgb = [num("Red"), num("Green"), num("Blue")]
                                .map(|v| v.unwrap_or(0.0).clamp(0.0, 255.0) as u8);
                            let color = if a.contains_key("Red") {
                                format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
                            } else {
                                String::new()
                            };
                            let (kind, idx) = match n {
                                0..=7 => (CueKind::Hot, n as u8),
                                _ => (
                                    CueKind::Memory,
                                    t.cues.iter().filter(|c| c.kind == CueKind::Memory).count().min(63) as u8,
                                ),
                            };
                            t.cues.push(Cue {
                                kind,
                                idx,
                                sec,
                                loop_sec: end.filter(|_| is_loop).map_or(0.0, |e| (e - sec).max(0.0)),
                                name: clean_text(&get("Name"), 60),
                                color,
                            });
                        }
                    }
                    "NODE" => {
                        let folder = get("Type") == "0";
                        let name = clean_text(&get("Name"), 120);
                        if !folder {
                            let folders = stack.iter().filter(|s| s.1 && s.0 != "ROOT").map(|s| s.0.clone()).collect();
                            lib.lists.push(ForeignList { folders, name: name.clone(), paths: vec![] });
                        }
                        if !empty {
                            stack.push((name, folder));
                        }
                    }
                    _ => {}
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "TRACK" => {
                    if let Some((t, g)) = cur.take() {
                        lib.tracks.push(finish(t, g));
                    }
                }
                "NODE" => {
                    stack.pop();
                }
                "PLAYLISTS" => in_lists = false,
                _ => {}
            },
            _ => {}
        }
    }
    if !valid {
        return Err(LibError::Format("ce n'est pas un export XML rekordbox".into()));
    }
    Ok(lib)
}

fn finish(mut t: ForeignTrack, tempo: Vec<(f64, f64, i64)>) -> ForeignTrack {
    let mut anchors: Vec<Anchor> = vec![];
    for (pos, bpm, battito) in tempo {
        let beat = match anchors.last() {
            None => (battito - 1).clamp(0, 3) as f64,
            Some(a) => {
                let raw = (a.beat + (pos - a.pos) * a.bpm / 60.0).round();
                // Garde la position dans la mesure annoncée par rekordbox.
                let want = (battito - 1).clamp(0, 3) as f64;
                let d = (want - raw.rem_euclid(4.0) + 6.0).rem_euclid(4.0) - 2.0;
                if d.abs() <= 1.0 { raw + d } else { raw }
            }
        };
        anchors.push(Anchor { pos, beat, bpm });
    }
    t.grid = BeatGrid::new(anchors);
    t
}

/// Exporte une bibliothèque ou une sélection de crates. `locate` donne le chemin à inscrire pour chaque morceau.
pub fn write(
    lib: &Library,
    out: &Path,
    tracks: &[Track],
    lists: &[(String, Vec<i64>)],
    locate: &dyn Fn(&Track) -> PathBuf,
) -> Result<()> {
    let mut w = Writer::new_with_indent(BufWriter::new(File::create(out)?), ' ', 2);
    let io = |e: std::io::Error| LibError::Io(e);
    w.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None))).map_err(io)?;
    let start = |n: &'static str, a: &[(&str, String)]| {
        let mut e = BytesStart::new(n);
        for (k, v) in a {
            e.push_attribute((*k, v.as_str()));
        }
        e
    };
    let mut put = |e: Event| w.write_event(e).map_err(io);
    put(Event::Start(start("DJ_PLAYLISTS", &[("Version", "1.0.0".into())])))?;
    put(Event::Empty(start(
        "PRODUCT",
        &[("Name", "OpenDeck Pro".into()), ("Version", env!("CARGO_PKG_VERSION").into()), ("Company", String::new())],
    )))?;
    put(Event::Start(start("COLLECTION", &[("Entries", tracks.len().to_string())])))?;
    for t in tracks {
        let key = t.key.map(|k| opendeck_analyzer::Key(k).classical()).unwrap_or_default();
        put(Event::Start(start(
            "TRACK",
            &[
                ("TrackID", t.id.to_string()),
                ("Name", t.title.clone()),
                ("Artist", t.artist.clone()),
                ("Album", t.album.clone()),
                ("Genre", t.genre.clone()),
                ("Kind", t.codec.to_uppercase()),
                ("Size", t.size.to_string()),
                ("TotalTime", (t.duration.round() as i64).to_string()),
                ("Year", t.year.unwrap_or(0).to_string()),
                ("AverageBpm", format!("{:.2}", t.bpm.unwrap_or(0.0))),
                ("BitRate", t.bitrate.to_string()),
                ("SampleRate", t.sample_rate.to_string()),
                ("Comments", t.comment.clone()),
                ("PlayCount", t.play_count.to_string()),
                ("Rating", (t.rating as u32 * 51).to_string()),
                ("Location", to_file_url(&locate(t))),
                ("Remixer", t.remixer.clone()),
                ("Tonality", key),
                ("Label", t.label.clone()),
            ],
        )))?;
        if let Some(g) = lib.grid(t.id)? {
            for a in g.anchors() {
                // L'ancre peut précéder le début du fichier : on la ramène au premier temps positif.
                let step = 60.0 / a.bpm;
                let skip = if a.pos < 0.0 { (-a.pos / step).ceil() } else { 0.0 };
                put(Event::Empty(start(
                    "TEMPO",
                    &[
                        ("Inizio", format!("{:.3}", a.pos + skip * step)),
                        ("Bpm", format!("{:.2}", a.bpm)),
                        ("Metro", "4/4".into()),
                        ("Battito", ((a.beat + skip).round().rem_euclid(4.0) as i64 + 1).to_string()),
                    ],
                )))?;
            }
        }
        for c in lib.cues(t.id)?.iter().filter(|c| c.idx < 8 || c.kind == CueKind::Memory) {
            let is_loop = c.loop_sec > 0.0;
            let num = if c.kind == CueKind::Hot { c.idx as i64 } else { -1 };
            let mut a = vec![
                ("Name", c.name.clone()),
                ("Type", if is_loop { "4" } else { "0" }.to_string()),
                ("Start", format!("{:.3}", c.sec.max(0.0))),
            ];
            if is_loop {
                a.push(("End", format!("{:.3}", c.sec + c.loop_sec)));
            }
            a.push(("Num", num.to_string()));
            if c.color.len() == 7 {
                for (n, r) in [("Red", 1..3), ("Green", 3..5), ("Blue", 5..7)] {
                    a.push((n, u8::from_str_radix(&c.color[r], 16).unwrap_or(0).to_string()));
                }
            }
            put(Event::Empty(start("POSITION_MARK", &a)))?;
        }
        put(Event::End(BytesEnd::new("TRACK")))?;
    }
    put(Event::End(BytesEnd::new("COLLECTION")))?;
    put(Event::Start(start("PLAYLISTS", &[])))?;
    put(Event::Start(start(
        "NODE",
        &[("Type", "0".into()), ("Name", "ROOT".into()), ("Count", lists.len().to_string())],
    )))?;
    for (name, ids) in lists {
        put(Event::Start(start(
            "NODE",
            &[
                ("Name", name.clone()),
                ("Type", "1".into()),
                ("KeyType", "0".into()),
                ("Entries", ids.len().to_string()),
            ],
        )))?;
        for i in ids {
            put(Event::Empty(start("TRACK", &[("Key", i.to_string())])))?;
        }
        put(Event::End(BytesEnd::new("NODE")))?;
    }
    for n in ["NODE", "PLAYLISTS", "DJ_PLAYLISTS"] {
        put(Event::End(BytesEnd::new(n)))?;
    }
    w.into_inner().flush()?;
    Ok(())
}
