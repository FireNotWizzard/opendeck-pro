//! Playlists M3U/M3U8.

use std::path::{Path, PathBuf};

use crate::error::{LibError, Result, reject};
use crate::model::Track;
use crate::paths::from_file_url;

/// Lit une playlist ; les chemins relatifs partent du dossier du fichier.
pub fn read(p: &Path) -> Result<Vec<PathBuf>> {
    if std::fs::metadata(p)?.len() > 64 * 1024 * 1024 {
        return reject("playlist trop volumineuse");
    }
    let raw = std::fs::read(p)?;
    // UTF-8 (avec ou sans BOM), sinon Latin-1 comme les vieux .m3u.
    let text = match String::from_utf8(raw) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|b| *b as char).collect(),
    };
    let base = p.parent().unwrap_or(Path::new("."));
    Ok(text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains('\0'))
        .filter(|l| l.starts_with("file://") || !l.contains("://"))
        .map(|l| match from_file_url(l) {
            Some(p) => p,
            None => {
                let l = if cfg!(windows) { l.to_string() } else { l.replace('\\', "/") };
                base.join(l)
            }
        })
        .collect())
}

/// `relative` : chemins relatifs à ce dossier quand c'est possible (clé USB).
pub fn write(p: &Path, tracks: &[(Track, PathBuf)], relative: Option<&Path>) -> Result<()> {
    let mut s = String::from("#EXTM3U\n");
    for (t, path) in tracks {
        let one = |x: String| x.replace(['\n', '\r'], " ");
        s.push_str(&format!("#EXTINF:{},{}\n", t.duration.round() as i64, one(t.display())));
        let shown = relative.and_then(|r| path.strip_prefix(r).ok()).unwrap_or(path);
        s.push_str(&one(shown.to_string_lossy().replace('\\', "/")));
        s.push('\n');
    }
    std::fs::write(p, s).map_err(LibError::from)
}
