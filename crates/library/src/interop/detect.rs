//! Repère les bibliothèques d'autres logiciels déjà présentes sur l'ordinateur, sans rien ouvrir ni modifier.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Software {
    Rekordbox,
    Serato,
    Traktor,
    #[serde(rename = "virtualdj")]
    VirtualDj,
    Mixxx,
    #[serde(rename = "enginedj")]
    EngineDj,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub software: Software,
    /// Fichier ou dossier à importer ; absent si l'utilisateur doit d'abord exporter sa collection.
    pub path: Option<PathBuf>,
}

/// Dossiers où chercher. Tous facultatifs : un système peut ne pas les définir.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub home: PathBuf,
    pub documents: Option<PathBuf>,
    pub music: Option<PathBuf>,
    /// `%APPDATA%` et `%LOCALAPPDATA%`, `~/Library/Application Support`, `~/.local/share`…
    pub data: Vec<PathBuf>,
    /// Racines des disques et clés USB.
    pub drives: Vec<PathBuf>,
}

fn file(p: PathBuf) -> Option<PathBuf> {
    p.is_file().then_some(p)
}

/// Le dossier Traktor le plus récent : « Traktor 3.11.1 » passe après « Traktor 3.4.2 ».
fn traktor(documents: &Path) -> Option<PathBuf> {
    let version = |p: &Path| -> Vec<u32> {
        let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        n.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect()
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(documents.join("Native Instruments"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Traktor")))
        .collect();
    v.sort_by_key(|p| version(p));
    v.into_iter().rev().find_map(|p| file(p.join("collection.nml")))
}

pub fn detect(at: &Places) -> Vec<Found> {
    let documents = at.documents.clone().unwrap_or_else(|| at.home.join("Documents"));
    let music = at.music.clone().unwrap_or_else(|| at.home.join("Music"));
    let mut out: Vec<Found> = vec![];
    let mut add = |software, path: Option<PathBuf>| {
        if !out.iter().any(|f| f.software == software && f.path == path) {
            out.push(Found { software, path });
        }
    };

    // rekordbox chiffre sa base : seul l'export XML, que l'utilisateur lance lui-même, est lisible.
    let xml =
        [documents.join("rekordbox.xml"), documents.join("rekordbox/rekordbox.xml"), at.home.join("rekordbox.xml")]
            .into_iter()
            .find_map(file);
    let installed = at.data.iter().any(|d| d.join("Pioneer/rekordbox").is_dir() || d.join("Pioneer").is_dir());
    if xml.is_some() || installed {
        add(Software::Rekordbox, xml);
    }

    for root in std::iter::once(&music).chain(&at.drives) {
        let s = root.join("_Serato_");
        if s.join("database V2").is_file() || s.join("Subcrates").is_dir() {
            add(Software::Serato, Some(s));
        }
    }

    if let Some(p) = traktor(&documents) {
        add(Software::Traktor, Some(p));
    }

    let mut vdj: Vec<PathBuf> = at.data.iter().map(|d| d.join("VirtualDJ")).collect();
    vdj.push(documents.join("VirtualDJ"));
    vdj.extend(at.drives.iter().map(|d| d.join("VirtualDJ")));
    for p in vdj.into_iter().filter_map(|d| file(d.join("database.xml"))) {
        add(Software::VirtualDj, Some(p));
    }

    let mut mixxx: Vec<PathBuf> = at.data.iter().map(|d| d.join("Mixxx")).collect();
    mixxx.push(at.home.join(".mixxx"));
    mixxx.push(at.home.join(".var/app/org.mixxx.Mixxx/.mixxx"));
    mixxx.push(at.home.join("Library/Containers/org.mixxx.mixxx/Data/Library/Application Support/Mixxx"));
    if let Some(p) = mixxx.into_iter().find_map(|d| file(d.join("mixxxdb.sqlite"))) {
        add(Software::Mixxx, Some(p));
    }

    for root in std::iter::once(&music).chain(&at.drives) {
        if let Some(p) = file(root.join("Engine Library/Database2/m.db")) {
            add(Software::EngineDj, Some(p));
        }
    }
    out
}
