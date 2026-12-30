//! Sources musicales : un même contrat pour les serveurs personnels et les services de musique.
//!
//! Deux familles. Les serveurs personnels (Subsonic, Navidrome, Jellyfin, WebDAV) donnent leurs fichiers :
//! ils se chargent sur les decks comme des morceaux locaux. Spotify, Deezer et SoundCloud interdisent de
//! mixer leur audio : seules leurs listes sont lues, puis rapprochées des fichiers de la bibliothèque.
//! Conditions vérifiées le 30 décembre 2026, détail dans `docs/SOURCES.md`.

mod dav;
mod deezer;
mod flow;
pub(crate) mod http;
pub mod oauth;
mod server;
mod soundcloud;
mod spotify;
mod sync;

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use opendeck_engine::decode::StreamingLoad;
use opendeck_library::matching::Index;
use opendeck_library::model::Track;
use opendeck_library::paths::sanitize_file_name;
use opendeck_library::remote::{Announced, Origin};
use opendeck_library::validate::{MAX_AUDIO, clean_text};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::{Lang, Paths, ServerKind};
use crate::{App, Event, JobCtx, Level, Result, text};

pub(crate) use flow::Flow;

const MAX_FETCH: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceId {
    /// Subsonic, Navidrome ou Jellyfin.
    Server,
    Webdav,
    Spotify,
    Deezer,
    Soundcloud,
}

impl SourceId {
    pub const ALL: [Self; 5] = [Self::Server, Self::Webdav, Self::Spotify, Self::Deezer, Self::Soundcloud];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Webdav => "webdav",
            Self::Spotify => "spotify",
            Self::Deezer => "deezer",
            Self::Soundcloud => "soundcloud",
        }
    }

    fn capability(self) -> Capability {
        match self {
            Self::Server | Self::Webdav => Capability::Full,
            Self::Deezer => Capability::ListsAndClips,
            Self::Spotify | Self::Soundcloud => Capability::Lists,
        }
    }

    /// Jeton de connexion gardé dans le trousseau, pour les services à compte.
    fn token(self) -> Option<&'static str> {
        match self {
            Self::Spotify => Some("spotify-token"),
            Self::Soundcloud => Some("soundcloud-token"),
            _ => None,
        }
    }
}

/// Ce que la source permet réellement, affiché tel quel dans l'interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    /// Fichiers complets, toutes les fonctions du deck.
    Full,
    /// Listes, rapprochées des fichiers locaux.
    Lists,
    /// Listes, plus un extrait de 30 secondes au casque.
    ListsAndClips,
}

#[derive(Clone, Debug, Default, Serialize)]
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
    /// Extension annoncée ; le contenu reste vérifié à l'arrivée. Vide pour un service sans fichier.
    pub format: String,
    /// Page du morceau chez le service.
    pub link: String,
    /// Référence de pochette, à passer à [`App::source_cover`].
    pub cover: String,
    /// Un extrait est proposé.
    pub clip: bool,
    /// Fichier de la bibliothèque reconnu comme le même morceau.
    pub local: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ListKind {
    #[default]
    Playlist,
    Album,
    Folder,
    /// Titres aimés.
    Likes,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteList {
    pub id: String,
    pub kind: ListKind,
    pub title: String,
    pub artist: String,
    pub year: Option<i64>,
    pub tracks: Option<u64>,
    pub link: String,
    pub cover: String,
    /// Date de la dernière synchronisation avec une playlist locale.
    pub synced: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub lists: Vec<RemoteList>,
    pub tracks: Vec<RemoteTrack>,
    /// À redonner pour obtenir la suite.
    pub next: Option<String>,
}

/// Accueil (rien), contenu d'une liste, ou recherche.
#[derive(Clone, Debug, Default)]
pub struct Browse {
    pub list: Option<String>,
    pub text: String,
    pub cursor: Option<String>,
}

/// Fichier qui arrive, à partir de l'octet `from`.
pub struct Incoming {
    pub body: Box<dyn Read + Send>,
    pub from: u64,
    pub total: Option<u64>,
}

/// Contrat commun à toutes les sources.
pub trait MusicSourceProvider: Send + Sync {
    /// Compte et adresse : un identifiant de morceau ne vaut que pour eux.
    fn account(&self) -> Result<String>;

    fn browse(&self, b: &Browse) -> Result<Listing>;

    /// Image désignée par le champ `cover` d'un morceau ou d'une liste.
    fn cover(&self, reference: &str) -> Result<Vec<u8>>;

    /// Fichier d'origine à partir d'un octet. Refusé par défaut : un service dont les conditions
    /// interdisent le mixage n'a aucun moyen d'atteindre un deck.
    fn open(&self, _id: &str, _from: u64) -> Result<Incoming> {
        Err("ce service ne donne pas ses morceaux aux logiciels de mixage".into())
    }

    /// Extrait officiel, gardé en mémoire le temps de l'écoute.
    fn clip(&self, _id: &str) -> Result<Vec<u8>> {
        Err("ce service ne propose pas d'extrait".into())
    }
}

/// Morceau désigné par l'interface. Les textes servent à nommer et à afficher, ils sont nettoyés.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Wanted {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<i32>,
    pub duration: f64,
    pub format: String,
    pub link: String,
}

/// Adresses des services. Seuls les essais automatiques les remplacent, par des serveurs locaux.
#[derive(Clone, Debug)]
pub struct Endpoints {
    /// LRCLIB, base libre de paroles ; elle peut aussi être hébergée chez soi.
    pub lyrics_api: String,
    pub spotify_api: String,
    pub spotify_login: String,
    pub deezer_api: String,
    pub soundcloud_api: String,
    pub soundcloud_login: String,
    /// Port local de retour après la connexion ; 0 en choisit un libre.
    pub callback_port: u16,
    /// Domaines des pochettes et extraits, sous-domaines compris.
    pub media: Vec<String>,
    /// Ouvre réellement le navigateur.
    pub browser: bool,
}

/// Port inscrit dans les adresses de retour que l'utilisateur enregistre chez Spotify et SoundCloud.
pub const CALLBACK_PORT: u16 = 18_457;

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            lyrics_api: "https://lrclib.net".into(),
            spotify_api: "https://api.spotify.com/v1".into(),
            spotify_login: "https://accounts.spotify.com".into(),
            deezer_api: "https://api.deezer.com".into(),
            soundcloud_api: "https://api.soundcloud.com".into(),
            soundcloud_login: "https://secure.soundcloud.com".into(),
            callback_port: CALLBACK_PORT,
            media: ["scdn.co", "spotifycdn.com", "dzcdn.net", "sndcdn.com"].map(String::from).to_vec(),
            browser: true,
        }
    }
}

/// Pages que l'application peut ouvrir dans le navigateur, sous-domaines compris.
const PAGES: [&str; 7] =
    ["spotify.com", "deezer.com", "soundcloud.com", "bandcamp.com", "beatport.com", "qobuz.com", "github.com"];

type Cached = (String, Arc<dyn MusicSourceProvider>);

pub(crate) struct Sources {
    endpoints: RwLock<Endpoints>,
    providers: Mutex<HashMap<SourceId, Cached>>,
    /// Nom affiché du compte connecté.
    accounts: Mutex<HashMap<String, String>>,
    index: Mutex<Option<Arc<Index>>>,
    pub(crate) flow: Flow,
}

impl Sources {
    pub fn new(p: &Paths, lib: &opendeck_library::Library) -> Self {
        Self {
            endpoints: RwLock::default(),
            providers: Mutex::default(),
            accounts: Mutex::new(lib.setting("sourceAccounts").ok().flatten().unwrap_or_default()),
            index: Mutex::default(),
            flow: Flow::new(p.cache.join("flux")),
        }
    }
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

/// Champ texte ou nombre d'une réponse, nettoyé.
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

/// Numéro de profil tiré de ce que l'utilisateur a collé, sinon rien.
pub(crate) fn deezer_profile(text: &str) -> String {
    ["profile", "user"].iter().find_map(|k| deezer::number(text, k)).unwrap_or_default()
}

/// Adresse HTTPS d'un des domaines donnés, sous-domaines compris.
fn on_domain(url: &str, domains: &[impl AsRef<str>]) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\')
        && domains
            .iter()
            .map(AsRef::as_ref)
            .any(|d| host.strip_suffix(d).is_some_and(|h| h.is_empty() || h.ends_with('.')))
}

/// Lien affichable et ouvrable, sinon rien.
fn page(url: &str) -> String {
    if on_domain(url, &PAGES) { clean_text(url, 500) } else { String::new() }
}

/// Image ou extrait public d'un service, sans jamais y joindre de jeton.
fn media(url: &str, allowed: &[String], max: u64) -> Result<Vec<u8>> {
    if !on_domain(url, allowed) && !allowed.iter().any(|a| a.starts_with("http://127.0.0.1:") && url.starts_with(a)) {
        return Err("adresse de média refusée".into());
    }
    let mut r = http::agent().get(url).call().map_err(|_| "le média ne répond pas".to_string())?;
    if r.status().as_u16() != 200 {
        return Err("média introuvable".into());
    }
    let mut b = vec![];
    r.body_mut().with_config().limit(max).reader().read_to_end(&mut b).map_err(text)?;
    Ok(b)
}

impl App {
    /// Remplace les adresses des services (essais automatiques uniquement).
    #[doc(hidden)]
    pub fn set_source_endpoints(&self, e: Endpoints) {
        *self.sources.endpoints.write() = e;
        self.sources.providers.lock().clear();
    }

    pub(crate) fn endpoints(&self) -> Endpoints {
        self.sources.endpoints.read().clone()
    }

    /// Source prête à répondre, ou ce qu'il manque pour qu'elle le soit.
    fn provider(self: &Arc<Self>, id: SourceId) -> Result<Arc<dyn MusicSourceProvider>> {
        let p = self.settings.read().clone();
        let e = self.endpoints();
        let secret = |n: &str| {
            self.secrets.get(n).ok_or_else(|| {
                self.tr("Saisissez le mot de passe du serveur.", "Enter the server password.").to_string()
            })
        };
        // Un réglage changé demande une nouvelle connexion ; un mot de passe changé aussi, voir `set_secret`.
        let key = match id {
            SourceId::Server => format!("{:?}", p.server),
            SourceId::Webdav => format!("{}\0{}", p.sources.dav_url, p.sources.dav_user),
            SourceId::Spotify => p.sources.spotify_client.clone(),
            SourceId::Soundcloud => p.sources.soundcloud_client.clone(),
            SourceId::Deezer => p.sources.deezer_profile.clone(),
        };
        let key = format!("{key}{:?}", p.lang);
        if let Some((k, c)) = self.sources.providers.lock().get(&id)
            && *k == key
        {
            return Ok(c.clone());
        }
        let made: Arc<dyn MusicSourceProvider> = match id {
            SourceId::Server => Arc::new(server::Client::new(&p.server, &secret("server")?)?),
            SourceId::Webdav => Arc::new(dav::Dav::new(&p.sources.dav_url, &p.sources.dav_user, &secret("dav")?)?),
            SourceId::Spotify => Arc::new(spotify::Spotify::new(self.session(id)?, &e)),
            SourceId::Soundcloud => Arc::new(soundcloud::Soundcloud::new(self.session(id)?, &e)),
            SourceId::Deezer if !p.sources.deezer => {
                return Err(self.tr("Activez Deezer dans les sources.", "Turn Deezer on in sources.").into());
            }
            SourceId::Deezer => Arc::new(deezer::Deezer::new(&p.sources.deezer_profile, p.lang, &e)),
        };
        self.sources.providers.lock().insert(id, (key, made.clone()));
        Ok(made)
    }

    /// Une connexion refusée n'est pas gardée : la prochaine demande recommence depuis le début.
    fn ask<T>(self: &Arc<Self>, id: SourceId, f: impl FnOnce(&dyn MusicSourceProvider) -> Result<T>) -> Result<T> {
        let r = f(&*self.provider(id)?);
        if r.is_err() && id.capability() == Capability::Full {
            self.sources.providers.lock().remove(&id);
        }
        r
    }

    fn configured(&self, id: SourceId) -> bool {
        let p = self.settings.read();
        match id {
            SourceId::Server => p.server.kind != ServerKind::Off && !p.server.url.is_empty(),
            SourceId::Webdav => !p.sources.dav_url.is_empty(),
            SourceId::Deezer => p.sources.deezer,
            SourceId::Spotify => !p.sources.spotify_client.is_empty() && self.secrets.get("spotify-token").is_some(),
            SourceId::Soundcloud => {
                !p.sources.soundcloud_client.is_empty() && self.secrets.get("soundcloud-token").is_some()
            }
        }
    }

    /// État de chaque source, sans aucun appel réseau.
    pub fn sources_view(&self) -> Value {
        let names = self.sources.accounts.lock().clone();
        let (server, dav) = {
            let p = self.settings.read();
            (p.server.user.clone(), p.sources.dav_user.clone())
        };
        let port = self.sources.endpoints.read().callback_port;
        json!(SourceId::ALL.map(|id| {
            let ready = self.configured(id);
            let account = match id {
                SourceId::Server => Some(server.clone()),
                SourceId::Webdav => Some(dav.clone()),
                _ => names.get(id.as_str()).cloned(),
            };
            json!({ "id": id, "ready": ready, "capability": id.capability(),
                "account": account.filter(|a| ready && !a.is_empty()),
                "callback": id.token().map(|_| oauth::callback(port)) })
        }))
    }

    /// Rapprochement avec la bibliothèque, réindexée seulement si elle a changé.
    fn index(&self) -> Result<Arc<Index>> {
        let mut g = self.sources.index.lock();
        if let Some(i) = g.as_ref().filter(|i| i.stamp == self.lib.stamp()) {
            return Ok(i.clone());
        }
        let i = Arc::new(self.lib.match_index().map_err(text)?);
        *g = Some(i.clone());
        Ok(i)
    }

    /// Fichier local de chaque morceau : reconnu par son titre, ou déjà joué depuis ce serveur.
    fn with_local(&self, id: SourceId, account: &str, l: &mut [RemoteTrack]) -> Result<()> {
        if l.is_empty() {
            return Ok(());
        }
        let index = self.index()?;
        let known = match id.capability() {
            Capability::Full => self.lib.remote_known(id.as_str(), account).map_err(text)?,
            _ => HashMap::new(),
        };
        for t in l {
            t.local = known.get(&t.id).copied().or_else(|| index.find(&t.title, &t.artist, Some(t.duration)));
        }
        Ok(())
    }

    pub fn source_browse(self: &Arc<Self>, id: SourceId, b: Browse) -> Result<Listing> {
        let b = Browse { text: clean_text(&b.text, 200), ..b };
        let own = id.capability() == Capability::Full;
        let (account, mut l) = self.ask(id, |p| Ok((if own { p.account()? } else { String::new() }, p.browse(&b)?)))?;
        self.with_local(id, &account, &mut l.tracks)?;
        let synced = self.lib.linked_lists(id.as_str()).map_err(text)?;
        l.lists.iter_mut().for_each(|x| x.synced = synced.get(&x.id).copied());
        Ok(l)
    }

    pub fn source_match(self: &Arc<Self>, id: SourceId, shown: &[Wanted]) -> Result<Vec<Option<i64>>> {
        let account = if id.capability() == Capability::Full { self.provider(id)?.account()? } else { String::new() };
        let mut v: Vec<RemoteTrack> = shown
            .iter()
            .map(|w| RemoteTrack {
                id: w.id.clone(),
                title: w.title.clone(),
                artist: w.artist.clone(),
                duration: w.duration,
                ..Default::default()
            })
            .collect();
        self.with_local(id, &account, &mut v)?;
        Ok(v.into_iter().map(|t| t.local).collect())
    }

    pub fn source_cover(self: &Arc<Self>, id: SourceId, reference: &str) -> Result<Vec<u8>> {
        self.provider(id)?.cover(reference)
    }

    // --- Serveurs personnels : lecture directe -----------------------------------------------------------

    /// Fiche d'un morceau de serveur, sans rien télécharger.
    fn remote_row(&self, id: SourceId, account: &str, w: &Wanted) -> Result<i64> {
        if id.capability() != Capability::Full || w.id.is_empty() || w.id.len() > 1_000 {
            return Err("ce morceau ne peut pas être chargé depuis cette source".into());
        }
        let o = Origin { source: id.as_str().into(), account: account.into(), id: w.id.clone() };
        let hash = Sha256::digest(format!("{}\0{}\0{}", o.source, o.account, o.id).as_bytes());
        let name: String = hash.iter().take(16).map(|b| format!("{b:02x}")).collect();
        let a = Announced {
            title: w.title.clone(),
            artist: w.artist.clone(),
            album: w.album.clone(),
            genre: w.genre.clone(),
            year: w.year,
            duration: w.duration,
        };
        let path = self.sources.flow.dir().join(format!("{name}.{}", ext(&w.format)));
        self.lib.remote_track(&o, &a, &path).map_err(text)
    }

    /// Charge un morceau d'un serveur : il joue pendant qu'il arrive.
    pub fn source_load(self: &Arc<Self>, id: SourceId, w: &Wanted, deck: usize, play: bool) -> Result<()> {
        let account = self.provider(id)?.account()?;
        let track = self.remote_row(id, &account, w)?;
        self.bus.emit(&Event::Library);
        self.load_track(deck, track, play)
    }

    /// Range des morceaux de serveur dans la bibliothèque, et dans une playlist, sans les copier.
    pub fn source_add(self: &Arc<Self>, id: SourceId, tracks: &[Wanted], crate_id: Option<i64>) -> Result<Vec<i64>> {
        if tracks.is_empty() || tracks.len() > MAX_FETCH {
            return Err(format!("choisissez de 1 à {MAX_FETCH} morceaux"));
        }
        let account = self.provider(id)?.account()?;
        let ids = tracks.iter().map(|w| self.remote_row(id, &account, w)).collect::<Result<Vec<_>>>()?;
        if let Some(c) = crate_id {
            self.lib.crate_add(c, &ids).map_err(text)?;
        }
        self.bus.emit(&Event::Library);
        Ok(ids)
    }

    /// Audio d'un morceau : fichier local, copie en cache, ou serveur lu pendant la réception.
    /// Le second résultat est faux tant que le fichier n'est pas entier sur le disque.
    pub(crate) fn open_audio(self: &Arc<Self>, t: &Track) -> Result<(StreamingLoad, bool)> {
        let rate = self.engine.sample_rate();
        Ok(match self.receive(t)? {
            None => (opendeck_engine::decode::stream_load(Path::new(&t.path), rate).map_err(text)?, true),
            Some(live) => (live.load(t.duration, rate).map_err(text)?, false),
        })
    }

    /// Fichier entier d'un morceau, demandé au serveur et attendu s'il n'est pas en cache.
    pub(crate) fn whole_file(self: &Arc<Self>, t: &Track) -> Result<PathBuf> {
        if let Some(live) = self.receive(t)? {
            live.wait()?;
        }
        Ok(PathBuf::from(&t.path))
    }

    /// Lance la réception d'un morceau de serveur. Rien : le fichier est déjà sur le disque.
    fn receive(self: &Arc<Self>, t: &Track) -> Result<Option<Arc<flow::Live>>> {
        let path = Path::new(&t.path);
        if path.is_file() {
            self.sources.flow.touch(path);
            return Ok(None);
        }
        let Some(origin) = self.lib.origin(t.id).map_err(text)? else {
            let _ = self.lib.check_missing();
            self.bus.emit(&Event::Library);
            return Err(self
                .tr("Fichier introuvable. Utilisez « Relocaliser ».", "File not found. Use “Relocate”.")
                .into());
        };
        let id = SourceId::ALL.into_iter().find(|s| s.as_str() == origin.source).ok_or("source inconnue")?;
        let (app, track) = (self.clone(), t.id);
        let on_deck = self.deck_paths();
        let live = self.sources.flow.start(path, &on_deck, move |live| {
            let open = |from: u64| {
                let p = app.provider(id)?;
                if p.account()? != origin.account {
                    return Err(app
                        .tr(
                            "Ce morceau vient d'un autre compte ou d'un autre serveur.",
                            "This track comes from another account or server.",
                        )
                        .to_string());
                }
                p.open(&origin.id, from)
            };
            match live.receive(&open) {
                Ok(()) => app.remote_ready(track, &live.file),
                Err(e) if live.cancelled() => tracing::debug!(error = %e, "réception abandonnée"),
                Err(e) => app.toast(Level::Error, e),
            }
        })?;
        Ok(Some(live))
    }

    /// Reçoit les morceaux de serveur de ces playlists. Le cache reste entier tant que le résultat existe.
    pub(crate) fn fetch_crates(self: &Arc<Self>, crates: &[i64], cancel: &AtomicBool) -> Result<flow::Hold> {
        let hold = self.sources.flow.hold();
        for c in crates {
            for t in self.crate_tracks(Some(*c))?.iter().filter(|t| !Path::new(&t.path).is_file()) {
                if cancel.load(Ordering::Relaxed) {
                    return Err("copie annulée".into());
                }
                // Un fichier local introuvable est signalé par l'export lui-même.
                if self.lib.origin(t.id).map_err(text)?.is_some() {
                    self.whole_file(t).map_err(|e| format!("{} : {e}", t.display()))?;
                }
            }
        }
        Ok(hold)
    }

    fn deck_paths(&self) -> Vec<PathBuf> {
        self.decks.lock().iter().filter_map(|d| d.track.as_ref().map(|t| PathBuf::from(&t.path))).collect()
    }

    /// Le fichier est entier : analyse et stems deviennent possibles.
    fn remote_ready(self: &Arc<Self>, track: i64, path: &Path) {
        match self.lib.remote_arrived(track, path) {
            Ok(todo) => {
                if todo {
                    self.analyze_tracks(&[track], opendeck_analyzer::queue::Priority::Urgent);
                }
                self.refresh_decks(track);
                let auto = self.settings.read().stems.auto;
                let decks: Vec<usize> = {
                    let g = self.decks.lock();
                    (0..g.len()).filter(|d| g[*d].track.as_ref().is_some_and(|t| t.id == track)).collect()
                };
                decks.into_iter().for_each(|d| self.stems_on_load(d, track, auto));
                self.bus.emit(&Event::Library);
            }
            Err(e) => {
                let _ = std::fs::remove_file(path);
                self.toast(Level::Error, text(e));
            }
        }
        let mb = self.settings.read().sources.cache_mb;
        self.sources.flow.purge(mb << 20, &self.deck_paths());
    }

    /// Copie définitive des morceaux choisis dans « Serveur », puis import.
    pub fn source_fetch(self: &Arc<Self>, id: SourceId, wanted: Vec<Wanted>) -> Result<u64> {
        if wanted.is_empty() || wanted.len() > MAX_FETCH {
            return Err(format!("choisissez de 1 à {MAX_FETCH} morceaux"));
        }
        if id.capability() != Capability::Full {
            return Err("ce service ne donne pas ses fichiers".into());
        }
        let app = self.clone();
        let label = self.tr("Copie depuis le serveur", "Copying from the server").to_string();
        self.jobs.spawn(&self.bus, "server", label, move |ctx| {
            let client = app.provider(id)?;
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
                let r =
                    copy(&*client, &w.id, &tmp, ctx).and_then(|()| crate::portal::accept(&tmp, &dir, &name, MAX_AUDIO));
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

    /// Extrait officiel de 30 secondes, au casque seulement et jamais écrit sur le disque.
    pub fn source_clip(self: &Arc<Self>, id: SourceId, track: &str) -> Result<()> {
        let clip = self.ask(id, |p| p.clip(track))?;
        let load = opendeck_engine::decode::stream_load_live(
            move || opendeck_engine::decode::Decoder::open_stream(Box::new(std::io::Cursor::new(clip)), "mp3"),
            Some(30.0),
            self.engine.sample_rate(),
        )
        .map_err(text)?;
        self.preview_stream(json!(format!("{}:{track}", id.as_str())), load, 0.0)
    }

    /// Ouvre une page connue dans le navigateur de l'utilisateur, à sa demande.
    pub fn open_link(&self, url: &str) -> Result<()> {
        if !on_domain(url, &PAGES) {
            return Err("adresse refusée".into());
        }
        self.browse_to(url)
    }

    fn browse_to(&self, url: &str) -> Result<()> {
        if !self.sources.endpoints.read().browser {
            return Ok(());
        }
        open::that_detached(url)
            .map_err(|_| self.tr("Impossible d'ouvrir le navigateur.", "Could not open the browser.").to_string())
    }

    /// Enregistre un secret saisi par l'utilisateur : les connexions ouvertes avec l'ancien sont oubliées.
    pub(crate) fn set_secret(&self, name: &str, value: &str) -> Result<bool> {
        if !crate::secrets::NAMES.contains(&name) {
            return Err("secret inconnu".into());
        }
        let kept = self.secrets.set(name, value)?;
        self.sources.providers.lock().clear();
        Ok(kept)
    }

    pub(crate) fn trim_source_cache(&self, mb: u64) {
        self.sources.flow.purge(mb << 20, &self.deck_paths());
    }
}

fn copy(p: &dyn MusicSourceProvider, id: &str, to: &Path, ctx: &JobCtx) -> Result<()> {
    let mut r = p.open(id, 0)?;
    let mut f = std::fs::File::create(to).map_err(text)?;
    let mut buf = vec![0u8; 1 << 16];
    let mut n = 0;
    loop {
        if ctx.cancelled() {
            return Err("copie annulée".into());
        }
        match r.body.read(&mut buf).map_err(|_| "la copie a été interrompue".to_string())? {
            0 if r.total.is_some_and(|t| t != n) => return Err("la copie a été interrompue".into()),
            0 => return std::io::Write::flush(&mut f).map_err(text),
            k => {
                n += k as u64;
                if n > MAX_AUDIO {
                    return Err("fichier trop volumineux".into());
                }
                std::io::Write::write_all(&mut f, &buf[..k]).map_err(text)?;
            }
        }
    }
}

/// Durée d'attente avant d'abandonner un serveur muet pendant une réception.
const STALL: Duration = Duration::from_secs(20);

impl Lang {
    fn say(self, fr: &str, en: &str) -> String {
        match self {
            Self::Fr => fr.into(),
            Self::En => en.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_pages_open() {
        for (u, ok) in [
            ("https://open.spotify.com/track/1", true),
            ("https://spotify.com", true),
            ("https://spotify.com.pirate.net/", false),
            ("https://pirate.net/spotify.com", false),
            ("https://faux-spotify.com/", false),
            ("https://spotify.com@pirate.net/", false),
            ("http://open.spotify.com/", false),
            ("javascript:alert(1)", false),
            ("https://bandcamp.com/search?q=a b", false),
            ("file:///etc/passwd", false),
        ] {
            assert_eq!(on_domain(u, &PAGES), ok, "{u}");
        }
        assert_eq!(page("https://pirate.net/"), "");
        assert!(media("http://127.0.0.1:1/x", &["scdn.co".into()], 10).is_err());
    }

    #[test]
    fn extensions_are_safe() {
        assert_eq!((ext("mov,mp4,m4a"), ext(""), ext("../FLAC")), ("m4a".into(), "mp3".into(), "flac".into()));
    }
}
