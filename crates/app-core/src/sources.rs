//! Serveur de musique personnel : Subsonic (Navidrome, Airsonic, Gonic, Ampache…) ou Jellyfin.
//!
//! L'application cherche, puis copie les morceaux choisis dans la bibliothèque. Rien n'est lu en flux
//! direct : un DJ ne doit pas dépendre du réseau pendant qu'il joue.

use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use md5::{Digest, Md5};
use opendeck_library::paths::sanitize_file_name;
use opendeck_library::validate::{MAX_AUDIO, clean_text};
use serde::Serialize;
use serde_json::{Value, json};

use crate::cloud::{check_url, enc, http_error};
use crate::config::{ServerKind, ServerPrefs};
use crate::{App, Event, JobCtx, Result, text};

const PAGE: usize = 100;
const MAX_REPLY: u64 = 32 << 20;
const MAX_FETCH: usize = 500;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: Option<i64>,
    pub genre: String,
    pub duration: f64,
    pub size: Option<u64>,
    /// Extension annoncée ; le contenu reste vérifié à l'arrivée.
    pub format: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAlbum {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<i64>,
    pub tracks: u64,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .max_redirects(0)
        .user_agent("OpenDeckPro")
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

/// L'adresse contient un jeton d'accès : le détail d'une erreur réseau n'est jamais recopié.
fn unreachable(_: ureq::Error) -> String {
    "le serveur ne répond pas : vérifiez l'adresse et qu'il est allumé".into()
}

fn s(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::String(s) => clean_text(s, 300),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn items<'a>(v: &'a Value, path: &[&str]) -> &'a [Value] {
    path.iter().fold(v, |v, k| &v[*k]).as_array().map_or(&[], Vec::as_slice)
}

/// Extension sûre pour un nom de fichier : lettres et chiffres, courte.
fn ext(e: &str) -> String {
    let e: String = e.split(',').next().unwrap_or("").chars().filter(char::is_ascii_alphanumeric).take(5).collect();
    match e.to_ascii_lowercase().as_str() {
        // Jellyfin nomme le conteneur, pas l'extension usuelle.
        "mov" | "mp4" => "m4a".into(),
        "" => "mp3".into(),
        x => x.into(),
    }
}

enum Client {
    Subsonic { base: String, auth: String },
    Jellyfin { base: String, user: String, auth: String },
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
    let mut b = vec![];
    r.body_mut().with_config().limit(MAX_REPLY).reader().read_to_end(&mut b).map_err(text)?;
    serde_json::from_slice(&b).map_err(|_| "cette adresse ne répond pas comme un serveur de musique".into())
}

impl Client {
    fn new(p: &ServerPrefs, pass: &str) -> Result<Self> {
        check_url(&p.url)?;
        let base = p.url.trim_end_matches('/').to_string();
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
                Ok(Self::Subsonic { base, auth })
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
                Ok(Self::Jellyfin { base, user, auth: format!("{JELLY}, Token=\"{token}\"") })
            }
        }
    }

    fn sub(&self, method: &str, query: &str) -> Result<Value> {
        let Self::Subsonic { base, auth } = self else { return Err("serveur inattendu".into()) };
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
        let Self::Jellyfin { base, user, auth } = self else { return Err("serveur inattendu".into()) };
        json_reply(
            agent()
                .get(format!("{base}/Users/{user}/Items?Recursive=true&{query}"))
                .header("Authorization", auth)
                .call()
                .map_err(unreachable)?,
        )
    }

    /// Sans texte : les derniers albums ajoutés.
    fn search(&self, q: &str) -> Result<(Vec<RemoteAlbum>, Vec<RemoteTrack>)> {
        let e = enc(q, false);
        Ok(match (self, q.is_empty()) {
            (Self::Subsonic { .. }, true) => {
                let v = self.sub("getAlbumList2", "&type=newest&size=60")?;
                (items(&v, &["albumList2", "album"]).iter().map(sub_album).collect(), vec![])
            }
            (Self::Subsonic { .. }, false) => {
                let v = self.sub("search3", &format!("&query={e}&artistCount=0&albumCount=40&songCount={PAGE}"))?;
                (
                    items(&v, &["searchResult3", "album"]).iter().map(sub_album).collect(),
                    items(&v, &["searchResult3", "song"]).iter().map(sub_track).collect(),
                )
            }
            (Self::Jellyfin { .. }, true) => {
                let v = self.jelly("IncludeItemTypes=MusicAlbum&SortBy=DateCreated&SortOrder=Descending&Limit=60")?;
                (items(&v, &["Items"]).iter().map(jelly_album).collect(), vec![])
            }
            (Self::Jellyfin { .. }, false) => {
                let a = self.jelly(&format!("IncludeItemTypes=MusicAlbum&Limit=40&SearchTerm={e}"))?;
                let t = self
                    .jelly(&format!("IncludeItemTypes=Audio&Limit={PAGE}&Fields=Genres,MediaSources&SearchTerm={e}"))?;
                (
                    items(&a, &["Items"]).iter().map(jelly_album).collect(),
                    items(&t, &["Items"]).iter().map(jelly_track).collect(),
                )
            }
        })
    }

    fn album(&self, id: &str) -> Result<Vec<RemoteTrack>> {
        let e = enc(id, false);
        Ok(match self {
            Self::Subsonic { .. } => {
                let v = self.sub("getAlbum", &format!("&id={e}"))?;
                items(&v, &["album", "song"]).iter().map(sub_track).collect()
            }
            Self::Jellyfin { .. } => {
                let v = self.jelly(&format!(
                    "IncludeItemTypes=Audio&ParentId={e}&SortBy=ParentIndexNumber,IndexNumber&Fields=Genres,MediaSources"
                ))?;
                items(&v, &["Items"]).iter().map(jelly_track).collect()
            }
        })
    }

    /// Copie le fichier d'origine, sans réencodage par le serveur.
    fn download(&self, id: &str, to: &std::path::Path, ctx: &JobCtx) -> Result<()> {
        let e = enc(id, false);
        let r = match self {
            Self::Subsonic { base, auth } => agent().get(format!("{base}/rest/download.view?{auth}&id={e}")),
            Self::Jellyfin { base, auth, .. } => {
                agent().get(format!("{base}/Items/{e}/Download")).header("Authorization", auth)
            }
        };
        let mut r = r.call().map_err(unreachable)?;
        if r.status().as_u16() != 200 {
            return Err(http_error(r.status().as_u16()));
        }
        let mut body = r.body_mut().with_config().limit(MAX_AUDIO).reader();
        let mut f = std::fs::File::create(to).map_err(text)?;
        let mut buf = vec![0u8; 1 << 16];
        loop {
            if ctx.cancelled() {
                return Err("copie annulée".into());
            }
            match body.read(&mut buf).map_err(|_| "la copie a été interrompue".to_string())? {
                0 => return std::io::Write::flush(&mut f).map_err(text),
                n => std::io::Write::write_all(&mut f, &buf[..n]).map_err(text)?,
            }
        }
    }
}

fn sub_album(v: &Value) -> RemoteAlbum {
    let title = s(v, "name");
    RemoteAlbum {
        id: s(v, "id"),
        title: if title.is_empty() { s(v, "title") } else { title },
        artist: s(v, "artist"),
        year: v["year"].as_i64(),
        tracks: v["songCount"].as_u64().unwrap_or(0),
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
    }
}

fn jelly_album(v: &Value) -> RemoteAlbum {
    RemoteAlbum {
        id: s(v, "Id"),
        title: s(v, "Name"),
        artist: s(v, "AlbumArtist"),
        year: v["ProductionYear"].as_i64(),
        tracks: v["ChildCount"].as_u64().unwrap_or(0),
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
    }
}

/// Morceau demandé par l'interface. Le nom ne sert qu'à nommer le fichier, il est nettoyé.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Wanted {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub format: String,
}

impl App {
    fn server(&self) -> Result<Client> {
        let p = self.settings.read().server.clone();
        let pass = self.secrets.get("server").ok_or_else(|| {
            self.tr("Saisissez le mot de passe du serveur.", "Enter the server password.").to_string()
        })?;
        Client::new(&p, &pass)
    }

    pub fn server_search(&self, q: &str) -> Result<Value> {
        let (albums, tracks) = self.server()?.search(clean_text(q, 200).as_str())?;
        Ok(json!({ "albums": albums, "tracks": tracks }))
    }

    pub fn server_album(&self, id: &str) -> Result<Value> {
        Ok(json!(self.server()?.album(id)?))
    }

    /// Copie les morceaux choisis dans « Serveur » puis les importe.
    pub fn server_fetch(self: &Arc<Self>, wanted: Vec<Wanted>) -> Result<u64> {
        if wanted.is_empty() || wanted.len() > MAX_FETCH {
            return Err(format!("choisissez de 1 à {MAX_FETCH} morceaux"));
        }
        let client = self.server()?;
        let app = self.clone();
        let label = self.tr("Copie depuis le serveur", "Copying from the server").to_string();
        self.jobs.spawn(&self.bus, "server", label, move |ctx| {
            let dir = app.paths.music.join("Serveur");
            std::fs::create_dir_all(&dir).map_err(text)?;
            let mut got: Vec<PathBuf> = vec![];
            let mut failed: Vec<String> = vec![];
            for (i, w) in wanted.iter().enumerate() {
                if ctx.cancelled() {
                    break;
                }
                ctx.steps(i, wanted.len());
                let who = clean_text(&w.artist, 120);
                let what = clean_text(&w.title, 160);
                let name = if who.is_empty() { what } else { format!("{who} - {what}") };
                let name = sanitize_file_name(&format!("{name}.{}", ext(&w.format)));
                let tmp = dir.join(format!(".copie-{i}"));
                // Même contrôle qu'un fichier reçu par le téléphone : contenu réel, nom à plat, sans écraser.
                let r = client
                    .download(&w.id, &tmp, ctx)
                    .and_then(|()| crate::portal::accept(&tmp, &dir, &name, MAX_AUDIO));
                let _ = std::fs::remove_file(&tmp);
                match r {
                    Ok(p) => got.extend(p),
                    Err(e) => failed.push(format!("{name} : {e}")),
                }
            }
            app.import_quietly(&got, "serveur");
            app.bus.emit(&Event::Library);
            if got.is_empty() && ctx.cancelled() {
                return Err("copie annulée".into());
            }
            if got.is_empty()
                && let Some(e) = failed.first()
            {
                return Err(e.clone());
            }
            Ok(json!({ "received": got.len(), "failed": failed }))
        })
    }
}
