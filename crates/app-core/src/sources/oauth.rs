//! Connexion à un compte : OAuth avec PKCE, retour sur une adresse locale, jetons dans le trousseau.
//!
//! L'identifiant d'application appartient à l'utilisateur (il l'a créé chez Spotify ou SoundCloud) : aucun
//! secret n'est livré avec OpenDeck Pro. Le navigateur gère le mot de passe, l'application ne le voit jamais.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use parking_lot::Mutex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::http::{self, EXPIRED};
use super::{Endpoints, SourceId};
use crate::cloud::enc;
use crate::config::Lang;
use crate::secrets::Secrets;
use crate::{App, Event, JobCtx, Result, text};

/// Temps laissé à l'utilisateur pour se connecter dans son navigateur.
const WAIT: Duration = Duration::from_secs(300);
/// Renouvelle un peu avant l'échéance : une horloge décalée ne doit pas couper une recherche.
const MARGIN: Duration = Duration::from_secs(60);

pub fn callback(port: u16) -> String {
    format!("http://127.0.0.1:{port}/callback")
}

fn random() -> Result<String> {
    let mut b = [0u8; 48];
    getrandom::fill(&mut b).map_err(text)?;
    Ok(URL_SAFE_NO_PAD.encode(b))
}

/// Adresses et droits propres à un service.
#[derive(Clone)]
pub(super) struct Service {
    name: &'static str,
    authorize: String,
    token: String,
    scope: &'static str,
}

fn service(id: SourceId, e: &Endpoints) -> Result<Service> {
    match id {
        SourceId::Spotify => Ok(Service {
            name: "Spotify",
            authorize: format!("{}/authorize", e.spotify_login),
            token: format!("{}/api/token", e.spotify_login),
            // Lecture seule : titres aimés et playlists.
            scope: "user-library-read playlist-read-private playlist-read-collaborative",
        }),
        SourceId::Soundcloud => Ok(Service {
            name: "SoundCloud",
            authorize: format!("{}/authorize", e.soundcloud_login),
            token: format!("{}/oauth/token", e.soundcloud_login),
            scope: "",
        }),
        _ => Err("cette source n'a pas de compte à relier".into()),
    }
}

struct Access {
    token: String,
    until: Instant,
}

/// Compte connecté : donne un jeton valable, renouvelé au besoin.
pub(super) struct Session {
    service: Service,
    client: String,
    /// Exigé par SoundCloud, même avec PKCE.
    secret: Option<String>,
    slot: &'static str,
    secrets: Arc<Secrets>,
    access: Mutex<Option<Access>>,
    pub lang: Lang,
}

impl Session {
    /// SoundCloud n'accepte un jeton de renouvellement qu'une fois : le verrou empêche deux renouvellements.
    fn token(&self, fresh: bool) -> Result<String> {
        let mut g = self.access.lock();
        if let Some(a) = g.as_ref().filter(|a| !fresh && a.until > Instant::now()) {
            return Ok(a.token.clone());
        }
        let again = || {
            let n = self.service.name;
            self.lang.say(&format!("Reconnectez-vous à {n}."), &format!("Sign in to {n} again."))
        };
        static ONE_BY_ONE: Mutex<()> = Mutex::new(());
        let _turn = ONE_BY_ONE.lock();
        let refresh = self.secrets.get(self.slot).ok_or_else(again)?;
        let form = [("grant_type", "refresh_token"), ("refresh_token", refresh.as_str())];
        let (access, next) = match self.exchange(&form)? {
            Some(x) => x,
            None => {
                *g = None;
                let _ = self.secrets.set(self.slot, "");
                return Err(again());
            }
        };
        if let Some(n) = next {
            self.secrets.set(self.slot, &n)?;
        }
        let t = access.token.clone();
        *g = Some(access);
        Ok(t)
    }

    /// Demande un jeton. Rien : le service a refusé ce code ou ce renouvellement, il faut se reconnecter.
    fn exchange(&self, form: &[(&str, &str)]) -> Result<Option<(Access, Option<String>)>> {
        let mut f = form.to_vec();
        f.push(("client_id", &self.client));
        if let Some(s) = &self.secret {
            f.push(("client_secret", s));
        }
        let name = self.service.name;
        let mut r = http::agent()
            .post(&self.service.token)
            .header("Accept", "application/json")
            .send_form(f)
            .map_err(|_| self.lang.say(&format!("{name} ne répond pas."), &format!("{name} is not answering.")))?;
        match r.status().as_u16() {
            200 | 201 => {}
            400 | 401 => return Ok(None),
            c => return Err(self.lang.say(&format!("{name} a répondu {c}."), &format!("{name} answered {c}."))),
        }
        let v: Value = serde_json::from_slice(&http::body(&mut r)?).map_err(|_| "réponse illisible".to_string())?;
        // Le jeton part dans un en-tête : aucun caractère de contrôle ne doit s'y glisser.
        let clean = |k: &str| {
            v[k].as_str().filter(|t| !t.is_empty() && t.len() < 8_192 && t.bytes().all(|b| b.is_ascii_graphic()))
        };
        let token = clean("access_token").ok_or("réponse illisible")?.to_string();
        let secs = Duration::from_secs(v["expires_in"].as_u64().unwrap_or(3_600));
        let until = Instant::now() + secs.saturating_sub(MARGIN);
        Ok(Some((Access { token, until }, clean("refresh_token").map(String::from))))
    }

    /// Exécute `f` avec un jeton ; si le service le refuse malgré tout, une seule nouvelle tentative.
    pub fn with<T>(&self, f: impl Fn(&str) -> Result<T>) -> Result<T> {
        match f(&self.token(false)?) {
            Err(e) if e == EXPIRED => f(&self.token(true)?).map_err(|e| {
                let n = self.service.name;
                if e == EXPIRED {
                    self.lang.say(
                        &format!("{n} refuse la connexion : reconnectez-vous."),
                        &format!("{n} rejects the sign-in: sign in again."),
                    )
                } else {
                    e
                }
            }),
            r => r,
        }
    }
}

/// Attend le retour du navigateur et renvoie le code. Toute autre visite est ignorée.
fn wait_code(l: &TcpListener, state: &str, lang: Lang, ctx: &JobCtx) -> Result<String> {
    l.set_nonblocking(true).map_err(text)?;
    let end = Instant::now() + WAIT;
    while Instant::now() < end {
        if ctx.cancelled() {
            return Err(lang.say("Connexion annulée.", "Sign-in cancelled."));
        }
        match l.accept() {
            Ok((s, _)) => {
                if let Some(r) = visit(s, state, lang) {
                    return r;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(text(e)),
        }
    }
    Err(lang
        .say("Connexion abandonnée : aucune réponse du navigateur.", "Sign-in timed out: no reply from the browser."))
}

fn visit(s: TcpStream, state: &str, lang: Lang) -> Option<Result<String>> {
    s.set_nonblocking(false).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut line = String::new();
    BufReader::new(s.try_clone().ok()?.take(8_192)).read_line(&mut line).ok()?;
    let target = line.strip_prefix("GET ")?.split(' ').next()?.to_string();
    let query = target.strip_prefix("/callback?");
    let arg = |k: &str| {
        query?
            .split('&')
            .find_map(|p| p.strip_prefix(k)?.strip_prefix('='))
            .map(opendeck_library::paths::percent_decode)
    };
    // Un autre site ne peut pas terminer la connexion à la place de l'utilisateur : il ignore `state`.
    let ours = arg("state").is_some_and(|x| crate::portal::same(&x, state));
    let answer = match (ours, arg("code").filter(|c| !c.is_empty()), arg("error")) {
        (false, ..) => None,
        (true, Some(code), None) => Some(Ok(code)),
        _ => Some(Err(lang.say("Connexion refusée.", "Sign-in refused."))),
    };
    let (code, msg) = match &answer {
        Some(Ok(_)) => {
            ("200 OK", lang.say("C'est bon, revenez dans OpenDeck Pro.", "All set, go back to OpenDeck Pro."))
        }
        Some(Err(e)) => ("200 OK", e.clone()),
        None => ("404 Not Found", "404".into()),
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>OpenDeck Pro</title><body style=\"font:18px system-ui;display:grid;place-items:center;height:90vh;background:#0b0c0e;color:#fff\"><p>{msg}</p>"
    );
    let mut s = s;
    let _ = write!(
        s,
        "HTTP/1.1 {code}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    answer
}

impl App {
    pub(super) fn session(&self, id: SourceId) -> Result<Session> {
        let (spotify, soundcloud, lang) = {
            let p = self.settings.read();
            (p.sources.spotify_client.clone(), p.sources.soundcloud_client.clone(), p.lang)
        };
        let client = if id == SourceId::Spotify { spotify } else { soundcloud };
        let secret = match id {
            SourceId::Soundcloud => Some(self.secrets.get("soundcloud-secret").ok_or_else(|| {
                lang.say("Saisissez le « Client Secret » de SoundCloud.", "Enter the SoundCloud “Client Secret”.")
            })?),
            _ => None,
        };
        if client.is_empty() {
            return Err(lang.say("Saisissez d'abord le « Client ID ».", "Enter the “Client ID” first."));
        }
        Ok(Session {
            service: service(id, &self.endpoints())?,
            client,
            secret,
            slot: id.token().ok_or("cette source n'a pas de compte à relier")?,
            secrets: self.secrets.clone(),
            access: Mutex::default(),
            lang,
        })
    }

    /// Ouvre la page de connexion du service. Renvoie son adresse et le travail qui attend la réponse.
    pub fn source_connect(self: &Arc<Self>, id: SourceId) -> Result<Value> {
        let session = self.session(id)?;
        let port = self.endpoints().callback_port;
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| {
            session.lang.say(
                &format!("Le port {port} est occupé : une autre connexion est peut-être en cours."),
                &format!("Port {port} is busy: another sign-in may be in progress."),
            )
        })?;
        let back = callback(l.local_addr().map_err(text)?.port());
        let (verifier, state) = (random()?, random()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let scope = session.service.scope;
        let mut url = format!(
            "{}?response_type=code&client_id={}&redirect_uri={}&code_challenge={challenge}&code_challenge_method=S256&state={state}",
            session.service.authorize,
            enc(&session.client, false),
            enc(&back, false),
        );
        if !scope.is_empty() {
            url += &format!("&scope={}", enc(scope, false));
        }
        let (app, page) = (self.clone(), url.clone());
        let label = session
            .lang
            .say(&format!("Connexion à {}", session.service.name), &format!("Signing in to {}", session.service.name));
        let job = self.jobs.spawn(&self.bus, "source", label, move |ctx| {
            app.browse_to(&page)?;
            let code = wait_code(&l, &state, session.lang, ctx)?;
            drop(l);
            let form = [
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("redirect_uri", back.as_str()),
                ("code_verifier", verifier.as_str()),
            ];
            let bad = || {
                session.lang.say(
                    "Connexion refusée : vérifiez l'identifiant et l'adresse de retour saisis chez le service.",
                    "Sign-in refused: check the ID and the redirect address entered on the service's site.",
                )
            };
            let (access, refresh) = session.exchange(&form)?.ok_or_else(bad)?;
            let kept = app.secrets.set(session.slot, &refresh.ok_or_else(bad)?)?;
            *session.access.lock() = Some(access);
            app.sources.providers.lock().remove(&id);
            // Un compte que le service n'autorise pas encore se voit ici : on le dit au lieu d'afficher « connecté ».
            let name = app.ask(id, |p| p.account()).inspect_err(|_| {
                let _ = app.secrets.set(session.slot, "");
            })?;
            app.remember_account(id, Some(name.clone()))?;
            app.touch();
            Ok(json!({ "account": name, "kept": kept }))
        })?;
        Ok(json!({ "job": job, "url": url }))
    }

    fn remember_account(&self, id: SourceId, name: Option<String>) -> Result<()> {
        let mut g = self.sources.accounts.lock();
        match name {
            Some(n) => g.insert(id.as_str().into(), n),
            None => g.remove(id.as_str()),
        };
        self.lib.set_setting("sourceAccounts", &*g).map_err(text)
    }

    /// Oublie le compte : jeton, nom et tout lien entre la bibliothèque et le service.
    pub fn source_disconnect(self: &Arc<Self>, id: SourceId) -> Result<()> {
        let slot = id.token().ok_or("cette source n'a pas de compte à relier")?;
        if id == SourceId::Soundcloud
            && self.secrets.get(slot).is_some()
            && let Ok(s) = self.session(id)
        {
            // SoundCloud sait fermer la session de son côté ; hors ligne, l'oubli local suffit.
            let api = self.endpoints().soundcloud_api;
            let _ = s.with(|t| {
                http::agent()
                    .post(format!("{api}/disconnect"))
                    .header("Authorization", format!("OAuth {t}"))
                    .send_empty()
                    .map_err(http::unreachable)
            });
        }
        self.secrets.set(slot, "")?;
        self.sources.providers.lock().remove(&id);
        self.remember_account(id, None)?;
        self.lib.forget_source(id.as_str()).map_err(text)?;
        self.bus.emit(&Event::Library);
        self.touch();
        Ok(())
    }
}
