//! Engine DJ (`Engine Library/Database2/m.db`) : ordinateur ou clé USB préparée pour platines Denon et Numark.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use opendeck_engine::grid::{Anchor, BeatGrid};

use super::foreign_db::{has_column, open};
use super::{ForeignLibrary, ForeignList, ForeignTrack};
use crate::error::{LibError, Result};
use crate::model::{Cue, CueKind};

const MAX_BLOB: u64 = 8 << 20;

/// Bloc compressé, précédé de sa taille réelle sur 4 octets gros-boutistes.
fn inflate(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![];
    flate2::read::ZlibDecoder::new(b.get(4..)?).take(MAX_BLOB).read_to_end(&mut out).ok()?;
    Some(out)
}

/// Curseur borné : toute lecture hors limites rend `None`, jamais de panique.
struct Cur<'a>(&'a [u8]);
impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, r) = self.0.split_at_checked(n)?;
        self.0 = r;
        Some(a)
    }
    fn arr<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.arr::<1>()?[0])
    }
    fn label(&mut self) -> Option<String> {
        let n = self.u8()? as usize;
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn color(&mut self) -> Option<String> {
        let [_, r, g, b] = self.arr::<4>()?;
        Some(format!("#{r:02x}{g:02x}{b:02x}"))
    }
}

/// Fréquence d'échantillonnage et grille. Les repères sont exprimés dans cette fréquence.
fn beats(b: &[u8]) -> Option<(f64, Option<BeatGrid>)> {
    let raw = inflate(b)?;
    let mut c = Cur(&raw);
    let sr = f64::from_be_bytes(c.arr()?);
    if !(8_000.0..=384_000.0).contains(&sr) {
        return None;
    }
    c.take(9)?;
    let mut adjusted = None;
    // Deux grilles se suivent : celle de l'analyse, puis celle corrigée par l'utilisateur.
    for _ in 0..2 {
        let Some(n) = c.arr().map(i64::from_be_bytes).filter(|n| (0..100_000).contains(n)) else { break };
        let mut marks: Vec<(f64, f64)> = vec![];
        for _ in 0..n {
            let (Some(at), Some(beat), Some(_)) =
                (c.arr().map(f64::from_le_bytes), c.arr().map(i64::from_le_bytes), c.take(8))
            else {
                break;
            };
            marks.push((at / sr, beat as f64));
        }
        let anchors: Vec<Anchor> = marks
            .windows(2)
            .filter(|w| w[1].1 > w[0].1 && w[1].0 > w[0].0)
            .map(|w| Anchor { pos: w[0].0, beat: w[0].1, bpm: 60.0 * (w[1].1 - w[0].1) / (w[1].0 - w[0].0) })
            .collect();
        // Le premier marqueur précède le morceau (temps -4) : on part du temps 0.
        let anchors = match anchors.as_slice() {
            [a] if a.beat < 0.0 => vec![Anchor { pos: a.pos - a.beat * 60.0 / a.bpm, beat: 0.0, bpm: a.bpm }],
            _ => anchors,
        };
        adjusted = BeatGrid::new(anchors).or(adjusted);
    }
    Some((sr, adjusted))
}

fn hot_cues(b: &[u8], sr: f64) -> Option<Vec<Cue>> {
    let raw = inflate(b)?;
    let mut c = Cur(&raw);
    let n = i64::from_be_bytes(c.arr()?).clamp(0, 64);
    let mut out = vec![];
    for i in 0..n {
        let name = c.label()?;
        let at = f64::from_be_bytes(c.arr()?);
        let color = c.color()?;
        if at >= 0.0 && i < 16 {
            out.push(Cue { kind: CueKind::Hot, idx: i as u8, sec: at / sr, loop_sec: 0.0, name, color });
        }
    }
    Some(out)
}

fn loops(b: &[u8], sr: f64) -> Option<Vec<Cue>> {
    let mut c = Cur(b);
    let n = i64::from_le_bytes(c.arr()?).clamp(0, 64);
    let mut out = vec![];
    for i in 0..n {
        let name = c.label()?;
        let (from, to) = (f64::from_le_bytes(c.arr()?), f64::from_le_bytes(c.arr()?));
        let (a, b) = (c.u8()?, c.u8()?);
        let color = c.color()?;
        if a != 0 && b != 0 && from >= 0.0 && to > from {
            let loop_sec = (to - from) / sr;
            out.push(Cue { kind: CueKind::Loop, idx: i as u8, sec: from / sr, loop_sec, name, color });
        }
    }
    Some(out)
}

/// `../Musique/x.mp3`, relatif au dossier « Engine Library ». Les `..` sont résolus sans toucher au disque.
fn resolve(base: &Path, rel: &str) -> PathBuf {
    let rel = rel.replace('\\', "/");
    let mut out = if Path::new(&rel).is_absolute() || rel.as_bytes().get(1) == Some(&b':') {
        return PathBuf::from(rel);
    } else {
        base.to_path_buf()
    };
    for c in Path::new(&rel).components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(p) => out.push(p),
            _ => {}
        }
    }
    out
}

pub fn read(p: &Path) -> Result<ForeignLibrary> {
    let c = open(p)?;
    if !has_column(&c, "Track", "path")? || !has_column(&c, "Playlist", "parentListId")? {
        return Err(LibError::Format("ce n'est pas une base Engine DJ".into()));
    }
    // m.db est dans « Engine Library/Database2 ».
    let base = p.parent().and_then(Path::parent).unwrap_or(Path::new("/")).to_path_buf();
    let perf = has_column(&c, "PerformanceData", "quickCues")?;
    let sql = if perf {
        "SELECT t.id,t.path,t.title,t.artist,t.album,t.genre,t.comment,t.year,t.rating,t.key,t.bpmAnalyzed,
           d.beatData,d.quickCues,d.loops FROM Track t LEFT JOIN PerformanceData d ON d.trackId=t.id"
    } else {
        "SELECT t.id,t.path,t.title,t.artist,t.album,t.genre,t.comment,t.year,t.rating,t.key,t.bpmAnalyzed,
           NULL,NULL,NULL FROM Track t"
    };
    let mut lib = ForeignLibrary::default();
    let mut by_id: HashMap<i64, PathBuf> = HashMap::new();
    let mut st = c.prepare(sql)?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let s = |i: usize| r.get::<_, Option<String>>(i).ok().flatten().unwrap_or_default();
        let n = |i: usize| r.get::<_, Option<f64>>(i).ok().flatten();
        let blob = |i: usize| r.get::<_, Option<Vec<u8>>>(i).ok().flatten().unwrap_or_default();
        let rel = s(1);
        if rel.is_empty() {
            continue;
        }
        let path = resolve(&base, &rel);
        by_id.insert(r.get(0)?, path.clone());
        let (sr, grid) = beats(&blob(11)).unwrap_or((44_100.0, None));
        let mut cues = hot_cues(&blob(12), sr).unwrap_or_default();
        cues.extend(loops(&blob(13), sr).unwrap_or_default());
        // Roue des quintes : 0 = do majeur (8B), 1 = la mineur (8A), 2 = sol majeur (9B)…
        let key = n(9)
            .map(|k| k as i64)
            .filter(|k| (0..24).contains(k))
            .map(|k| format!("{}{}", (7 + k / 2) % 12 + 1, if k % 2 == 1 { 'A' } else { 'B' }));
        lib.tracks.push(ForeignTrack {
            path,
            title: s(2),
            artist: s(3),
            album: s(4),
            genre: s(5),
            comment: s(6),
            year: n(7).map(|y| y as i32).filter(|y| *y > 1000),
            rating: n(8).map(|r| (r / 20.0).round().clamp(0.0, 5.0) as u8),
            key,
            grid,
            cues,
        });
    }
    drop(rows);
    let lists: Vec<(i64, String, i64)> = c
        .prepare("SELECT id,title,COALESCE(parentListId,0) FROM Playlist ORDER BY id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let names: HashMap<i64, (&String, i64)> = lists.iter().map(|(i, t, p)| (*i, (t, *p))).collect();
    for (id, name, parent) in &lists {
        let mut folders = vec![];
        let mut up = *parent;
        while let Some((t, p)) = names.get(&up) {
            // Une base abîmée peut contenir une boucle de parents.
            if folders.len() > 16 {
                break;
            }
            folders.insert(0, (*t).clone());
            up = *p;
        }
        // Liste chaînée : chaque entrée désigne la suivante, la dernière vaut 0.
        let items: Vec<(i64, i64, i64)> = c
            .prepare_cached("SELECT id,trackId,COALESCE(nextEntityId,0) FROM PlaylistEntity WHERE listId=?1")?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let next: HashMap<i64, (i64, i64)> = items.iter().map(|(i, t, n)| (*i, (*t, *n))).collect();
        let pointed: std::collections::HashSet<i64> = items.iter().map(|i| i.2).collect();
        let mut at = items.iter().map(|i| i.0).find(|i| !pointed.contains(i));
        let mut paths = vec![];
        while let Some((t, n)) = at.and_then(|i| next.get(&i)) {
            if paths.len() > items.len() {
                break;
            }
            paths.extend(by_id.get(t).cloned());
            at = Some(*n);
        }
        if !paths.is_empty() {
            lib.lists.push(ForeignList { folders, name: name.clone(), paths });
        }
    }
    Ok(lib)
}
