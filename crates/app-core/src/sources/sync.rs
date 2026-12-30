//! Playlists suivies et liste d'achats : ce qui est vu ailleurs devient une playlist locale, et ce qui
//! manque une liste de courses.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use opendeck_library::interop::lists::{self, Listed};
use opendeck_library::validate::clean_text;
use opendeck_library::wanted::{to_csv, to_m3u8};
use serde_json::{Value, json};

use super::{Browse, Capability, RemoteTrack, SourceId, Wanted};
use crate::{App, Event, Level, Result, text};

/// Titres lus au plus dans une liste.
const MAX_LIST: usize = 10_000;

fn listed(t: &RemoteTrack) -> Listed {
    Listed {
        title: t.title.clone(),
        artist: t.artist.clone(),
        album: t.album.clone(),
        duration: Some(t.duration),
        link: t.link.clone(),
    }
}

impl App {
    /// Recopie une liste d'un service dans une playlist locale. Refaire l'opération ajoute les nouveautés,
    /// sans jamais retirer un morceau rangé à la main.
    pub fn source_sync(self: &Arc<Self>, id: SourceId, list: String, name: &str) -> Result<u64> {
        let name = clean_text(name, 120);
        if name.is_empty() || list.is_empty() || list.len() > 1_000 {
            return Err("liste inconnue".into());
        }
        let app = self.clone();
        let label = format!("{} : {name}", self.tr("Synchronisation", "Syncing"));
        self.jobs.spawn(&self.bus, "source", label, move |ctx| {
            let mut b = Browse { list: Some(list.clone()), ..Default::default() };
            let mut all: Vec<RemoteTrack> = vec![];
            loop {
                let l = app.source_browse(id, b.clone())?;
                all.extend(l.tracks);
                // Le total n'est pas toujours annoncé : la barre avance sans prétendre le connaître.
                ctx.progress(1.0 - 1.0 / (1.0 + all.len() as f32 / 200.0));
                match l.next {
                    Some(n) if all.len() < MAX_LIST && Some(&n) != b.cursor.as_ref() => b.cursor = Some(n),
                    _ => break,
                }
                if ctx.cancelled() {
                    return Err("synchronisation annulée".into());
                }
            }
            let known = app.lib.list_crate(id.as_str(), &list).map_err(text)?;
            let to = match known {
                Some(c) => c,
                None => app.lib.create_crate(&name, None, None).map_err(text)?,
            };
            app.lib.link_list(id.as_str(), &list, to).map_err(text)?;
            let missing: Vec<&RemoteTrack> = all.iter().filter(|t| t.local.is_none()).collect();
            let mut ids: Vec<i64> = all.iter().filter_map(|t| t.local).collect();
            let matched = ids.len();
            if id.capability() == Capability::Full {
                // Un serveur personnel donne ses fichiers : rien ne manque, tout peut être joué.
                let account = app.provider(id)?.account()?;
                ids.clear();
                for t in &all {
                    ids.push(match t.local {
                        Some(i) => i,
                        None => app.remote_row(id, &account, &wanted(t))?,
                    });
                }
            } else {
                let rows: Vec<Listed> = missing.iter().map(|t| listed(t)).collect();
                app.lib.wish(&rows, id.as_str(), Some(to)).map_err(text)?;
            }
            app.lib.crate_add(to, &ids).map_err(text)?;
            app.bus.emit(&Event::Library);
            Ok(json!({ "crate": to, "total": all.len(), "matched": matched, "missing": missing.len() }))
        })
    }

    /// Importe une liste de titres (CSV, JSON, M3U8, TXT) : même traitement qu'une playlist d'un service.
    pub fn list_import(self: &Arc<Self>, path: PathBuf) -> Result<u64> {
        let app = self.clone();
        let label = self.tr("Import d'une liste de titres", "Importing a track list").to_string();
        self.jobs.spawn(&self.bus, "source", label, move |_| {
            let index = app.index()?;
            let (mut total, mut matched) = (0, 0);
            let found = lists::read(&path).map_err(text)?;
            let count = found.len();
            for (name, rows) in found {
                let to = app.lib.find_or_create(&name, None).map_err(text)?;
                let (mut ids, mut missing) = (vec![], vec![]);
                total += rows.len();
                for r in rows {
                    match index.find(&r.title, &r.artist, r.duration) {
                        Some(i) => ids.push(i),
                        None => missing.push(r),
                    }
                }
                matched += ids.len();
                app.lib.crate_add(to, &ids).map_err(text)?;
                app.lib.wish(&missing, "", Some(to)).map_err(text)?;
            }
            app.bus.emit(&Event::Library);
            Ok(json!({ "lists": count, "total": total, "matched": matched, "missing": total - matched }))
        })
    }

    /// Range les titres recherchés dont le fichier vient d'arriver.
    pub(crate) fn settle_wanted(&self) {
        let r = self.index().and_then(|i| self.lib.settle_wanted(&i).map_err(text));
        match r {
            Ok(0) => {}
            Ok(n) => {
                self.bus.emit(&Event::Library);
                self.toast(
                    Level::Success,
                    match self.settings.read().lang {
                        crate::Lang::Fr => {
                            format!("{n} titres de la liste d'achats sont arrivés dans la bibliothèque.")
                        }
                        crate::Lang::En => format!("{n} tracks from the wanted list have reached your library."),
                    },
                );
            }
            Err(e) => tracing::warn!(error = %e, "liste d'achats non mise à jour"),
        }
    }

    pub fn wanted_list(&self) -> Result<Value> {
        if !self.lib.wanted().map_err(text)?.is_empty() {
            self.settle_wanted();
        }
        serde_json::to_value(self.lib.wanted().map_err(text)?).map_err(text)
    }

    pub fn wanted_add(&self, source: Option<SourceId>, tracks: &[Wanted]) -> Result<usize> {
        let rows: Vec<Listed> = tracks
            .iter()
            .take(MAX_LIST)
            .map(|t| Listed {
                title: t.title.clone(),
                artist: t.artist.clone(),
                album: t.album.clone(),
                duration: Some(t.duration),
                link: super::page(&t.link),
            })
            .collect();
        let n = self.lib.wish(&rows, source.map_or("", SourceId::as_str), None).map_err(text)?;
        self.bus.emit(&Event::Library);
        Ok(n)
    }

    /// CSV ou M3U8, selon l'extension choisie.
    pub fn wanted_export(&self, path: &Path) -> Result<usize> {
        let w = self.lib.wanted().map_err(text)?;
        let m3u = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3u8"));
        std::fs::write(path, if m3u { to_m3u8(&w) } else { to_csv(&w) }).map_err(text)?;
        Ok(w.len())
    }
}

fn wanted(t: &RemoteTrack) -> Wanted {
    Wanted {
        id: t.id.clone(),
        title: t.title.clone(),
        artist: t.artist.clone(),
        album: t.album.clone(),
        genre: t.genre.clone(),
        year: t.year.and_then(|y| y.try_into().ok()),
        duration: t.duration,
        format: t.format.clone(),
        link: t.link.clone(),
    }
}
