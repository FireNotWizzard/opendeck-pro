//! Deezer : playlists publiques, recherche et extraits de 30 secondes, sans compte. Deezer n'accepte plus
//! de nouvelles applications et réexamine l'ouverture de cette interface : si elle ferme, on le dit.

use std::time::Duration;

use serde_json::Value;

use super::http::Api;
use super::{
    Browse, Endpoints, ListKind, Listing, MusicSourceProvider, RemoteList, RemoteTrack, items, media, page, s,
};
use crate::Result;
use crate::cloud::enc;
use crate::config::Lang;

const PAGE: u64 = 100;

pub struct Deezer {
    api: Api,
    base: String,
    profile: String,
    hosts: Vec<String>,
}

/// Numéro contenu dans `https://www.deezer.com/fr/playlist/908622995?…`, ou le numéro lui-même.
pub(crate) fn number(text: &str, kind: &str) -> Option<String> {
    let t = text.trim();
    let digits =
        |x: &str| (!x.is_empty() && x.len() < 20 && x.bytes().all(|b| b.is_ascii_digit())).then(|| x.to_string());
    match t.split_once("deezer.com/") {
        Some((_, r)) => {
            let (_, r) = r.split_once(&format!("{kind}/"))?;
            digits(r.split(['?', '/', '#']).next()?)
        }
        None => digits(t),
    }
}

impl Deezer {
    pub fn new(profile: &str, lang: Lang, e: &Endpoints) -> Self {
        Self {
            // Quota officiel : 50 demandes par tranche de 5 secondes.
            api: Api::new("Deezer", lang, Duration::from_millis(110)),
            base: e.deezer_api.clone(),
            profile: profile.into(),
            hosts: e.media.clone(),
        }
    }

    fn get(&self, path: &str) -> Result<Value> {
        let closed = || {
            self.api.say(
                "Deezer n'ouvre plus cette liste aux autres logiciels. Exportez-la en CSV puis importez le fichier.",
                "Deezer no longer opens this list to other apps. Export it to CSV, then import the file.",
            )
        };
        let v = self
            .api
            .get(&format!("{}{path}", self.base), None)
            .map_err(|e| if e == super::http::EXPIRED { closed() } else { e })?;
        // Les refus arrivent avec un code 200 et un objet `error`.
        match v["error"]["code"].as_i64() {
            None if v["error"].is_null() => Ok(v),
            Some(4) => Err(self.api.say(
                "Deezer reçoit trop de demandes : réessayez dans quelques secondes.",
                "Deezer is getting too many requests: try again in a few seconds.",
            )),
            Some(800) => Err(self.api.say("Introuvable chez Deezer.", "Not found on Deezer.")),
            _ => Err(closed()),
        }
    }
}

fn track(v: &Value) -> Option<RemoteTrack> {
    let t = RemoteTrack {
        id: s(v, "id"),
        title: s(v, "title"),
        artist: s(&v["artist"], "name"),
        album: s(&v["album"], "title"),
        duration: v["duration"].as_f64().unwrap_or(0.0),
        link: page(v["link"].as_str().unwrap_or_default()),
        cover: s(&v["album"], "cover_medium"),
        clip: v["preview"].as_str().is_some_and(|p| !p.is_empty()),
        ..Default::default()
    };
    (!t.title.is_empty()).then_some(t)
}

impl MusicSourceProvider for Deezer {
    fn account(&self) -> Result<String> {
        Ok(self.profile.clone())
    }

    fn browse(&self, b: &Browse) -> Result<Listing> {
        let at: u64 = b.cursor.as_deref().and_then(|c| c.parse().ok()).unwrap_or(0);
        let next = |v: &Value| v["next"].is_string().then(|| (at + PAGE).to_string());
        let range = format!("limit={PAGE}&index={at}");
        // Une adresse de playlist collée dans la recherche ouvre cette playlist.
        let pasted = b.text.contains("deezer.com/").then(|| number(&b.text, "playlist")).flatten();
        if let Some(l) = b.list.clone().or(pasted) {
            let id = number(&l, "playlist").ok_or("playlist inconnue")?;
            let v = self.get(&format!("/playlist/{id}/tracks?{range}"))?;
            let tracks = items(&v, &["data"]).iter().filter_map(track).collect();
            return Ok(Listing { tracks, next: next(&v), ..Default::default() });
        }
        if !b.text.is_empty() {
            let v = self.get(&format!("/search?q={}&{range}", enc(&b.text, false)))?;
            let tracks = items(&v, &["data"]).iter().filter_map(track).collect();
            return Ok(Listing { tracks, next: next(&v), ..Default::default() });
        }
        if self.profile.is_empty() {
            return Ok(Listing::default());
        }
        let v = self.get(&format!("/user/{}/playlists?{range}", self.profile))?;
        let list = |p: &Value| RemoteList {
            id: s(p, "id"),
            kind: if p["is_loved_track"].as_bool() == Some(true) { ListKind::Likes } else { ListKind::Playlist },
            title: s(p, "title"),
            artist: s(&p["creator"], "name"),
            tracks: p["nb_tracks"].as_u64(),
            link: page(p["link"].as_str().unwrap_or_default()),
            cover: s(p, "picture_medium"),
            ..Default::default()
        };
        Ok(Listing { lists: items(&v, &["data"]).iter().map(list).collect(), next: next(&v), ..Default::default() })
    }

    fn cover(&self, reference: &str) -> Result<Vec<u8>> {
        media(reference, &self.hosts, 4 << 20)
    }

    fn clip(&self, id: &str) -> Result<Vec<u8>> {
        // L'adresse d'un extrait expire : elle est redemandée à chaque écoute.
        let id = number(id, "track").ok_or("morceau inconnu")?;
        let v = self.get(&format!("/track/{id}"))?;
        match v["preview"].as_str().filter(|p| !p.is_empty()) {
            Some(url) => media(url, &self.hosts, 2 << 20),
            None => Err(self.api.say("Pas d'extrait pour ce morceau.", "No clip for this track.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn pasted_addresses() {
        let p = |t: &str| number(t, "playlist");
        assert_eq!(p("https://www.deezer.com/fr/playlist/908622995?utm=1").as_deref(), Some("908622995"));
        assert_eq!(p(" 908622995 ").as_deref(), Some("908622995"));
        assert_eq!(number("https://www.deezer.com/profile/2529/loved", "profile").as_deref(), Some("2529"));
        for bad in ["", "abc", "https://www.deezer.com/fr/album/3", "https://www.deezer.com/playlist/../x", "1/../2"] {
            assert_eq!(p(bad), None, "{bad}");
        }
    }
}
