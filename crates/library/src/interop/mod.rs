//! Échanges avec les autres logiciels : rekordbox, Traktor, Serato, VirtualDJ, Mixxx, Engine DJ, M3U8,
//! CUE, tracklists, clé USB.

pub mod cue;
pub mod detect;
pub mod engine_dj;
mod foreign_db;
pub mod lists;
pub mod m3u;
pub mod mixxx;
pub mod rekordbox;
pub mod serato;
pub mod traktor;
pub mod usb;
pub mod virtualdj;

use std::path::PathBuf;

use opendeck_engine::grid::BeatGrid;
use serde::Serialize;

use crate::db::{Library, TrackPatch};
use crate::error::Result;
use crate::model::Cue;

/// Morceau décrit par un autre logiciel.
#[derive(Clone, Debug, Default)]
pub struct ForeignTrack {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub comment: String,
    pub year: Option<i32>,
    pub rating: Option<u8>,
    pub key: Option<String>,
    pub grid: Option<BeatGrid>,
    pub cues: Vec<Cue>,
}

/// Playlist ou dossier, avec son chemin dans l'arborescence.
#[derive(Clone, Debug, Default)]
pub struct ForeignList {
    pub folders: Vec<String>,
    pub name: String,
    pub paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct ForeignLibrary {
    pub tracks: Vec<ForeignTrack>,
    pub lists: Vec<ForeignList>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub tracks: usize,
    pub cues: usize,
    pub grids: usize,
    pub crates: usize,
    pub missing: usize,
    pub rejected: usize,
}

/// Taille maximale d'un fichier de collection (XML/NML).
pub(crate) const MAX_COLLECTION: u64 = 1 << 30;

impl Library {
    /// Intègre une collection étrangère. Les repères et grilles déjà présents dans OpenDeck sont conservés.
    pub fn import_foreign(&self, f: &ForeignLibrary, source: &str) -> Result<ImportReport> {
        let mut r = ImportReport::default();
        let mut ids = std::collections::HashMap::new();
        for t in &f.tracks {
            if !t.path.is_file() {
                r.missing += 1;
                continue;
            }
            let Ok(added) = self.add_file(&t.path, source) else {
                r.rejected += 1;
                continue;
            };
            let id = added.id();
            ids.insert(t.path.clone(), id);
            r.tracks += 1;
            let some = |s: &String| (!s.trim().is_empty()).then(|| s.clone());
            let patch = TrackPatch {
                title: some(&t.title),
                artist: some(&t.artist),
                album: some(&t.album),
                genre: some(&t.genre),
                comment: some(&t.comment),
                year: t.year,
                rating: t.rating.filter(|r| *r > 0),
                key: t.key.clone().filter(|k| opendeck_analyzer::Key::parse(k).is_some()),
                ..Default::default()
            };
            self.update_track(id, &patch)?;
            if let Some(g) = &t.grid
                && self.grid(id)?.is_none()
            {
                self.set_grid(id, g, true)?;
                r.grids += 1;
            }
            let have = self.cues(id)?;
            for c in &t.cues {
                if !have.iter().any(|h| h.kind == c.kind && h.idx == c.idx) && self.set_cue(id, c).is_ok() {
                    r.cues += 1;
                }
            }
        }
        for l in &f.lists {
            let mut parent = None;
            for d in &l.folders {
                parent = Some(self.find_or_create(d, parent)?);
            }
            let id = self.find_or_create(&l.name, parent)?;
            r.crates += 1;
            let mut members = vec![];
            for p in &l.paths {
                match ids.get(p) {
                    Some(i) => members.push(*i),
                    None if p.is_file() => match self.add_file(p, source) {
                        Ok(a) => members.push(a.id()),
                        Err(_) => r.rejected += 1,
                    },
                    None => r.missing += 1,
                }
            }
            self.crate_add(id, &members)?;
        }
        Ok(r)
    }

    /// Playlist portant ce nom à cet endroit, créée au besoin.
    pub fn find_or_create(&self, name: &str, parent: Option<i64>) -> Result<i64> {
        let name = crate::validate::clean_text(name, 120);
        let name = if name.is_empty() { "Sans nom".to_string() } else { name };
        let found = self.ids(
            "SELECT id FROM crates WHERE name=?1 AND parent_id IS ?2 AND rules IS NULL",
            rusqlite::params![name, parent],
        )?;
        match found.first() {
            Some(i) => Ok(*i),
            None => self.create_crate(&name, parent, None),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TracklistFormat {
    Txt,
    Markdown,
    Csv,
    Json,
}

/// Ligne de tracklist ; `sec` est le minutage dans le mix quand il est connu.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TracklistRow {
    pub sec: Option<f64>,
    pub artist: String,
    pub title: String,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub label: String,
}

fn stamp(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3_600 {
        format!("{}:{:02}:{:02}", s / 3_600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Neutralise l'injection de formules dans un tableur (`=`, `+`, `-`, `@` en tête de cellule).
pub(crate) fn csv_cell(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t']) { format!("'{s}") } else { s.to_string() };
    if s.contains(['"', ',', ';', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

pub fn tracklist(rows: &[TracklistRow], title: &str, f: TracklistFormat) -> Result<String> {
    let name = |r: &TracklistRow| {
        if r.artist.is_empty() { r.title.clone() } else { format!("{} - {}", r.artist, r.title) }
    };
    Ok(match f {
        TracklistFormat::Txt => {
            let mut s = format!("{title}\n\n");
            for (i, r) in rows.iter().enumerate() {
                let at = r.sec.map(|x| format!("[{}] ", stamp(x))).unwrap_or_default();
                s.push_str(&format!("{:02}. {at}{}\n", i + 1, name(r)));
            }
            s
        }
        TracklistFormat::Markdown => {
            let esc = |s: &str| {
                s.replace('\\', "\\\\").replace('|', "\\|").replace('<', "&lt;").replace('*', "\\*").replace('[', "\\[")
            };
            let mut s = format!(
                "# {}\n\n| # | Minutage | Artiste | Titre | BPM | Tonalité |\n|---|---|---|---|---|---|\n",
                esc(title)
            );
            for (i, r) in rows.iter().enumerate() {
                s.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} |\n",
                    i + 1,
                    r.sec.map(stamp).unwrap_or_default(),
                    esc(&r.artist),
                    esc(&r.title),
                    r.bpm.map(|b| format!("{b:.1}")).unwrap_or_default(),
                    r.key.as_deref().unwrap_or_default()
                ));
            }
            s
        }
        TracklistFormat::Csv => {
            let mut s = String::from("numero,minutage,artiste,titre,bpm,tonalite,label\r\n");
            for (i, r) in rows.iter().enumerate() {
                s.push_str(&format!(
                    "{},{},{},{},{},{},{}\r\n",
                    i + 1,
                    r.sec.map(stamp).unwrap_or_default(),
                    csv_cell(&r.artist),
                    csv_cell(&r.title),
                    r.bpm.map(|b| format!("{b:.1}")).unwrap_or_default(),
                    r.key.as_deref().unwrap_or_default(),
                    csv_cell(&r.label)
                ));
            }
            s
        }
        TracklistFormat::Json => serde_json::to_string_pretty(&serde_json::json!({ "title": title, "tracks": rows }))?,
    })
}
