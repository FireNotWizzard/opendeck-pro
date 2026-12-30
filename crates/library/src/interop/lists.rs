//! Listes de titres sans fichiers : exports CSV (Exportify, TuneMyMusic, Soundiiz…), données personnelles
//! remises par Spotify (JSON), M3U8 et simples textes « Artiste - Titre ».

use std::path::Path;

use serde_json::Value;

use crate::error::{LibError, Result, reject};
use crate::matching::fold;
use crate::validate::clean_text;

/// Titre vu dans une liste ou chez un service.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Option<f64>,
    pub link: String,
}

const MAX_FILE: u64 = 64 << 20;
const MAX_ROWS: usize = 50_000;

/// Une ou plusieurs listes nommées.
pub fn read(p: &Path) -> Result<Vec<(String, Vec<Listed>)>> {
    if std::fs::metadata(p)?.len() > MAX_FILE {
        return reject("liste trop volumineuse");
    }
    let raw = std::fs::read(p)?;
    let text = match String::from_utf8(raw) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|b| *b as char).collect(),
    };
    let text = text.trim_start_matches('\u{feff}');
    let name = clean_text(&p.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default(), 120);
    let mut out = match p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase().as_str() {
        "csv" | "tsv" => csv(text, &name)?,
        "json" => json(text, &name)?,
        "m3u" | "m3u8" => vec![(name, m3u(text))],
        "txt" => vec![(name, text.lines().filter_map(line).collect())],
        _ => return Err(LibError::Format("liste attendue : CSV, JSON, M3U8 ou TXT".into())),
    };
    let mut left = MAX_ROWS;
    for (_, l) in &mut out {
        l.truncate(left);
        left -= l.len();
    }
    out.retain(|l| !l.1.is_empty());
    if out.is_empty() { Err(LibError::Format("aucun titre reconnu dans ce fichier".into())) } else { Ok(out) }
}

fn item(title: &str, artist: &str) -> Option<Listed> {
    let title = clean_text(title, 300);
    (!title.is_empty()).then(|| Listed { title, artist: clean_text(artist, 300), ..Default::default() })
}

/// « 03. [12:40] Artiste - Titre », numéro et minutage facultatifs.
fn line(l: &str) -> Option<Listed> {
    let mut l = l.trim();
    let n = l.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=4).contains(&n)
        && let Some(r) = l[n..].strip_prefix(['.', ')', '\t']).or_else(|| l[n..].strip_prefix(" - "))
    {
        l = r.trim();
    }
    if let Some(r) = l.strip_prefix('[')
        && let Some((at, r)) = r.split_once(']')
        && at.bytes().all(|b| b.is_ascii_digit() || b == b':')
    {
        l = r.trim();
    }
    let (a, t) = l.split_once(" - ").or_else(|| l.split_once(" – ")).or_else(|| l.split_once('\t'))?;
    item(t, a)
}

fn m3u(text: &str) -> Vec<Listed> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("#EXTINF:"))
        .filter_map(|l| {
            let (secs, name) = l.split_once(',')?;
            let mut x = line(name).or_else(|| item(name, ""))?;
            // Certains logiciels ajoutent des attributs après la durée.
            x.duration = secs.split(' ').next()?.parse::<f64>().ok().filter(|s| *s > 0.0);
            Some(x)
        })
        .collect()
}

/// Lignes d'un CSV : guillemets doublés et retours à la ligne entre guillemets compris.
fn rows(text: &str, sep: char) -> Vec<Vec<String>> {
    let (mut out, mut row, mut cell, mut quoted) = (vec![], vec![], String::new(), false);
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                it.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                out.push(std::mem::take(&mut row));
                if out.len() > MAX_ROWS {
                    return out;
                }
            }
            '\r' if !quoted => {}
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        out.push(row);
    }
    out
}

/// « 3:45 », « 1:02:03 » ou des secondes.
fn seconds(s: &str) -> Option<f64> {
    s.trim().split(':').try_fold(0.0, |t, p| p.trim().parse::<f64>().ok().map(|x| t * 60.0 + x)).filter(|x| *x > 0.0)
}

fn csv(text: &str, name: &str) -> Result<Vec<(String, Vec<Listed>)>> {
    let head = text.lines().next().unwrap_or_default();
    let sep = [',', ';', '\t'].into_iter().max_by_key(|c| head.matches(*c).count()).unwrap_or(',');
    let mut rows = rows(text, sep).into_iter();
    let cols: Vec<String> = rows.next().unwrap_or_default().iter().map(|c| fold(c)).collect();
    // Noms de colonnes d'Exportify, TuneMyMusic, Soundiiz, FreeYourMusic, et les nôtres.
    let col = |names: &[&str]| names.iter().find_map(|n| cols.iter().position(|c| c == n));
    let Some(title) = col(&["track name", "title", "titre", "track", "morceau", "song", "song name", "name", "nom"])
    else {
        return Err(LibError::Format("colonne du titre introuvable dans ce CSV".into()));
    };
    let artist = col(&["artist name s", "artist name", "artist names", "artist", "artists", "artiste", "artistes"]);
    let album = col(&["album name", "album"]);
    let ms = col(&["track duration ms", "duration ms"]);
    let secs = col(&["duration", "duree", "length", "time"]);
    let link = col(&["lien", "link", "url", "track url", "track uri", "spotify uri"]);
    let list = col(&["playlist name", "playlist"]);
    let mut out: Vec<(String, Vec<Listed>)> = vec![];
    for r in rows {
        // L'apostrophe de tête protège les tableurs d'une formule : elle ne fait pas partie du titre.
        let get = |i: Option<usize>| {
            let s = i.and_then(|i| r.get(i)).map(String::as_str).unwrap_or_default().trim();
            s.strip_prefix('\'').filter(|x| x.starts_with(['=', '+', '-', '@'])).unwrap_or(s).to_string()
        };
        let Some(mut x) = item(&get(Some(title)), &get(artist)) else { continue };
        x.album = clean_text(&get(album), 300);
        x.duration = get(ms).parse::<f64>().ok().map(|m| m / 1_000.0).or_else(|| seconds(&get(secs)));
        x.link = page(&get(link));
        let to = clean_text(&get(list), 120);
        let to = if to.is_empty() { name.to_string() } else { to };
        match out.iter_mut().find(|l| l.0 == to) {
            Some(l) => l.1.push(x),
            None => out.push((to, vec![x])),
        }
    }
    Ok(out)
}

/// `spotify:track:ID` devient l'adresse de la page ; tout ce qui n'est pas HTTPS est ignoré.
fn page(s: &str) -> String {
    match s.strip_prefix("spotify:track:") {
        Some(id) if id.bytes().all(|b| b.is_ascii_alphanumeric()) => format!("https://open.spotify.com/track/{id}"),
        _ if s.starts_with("https://") => clean_text(s, 500),
        _ => String::new(),
    }
}

/// `YourLibrary.json` et `Playlist1.json` des données personnelles Spotify, et nos propres tracklists.
fn json(text: &str, name: &str) -> Result<Vec<(String, Vec<Listed>)>> {
    let v: Value = serde_json::from_str(text)?;
    let s = |v: &Value, keys: &[&str]| {
        keys.iter().find_map(|k| v[*k].as_str()).map(|x| clean_text(x, 300)).unwrap_or_default()
    };
    let one = |t: &Value| -> Option<Listed> {
        let mut x = item(&s(t, &["trackName", "track", "title"]), &s(t, &["artistName", "artist"]))?;
        x.album = s(t, &["albumName", "album"]);
        x.link = page(&s(t, &["trackUri", "uri"]));
        Some(x)
    };
    let all = |v: &Value| -> Vec<Listed> { v.as_array().into_iter().flatten().filter_map(one).collect() };
    if let Some(p) = v["playlists"].as_array() {
        return Ok(p
            .iter()
            .map(|l| {
                let items = l["items"].as_array().into_iter().flatten().filter_map(|i| one(&i["track"])).collect();
                (clean_text(l["name"].as_str().unwrap_or(name), 120), items)
            })
            .collect());
    }
    let title = v["title"].as_str().map(|t| clean_text(t, 120)).unwrap_or_else(|| name.into());
    Ok(vec![(title, all(if v.is_array() { &v } else { &v["tracks"] }))])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, body: &str) -> Vec<(String, Vec<Listed>)> {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(name);
        std::fs::write(&p, body).unwrap();
        read(&p).unwrap()
    }

    #[test]
    fn exported_playlists_are_understood() {
        let l = file(
            "été.csv",
            "\u{feff}\"Track URI\",\"Track Name\",\"Album Name\",\"Artist Name(s)\",\"Track Duration (ms)\"\r\n\
             \"spotify:track:0DiWol3AO6WpXZgp0goxAV\",\"One \"\"More\"\" Time\",\"Discovery\",\"Daft Punk, Romanthony\",\"320357\"\r\n",
        );
        assert_eq!(l[0].0, "été");
        let x = &l[0].1[0];
        assert_eq!((x.title.as_str(), x.artist.as_str()), ("One \"More\" Time", "Daft Punk, Romanthony"));
        assert_eq!(
            (x.duration, x.link.as_str()),
            (Some(320.357), "https://open.spotify.com/track/0DiWol3AO6WpXZgp0goxAV")
        );
        let l =
            file("a.csv", "Playlist name;Title;Artist;Duration\nHouse;A;X;3:45\nTechno;'=B;Y;\nHouse;C;Z;1:00:01\n");
        assert_eq!(l.iter().map(|l| (l.0.as_str(), l.1.len())).collect::<Vec<_>>(), [("House", 2), ("Techno", 1)]);
        assert_eq!(
            (l[0].1[0].duration, l[0].1[1].duration, l[1].1[0].title.as_str()),
            (Some(225.0), Some(3_601.0), "=B")
        );
    }

    #[test]
    fn personal_data_text_and_m3u() {
        let l = file(
            "Playlist1.json",
            r#"{"playlists":[{"name":"Mix","items":[{"track":{"trackName":"A","artistName":"X","albumName":"Z","trackUri":"spotify:track:abc"}},{"episode":{}}]}]}"#,
        );
        assert_eq!((l[0].0.as_str(), l[0].1.len(), l[0].1[0].artist.as_str()), ("Mix", 1, "X"));
        let l = file(
            "YourLibrary.json",
            r#"{"tracks":[{"artist":"X","album":"Z","track":"A","uri":"javascript:alert(1)"}]}"#,
        );
        assert_eq!(
            l[0].1[0],
            Listed { title: "A".into(), artist: "X".into(), album: "Z".into(), ..Default::default() }
        );
        let l = file("set.txt", "Mon set\n\n01. [00:00] Zoé - Lagon\n02. [06:10] Ida - Forêt - Live\n");
        assert_eq!(l[0].1.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["Lagon", "Forêt - Live"]);
        let l = file("a.m3u8", "#EXTM3U\n#EXTINF:210,Zoé - Lagon\nhttps://x\n#EXTINF:-1,Seul\ny.mp3\n");
        assert_eq!((l[0].1[0].duration, l[0].1[1].duration, l[0].1.len()), (Some(210.0), None, 2));
    }

    #[test]
    fn rubbish_is_refused() {
        let d = tempfile::tempdir().unwrap();
        for (n, b) in [("a.csv", "x,y\n1,2\n"), ("a.json", "{}"), ("a.txt", "rien"), ("a.exe", "MZ"), ("b.json", "{")] {
            let p = d.path().join(n);
            std::fs::write(&p, b).unwrap();
            assert!(read(&p).is_err(), "{n}");
        }
    }
}
