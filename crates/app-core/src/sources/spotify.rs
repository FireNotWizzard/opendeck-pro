//! Spotify : titres aimés, playlists et recherche, en lecture seule. Son règlement interdit de mixer ses
//! morceaux (III.7) : aucun audio n'est demandé. Chaque élément garde le lien vers sa page (II.4).

use std::time::Duration;

use parking_lot::Mutex;
use serde_json::Value;

use super::http::Api;
use super::oauth::Session;
use super::{
    Browse, Endpoints, ListKind, Listing, MusicSourceProvider, RemoteList, RemoteTrack, items, media, page, s,
};
use crate::Result;
use crate::cloud::enc;

const LIKED: &str = "liked";
const PAGE: u64 = 50;
/// Limite de la recherche depuis février 2026.
const FOUND: u64 = 10;

pub struct Spotify {
    auth: Session,
    api: Api,
    base: String,
    hosts: Vec<String>,
    me: Mutex<String>,
}

impl Spotify {
    pub fn new(auth: Session, e: &Endpoints) -> Self {
        let api = Api::new("Spotify", auth.lang, Duration::from_millis(60));
        Self { auth, api, base: e.spotify_api.clone(), hosts: e.media.clone(), me: Mutex::default() }
    }

    fn get(&self, path: &str) -> Result<Value> {
        self.auth.with(|t| self.api.get(&format!("{}{path}", self.base), Some(&format!("Bearer {t}"))))
    }
}

/// La plus petite image encore nette dans une ligne ou une carte.
fn image(v: &Value) -> String {
    let all = items(v, &["images"]);
    let wide = |i: &&Value| i["width"].as_u64().is_none_or(|w| w >= 120);
    all.iter().rev().find(wide).or(all.first()).map(|i| s(i, "url")).unwrap_or_default()
}

fn track(v: &Value) -> Option<RemoteTrack> {
    let artists: Vec<String> = items(v, &["artists"]).iter().map(|a| s(a, "name")).collect();
    let t = RemoteTrack {
        id: s(v, "id"),
        title: s(v, "name"),
        artist: artists.join(", "),
        album: s(&v["album"], "name"),
        year: s(&v["album"], "release_date").get(..4).and_then(|y| y.parse().ok()),
        duration: v["duration_ms"].as_f64().unwrap_or(0.0) / 1_000.0,
        link: page(v["external_urls"]["spotify"].as_str().unwrap_or_default()),
        cover: image(&v["album"]),
        ..Default::default()
    };
    // Un épisode de podcast n'a pas d'artiste ; un morceau retiré du catalogue n'a plus rien.
    (!t.title.is_empty() && !t.artist.is_empty()).then_some(t)
}

impl MusicSourceProvider for Spotify {
    fn account(&self) -> Result<String> {
        let mut g = self.me.lock();
        if g.is_empty() {
            let v = self.get("/me")?;
            let n = s(&v, "display_name");
            *g = if n.is_empty() { s(&v, "id") } else { n };
        }
        Ok(g.clone())
    }

    fn browse(&self, b: &Browse) -> Result<Listing> {
        let at: u64 = b.cursor.as_deref().and_then(|c| c.parse().ok()).unwrap_or(0);
        let next = |v: &Value, n: u64| (!v["next"].is_null()).then(|| (at + n).to_string());
        // `item` remplace `track` depuis février 2026 ; l'ancien nom reste lu.
        let rows = |v: &Value| {
            let one = |i: &Value| track(if i["item"].is_object() { &i["item"] } else { &i["track"] });
            items(v, &["items"]).iter().filter_map(one).collect::<Vec<_>>()
        };
        if let Some(l) = &b.list {
            let path = match l.as_str() {
                LIKED => format!("/me/tracks?limit={PAGE}&offset={at}"),
                id => format!("/playlists/{}/items?limit={PAGE}&offset={at}", enc(id, false)),
            };
            let v = self.get(&path)?;
            return Ok(Listing { tracks: rows(&v), next: next(&v, PAGE), ..Default::default() });
        }
        if !b.text.is_empty() {
            let v = self.get(&format!("/search?type=track&limit={FOUND}&offset={at}&q={}", enc(&b.text, false)))?;
            let v = &v["tracks"];
            let tracks = items(v, &["items"]).iter().filter_map(track).collect();
            return Ok(Listing { tracks, next: next(v, FOUND), ..Default::default() });
        }
        let v = self.get(&format!("/me/playlists?limit={PAGE}&offset={at}"))?;
        let mut lists = vec![];
        if at == 0 {
            lists.push(RemoteList {
                id: LIKED.into(),
                kind: ListKind::Likes,
                title: self.api.say("Titres likés", "Liked Songs"),
                link: page("https://open.spotify.com/collection/tracks"),
                ..Default::default()
            });
        }
        lists.extend(items(&v, &["items"]).iter().filter(|p| p["id"].is_string()).map(|p| {
            let n = if p["items"].is_object() { &p["items"] } else { &p["tracks"] };
            RemoteList {
                id: s(p, "id"),
                title: s(p, "name"),
                artist: s(&p["owner"], "display_name"),
                tracks: n["total"].as_u64(),
                link: page(p["external_urls"]["spotify"].as_str().unwrap_or_default()),
                cover: image(p),
                ..Default::default()
            }
        }));
        Ok(Listing { lists, next: next(&v, PAGE), ..Default::default() })
    }

    fn cover(&self, reference: &str) -> Result<Vec<u8>> {
        media(reference, &self.hosts, 4 << 20)
    }
}
