//! Téléchargement vérifié : HTTPS, taille bornée, reprise, SHA-256 obligatoire, écriture atomique.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::catalog::RemoteFile;
use crate::{Result, StemError};

fn err(e: impl std::fmt::Display) -> StemError {
    StemError::Download(e.to_string())
}

pub fn sha256_hex(p: &Path) -> std::io::Result<String> {
    let mut h = Sha256::new();
    std::io::copy(&mut File::open(p)?, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Adresse à utiliser : dépôt d'origine, ou `<miroir>/<nom du fichier>`.
pub fn resolve(f: &RemoteFile, mirror: Option<&str>) -> Result<String> {
    let url = match mirror.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) => format!("{}/{}", m.trim_end_matches('/'), f.name),
        None => f.url.to_string(),
    };
    let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|p| url.strip_prefix(p).is_some_and(|r| r.starts_with([':', '/'])));
    if !url.starts_with("https://") && !local {
        return Err(err("seules les adresses HTTPS sont acceptées"));
    }
    Ok(url)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .user_agent("OpenDeckPro")
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

/// Télécharge `f` dans `dir` et renvoie son chemin. Un fichier déjà valide n'est pas repris.
pub fn fetch(
    f: &RemoteFile,
    dir: &Path,
    mirror: Option<&str>,
    cancel: &AtomicBool,
    progress: &dyn Fn(u64, u64),
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let dest = dir.join(f.name);
    if dest.is_file() {
        if sha256_hex(&dest)? == f.sha256 {
            return Ok(dest);
        }
        std::fs::remove_file(&dest)?;
    }
    let url = resolve(f, mirror)?;
    let part = dir.join(format!("{}.part", f.name));
    let mut have = std::fs::metadata(&part).map_or(0, |m| m.len());
    let mut req = agent().get(&url);
    if have > 0 {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let mut res = match req.call() {
        Ok(r) => r,
        // La partie déjà reçue ne correspond plus à rien : on repart de zéro.
        Err(ureq::Error::StatusCode(416)) => {
            have = 0;
            agent().get(&url).call().map_err(err)?
        }
        Err(e) => return Err(err(e)),
    };
    if res.status() != 206 {
        have = 0;
    }
    let total = res.body().content_length().map_or(f.size, |n| n + have);
    // Les tailles du catalogue sont indicatives ; une réponse démesurée est refusée.
    let limit = f.size + f.size / 4 + (1 << 20);
    if total > limit {
        return Err(err("fichier bien plus gros qu'annoncé"));
    }
    let mut out = OpenOptions::new().create(true).write(true).append(have > 0).truncate(have == 0).open(&part)?;
    let mut body = res.body_mut().with_config().limit(limit).reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = have;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(StemError::Cancelled);
        }
        let n = body.read(&mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    out.sync_all()?;
    drop(out);
    if sha256_hex(&part)? != f.sha256 {
        std::fs::remove_file(&part)?;
        return Err(StemError::BadHash);
    }
    std::fs::rename(&part, &dest)?;
    Ok(dest)
}
