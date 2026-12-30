//! Serato : crates (`_Serato_/Subcrates/*.crate`) et repères des tags GEOB « Serato Markers2 ».

use std::path::{Path, PathBuf};

use base64::Engine as _;
use lofty::config::ParseOptions;
use lofty::file::AudioFile;
use lofty::id3::v2::{Frame, GeneralEncapsulatedObject, Id3v2Tag};

use super::{ForeignLibrary, ForeignList, ForeignTrack};
use crate::error::{LibError, Result, contained, reject};
use crate::model::{Cue, CueKind};
use crate::validate::clean_text;

/// Champs `étiquette (4 octets) + longueur (u32 BE) + données`.
fn fields(mut b: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut v = vec![];
    while let Some((head, rest)) = b.split_first_chunk::<8>() {
        let n = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some(data) = rest.get(..n) else { break };
        // Référence dans `b`, pas dans la copie locale de l'en-tête.
        v.push((&b[..4], data));
        b = &rest[n..];
    }
    v
}

fn utf16be(b: &[u8]) -> String {
    let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
    String::from_utf16_lossy(&u)
}

/// Lit un fichier `.crate`. Les chemins y sont relatifs à la racine du disque qui porte `_Serato_`.
pub fn read_crate(p: &Path, drive_root: &Path) -> Result<Vec<PathBuf>> {
    if std::fs::metadata(p)?.len() > 64 * 1024 * 1024 {
        return reject("crate trop volumineuse");
    }
    let b = std::fs::read(p)?;
    let f = fields(&b);
    if f.first().is_none_or(|x| x.0 != b"vrsn") {
        return Err(LibError::Format("ce n'est pas une crate Serato".into()));
    }
    Ok(f.iter()
        .filter(|x| x.0 == b"otrk")
        .flat_map(|x| fields(x.1))
        .filter(|x| x.0 == b"ptrk")
        .map(|x| utf16be(x.1))
        .filter(|s| !s.is_empty() && !s.contains('\0'))
        .map(|s| {
            let abs = s.starts_with('/') || s.as_bytes().get(1) == Some(&b':');
            if abs { PathBuf::from(s) } else { drive_root.join(s) }
        })
        .collect())
}

/// Racine du disque qui porte ce fichier : Serato y cherche son dossier et y rapporte ses chemins.
fn drive_root(p: &Path) -> PathBuf {
    let mut c = p.components();
    if cfg!(windows) {
        return c.by_ref().take(2).collect();
    }
    match p.strip_prefix("/Volumes").ok().and_then(|r| r.components().next()) {
        Some(v) => Path::new("/Volumes").join(v),
        None => "/".into(),
    }
}

/// Écrit une crate dans `<dir>/_Serato_/Subcrates` (ou dans `dir` si c'est déjà un dossier `_Serato_`).
pub fn write_crate(dir: &Path, name: &str, tracks: &[PathBuf]) -> Result<PathBuf> {
    let base = if dir.file_name().is_some_and(|n| n == "_Serato_") { dir.into() } else { dir.join("_Serato_") };
    let sub = base.join("Subcrates");
    std::fs::create_dir_all(&sub)?;
    let field = |tag: &[u8; 4], data: &[u8]| [&tag[..], &(data.len() as u32).to_be_bytes(), data].concat();
    let wide = |s: &str| s.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
    let mut out = field(b"vrsn", &wide("1.0/Serato ScratchLive Crate"));
    for t in tracks {
        let rel = t.strip_prefix(drive_root(t)).unwrap_or(t).to_string_lossy().replace('\\', "/");
        out.extend(field(b"otrk", &field(b"ptrk", &wide(rel.trim_start_matches('/')))));
    }
    // « %% » sépare les niveaux de crates dans les noms de fichiers de Serato.
    let p = sub.join(format!("{}.crate", crate::paths::sanitize_file_name(&name.replace("%%", "%"))));
    std::fs::write(&p, out)?;
    Ok(p)
}

/// Importe un dossier `_Serato_` complet, avec les repères des fichiers référencés.
pub fn read_library(serato: &Path) -> Result<ForeignLibrary> {
    let sub = serato.join("Subcrates");
    if !sub.is_dir() {
        return Err(LibError::NotFound("dossier _Serato_/Subcrates".into()));
    }
    // Sur le disque système les chemins partent de sa racine (`/` ou `C:\`) ; sur un disque externe, du dossier parent.
    let parent = serato.parent().unwrap_or(Path::new("/"));
    let drives = [parent.to_path_buf(), serato.ancestors().last().unwrap_or(parent).to_path_buf()];
    let mut lib = ForeignLibrary::default();
    let mut names: Vec<PathBuf> = std::fs::read_dir(sub)?.filter_map(|e| Some(e.ok()?.path())).collect();
    names.sort();
    for p in names.iter().filter(|p| p.extension().is_some_and(|e| e == "crate")) {
        let paths = drives
            .iter()
            .filter_map(|d| read_crate(p, d).ok())
            .max_by_key(|v| v.iter().filter(|x| x.is_file()).count())
            .unwrap_or_default();
        // Hiérarchie : `Parent%%Enfant.crate`
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Crate").to_string();
        let mut parts: Vec<String> = stem.split("%%").map(|s| clean_text(s, 120)).collect();
        let name = parts.pop().unwrap_or_default();
        for t in &paths {
            if !lib.tracks.iter().any(|x| x.path == *t) {
                let cues = read_cues(t).unwrap_or_default();
                lib.tracks.push(ForeignTrack { path: t.clone(), cues, ..Default::default() });
            }
        }
        lib.lists.push(ForeignList { folders: parts, name, paths });
    }
    Ok(lib)
}

fn id3(p: &Path) -> Option<Id3v2Tag> {
    let mut f = std::fs::File::open(p).ok()?;
    let o = ParseOptions::new().read_cover_art(false);
    match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp3" => lofty::mpeg::MpegFile::read_from(&mut f, o).ok()?.id3v2().cloned(),
        "aif" | "aiff" => lofty::iff::aiff::AiffFile::read_from(&mut f, o).ok()?.id3v2().cloned(),
        "wav" => lofty::iff::wav::WavFile::read_from(&mut f, o).ok()?.id3v2().cloned(),
        _ => None,
    }
}

pub fn read_cues(p: &Path) -> Option<Vec<Cue>> {
    contained(|| find_markers(p))?
}

fn find_markers(p: &Path) -> Option<Vec<Cue>> {
    let tag = id3(p)?;
    for f in &tag {
        if let Frame::Binary(b) = f
            && b.id().as_str() == "GEOB"
            && let Ok(g) = GeneralEncapsulatedObject::parse(&b.data, lofty::config::ParsingMode::BestAttempt, b.flags())
            && g.descriptor.as_deref() == Some("Serato Markers2")
        {
            return Some(parse_markers2(&g.data));
        }
    }
    None
}

/// Décode le contenu de « Serato Markers2 » : en-tête 01 01, puis base64 d'une suite d'entrées
/// `nom\0 + longueur u32 BE + données`.
pub fn parse_markers2(data: &[u8]) -> Vec<Cue> {
    let Some(body) = data.strip_prefix(&[1, 1]) else { return vec![] };
    let mut text: Vec<u8> = body.iter().copied().take_while(|b| *b != 0).filter(|b| !b.is_ascii_whitespace()).collect();
    // Serato omet le bourrage et laisse parfois un caractère orphelin.
    if text.len() % 4 == 1 {
        text.push(b'A');
    }
    let eng = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );
    let Ok(raw) = eng.decode(&text) else { return vec![] };
    let mut b = raw.strip_prefix(&[1, 1]).unwrap_or(&raw);
    let mut out = vec![];
    while let Some(z) = b.iter().position(|c| *c == 0).filter(|z| *z > 0) {
        let name = &b[..z];
        let Some((n, rest)) = b[z + 1..].split_first_chunk::<4>() else { break };
        let n = u32::from_be_bytes(*n) as usize;
        let Some(d) = rest.get(..n) else { break };
        let text = |from: usize| {
            d.get(from..).map(|t| {
                let e = t.iter().position(|c| *c == 0).unwrap_or(t.len());
                clean_text(&String::from_utf8_lossy(&t[..e]), 60)
            })
        };
        let u32be = |i: usize| d.get(i..i + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as f64 / 1_000.0);
        match name {
            // 00, indice, position (ms), 00, R, V, B, 00 00, nom
            b"CUE" => {
                if let (Some(i), Some(sec), Some(c)) = (d.get(1), u32be(2), d.get(7..10)) {
                    out.push(Cue {
                        kind: CueKind::Hot,
                        idx: *i,
                        sec,
                        loop_sec: 0.0,
                        name: text(12).unwrap_or_default(),
                        color: format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
                    });
                }
            }
            // 00, indice, début, fin, ffffffff, 00, R, V, B, 00, verrou, nom
            b"LOOP" => {
                if let (Some(i), Some(a), Some(z)) = (d.get(1), u32be(2), u32be(6))
                    && z > a
                {
                    out.push(Cue {
                        kind: CueKind::Loop,
                        idx: *i,
                        sec: a,
                        loop_sec: z - a,
                        name: text(20).unwrap_or_default(),
                        color: String::new(),
                    });
                }
            }
            _ => {}
        }
        b = &rest[n..];
    }
    out.retain(|c| c.idx < 8);
    out
}
