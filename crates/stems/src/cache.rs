//! Cache disque des stems (FLAC), purgé du moins récemment utilisé au plus récent.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use opendeck_engine::buffer::{CHUNK, TrackBuffer};
use opendeck_engine::decode::{StreamingLoad, stream_load};
use opendeck_engine::encode::{AudioFormat, create};
use opendeck_engine::stemset::{STEM_NAMES, StemSet};
use sha2::{Digest, Sha256};

use crate::{Result, StemError};

pub struct Cache {
    dir: PathBuf,
}

/// Stems relus depuis le disque ; chaque piste se remplit en arrière-plan.
pub struct Cached {
    pub set: Arc<StemSet>,
    pub loads: Vec<StreamingLoad>,
}

impl Cache {
    pub fn new(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        // Restes d'une écriture interrompue.
        for e in std::fs::read_dir(dir)?.flatten() {
            if e.file_name().to_string_lossy().ends_with(".tmp") {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
        Ok(Self { dir: dir.to_path_buf() })
    }

    /// Clé stable : contenu audio, modèle et version de l'algorithme.
    pub fn key(file_hash: &[u8], model: &str) -> String {
        let mut h = Sha256::new();
        h.update(b"opendeck-stems-1\0");
        h.update(file_hash);
        h.update(model.as_bytes());
        h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
    }

    fn entry(&self, key: &str) -> Option<PathBuf> {
        (key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())).then(|| self.dir.join(key))
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entry(key).is_some_and(|d| d.join("ok").is_file())
    }

    /// Relit une entrée à la fréquence du moteur. Une entrée abîmée est supprimée.
    pub fn load(&self, key: &str, rate: u32) -> Option<Cached> {
        let d = self.entry(key).filter(|d| d.join("ok").is_file())?;
        let mut loads = vec![];
        for n in STEM_NAMES {
            match stream_load(&d.join(format!("{n}.flac")), rate) {
                Ok(l) => loads.push(l),
                Err(e) => {
                    tracing::warn!(error = %e, "cache de stems illisible, entrée supprimée");
                    let _ = std::fs::remove_dir_all(&d);
                    return None;
                }
            }
        }
        // La date de `ok` sert d'horodatage d'usage pour la purge.
        let _ = std::fs::write(d.join("ok"), b"1");
        let stems: [Arc<TrackBuffer>; 5] =
            loads.iter().map(|l| l.buffer.clone()).collect::<Vec<_>>().try_into().ok()?;
        Some(Cached { set: Arc::new(StemSet { stems }), loads })
    }

    pub fn store(&self, key: &str, set: &StemSet) -> Result<()> {
        let dest = self.entry(key).ok_or_else(|| StemError::Model("clé de cache invalide".into()))?;
        let tmp = self.dir.join(format!("{key}.tmp"));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        let enc = |e: opendeck_engine::encode::EncodeError| StemError::Io(std::io::Error::other(e.to_string()));
        for (b, n) in set.stems.iter().zip(STEM_NAMES) {
            let mut e = create(&tmp.join(format!("{n}.flac")), AudioFormat::Flac, b.sample_rate()).map_err(enc)?;
            for at in (0..b.len()).step_by(CHUNK) {
                e.write(&b.copy_range(at, CHUNK.min(b.len() - at))).map_err(enc)?;
            }
            e.finish().map_err(enc)?;
        }
        std::fs::write(tmp.join("ok"), b"1")?;
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::rename(&tmp, &dest)?;
        Ok(())
    }

    fn entries(&self) -> Vec<(PathBuf, u64, SystemTime)> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return vec![] };
        rd.flatten()
            .filter(|e| self.entry(&e.file_name().to_string_lossy()).is_some())
            .map(|e| {
                let p = e.path();
                let size = std::fs::read_dir(&p)
                    .map(|r| r.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum())
                    .unwrap_or(0);
                let used = std::fs::metadata(p.join("ok")).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                (p, size, used)
            })
            .collect()
    }

    pub fn size(&self) -> u64 {
        self.entries().iter().map(|e| e.1).sum()
    }

    /// Supprime les entrées les plus anciennes jusqu'à passer sous `max` octets.
    pub fn purge(&self, max: u64) -> usize {
        let mut e = self.entries();
        e.sort_by_key(|x| x.2);
        let mut total: u64 = e.iter().map(|x| x.1).sum();
        let mut removed = 0;
        for (p, size, _) in e {
            if total <= max {
                break;
            }
            if std::fs::remove_dir_all(&p).is_ok() {
                total -= size;
                removed += 1;
            }
        }
        removed
    }
}
