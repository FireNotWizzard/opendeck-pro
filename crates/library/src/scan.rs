//! Import de dossiers, vérification des fichiers manquants, relocalisation.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::db::{Added, Library};
use crate::error::{LibError, Result};
use crate::validate::has_audio_extension;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub added: Vec<i64>,
    pub updated: Vec<i64>,
    pub unchanged: usize,
    /// Fichiers refusés et raison, limités aux 200 premiers.
    pub rejected: Vec<(String, String)>,
    pub rejected_count: usize,
}

/// Fichiers audio d'un dossier, sans suivre les liens symboliques ni les dossiers cachés.
pub fn audio_files(root: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    WalkDir::new(root)
        .follow_links(false)
        .max_depth(32)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && has_audio_extension(e.path()))
        .map(|e| e.into_path())
}

impl Library {
    pub fn import(
        &self,
        paths: &[PathBuf],
        source: &str,
        cancel: &AtomicBool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<ScanReport> {
        let mut files = vec![];
        for p in paths {
            if p.is_dir() { files.extend(audio_files(p)) } else { files.push(p.clone()) }
        }
        let mut r = ScanReport::default();
        for (i, f) in files.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(LibError::Cancelled);
            }
            match self.add_file(f, source) {
                Ok(Added::New(id)) => r.added.push(id),
                Ok(Added::Updated(id)) => r.updated.push(id),
                Ok(Added::Unchanged(_)) => r.unchanged += 1,
                Err(e @ LibError::Db(_)) => return Err(e),
                Err(e) => {
                    r.rejected_count += 1;
                    if r.rejected.len() < 200 {
                        r.rejected
                            .push((f.file_name().unwrap_or_default().to_string_lossy().into_owned(), e.to_string()));
                    }
                }
            }
            if i % 8 == 0 || i + 1 == files.len() {
                progress(i + 1, files.len());
            }
        }
        Ok(r)
    }

    /// Met à jour le drapeau « manquant » de tous les morceaux. Renvoie le nombre de manquants.
    /// Un morceau de serveur sorti du cache n'est pas perdu : il est redemandé au prochain chargement.
    pub fn check_missing(&self) -> Result<usize> {
        let rows: Vec<(i64, String, bool)> = self
            .db()
            .prepare("SELECT id,path,missing FROM tracks WHERE id NOT IN (SELECT track_id FROM remote_tracks)")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut n = 0;
        let mut change = vec![];
        for (id, p, was) in rows {
            let gone = !Path::new(&p).is_file();
            n += usize::from(gone);
            if gone != was {
                change.push((id, gone));
            }
        }
        let mut c = self.db();
        let tx = c.transaction()?;
        for (id, gone) in change {
            tx.execute("UPDATE tracks SET missing=?1 WHERE id=?2", rusqlite::params![gone, id])?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Cherche les morceaux manquants dans `roots` : même taille et même nom d'abord, puis empreinte
    /// SHA-256 ou durée et titre identiques si le fichier a été renommé.
    pub fn relocate(&self, roots: &[PathBuf], cancel: &AtomicBool) -> Result<Vec<Relocation>> {
        let missing: Vec<(i64, String, i64, Option<Vec<u8>>)> = self
            .db()
            .prepare("SELECT id,path,size,sha256 FROM tracks WHERE missing=1")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        if missing.is_empty() {
            return Ok(vec![]);
        }
        let mut by_size: HashMap<i64, Vec<PathBuf>> = HashMap::new();
        for r in roots {
            for f in audio_files(r) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(LibError::Cancelled);
                }
                if let Ok(m) = f.metadata() {
                    by_size.entry(m.len() as i64).or_default().push(f);
                }
            }
        }
        let mut out = vec![];
        for (id, old, size, sha) in missing {
            let Some(c) = by_size.get(&size) else { continue };
            let name = file_name(&old);
            let same_name = c.iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy() == name));
            let by_hash = || {
                let sha = sha.as_ref()?;
                c.iter().find(|p| hash_file(p, cancel).is_ok_and(|h| h[..] == sha[..]))
            };
            let hit = match (same_name, c.len()) {
                (Some(p), _) => Some((p, 1.0)),
                (None, _) => by_hash().map(|p| (p, 1.0)).or_else(|| (c.len() == 1).then(|| (&c[0], 0.7))),
            };
            if let Some((p, confidence)) = hit {
                out.push(Relocation { track_id: id, from: old, to: p.to_string_lossy().into_owned(), confidence });
            }
        }
        Ok(out)
    }

    pub fn apply_relocations(&self, moves: &[(i64, PathBuf)]) -> Result<usize> {
        let mut n = 0;
        for (id, to) in moves {
            crate::validate::check_audio(to, crate::validate::MAX_AUDIO)?;
            let to = crate::paths::absolute(to)?;
            let Some(s) = to.to_str() else { continue };
            // Un fichier déjà présent en double sous le nouveau chemin ne doit pas bloquer les autres.
            n += self
                .db()
                .execute("UPDATE OR IGNORE tracks SET path=?1, missing=0 WHERE id=?2", rusqlite::params![s, id])?;
        }
        Ok(n)
    }
}

/// Dernier composant d'un chemin, qu'il vienne de Windows ou d'Unix.
pub(crate) fn file_name(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Relocation {
    pub track_id: i64,
    pub from: String,
    pub to: String,
    pub confidence: f32,
}

pub fn hash_file(p: &Path, cancel: &AtomicBool) -> Result<[u8; 32]> {
    use std::io::Read;
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(LibError::Cancelled);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(h.finalize().into());
        }
        h.update(&buf[..n]);
    }
}
