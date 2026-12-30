//! Accès à la base. Une seule connexion protégée par un verrou ; WAL pour que les sauvegardes
//! et les lectures externes ne bloquent pas l'écriture.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use opendeck_analyzer::{Analysis, Key, Output};
use opendeck_engine::grid::BeatGrid;
use parking_lot::{Mutex, MutexGuard};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{LibError, Result, reject};
use crate::model::*;
use crate::paths;
use crate::schema::MIGRATIONS;
use crate::search;
use crate::smart::{self, Rule};
use crate::tags::{self, Tags};
use crate::validate::{self, clean_text};

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub struct Library {
    pub(crate) conn: Mutex<Connection>,
    path: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Added {
    New(i64),
    Updated(i64),
    Unchanged(i64),
}

impl Added {
    pub fn id(self) -> i64 {
        match self {
            Self::New(i) | Self::Updated(i) | Self::Unchanged(i) => i,
        }
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackPatch {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub comment: Option<String>,
    pub label: Option<String>,
    pub remixer: Option<String>,
    pub rating: Option<u8>,
    pub color: Option<String>,
    pub key: Option<String>,
    pub cue_sec: Option<f64>,
    pub tags: Option<Vec<String>>,
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn, Some(path.to_path_buf()))
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, None)
    }

    fn init(mut conn: Connection, path: Option<PathBuf>) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.set_prepared_statement_cache_capacity(128);
        let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let target = MIGRATIONS.len() as i64;
        if v > target {
            return reject("cette bibliothèque a été créée par une version plus récente d'OpenDeck Pro");
        }
        if v > 0 && v < target {
            // Filet de sécurité avant toute modification du schéma.
            if let Some(p) = &path {
                let b = p.with_extension(format!("avant-v{target}.db"));
                if !b.exists() {
                    conn.execute("VACUUM INTO ?1", [b.to_string_lossy()])?;
                }
            }
        }
        for (i, m) in MIGRATIONS.iter().enumerate().skip(v as usize) {
            let tx = conn.transaction()?;
            tx.execute_batch(m)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)?;
            tx.commit()?;
        }
        Ok(Self { conn: Mutex::new(conn), path })
    }

    pub(crate) fn db(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock()
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    // --- Morceaux -----------------------------------------------------------------------------

    /// Ajoute ou met à jour un fichier. Les tags ne remplacent jamais les corrections de l'utilisateur
    /// tant que le fichier n'a pas changé sur le disque.
    pub fn add_file(&self, path: &Path, source: &str) -> Result<Added> {
        let path = paths::absolute(path)?;
        let kind = validate::check_audio(&path, validate::MAX_AUDIO)?;
        let meta = std::fs::metadata(&path)?;
        let mtime =
            meta.modified().ok().and_then(|m| m.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        let Some(ps) = path.to_str() else { return reject("nom de fichier illisible (encodage non UTF-8)") };
        let old: Option<(i64, i64, i64, bool)> = self
            .db()
            .query_row("SELECT id,size,mtime,missing FROM tracks WHERE path=?1", [ps], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?;
        if let Some((id, size, m, missing)) = old
            && size == meta.len() as i64
            && m == mtime
        {
            if missing {
                self.db().execute("UPDATE tracks SET missing=0 WHERE id=?1", [id])?;
                return Ok(Added::Updated(id));
            }
            return Ok(Added::Unchanged(id));
        }
        let mut t = tags::read(&path).unwrap_or_else(|e| {
            tracing::debug!(error = %e, "tags illisibles, nom de fichier utilisé");
            Tags::default()
        });
        if t.title.is_empty() {
            let (a, n) = tags::from_file_name(&path);
            t.title = n;
            if t.artist.is_empty() {
                t.artist = a;
            }
        }
        let key = t.key.as_deref().and_then(Key::parse);
        let codec = format!("{kind:?}").to_lowercase();
        let c = self.db();
        c.execute(
            "INSERT INTO tracks (path,title,artist,album,genre,year,comment,label,remixer,track_no,duration,sample_rate,
               channels,bitrate,codec,size,mtime,source,added_at,bpm,key,camelot)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)
             ON CONFLICT(path) DO UPDATE SET title=excluded.title, artist=excluded.artist, album=excluded.album,
               genre=excluded.genre, year=excluded.year, comment=excluded.comment, label=excluded.label,
               remixer=excluded.remixer, track_no=excluded.track_no, duration=excluded.duration,
               sample_rate=excluded.sample_rate, channels=excluded.channels, bitrate=excluded.bitrate,
               codec=excluded.codec, size=excluded.size, mtime=excluded.mtime, missing=0, sha256=NULL,
               analyzed = CASE WHEN tracks.size=excluded.size THEN tracks.analyzed ELSE 0 END",
            params![
                ps, t.title, t.artist, t.album, t.genre, t.year, t.comment, t.label, t.remixer, t.track_no, t.duration,
                t.sample_rate, t.channels, t.bitrate, codec, meta.len() as i64, mtime, clean_text(source, 40), now(),
                t.bpm, key.map(|k| k.0), key.map(camelot_order),
            ],
        )?;
        let id = c.query_row("SELECT id FROM tracks WHERE path=?1", [ps], |r| r.get(0))?;
        Ok(if old.is_some() { Added::Updated(id) } else { Added::New(id) })
    }

    pub fn track(&self, id: i64) -> Result<Track> {
        self.db()
            .prepare_cached(&format!("SELECT {TRACK_COLS} FROM tracks t WHERE t.id=?1"))?
            .query_row([id], Track::from_row)
            .optional()?
            .ok_or_else(|| LibError::NotFound(format!("morceau {id}")))
    }

    pub fn track_by_path(&self, p: &str) -> Result<Option<Track>> {
        Ok(self
            .db()
            .prepare_cached(&format!("SELECT {TRACK_COLS} FROM tracks t WHERE t.path=?1"))?
            .query_row([p], Track::from_row)
            .optional()?)
    }

    pub fn tracks_by_ids(&self, ids: &[i64]) -> Result<Vec<Track>> {
        ids.iter()
            .filter_map(|i| match self.track(*i) {
                Err(LibError::NotFound(_)) => None,
                r => Some(r),
            })
            .collect()
    }

    /// Recherche plein texte, règles et tri, paginée.
    pub fn search(&self, q: &Query) -> Result<Page> {
        let mut from = String::from("tracks t");
        let mut wh = vec!["1".to_string()];
        let mut params: Vec<Value> = vec![];
        if let Some(cid) = q.crate_id {
            let c = self.crate_by_id(cid)?;
            if let Some(r) = &c.rules {
                let (sql, p) = smart::compile(r)?;
                wh.push(sql);
                params.extend(p);
            } else if q.recursive {
                wh.push(
                    "t.id IN (WITH RECURSIVE sub(id) AS (SELECT ? UNION SELECT c.id FROM crates c JOIN sub ON c.parent_id=sub.id) \
                     SELECT track_id FROM crate_tracks WHERE crate_id IN sub)"
                        .into(),
                );
                params.push(cid.into());
            } else {
                from.push_str(" JOIN crate_tracks ct ON ct.track_id=t.id");
                wh.push("ct.crate_id=?".into());
                params.push(cid.into());
            }
        }
        if let Some(r) = &q.rule {
            let (sql, p) = smart::compile(r)?;
            wh.push(sql);
            params.extend(p);
        }
        let text = search::parse(&q.text);
        if !text.fts.is_empty() {
            wh.push("t.id IN (SELECT rowid FROM tracks_fts WHERE tracks_fts MATCH ?)".into());
            params.push(text.fts.into());
        }
        for r in &text.rules {
            let (sql, p) = smart::compile(r)?;
            wh.push(sql);
            params.extend(p);
        }
        let manual = from.contains("crate_tracks");
        let sort = if q.sort == SortKey::Position && !manual { SortKey::AddedAt } else { q.sort };
        let dir = if q.desc { "DESC" } else { "ASC" };
        let wh = wh.join(" AND ");
        let c = self.db();
        let (total, total_secs) = c
            .prepare_cached(&format!("SELECT COUNT(*), COALESCE(SUM(t.duration),0) FROM {from} WHERE {wh}"))?
            .query_row(params_from_iter(&params), |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)))?;
        params.push(i64::from(if q.limit == 0 { 200 } else { q.limit.min(5_000) }).into());
        params.push(i64::from(q.offset).into());
        // Les valeurs absentes restent en bas quel que soit le sens du tri.
        let col = sort.sql();
        let sql = format!(
            "SELECT {TRACK_COLS} FROM {from} WHERE {wh} ORDER BY {col} IS NULL, {col} {dir}, t.title COLLATE NOCASE, t.id LIMIT ? OFFSET ?"
        );
        let tracks = c
            .prepare_cached(&sql)?
            .query_map(params_from_iter(&params), Track::from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Page { total, total_secs, tracks })
    }

    pub fn all_ids(&self) -> Result<Vec<i64>> {
        self.ids("SELECT id FROM tracks ORDER BY id", [])
    }

    /// Les morceaux d'un serveur sont analysés à leur première lecture : les demander tous remplirait le disque.
    pub fn unanalyzed(&self) -> Result<Vec<i64>> {
        self.ids(
            "SELECT t.id FROM tracks t LEFT JOIN analysis a ON a.track_id=t.id
             WHERE t.missing=0 AND (t.analyzed=0 OR a.version IS NULL OR a.version<?1)
               AND t.id NOT IN (SELECT track_id FROM remote_tracks) ORDER BY t.added_at DESC",
            [opendeck_analyzer::VERSION],
        )
    }

    pub(crate) fn ids(&self, sql: &str, p: impl rusqlite::Params) -> Result<Vec<i64>> {
        Ok(self.db().prepare_cached(sql)?.query_map(p, |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn update_track(&self, id: i64, p: &TrackPatch) -> Result<Track> {
        {
            let mut c = self.db();
            let tx = c.transaction()?;
            let text = |col: &str, v: &Option<String>| -> Result<()> {
                if let Some(v) = v {
                    // `col` vient uniquement des littéraux ci-dessous.
                    tx.execute(&format!("UPDATE tracks SET {col}=?1 WHERE id=?2"), params![clean_text(v, 300), id])?;
                }
                Ok(())
            };
            text("title", &p.title)?;
            text("artist", &p.artist)?;
            text("album", &p.album)?;
            text("genre", &p.genre)?;
            text("comment", &p.comment)?;
            text("label", &p.label)?;
            text("remixer", &p.remixer)?;
            if let Some(y) = p.year {
                tx.execute(
                    "UPDATE tracks SET year=?1 WHERE id=?2",
                    params![Some(y).filter(|y| (1000..=2100).contains(y)), id],
                )?;
            }
            if let Some(r) = p.rating {
                tx.execute("UPDATE tracks SET rating=?1 WHERE id=?2", params![r.min(5), id])?;
            }
            if let Some(col) = &p.color {
                tx.execute("UPDATE tracks SET color=?1 WHERE id=?2", params![clean_color(col), id])?;
            }
            if let Some(s) = p.cue_sec.filter(|s| s.is_finite() && *s >= 0.0) {
                tx.execute("UPDATE tracks SET cue_sec=?1 WHERE id=?2", params![s, id])?;
            }
            if let Some(k) = &p.key {
                let k = if k.trim().is_empty() {
                    None
                } else {
                    Some(Key::parse(k).ok_or_else(|| LibError::Rejected("tonalité inconnue".into()))?)
                };
                tx.execute(
                    "UPDATE tracks SET key=?1, camelot=?2, key_locked=?3 WHERE id=?4",
                    params![k.map(|k| k.0), k.map(camelot_order), k.is_some(), id],
                )?;
            }
            if let Some(tags) = &p.tags {
                tx.execute("DELETE FROM track_tags WHERE track_id=?1", [id])?;
                for t in tags.iter().take(50) {
                    let t = clean_text(t.trim().trim_start_matches('#'), 40);
                    if t.is_empty() {
                        continue;
                    }
                    tx.execute("INSERT OR IGNORE INTO tags(name) VALUES (?1)", [&t])?;
                    tx.execute(
                        "INSERT OR IGNORE INTO track_tags(track_id,tag_id) SELECT ?1,id FROM tags WHERE name=?2 COLLATE NOCASE",
                        params![id, t],
                    )?;
                }
                tx.execute("DELETE FROM tags WHERE id NOT IN (SELECT tag_id FROM track_tags)", [])?;
            }
            tx.commit()?;
        }
        self.track(id)
    }

    /// Retire des morceaux de la bibliothèque. Les fichiers ne sont jamais touchés.
    pub fn remove_tracks(&self, ids: &[i64]) -> Result<usize> {
        let mut c = self.db();
        let tx = c.transaction()?;
        let mut n = 0;
        for i in ids {
            n += tx.execute("DELETE FROM tracks WHERE id=?1", [i])?;
        }
        tx.commit()?;
        Ok(n)
    }

    pub fn all_tags(&self) -> Result<Vec<(String, u32)>> {
        Ok(self
            .db()
            .prepare_cached(
                "SELECT g.name, COUNT(*) FROM tags g JOIN track_tags tt ON tt.tag_id=g.id GROUP BY g.id ORDER BY 2 DESC, 1",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn genres(&self) -> Result<Vec<(String, u32)>> {
        Ok(self
            .db()
            .prepare_cached(
                "SELECT genre, COUNT(*) FROM tracks WHERE genre<>'' GROUP BY genre COLLATE NOCASE ORDER BY 2 DESC, 1 LIMIT 500",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn stats(&self) -> Result<Stats> {
        Ok(self.db().query_row(
            "SELECT COUNT(*), COALESCE(SUM(analyzed),0), COALESCE(SUM(missing),0), (SELECT COUNT(*) FROM crates),
               COALESCE(SUM(duration),0)/3600.0, COALESCE(SUM(size),0) FROM tracks",
            [],
            |r| {
                Ok(Stats {
                    tracks: r.get::<_, i64>(0)? as u64,
                    analyzed: r.get::<_, i64>(1)? as u64,
                    missing: r.get::<_, i64>(2)? as u64,
                    crates: r.get::<_, i64>(3)? as u64,
                    hours: r.get(4)?,
                    bytes: r.get::<_, i64>(5)? as u64,
                })
            },
        )?)
    }

    // --- Analyse ------------------------------------------------------------------------------

    /// Enregistre une analyse sans écraser ce que l'utilisateur a verrouillé (tempo, grille, tonalité).
    pub fn save_analysis(&self, id: i64, o: &Output) -> Result<()> {
        let a = &o.analysis;
        let mut c = self.db();
        let tx = c.transaction()?;
        let overview = o.waveform.overview(opendeck_analyzer::waveform::OVERVIEW_COLUMNS);
        tx.execute(
            "INSERT OR REPLACE INTO analysis(track_id,version,json,waveform,overview,fingerprint) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                id,
                a.version,
                serde_json::to_string(a)?,
                o.waveform.to_bytes(),
                overview.to_bytes(),
                opendeck_analyzer::fingerprint::to_bytes(&o.fingerprint)
            ],
        )?;
        if let Some(g) = &a.grid {
            tx.execute(
                "INSERT INTO grids(track_id,json,locked) VALUES (?1,?2,0)
                 ON CONFLICT(track_id) DO UPDATE SET json=excluded.json WHERE grids.locked=0",
                params![id, serde_json::to_string(g)?],
            )?;
        }
        let d = &a.descriptors;
        tx.execute(
            "UPDATE tracks SET analyzed=1, duration=?2, lufs=?3, peak=?4, auto_gain=?5, energy=?6, danceability=?7,
               vocal=?8, mood=?9, bpm_confidence=?10, key_confidence=?11,
               bpm=CASE WHEN bpm_locked THEN bpm ELSE COALESCE(?12,bpm) END,
               key=CASE WHEN key_locked THEN key ELSE COALESCE(?13,key) END,
               camelot=CASE WHEN key_locked THEN camelot ELSE COALESCE(?14,camelot) END,
               genre=CASE WHEN genre='' THEN COALESCE(?15,'') ELSE genre END
             WHERE id=?1",
            params![
                id,
                a.duration,
                a.lufs,
                a.peak,
                a.auto_gain_db,
                d.energy,
                d.danceability,
                d.vocal,
                d.mood,
                a.bpm_confidence,
                a.key_confidence,
                a.bpm,
                a.key.map(|k| k.0),
                a.key.map(camelot_order),
                a.suggested_genre
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn analysis(&self, id: i64) -> Result<Option<Analysis>> {
        let s: Option<String> = self
            .db()
            .prepare_cached("SELECT json FROM analysis WHERE track_id=?1")?
            .query_row([id], |r| r.get(0))
            .optional()?;
        Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn waveform(&self, id: i64, overview: bool) -> Result<Option<Vec<u8>>> {
        let sql = if overview {
            "SELECT overview FROM analysis WHERE track_id=?1"
        } else {
            "SELECT waveform FROM analysis WHERE track_id=?1"
        };
        Ok(self.db().prepare_cached(sql)?.query_row([id], |r| r.get(0)).optional()?)
    }

    pub fn fingerprint(&self, id: i64) -> Result<Option<Vec<u32>>> {
        let b: Option<Vec<u8>> = self
            .db()
            .prepare_cached("SELECT fingerprint FROM analysis WHERE track_id=?1")?
            .query_row([id], |r| r.get(0))
            .optional()?;
        Ok(b.map(|b| opendeck_analyzer::fingerprint::from_bytes(&b)))
    }

    pub fn grid(&self, id: i64) -> Result<Option<BeatGrid>> {
        let s: Option<String> = self
            .db()
            .prepare_cached("SELECT json FROM grids WHERE track_id=?1")?
            .query_row([id], |r| r.get(0))
            .optional()?;
        // Repasse par le constructeur : une grille stockée incohérente est ignorée, pas propagée.
        Ok(s.and_then(|s| serde_json::from_str::<BeatGrid>(&s).ok()).and_then(|g| BeatGrid::new(g.anchors().to_vec())))
    }

    /// Grille corrigée à la main : elle est verrouillée contre les analyses futures.
    pub fn set_grid(&self, id: i64, g: &BeatGrid, locked: bool) -> Result<()> {
        let c = self.db();
        c.execute(
            "INSERT OR REPLACE INTO grids(track_id,json,locked) VALUES (?1,?2,?3)",
            params![id, serde_json::to_string(g)?, locked],
        )?;
        c.execute("UPDATE tracks SET bpm=?1, bpm_locked=?2 WHERE id=?3", params![g.base_bpm(), locked, id])?;
        Ok(())
    }

    pub fn unlock_analysis(&self, id: i64) -> Result<()> {
        let c = self.db();
        c.execute("UPDATE grids SET locked=0 WHERE track_id=?1", [id])?;
        c.execute("UPDATE tracks SET bpm_locked=0, key_locked=0, analyzed=0 WHERE id=?1", [id])?;
        Ok(())
    }

    // --- Repères ------------------------------------------------------------------------------

    pub fn cues(&self, id: i64) -> Result<Vec<Cue>> {
        Ok(self
            .db()
            .prepare_cached("SELECT kind,idx,sec,loop_sec,name,color FROM cues WHERE track_id=?1 ORDER BY kind,idx")?
            .query_map([id], |r| {
                Ok(Cue {
                    kind: CueKind::parse(&r.get::<_, String>(0)?),
                    idx: r.get(1)?,
                    sec: r.get(2)?,
                    loop_sec: r.get(3)?,
                    name: r.get(4)?,
                    color: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_cue(&self, id: i64, q: &Cue) -> Result<()> {
        if !(q.sec.is_finite() && q.loop_sec.is_finite()) || q.sec < -5.0 || q.loop_sec < 0.0 || q.idx > 63 {
            return reject("repère invalide");
        }
        self.db().execute(
            "INSERT OR REPLACE INTO cues(track_id,kind,idx,sec,loop_sec,name,color) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![id, q.kind.as_str(), q.idx, q.sec, q.loop_sec, clean_text(&q.name, 60), clean_color(&q.color)],
        )?;
        Ok(())
    }

    pub fn delete_cue(&self, id: i64, kind: CueKind, idx: u8) -> Result<()> {
        self.db()
            .execute("DELETE FROM cues WHERE track_id=?1 AND kind=?2 AND idx=?3", params![id, kind.as_str(), idx])?;
        Ok(())
    }

    pub fn save_flip(&self, id: i64, name: &str, json: &str) -> Result<i64> {
        let c = self.db();
        c.execute("INSERT INTO flips(track_id,name,json) VALUES (?1,?2,?3)", params![id, clean_text(name, 60), json])?;
        Ok(c.last_insert_rowid())
    }

    pub fn flips(&self, id: i64) -> Result<Vec<(i64, String, String)>> {
        Ok(self
            .db()
            .prepare_cached("SELECT id,name,json FROM flips WHERE track_id=?1 ORDER BY id")?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_flip(&self, flip: i64) -> Result<()> {
        self.db().execute("DELETE FROM flips WHERE id=?1", [flip])?;
        Ok(())
    }

    // --- Crates -------------------------------------------------------------------------------

    pub fn crates(&self) -> Result<Vec<Crate>> {
        let mut v: Vec<(Crate, Option<String>)> = self
            .db()
            .prepare_cached(
                "SELECT c.id,c.parent_id,c.name,c.position,c.color,c.rules,
                   (SELECT COUNT(*) FROM crate_tracks x WHERE x.crate_id=c.id)
                 FROM crates c ORDER BY c.parent_id, c.position, c.name COLLATE NOCASE",
            )?
            .query_map([], |r| {
                Ok((
                    Crate {
                        id: r.get(0)?,
                        parent_id: r.get(1)?,
                        name: r.get(2)?,
                        position: r.get(3)?,
                        color: r.get(4)?,
                        rules: None,
                        count: r.get::<_, i64>(6)? as u64,
                    },
                    r.get(5)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (c, json) in &mut v {
            if let Some(j) = json {
                c.rules = serde_json::from_str(j).ok();
                if let Some(r) = &c.rules {
                    c.count = self.count_rule(r).unwrap_or(0);
                }
            }
        }
        Ok(v.into_iter().map(|x| x.0).collect())
    }

    pub fn count_rule(&self, r: &Rule) -> Result<u64> {
        let (sql, p) = smart::compile(r)?;
        Ok(self.db().query_row(&format!("SELECT COUNT(*) FROM tracks t WHERE {sql}"), params_from_iter(&p), |r| {
            r.get::<_, i64>(0)
        })? as u64)
    }

    pub fn crate_by_id(&self, id: i64) -> Result<Crate> {
        let (mut c, j) = self
            .db()
            .prepare_cached("SELECT id,parent_id,name,position,color,rules FROM crates WHERE id=?1")?
            .query_row([id], |r| {
                Ok((
                    Crate {
                        id: r.get(0)?,
                        parent_id: r.get(1)?,
                        name: r.get(2)?,
                        position: r.get(3)?,
                        color: r.get(4)?,
                        rules: None,
                        count: 0,
                    },
                    r.get::<_, Option<String>>(5)?,
                ))
            })
            .optional()?
            .ok_or_else(|| LibError::NotFound(format!("crate {id}")))?;
        c.rules = j.map(|j| serde_json::from_str(&j)).transpose()?;
        Ok(c)
    }

    pub fn create_crate(&self, name: &str, parent: Option<i64>, rules: Option<&Rule>) -> Result<i64> {
        let name = clean_text(name, 120);
        if name.is_empty() {
            return reject("donnez un nom à la crate");
        }
        if let Some(r) = rules {
            smart::compile(r)?;
        }
        let c = self.db();
        c.execute(
            "INSERT INTO crates(parent_id,name,rules,position)
             VALUES (?1,?2,?3,(SELECT COALESCE(MAX(position),0)+1 FROM crates WHERE parent_id IS ?1))",
            params![parent, name, rules.map(serde_json::to_string).transpose()?],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn update_crate(&self, id: i64, name: Option<&str>, rules: Option<&Rule>, color: Option<&str>) -> Result<()> {
        if let Some(r) = rules {
            smart::compile(r)?;
            self.db().execute("UPDATE crates SET rules=?1 WHERE id=?2", params![serde_json::to_string(r)?, id])?;
        }
        if let Some(n) = name.map(|n| clean_text(n, 120)).filter(|n| !n.is_empty()) {
            self.db().execute("UPDATE crates SET name=?1 WHERE id=?2", params![n, id])?;
        }
        if let Some(c) = color {
            self.db().execute("UPDATE crates SET color=?1 WHERE id=?2", params![clean_color(c), id])?;
        }
        Ok(())
    }

    /// Déplace une crate dans l'arborescence ; refuse d'en faire son propre descendant.
    pub fn move_crate(&self, id: i64, parent: Option<i64>, position: i64) -> Result<()> {
        let c = self.db();
        if let Some(p) = parent {
            let cycle: bool = c.query_row(
                "WITH RECURSIVE up(id) AS (SELECT ?1 UNION SELECT c.parent_id FROM crates c JOIN up ON c.id=up.id WHERE c.parent_id IS NOT NULL)
                 SELECT EXISTS(SELECT 1 FROM up WHERE id=?2)",
                [p, id],
                |r| r.get(0),
            )?;
            if cycle {
                return reject("une crate ne peut pas être rangée dans elle-même");
            }
        }
        c.execute(
            "UPDATE crates SET position=position+1 WHERE parent_id IS ?1 AND position>=?2",
            params![parent, position],
        )?;
        c.execute("UPDATE crates SET parent_id=?1, position=?2 WHERE id=?3", params![parent, position, id])?;
        Ok(())
    }

    pub fn delete_crate(&self, id: i64) -> Result<()> {
        self.db().execute("DELETE FROM crates WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn crate_add(&self, id: i64, tracks: &[i64]) -> Result<usize> {
        if self.crate_by_id(id)?.rules.is_some() {
            return reject("une crate intelligente se remplit par ses règles");
        }
        let mut c = self.db();
        let tx = c.transaction()?;
        let mut n = 0;
        for t in tracks {
            n += tx.execute(
                "INSERT OR IGNORE INTO crate_tracks(crate_id,track_id,position)
                 SELECT ?1,?2,(SELECT COALESCE(MAX(position),0)+1 FROM crate_tracks WHERE crate_id=?1)
                 WHERE EXISTS (SELECT 1 FROM tracks WHERE id=?2)",
                [id, *t],
            )?;
        }
        tx.commit()?;
        Ok(n)
    }

    pub fn crate_remove(&self, id: i64, tracks: &[i64]) -> Result<()> {
        let mut c = self.db();
        let tx = c.transaction()?;
        for t in tracks {
            tx.execute("DELETE FROM crate_tracks WHERE crate_id=?1 AND track_id=?2", [id, *t])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Réécrit l'ordre d'une crate manuelle. Les morceaux absents de `order` gardent leur place à la fin.
    pub fn crate_reorder(&self, id: i64, order: &[i64]) -> Result<()> {
        let mut c = self.db();
        let tx = c.transaction()?;
        tx.execute("UPDATE crate_tracks SET position=position+1000000 WHERE crate_id=?1", [id])?;
        for (i, t) in order.iter().enumerate() {
            tx.execute(
                "UPDATE crate_tracks SET position=?1 WHERE crate_id=?2 AND track_id=?3",
                [i as i64 + 1, id, *t],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // --- Historique ---------------------------------------------------------------------------

    pub fn start_session(&self, name: &str) -> Result<i64> {
        let c = self.db();
        c.execute("INSERT INTO sessions(name,started_at) VALUES (?1,?2)", params![clean_text(name, 120), now()])?;
        Ok(c.last_insert_rowid())
    }

    /// Titres joués juste après celui-ci dans une même soirée, et combien de fois.
    pub fn followers(&self, track: i64) -> Result<HashMap<i64, u32>> {
        let c = self.db();
        let mut q = c.prepare_cached(
            "SELECT b.track_id, COUNT(*) FROM plays a JOIN plays b ON b.id =
               (SELECT MIN(n.id) FROM plays n WHERE n.session_id=a.session_id AND n.id>a.id)
             WHERE a.track_id=?1 AND b.track_id IS NOT NULL AND b.track_id<>?1 GROUP BY b.track_id",
        )?;
        let rows = q.query_map([track], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Autres fichiers du même titre : même artiste, même nom, durée à deux secondes près.
    pub fn twins(&self, track: i64) -> Result<Vec<(i64, String)>> {
        let c = self.db();
        let mut q = c.prepare_cached(
            "SELECT b.id, b.path FROM tracks a JOIN tracks b ON b.id<>a.id AND b.title=a.title COLLATE NOCASE
               AND b.artist=a.artist COLLATE NOCASE AND ABS(b.duration-a.duration)<2.0
             WHERE a.id=?1 AND a.title<>'' ORDER BY b.id LIMIT 20",
        )?;
        let rows = q.query_map([track], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn log_play(&self, session: i64, track: i64, deck: u8) -> Result<()> {
        let mut c = self.db();
        let tx = c.transaction()?;
        let t = now();
        tx.execute(
            "INSERT INTO plays(session_id,track_id,title,artist,deck,played_at) SELECT ?1,id,title,artist,?3,?4 FROM tracks WHERE id=?2",
            params![session, track, deck, t],
        )?;
        tx.execute("UPDATE tracks SET play_count=play_count+1, last_played=?1 WHERE id=?2", [t, track])?;
        tx.commit()?;
        Ok(())
    }

    pub fn sessions(&self) -> Result<Vec<Session>> {
        Ok(self
            .db()
            .prepare_cached(
                "SELECT s.id,s.name,s.started_at,COUNT(p.id) FROM sessions s LEFT JOIN plays p ON p.session_id=s.id
                 GROUP BY s.id ORDER BY s.started_at DESC, s.id DESC LIMIT 500",
            )?
            .query_map([], |r| Ok(Session { id: r.get(0)?, name: r.get(1)?, started_at: r.get(2)?, plays: r.get(3)? }))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn plays(&self, session: i64) -> Result<Vec<Play>> {
        Ok(self
            .db()
            .prepare_cached(
                "SELECT track_id,title,artist,deck,played_at FROM plays WHERE session_id=?1 ORDER BY played_at,id",
            )?
            .query_map([session], |r| {
                Ok(Play {
                    track_id: r.get(0)?,
                    title: r.get(1)?,
                    artist: r.get(2)?,
                    deck: r.get(3)?,
                    played_at: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Supprime les sessions vides et ne garde que les `keep` plus récentes. À appeler au démarrage,
    /// avant d'en ouvrir une nouvelle.
    pub fn prune_sessions(&self, keep: i64) -> Result<()> {
        self.db().execute(
            "DELETE FROM sessions WHERE id NOT IN (SELECT session_id FROM plays)
             OR id NOT IN (SELECT id FROM sessions ORDER BY started_at DESC, id DESC LIMIT ?1)",
            [keep.max(1)],
        )?;
        Ok(())
    }

    // --- Réglages et documents ----------------------------------------------------------------

    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let s: Option<String> = self
            .db()
            .prepare_cached("SELECT json FROM settings WHERE key=?1")?
            .query_row([key], |r| r.get(0))
            .optional()?;
        Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, v: &T) -> Result<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO settings(key,json) VALUES (?1,?2)",
            params![clean_text(key, 100), serde_json::to_string(v)?],
        )?;
        Ok(())
    }

    /// Objets nommés de l'utilisateur : presets d'effets, projets timeline, mappings, patterns…
    pub fn save_doc(&self, kind: &str, name: &str, json: &str) -> Result<()> {
        let name = clean_text(name, 120);
        if name.is_empty() || json.len() > 32 * 1024 * 1024 {
            return reject("document invalide");
        }
        serde_json::from_str::<serde::de::IgnoredAny>(json)?;
        self.db().execute(
            "INSERT OR REPLACE INTO documents(kind,name,json,updated_at) VALUES (?1,?2,?3,?4)",
            params![clean_text(kind, 40), name, json, now()],
        )?;
        Ok(())
    }

    pub fn docs(&self, kind: &str) -> Result<Vec<(String, String, i64)>> {
        Ok(self
            .db()
            .prepare_cached("SELECT name,json,updated_at FROM documents WHERE kind=?1 ORDER BY name COLLATE NOCASE")?
            .query_map([kind], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn doc(&self, kind: &str, name: &str) -> Result<Option<String>> {
        Ok(self
            .db()
            .prepare_cached("SELECT json FROM documents WHERE kind=?1 AND name=?2")?
            .query_row([kind, name], |r| r.get(0))
            .optional()?)
    }

    pub fn delete_doc(&self, kind: &str, name: &str) -> Result<()> {
        self.db().execute("DELETE FROM documents WHERE kind=?1 AND name=?2", [kind, name])?;
        Ok(())
    }

    // --- Maintenance --------------------------------------------------------------------------

    /// Copie légère pour la synchronisation : sans les formes d'onde détaillées, recalculées au besoin.
    pub fn backup_slim(&self, to: &Path) -> Result<()> {
        if to.exists() {
            std::fs::remove_file(to)?;
        }
        self.db().execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
        let c = Connection::open(to)?;
        c.execute_batch("UPDATE analysis SET waveform = x''; VACUUM;")?;
        Ok(())
    }

    /// Copie cohérente et horodatée de la base, en gardant les `keep` plus récentes.
    pub fn backup(&self, dir: &Path, keep: usize) -> Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        let (y, m, d, h, mi, s) = civil(now());
        let base = dir.join(format!("opendeck-{y:04}{m:02}{d:02}-{h:02}{mi:02}{s:02}.db"));
        let p = crate::paths::unique_path(&base, |p| p.exists());
        self.db().execute("VACUUM INTO ?1", [p.to_string_lossy()])?;
        // Une sauvegarde illisible ne vaut rien : on la vérifie avant d'effacer les anciennes.
        let check: String = Connection::open(&p)?.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if check != "ok" {
            let _ = std::fs::remove_file(&p);
            return reject("la sauvegarde n'a pas passé la vérification d'intégrité");
        }
        // Tri par date réelle : deux sauvegardes de la même seconde ont des noms qui se classent mal.
        let mut others: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir)?
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|q| *q != p)
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("opendeck-") && n.ends_with(".db"))
            })
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .collect();
        others.sort();
        for (_, old) in others.iter().rev().skip(keep.max(1) - 1) {
            let _ = std::fs::remove_file(old);
        }
        Ok(p)
    }

    pub fn count(&self) -> Result<u64> {
        Ok(self.db().query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get::<_, i64>(0))? as u64)
    }

    /// Contrôle rapide de l'ouverture : pages de la base et index de recherche. Sur sa propre connexion,
    /// pour ne faire attendre personne.
    pub fn quick_check(&self) -> Result<bool> {
        let Some(p) = &self.path else { return Ok(true) };
        let c = Connection::open(p)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        let pages: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        let words = c.execute("INSERT INTO tracks_fts(tracks_fts) VALUES('integrity-check')", []);
        if let Err(e) = &words {
            tracing::warn!(error = %e, "index de recherche à refaire");
            c.execute("INSERT INTO tracks_fts(tracks_fts) VALUES('rebuild')", [])?;
        }
        Ok(pages == "ok")
    }

    pub fn check_integrity(&self) -> Result<Vec<String>> {
        let c = self.db();
        let mut v: Vec<String> =
            c.prepare("PRAGMA integrity_check")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        v.retain(|s| s != "ok");
        let fk = c.prepare("PRAGMA foreign_key_check")?.query_map([], |r| r.get::<_, String>(0))?.count();
        if fk > 0 {
            v.push(format!("{fk} référence(s) orpheline(s)"));
        }
        Ok(v)
    }
}

/// Clé de tri de la roue Camelot : 1A, 1B, 2A…
pub(crate) fn camelot_order(k: Key) -> i64 {
    k.camelot_number() as i64 * 2 + i64::from(!k.is_minor())
}

/// Date civile UTC à partir d'un horodatage Unix (algorithme de Howard Hinnant).
pub fn civil(t: i64) -> (i64, u32, u32, u32, u32, u32) {
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400) as u32);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, secs / 3_600, secs / 60 % 60, secs % 60)
}
