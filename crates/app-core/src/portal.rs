//! Portail Wi-Fi : le téléphone envoie des morceaux ou pilote le mix, sans installer quoi que ce soit.
//!
//! Désactivé par défaut. Une fois ouvert il n'écoute que sur l'adresse locale, refuse toute adresse
//! publique, exige un jeton aléatoire présent dans le QR code et se ferme tout seul.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Path as Param, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::StreamExt;
use opendeck_library::paths::{safe_join, sanitize_file_name, unique_path};
use opendeck_library::validate::{check_audio, has_audio_extension};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

use crate::{App, Level, Result, text};

const PAGE: &str = include_str!("portal.html");
const REMOTE: &str = include_str!("remote.html");
const MAX_PARALLEL: usize = 4;

pub fn is_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local(),
        IpAddr::V6(v) => match v.to_ipv4_mapped() {
            Some(v4) => is_lan(IpAddr::V4(v4)),
            None => v.is_loopback() || v.is_unique_local() || v.is_unicast_link_local(),
        },
    }
}

/// Adresse de cette machine sur le réseau local. Aucun paquet n'est émis : `connect` en UDP ne fait
/// que choisir une route.
fn local_ip() -> Ipv4Addr {
    ["192.168.255.254:9", "10.255.255.254:9", "172.31.255.254:9"]
        .iter()
        .find_map(|a| {
            let s = UdpSocket::bind("0.0.0.0:0").ok()?;
            s.connect(a).ok()?;
            match s.local_addr().ok()?.ip() {
                IpAddr::V4(v) if v.is_private() => Some(v),
                _ => None,
            }
        })
        .unwrap_or(Ipv4Addr::LOCALHOST)
}

struct Shared {
    app: Weak<App>,
    token: String,
    until: Instant,
    /// Octets encore acceptés.
    left: Mutex<u64>,
    active: AtomicUsize,
    received: AtomicUsize,
    dir: PathBuf,
    /// Télécommande autorisée. Sinon le portail ne sait que recevoir des fichiers.
    remote: bool,
    seen: Mutex<Option<Instant>>,
}

pub struct Portal {
    url: String,
    qr: String,
    shared: Arc<Shared>,
    /// Arrête le serveur et ses connexions quand il est libéré.
    runtime: Option<tokio::runtime::Runtime>,
}

impl Portal {
    pub fn expired(&self) -> bool {
        Instant::now() >= self.shared.until
    }

    pub fn view(&self) -> Value {
        json!({ "url": self.url, "qr": self.qr, "received": self.shared.received.load(Ordering::Relaxed),
            "remote": self.shared.remote, "connected": self.shared.seen.lock().is_some_and(|t| t.elapsed() < Duration::from_secs(3)),
            "secondsLeft": self.shared.until.saturating_duration_since(Instant::now()).as_secs() })
    }
}

impl Drop for Portal {
    fn drop(&mut self) {
        if let Some(r) = self.runtime.take() {
            r.shutdown_background();
        }
    }
}

/// Comparaison à durée constante : le temps de réponse ne révèle rien du jeton.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |x, (a, b)| x | (a ^ b)) == 0
}

fn deny(code: StatusCode, m: &str) -> Response {
    (code, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], m.to_string()).into_response()
}

impl Shared {
    fn check(&self, peer: SocketAddr, token: &str) -> std::result::Result<(), Response> {
        // Même réponse dans tous les cas : un curieux n'apprend pas que le portail existe.
        if !is_lan(peer.ip()) || !same(token, &self.token) || Instant::now() >= self.until {
            return Err(deny(StatusCode::NOT_FOUND, "introuvable"));
        }
        Ok(())
    }
}

async fn page(
    State(s): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Param(token): Param<String>,
) -> Response {
    if let Err(r) = s.check(peer, &token) {
        return r;
    }
    html(if s.remote { REMOTE } else { PAGE })
}

/// La télécommande renvoie vers l'envoi de morceaux par cette adresse.
async fn send_page(
    State(s): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Param(token): Param<String>,
) -> Response {
    match s.check(peer, &token) {
        Ok(()) => html(PAGE),
        Err(r) => r,
    }
}

fn reply(r: Result<Value>) -> Response {
    match r {
        Ok(v) => ([(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")], v.to_string())
            .into_response(),
        Err(e) => deny(StatusCode::UNPROCESSABLE_ENTITY, &e),
    }
}

impl Shared {
    fn control(&self, peer: SocketAddr, token: &str) -> std::result::Result<Arc<App>, Response> {
        self.check(peer, token)?;
        let app = self.app.upgrade().filter(|_| self.remote);
        app.ok_or_else(|| deny(StatusCode::NOT_FOUND, "introuvable"))
    }
}

async fn remote_state(
    State(s): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Param(token): Param<String>,
) -> Response {
    let app = match s.control(peer, &token) {
        Ok(a) => a,
        Err(r) => return r,
    };
    // L'interface affiche « téléphone connecté » : elle n'est prévenue qu'au changement.
    if s.seen.lock().replace(Instant::now()).is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
        app.touch();
    }
    reply(Ok(app.remote_state()))
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    q: String,
}

async fn remote_search(
    State(s): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Param(token): Param<String>,
    Query(q): Query<Search>,
) -> Response {
    let app = match s.control(peer, &token) {
        Ok(a) => a,
        Err(r) => return r,
    };
    reply(tokio::task::spawn_blocking(move || app.remote_search(&q.q)).await.map_err(text).and_then(|r| r))
}

async fn remote_command(
    State(s): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Param(token): Param<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let app = match s.control(peer, &token) {
        Ok(a) => a,
        Err(r) => return r,
    };
    // Type imposé : un autre site ouvert sur le téléphone ne peut pas l'envoyer sans autorisation.
    if headers.get(header::CONTENT_TYPE).is_none_or(|t| t != "application/json") || body.len() > 4_096 {
        return deny(StatusCode::UNPROCESSABLE_ENTITY, "requête refusée");
    }
    let Ok(c) = serde_json::from_slice::<crate::remote::Remote>(&body) else {
        return deny(StatusCode::UNPROCESSABLE_ENTITY, "action inconnue");
    };
    let done = tokio::task::spawn_blocking(move || app.remote_command(c)).await.map_err(text).and_then(|r| r);
    reply(done.map(|()| Value::Null))
}

fn html(page: &'static str) -> Response {
    let h = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; form-action 'none'; frame-ancestors 'none'; base-uri 'none'",
        ),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    (h, page).into_response()
}

#[derive(Deserialize)]
struct Upload {
    nom: String,
}

struct Slot<'a>(&'a AtomicUsize);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

async fn upload(
    State(s): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Param(token): Param<String>,
    Query(q): Query<Upload>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if let Err(r) = s.check(peer, &token) {
        return r;
    }
    if s.active.fetch_add(1, Ordering::AcqRel) >= MAX_PARALLEL {
        s.active.fetch_sub(1, Ordering::AcqRel);
        return deny(StatusCode::TOO_MANY_REQUESTS, "trop d'envois simultanés");
    }
    let _slot = Slot(&s.active);
    let announced =
        headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if announced.is_some_and(|n| n > *s.left.lock()) {
        drain(body).await;
        return deny(StatusCode::PAYLOAD_TOO_LARGE, "la limite de taille du portail est atteinte");
    }
    match receive(&s, &q.nom, body).await {
        Ok(n) => (StatusCode::OK, [(header::CONTENT_TYPE, "application/json")], json!({ "files": n }).to_string())
            .into_response(),
        Err(m) => deny(StatusCode::UNPROCESSABLE_ENTITY, &m),
    }
}

/// Lit et jette un envoi refusé (32 Mo au plus) : sans cela le téléphone verrait une connexion coupée
/// au lieu de l'explication.
async fn drain(body: Body) {
    let mut st = body.into_data_stream();
    let mut left = 32usize << 20;
    while let Ok(Some(Ok(c))) = tokio::time::timeout(Duration::from_secs(10), st.next()).await {
        left = match left.checked_sub(c.len()) {
            Some(l) => l,
            None => return,
        };
    }
}

async fn receive(s: &Arc<Shared>, name: &str, body: Body) -> Result<usize> {
    let mut id = [0u8; 8];
    getrandom::fill(&mut id).map_err(text)?;
    let tmp = s.dir.join(format!(".envoi-{:016x}", u64::from_le_bytes(id)));
    let r = write_body(s, &tmp, body).await;
    if let Err(e) = r {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e);
    }
    let (dir, name) = (s.dir.clone(), name.to_string());
    let left = *s.left.lock();
    let t = tmp.clone();
    let files = tokio::task::spawn_blocking(move || accept(&t, &dir, &name, left)).await.map_err(text)?;
    let _ = tokio::fs::remove_file(&tmp).await;
    let files = files?;
    s.received.fetch_add(files.len(), Ordering::Relaxed);
    let n = files.len();
    if let Some(app) = s.app.upgrade() {
        app.touch();
        tokio::task::spawn_blocking(move || app.import_quietly(&files, "portail"));
    }
    Ok(n)
}

async fn write_body(s: &Shared, tmp: &Path, body: Body) -> Result<()> {
    let mut f = tokio::fs::File::create(tmp).await.map_err(text)?;
    let mut st = body.into_data_stream();
    loop {
        let next = tokio::time::timeout(Duration::from_secs(30), st.next())
            .await
            .map_err(|_| "envoi interrompu".to_string())?;
        let Some(c) = next else { break };
        let c = c.map_err(text)?;
        let n = c.len() as u64;
        {
            let mut left = s.left.lock();
            *left = left.checked_sub(n).ok_or("la limite de taille du portail est atteinte")?;
        }
        f.write_all(&c).await.map_err(text)?;
    }
    f.flush().await.map_err(text)
}

/// Range un envoi vérifié. Une archive ZIP est dépliée à plat : les chemins qu'elle contient sont ignorés.
pub(crate) fn accept(tmp: &Path, dir: &Path, name: &str, max: u64) -> Result<Vec<PathBuf>> {
    let mut head = [0u8; 4];
    let n = std::io::Read::read(&mut std::fs::File::open(tmp).map_err(text)?, &mut head).map_err(text)?;
    let place = |from: &Path, name: &str| -> Result<PathBuf> {
        // Le nom envoyé n'est qu'une étiquette : seul le dernier élément compte, puis il est nettoyé.
        let base = name.replace('\\', "/");
        let base = sanitize_file_name(base.rsplit('/').next().unwrap_or(""));
        if !has_audio_extension(Path::new(&base)) {
            return Err("ce type de fichier n'est pas accepté".into());
        }
        // Le contrôle compare contenu et extension : le fichier temporaire prend d'abord la bonne.
        let probe = PathBuf::from(format!("{}.{}", from.display(), base.rsplit('.').next().unwrap_or("")));
        std::fs::rename(from, &probe).map_err(text)?;
        let dest = check_audio(&probe, opendeck_library::validate::MAX_AUDIO)
            .and_then(|_| Ok(unique_path(&safe_join(dir, &base)?, |p| p.exists())))
            .map_err(text)
            .and_then(|d| std::fs::rename(&probe, &d).map_err(text).map(|()| d));
        if dest.is_err() {
            let _ = std::fs::remove_file(&probe);
        }
        dest
    };
    if n < 4 || &head != b"PK\x03\x04" {
        return place(tmp, name).map(|p| vec![p]);
    }
    let mut z = zip::ZipArchive::new(std::fs::File::open(tmp).map_err(text)?).map_err(text)?;
    let (mut out, mut budget) = (vec![], max.max(1 << 30));
    for i in 0..z.len().min(5_000) {
        let mut e = z.by_index(i).map_err(text)?;
        let Ok(name) = e.name().map(|n| n.into_owned()) else { continue };
        if !e.is_file() || !has_audio_extension(Path::new(&name)) || name.contains("__MACOSX") {
            continue;
        }
        let part = dir.join(format!(".zip-{i}-{}", tmp.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
        let mut f = std::fs::File::create(&part).map_err(text)?;
        // Taille réelle comptée pendant l'extraction : celle annoncée par l'archive peut mentir.
        let n = std::io::copy(&mut std::io::Read::take(&mut e, budget + 1), &mut f).map_err(text)?;
        drop(f);
        if n > budget {
            let _ = std::fs::remove_file(&part);
            return Err("archive trop volumineuse une fois dépliée".into());
        }
        budget -= n;
        match place(&part, &name) {
            Ok(p) => out.push(p),
            Err(_) => {
                let _ = std::fs::remove_file(&part);
            }
        }
    }
    if out.is_empty() { Err("aucun fichier audio valide dans l'archive".into()) } else { Ok(out) }
}

impl App {
    pub fn portal_open(self: &Arc<Self>, loopback: bool, remote: bool) -> Result<Value> {
        let p = self.settings.read().portal;
        let dir = self.paths.inbox();
        std::fs::create_dir_all(&dir).map_err(text)?;
        let mut raw = [0u8; 18];
        getrandom::fill(&mut raw).map_err(text)?;
        use base64::Engine as _;
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
        let ip = if loopback { Ipv4Addr::LOCALHOST } else { local_ip() };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("odp-portail")
            .build()
            .map_err(text)?;
        let listener = runtime.block_on(tokio::net::TcpListener::bind((ip, 0))).map_err(text)?;
        let port = listener.local_addr().map_err(text)?.port();
        let shared = Arc::new(Shared {
            app: Arc::downgrade(self),
            token: token.clone(),
            until: Instant::now()
                + Duration::from_secs(if remote { p.remote_hours as u64 * 3_600 } else { p.minutes as u64 * 60 }),
            left: Mutex::new(p.max_mb << 20),
            active: AtomicUsize::new(0),
            received: AtomicUsize::new(0),
            dir,
            remote,
            seen: Mutex::new(None),
        });
        let router = Router::new()
            .route("/{token}/", get(page))
            .route("/{token}/envoi", get(send_page).post(upload))
            .route("/{token}/etat", get(remote_state))
            .route("/{token}/recherche", get(remote_search))
            .route("/{token}/commande", post(remote_command))
            .with_state(shared.clone())
            .into_make_service_with_connect_info::<SocketAddr>();
        runtime.spawn(async move {
            if let Err(e) = axum::serve(listener, router).await {
                tracing::warn!(error = %e, "portail arrêté");
            }
        });
        let url = format!("http://{ip}:{port}/{token}/");
        let qr = qrcode::QrCode::new(url.as_bytes())
            .map_err(text)?
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(220, 220)
            .dark_color(qrcode::render::svg::Color("#000000"))
            .light_color(qrcode::render::svg::Color("#ffffff"))
            .build();
        let portal = Portal { url, qr, shared, runtime: Some(runtime) };
        let v = portal.view();
        *self.portal.lock() = Some(portal);
        if ip.is_loopback() && !loopback {
            self.toast(Level::Warning, self.tr("Aucun réseau local détecté.", "No local network detected."));
        }
        self.touch();
        Ok(v)
    }

    pub fn portal_close(&self) {
        let old = self.portal.lock().take();
        drop(old);
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_detection() {
        for (ip, ok) in [
            ("192.168.1.4", true),
            ("10.0.0.1", true),
            ("127.0.0.1", true),
            ("8.8.8.8", false),
            ("172.32.0.1", false),
            ("::1", true),
            ("fd00::1", true),
            ("2001:db8::1", false),
            ("::ffff:8.8.8.8", false),
            ("::ffff:192.168.0.2", true),
        ] {
            assert_eq!(is_lan(ip.parse().unwrap()), ok, "{ip}");
        }
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }
}
