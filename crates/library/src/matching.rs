//! Rapproche un titre vu ailleurs (service, fichier texte) d'un fichier de la bibliothèque.
//!
//! « One More Time (feat. Romanthony) - Remastered 2011 » et « One more time » sont le même morceau si
//! l'artiste concorde et si les durées sont voisines ; un remix n'est jamais pris pour l'original.

use std::collections::HashMap;

use unicode_normalization::UnicodeNormalization;

use crate::db::Library;
use crate::error::Result;

/// Écart de durée accepté entre deux éditions du même enregistrement, en secondes.
pub const MAX_GAP: f64 = 3.0;

/// Mentions qui ne changent pas l'enregistrement.
const NOISE: &[&str] = &[
    "official",
    "officiel",
    "officielle",
    "video",
    "audio",
    "clip",
    "music",
    "lyrics",
    "lyric",
    "paroles",
    "hd",
    "hq",
    "4k",
    "visualizer",
    "visualiser",
    "remaster",
    "remastered",
    "original",
    "mix",
    "version",
    "explicit",
    "free",
    "download",
    "dl",
    "out",
    "now",
    "premiere",
    "album",
    "single",
    "bonus",
    "track",
    "digital",
    "stereo",
    "mono",
];
/// Mentions de format : acceptées seulement si les durées le confirment.
const FORMAT: &[&str] = &["radio", "edit", "extended", "club", "short", "long", "clean", "dirty", "full", "length"];
const GUEST: &[&str] = &["feat", "ft", "featuring", "avec"];

/// Minuscules, sans accent ni ponctuation, espaces simples.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfkd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).flat_map(char::to_lowercase) {
        match c {
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            'ø' => out.push('o'),
            'ł' => out.push('l'),
            // « Don't » et « Dont » : l'apostrophe disparaît sans couper le mot.
            '\'' | '’' | '`' | '´' => {}
            c if c.is_alphanumeric() => out.push(c),
            _ if !out.ends_with(' ') && !out.is_empty() => out.push(' '),
            _ => {}
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Coupe le titre en morceaux : corps, parenthèses, crochets, suffixes « - Remastered 2011 ».
fn parts(title: &str) -> Vec<&str> {
    let mut v = vec![];
    for seg in title.split(['(', ')', '[', ']', '{', '}']) {
        v.extend(seg.split(" - "));
    }
    v
}

/// Deux clés : la stricte garde « radio edit » et « extended », la souple non.
fn title_keys(title: &str) -> (String, String) {
    let (mut strict, mut loose) = (vec![], vec![]);
    for (i, p) in parts(title).into_iter().enumerate() {
        let f = fold(p);
        let words: Vec<&str> = f.split(' ').filter(|w| !w.is_empty()).collect();
        // L'invité est cité tantôt dans le titre, tantôt dans l'artiste.
        let cut = words.iter().position(|w| GUEST.contains(w)).unwrap_or(words.len());
        let words = &words[..cut];
        let year = |w: &&str| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit());
        // Le corps du titre est toujours gardé : « Video » ou « 1999 » sont de vrais titres.
        if i > 0 && words.iter().all(|w| NOISE.contains(w) || year(w)) {
            continue;
        }
        strict.extend(words.iter().map(|w| w.to_string()));
        if i == 0 || !words.iter().all(|w| NOISE.contains(w) || FORMAT.contains(w) || year(w)) {
            loose.extend(words.iter().map(|w| w.to_string()));
        }
    }
    (strict.join(" "), loose.join(" "))
}

/// Noms cités dans un champ artiste.
fn artists(s: &str) -> Vec<String> {
    let mut t = format!(" {} ", s.to_lowercase());
    for sep in [
        " feat. ",
        " feat ",
        " ft. ",
        " ft ",
        " featuring ",
        " avec ",
        " vs. ",
        " vs ",
        " x ",
        " & ",
        " and ",
        " et ",
        " + ",
        ", ",
        ";",
        "/",
        "(",
        ")",
        "\u{1f}",
    ] {
        t = t.replace(sep, " \n ");
    }
    let mut v: Vec<String> = t
        .lines()
        .map(fold)
        .map(|a| a.strip_prefix("the ").map(String::from).unwrap_or(a))
        .filter(|a| !a.is_empty())
        .collect();
    v.dedup();
    v
}

/// Clé d'unicité d'un titre recherché : la même chanson n'est pas ajoutée deux fois à la liste d'achats.
pub fn wish_key(title: &str, artist: &str) -> String {
    let (strict, _) = title_keys(title);
    format!("{}|{strict}", artists(artist).first().map(String::as_str).unwrap_or_default())
}

struct Entry {
    id: i64,
    strict: String,
    artists: Vec<String>,
    secs: f64,
    quality: (bool, u32),
}

/// Bibliothèque indexée par titre normalisé.
#[derive(Default)]
pub struct Index {
    by_title: HashMap<String, Vec<Entry>>,
    /// État de la base au moment de l'indexation.
    pub stamp: u64,
}

impl Index {
    /// Meilleur fichier local pour ce titre, ou rien : une erreur chargerait le mauvais morceau en public.
    pub fn find(&self, title: &str, artist: &str, secs: Option<f64>) -> Option<i64> {
        let direct = self.best(title, artist, secs);
        // SoundCloud et YouTube : « Artiste - Titre » dans le titre, un pseudonyme dans l'artiste.
        direct.or_else(|| {
            let (a, t) = title.split_once(" - ").or_else(|| title.split_once(" – "))?;
            self.best(t, a, secs)
        })
    }

    fn best(&self, title: &str, artist: &str, secs: Option<f64>) -> Option<i64> {
        let (strict, loose) = title_keys(title);
        let who = artists(artist);
        let secs = secs.filter(|s| *s > 0.0);
        self.by_title
            .get(&loose)
            .filter(|_| !loose.is_empty())?
            .iter()
            .filter_map(|e| {
                let gap = secs.filter(|_| e.secs > 0.0).map(|s| (s - e.secs).abs());
                let same = who.iter().any(|a| e.artists.contains(a));
                // Artiste inconnu d'un côté, ou édition différente : seule une durée voisine peut trancher.
                let unsure = who.is_empty() || e.artists.is_empty() || e.strict != strict;
                let good = gap.map_or(!unsure, |g| g <= MAX_GAP) && (same || who.is_empty() || e.artists.is_empty());
                good.then_some((e, gap.unwrap_or(MAX_GAP)))
            })
            .min_by(|(a, x), (b, y)| {
                let rank = |e: &Entry| (e.strict != strict, std::cmp::Reverse(e.quality));
                rank(a).cmp(&rank(b)).then(x.total_cmp(y))
            })
            .map(|(e, _)| e.id)
    }
}

impl Library {
    /// Change à chaque écriture : évite de réindexer une bibliothèque qui n'a pas bougé.
    pub fn stamp(&self) -> u64 {
        self.db().total_changes()
    }

    pub fn match_index(&self) -> Result<Index> {
        let stamp = self.stamp();
        let db = self.db();
        let mut q = db.prepare("SELECT id,title,artist,remixer,duration,codec,bitrate FROM tracks WHERE missing=0")?;
        let mut rows = q.query([])?;
        let mut by_title: HashMap<String, Vec<Entry>> = HashMap::new();
        while let Some(r) = rows.next()? {
            let (title, artist, remixer): (String, String, String) = (r.get(1)?, r.get(2)?, r.get(3)?);
            let codec: String = r.get(5)?;
            let (strict, loose) = title_keys(&title);
            by_title.entry(loose).or_default().push(Entry {
                id: r.get(0)?,
                strict,
                artists: artists(&format!("{artist}\u{1f}{remixer}")),
                secs: r.get(4)?,
                quality: (matches!(codec.as_str(), "wav" | "flac" | "aiff"), r.get(6)?),
            });
        }
        Ok(Index { by_title, stamp })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(rows: &[(i64, &str, &str, f64)]) -> Index {
        let mut by_title: HashMap<String, Vec<Entry>> = HashMap::new();
        for (id, title, artist, secs) in rows {
            let (strict, loose) = title_keys(title);
            by_title.entry(loose).or_default().push(Entry {
                id: *id,
                strict,
                artists: artists(artist),
                secs: *secs,
                quality: (false, 320),
            });
        }
        Index { by_title, stamp: 0 }
    }

    #[test]
    fn folding() {
        assert_eq!(fold("  Été  à l’Œuvre — Don't!  "), "ete a loeuvre dont");
        assert_eq!(fold("Beyoncé"), fold("BEYONCE\u{301}"));
        assert_eq!(fold("東京"), "東京");
    }

    #[test]
    fn same_recording_is_found_under_its_other_names() {
        let i = index(&[
            (1, "One More Time", "Daft Punk", 320.0),
            (2, "Music Sounds Better With You", "Stardust", 404.0),
            (3, "Losing It", "FISHER", 248.0),
            (4, "Losing It (Radio Edit)", "Fisher", 185.0),
            (5, "Hey Hey (Riva Starr Paradise Garage Remix)", "Dennis Ferrer", 420.0),
            (6, "1999", "Prince", 379.0),
            (7, "Sé", "The Rolling Stones", 100.0),
        ]);
        let f = |t: &str, a: &str, s: f64| i.find(t, a, (s > 0.0).then_some(s));
        assert_eq!(f("One More Time (feat. Romanthony)", "Daft Punk, Romanthony", 321.2), Some(1));
        assert_eq!(f("One More Time - Remastered 2011", "DAFT PUNK", 318.0), Some(1));
        assert_eq!(f("One More Time [Official Video]", "Daft Punk", 0.0), Some(1), "durée inconnue");
        assert_eq!(f("Daft Punk - One More Time (HD)", "DaftPunkVEVO", 320.0), Some(1), "titre SoundCloud");
        assert_eq!(f("Losing It", "FISHER", 249.0), Some(3));
        assert_eq!(f("Losing It - Radio Edit", "FISHER", 185.0), Some(4));
        assert_eq!(f("Losing It - Extended Mix", "FISHER", 248.0), Some(3), "même durée");
        assert_eq!(f("1999 - 2019 Remaster", "Prince", 379.0), Some(6));
        assert_eq!(f("Se", "Rolling Stones", 101.0), Some(7));
    }

    #[test]
    fn doubt_means_no_match() {
        let i = index(&[
            (1, "One More Time", "Daft Punk", 320.0),
            (2, "Hey Hey", "Dennis Ferrer", 420.0),
            (3, "Hello", "", 200.0),
        ]);
        let f = |t: &str, a: &str, s: f64| i.find(t, a, (s > 0.0).then_some(s));
        assert_eq!(f("One More Time", "Daft Punk", 324.0), None, "trop long de quatre secondes");
        assert_eq!(f("One More Time", "Britney Spears", 320.0), None);
        assert_eq!(f("Hey Hey (Riva Starr Remix)", "Dennis Ferrer", 420.0), None, "un remix n'est pas l'original");
        assert_eq!(f("One More Time (Live)", "Daft Punk", 320.0), None);
        assert_eq!(f("One More Time - Radio Edit", "Daft Punk", 0.0), None, "édition différente, durée inconnue");
        assert_eq!(f("Hello", "Adele", 0.0), None, "artiste et durée inconnus");
        assert_eq!(f("Hello", "Adele", 201.0), Some(3), "artiste absent du fichier, durée voisine");
        assert_eq!(f("", "", 0.0), None);
        assert_eq!(f("(Official Video)", "Daft Punk", 320.0), None);
    }

    #[test]
    fn wishes_are_unique() {
        assert_eq!(wish_key("One More Time (feat. X)", "Daft Punk, X"), wish_key("One more time", "Daft Punk"));
        assert_ne!(wish_key("One More Time (Y Remix)", "Daft Punk"), wish_key("One more time", "Daft Punk"));
    }
}
