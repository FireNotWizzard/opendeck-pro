use opendeck_analyzer::Key;
use rusqlite::Row;
use serde::{Deserialize, Serialize};

use crate::smart::Rule;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<i32>,
    pub comment: String,
    pub label: String,
    pub remixer: String,
    pub duration: f64,
    pub sample_rate: u32,
    pub bitrate: u32,
    pub codec: String,
    pub size: i64,
    pub source: String,
    pub added_at: i64,
    pub rating: u8,
    pub color: String,
    pub bpm: Option<f64>,
    pub bpm_locked: bool,
    pub key: Option<u8>,
    /// Notation Camelot, pratique pour l'affichage.
    pub camelot: Option<String>,
    pub energy: Option<u8>,
    pub danceability: Option<u8>,
    pub vocal: Option<u8>,
    pub mood: Option<u8>,
    pub lufs: Option<f32>,
    pub auto_gain: f32,
    pub play_count: u32,
    pub last_played: Option<i64>,
    pub missing: bool,
    pub analyzed: bool,
    pub cue_sec: f64,
    pub tags: Vec<String>,
}

pub(crate) const TRACK_COLS: &str = "t.id,t.path,t.title,t.artist,t.album,t.genre,t.year,t.comment,t.label,t.remixer,\
t.duration,t.sample_rate,t.bitrate,t.codec,t.size,t.source,t.added_at,t.rating,t.color,t.bpm,t.bpm_locked,t.key,\
t.energy,t.danceability,t.vocal,t.mood,t.lufs,t.auto_gain,t.play_count,t.last_played,t.missing,t.analyzed,t.cue_sec,\
(SELECT group_concat(g.name, char(31)) FROM track_tags tt JOIN tags g ON g.id=tt.tag_id WHERE tt.track_id=t.id)";

impl Track {
    pub(crate) fn from_row(r: &Row) -> rusqlite::Result<Self> {
        let key: Option<u8> = r.get(21)?;
        Ok(Self {
            id: r.get(0)?,
            path: r.get(1)?,
            title: r.get(2)?,
            artist: r.get(3)?,
            album: r.get(4)?,
            genre: r.get(5)?,
            year: r.get(6)?,
            comment: r.get(7)?,
            label: r.get(8)?,
            remixer: r.get(9)?,
            duration: r.get(10)?,
            sample_rate: r.get(11)?,
            bitrate: r.get(12)?,
            codec: r.get(13)?,
            size: r.get(14)?,
            source: r.get(15)?,
            added_at: r.get(16)?,
            rating: r.get(17)?,
            color: r.get(18)?,
            bpm: r.get(19)?,
            bpm_locked: r.get(20)?,
            key,
            camelot: key.map(|k| Key(k).camelot()),
            energy: r.get(22)?,
            danceability: r.get(23)?,
            vocal: r.get(24)?,
            mood: r.get(25)?,
            lufs: r.get(26)?,
            auto_gain: r.get(27)?,
            play_count: r.get(28)?,
            last_played: r.get(29)?,
            missing: r.get(30)?,
            analyzed: r.get(31)?,
            cue_sec: r.get(32)?,
            tags: r
                .get::<_, Option<String>>(33)?
                .map(|s| s.split('\u{1f}').map(str::to_string).collect())
                .unwrap_or_default(),
        })
    }

    pub fn display(&self) -> String {
        if self.artist.is_empty() { self.title.clone() } else { format!("{} - {}", self.artist, self.title) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    #[default]
    Artist,
    Title,
    Album,
    Genre,
    Bpm,
    Key,
    Energy,
    Year,
    Rating,
    Duration,
    AddedAt,
    PlayCount,
    LastPlayed,
    Danceability,
    Vocal,
    Mood,
    /// Ordre manuel d'une crate.
    Position,
}

impl SortKey {
    pub(crate) fn sql(self) -> &'static str {
        match self {
            Self::Artist => "t.artist COLLATE NOCASE",
            Self::Title => "t.title COLLATE NOCASE",
            Self::Album => "t.album COLLATE NOCASE",
            Self::Genre => "t.genre COLLATE NOCASE",
            Self::Bpm => "t.bpm",
            Self::Key => "t.camelot",
            Self::Energy => "t.energy",
            Self::Year => "t.year",
            Self::Rating => "t.rating",
            Self::Duration => "t.duration",
            Self::AddedAt => "t.added_at",
            Self::PlayCount => "t.play_count",
            Self::LastPlayed => "t.last_played",
            Self::Danceability => "t.danceability",
            Self::Vocal => "t.vocal",
            Self::Mood => "t.mood",
            Self::Position => "ct.position",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    pub text: String,
    pub crate_id: Option<i64>,
    /// Inclut les sous-crates.
    pub recursive: bool,
    pub rule: Option<Rule>,
    pub sort: SortKey,
    pub desc: bool,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub total: u64,
    pub total_secs: f64,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Crate {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub position: i64,
    pub color: String,
    pub rules: Option<Rule>,
    pub count: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CueKind {
    Hot,
    Loop,
    Memory,
}

impl CueKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Hot => "hot",
            Self::Loop => "loop",
            Self::Memory => "memory",
        }
    }
    pub(crate) fn parse(s: &str) -> Self {
        match s {
            "loop" => Self::Loop,
            "memory" => Self::Memory,
            _ => Self::Hot,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub kind: CueKind,
    pub idx: u8,
    pub sec: f64,
    #[serde(default)]
    pub loop_sec: f64,
    #[serde(default)]
    pub name: String,
    /// `#rrggbb`
    #[serde(default)]
    pub color: String,
}

/// N'accepte que `#rrggbb` : la valeur finit dans un style CSS.
pub fn clean_color(c: &str) -> String {
    let ok = c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit());
    if ok { c.to_ascii_lowercase() } else { String::new() }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Play {
    pub track_id: Option<i64>,
    pub title: String,
    pub artist: String,
    pub deck: u8,
    pub played_at: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: i64,
    pub name: String,
    pub started_at: i64,
    pub plays: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub tracks: u64,
    pub analyzed: u64,
    pub missing: u64,
    pub crates: u64,
    pub hours: f64,
    pub bytes: u64,
}
