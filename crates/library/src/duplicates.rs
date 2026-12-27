//! Doublons : fichiers identiques (SHA-256) et même enregistrement réencodé (empreinte acoustique).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use opendeck_analyzer::fingerprint;
use rusqlite::params;
use serde::Serialize;

use crate::db::Library;
use crate::error::{LibError, Result};
use crate::model::Track;
use crate::scan::hash_file;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Match {
    Identical,
    SameRecording,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub kind: Match,
    pub similarity: f32,
    /// Morceau conseillé à garder.
    pub keep: i64,
    pub tracks: Vec<Track>,
}

/// Qualité : sans perte, puis débit, puis données déjà saisies par l'utilisateur.
fn score(t: &Track) -> (bool, u32, u32, u8, i64) {
    let lossless = matches!(t.codec.as_str(), "wav" | "flac" | "aiff");
    (lossless, t.bitrate, t.play_count, t.rating, -t.added_at)
}

fn group(kind: Match, similarity: f32, mut tracks: Vec<Track>) -> Option<DuplicateGroup> {
    tracks.sort_by_key(|t| std::cmp::Reverse(score(t)));
    (tracks.len() > 1).then(|| DuplicateGroup { kind, similarity, keep: tracks[0].id, tracks })
}

impl Library {
    pub fn duplicates(&self, cancel: &AtomicBool, progress: &dyn Fn(f32)) -> Result<Vec<DuplicateGroup>> {
        let stop = || if cancel.load(Ordering::Relaxed) { Err(LibError::Cancelled) } else { Ok(()) };
        // 1. Même taille puis même SHA-256. Le calcul est mémorisé en base.
        let same_size: Vec<(i64, String, i64, Option<Vec<u8>>)> = self
            .db()
            .prepare(
                "SELECT id,path,size,sha256 FROM tracks WHERE missing=0 AND size IN
                   (SELECT size FROM tracks WHERE missing=0 GROUP BY size HAVING COUNT(*)>1)",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut by_hash: HashMap<Vec<u8>, Vec<i64>> = HashMap::new();
        for (i, (id, path, _, sha)) in same_size.iter().enumerate() {
            stop()?;
            let h = match sha {
                Some(h) => h.clone(),
                None => match hash_file(path.as_ref(), cancel) {
                    Ok(h) => {
                        self.db().execute("UPDATE tracks SET sha256=?1 WHERE id=?2", params![&h[..], id])?;
                        h.to_vec()
                    }
                    Err(LibError::Cancelled) => return Err(LibError::Cancelled),
                    Err(_) => continue,
                },
            };
            by_hash.entry(h).or_default().push(*id);
            progress(0.5 * (i + 1) as f32 / same_size.len() as f32);
        }
        let mut out = vec![];
        let mut rep: HashMap<i64, i64> = HashMap::new();
        for ids in by_hash.into_values().filter(|v| v.len() > 1) {
            for i in &ids[1..] {
                rep.insert(*i, ids[0]);
            }
            out.extend(group(Match::Identical, 1.0, self.tracks_by_ids(&ids)?));
        }
        // 2. Empreintes acoustiques, comparées seulement à durée voisine.
        let mut fp: Vec<(i64, f64, Vec<u32>)> = self
            .db()
            .prepare(
                "SELECT t.id,t.duration,a.fingerprint FROM tracks t JOIN analysis a ON a.track_id=t.id
                 WHERE t.missing=0 AND length(a.fingerprint)>=400 ORDER BY t.duration",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, fingerprint::from_bytes(&r.get::<_, Vec<u8>>(2)?))))?
            .collect::<rusqlite::Result<_>>()?;
        fp.retain(|f| !rep.contains_key(&f.0));
        let mut parent: Vec<usize> = (0..fp.len()).collect();
        fn find(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        let mut best: HashMap<usize, f32> = HashMap::new();
        for i in 0..fp.len() {
            stop()?;
            for j in i + 1..fp.len() {
                if fp[j].1 - fp[i].1 > 4.0 {
                    break;
                }
                let s = fingerprint::similarity(&fp[i].2, &fp[j].2);
                if s >= 0.8 {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[b] = a;
                    let e = best.entry(a).or_insert(s);
                    *e = e.max(s);
                }
            }
            progress(0.5 + 0.5 * (i + 1) as f32 / fp.len() as f32);
        }
        let mut sets: HashMap<usize, Vec<i64>> = HashMap::new();
        for i in 0..fp.len() {
            sets.entry(find(&mut parent, i)).or_default().push(fp[i].0);
        }
        for (root, ids) in sets.into_iter().filter(|s| s.1.len() > 1) {
            let s = best.get(&root).copied().unwrap_or(0.8);
            out.extend(group(Match::SameRecording, s, self.tracks_by_ids(&ids)?));
        }
        out.sort_by(|a, b| a.tracks[0].display().cmp(&b.tracks[0].display()));
        Ok(out)
    }

    /// Fusionne des doublons : crates, étiquettes, repères et compteurs vont au morceau gardé, puis les
    /// autres quittent la bibliothèque. Les fichiers restent sur le disque.
    pub fn merge_duplicates(&self, keep: i64, others: &[i64]) -> Result<()> {
        self.track(keep)?;
        let mut c = self.db();
        let tx = c.transaction()?;
        for o in others.iter().filter(|o| **o != keep) {
            tx.execute(
                "INSERT OR IGNORE INTO crate_tracks(crate_id,track_id,position) SELECT crate_id,?1,position FROM crate_tracks WHERE track_id=?2",
                [keep, *o],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO track_tags(track_id,tag_id) SELECT ?1,tag_id FROM track_tags WHERE track_id=?2",
                [keep, *o],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO cues(track_id,kind,idx,sec,loop_sec,name,color) SELECT ?1,kind,idx,sec,loop_sec,name,color FROM cues WHERE track_id=?2",
                [keep, *o],
            )?;
            tx.execute("UPDATE plays SET track_id=?1 WHERE track_id=?2", [keep, *o])?;
            tx.execute(
                "UPDATE tracks SET play_count=play_count+(SELECT play_count FROM tracks WHERE id=?2),
                   rating=MAX(rating,(SELECT rating FROM tracks WHERE id=?2)) WHERE id=?1",
                [keep, *o],
            )?;
            tx.execute("DELETE FROM tracks WHERE id=?1", [o])?;
        }
        tx.commit()?;
        Ok(())
    }
}
