//! Dossier de musique partagé en WebDAV : Nextcloud, NAS Synology ou QNAP, Seafile…

use base64::Engine as _;
use opendeck_library::paths::percent_decode;
use opendeck_library::tags::from_file_name;
use opendeck_library::validate::{clean_text, has_audio_extension};
use quick_xml::events::Event as Xml;

use super::http::{self, agent, unreachable};
use super::{Browse, Incoming, ListKind, Listing, MusicSourceProvider, RemoteList, RemoteTrack, ext};
use crate::cloud::{check_url, enc, http_error};
use crate::{Result, text};

const ASK: &str = r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/></d:prop></d:propfind>"#;
/// Dossiers parcourus au plus par une recherche.
const MAX_DIRS: usize = 400;
const MAX_FOUND: usize = 300;

pub struct Dav {
    /// Sans barre finale.
    base: String,
    /// Chemin de `base` sur le serveur, décodé : les réponses donnent des chemins complets.
    root: String,
    auth: String,
    who: String,
}

#[derive(Debug, PartialEq)]
struct Entry {
    /// Relatif à l'adresse configurée, décodé, sans barre.
    path: String,
    dir: bool,
    size: Option<u64>,
}

impl Dav {
    pub fn new(url: &str, user: &str, pass: &str) -> Result<Self> {
        check_url(url)?;
        let base = url.trim_end_matches('/').to_string();
        let after = base.split_once("://").map_or("", |x| x.1);
        let root = after.split_once('/').map(|x| percent_decode(x.1)).unwrap_or_default();
        let auth = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        let d = Self { who: format!("{base}|{user}"), base, root, auth: format!("Basic {auth}") };
        d.dir("")?;
        Ok(d)
    }

    fn url(&self, path: &str) -> String {
        if path.is_empty() { format!("{}/", self.base) } else { format!("{}/{}", self.base, enc(path, true)) }
    }

    fn dir(&self, path: &str) -> Result<Vec<Entry>> {
        let url = if path.is_empty() { self.url("") } else { format!("{}/", self.url(path)) };
        let q = ureq::http::Request::builder()
            .method("PROPFIND")
            .uri(url)
            .header("Authorization", &self.auth)
            .header("Depth", "1")
            .header("Content-Type", "application/xml")
            .body(ASK.as_bytes())
            .map_err(text)?;
        let mut r = agent().run(q).map_err(unreachable)?;
        match r.status().as_u16() {
            207 => {}
            200 => return Err("cette adresse ne répond pas comme un dossier WebDAV".into()),
            c => return Err(http_error(c)),
        }
        let mut v = parse(&String::from_utf8_lossy(&http::body(&mut r)?), &self.root)?;
        v.retain(|e| {
            let name = e.path.rsplit('/').next().unwrap_or_default();
            e.path != path && !name.starts_with('.') && (e.dir || has_audio_extension(name.as_ref()))
        });
        v.sort_by_cached_key(|e| (!e.dir, e.path.to_lowercase()));
        Ok(v)
    }
}

/// Chemin relatif, ou rien s'il sort du dossier configuré.
fn relative(href: &str, root: &str) -> Option<String> {
    // Certains serveurs répondent avec l'adresse complète.
    let p = match href.split_once("://") {
        Some((_, r)) => r.split_once('/').map_or("", |x| x.1),
        None => href.trim_start_matches('/'),
    };
    let p = percent_decode(p);
    let r = p.strip_prefix(root)?;
    if !root.is_empty() && !r.is_empty() && !r.starts_with('/') {
        return None;
    }
    let r = r.trim_matches('/');
    (!r.split('/').any(|x| x == ".." || x == ".") && !r.contains(['\0', '\\'])).then(|| r.to_string())
}

fn parse(xml: &str, root: &str) -> Result<Vec<Entry>> {
    let mut r = quick_xml::Reader::from_str(xml);
    let (mut out, mut href, mut size, mut dir) = (vec![], String::new(), String::new(), false);
    let mut into = 0u8;
    loop {
        match r.read_event().map_err(|_| "réponse WebDAV illisible".to_string())? {
            Xml::Start(e) | Xml::Empty(e) if e.local_name().as_ref() == "collection" => dir = true,
            Xml::Start(e) => match e.local_name().as_ref() {
                "response" => (href, size, dir) = Default::default(),
                "href" if href.is_empty() => into = 1,
                "getcontentlength" => into = 2,
                _ => {}
            },
            Xml::Text(t) => match into {
                1 => href.push_str(&t),
                2 => size.push_str(&t),
                _ => {}
            },
            Xml::GeneralRef(g) if into == 1 => {
                let known = [("amp", '&'), ("apos", '\''), ("quot", '"'), ("lt", '<'), ("gt", '>')];
                href.extend(known.iter().find(|k| k.0 == &*g).map(|k| k.1).or(g.resolve_char_ref().ok().flatten()));
            }
            Xml::End(e) => {
                into = 0;
                if e.local_name().as_ref() == "response"
                    && let Some(path) = relative(href.trim(), root)
                {
                    out.push(Entry { path, dir, size: size.trim().parse().ok() });
                }
            }
            Xml::Eof => return Ok(out),
            _ => {}
        }
    }
}

/// Un partage de fichiers ne connaît pas les étiquettes : le nom du fichier et du dossier en tiennent lieu.
fn track(e: &Entry) -> RemoteTrack {
    let p = std::path::Path::new(&e.path);
    let (artist, title) = from_file_name(p);
    let parent = p.parent().and_then(|d| d.file_name()).map(|n| clean_text(&n.to_string_lossy(), 300));
    RemoteTrack {
        id: e.path.clone(),
        title,
        artist,
        album: parent.unwrap_or_default(),
        size: e.size,
        format: ext(p.extension().and_then(|x| x.to_str()).unwrap_or_default()),
        ..Default::default()
    }
}

fn folder(e: &Entry) -> RemoteList {
    let name = e.path.rsplit('/').next().unwrap_or_default();
    RemoteList {
        id: format!("dir:{}", e.path),
        kind: ListKind::Folder,
        title: clean_text(name, 300),
        ..Default::default()
    }
}

impl MusicSourceProvider for Dav {
    fn account(&self) -> Result<String> {
        Ok(self.who.clone())
    }

    fn browse(&self, b: &Browse) -> Result<Listing> {
        let mut l = Listing::default();
        let at = b.list.as_deref().map(|l| l.strip_prefix("dir:").unwrap_or(l)).unwrap_or_default();
        if b.text.is_empty() || b.list.is_some() {
            for e in self.dir(at)? {
                if e.dir { l.lists.push(folder(&e)) } else { l.tracks.push(track(&e)) }
            }
            return Ok(l);
        }
        // Pas de recherche dans le protocole : les dossiers sont parcourus, les plus proches d'abord.
        let words: Vec<String> =
            opendeck_library::matching::fold(&b.text).split(' ').map(String::from).filter(|w| !w.is_empty()).collect();
        let hit = |p: &str| {
            let f = opendeck_library::matching::fold(p);
            words.iter().all(|w| f.contains(w))
        };
        let mut todo = std::collections::VecDeque::from([String::new()]);
        let mut closed = 0;
        for _ in 0..MAX_DIRS {
            let Some(d) = todo.pop_front() else { break };
            let list = match self.dir(&d) {
                Ok(v) => v,
                // Un dossier interdit ne fait pas échouer toute la recherche ; un serveur éteint, si.
                Err(e) if d.is_empty() || closed == 3 => return Err(e),
                Err(_) => {
                    closed += 1;
                    continue;
                }
            };
            for e in list {
                let found = hit(&e.path);
                if e.dir {
                    todo.push_back(e.path.clone());
                    if found && hit(e.path.rsplit('/').next().unwrap_or_default()) {
                        l.lists.push(folder(&e));
                    }
                } else if found {
                    l.tracks.push(track(&e));
                }
            }
            if l.tracks.len() >= MAX_FOUND {
                break;
            }
        }
        l.tracks.truncate(MAX_FOUND);
        Ok(l)
    }

    fn cover(&self, _: &str) -> Result<Vec<u8>> {
        Err("un dossier partagé n'a pas de pochettes".into())
    }

    fn open(&self, id: &str, from: u64) -> Result<Incoming> {
        if id.split('/').any(|x| x == ".." || x == ".") {
            return Err("chemin refusé".into());
        }
        http::file(&self.url(id), Some(&self.auth), from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_stay_inside_the_shared_folder() {
        let r = |h: &str| relative(h, "remote.php/dav/Ma musique");
        assert_eq!(r("/remote.php/dav/Ma%20musique/").as_deref(), Some(""));
        assert_eq!(r("/remote.php/dav/Ma%20musique/%C3%89t%C3%A9/a%26b.mp3").as_deref(), Some("Été/a&b.mp3"));
        assert_eq!(r("https://nas.local/remote.php/dav/Ma%20musique/x/").as_deref(), Some("x"));
        for bad in ["/remote.php/dav/Ma%20musique2/x", "/autre/x", "/remote.php/dav/Ma%20musique/%2e%2e/x"] {
            assert_eq!(r(bad), None, "{bad}");
        }
        let v = parse(
            r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/m/A/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat></D:response>
               <D:response><D:href>/m/x&amp;y&#39;z&apos;.flac</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>42</D:getcontentlength></D:prop></D:propstat></D:response></D:multistatus>"#,
            "m",
        )
        .unwrap();
        assert_eq!(v[0], Entry { path: "A".into(), dir: true, size: None });
        assert_eq!(v[1], Entry { path: "x&y'z'.flac".into(), dir: false, size: Some(42) });
        assert!(parse("<a><b></a>", "").is_err());
    }
}
