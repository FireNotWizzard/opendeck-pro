//! Santé de la bibliothèque : ce qui manque, et des corrections d'étiquettes proposées puis annulables.
//!
//! Rien n'est corrigé d'office : l'utilisateur voit chaque avant/après et choisit. Les fichiers ne
//! sont pas touchés, seule la bibliothèque l'est.

use std::collections::{HashMap, HashSet};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::{Library, now};
use crate::error::{LibError, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FixField {
    Title,
    Artist,
    Album,
    Genre,
}

impl FixField {
    /// Noms de colonnes : uniquement ces littéraux arrivent dans le SQL.
    fn column(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::Genre => "genre",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        [Self::Title, Self::Artist, Self::Album, Self::Genre].into_iter().find(|f| f.column() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// Accents illisibles : « CafÃ© » pour « Café ».
    Encoding,
    /// Espaces en double, tirets bas à la place des espaces.
    Spacing,
    /// « (Official Video) », adresse de site, « - Topic ».
    Junk,
    /// L'artiste était dans le titre.
    ArtistInTitle,
    /// Numéro de piste en tête du titre.
    TrackNumber,
    /// Le même genre écrit de plusieurs façons.
    GenreSpelling,
    /// Tout en majuscules.
    Capitals,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagFix {
    pub track: i64,
    pub field: FixField,
    pub from: String,
    pub to: String,
    pub reason: Reason,
    /// Correction sans ambiguïté, cochée d'avance dans l'interface.
    pub sure: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub tracks: u64,
    pub missing: u64,
    pub unanalyzed: u64,
    pub no_artist: u64,
    pub no_genre: u64,
    pub no_year: u64,
    pub no_key: u64,
    pub low_quality: u64,
    pub fixes: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagBatch {
    pub id: i64,
    pub created_at: i64,
    pub count: u32,
    pub undone: bool,
}

/// En dessous, un fichier compressé s'entend sur une grosse sonorisation.
const LOW_BITRATE: u32 = 192;

const JUNK: [&str; 26] = [
    "official video",
    "official music video",
    "official audio",
    "official lyric video",
    "official visualizer",
    "official hd video",
    "official",
    "music video",
    "lyric video",
    "lyrics",
    "lyrics video",
    "with lyrics",
    "audio",
    "audio only",
    "visualizer",
    "video",
    "video clip",
    "clip officiel",
    "clip video officiel",
    "audio officiel",
    "hd",
    "hq",
    "4k",
    "free download",
    "free dl",
    "full song",
];

/// « CafÃ© » : du texte UTF-8 relu à tort en Windows-1252. On refait le chemin inverse.
fn unmojibake(s: &str) -> Option<String> {
    if !s.contains(['Ã', 'Â', 'â']) {
        return None;
    }
    let bytes: Option<Vec<u8>> = s
        .chars()
        .map(|c| match c {
            '€' => Some(0x80),
            '‚' => Some(0x82),
            '„' => Some(0x84),
            '…' => Some(0x85),
            '‰' => Some(0x89),
            'Š' => Some(0x8A),
            'Œ' => Some(0x8C),
            'Ž' => Some(0x8E),
            '‘' => Some(0x91),
            '’' => Some(0x92),
            '“' => Some(0x93),
            '”' => Some(0x94),
            '•' => Some(0x95),
            '–' => Some(0x96),
            '—' => Some(0x97),
            '˜' => Some(0x98),
            '™' => Some(0x99),
            'š' => Some(0x9A),
            'œ' => Some(0x9C),
            'ž' => Some(0x9E),
            'Ÿ' => Some(0x9F),
            c => u8::try_from(u32::from(c)).ok(),
        })
        .collect();
    // Un vrai « Ã » portugais ne forme presque jamais une suite UTF-8 valable : il est laissé tel quel.
    String::from_utf8(bytes?).ok().filter(|t| t != s && !t.contains('\u{FFFD}'))
}

fn tidy(s: &str) -> String {
    let s = if s.contains('_') && !s.contains(' ') { s.replace('_', " ") } else { s.to_string() };
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_site(w: &str) -> bool {
    let w = w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    w.starts_with("www.") || w.starts_with("http://") || w.starts_with("https://")
}

/// Retire les mentions de plateforme entre parenthèses et les adresses de sites.
fn unjunk(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(['(', '[']) {
        let close = if rest.as_bytes()[i] == b'(' { ')' } else { ']' };
        let Some(n) = rest[i..].find(close) else { break };
        let inner = rest[i + 1..i + n].trim().to_lowercase();
        out.push_str(&rest[..i]);
        if !(JUNK.contains(&inner.as_str()) || is_site(&inner)) {
            out.push_str(&rest[i..=i + n]);
        }
        rest = &rest[i + n + 1..];
    }
    out.push_str(rest);
    let kept: Vec<&str> = out.split_whitespace().filter(|w| !is_site(w)).collect();
    kept.join(" ").trim_end_matches([' ', '-', '|']).to_string()
}

/// « 03 - Titre », « 03. Titre ». Sans zéro en tête on ne touche à rien : « 99 Luftballons ».
fn unnumber(s: &str) -> Option<&str> {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    let r = &s[n..];
    let ok = (2..=3).contains(&n) && s.starts_with('0');
    let r = [" - ", ". ", "- ", " "].iter().find_map(|x| r.strip_prefix(x)).filter(|_| ok)?.trim();
    (!r.is_empty()).then_some(r)
}

fn shouting(s: &str) -> bool {
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    letters >= 8 && s.split_whitespace().count() >= 2 && !s.chars().any(char::is_lowercase)
}

fn capitalize(s: &str) -> String {
    let mut start = true;
    s.chars()
        .flat_map(|c| {
            let v: Vec<char> = if start { c.to_uppercase().collect() } else { c.to_lowercase().collect() };
            start = !(c.is_alphanumeric() || c == '\'' || c == '’');
            v
        })
        .collect()
}

/// Forme comparable d'un genre : « Hip-Hop », « hip hop » et « HipHop » n'en font qu'un.
fn genre_key(s: &str) -> String {
    s.to_lowercase().replace('&', "and").chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Correction d'un texte isolé, la plus utile d'abord.
fn text_fix(f: FixField, s: &str) -> Option<(String, Reason, bool)> {
    let (mut cur, mut why, mut sure) = (s.to_string(), None, true);
    if let Some(t) = unmojibake(&cur) {
        (cur, why) = (t, Some(Reason::Encoding));
    }
    let t = tidy(&cur);
    if t != cur {
        cur = t;
        why = why.or(Some(Reason::Spacing));
    }
    if matches!(f, FixField::Title | FixField::Album) {
        let t = unjunk(&cur);
        if !t.is_empty() && t != cur {
            cur = t;
            why = why.or(Some(Reason::Junk));
        }
    }
    if f == FixField::Artist
        && let Some(t) = cur.strip_suffix(" - Topic").map(str::to_string)
    {
        (cur, why) = (t, why.or(Some(Reason::Junk)));
    }
    if f == FixField::Title
        && let Some(t) = unnumber(&cur).map(str::to_string)
    {
        (cur, why) = (t, why.or(Some(Reason::TrackNumber)));
    }
    if matches!(f, FixField::Title | FixField::Artist) && shouting(&cur) {
        cur = capitalize(&cur);
        // Une majuscule peut être voulue : c'est à l'utilisateur de voir.
        sure = why.is_some() && sure;
        why = why.or(Some(Reason::Capitals));
    }
    why.filter(|_| !cur.is_empty() && cur != s).map(|w| (cur, w, sure))
}

struct Row {
    id: i64,
    title: String,
    artist: String,
    album: String,
    genre: String,
}

impl Library {
    pub fn health(&self) -> Result<Health> {
        let mut h = self.db().query_row(
            "SELECT COUNT(*), COALESCE(SUM(missing),0), COALESCE(SUM(analyzed=0 AND missing=0),0),
               COALESCE(SUM(artist=''),0), COALESCE(SUM(genre=''),0), COALESCE(SUM(year IS NULL),0),
               COALESCE(SUM(key IS NULL AND analyzed=1),0),
               COALESCE(SUM(bitrate>0 AND bitrate<?1 AND codec NOT IN ('wav','flac','aiff')),0) FROM tracks",
            [LOW_BITRATE],
            |r| {
                let n = |i: usize| r.get::<_, i64>(i).map(|v| v as u64);
                Ok(Health {
                    tracks: n(0)?,
                    missing: n(1)?,
                    unanalyzed: n(2)?,
                    no_artist: n(3)?,
                    no_genre: n(4)?,
                    no_year: n(5)?,
                    no_key: n(6)?,
                    low_quality: n(7)?,
                    fixes: 0,
                })
            },
        )?;
        h.fixes = self.tag_fixes()?.len() as u64;
        Ok(h)
    }

    /// Corrections proposées pour toute la bibliothèque.
    pub fn tag_fixes(&self) -> Result<Vec<TagFix>> {
        let rows: Vec<Row> = self
            .db()
            .prepare_cached("SELECT id,title,artist,album,genre FROM tracks ORDER BY artist COLLATE NOCASE, title")?
            .query_map([], |r| {
                Ok(Row { id: r.get(0)?, title: r.get(1)?, artist: r.get(2)?, album: r.get(3)?, genre: r.get(4)? })
            })?
            .collect::<rusqlite::Result<_>>()?;
        // L'écriture la plus fréquente d'un genre l'emporte ; à égalité, celle qui a des majuscules.
        let mut spellings: HashMap<String, HashMap<&str, usize>> = HashMap::new();
        for r in rows.iter().filter(|r| !r.genre.is_empty()) {
            *spellings.entry(genre_key(&r.genre)).or_default().entry(&r.genre).or_default() += 1;
        }
        let preferred: HashMap<&String, &str> = spellings
            .iter()
            .filter(|(k, v)| !k.is_empty() && v.len() > 1)
            .filter_map(|(k, v)| {
                let caps = |s: &str| s.chars().filter(|c| c.is_uppercase()).count();
                v.iter().max_by_key(|(s, n)| (**n, caps(s), std::cmp::Reverse(**s))).map(|(s, _)| (k, *s))
            })
            .collect();
        let mut out = vec![];
        for r in &rows {
            let mut add = |field, from: &str, to: String, reason, sure| {
                out.push(TagFix { track: r.id, field, from: from.into(), to, reason, sure });
            };
            let title = text_fix(FixField::Title, &r.title);
            let clean = title.as_ref().map_or(r.title.as_str(), |t| t.0.as_str());
            let split = clean.split_once(" - ").map(|(a, t)| (a.trim(), t.trim()));
            match split.filter(|(a, t)| !a.is_empty() && !t.is_empty()) {
                Some((a, t)) if r.artist.trim().is_empty() => {
                    add(FixField::Artist, &r.artist, a.into(), Reason::ArtistInTitle, true);
                    add(FixField::Title, &r.title, t.into(), Reason::ArtistInTitle, true);
                }
                Some((a, t)) if a.eq_ignore_ascii_case(r.artist.trim()) => {
                    add(FixField::Title, &r.title, t.into(), Reason::ArtistInTitle, true);
                }
                _ => {
                    if let Some((to, why, sure)) = title {
                        add(FixField::Title, &r.title, to, why, sure);
                    }
                }
            }
            for (f, v) in [(FixField::Artist, &r.artist), (FixField::Album, &r.album)] {
                if let Some((to, why, sure)) = text_fix(f, v) {
                    add(f, v, to, why, sure);
                }
            }
            if let Some(g) = preferred.get(&genre_key(&r.genre)).filter(|g| **g != r.genre) {
                add(FixField::Genre, &r.genre, (*g).into(), Reason::GenreSpelling, true);
            }
        }
        Ok(out)
    }

    /// Applique les corrections choisies. Elles sont recalculées ici : seul le choix vient de l'interface.
    pub fn apply_tag_fixes(&self, chosen: &[(i64, FixField)]) -> Result<TagBatch> {
        let want: HashSet<(i64, FixField)> = chosen.iter().copied().collect();
        let fixes: Vec<TagFix> = self.tag_fixes()?.into_iter().filter(|f| want.contains(&(f.track, f.field))).collect();
        let mut c = self.db();
        let tx = c.transaction()?;
        let at = now();
        tx.execute("INSERT INTO tag_batches(created_at) VALUES (?1)", [at])?;
        let id = tx.last_insert_rowid();
        for (i, f) in fixes.iter().enumerate() {
            let col = f.field.column();
            tx.execute(&format!("UPDATE tracks SET {col}=?1 WHERE id=?2"), params![f.to, f.track])?;
            tx.execute(
                "INSERT INTO tag_edits(batch_id,seq,track_id,field,before,after) VALUES (?1,?2,?3,?4,?5,?6)",
                params![id, i as i64, f.track, col, f.from, f.to],
            )?;
        }
        tx.commit()?;
        Ok(TagBatch { id, created_at: at, count: fixes.len() as u32, undone: false })
    }

    pub fn tag_batches(&self) -> Result<Vec<TagBatch>> {
        Ok(self
            .db()
            .prepare_cached(
                "SELECT b.id,b.created_at,(SELECT COUNT(*) FROM tag_edits e WHERE e.batch_id=b.id),b.undone
                 FROM tag_batches b ORDER BY b.id DESC LIMIT 20",
            )?
            .query_map([], |r| {
                Ok(TagBatch { id: r.get(0)?, created_at: r.get(1)?, count: r.get(2)?, undone: r.get(3)? })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Remet les anciens textes, sauf là où l'utilisateur a corrigé lui-même depuis.
    pub fn undo_tag_fixes(&self, batch: i64) -> Result<usize> {
        let mut c = self.db();
        let tx = c.transaction()?;
        let undone: Option<bool> =
            tx.query_row("SELECT undone FROM tag_batches WHERE id=?1", [batch], |r| r.get(0)).optional()?;
        match undone {
            None => return Err(LibError::NotFound(format!("lot {batch}"))),
            Some(true) => return Ok(0),
            Some(false) => {}
        }
        let edits: Vec<(i64, String, String, String)> = tx
            .prepare("SELECT track_id,field,before,after FROM tag_edits WHERE batch_id=?1 ORDER BY seq DESC")?
            .query_map([batch], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut n = 0;
        for (id, field, before, after) in edits {
            let Some(col) = FixField::parse(&field).map(FixField::column) else { continue };
            n += tx
                .execute(&format!("UPDATE tracks SET {col}=?1 WHERE id=?2 AND {col}=?3"), params![before, id, after])?;
        }
        tx.execute("UPDATE tag_batches SET undone=1 WHERE id=?1", [batch])?;
        tx.commit()?;
        Ok(n)
    }

    /// Albums de la bibliothèque, avec un morceau représentatif pour la pochette.
    pub fn albums(&self) -> Result<Vec<Album>> {
        Ok(self
            .db()
            .prepare_cached(
                "SELECT album, CASE WHEN COUNT(DISTINCT artist COLLATE NOCASE)=1 THEN MAX(artist) ELSE '' END,
                   MAX(year), COUNT(*), MIN(id), SUM(duration), MAX(added_at)
                 FROM tracks WHERE album<>'' AND missing=0 GROUP BY album COLLATE NOCASE
                 ORDER BY album COLLATE NOCASE LIMIT 5000",
            )?
            .query_map([], |r| {
                Ok(Album {
                    album: r.get(0)?,
                    artist: r.get(1)?,
                    year: r.get(2)?,
                    tracks: r.get(3)?,
                    cover: r.get(4)?,
                    secs: r.get(5)?,
                    added_at: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub album: String,
    /// Vide pour une compilation.
    pub artist: String,
    pub year: Option<i32>,
    pub tracks: u32,
    /// Morceau dont la pochette représente l'album.
    pub cover: i64,
    pub secs: f64,
    pub added_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_repaired_without_damage() {
        let t = |s: &str| text_fix(FixField::Title, s).map(|x| (x.0, x.1));
        assert_eq!(t("CafÃ© del Mar"), Some(("Café del Mar".into(), Reason::Encoding)));
        assert_eq!(t("Donâ€™t Stop"), Some(("Don’t Stop".into(), Reason::Encoding)));
        assert_eq!(t("One  More   Time"), Some(("One More Time".into(), Reason::Spacing)));
        assert_eq!(t("un_titre_long"), Some(("un titre long".into(), Reason::Spacing)));
        assert_eq!(t("Voyage (Official Video) [HD]"), Some(("Voyage".into(), Reason::Junk)));
        assert_eq!(t("Voyage www.site.com"), Some(("Voyage".into(), Reason::Junk)));
        assert_eq!(t("03 - Départ"), Some(("Départ".into(), Reason::TrackNumber)));
        assert_eq!(t("NUIT DE FOLIE"), Some(("Nuit De Folie".into(), Reason::Capitals)));
        for ok in
            ["99 Luftballons", "Voyage (Extended Mix)", "São Paulo", "MGMT", "Ação", "1999", "Hey (Hey)", "(", "[x"]
        {
            assert_eq!(t(ok), None, "{ok}");
        }
        // Rien de ce qui entre ne fait paniquer.
        for s in ["", " ", "((((", ")(", "Ã", "0", "00 ", "é(é)é", "[HD]"] {
            let _ = t(s);
        }
        assert_eq!(t("[HD]"), None);
        assert_eq!(genre_key("Drum & Bass"), genre_key("drum and bass"));
    }
}
