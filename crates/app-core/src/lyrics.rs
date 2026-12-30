//! Paroles d'un morceau : fichier `.lrc` à côté de la musique, étiquette du fichier, ou LRCLIB si l'utilisateur l'accepte.

use std::path::{Path, PathBuf};

use opendeck_library::paths::percent_encode_path;
use opendeck_library::validate::clean_text;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::sources::http;
use crate::{App, Result, text};

const MAX_FILE: u64 = 512 << 10;
const MAX_LINES: usize = 5_000;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    /// Seconde où la ligne se chante ; absente quand les paroles ne sont pas synchronisées.
    pub t: Option<f64>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Lyrics {
    /// `file`, `tags`, `online`, ou vide si rien n'a été trouvé.
    pub source: &'static str,
    pub synced: bool,
    pub lines: Vec<Line>,
}

/// `mm:ss`, `mm:ss.xx` ou `mm:ss:xx`.
fn stamp(s: &str) -> Option<f64> {
    let (m, rest) = s.trim().split_once(':')?;
    let rest = rest.replacen(':', ".", 1);
    let (m, s): (f64, f64) = (m.parse::<u32>().ok()?.into(), rest.parse().ok()?);
    ((0.0..60.0).contains(&s) && m < 1_000.0).then_some(m * 60.0 + s)
}

/// Retire les repères de mots `<mm:ss.xx>` du LRC étendu.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        match rest[i + 1..].split_once('>') {
            Some((t, r)) if stamp(t).is_some() => rest = r,
            _ => {
                out.push('<');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    clean_text(out.trim(), 400)
}

/// Lit du LRC, ou du texte simple. Une ligne peut porter plusieurs temps : un refrain n'est écrit qu'une fois.
pub fn parse(raw: &str) -> (bool, Vec<Line>) {
    let raw = raw.trim_start_matches('\u{feff}');
    let (mut timed, mut free, mut offset) = (vec![], vec![], 0.0);
    for l in raw.lines().take(MAX_LINES) {
        let mut rest = l.trim();
        let mut at = vec![];
        let mut header = false;
        while let Some((tag, r)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(t) = stamp(tag) {
                at.push(t);
            } else if let Some((k, v)) = tag.split_once(':').filter(|(k, _)| k.chars().all(|c| c.is_ascii_alphabetic()))
            {
                header = true;
                if k.eq_ignore_ascii_case("offset") {
                    offset = v.trim().parse::<f64>().unwrap_or(0.0).clamp(-60_000.0, 60_000.0) / 1_000.0;
                }
            } else {
                break;
            }
            rest = r.trim_start();
        }
        let text = plain(rest);
        if at.is_empty() {
            if !header {
                free.push(Line { t: None, text });
            }
        } else {
            timed.extend(at.into_iter().map(|t| Line { t: Some(t), text: text.clone() }));
        }
    }
    if timed.is_empty() {
        while free.last().is_some_and(|l| l.text.is_empty()) {
            free.pop();
        }
        let from = free.iter().position(|l| !l.text.is_empty()).unwrap_or(0);
        return (false, free.split_off(from));
    }
    // Un décalage positif fait apparaître les paroles plus tôt.
    timed.iter_mut().for_each(|l| l.t = l.t.map(|t| (t - offset).max(0.0)));
    timed.sort_by(|a, b| a.t.unwrap_or(0.0).total_cmp(&b.t.unwrap_or(0.0)));
    timed.truncate(MAX_LINES);
    (true, timed)
}

fn read(p: &Path) -> Option<String> {
    if std::fs::metadata(p).ok()?.len() > MAX_FILE {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    // Les vieux fichiers sont en Latin-1 : chaque octet y vaut son caractère.
    Some(String::from_utf8(b).unwrap_or_else(|e| e.into_bytes().iter().map(|b| *b as char).collect()))
}

fn beside(p: &Path) -> Option<PathBuf> {
    ["lrc", "LRC", "txt"].iter().map(|e| p.with_extension(e)).find(|c| c.is_file())
}

/// Texte synchronisé s'il existe, sinon le texte simple.
fn best(v: &Value) -> Option<String> {
    let get = |k: &str| v[k].as_str().filter(|s| !s.trim().is_empty() && s.len() as u64 <= MAX_FILE);
    get("syncedLyrics").or_else(|| get("plainLyrics")).map(str::to_string)
}

impl App {
    /// `ask` : l'utilisateur demande cette recherche-ci, même si la recherche automatique est coupée.
    pub fn lyrics(&self, id: i64, ask: bool) -> Result<Lyrics> {
        let t = self.lib.track(id).map_err(text)?;
        let path = Path::new(&t.path);
        // Un numéro de morceau peut resservir après une suppression : le nom vient du morceau lui-même.
        let key = Sha256::digest(format!("{}\n{}\n{:.0}", t.artist, t.title, t.duration));
        let name: String = key.iter().take(12).map(|b| format!("{b:02x}")).collect();
        let kept = self.paths.lyrics().join(format!("{name}.lrc"));
        let own = beside(path).and_then(|p| read(&p)).map(|s| ("file", s));
        let found = own
            .or_else(|| opendeck_library::tags::lyrics(path).map(|s| ("tags", s)))
            .or_else(|| read(&kept).map(|s| ("online", s)));
        let found = match found {
            Some(f) => Some(f),
            None if ask || self.settings.read().library.lyrics_online => {
                let s = self.lyrics_search(&t.artist, &t.title, &t.album, t.duration)?;
                if let Some(s) = &s {
                    let _ = std::fs::create_dir_all(self.paths.lyrics());
                    if let Err(e) = std::fs::write(&kept, s) {
                        tracing::warn!(error = %e, "paroles non gardées");
                    }
                }
                s.map(|s| ("online", s))
            }
            None => None,
        };
        Ok(found.map_or_else(Lyrics::default, |(source, raw)| {
            let (synced, lines) = parse(&raw);
            Lyrics { source, synced, lines }
        }))
    }

    fn lyrics_search(&self, artist: &str, title: &str, album: &str, secs: f64) -> Result<Option<String>> {
        if artist.trim().is_empty() || title.trim().is_empty() {
            return Err(self
                .tr("Il faut un artiste et un titre pour chercher les paroles.", "An artist and a title are needed.")
                .into());
        }
        let base = self.endpoints().lyrics_api.trim_end_matches('/').to_string();
        // Un titre peut contenir « / » ou « & » : tout est échappé.
        let e = |s: &str| {
            percent_encode_path(s).replace('/', "%2F").replace('&', "%26").replace('+', "%2B").replace('=', "%3D")
        };
        let ask = |path: String| -> Result<Option<Value>> {
            let mut r = http::agent().get(format!("{base}{path}")).call().map_err(http::unreachable)?;
            match r.status().as_u16() {
                200 => Ok(serde_json::from_slice(&http::body(&mut r)?).ok()),
                404 => Ok(None),
                c => Err(crate::cloud::http_error(c)),
            }
        };
        let who = format!("artist_name={}&track_name={}", e(artist), e(title));
        let exact = ask(format!("/api/get?{who}&album_name={}&duration={:.0}", e(album), secs))?;
        if let Some(s) = exact.as_ref().and_then(best) {
            return Ok(Some(s));
        }
        // Autre version ou album inconnu : on accepte la plus proche si la durée correspond, sinon rien ne tomberait juste.
        let list = ask(format!("/api/search?{who}"))?;
        let near = |v: &Value| (v["duration"].as_f64().unwrap_or(1e9) - secs).abs();
        let mut hits: Vec<&Value> =
            list.as_ref().and_then(Value::as_array).into_iter().flatten().filter(|v| near(v) < 4.0).collect();
        hits.sort_by(|a, b| {
            (a["syncedLyrics"].is_null(), near(a))
                .partial_cmp(&(b["syncedLyrics"].is_null(), near(b)))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(hits.into_iter().find_map(best))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<(f64, String)> {
        parse(s).1.into_iter().map(|l| (l.t.unwrap_or(-1.0), l.text)).collect()
    }

    #[test]
    fn synced_lyrics_are_read() {
        let s = "\u{feff}[ar:Nora]\r\n[offset:+500]\r\n[00:12.50][01:02.50]Refrain\r\n[00:05.00]<00:05.00>Un <00:05.40>mot\r\n[00:20:25]";
        assert_eq!(
            lines(s),
            [(4.5, "Un mot".into()), (12.0, "Refrain".into()), (19.75, String::new()), (62.0, "Refrain".into())]
        );
        assert!(parse(s).0);
    }

    #[test]
    fn plain_text_stays_unsynced() {
        let (synced, l) = parse("\n[Couplet 1]\nJe chante <3\n\n[99:99]\nfin\n\n");
        assert!(!synced);
        let t: Vec<&str> = l.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(t, ["[Couplet 1]", "Je chante <3", "", "[99:99]", "fin"]);
        assert_eq!(parse(""), (false, vec![]));
    }
}
