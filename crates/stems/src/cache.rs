//! Cache disque des stems (FLAC), purgé du moins récemment utilisé au plus récent.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::time::SystemTime;

use opendeck_engine::Frame;
use opendeck_engine::buffer::{CHUNK, TrackBuffer};
use opendeck_engine::decode::{DecodeError, decode_with};
use opendeck_engine::encode::{AudioFormat, create};
use opendeck_engine::stemset::{STEM_NAMES, StemSet};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Quality, Result, StemError};

/// Un stem isolé peut dépasser 0 dBFS, ce qu'un FLAC ne sait pas écrire : il est rangé 6 dB plus bas.
const STORED: f32 = 0.5;

pub struct Cache {
    dir: PathBuf,
}

/// Ce qui a produit une entrée, relu pour l'affichage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub model: String,
    pub backend: String,
    pub parts: u8,
    pub frames: usize,
    pub rate: u32,
}

/// Stems relus depuis le disque ; chaque piste se remplit en arrière-plan.
pub struct Cached {
    pub set: Arc<StemSet>,
    pub meta: Meta,
    loads: Vec<Receiver<std::result::Result<u64, DecodeError>>>,
}

impl Cached {
    /// Attend que toutes les pistes soient en mémoire.
    pub fn wait(&self) -> Result<()> {
        for l in &self.loads {
            l.recv().map_err(|e| StemError::Model(e.to_string()))?.map_err(|e| StemError::Model(e.to_string()))?;
        }
        Ok(())
    }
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

    /// Clé stable : contenu audio, modèle, qualité et version de l'algorithme.
    pub fn key(file_hash: &[u8], model: &str, quality: Quality) -> String {
        let mut h = Sha256::new();
        h.update(b"opendeck-stems-2\0");
        h.update(file_hash);
        h.update(model.as_bytes());
        h.update(b"\0");
        h.update(quality.id().as_bytes());
        h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
    }

    fn entry(&self, key: &str) -> Option<PathBuf> {
        (key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())).then(|| self.dir.join(key))
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entry(key).is_some_and(|d| d.join("ok").is_file())
    }

    /// Relit une entrée à la fréquence du moteur. Une entrée abîmée est supprimée.
    pub fn load(&self, key: &str, rate: u32, cancel: &Arc<AtomicBool>) -> Option<Cached> {
        let d = self.entry(key).filter(|d| d.join("ok").is_file())?;
        let open = || -> Result<Cached> {
            let bad = |e: String| StemError::Model(e);
            let text = std::fs::read_to_string(d.join("ok"))?;
            let meta: Meta = serde_json::from_str(&text).map_err(|e| bad(e.to_string()))?;
            if meta.rate == 0 || meta.frames == 0 || meta.frames > meta.rate as usize * 36_000 {
                return Err(bad("durée invalide".into()));
            }
            let frames = (meta.frames as f64 * rate as f64 / meta.rate as f64).ceil() as usize + rate as usize;
            let set = Arc::new(StemSet::partial(rate, frames, meta.parts));
            let mut loads = vec![];
            for (i, name) in STEM_NAMES.iter().enumerate() {
                if meta.parts >> i & 1 == 1 {
                    let path = d.join(format!("{name}.flac"));
                    // L'ouverture est vérifiée tout de suite, le décodage se poursuit en tâche de fond.
                    opendeck_engine::decode::Decoder::open(&path).map_err(|e| bad(e.to_string()))?;
                    loads.push(fill(path, rate, set.stems[i].clone(), cancel.clone())?);
                } else {
                    (0..set.stems[i].num_chunks()).for_each(|c| {
                        set.stems[i].publish(c, &[]);
                    });
                    set.stems[i].finish(frames);
                }
            }
            // La date de `ok` sert d'horodatage d'usage pour la purge.
            let _ = std::fs::write(d.join("ok"), text);
            Ok(Cached { set, meta, loads })
        };
        match open() {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!(error = %e, "cache de stems illisible, entrée supprimée");
                let _ = std::fs::remove_dir_all(&d);
                None
            }
        }
    }

    pub fn store(&self, key: &str, set: &StemSet, meta: &Meta) -> Result<()> {
        let dest = self.entry(key).ok_or_else(|| StemError::Model("clé de cache invalide".into()))?;
        let tmp = self.dir.join(format!("{key}.tmp"));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        let enc = |e: opendeck_engine::encode::EncodeError| StemError::Io(std::io::Error::other(e.to_string()));
        for (_, (b, n)) in set.stems.iter().zip(STEM_NAMES).enumerate().filter(|(i, _)| meta.parts >> i & 1 == 1) {
            let mut e = create(&tmp.join(format!("{n}.flac")), AudioFormat::Flac, b.sample_rate()).map_err(enc)?;
            for at in (0..b.len()).step_by(CHUNK) {
                let mut f = b.copy_range(at, CHUNK.min(b.len() - at));
                f.iter_mut().for_each(|f| *f = f.map(|x| x * STORED));
                e.write(&f).map_err(enc)?;
            }
            e.finish().map_err(enc)?;
        }
        std::fs::write(tmp.join("ok"), serde_json::to_vec(meta).map_err(|e| StemError::Model(e.to_string()))?)?;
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

/// Décode une piste vers un tampon compact (16 bits), quatre fois moins lourd que cinq morceaux entiers.
fn fill(
    path: PathBuf,
    rate: u32,
    to: Arc<TrackBuffer>,
    cancel: Arc<AtomicBool>,
) -> Result<Receiver<std::result::Result<u64, DecodeError>>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("odp-stem-load".into()).spawn(move || {
        let mut acc: Vec<Frame> = Vec::with_capacity(CHUNK * 2);
        let mut index = 0;
        let r = decode_with(&path, rate, &cancel, |f| {
            acc.extend(f.iter().map(|f| f.map(|x| x / STORED)));
            while acc.len() >= CHUNK {
                to.publish(index, &acc[..CHUNK]);
                acc.drain(..CHUNK);
                index += 1;
            }
            Ok(())
        });
        if !acc.is_empty() {
            to.publish(index, &acc);
        }
        to.finish(index * CHUNK + acc.len());
        let _ = tx.send(r);
    })?;
    Ok(rx)
}
