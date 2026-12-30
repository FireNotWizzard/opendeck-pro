//! Lecture et écriture des métadonnées (ID3, Vorbis, MP4, RIFF/AIFF) via lofty.

use std::path::Path;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagExt, TagItem};
use serde::{Deserialize, Serialize};

use crate::error::{LibError, Result, contained};
use crate::validate::{clean_text, image_mime};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<i32>,
    pub comment: String,
    pub label: String,
    pub remixer: String,
    pub track_no: Option<u32>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub duration: f64,
    pub sample_rate: u32,
    pub channels: u8,
    pub bitrate: u32,
}

const MAX_COVER: usize = 12 * 1024 * 1024;

fn bad(e: impl std::fmt::Display) -> LibError {
    LibError::Format(e.to_string())
}

fn probe(p: &Path) -> Result<lofty::file::TaggedFile> {
    let o = ParseOptions::new().read_cover_art(false);
    contained(|| Probe::open(p).map_err(bad)?.options(o).guess_file_type().map_err(bad)?.read().map_err(bad))
        .unwrap_or_else(|| Err(bad("fichier corrompu")))
}

fn year_of(s: &str) -> Option<i32> {
    let d: String = s.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).take(4).collect();
    d.parse().ok().filter(|y| (1000..=2100).contains(y))
}

pub fn read(p: &Path) -> Result<Tags> {
    let f = probe(p)?;
    let pr = f.properties();
    let mut t = Tags {
        duration: pr.duration().as_secs_f64(),
        sample_rate: pr.sample_rate().unwrap_or(0),
        channels: pr.channels().unwrap_or(0),
        bitrate: pr.audio_bitrate().or_else(|| pr.overall_bitrate()).unwrap_or(0),
        ..Tags::default()
    };
    let tags: Vec<&Tag> = f.primary_tag().into_iter().chain(f.tags()).collect();
    let get =
        |k: ItemKey| tags.iter().filter_map(|t| t.get_string(k)).map(|s| clean_text(s, 300)).find(|s| !s.is_empty());
    t.title = get(ItemKey::TrackTitle).unwrap_or_default();
    t.artist = get(ItemKey::TrackArtist).or_else(|| get(ItemKey::AlbumArtist)).unwrap_or_default();
    t.album = get(ItemKey::AlbumTitle).unwrap_or_default();
    t.genre = get(ItemKey::Genre).unwrap_or_default();
    t.comment = get(ItemKey::Comment).unwrap_or_default();
    t.label = get(ItemKey::Label).or_else(|| get(ItemKey::Publisher)).unwrap_or_default();
    t.remixer = get(ItemKey::Remixer).unwrap_or_default();
    t.year = [ItemKey::RecordingDate, ItemKey::Year, ItemKey::ReleaseDate, ItemKey::OriginalReleaseDate]
        .into_iter()
        .find_map(|k| get(k).and_then(|s| year_of(&s)));
    t.track_no = get(ItemKey::TrackNumber).and_then(|s| s.split('/').next()?.trim().parse().ok());
    t.bpm = [ItemKey::Bpm, ItemKey::IntegerBpm]
        .into_iter()
        .find_map(|k| get(k)?.replace(',', ".").parse::<f64>().ok())
        .filter(|b| (20.0..=400.0).contains(b));
    t.key = get(ItemKey::InitialKey);
    Ok(t)
}

/// Paroles écrites dans le fichier, brutes : souvent du LRC horodaté.
pub fn lyrics(p: &Path) -> Option<String> {
    let f = probe(p).ok()?;
    let found = f.primary_tag().into_iter().chain(f.tags()).find_map(|t| {
        [ItemKey::Lyrics, ItemKey::UnsyncLyrics].into_iter().find_map(|k| t.get_string(k)).map(str::to_string)
    })?;
    Some(found).filter(|s| !s.trim().is_empty() && s.len() <= 512 << 10)
}

/// Titre et artiste déduits du nom de fichier `Artiste - Titre.ext` quand les tags sont vides.
pub fn from_file_name(p: &Path) -> (String, String) {
    let s = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let s = clean_text(&s.replace('_', " "), 300);
    // Retire un numéro de piste en tête : « 03 - », « 03. ».
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &s[n..];
    let s = if (1..=3).contains(&n) && (rest.starts_with(". ") || rest.starts_with(" - ")) {
        rest.trim_start_matches(['.', ' ', '-']).to_string()
    } else {
        s
    };
    match s.split_once(" - ") {
        Some((a, t)) if !a.trim().is_empty() && !t.trim().is_empty() => (a.trim().into(), t.trim().into()),
        _ => (String::new(), s),
    }
}

/// Champs modifiables depuis l'interface ; `None` = inchangé.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TagEdit {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub comment: Option<String>,
    pub label: Option<String>,
    pub remixer: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
}

pub fn write(p: &Path, e: &TagEdit) -> Result<()> {
    let all = || Probe::open(p).map_err(bad)?.guess_file_type().map_err(bad)?.read().map_err(bad);
    let mut f = contained(all).unwrap_or_else(|| Err(bad("fichier corrompu")))?;
    if f.primary_tag().is_none() {
        f.insert_tag(Tag::new(f.primary_tag_type()));
    }
    let Some(t) = f.primary_tag_mut() else {
        return Err(LibError::Format("ce format ne porte pas de tags".into()));
    };
    let mut set = |k: ItemKey, v: &Option<String>| {
        if let Some(v) = v {
            let v = clean_text(v, 300);
            t.remove_key(k);
            if !v.is_empty() {
                t.insert(TagItem::new(k, ItemValue::Text(v)));
            }
        }
    };
    set(ItemKey::TrackTitle, &e.title);
    set(ItemKey::TrackArtist, &e.artist);
    set(ItemKey::AlbumTitle, &e.album);
    set(ItemKey::Genre, &e.genre);
    set(ItemKey::Comment, &e.comment);
    set(ItemKey::Label, &e.label);
    set(ItemKey::Remixer, &e.remixer);
    set(ItemKey::RecordingDate, &e.year.map(|y| y.to_string()));
    set(ItemKey::InitialKey, &e.key);
    let int_bpm = e.bpm.map(|b| format!("{}", b.round() as i64));
    set(ItemKey::IntegerBpm, &int_bpm);
    set(ItemKey::Bpm, &e.bpm.map(|b| format!("{b:.2}")));
    t.save_to_path(p, WriteOptions::default()).map_err(bad)
}

/// Pochette intégrée : premier visuel de couverture dont les octets sont vraiment une image.
pub fn cover(p: &Path) -> Option<(&'static str, Vec<u8>)> {
    let f = contained(|| Probe::open(p).ok()?.guess_file_type().ok()?.read().ok())??;
    let pics: Vec<_> = f.tags().iter().flat_map(|t| t.pictures()).collect();
    let pick = pics.iter().find(|x| x.pic_type() == PictureType::CoverFront).or(pics.first())?;
    let d = pick.data();
    (d.len() <= MAX_COVER).then_some(())?;
    Some((image_mime(d)?, d.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use opendeck_engine::synth::{groove, write_wav};

    #[test]
    fn write_then_read_with_hostile_values() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("01 - Daft_Funk - Un Titre.wav");
        write_wav(&p, 44_100, &groove(120.0, 1.0, 44_100, 0.0, None)).unwrap();
        assert_eq!(from_file_name(&p), ("Daft Funk".into(), "Un Titre".into()));
        assert_eq!(read(&p).unwrap().title, "");
        let xss = "<img src=x onerror=alert(1)>\u{202E}";
        let e = TagEdit {
            title: Some(xss.into()),
            artist: Some("Été'; DROP TABLE tracks;--".into()),
            genre: Some("House".into()),
            year: Some(1998),
            bpm: Some(124.5),
            ..Default::default()
        };
        write(&p, &e).unwrap();
        let t = read(&p).unwrap();
        assert_eq!(t.title, "<img src=x onerror=alert(1)>");
        assert_eq!(t.artist, "Été'; DROP TABLE tracks;--");
        assert_eq!((t.year, t.genre.as_str()), (Some(1998), "House"));
        assert!((t.bpm.unwrap() - 124.5).abs() < 0.6);
        assert!((t.duration - 1.0).abs() < 0.05 && t.sample_rate == 44_100);
        write(&p, &TagEdit { genre: Some(String::new()), ..Default::default() }).unwrap();
        assert_eq!(read(&p).unwrap().genre, "");
        assert!(cover(&p).is_none());
        std::fs::write(d.path().join("x.mp3"), b"ID3\xff\xff\xff\xff\xff\xff\xff").unwrap();
        let _ = read(&d.path().join("x.mp3"));
    }

    #[test]
    fn dates_and_names() {
        assert_eq!(year_of("2003-05-01"), Some(2003));
        assert_eq!(year_of("n/a"), None);
        assert_eq!(from_file_name(Path::new("99 Luftballons.mp3")).1, "99 Luftballons");
        assert_eq!(from_file_name(Path::new("1999.mp3")).1, "1999");
    }
}
