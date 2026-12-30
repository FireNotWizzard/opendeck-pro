//! Serveur de musique personnel : Subsonic (Navidrome, Airsonic, Gonic, Ampache…) ou Jellyfin.

use md5::{Digest, Md5};
use opendeck_library::validate::clean_text;
use serde_json::{Value, json};

use super::http::{self, agent, unreachable};
use super::{Browse, Incoming, ListKind, Listing, MusicSourceProvider, RemoteList, RemoteTrack, ext, items, s};
use crate::cloud::{check_url, enc, http_error};
use crate::config::{ServerKind, ServerPrefs};
use crate::{Result, text};

const PAGE: usize = 100;
/// Albums affichés à l'accueil.
const RECENT: usize = 60;

pub enum Client {
    Subsonic { base: String, auth: String, who: String },
    Jellyfin { base: String, user: String, auth: String, who: String },
}

const JELLY: &str = concat!(
    "MediaBrowser Client=\"OpenDeck Pro\", Device=\"OpenDeck Pro\", DeviceId=\"opendeckpro\", Version=\"",
    env!("CARGO_PKG_VERSION"),
    "\""
);

fn json_reply(mut r: ureq::http::Response<ureq::Body>) -> Result<Value> {
    match r.status().as_u16() {
        200 => {}
        c => return Err(http_error(c)),
    }
    serde_json::from_slice(&http::body(&mut r)?)
        .map_err(|_| "cette adresse ne répond pas comme un serveur de musique".into())
}

impl Client {
    pub fn new(p: &ServerPrefs, pass: &str) -> Result<Self> {
        check_url(&p.url)?;
        let base = p.url.trim_end_matches('/').to_string();
        let who = format!("{base}|{}", p.user);
        match p.kind {
            ServerKind::Off => Err("aucun serveur de musique n'est configuré".into()),
            ServerKind::Subsonic => {
                // Le mot de passe ne voyage jamais : seule son empreinte salée est envoyée.
                let mut raw = [0u8; 8];
                getrandom::fill(&mut raw).map_err(text)?;
                let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
                let salt = hex(&raw);
                let token = hex(&Md5::digest(format!("{pass}{salt}").as_bytes()));
                let auth = format!("u={}&t={token}&s={salt}&v=1.16.1&c=OpenDeckPro&f=json", enc(&p.user, false));
                Ok(Self::Subsonic { base, auth, who })
            }
            ServerKind::Jellyfin => {
                let body = json!({ "Username": p.user, "Pw": pass }).to_string();
                let r = agent()
                    .post(format!("{base}/Users/AuthenticateByName"))
                    .header("Authorization", JELLY)
                    .header("Content-Type", "application/json")
                    .send(body.as_bytes())
                    .map_err(unreachable)?;
                let v = json_reply(r)?;
                let token: String =
                    s(&v, "AccessToken").chars().filter(char::is_ascii_alphanumeric).take(128).collect();
                let user: String =
                    s(&v["User"], "Id").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(64).collect();
                if token.is_empty() || user.is_empty() {
                    return Err("cette adresse ne répond pas comme un serveur Jellyfin".into());
                }
                Ok(Self::Jellyfin { base, user, auth: format!("{JELLY}, Token=\"{token}\""), who })
            }
        }
    }

    fn sub(&self, method: &str, query: &str) -> Result<Value> {
        let Self::Subsonic { base, auth, .. } = self else { return Err("serveur inattendu".into()) };
        let v =
            json_reply(agent().get(format!("{base}/rest/{method}.view?{auth}{query}")).call().map_err(unreachable)?)?;
        let r = v["subsonic-response"].clone();
        match s(&r, "status").as_str() {
            "ok" => Ok(r),
            "failed" if matches!(r["error"]["code"].as_i64(), Some(40 | 41 | 44)) => Err(http_error(401)),
            "failed" => Err(format!("le serveur a refusé : {}", s(&r["error"], "message"))),
            _ => Err("cette adresse ne répond pas comme un serveur Subsonic".into()),
        }
    }

    fn jelly(&self, query: &str) -> Result<Value> {
        let Self::Jellyfin { base, user, auth, .. } = self else { return Err("serveur inattendu".into()) };
        json_reply(
            agent()
                .get(format!("{base}/Users/{user}/Items?Recursive=true&{query}"))
                .header("Authorization", auth)
                .call()
                .map_err(unreachable)?,
        )
    }

    /// Playlists et favoris d'abord, puis les derniers albums ajoutés.
    fn home(&self) -> Result<Listing> {
        let mut lists = vec![RemoteList { id: "star:".into(), kind: ListKind::Likes, ..Default::default() }];
        match self {
            Self::Subsonic { .. } => {
                let v = self.sub("getPlaylists", "")?;
                lists.extend(items(&v, &["playlists", "playlist"]).iter().map(|p| sub_list(p, "playlist")));
                let v = self.sub("getAlbumList2", &format!("&type=newest&size={RECENT}"))?;
                lists.extend(items(&v, &["albumList2", "album"]).iter().map(|a| sub_list(a, "album")));
            }
            Self::Jellyfin { .. } => {
                let v = self.jelly("IncludeItemTypes=Playlist&MediaTypes=Audio&SortBy=SortName&Limit=500")?;
                lists.extend(items(&v, &["Items"]).iter().map(|p| jelly_list(p, "playlist")));
                let v = self.jelly(&format!(
                    "IncludeItemTypes=MusicAlbum&SortBy=DateCreated&SortOrder=Descending&Limit={RECENT}"
                ))?;
                lists.extend(items(&v, &["Items"]).iter().map(|a| jelly_list(a, "album")));
            }
        }
        Ok(Listing { lists, ..Default::default() })
    }

    fn search(&self, q: &str, at: usize) -> Result<Listing> {
        let e = enc(q, false);
        let albums = if at == 0 { 40 } else { 0 };
        let (lists, tracks): (Vec<_>, Vec<_>) = match self {
            Self::Subsonic { .. } => {
                let v = self.sub(
                    "search3",
                    &format!("&query={e}&artistCount=0&albumCount={albums}&songCount={PAGE}&songOffset={at}"),
                )?;
                (
                    items(&v, &["searchResult3", "album"]).iter().map(|a| sub_list(a, "album")).collect(),
                    items(&v, &["searchResult3", "song"]).iter().map(sub_track).collect(),
                )
            }
            Self::Jellyfin { .. } => {
                let a = match albums {
                    0 => Value::Null,
                    n => self.jelly(&format!("IncludeItemTypes=MusicAlbum&Limit={n}&SearchTerm={e}"))?,
                };
                let t = self.jelly(&format!("{AUDIO}&StartIndex={at}&Limit={PAGE}&SearchTerm={e}"))?;
                (
                    items(&a, &["Items"]).iter().map(|a| jelly_list(a, "album")).collect(),
                    items(&t, &["Items"]).iter().map(jelly_track).collect(),
                )
            }
        };
        let next = (tracks.len() == PAGE).then(|| (at + PAGE).to_string());
        Ok(Listing { lists, tracks, next })
    }

    /// `album:ID`, `playlist:ID` ou `star:`.
    fn list(&self, id: &str) -> Result<Vec<RemoteTrack>> {
        let (kind, id) = id.split_once(':').ok_or("liste inconnue")?;
        let e = enc(id, false);
        Ok(match self {
            Self::Subsonic { .. } => {
                let (method, path) = match kind {
                    "album" => ("getAlbum", ["album", "song"]),
                    "playlist" => ("getPlaylist", ["playlist", "entry"]),
                    _ => ("getStarred2", ["starred2", "song"]),
                };
                let v = self.sub(method, &if id.is_empty() { String::new() } else { format!("&id={e}") })?;
                items(&v, &path).iter().map(sub_track).collect()
            }
            Self::Jellyfin { base, user, auth, .. } => {
                let v = match kind {
                    "album" => self.jelly(&format!("{AUDIO}&ParentId={e}&SortBy=ParentIndexNumber,IndexNumber"))?,
                    // L'ordre choisi par l'utilisateur n'est rendu que par cette adresse.
                    "playlist" => json_reply(
                        agent()
                            .get(format!("{base}/Playlists/{e}/Items?userId={user}&Fields=Genres,MediaSources"))
                            .header("Authorization", auth)
                            .call()
                            .map_err(unreachable)?,
                    )?,
                    _ => self.jelly(&format!("{AUDIO}&Filters=IsFavorite&SortBy=SortName"))?,
                };
                items(&v, &["Items"]).iter().map(jelly_track).collect()
            }
        })
    }
}

impl MusicSourceProvider for Client {
    fn account(&self) -> Result<String> {
        match self {
            Self::Subsonic { who, .. } | Self::Jellyfin { who, .. } => Ok(who.clone()),
        }
    }

    fn browse(&self, b: &Browse) -> Result<Listing> {
        let at = b.cursor.as_deref().and_then(|c| c.parse().ok()).unwrap_or(0);
        match &b.list {
            Some(l) => Ok(Listing { tracks: self.list(l)?, ..Default::default() }),
            None if b.text.is_empty() => self.home(),
            None => self.search(&b.text, at),
        }
    }

    fn cover(&self, reference: &str) -> Result<Vec<u8>> {
        let e = enc(reference, false);
        let r = match self {
            Self::Subsonic { base, auth, .. } => {
                agent().get(format!("{base}/rest/getCoverArt.view?{auth}&id={e}&size=300"))
            }
            Self::Jellyfin { base, auth, .. } => {
                agent().get(format!("{base}/Items/{e}/Images/Primary?maxWidth=300")).header("Authorization", auth)
            }
        };
        let mut r = r.call().map_err(unreachable)?;
        if r.status().as_u16() != 200 {
            return Err(http_error(r.status().as_u16()));
        }
        http::body(&mut r)
    }

    /// Fichier d'origine, sans réencodage par le serveur.
    fn open(&self, id: &str, from: u64) -> Result<Incoming> {
        let e = enc(id, false);
        match self {
            Self::Subsonic { base, auth, .. } => {
                http::file(&format!("{base}/rest/download.view?{auth}&id={e}"), None, from)
            }
            Self::Jellyfin { base, auth, .. } => http::file(&format!("{base}/Items/{e}/Download"), Some(auth), from),
        }
    }
}

const AUDIO: &str = "IncludeItemTypes=Audio&Fields=Genres,MediaSources";

fn list_kind(kind: &str) -> ListKind {
    if kind == "album" { ListKind::Album } else { ListKind::Playlist }
}

fn sub_list(v: &Value, kind: &str) -> RemoteList {
    let title = s(v, "name");
    RemoteList {
        id: format!("{kind}:{}", s(v, "id")),
        kind: list_kind(kind),
        title: if title.is_empty() { s(v, "title") } else { title },
        artist: s(v, "artist"),
        year: v["year"].as_i64(),
        tracks: v["songCount"].as_u64(),
        cover: s(v, "coverArt"),
        ..Default::default()
    }
}

fn sub_track(v: &Value) -> RemoteTrack {
    RemoteTrack {
        id: s(v, "id"),
        title: s(v, "title"),
        artist: s(v, "artist"),
        album: s(v, "album"),
        year: v["year"].as_i64(),
        genre: s(v, "genre"),
        duration: v["duration"].as_f64().unwrap_or(0.0),
        size: v["size"].as_u64(),
        format: ext(&s(v, "suffix")),
        cover: s(v, "coverArt"),
        ..Default::default()
    }
}

fn jelly_list(v: &Value, kind: &str) -> RemoteList {
    RemoteList {
        id: format!("{kind}:{}", s(v, "Id")),
        kind: list_kind(kind),
        title: s(v, "Name"),
        artist: s(v, "AlbumArtist"),
        year: v["ProductionYear"].as_i64(),
        tracks: v["ChildCount"].as_u64(),
        cover: if v["ImageTags"]["Primary"].is_string() { s(v, "Id") } else { String::new() },
        ..Default::default()
    }
}

fn jelly_track(v: &Value) -> RemoteTrack {
    let artists: Vec<&str> = items(v, &["Artists"]).iter().filter_map(Value::as_str).collect();
    let src = &v["MediaSources"][0];
    let container = s(src, "Container");
    RemoteTrack {
        id: s(v, "Id"),
        title: s(v, "Name"),
        artist: if artists.is_empty() { s(v, "AlbumArtist") } else { clean_text(&artists.join(", "), 300) },
        album: s(v, "Album"),
        year: v["ProductionYear"].as_i64(),
        genre: items(v, &["Genres"]).first().and_then(Value::as_str).map(|g| clean_text(g, 100)).unwrap_or_default(),
        // Durées en dixièmes de microseconde.
        duration: v["RunTimeTicks"].as_f64().unwrap_or(0.0) / 1e7,
        size: src["Size"].as_u64(),
        format: ext(if container.is_empty() { v["Container"].as_str().unwrap_or("") } else { &container }),
        // La pochette est souvent celle de l'album.
        cover: if v["ImageTags"]["Primary"].is_string() { s(v, "Id") } else { s(v, "AlbumId") },
        ..Default::default()
    }
}
