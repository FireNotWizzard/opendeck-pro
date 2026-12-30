//! Requêtes vers les services : cadence, reprise après « trop de demandes », erreurs lisibles.

use std::io::Read;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::Value;

use super::{Incoming, STALL};
use crate::cloud::http_error;
use crate::config::Lang;
use crate::{Result, text};

const MAX_REPLY: u64 = 32 << 20;
/// Au-delà, on dit à l'utilisateur de revenir plutôt que de le faire attendre.
const PATIENCE: u64 = 8;

pub fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(STALL))
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .max_redirects(0)
            .user_agent("OpenDeckPro")
            .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
            .build()
            .into()
    })
}

/// L'adresse peut contenir un jeton d'accès : le détail d'une erreur réseau n'est jamais recopié.
pub fn unreachable(_: ureq::Error) -> String {
    "le serveur ne répond pas : vérifiez l'adresse et qu'il est allumé".into()
}

pub fn body(r: &mut ureq::http::Response<ureq::Body>) -> Result<Vec<u8>> {
    let mut b = vec![];
    r.body_mut().with_config().limit(MAX_REPLY).reader().read_to_end(&mut b).map_err(text)?;
    Ok(b)
}

/// Fichier d'un serveur personnel, à partir d'un octet. Un serveur qui ignore la reprise renvoie tout.
pub fn file(url: &str, auth: Option<&str>, from: u64) -> Result<Incoming> {
    let mut q = agent().get(url);
    if let Some(a) = auth {
        q = q.header("Authorization", a);
    }
    if from > 0 {
        q = q.header("Range", format!("bytes={from}-"));
    }
    let r = q.call().map_err(unreachable)?;
    let header = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok());
    let len = header("content-length").and_then(|v| v.parse::<u64>().ok());
    let (from, total) = match r.status().as_u16() {
        200 => (0, len),
        206 => {
            // `bytes 100-999/1000`
            let (range, all) = header("content-range")
                .and_then(|v| v.strip_prefix("bytes ")?.split_once('/'))
                .ok_or("reprise illisible")?;
            let at = range.split('-').next().and_then(|v| v.parse().ok()).ok_or("reprise illisible")?;
            (at, all.parse().ok())
        }
        c => return Err(http_error(c)),
    };
    Ok(Incoming { body: Box::new(r.into_body().into_reader()), from, total })
}

/// Interface web d'un service : une demande à la fois, pas plus vite que permis.
pub struct Api {
    name: &'static str,
    lang: Lang,
    gap: Duration,
    last: Mutex<Option<Instant>>,
}

/// Le service refuse le jeton : à renouveler, puis à réessayer une fois.
pub const EXPIRED: &str = "\u{1}jeton refusé";

impl Api {
    pub fn new(name: &'static str, lang: Lang, gap: Duration) -> Self {
        Self { name, lang, gap, last: Mutex::new(None) }
    }

    pub fn say(&self, fr: &str, en: &str) -> String {
        self.lang.say(fr, en)
    }

    pub fn get(&self, url: &str, auth: Option<&str>) -> Result<Value> {
        let mut last = self.last.lock();
        for turn in 0..3 {
            if let Some(t) = *last {
                std::thread::sleep(self.gap.saturating_sub(t.elapsed()));
            }
            let mut q = agent().get(url).header("Accept", "application/json");
            if let Some(a) = auth {
                q = q.header("Authorization", a);
            }
            let r = q.call();
            *last = Some(Instant::now());
            let mut r = r.map_err(|_| {
                self.say(
                    &format!("{} ne répond pas : vérifiez votre connexion.", self.name),
                    &format!("{} is not answering: check your connection.", self.name),
                )
            })?;
            match r.status().as_u16() {
                200 => {
                    return serde_json::from_slice(&body(&mut r)?).map_err(|_| {
                        self.say(
                            &format!("réponse illisible de {}", self.name),
                            &format!("unreadable reply from {}", self.name),
                        )
                    });
                }
                401 => return Err(EXPIRED.into()),
                429 => {
                    let secs = r.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
                    let secs = secs.unwrap_or(1 << turn).max(1);
                    if secs > PATIENCE {
                        return Err(self.say(
                            &format!("{} demande d'attendre {secs} secondes.", self.name),
                            &format!("{} asks to wait {secs} seconds.", self.name),
                        ));
                    }
                    std::thread::sleep(Duration::from_secs(secs));
                }
                c => return Err(self.refused(c)),
            }
        }
        Err(self.refused(429))
    }

    fn refused(&self, code: u16) -> String {
        let n = self.name;
        match code {
            403 => self.say(
                &format!("{n} refuse l'accès à ce contenu avec votre compte."),
                &format!("{n} denies access to this content with your account."),
            ),
            404 | 410 => self.say(&format!("Introuvable chez {n}."), &format!("Not found on {n}.")),
            429 => self.say(
                &format!("{n} reçoit trop de demandes : réessayez dans une minute."),
                &format!("{n} is getting too many requests: try again in a minute."),
            ),
            c => self.say(&format!("{n} a répondu {c}."), &format!("{n} answered {c}.")),
        }
    }
}
