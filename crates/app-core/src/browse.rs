//! Explorateur : les dossiers de l'ordinateur et les morceaux qu'ils contiennent, sans rien ajouter à la bibliothèque.

use std::path::{Path, PathBuf};

use opendeck_library::validate::has_audio_extension;
use serde::Serialize;

use crate::{App, Result, text};

/// Au-delà, un dossier se parcourt mieux après import.
const MAX: usize = 5_000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub path: String,
    /// Morceau déjà dans la bibliothèque.
    pub track: Option<i64>,
    pub size: u64,
}

#[derive(Default, Serialize)]
pub struct Folder {
    pub path: Option<String>,
    pub parent: Option<String>,
    pub dirs: Vec<Entry>,
    pub files: Vec<Entry>,
    /// Vrai si le dossier contient plus d'éléments que ceux montrés.
    pub cut: bool,
}

fn entry(p: &Path, name: Option<String>) -> Entry {
    let name = name.or_else(|| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    Entry { name: name.unwrap_or_else(|| p.display().to_string()), path: p.display().to_string(), track: None, size: 0 }
}

/// Lettres des disques présents. Un disque réseau débranché met de longues secondes à répondre : il est laissé de côté.
#[cfg(windows)]
fn drives() -> Vec<char> {
    use std::time::{Duration, Instant};
    let (tx, rx) = std::sync::mpsc::channel();
    for c in 'A'..='Z' {
        let tx = tx.clone();
        std::thread::spawn(move || Path::new(&format!("{c}:\\")).is_dir().then(|| tx.send(c)));
    }
    drop(tx);
    let end = Instant::now() + Duration::from_millis(800);
    let mut found: Vec<char> =
        std::iter::from_fn(|| rx.recv_timeout(end.saturating_duration_since(Instant::now())).ok()).collect();
    found.sort_unstable();
    found
}

/// Points de départ : musique, téléchargements, bureau, dossier personnel, disques et clés USB.
fn roots(music: &Path) -> Vec<Entry> {
    let mut v = vec![];
    if let Some(u) = directories::UserDirs::new() {
        let some = [u.audio_dir(), u.download_dir(), u.desktop_dir(), Some(u.home_dir())];
        v.extend(some.into_iter().flatten().filter(|p| p.is_dir()).map(|p| entry(p, None)));
    }
    if music.is_dir() {
        v.push(entry(music, None));
    }
    #[cfg(windows)]
    v.extend(drives().into_iter().map(|c| entry(Path::new(&format!("{c}:\\")), Some(format!("{c}:")))));
    #[cfg(not(windows))]
    {
        let user = std::env::var("USER").unwrap_or_default();
        for m in ["/Volumes".to_string(), format!("/media/{user}"), format!("/run/media/{user}"), "/mnt".into()] {
            let disks = std::fs::read_dir(m).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir());
            v.extend(disks.map(|p| entry(&p, None)));
        }
        v.push(entry(Path::new("/"), Some("/".into())));
    }
    let mut seen = std::collections::HashSet::new();
    v.retain(|e| seen.insert(e.path.clone()));
    v
}

impl App {
    pub fn browse(&self, path: Option<&Path>) -> Result<Folder> {
        let Some(p) = path else {
            return Ok(Folder { dirs: roots(&self.paths.music), ..Default::default() });
        };
        if !p.is_absolute() {
            return Err("chemin refusé".into());
        }
        let p: PathBuf = opendeck_library::paths::absolute(p).map_err(text)?;
        let list = std::fs::read_dir(&p)
            .map_err(|_| self.tr("Ce dossier ne s'ouvre pas.", "This folder cannot be opened."))?;
        let mut f = Folder {
            path: Some(p.display().to_string()),
            parent: p.parent().map(|x| x.display().to_string()),
            ..Default::default()
        };
        for e in list.flatten() {
            let path = e.path();
            let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(['.', '$']));
            if hidden {
                continue;
            }
            if f.dirs.len() + f.files.len() >= MAX {
                f.cut = true;
                break;
            }
            // `metadata` suit les liens : un dossier relié s'ouvre comme un autre.
            let Ok(m) = std::fs::metadata(&path) else { continue };
            if m.is_dir() {
                f.dirs.push(entry(&path, None));
            } else if m.is_file() && has_audio_extension(&path) {
                let track = self.lib.track_by_path(&path.display().to_string()).ok().flatten().map(|t| t.id);
                f.files.push(Entry { track, size: m.len(), ..entry(&path, None) });
            }
        }
        let by = |e: &Entry| e.name.to_lowercase();
        f.dirs.sort_by_key(by);
        f.files.sort_by_key(by);
        Ok(f)
    }
}
