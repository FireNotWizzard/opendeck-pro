//! Synchronisation facultative : dossier réseau, WebDAV/Nextcloud ou S3, chiffrée avant l'envoi.

use std::collections::BTreeMap;
use std::io::Read;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::generic_array::GenericArray;
use chacha20poly1305::aead::stream::{DecryptorBE32, EncryptorBE32};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit};
use hmac::{Hmac, Mac};
use opendeck_library::Library;
use opendeck_library::paths::{safe_join, sanitize_file_name};
use opendeck_library::scan::hash_file;
use quick_xml::events::Event as Xml;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::{CloudKind, CloudPrefs};
use crate::{App, Event, JobCtx, Paths, Result, text};

const MAGIC: &[u8; 8] = b"ODPENC1\0";
const BLOCK: usize = 1 << 20;
/// Taille maximale d'un objet reçu : borne la mémoire face à un serveur hostile.
const MAX_OBJECT: u64 = 4 << 30;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(text)?;
    Ok(b)
}

fn key(pass: &str, salt: &[u8]) -> Result<[u8; 32]> {
    let mut k = [0u8; 32];
    let p = Params::new(64 * 1024, 3, 1, Some(32)).map_err(text)?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p)
        .hash_password_into(pass.as_bytes(), salt, &mut k)
        .map_err(text)?;
    Ok(k)
}

/// Chiffre par blocs authentifiés : un bloc retiré, permuté ou modifié rend le fichier illisible.
pub fn encrypt(data: &[u8], pass: &str) -> Result<Vec<u8>> {
    let (salt, nonce) = (random::<16>()?, random::<7>()?);
    let k = key(pass, &salt)?;
    let mut e = EncryptorBE32::from_aead(ChaCha20Poly1305::new(&k.into()), GenericArray::from_slice(&nonce));
    let mut out = Vec::with_capacity(data.len() + data.len() / BLOCK * 16 + 64);
    out.extend(MAGIC);
    out.extend(salt);
    out.extend(nonce);
    let mut parts = data.chunks(BLOCK).peekable();
    while let Some(c) = parts.next() {
        if parts.peek().is_none() {
            break;
        }
        out.extend(e.encrypt_next(c).map_err(text)?);
    }
    let last = data.len().saturating_sub(1) / BLOCK * BLOCK;
    out.extend(e.encrypt_last(&data[last.min(data.len())..]).map_err(text)?);
    Ok(out)
}

pub fn decrypt(data: &[u8], pass: &str) -> Result<Vec<u8>> {
    let bad = || "phrase secrète incorrecte ou fichier abîmé".to_string();
    let body = data.strip_prefix(MAGIC.as_slice()).filter(|b| b.len() >= 16 + 7 + 16).ok_or_else(bad)?;
    let (salt, rest) = body.split_at(16);
    let (nonce, rest) = rest.split_at(7);
    let k = key(pass, salt)?;
    let mut d = DecryptorBE32::from_aead(ChaCha20Poly1305::new(&k.into()), GenericArray::from_slice(nonce));
    let mut out = Vec::with_capacity(rest.len());
    let mut at = 0;
    while rest.len() - at > BLOCK + 16 {
        out.extend(d.decrypt_next(&rest[at..at + BLOCK + 16]).map_err(|_| bad())?);
        at += BLOCK + 16;
    }
    out.extend(d.decrypt_last(&rest[at..]).map_err(|_| bad())?);
    Ok(out)
}

/// HTTPS obligatoire, sauf pour un appareil du réseau local (NAS sans certificat).
pub fn check_url(u: &str) -> Result<()> {
    let bad = || "adresse refusée : HTTPS est obligatoire en dehors du réseau local".to_string();
    if u.contains(['@', '#', '?']) || u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("adresse invalide".into());
    }
    if u.strip_prefix("https://").is_some_and(|r| !r.is_empty()) {
        return Ok(());
    }
    let host = u.strip_prefix("http://").ok_or_else(bad)?.split('/').next().unwrap_or("");
    let name = if host.starts_with('[') {
        host.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or("")
    };
    let local = match name.parse::<IpAddr>() {
        Ok(ip) => crate::portal::is_lan(ip),
        Err(_) => name == "localhost" || name.ends_with(".local"),
    };
    if local { Ok(()) } else { Err(bad()) }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .allow_non_standard_methods(true)
        .max_redirects(0)
        .user_agent("OpenDeckPro")
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

pub(crate) fn enc(s: &str, slash: bool) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b'/' if slash => "/".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Stockage distant minimal. Les noms sont toujours produits par l'application.
trait Remote: Send {
    fn put(&self, name: &str, data: &[u8]) -> Result<()>;
    fn get(&self, name: &str) -> Result<Vec<u8>>;
    fn exists(&self, name: &str) -> Result<bool>;
    /// Noms simples présents dans un dossier.
    fn list(&self, dir: &str) -> Result<Vec<String>>;
    fn delete(&self, name: &str) -> Result<()>;
}

struct Folder(PathBuf);
impl Remote for Folder {
    fn put(&self, name: &str, data: &[u8]) -> Result<()> {
        let p = safe_join(&self.0, name).map_err(text)?;
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(text)?;
        }
        let tmp = p.with_extension("envoi");
        std::fs::write(&tmp, data).map_err(text)?;
        std::fs::rename(&tmp, &p).map_err(text)
    }
    fn get(&self, name: &str) -> Result<Vec<u8>> {
        std::fs::read(safe_join(&self.0, name).map_err(text)?).map_err(text)
    }
    fn exists(&self, name: &str) -> Result<bool> {
        Ok(safe_join(&self.0, name).map_err(text)?.is_file())
    }
    fn list(&self, dir: &str) -> Result<Vec<String>> {
        let p = safe_join(&self.0, dir).map_err(text)?;
        Ok(std::fs::read_dir(p)
            .map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default())
    }
    fn delete(&self, name: &str) -> Result<()> {
        std::fs::remove_file(safe_join(&self.0, name).map_err(text)?).map_err(text)
    }
}

pub(crate) fn http_error(code: u16) -> String {
    match code {
        401 | 403 => "accès refusé par le serveur : vérifiez l'identifiant et le mot de passe".into(),
        404 => "introuvable sur le serveur".into(),
        507 => "espace insuffisant sur le serveur".into(),
        c if (300..400).contains(&c) => "le serveur redirige vers une autre adresse : indiquez l'adresse finale".into(),
        c => format!("le serveur a répondu {c}"),
    }
}

struct Dav {
    base: String,
    auth: String,
}
impl Dav {
    fn call(&self, method: &str, name: &str, body: &[u8], depth: Option<&str>) -> Result<(u16, Vec<u8>)> {
        let mut r = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}/{}", self.base, enc(name, true)))
            .header("Authorization", &self.auth);
        if let Some(d) = depth {
            r = r.header("Depth", d);
        }
        let mut res = agent().run(r.body(body).map_err(text)?).map_err(text)?;
        let code = res.status().as_u16();
        let mut out = Vec::new();
        res.body_mut().with_config().limit(MAX_OBJECT).reader().read_to_end(&mut out).map_err(text)?;
        Ok((code, out))
    }
}
impl Remote for Dav {
    fn put(&self, name: &str, data: &[u8]) -> Result<()> {
        // Les dossiers parents sont créés un par un ; 405 signifie « existe déjà ».
        let mut dir = String::new();
        for part in name.split('/').take(name.split('/').count() - 1) {
            dir = if dir.is_empty() { part.into() } else { format!("{dir}/{part}") };
            let (c, _) = self.call("MKCOL", &dir, &[], None)?;
            if !matches!(c, 200..=299 | 405) {
                return Err(http_error(c));
            }
        }
        match self.call("PUT", name, data, None)?.0 {
            200..=299 => Ok(()),
            c => Err(http_error(c)),
        }
    }
    fn get(&self, name: &str) -> Result<Vec<u8>> {
        match self.call("GET", name, &[], None)? {
            (200, b) => Ok(b),
            (c, _) => Err(http_error(c)),
        }
    }
    fn exists(&self, name: &str) -> Result<bool> {
        match self.call("PROPFIND", name, &[], Some("0"))?.0 {
            200..=299 => Ok(true),
            404 => Ok(false),
            c => Err(http_error(c)),
        }
    }
    fn list(&self, dir: &str) -> Result<Vec<String>> {
        let (c, b) = self.call("PROPFIND", dir, &[], Some("1"))?;
        match c {
            200..=299 => {}
            404 => return Ok(vec![]),
            c => return Err(http_error(c)),
        }
        let names = xml_texts(&b, "href")?;
        Ok(names
            .iter()
            .map(|h| opendeck_library::paths::percent_decode(h.trim_end_matches('/')))
            .filter_map(|h| h.rsplit('/').next().map(String::from))
            .filter(|n| !n.is_empty() && Some(n.as_str()) != dir.rsplit('/').next())
            .collect())
    }
    fn delete(&self, name: &str) -> Result<()> {
        match self.call("DELETE", name, &[], None)?.0 {
            200..=299 | 404 => Ok(()),
            c => Err(http_error(c)),
        }
    }
}

/// Contenu texte de tous les éléments portant ce nom local. Aucune entité externe n'est résolue.
fn xml_texts(b: &[u8], tag: &str) -> Result<Vec<String>> {
    let s = String::from_utf8_lossy(b);
    let mut r = quick_xml::Reader::from_str(&s);
    let (mut out, mut inside, mut acc) = (vec![], false, String::new());
    loop {
        match r.read_event().map_err(text)? {
            Xml::Start(e) if e.local_name().as_ref() == tag => {
                inside = true;
                acc.clear();
            }
            Xml::Text(t) if inside => acc.push_str(&t),
            Xml::GeneralRef(g) if inside => match &*g {
                "amp" => acc.push('&'),
                "lt" => acc.push('<'),
                "gt" => acc.push('>'),
                "quot" => acc.push('"'),
                "apos" => acc.push('\''),
                _ => {}
            },
            Xml::End(e) if e.local_name().as_ref() == tag => {
                inside = false;
                out.push(std::mem::take(&mut acc));
            }
            Xml::Eof => return Ok(out),
            _ => {}
        }
    }
}

struct S3 {
    base: String,
    host: String,
    bucket: String,
    region: String,
    id: String,
    secret: String,
    prefix: String,
}

fn hmac(k: &[u8], d: &str) -> Result<Vec<u8>> {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(k).map_err(text)?;
    m.update(d.as_bytes());
    Ok(m.finalize().into_bytes().to_vec())
}

/// Signature AWS version 4. `query` et `headers` doivent être triés et encodés.
pub fn sign_v4(
    method: &str,
    path: &str,
    query: &str,
    headers: &[(&str, String)],
    payload: &str,
    (id, secret, region): (&str, &str, &str),
    stamp: &str,
) -> Result<String> {
    let names = headers.iter().map(|h| h.0).collect::<Vec<_>>().join(";");
    let canon: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let req = format!("{method}\n{path}\n{query}\n{canon}\n{names}\n{payload}");
    let day = &stamp[..8];
    let scope = format!("{day}/{region}/s3/aws4_request");
    let to_sign = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", hex(&Sha256::digest(req.as_bytes())));
    let mut k = hmac(format!("AWS4{secret}").as_bytes(), day)?;
    for part in [region, "s3", "aws4_request"] {
        k = hmac(&k, part)?;
    }
    let sig = hex(&hmac(&k, &to_sign)?);
    Ok(format!("AWS4-HMAC-SHA256 Credential={id}/{scope},SignedHeaders={names},Signature={sig}"))
}

impl S3 {
    fn call(&self, method: &str, key: Option<&str>, query: &str, body: &[u8]) -> Result<(u16, Vec<u8>)> {
        let path = match key {
            Some(k) => format!("/{}/{}", enc(&self.bucket, false), enc(&format!("{}/{k}", self.prefix), true)),
            None => format!("/{}", enc(&self.bucket, false)),
        };
        let stamp = jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ").to_string();
        let payload = hex(&Sha256::digest(body));
        let h = [("host", self.host.clone()), ("x-amz-content-sha256", payload.clone()), ("x-amz-date", stamp.clone())];
        let auth = sign_v4(method, &path, query, &h, &payload, (&self.id, &self.secret, &self.region), &stamp)?;
        let q = if query.is_empty() { String::new() } else { format!("?{query}") };
        let r = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}{q}", self.base))
            .header("x-amz-content-sha256", payload)
            .header("x-amz-date", stamp)
            .header("Authorization", auth);
        let mut res = agent().run(r.body(body).map_err(text)?).map_err(text)?;
        let code = res.status().as_u16();
        let mut out = Vec::new();
        res.body_mut().with_config().limit(MAX_OBJECT).reader().read_to_end(&mut out).map_err(text)?;
        Ok((code, out))
    }
}
impl Remote for S3 {
    fn put(&self, name: &str, data: &[u8]) -> Result<()> {
        match self.call("PUT", Some(name), "", data)?.0 {
            200 => Ok(()),
            c => Err(http_error(c)),
        }
    }
    fn get(&self, name: &str) -> Result<Vec<u8>> {
        match self.call("GET", Some(name), "", &[])? {
            (200, b) => Ok(b),
            (c, _) => Err(http_error(c)),
        }
    }
    fn exists(&self, name: &str) -> Result<bool> {
        match self.call("HEAD", Some(name), "", &[])?.0 {
            200 => Ok(true),
            404 => Ok(false),
            c => Err(http_error(c)),
        }
    }
    fn list(&self, dir: &str) -> Result<Vec<String>> {
        let prefix = format!("{}/{dir}/", self.prefix);
        let mut out = vec![];
        let mut token: Option<String> = None;
        for _ in 0..1_000 {
            // Les paramètres doivent être triés pour la signature.
            let t = token.take().map(|t| format!("continuation-token={}&", enc(&t, false))).unwrap_or_default();
            let (c, b) = self.call("GET", None, &format!("{t}list-type=2&prefix={}", enc(&prefix, false)), &[])?;
            if c != 200 {
                return Err(http_error(c));
            }
            out.extend(xml_texts(&b, "Key")?.into_iter().filter_map(|k| k.strip_prefix(&prefix).map(String::from)));
            token = xml_texts(&b, "NextContinuationToken")?.pop().filter(|t| !t.is_empty());
            if token.is_none() {
                break;
            }
        }
        Ok(out)
    }
    fn delete(&self, name: &str) -> Result<()> {
        match self.call("DELETE", Some(name), "", &[])?.0 {
            200..=299 | 404 => Ok(()),
            c => Err(http_error(c)),
        }
    }
}

/// Fichier audio synchronisé, désigné par son empreinte.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Shared {
    sha256: String,
    /// Nom lisible, sans dossier.
    name: String,
    size: u64,
}

/// Base restaurée en attente du prochain démarrage.
fn pending(p: &Paths) -> PathBuf {
    p.data.join("restauration.db")
}

/// Remplace la base par celle restaurée, en gardant l'ancienne à côté.
pub(crate) fn apply_pending_restore(p: &Paths) -> Result<()> {
    let new = pending(p);
    if !new.is_file() {
        return Ok(());
    }
    let db = p.database();
    std::fs::create_dir_all(p.backups()).map_err(text)?;
    if db.is_file() {
        // Ouvrir puis fermer rapatrie le journal WAL dans le fichier principal.
        drop(Library::open(&db));
        let keep = p.backups().join(format!("avant-restauration-{}.db", crate::record::stamp()));
        std::fs::rename(&db, keep).map_err(text)?;
        for ext in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", db.display()));
        }
    }
    std::fs::rename(&new, &db).map_err(text)?;
    tracing::info!("bibliothèque restaurée");
    Ok(())
}

impl App {
    fn remote(&self) -> Result<(Box<dyn Remote>, CloudPrefs, Option<String>)> {
        let c = self.settings.read().cloud.clone();
        let secret =
            |n: &str| self.secrets.get(n).ok_or_else(|| "mot de passe de synchronisation manquant".to_string());
        let r: Box<dyn Remote> = match c.kind {
            CloudKind::Off => return Err(self.tr("Synchronisation désactivée.", "Sync is disabled.").into()),
            CloudKind::Folder => {
                let d = c.folder.clone().filter(|d| d.is_dir()).ok_or("dossier de synchronisation introuvable")?;
                let root = d.join(sanitize_file_name(&c.prefix));
                std::fs::create_dir_all(&root).map_err(text)?;
                Box::new(Folder(root))
            }
            CloudKind::Webdav => {
                check_url(&c.url)?;
                use base64::Engine as _;
                let auth = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", c.user, secret("cloud")?));
                let base = c.url.trim_end_matches('/').to_string();
                let d = Dav { base, auth: format!("Basic {auth}") };
                Box::new(Prefixed(d, c.prefix.trim_matches('/').to_string()))
            }
            CloudKind::S3 => {
                let base = if c.url.is_empty() {
                    format!("https://s3.{}.amazonaws.com", c.region)
                } else {
                    c.url.trim_end_matches('/').to_string()
                };
                check_url(&base)?;
                let host = base.split("://").nth(1).and_then(|h| h.split('/').next()).unwrap_or("").to_string();
                if c.bucket.is_empty() {
                    return Err("indiquez le nom du compartiment S3".into());
                }
                Box::new(S3 {
                    base,
                    host,
                    bucket: c.bucket.clone(),
                    region: c.region.clone(),
                    id: c.user.clone(),
                    secret: secret("cloud-secret-key")?,
                    prefix: c.prefix.trim_matches('/').to_string(),
                })
            }
        };
        let pass = if c.encrypt {
            Some(self.secrets.get("cloud-passphrase").ok_or("choisissez d'abord une phrase secrète de chiffrement")?)
        } else {
            None
        };
        Ok((r, c, pass))
    }

    /// Envoie un instantané de la bibliothèque (sans les fichiers audio) et purge les plus anciens.
    pub fn cloud_push(self: &Arc<Self>) -> Result<u64> {
        let (r, c, pass) = self.remote()?;
        let remote = r;
        let app = self.clone();
        self.jobs.spawn(
            &self.bus,
            "cloud",
            self.tr("Envoi de la bibliothèque", "Uploading library").into(),
            move |ctx| {
                let tmp = app.paths.cache.join("envoi.db");
                app.lib.backup_slim(&tmp).map_err(text)?;
                let data = std::fs::read(&tmp).map_err(text)?;
                let _ = std::fs::remove_file(&tmp);
                ctx.progress(0.3);
                let (data, ext) = match &pass {
                    Some(p) => (encrypt(&data, p)?, "db.enc"),
                    None => (data, "db"),
                };
                ctx.progress(0.5);
                let name = format!("opendeck-{}.{ext}", jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S"));
                remote.put(&format!("bibliotheque/{name}"), &data)?;
                let mut all: Vec<String> =
                    remote.list("bibliotheque")?.into_iter().filter(|n| is_snapshot(n)).collect();
                all.sort();
                for old in all.iter().take(all.len().saturating_sub(c.keep)) {
                    remote.delete(&format!("bibliotheque/{old}"))?;
                }
                Ok(json!({ "name": name, "bytes": data.len() }))
            },
        )
    }

    pub fn cloud_list(&self) -> Result<Vec<String>> {
        let (r, ..) = self.remote()?;
        let mut v: Vec<String> = r.list("bibliotheque")?.into_iter().filter(|n| is_snapshot(n)).collect();
        v.sort_by(|a, b| b.cmp(a));
        Ok(v)
    }

    /// Télécharge et vérifie un instantané ; il remplace la bibliothèque au prochain démarrage.
    pub fn cloud_restore(self: &Arc<Self>, name: String) -> Result<u64> {
        if !is_snapshot(&name) {
            return Err("nom de sauvegarde refusé".into());
        }
        let (r, ..) = self.remote()?;
        let remote = r;
        let app = self.clone();
        let pass = self.secrets.get("cloud-passphrase");
        self.jobs.spawn(&self.bus, "cloud", name.clone(), move |ctx| {
            let data = remote.get(&format!("bibliotheque/{name}"))?;
            ctx.progress(0.6);
            let data = if name.ends_with(".enc") {
                decrypt(&data, pass.as_deref().ok_or("phrase secrète manquante")?)?
            } else {
                data
            };
            if !data.starts_with(b"SQLite format 3\0") {
                return Err("ce fichier n'est pas une bibliothèque OpenDeck".into());
            }
            let tmp = app.paths.data.join("restauration.tmp");
            std::fs::write(&tmp, &data).map_err(text)?;
            let check = Library::open(&tmp).and_then(|l| l.check_integrity()).map_err(text);
            for ext in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", tmp.display()));
            }
            if check.as_ref().is_ok_and(Vec::is_empty) {
                std::fs::rename(&tmp, pending(&app.paths)).map_err(text)?;
                Ok(json!({ "restart": true }))
            } else {
                let _ = std::fs::remove_file(&tmp);
                Err(check.err().unwrap_or_else(|| "sauvegarde abîmée".into()))
            }
        })
    }

    /// Envoie les fichiers audio de crates choisies. Chaque fichier n'est transféré qu'une fois.
    pub fn cloud_push_files(self: &Arc<Self>, crates: Vec<i64>) -> Result<u64> {
        let (r, _, pass) = self.remote()?;
        let remote = r;
        let app = self.clone();
        self.jobs.spawn(&self.bus, "cloud", self.tr("Envoi des morceaux", "Uploading tracks").into(), move |ctx| {
            app.push_files(&*remote, &crates, pass.as_deref(), ctx)
        })
    }

    fn push_files(&self, r: &dyn Remote, crates: &[i64], pass: Option<&str>, ctx: &JobCtx) -> Result<Value> {
        let mut tracks = BTreeMap::new();
        for c in crates {
            let mut offset = 0;
            loop {
                let q = opendeck_library::Query {
                    crate_id: Some(*c),
                    recursive: true,
                    offset,
                    limit: 1_000,
                    ..Default::default()
                };
                let p = self.lib.search(&q).map_err(text)?;
                offset += p.tracks.len() as u32;
                let done = p.tracks.is_empty() || offset as u64 >= p.total;
                tracks.extend(p.tracks.into_iter().map(|t| (t.id, t)));
                if done {
                    break;
                }
            }
        }
        let mut manifest = read_manifest(r, pass)?;
        let (mut sent, mut kept) = (0, 0);
        for (i, t) in tracks.values().enumerate() {
            if ctx.cancelled() {
                return Err("envoi annulé".into());
            }
            ctx.steps(i, tracks.len());
            let path = Path::new(&t.path);
            let Ok(h) = hash_file(path, &ctx.cancel) else { continue };
            let sha = hex(&h);
            if manifest.contains_key(&sha) && r.exists(&format!("morceaux/{sha}"))? {
                kept += 1;
                continue;
            }
            let data = std::fs::read(path).map_err(text)?;
            let size = data.len() as u64;
            let data = match pass {
                Some(p) => encrypt(&data, p)?,
                None => data,
            };
            r.put(&format!("morceaux/{sha}"), &data)?;
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let name = sanitize_file_name(&format!("{}.{ext}", t.display()));
            manifest.insert(sha.clone(), Shared { sha256: sha, name, size });
            sent += 1;
        }
        let m = serde_json::to_vec(&manifest.values().collect::<Vec<_>>()).map_err(text)?;
        let m = match pass {
            Some(p) => encrypt(&m, p)?,
            None => m,
        };
        r.put(MANIFEST, &m)?;
        Ok(json!({ "sent": sent, "kept": kept }))
    }

    /// Récupère les morceaux absents de cet ordinateur et les importe.
    pub fn cloud_pull_files(self: &Arc<Self>) -> Result<u64> {
        let (r, _, pass) = self.remote()?;
        let remote = r;
        let app = self.clone();
        self.jobs.spawn(
            &self.bus,
            "cloud",
            self.tr("Réception des morceaux", "Downloading tracks").into(),
            move |ctx| {
                let r = &*remote;
                let dir = app.paths.music.join("Cloud");
                std::fs::create_dir_all(&dir).map_err(text)?;
                let m = read_manifest(r, pass.as_deref())?;
                let (mut got, mut bad) = (vec![], 0);
                for (i, f) in m.values().enumerate() {
                    if ctx.cancelled() {
                        return Err("réception annulée".into());
                    }
                    ctx.steps(i, m.len());
                    let dest = dir.join(sanitize_file_name(&f.name));
                    if dest.is_file() && hash_file(&dest, &ctx.cancel).is_ok_and(|h| hex(&h) == f.sha256) {
                        continue;
                    }
                    let data = r.get(&format!("morceaux/{}", f.sha256))?;
                    let data = match &pass {
                        Some(p) => decrypt(&data, p)?,
                        None => data,
                    };
                    // Le serveur n'est pas cru sur parole : contenu et format sont vérifiés.
                    let dest = opendeck_library::paths::unique_path(&dest, |p| p.exists());
                    if hex(&Sha256::digest(&data)) != f.sha256 {
                        bad += 1;
                        continue;
                    }
                    std::fs::write(&dest, &data).map_err(text)?;
                    if opendeck_library::validate::check_audio(&dest, opendeck_library::validate::MAX_AUDIO).is_err() {
                        let _ = std::fs::remove_file(&dest);
                        bad += 1;
                        continue;
                    }
                    got.push(dest);
                }
                app.import_quietly(&got, "cloud");
                app.bus.emit(&Event::Library);
                Ok(json!({ "received": got.len(), "rejected": bad }))
            },
        )
    }
}

const MANIFEST: &str = "morceaux/index.json";

fn read_manifest(r: &dyn Remote, pass: Option<&str>) -> Result<BTreeMap<String, Shared>> {
    if !r.exists(MANIFEST)? {
        return Ok(BTreeMap::new());
    }
    let b = r.get(MANIFEST)?;
    let b = match pass {
        Some(p) if b.starts_with(MAGIC) => decrypt(&b, p)?,
        None if b.starts_with(MAGIC) => return Err("ce dossier est chiffré : saisissez la phrase secrète".into()),
        _ => b,
    };
    let v: Vec<Shared> = serde_json::from_slice(&b).map_err(text)?;
    let ok = |s: &Shared| s.sha256.len() == 64 && s.sha256.bytes().all(|b| b.is_ascii_hexdigit());
    Ok(v.into_iter().filter(ok).map(|s| (s.sha256.clone(), s)).collect())
}

fn is_snapshot(n: &str) -> bool {
    n.strip_prefix("opendeck-")
        .and_then(|r| r.strip_suffix(".db").or_else(|| r.strip_suffix(".db.enc")))
        .is_some_and(|d| d.len() == 15 && d.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
}

/// Ajoute un préfixe aux chemins WebDAV.
struct Prefixed(Dav, String);
impl Prefixed {
    fn at(&self, n: &str) -> String {
        if self.1.is_empty() { n.into() } else { format!("{}/{n}", self.1) }
    }
}
impl Remote for Prefixed {
    fn put(&self, n: &str, d: &[u8]) -> Result<()> {
        self.0.put(&self.at(n), d)
    }
    fn get(&self, n: &str) -> Result<Vec<u8>> {
        self.0.get(&self.at(n))
    }
    fn exists(&self, n: &str) -> Result<bool> {
        self.0.exists(&self.at(n))
    }
    fn list(&self, n: &str) -> Result<Vec<String>> {
        self.0.list(&self.at(n))
    }
    fn delete(&self, n: &str) -> Result<()> {
        self.0.delete(&self.at(n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encryption_round_trip_and_tampering() {
        for n in [0, 1, BLOCK - 1, BLOCK, BLOCK + 1, BLOCK * 2] {
            let d: Vec<u8> = (0..n).map(|i| (i * 31 % 251) as u8).collect();
            let e = encrypt(&d, "phrase").unwrap();
            assert_eq!(decrypt(&e, "phrase").unwrap(), d, "{n}");
            assert!(decrypt(&e, "autre").is_err());
            let mut t = e.clone();
            let k = t.len() - 5;
            t[k] ^= 1;
            assert!(decrypt(&t, "phrase").is_err());
        }
        assert!(decrypt(b"ODPENC1\0court", "x").is_err());
    }

    /// Exemple officiel de la documentation AWS (GET Object).
    #[test]
    fn aws_signature_matches_the_reference_example() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let h = [
            ("host", "examplebucket.s3.amazonaws.com".to_string()),
            ("range", "bytes=0-9".into()),
            ("x-amz-content-sha256", empty.into()),
            ("x-amz-date", "20130524T000000Z".into()),
        ];
        let cred = ("AKIAIOSFODNN7EXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "us-east-1");
        let a = sign_v4("GET", "/test.txt", "", &h, empty, cred, "20130524T000000Z").unwrap();
        assert!(a.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{a}");
    }

    #[test]
    fn urls_must_be_secure_outside_the_lan() {
        for ok in [
            "https://cloud.exemple.fr/dav",
            "http://192.168.1.10:8080/dav",
            "http://nas.local/dav",
            "http://localhost:9000",
            "http://[::1]:9000",
        ] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://exemple.fr",
            "ftp://nas.local",
            "https://",
            "http://8.8.8.8",
            "https://a@b.fr",
            "http://192.168.1.1.pirate.org",
            "http://local",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn snapshot_names_are_strict() {
        assert!(is_snapshot("opendeck-20261227-213000.db.enc"));
        for bad in ["../x.db", "opendeck-../../../../a.db", "opendeck-20261227.db", "x"] {
            assert!(!is_snapshot(bad), "{bad}");
        }
    }
}
