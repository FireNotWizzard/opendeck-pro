//! Morceaux d'un serveur personnel joués sans être copiés : ils ont une vraie fiche (repères, grille,
//! analyse, historique) dont le fichier n'est qu'un cache, redemandé au serveur quand il n'est plus là.

use std::collections::HashMap;
use std::path::Path;
use std::time::UNIX_EPOCH;

use rusqlite::{OptionalExtension, params};

use crate::db::{Library, now};
use crate::error::{Result, reject};
use crate::validate::{MAX_AUDIO, check_audio, clean_text};
use crate::{paths, tags};

/// D'où vient un morceau : service, compte (adresse et utilisateur) et identifiant chez lui.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub source: String,
    pub account: String,
    pub id: String,
}

/// Ce que le serveur annonce avant la réception.
#[derive(Clone, Debug, Default)]
pub struct Announced {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<i32>,
    pub duration: f64,
}

impl Library {
    /// Fiche du morceau distant, créée au besoin. `path` : emplacement du cache, stable d'une fois à l'autre.
    pub fn remote_track(&self, o: &Origin, a: &Announced, path: &Path) -> Result<i64> {
        if let Some(id) = self.remote_id(o)? {
            return Ok(id);
        }
        let path = paths::absolute(path)?;
        let Some(p) = path.to_str() else { return reject("nom de fichier illisible (encodage non UTF-8)") };
        let secs = if a.duration.is_finite() { a.duration.clamp(0.0, 1e6) } else { 0.0 };
        let mut c = self.db();
        let tx = c.transaction()?;
        tx.execute(
            "INSERT INTO tracks (path,title,artist,album,genre,year,duration,source,added_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(path) DO NOTHING",
            params![
                p,
                clean_text(&a.title, 300),
                clean_text(&a.artist, 300),
                clean_text(&a.album, 300),
                clean_text(&a.genre, 100),
                a.year,
                secs,
                clean_text(&o.source, 40),
                now()
            ],
        )?;
        let id: i64 = tx.query_row("SELECT id FROM tracks WHERE path=?1", [p], |r| r.get(0))?;
        tx.execute("INSERT INTO remote_tracks VALUES (?1,?2,?3,?4)", params![id, o.source, o.account, o.id])?;
        tx.commit()?;
        Ok(id)
    }

    fn remote_id(&self, o: &Origin) -> Result<Option<i64>> {
        Ok(self
            .db()
            .prepare_cached("SELECT track_id FROM remote_tracks WHERE source=?1 AND account=?2 AND remote_id=?3")?
            .query_row([&o.source, &o.account, &o.id], |r| r.get(0))
            .optional()?)
    }

    pub fn origin(&self, track: i64) -> Result<Option<Origin>> {
        Ok(self
            .db()
            .prepare_cached("SELECT source,account,remote_id FROM remote_tracks WHERE track_id=?1")?
            .query_row([track], |r| Ok(Origin { source: r.get(0)?, account: r.get(1)?, id: r.get(2)? }))
            .optional()?)
    }

    /// Morceaux de ce compte qui ont déjà une fiche : identifiant distant, puis morceau.
    pub fn remote_known(&self, source: &str, account: &str) -> Result<HashMap<String, i64>> {
        Ok(self
            .db()
            .prepare_cached("SELECT remote_id,track_id FROM remote_tracks WHERE source=?1 AND account=?2")?
            .query_map([source, account], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Le fichier est entier : complète la fiche avec ses caractéristiques réelles. Les textes viennent du
    /// serveur ou de l'utilisateur et ne sont pas touchés. Renvoie vrai s'il doit être analysé.
    pub fn remote_arrived(&self, track: i64, path: &Path) -> Result<bool> {
        let path = paths::absolute(path)?;
        let kind = check_audio(&path, MAX_AUDIO)?;
        let meta = std::fs::metadata(&path)?;
        let mtime = meta.modified().ok().and_then(|m| m.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let t = tags::read(&path).unwrap_or_default();
        self.db().execute(
            "UPDATE tracks SET size=?2, mtime=?3, codec=?4, bitrate=?5, sample_rate=?6, channels=?7,
               duration=CASE WHEN ?8>0 THEN ?8 ELSE duration END, genre=CASE WHEN genre='' THEN ?9 ELSE genre END,
               sha256=NULL, missing=0 WHERE id=?1",
            params![
                track,
                meta.len() as i64,
                mtime as i64,
                format!("{kind:?}").to_lowercase(),
                t.bitrate,
                t.sample_rate,
                t.channels,
                t.duration,
                t.genre
            ],
        )?;
        Ok(!self.track(track)?.analyzed)
    }

    // --- Listes suivies chez les services --------------------------------------------------------------

    /// Playlist locale reliée à une liste d'un service.
    pub fn list_crate(&self, source: &str, list: &str) -> Result<Option<i64>> {
        Ok(self
            .db()
            .prepare_cached("SELECT crate_id FROM source_lists WHERE source=?1 AND list_id=?2")?
            .query_row([source, list], |r| r.get(0))
            .optional()?)
    }

    pub fn link_list(&self, source: &str, list: &str, crate_id: i64) -> Result<()> {
        self.db().execute(
            "INSERT INTO source_lists VALUES (?1,?2,?3,?4)
             ON CONFLICT(source,list_id) DO UPDATE SET crate_id=excluded.crate_id, synced_at=excluded.synced_at",
            params![source, list, crate_id, now()],
        )?;
        Ok(())
    }

    /// Listes suivies : identifiant chez le service, puis date de la dernière synchronisation.
    pub fn linked_lists(&self, source: &str) -> Result<HashMap<String, i64>> {
        Ok(self
            .db()
            .prepare_cached("SELECT list_id,synced_at FROM source_lists WHERE source=?1")?
            .query_map([source], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Déconnexion : plus rien ne relie la bibliothèque à ce service. Les playlists créées restent.
    pub fn forget_source(&self, source: &str) -> Result<()> {
        let mut c = self.db();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM source_lists WHERE source=?1", [source])?;
        tx.execute("UPDATE wanted SET source='', link='' WHERE source=?1", [source])?;
        Ok(tx.commit()?)
    }
}
