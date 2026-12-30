//! SoundCloud : titres aimés, playlists et recherche. Ses conditions interdisent de modifier l'audio, d'en
//! séparer les voix, d'en capter la sortie ou de le lire à côté d'autres services : aucun audio n'est demandé.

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

const LIKED: &str = "likes";
const PAGE: u64 = 100;

pub struct Soundcloud {
    auth: Session,
    api: Api,
    base: String,
    hosts: Vec<String>,
    me: Mutex<String>,
}

impl Soundcloud {
    pub fn new(auth: Session, e: &Endpoints) -> Self {
        let api = Api::new("SoundCloud", auth.lang, Duration::from_millis(100));
        Self { auth, api, base: e.soundcloud_api.clone(), hosts: e.media.clone(), me: Mutex::default() }
    }

    fn get(&self, url: &str) -> Result<Value> {
        self.auth.with(|t| self.api.get(url, Some(&format!("OAuth {t}"))))
    }

    /// Le service donne l'adresse complète de la page suivante : elle n'est suivie que chez lui, sinon le
    /// jeton partirait ailleurs.
    fn cursor<'a>(&self, b: &'a Browse) -> Option<&'a str> {
        b.cursor.as_deref().filter(|c| c.strip_prefix(&self.base).is_some_and(|r| r.starts_with('/')))
    }
}

/// `urn` depuis 2025, `id` avant.
fn id(v: &Value) -> String {
    let u = s(v, "urn");
    if u.is_empty() { s(v, "id") } else { u }
}

fn track(v: &Value) -> Option<RemoteTrack> {
    let who = s(&v["user"], "username");
    let named = s(v, "metadata_artist");
    let t = RemoteTrack {
        id: id(v),
        title: s(v, "title"),
        artist: if named.is_empty() { who } else { named },
        genre: s(v, "genre"),
        year: v["release_year"].as_i64(),
        duration: v["duration"].as_f64().unwrap_or(0.0) / 1_000.0,
        link: page(v["permalink_url"].as_str().unwrap_or_default()),
        cover: s(v, "artwork_url"),
        ..Default::default()
    };
    (!t.title.is_empty()).then_some(t)
}

impl MusicSourceProvider for Soundcloud {
    fn account(&self) -> Result<String> {
        let mut g = self.me.lock();
        if g.is_empty() {
            *g = s(&self.get(&format!("{}/me", self.base))?, "username");
        }
        Ok(g.clone())
    }

    fn browse(&self, b: &Browse) -> Result<Listing> {
        let next = |v: &Value| v["next_href"].as_str().map(String::from);
        let page_args = format!("linked_partitioning=true&limit={PAGE}");
        let start = |path: String| self.cursor(b).map_or_else(|| format!("{}{path}", self.base), String::from);
        let tracks = |v: &Value| items(v, &["collection"]).iter().filter_map(track).collect::<Vec<_>>();
        if let Some(l) = &b.list {
            let v = self.get(&start(match l.as_str() {
                LIKED => format!("/me/likes/tracks?{page_args}"),
                id => format!("/playlists/{}/tracks?{page_args}", enc(id, false)),
            }))?;
            return Ok(Listing { tracks: tracks(&v), next: next(&v), ..Default::default() });
        }
        if !b.text.is_empty() {
            let v = self.get(&start(format!("/tracks?q={}&{page_args}", enc(&b.text, false))))?;
            return Ok(Listing { tracks: tracks(&v), next: next(&v), ..Default::default() });
        }
        let v = self.get(&start(format!("/me/playlists?show_tracks=false&{page_args}")))?;
        let mut lists = vec![];
        if self.cursor(b).is_none() {
            lists.push(RemoteList {
                id: LIKED.into(),
                kind: ListKind::Likes,
                title: self.api.say("Titres likés", "Likes"),
                link: page("https://soundcloud.com/you/likes"),
                ..Default::default()
            });
        }
        lists.extend(items(&v, &["collection"]).iter().map(|p| RemoteList {
            id: id(p),
            title: s(p, "title"),
            artist: s(&p["user"], "username"),
            tracks: p["track_count"].as_u64(),
            link: page(p["permalink_url"].as_str().unwrap_or_default()),
            cover: s(p, "artwork_url"),
            ..Default::default()
        }));
        Ok(Listing { lists, next: next(&v), ..Default::default() })
    }

    fn cover(&self, reference: &str) -> Result<Vec<u8>> {
        media(reference, &self.hosts, 4 << 20)
    }
}
