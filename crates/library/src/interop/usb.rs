//! Export vers une clé USB : copie vérifiée, playlists M3U8 relatives, XML rekordbox et manifeste SHA-256.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use super::{m3u, rekordbox};
use crate::db::Library;
use crate::error::{LibError, Result, reject};
use crate::model::{Query, SortKey, Track};
use crate::organize::copy_verified;
use crate::paths::{ensure_inside, safe_join, sanitize_file_name, unique_path};
use crate::scan::hash_file;

const MANIFEST: &str = "opendeck-manifest.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbReport {
    pub copied: usize,
    pub reused: usize,
    pub bytes: u64,
    pub failed: Vec<(String, String)>,
    pub playlists: usize,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Library {
    /// Exporte des crates (manuelles ou intelligentes) vers `usb`.
    pub fn export_usb(
        &self,
        usb: &Path,
        crates: &[i64],
        cancel: &AtomicBool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<UsbReport> {
        if !usb.is_dir() {
            return reject("la clé USB n'est pas accessible");
        }
        let content = usb.join("OpenDeck");
        std::fs::create_dir_all(content.join("Playlists"))?;
        let mut lists: Vec<(String, Vec<Track>)> = vec![];
        for id in crates {
            let c = self.crate_by_id(*id)?;
            let sort = if c.rules.is_some() { SortKey::Artist } else { SortKey::Position };
            let mut tracks = vec![];
            loop {
                let p = self.search(&Query {
                    crate_id: Some(*id),
                    sort,
                    limit: 5_000,
                    offset: tracks.len() as u32,
                    ..Default::default()
                })?;
                let end = p.tracks.is_empty();
                tracks.extend(p.tracks);
                if end || tracks.len() as u64 >= p.total {
                    break;
                }
            }
            lists.push((c.name, tracks));
        }
        let mut all: Vec<Track> = vec![];
        for t in lists.iter().flat_map(|l| &l.1) {
            if !all.iter().any(|a| a.id == t.id) {
                all.push(t.clone());
            }
        }
        let old: HashMap<String, ManifestEntry> =
            read_manifest(&content).into_iter().map(|e| (e.path.clone(), e)).collect();
        let mut dest: HashMap<i64, PathBuf> = HashMap::new();
        let mut manifest = vec![];
        let mut r = UsbReport::default();
        for (i, t) in all.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(LibError::Cancelled);
            }
            match self.copy_one(t, &content, &old, &mut r, cancel) {
                Ok((p, e)) => {
                    dest.insert(t.id, p);
                    manifest.push(e);
                }
                Err(LibError::Cancelled) => return Err(LibError::Cancelled),
                Err(e) => r.failed.push((t.display(), e.to_string())),
            }
            progress(i + 1, all.len());
        }
        let playlists = content.join("Playlists");
        for (name, tracks) in &lists {
            let rows: Vec<(Track, PathBuf)> = tracks
                .iter()
                .filter_map(|t| {
                    let p = dest.get(&t.id)?.strip_prefix(&content).ok()?;
                    Some((t.clone(), Path::new("..").join(p)))
                })
                .collect();
            m3u::write(&playlists.join(format!("{}.m3u8", sanitize_file_name(name))), &rows, None)?;
            r.playlists += 1;
        }
        let kept: Vec<Track> = all.into_iter().filter(|t| dest.contains_key(&t.id)).collect();
        let nodes: Vec<(String, Vec<i64>)> = lists
            .iter()
            .map(|(n, t)| (n.clone(), t.iter().filter(|t| dest.contains_key(&t.id)).map(|t| t.id).collect()))
            .collect();
        rekordbox::write(self, &content.join("rekordbox.xml"), &kept, &nodes, &|t| {
            dest.get(&t.id).cloned().unwrap_or_default()
        })?;
        let tmp = content.join("manifest.partiel");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&manifest)?)?;
        std::fs::rename(tmp, content.join(MANIFEST))?;
        Ok(r)
    }

    fn copy_one(
        &self,
        t: &Track,
        content: &Path,
        old: &HashMap<String, ManifestEntry>,
        r: &mut UsbReport,
        cancel: &AtomicBool,
    ) -> Result<(PathBuf, ManifestEntry)> {
        let src = Path::new(&t.path);
        let size = std::fs::metadata(src)?.len();
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let artist = sanitize_file_name(if t.artist.is_empty() { "Artiste inconnu" } else { &t.artist });
        let want = content.join("Musique").join(artist).join(format!("{}.{ext}", sanitize_file_name(&t.title)));
        ensure_inside(content, &want)?;
        let rel = |p: &Path| p.strip_prefix(content).unwrap_or(p).to_string_lossy().replace('\\', "/");
        // Déjà copié lors d'un export précédent et inchangé : on ne réécrit pas.
        if let Some(e) = old.get(&rel(&want))
            && e.size == size
            && want.metadata().is_ok_and(|m| m.len() == size)
            && hex(&hash_file(src, cancel)?) == e.sha256
        {
            r.reused += 1;
            return Ok((want, e.clone()));
        }
        if let Some(d) = want.parent() {
            std::fs::create_dir_all(d)?;
        }
        let to = unique_path(&want, |p| p.exists());
        let sha = copy_verified(src, &to)?;
        r.copied += 1;
        r.bytes += size;
        Ok((to.clone(), ManifestEntry { path: rel(&to), size, sha256: hex(&sha) }))
    }
}

fn read_manifest(content: &Path) -> Vec<ManifestEntry> {
    std::fs::read(content.join(MANIFEST)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Relit toute la clé et compare chaque fichier au manifeste. Renvoie les fichiers abîmés ou absents.
pub fn verify(usb: &Path, cancel: &AtomicBool) -> Result<Vec<String>> {
    let content = usb.join("OpenDeck");
    let m = read_manifest(&content);
    if m.is_empty() {
        return Err(LibError::NotFound("manifeste d'export sur cette clé".into()));
    }
    let mut bad = vec![];
    for e in m {
        // Le manifeste vient d'un support externe : son contenu n'est pas digne de confiance.
        let Ok(p) = safe_join(&content, &e.path) else {
            bad.push(e.path);
            continue;
        };
        match hash_file(&p, cancel) {
            Ok(h) if hex(&h) == e.sha256 => {}
            Err(LibError::Cancelled) => return Err(LibError::Cancelled),
            _ => bad.push(e.path),
        }
    }
    Ok(bad)
}
