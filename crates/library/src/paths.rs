//! Validation des chemins : tout ce qui vient d'un tag, d'un import ou du réseau passe par ici.

use std::path::{Component, Path, PathBuf};

pub use opendeck_engine::recorder::sanitize_file_name;

use crate::error::{Result, reject};

/// Forme unique d'un chemin en base : absolue, séparateurs du système, sans préfixe `\\?\` sous Windows.
/// Sans elle, le même fichier venu d'un import et d'un glisser-déposer donnerait deux morceaux.
pub fn absolute(p: &Path) -> std::io::Result<PathBuf> {
    Ok(dunce::simplified(&std::path::absolute(p)?).to_path_buf())
}

/// Assemble `root` et un chemin relatif non fiable. Refuse chemins absolus, `..`, et liens
/// symboliques qui feraient sortir de `root`.
pub fn safe_join(root: &Path, rel: &str) -> Result<PathBuf> {
    if rel.is_empty() || rel.contains('\0') {
        return reject("chemin vide ou invalide");
    }
    let rel = rel.replace('\\', "/");
    if rel.starts_with('/') || rel.as_bytes().get(1) == Some(&b':') {
        return reject("chemin absolu refusé");
    }
    let mut out = root.to_path_buf();
    for c in Path::new(&rel).components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return reject("le chemin sort du dossier autorisé"),
        }
    }
    ensure_inside(root, &out)?;
    Ok(out)
}

/// Vérifie, liens symboliques résolus, que `path` (existant ou non) reste sous `root`.
pub fn ensure_inside(root: &Path, path: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let mut probe = path.to_path_buf();
    // Remonte jusqu'au premier ancêtre existant : c'est lui qui peut cacher un lien.
    while !probe.exists() && probe.symlink_metadata().is_err() {
        if !probe.pop() {
            return reject("chemin invalide");
        }
    }
    match probe.canonicalize() {
        Ok(p) if p.starts_with(&root) => Ok(()),
        _ => reject("le chemin sort du dossier autorisé"),
    }
}

/// Premier nom libre : `titre.mp3`, `titre (2).mp3`…
pub fn unique_path(p: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    if !taken(p) {
        return p.to_path_buf();
    }
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("fichier").to_string();
    let ext = p.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    (2..10_000)
        .map(|i| p.with_file_name(format!("{stem} ({i}){ext}")))
        .find(|q| !taken(q))
        .unwrap_or_else(|| p.with_file_name(format!("{stem} (x){ext}")))
}

/// Décode `%20` et consorts ; les séquences invalides sont conservées telles quelles.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten();
        match hex.and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn percent_encode_path(p: &str) -> String {
    let mut out = String::with_capacity(p.len() + 16);
    for b in p.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Convertit une URL `file://localhost/C:/…` ou `file:///home/…` en chemin local.
pub fn from_file_url(u: &str) -> Option<PathBuf> {
    let r = u.strip_prefix("file://")?;
    let r = r.strip_prefix("localhost").unwrap_or(r);
    let d = percent_decode(r);
    if d.contains('\0') {
        return None;
    }
    let win = d.as_bytes().get(2) == Some(&b':') && d.starts_with('/');
    Some(PathBuf::from(if win { &d[1..] } else { &d }))
}

pub fn to_file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let s = if s.starts_with('/') { s } else { format!("/{s}") };
    format!("file://localhost{}", percent_encode_path(&s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_and_symlinks_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(d.path().join("secret")).unwrap();
        for bad in ["../x", "a/../../x", "/etc/passwd", "C:\\x", "..\\..\\x", "a\0b", "", "a/../../secret/f"] {
            assert!(safe_join(&root, bad).is_err(), "{bad:?}");
        }
        assert_eq!(safe_join(&root, "a/b.mp3").unwrap(), root.join("a/b.mp3"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.path().join("secret"), root.join("lien")).unwrap();
            assert!(safe_join(&root, "lien/f.mp3").is_err());
            std::os::unix::fs::symlink(d.path().join("absent"), root.join("mort")).unwrap();
            assert!(safe_join(&root, "mort/f.mp3").is_err());
        }
    }

    #[test]
    fn file_urls_round_trip() {
        for p in ["/home/dj/Musique/Été & Co #1 100%.mp3", "/a b/c.flac"] {
            assert_eq!(from_file_url(&to_file_url(Path::new(p))), Some(PathBuf::from(p)));
        }
        assert_eq!(from_file_url("file://localhost/C:/Music/a%20b.mp3"), Some(PathBuf::from("C:/Music/a b.mp3")));
        assert_eq!(from_file_url("http://x/y"), None);
        assert_eq!(percent_decode("100%zz%4"), "100%zz%4");
    }
}
