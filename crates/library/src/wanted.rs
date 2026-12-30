//! Liste d'achats : les titres repérés ailleurs et absents de la bibliothèque.

use std::fmt::Write as _;

use rusqlite::params;
use serde::Serialize;

use crate::db::{Library, now};
use crate::error::Result;
use crate::interop::csv_cell;
use crate::interop::lists::Listed;
use crate::matching::{Index, wish_key};
use crate::validate::clean_text;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wish {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Option<f64>,
    /// Service où le titre a été vu, et sa page.
    pub source: String,
    pub link: String,
    pub added_at: i64,
    /// Playlists qui le recevront dès que le fichier sera là.
    pub crates: Vec<i64>,
}

impl Library {
    /// Ajoute des titres ; un titre déjà présent n'est pas doublé mais sera rangé aussi dans `crate_id`.
    pub fn wish(&self, items: &[Listed], source: &str, crate_id: Option<i64>) -> Result<usize> {
        let mut c = self.db();
        let tx = c.transaction()?;
        let mut n = 0;
        for t in items {
            let (title, artist) = (clean_text(&t.title, 300), clean_text(&t.artist, 300));
            if title.is_empty() {
                continue;
            }
            let key = wish_key(&title, &artist);
            let link = if t.link.starts_with("https://") { clean_text(&t.link, 500) } else { String::new() };
            let secs = t.duration.filter(|d| d.is_finite() && *d > 0.0);
            n += tx.execute(
                "INSERT OR IGNORE INTO wanted (match_key,title,artist,album,duration,source,link,added_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![key, title, artist, clean_text(&t.album, 300), secs, clean_text(source, 40), link, now()],
            )?;
            if let Some(k) = crate_id {
                tx.execute(
                    "INSERT OR IGNORE INTO wanted_crates SELECT id,?2 FROM wanted WHERE match_key=?1",
                    params![key, k],
                )?;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    pub fn wanted(&self) -> Result<Vec<Wish>> {
        let db = self.db();
        let mut q = db.prepare_cached(
            "SELECT id,title,artist,album,duration,source,link,added_at,
               (SELECT group_concat(crate_id) FROM wanted_crates w WHERE w.wanted_id=wanted.id)
             FROM wanted ORDER BY added_at DESC, artist COLLATE NOCASE, title COLLATE NOCASE",
        )?;
        let rows = q.query_map([], |r| {
            Ok(Wish {
                id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                album: r.get(3)?,
                duration: r.get(4)?,
                source: r.get(5)?,
                link: r.get(6)?,
                added_at: r.get(7)?,
                crates: r
                    .get::<_, Option<String>>(8)?
                    .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
                    .unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn unwish(&self, ids: &[i64]) -> Result<usize> {
        let mut c = self.db();
        let tx = c.transaction()?;
        let mut n = 0;
        for i in ids {
            n += tx.execute("DELETE FROM wanted WHERE id=?1", [i])?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Range les titres enfin arrivés dans leurs playlists et les retire de la liste. Renvoie leur nombre.
    pub fn settle_wanted(&self, index: &Index) -> Result<usize> {
        let mut found = vec![];
        for w in self.wanted()? {
            if let Some(t) = index.find(&w.title, &w.artist, w.duration) {
                for c in &w.crates {
                    self.crate_add(*c, &[t])?;
                }
                found.push(w.id);
            }
        }
        self.unwish(&found)
    }
}

pub fn to_csv(w: &[Wish]) -> String {
    let mut s = String::from("artiste,titre,album,duree,lien\r\n");
    for x in w {
        let secs = x.duration.map(|d| d.round() as u64);
        let _ = write!(
            s,
            "{},{},{},{},{}\r\n",
            csv_cell(&x.artist),
            csv_cell(&x.title),
            csv_cell(&x.album),
            secs.map(|d| format!("{}:{:02}", d / 60, d % 60)).unwrap_or_default(),
            csv_cell(&x.link)
        );
    }
    s
}

/// Playlist de titres sans fichier : chaque entrée porte la page du morceau, sinon le nom attendu.
pub fn to_m3u8(w: &[Wish]) -> String {
    let mut s = String::from("#EXTM3U\n");
    for x in w {
        let name = if x.artist.is_empty() { x.title.clone() } else { format!("{} - {}", x.artist, x.title) };
        let place =
            if x.link.is_empty() { format!("{}.mp3", crate::paths::sanitize_file_name(&name)) } else { x.link.clone() };
        let _ = write!(s, "#EXTINF:{},{name}\n{place}\n", x.duration.map_or(-1, |d| d.round() as i64));
    }
    s
}
