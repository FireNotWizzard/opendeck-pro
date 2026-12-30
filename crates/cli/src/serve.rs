//! Serveur local : la même application dans un navigateur, pour le développement et les tests.
//!
//! N'écoute que sur 127.0.0.1. L'en-tête `Host` est vérifié (attaque par réassociation DNS) et toute
//! requête venant d'un autre site est refusée.

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Request as HttpRequest, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use opendeck_core::api::{BlobRequest, Request};
use opendeck_core::{App, Boot, Options, Paths};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

/// Même politique que la fenêtre Tauri (`apps/desktop/src-tauri/tauri.conf.json`).
const CSP: &str = "default-src 'self'; img-src 'self' blob: data:; style-src 'self'; \
connect-src 'self' ws://127.0.0.1:* ws://localhost:*; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

/// Le serveur répond avant l'application, pour que l'écran de chargement suive son démarrage.
#[derive(Default)]
struct Host {
    boot: Arc<Boot>,
    app: OnceLock<Arc<App>>,
}

fn not_yet() -> Response {
    (StatusCode::SERVICE_UNAVAILABLE, "démarrage en cours").into_response()
}

async fn boot(State(h): State<Arc<Host>>) -> Response {
    axum::Json(h.boot.view()).into_response()
}

fn local_origin(h: &HeaderMap) -> bool {
    let loopback = |s: &str| {
        let host = s.rsplit_once(':').map_or(s, |(h, p)| if p.bytes().all(|b| b.is_ascii_digit()) { h } else { s });
        host == "127.0.0.1" || host == "localhost"
    };
    let get = |n| h.get(n).and_then(|v: &HeaderValue| v.to_str().ok());
    let host = get(header::HOST).is_some_and(loopback);
    let origin = match get(header::ORIGIN) {
        Some(o) => o.strip_prefix("http://").is_some_and(loopback),
        None => true,
    };
    host && origin
}

async fn guard(State(()): State<()>, r: HttpRequest, next: Next) -> Response {
    if !local_origin(r.headers()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(r).await
}

fn refuse(m: String) -> Response {
    (StatusCode::UNPROCESSABLE_ENTITY, m).into_response()
}

async fn call(State(host): State<Arc<Host>>, h: HeaderMap, body: Bytes) -> Response {
    // Un formulaire d'un autre site ne peut pas envoyer ce type sans l'accord du navigateur.
    if h.get(header::CONTENT_TYPE).is_none_or(|t| t != "application/json") {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let r: Request = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return refuse(format!("requête invalide : {e}")),
    };
    let Some(app) = host.app.get().cloned() else { return not_yet() };
    match tokio::task::spawn_blocking(move || app.call(r)).await {
        Ok(Ok(v)) => axum::Json(v).into_response(),
        Ok(Err(m)) => refuse(m),
        Err(_) => refuse("erreur interne".into()),
    }
}

async fn blob(State(host): State<Arc<Host>>, body: Bytes) -> Response {
    let r: BlobRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return refuse(format!("requête invalide : {e}")),
    };
    let Some(app) = host.app.get().cloned() else { return not_yet() };
    match tokio::task::spawn_blocking(move || app.blob(r)).await {
        Ok(Ok(Some(b))) => ([(header::CONTENT_TYPE, b.mime)], b.bytes).into_response(),
        Ok(Ok(None)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(m)) => refuse(m),
        Err(_) => refuse("erreur interne".into()),
    }
}

async fn events(State(host): State<Arc<Host>>, ws: WebSocketUpgrade) -> Response {
    let Some(app) = host.app.get().cloned() else { return not_yet() };
    ws.on_upgrade(move |s| pump(app, s))
}

async fn pump(app: Arc<App>, mut ws: WebSocket) {
    let rx = app.bus.subscribe();
    drop(app);
    let (tx, mut out) = tokio::sync::mpsc::channel::<Arc<str>>(256);
    std::thread::spawn(move || {
        while let Ok(e) = rx.recv() {
            if tx.blocking_send(e).is_err() {
                break;
            }
        }
    });
    loop {
        tokio::select! {
            e = out.recv() => match e {
                Some(e) => {
                    if ws.send(Message::text(&*e)).await.is_err() {
                        break;
                    }
                }
                None => break,
            },
            m = ws.recv() => {
                if !matches!(m, Some(Ok(Message::Ping(_) | Message::Pong(_)))) {
                    break;
                }
            }
        }
    }
}

pub fn run(paths: Paths, options: Options, port: u16, web: Option<PathBuf>) -> Result<(), String> {
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    let host = Arc::new(Host::default());
    let h = host.clone();
    let starting = std::thread::spawn(move || match App::start_watched(paths, options, h.boot.clone()) {
        Ok(a) => {
            let _ = h.app.set(a);
            h.boot.ready();
        }
        Err(e) => {
            eprintln!("erreur : {e}");
            h.boot.fail(e);
        }
    });
    let mut r = Router::new()
        .route("/api/call", post(call))
        .route("/api/blob", post(blob))
        .route("/api/events", any(events))
        .route("/api/boot", get(boot))
        .with_state(host.clone());
    if let Some(d) = web {
        r = r.fallback_service(ServeDir::new(&d).fallback(ServeFile::new(d.join("index.html"))));
    }
    let set = |n, v| SetResponseHeaderLayer::overriding(n, HeaderValue::from_static(v));
    let r = r
        .layer(from_fn_with_state((), guard))
        .layer(set(header::CONTENT_SECURITY_POLICY, CSP))
        .layer(set(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(set(header::REFERRER_POLICY, "no-referrer"));
    let served = rt.block_on(async {
        let l = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.map_err(|e| e.to_string())?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        println!("OpenDeck Pro : http://127.0.0.1:{port}");
        let (tx, mut stop) = tokio::sync::mpsc::unbounded_channel();
        ctrlc::set_handler(move || {
            let _ = tx.send(());
        })
        .map_err(|e| e.to_string())?;
        tokio::select! {
            r = axum::serve(l, r) => r.map_err(|e| e.to_string()),
            _ = stop.recv() => Ok(()),
        }
    });
    rt.shutdown_background();
    let _ = starting.join();
    if let Some(app) = host.app.get() {
        app.shutdown();
    }
    served
}
