//! Base Mixxx (`mixxxdb.sqlite`) : morceaux, repères, boucles, grille, crates et playlists.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use opendeck_engine::grid::{Anchor, BeatGrid};

use super::foreign_db::{has_column, open};
use super::{ForeignLibrary, ForeignList, ForeignTrack};
use crate::error::{LibError, Result};
use crate::model::{Cue, CueKind};

/// Lecture minimale de Protocol Buffers : (numéro de champ, valeur).
enum Wire<'a> {
    Int(u64),
    F64(f64),
    Bytes(&'a [u8]),
}

struct Proto<'a>(&'a [u8]);

impl<'a> Proto<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let (b, r) = self.0.split_first()?;
            self.0 = r;
            v |= u64::from(b & 0x7f).checked_shl(i * 7)?;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, r) = self.0.split_at_checked(n)?;
        self.0 = r;
        Some(a)
    }
}

impl<'a> Iterator for Proto<'a> {
    type Item = (u64, Wire<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        let tag = self.varint()?;
        let w = match tag & 7 {
            0 => Wire::Int(self.varint()?),
            1 => Wire::F64(f64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Wire::Bytes(self.take(n)?)
            }
            5 => {
                self.take(4)?;
                return self.next();
            }
            _ => return None,
        };
        Some((tag >> 3, w))
    }
}

fn frame(b: &[u8]) -> Option<f64> {
    Proto(b).find_map(|(n, w)| match (n, w) {
        // `int32` négatif : codé sur 64 bits, d'où la troncature volontaire.
        (1, Wire::Int(v)) => Some(f64::from(v as i32)),
        _ => None,
    })
}

/// « BeatGrid » : un tempo et un premier temps. « BeatMap » : la position de chaque temps.
fn grid(blob: &[u8], version: &str, sr: f64, bpm: f64) -> Option<BeatGrid> {
    let (mut tempo, mut first, mut last, mut count) = (None, None, 0.0, 0u32);
    for (n, w) in Proto(blob) {
        match (version.starts_with("BeatMap"), n, w) {
            (false, 1, Wire::Bytes(b)) => {
                tempo = Proto(b).find_map(|(n, w)| match (n, w) {
                    (1, Wire::F64(v)) => Some(v),
                    _ => None,
                });
            }
            (false, 2, Wire::Bytes(b)) => first = frame(b),
            (true, 1, Wire::Bytes(b)) => {
                if let Some(f) = frame(b) {
                    first.get_or_insert(f);
                    last = f;
                    count += 1;
                }
            }
            _ => {}
        }
    }
    let pos = first? / sr;
    if count > 8 {
        tempo = Some(60.0 * f64::from(count - 1) / (last / sr - pos));
    }
    let bpm = tempo.unwrap_or(bpm);
    (bpm.is_finite() && (20.0..=400.0).contains(&bpm) && pos.is_finite())
        .then(|| BeatGrid::new(vec![Anchor { pos, beat: 0.0, bpm }]))?
}

pub fn read(p: &Path) -> Result<ForeignLibrary> {
    let c = open(p)?;
    if !has_column(&c, "track_locations", "location")? || !has_column(&c, "library", "mixxx_deleted")? {
        return Err(LibError::Format("ce n'est pas une base Mixxx".into()));
    }
    let color = if has_column(&c, "cues", "color")? { "color" } else { "NULL" };
    let mut tracks: HashMap<i64, ForeignTrack> = HashMap::new();
    let mut rates: HashMap<i64, f64> = HashMap::new();
    let mut order = vec![];
    let mut st = c.prepare(
        "SELECT l.id, t.location, l.title, l.artist, l.album, l.genre, l.comment, l.year, l.rating, l.key,
           l.samplerate, l.bpm, l.beats, l.beats_version
         FROM library l JOIN track_locations t ON t.id=l.location WHERE COALESCE(l.mixxx_deleted,0)=0",
    )?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        // Types souples : une vieille base range parfois un nombre dans une colonne de texte.
        let s = |i: usize| r.get_ref(i).ok().and_then(|v| v.as_str().ok().map(str::to_string)).unwrap_or_default();
        let n = |i: usize| match r.get_ref(i) {
            Ok(rusqlite::types::ValueRef::Integer(v)) => Some(v as f64),
            Ok(rusqlite::types::ValueRef::Real(v)) => Some(v),
            Ok(rusqlite::types::ValueRef::Text(t)) => std::str::from_utf8(t).ok().and_then(|t| t.trim().parse().ok()),
            _ => None,
        };
        let id: i64 = r.get(0)?;
        let sr = n(10).filter(|v| *v >= 8_000.0).unwrap_or(44_100.0);
        let year = s(7).get(..4).and_then(|y| y.parse().ok()).or(n(7).map(|y| y as i32));
        let blob = r.get_ref(12)?.as_blob_or_null().ok().flatten().unwrap_or_default().to_vec();
        rates.insert(id, sr);
        order.push(id);
        tracks.insert(
            id,
            ForeignTrack {
                path: PathBuf::from(s(1)),
                title: s(2),
                artist: s(3),
                album: s(4),
                genre: s(5),
                comment: s(6),
                year: year.filter(|y| *y > 1000),
                rating: n(8).map(|v| v.clamp(0.0, 5.0) as u8),
                key: Some(s(9)).filter(|k| !k.is_empty()),
                grid: grid(&blob, &s(13), sr, n(11).unwrap_or(0.0)),
                cues: vec![],
            },
        );
    }
    let mut st = c.prepare(&format!(
        "SELECT track_id,type,position,length,hotcue,label,{color} FROM cues ORDER BY hotcue,position"
    ))?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let (Some(t), Some(sr)) = (tracks.get_mut(&id), rates.get(&id)) else { continue };
        let kind: i64 = r.get::<_, Option<i64>>(1)?.unwrap_or(0);
        // Positions en échantillons entrelacés stéréo : deux par image.
        let (Some(pos), len) = (r.get::<_, Option<f64>>(2)?, r.get::<_, Option<f64>>(3)?.unwrap_or(0.0)) else {
            continue;
        };
        let hot: i64 = r.get::<_, Option<i64>>(4)?.unwrap_or(-1);
        if pos < 0.0 || !matches!(kind, 1 | 4) {
            continue;
        }
        let nth = |k: CueKind| t.cues.iter().filter(|c| c.kind == k).count().min(63) as u8;
        let (kind, idx) = match (kind, hot) {
            (_, 0..=15) => (CueKind::Hot, hot as u8),
            (4, _) => (CueKind::Loop, nth(CueKind::Loop)),
            _ => (CueKind::Memory, nth(CueKind::Memory)),
        };
        let rgb = r.get::<_, Option<i64>>(6)?.map(|v| format!("#{:06x}", v & 0xff_ffff)).unwrap_or_default();
        t.cues.push(Cue {
            kind,
            idx,
            sec: pos / 2.0 / sr,
            loop_sec: (len.max(0.0)) / 2.0 / sr,
            name: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            color: rgb,
        });
    }
    let mut lib = ForeignLibrary::default();
    for (folder, lists, items) in [
        ("Crates", "SELECT id,name FROM crates ORDER BY name", "SELECT track_id FROM crate_tracks WHERE crate_id=?1"),
        (
            "Playlists",
            "SELECT id,name FROM Playlists WHERE hidden=0 ORDER BY position,name",
            "SELECT track_id FROM PlaylistTracks WHERE playlist_id=?1 ORDER BY position",
        ),
    ] {
        let ids: Vec<(i64, String)> =
            c.prepare(lists)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, name) in ids {
            let members: Vec<i64> =
                c.prepare_cached(items)?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            let paths: Vec<PathBuf> = members.iter().filter_map(|i| tracks.get(i)).map(|t| t.path.clone()).collect();
            if !paths.is_empty() {
                lib.lists.push(ForeignList { folders: vec![folder.into()], name, paths });
            }
        }
    }
    lib.tracks = order.iter().filter_map(|i| tracks.remove(i)).collect();
    Ok(lib)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beat_blobs_are_decoded_and_garbage_is_ignored() {
        let mut b = vec![0x0a, 9, 0x09];
        b.extend(128.0f64.to_le_bytes());
        b.extend([0x12, 3, 0x08, 0xc4, 0xd8]);
        b.push(0x02);
        // Longueur 3 pour le varint 0xc4 0xd8 0x02 précédé de son étiquette : 4 octets.
        b[12] = 4;
        let g = grid(&b, "BeatGrid-2.0", 44_100.0, 0.0).unwrap();
        assert!((g.base_bpm() - 128.0).abs() < 1e-9 && (g.anchors()[0].pos - 1.0).abs() < 0.01, "{:?}", g.anchors());
        for n in 0..b.len() {
            let _ = grid(&b[..n], "BeatGrid-2.0", 44_100.0, 0.0);
            let _ = grid(&b[n..], "BeatMap-1.0", 44_100.0, 120.0);
        }
        assert!(grid(&[0xff; 64], "BeatMap-1.0", 44_100.0, 120.0).is_none());
    }
}
