//! Contrôle des fichiers entrants : l'extension et les octets d'en-tête doivent concorder.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::{Result, reject};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioKind {
    Mp3,
    Wav,
    Flac,
    Aiff,
    Mp4,
    Ogg,
    AacAdts,
}

pub const EXTENSIONS: [&str; 14] =
    ["mp3", "wav", "wave", "flac", "aif", "aiff", "aifc", "m4a", "m4b", "mp4", "aac", "ogg", "oga", "opus"];

/// Taille maximale d'un morceau (un mix de 10 h en WAV 24 bits tient dedans).
pub const MAX_AUDIO: u64 = 12 * 1024 * 1024 * 1024;

pub fn has_audio_extension(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Reconnaît un conteneur audio à ses premiers octets.
pub fn sniff(b: &[u8]) -> Option<AudioKind> {
    if b.len() < 12 {
        return None;
    }
    match () {
        _ if b.starts_with(b"ID3") => Some(AudioKind::Mp3),
        _ if (b.starts_with(b"RIFF") || b.starts_with(b"RF64")) && &b[8..12] == b"WAVE" => Some(AudioKind::Wav),
        _ if b.starts_with(b"fLaC") => Some(AudioKind::Flac),
        _ if b.starts_with(b"FORM") && (&b[8..12] == b"AIFF" || &b[8..12] == b"AIFC") => Some(AudioKind::Aiff),
        _ if &b[4..8] == b"ftyp" => Some(AudioKind::Mp4),
        _ if b.starts_with(b"OggS") => Some(AudioKind::Ogg),
        // ADTS : synchro de 12 bits, couche à 0.
        _ if b[0] == 0xFF && b[1] & 0xF6 == 0xF0 => Some(AudioKind::AacAdts),
        // MPEG audio : synchro de 11 bits, version, couche et débit valides.
        _ if b[0] == 0xFF
            && b[1] & 0xE0 == 0xE0
            && b[1] & 0x18 != 0x08
            && b[1] & 0x06 != 0
            && b[2] & 0xF0 != 0xF0
            && b[2] & 0x0C != 0x0C =>
        {
            Some(AudioKind::Mp3)
        }
        _ => None,
    }
}

fn expected(ext: &str) -> &'static [AudioKind] {
    match ext {
        "mp3" => &[AudioKind::Mp3],
        "wav" | "wave" => &[AudioKind::Wav],
        "flac" => &[AudioKind::Flac, AudioKind::Mp3],
        "aif" | "aiff" | "aifc" => &[AudioKind::Aiff],
        "m4a" | "m4b" | "mp4" => &[AudioKind::Mp4],
        // Un AAC brut peut porter un en-tête ID3.
        "aac" => &[AudioKind::AacAdts, AudioKind::Mp3, AudioKind::Mp4],
        "ogg" | "oga" | "opus" => &[AudioKind::Ogg],
        _ => &[],
    }
}

/// Vérifie qu'un fichier est bien un fichier audio ordinaire, lisible et de taille raisonnable.
pub fn check_audio(p: &Path, max: u64) -> Result<AudioKind> {
    let meta = std::fs::metadata(p)?;
    if !meta.is_file() {
        return reject("ce n'est pas un fichier");
    }
    if meta.len() < 64 {
        return reject("fichier vide ou tronqué");
    }
    if meta.len() > max {
        return reject("fichier trop volumineux");
    }
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let allowed = expected(&ext);
    if allowed.is_empty() {
        return reject(format!("extension « {} » non prise en charge", clean_text(&ext, 12)));
    }
    let mut head = [0u8; 4_096];
    let mut f = File::open(p)?;
    let n = read_up_to(&mut f, &mut head)?;
    // Certains MP3 commencent par des zéros de bourrage.
    let skip = head[..n].iter().position(|b| *b != 0).unwrap_or(0);
    // Essayé après coup : un MP4 commence légitimement par des zéros (taille de sa première boîte).
    match sniff(&head[..n]).or_else(|| sniff(&head[skip..n])) {
        Some(k) if allowed.contains(&k) => Ok(k),
        Some(_) => reject("le contenu ne correspond pas à l'extension"),
        None => reject("ce fichier n'est pas un fichier audio reconnu"),
    }
}

pub(crate) fn read_up_to(f: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Type d'une pochette, uniquement pour les formats matriciels sûrs (jamais de SVG).
pub fn image_mime(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if b.len() > 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Nettoie un texte issu de tags : pas de caractère de contrôle ni d'inversion bidirectionnelle
/// (qui permettrait d'afficher un faux nom), longueur bornée.
pub fn clean_text(s: &str, max: usize) -> String {
    let t: String = s
        .chars()
        .map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c })
        .filter(|c| {
            !c.is_control()
                && !matches!(*c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{200B}')
        })
        .take(max)
        .collect();
    t.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_and_content_must_agree() {
        let d = tempfile::tempdir().unwrap();
        let w = |n: &str, b: &[u8]| {
            let p = d.path().join(n);
            let mut v = b.to_vec();
            v.resize(200, 1);
            std::fs::write(&p, v).unwrap();
            p
        };
        assert!(check_audio(&w("a.mp3", b"ID3\x04"), MAX_AUDIO).is_ok());
        assert!(check_audio(&w("b.mp3", &[0xFF, 0xFB, 0x90, 0x64]), MAX_AUDIO).is_ok());
        assert!(check_audio(&w("a.flac", b"fLaC"), MAX_AUDIO).is_ok());
        for (n, b) in [
            ("x.mp3", &b"MZ\x90\x00"[..]),
            ("x.wav", b"#!/bin/sh"),
            ("x.flac", b"<html><script>"),
            ("x.exe", b"ID3"),
            ("x", b"ID3"),
            ("x.wav", b"ID3"),
        ] {
            assert!(check_audio(&w(n, b), MAX_AUDIO).is_err(), "{n}");
        }
        assert!(check_audio(&w("a.mp3", b"ID3\x04"), 100).is_err());
        assert!(check_audio(d.path(), MAX_AUDIO).is_err());
        assert_eq!(image_mime(b"<svg onload=alert(1)>"), None);
    }

    #[test]
    fn text_is_cleaned() {
        assert_eq!(clean_text(" a\u{202E}3pm.exe\0\u{7}\nb ", 100), "a3pm.exe b");
        assert_eq!(clean_text(&"x".repeat(900), 300).len(), 300);
        assert_eq!(
            clean_text("<script>alert(1)</script>", 300),
            "<script>alert(1)</script>",
            "échappé à l'affichage, pas ici"
        );
    }
}
