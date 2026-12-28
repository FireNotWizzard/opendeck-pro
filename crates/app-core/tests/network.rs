//! Diffusion, synchronisation, portail et lumière, contre de vrais serveurs locaux écrits pour le test.

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use parking_lot::Mutex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

struct Req {
    line: String,
    headers: BTreeMap<String, String>,
}

fn head(r: &mut impl BufRead) -> Option<Req> {
    let mut l = String::new();
    r.read_line(&mut l).ok().filter(|n| *n > 0)?;
    let mut headers = BTreeMap::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h).ok()?;
        match h.trim().split_once(':') {
            Some((k, v)) => headers.insert(k.to_lowercase(), v.trim().to_string()),
            None => break,
        };
    }
    Some(Req { line: l.trim().into(), headers })
}

fn serve(f: impl Fn(TcpStream) + Send + Sync + 'static) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let f = Arc::new(f);
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let f = f.clone();
            std::thread::spawn(move || f(s));
        }
    });
    port
}

#[test]
fn icecast_stream_carries_audio_and_titles() {
    let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let heads: Arc<Mutex<Vec<String>>> = Arc::default();
    let refuse = Arc::new(AtomicUsize::new(0));
    let (g, h, no) = (got.clone(), heads.clone(), refuse.clone());
    let port = serve(move |mut s| {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let q = head(&mut r).unwrap();
        h.lock().push(format!("{} {} {}", q.line, q.headers["authorization"], q.headers["content-type"]));
        if no.load(Ordering::SeqCst) == 1 {
            let _ = s.write_all(b"HTTP/1.1 401 Unauthorized\r\n\r\n");
            return;
        }
        s.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
        let i = {
            let mut g = g.lock();
            g.push(vec![]);
            g.len() - 1
        };
        let mut b = [0u8; 4096];
        while let Ok(n) = r.read(&mut b) {
            if n == 0 {
                break;
            }
            let len = {
                let mut g = g.lock();
                g[i].extend_from_slice(&b[..n]);
                g[i].len()
            };
            // La première connexion est coupée par le « serveur » pour vérifier la reconnexion.
            if i == 0 && len > 20_000 {
                return;
            }
        }
    });
    let r = Rig::new();
    let m = r.path("m");
    let ids = r.import(&[track(&m, "Nina - Premier.wav", 124.0, 40.0), track(&m, "Omar - Second.wav", 124.0, 40.0)]);
    assert!(r.try_call(json!({ "op": "broadcastStart" })).is_err(), "aucun serveur");
    r.call(json!({ "op": "settings", "patch": { "broadcast": { "host": "127.0.0.1", "port": port, "mount": "/set.ogg",
        "name": "Soirée\r\nX-Injection: oui" } } }));
    assert!(r.try_call(json!({ "op": "broadcastStart" })).is_err(), "aucun mot de passe");
    r.call(json!({ "op": "secretSet", "name": "broadcast", "value": "hackme" }));
    r.load(0, ids[0]);
    r.load(1, ids[1]);
    r.deck_cmd(0, json!({ "t": "play" }));
    until("lecture", 2.0, || r.deck(0).playing);
    r.call(json!({ "op": "broadcastStart" }));
    until("à l'antenne", 5.0, || r.state()["broadcast"]["state"] == "live");
    until("reconnexion", 15.0, || got.lock().len() >= 2 && r.state()["broadcast"]["state"] == "live");
    // Changement de titre : le deuxième morceau devient audible, le premier s'arrête.
    r.deck_cmd(0, json!({ "t": "pause" }));
    r.deck_cmd(1, json!({ "t": "play" }));
    until("titre diffusé", 8.0, || r.state()["broadcast"]["title"] == "Second");
    std::thread::sleep(Duration::from_secs(1));
    r.call(json!({ "op": "broadcastStop" }));
    let heads = heads.lock().clone();
    assert!(heads[0].starts_with("PUT /set.ogg HTTP/1.1 Basic c291cmNlOmhhY2ttZQ== application/ogg"), "{heads:?}");
    let g = got.lock().clone();
    let has = |b: &[u8], s: &str| b.windows(s.len()).any(|w| w == s.as_bytes());
    assert!(g[0].starts_with(b"OggS") && has(&g[0], "TITLE=Premier"));
    assert!(has(&g[1], "TITLE=Second") && has(&g[1], "ARTIST=Omar"));
    // Le flux reçu est un vrai fichier Ogg Vorbis audible.
    let f = r.path("capture.ogg");
    std::fs::write(&f, &g[1]).unwrap();
    let y = opendeck_engine::decode::decode_all(&f, 44_100, &Default::default()).unwrap();
    assert!(y.len() > 44_100 && y.iter().any(|f| f[0].abs() > 0.05), "{}", y.len());

    refuse.store(1, Ordering::SeqCst);
    r.call(json!({ "op": "broadcastStart" }));
    until("refus définitif", 5.0, || r.state()["broadcast"]["state"] == "failed");
    assert!(!r.state().to_string().contains("hackme"));
}

#[test]
fn shoutcast_and_mp3() {
    if opendeck_engine::decode::ffmpeg_path().is_none() {
        return;
    }
    // Shoutcast v1 : la source se connecte sur le port suivant celui des auditeurs.
    let (l, port) =
        (20_000..60_000).step_by(7).find_map(|p| Some((TcpListener::bind(("127.0.0.1", p + 1)).ok()?, p))).unwrap();
    let got: Arc<Mutex<(String, Vec<u8>)>> = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut pw = String::new();
        r.read_line(&mut pw).unwrap();
        s.write_all(b"OK2\r\nicy-caps:11\r\n\r\n").unwrap();
        let mut b = [0u8; 4096];
        g.lock().0 = pw.trim().into();
        while let Ok(n) = r.read(&mut b) {
            if n == 0 {
                break;
            }
            g.lock().1.extend_from_slice(&b[..n]);
        }
    });
    let r = Rig::new();
    let ids = r.import(&[track(&r.path("m"), "a.wav", 124.0, 20.0)]);
    r.load(0, ids[0]);
    r.deck_cmd(0, json!({ "t": "play" }));
    r.call(json!({ "op": "settings", "patch": { "broadcast": { "protocol": "shoutcast", "host": "127.0.0.1", "port": port } } }));
    r.call(json!({ "op": "secretSet", "name": "broadcast", "value": "pw" }));
    r.call(json!({ "op": "broadcastStart" }));
    until("MP3 reçu", 15.0, || got.lock().1.len() > 40_000);
    let g = got.lock();
    assert_eq!(g.0, "pw");
    let text = String::from_utf8_lossy(&g.1[..200]).into_owned();
    assert!(text.contains("content-type:audio/mpeg"), "{text}");
    assert!(g.1.windows(2).any(|w| w[0] == 0xFF && w[1] & 0xE0 == 0xE0));
}

fn http(method: &str, url: &str, body: &[u8]) -> (u16, String) {
    let a: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into();
    let q = ureq::http::Request::builder().method(method).uri(url).body(body).unwrap();
    let mut r = a.run(q).unwrap();
    (r.status().as_u16(), r.body_mut().read_to_string().unwrap_or_default())
}

#[test]
fn portal_accepts_music_and_nothing_else() {
    let r = Rig::new();
    assert!(r.state()["portal"].is_null(), "fermé par défaut");
    r.call(json!({ "op": "settings", "patch": { "portal": { "maxMb": 10 } } }));
    let p = r.call(json!({ "op": "portalOpen" }));
    let url = p["url"].as_str().unwrap().to_string();
    assert!(p["qr"].as_str().unwrap().contains("<svg") && p["secondsLeft"].as_u64().unwrap() <= 900);
    let base = url.rsplitn(3, '/').last().unwrap().to_string();
    let (c, page) = http("GET", &url, b"");
    assert!(c == 200 && page.contains("Envoyer des morceaux"));
    for bad in [format!("{base}/"), format!("{base}/aaaaaaaaaaaaaaaaaaaaaaaa/"), format!("{url}../../etc/passwd")] {
        assert_ne!(http("GET", &bad, b"").0, 200, "{bad}");
    }
    let song = std::fs::read(track(&r.path("m"), "x.wav", 125.0, 6.0)).unwrap();
    let send = |name: &str, b: &[u8]| http("POST", &format!("{url}envoi?nom={name}"), b);
    assert_eq!(send("%C3%89t%C3%A9.wav", &song), (200, r#"{"files":1}"#.into()));
    // Traversée de dossiers : seul le nom final est conservé.
    assert_eq!(send("..%2F..%2F..%2Fpirate.wav", &song).0, 200);
    assert_eq!(send("..%5C..%5Cwin.wav", &song).0, 200);
    let inbox = r.path("app/music/Reçus");
    for n in ["Été.wav", "pirate.wav", "win.wav"] {
        assert!(inbox.join(n).is_file(), "{n}");
    }
    assert!(!r.path("app/pirate.wav").exists() && !r.path("pirate.wav").exists());
    // Mauvais contenus
    for (n, b) in [
        ("faux.mp3", b"<html><script>alert(1)</script></html>                                        ".as_slice()),
        ("prog.exe", &song),
        ("vide.wav", b""),
        (".bashrc", &song),
    ] {
        assert_eq!(send(n, b).0, 422, "{n}");
    }
    // Archive avec chemins hostiles
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let o = zip::write::SimpleFileOptions::default();
    for (n, b) in
        [("../../../../tmp/slip.wav", &song[..]), ("ok/bon.wav", &song), ("notes.txt", b"x"), ("/abs.wav", &song)]
    {
        z.start_file(n, o).unwrap();
        z.write_all(b).unwrap();
    }
    let z = z.finish().unwrap().into_inner();
    assert_eq!(send("lot.zip", &z), (200, r#"{"files":3}"#.into()));
    assert!(inbox.join("slip.wav").is_file() && inbox.join("bon.wav").is_file());
    assert!(!std::path::Path::new("/tmp/slip.wav").exists());
    // Budget total de 10 Mo : dépassé, même par petits envois.
    let mut codes = vec![];
    for i in 0..12 {
        codes.push(http("POST", &format!("{url}envoi?nom=n{i}.wav"), &song).0);
    }
    assert!(codes.last().is_some_and(|c| *c == 413 || *c == 422), "{codes:?}");
    let left = std::fs::read_dir(&inbox)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .count();
    assert_eq!(left, 0, "aucun fichier temporaire oublié");
    until("import automatique", 10.0, || r.call(json!({ "op": "facets" }))["stats"]["tracks"].as_u64().unwrap() >= 6);
    r.call(json!({ "op": "portalClose" }));
    until("port refermé", 3.0, || {
        TcpStream::connect(base.trim_start_matches("http://").split('/').next().unwrap()).is_err()
    });
}

/// Serveur WebDAV et S3 minimal, en mémoire.
#[derive(Default)]
struct Store {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    dirs: Mutex<Vec<String>>,
    log: Mutex<Vec<String>>,
}

fn unescape(s: &str) -> String {
    opendeck_library::paths::percent_decode(s)
}

fn storage(s3: bool) -> (Arc<Store>, u16) {
    let st = Arc::new(Store::default());
    let s2 = st.clone();
    let port = serve(move |mut s| {
        let mut r = BufReader::new(s.try_clone().unwrap());
        while let Some(q) = head(&mut r) {
            let n: usize = q.headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            let mut body = vec![0u8; n];
            if r.read_exact(&mut body).is_err() {
                return;
            }
            let mut w = q.line.split(' ');
            let (m, target) = (w.next().unwrap().to_string(), w.next().unwrap().to_string());
            let (path, query) =
                target.split_once('?').map_or((target.clone(), String::new()), |(a, b)| (a.into(), b.into()));
            let path = unescape(&path);
            s2.log.lock().push(format!("{m} {path}"));
            let auth = q.headers.get("authorization").cloned().unwrap_or_default();
            let allowed = if s3 {
                let sum: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
                auth.starts_with("AWS4-HMAC-SHA256 Credential=clef/") && q.headers["x-amz-content-sha256"] == sum
            } else {
                auth == "Basic bW9pOnNlY3JldA=="
            };
            let mut f = s2.files.lock();
            let (code, out) = match m.as_str() {
                _ if !allowed => (403, vec![]),
                "PUT" => {
                    let parent = path.rsplit_once('/').unwrap().0.to_string();
                    if !s3 && !s2.dirs.lock().contains(&parent) {
                        (409, vec![])
                    } else {
                        f.insert(path, body);
                        (if s3 { 200 } else { 201 }, vec![])
                    }
                }
                "MKCOL" => {
                    let mut d = s2.dirs.lock();
                    if d.contains(&path) {
                        (405, vec![])
                    } else {
                        d.push(path);
                        (201, vec![])
                    }
                }
                "GET" if s3 && query.contains("list-type=2") => {
                    // Une clé par page, pour exercer la pagination.
                    let get =
                        |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)).map(unescape).unwrap_or_default();
                    let (prefix, after) = (get("prefix="), get("continuation-token="));
                    let keys: Vec<String> = f
                        .keys()
                        .filter_map(|k| k.strip_prefix("/seau/").map(String::from))
                        .filter(|k| k.starts_with(&prefix) && *k > after)
                        .collect();
                    let next =
                        (keys.len() > 1).then(|| format!("<NextContinuationToken>{}</NextContinuationToken>", keys[0]));
                    let k = keys.first().map(|k| format!("<Contents><Key>{k}</Key></Contents>")).unwrap_or_default();
                    (
                        200,
                        format!(
                            "<?xml version=\"1.0\"?><ListBucketResult>{k}{}</ListBucketResult>",
                            next.unwrap_or_default()
                        )
                        .into_bytes(),
                    )
                }
                "GET" | "HEAD" => f.get(&path).map_or((404, vec![]), |b| (200, b.clone())),
                "DELETE" => (if f.remove(&path).is_some() { 204 } else { 404 }, vec![]),
                "PROPFIND" => {
                    let known = f.contains_key(&path) || s2.dirs.lock().contains(&path);
                    let kids: String = f
                        .keys()
                        .filter(|k| k.rsplit_once('/').is_some_and(|x| x.0 == path) || **k == path)
                        .map(|k| format!("<d:response><d:href>{}</d:href></d:response>", k.replace('&', "&amp;")))
                        .collect();
                    if known {
                        (207, format!("<d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>{path}/</d:href></d:response>{kids}</d:multistatus>").into_bytes())
                    } else {
                        (404, vec![])
                    }
                }
                _ => (400, vec![]),
            };
            let _ = write!(s, "HTTP/1.1 {code} x\r\nContent-Length: {}\r\n\r\n", out.len());
            if m != "HEAD" {
                let _ = s.write_all(&out);
            }
        }
    });
    (st, port)
}

fn cloud_round_trip(
    patch: Value,
    secrets: &[(&str, &str)],
    check: impl Fn(&[(String, Vec<u8>)]),
    dump: impl Fn() -> Vec<(String, Vec<u8>)>,
) {
    let r = Rig::new();
    let song = track(&r.path("m"), "Lune - Chanson.wav", 123.0, 6.0);
    let ids = r.import(&[song]);
    r.call(json!({ "op": "trackUpdate", "id": ids[0], "patch": { "rating": 4 } }));
    let c = r.call(json!({ "op": "crateCreate", "name": "À emporter", "parent": null, "rules": null }));
    r.call(json!({ "op": "crateAdd", "id": c, "tracks": ids }));
    let setup = |r: &Rig| {
        r.call(json!({ "op": "settings", "patch": { "cloud": patch } }));
        for (k, v) in secrets {
            r.call(json!({ "op": "secretSet", "name": k, "value": v }));
        }
    };
    setup(&r);
    for _ in 0..3 {
        r.job(r.call(json!({ "op": "cloudPush" }))).unwrap();
        std::thread::sleep(Duration::from_millis(1_050));
    }
    let list = r.call(json!({ "op": "cloudList" }));
    assert_eq!(list.as_array().unwrap().len(), 2, "rotation : {list}");
    let sent = r.job(r.call(json!({ "op": "cloudPushFiles", "crates": [c] }))).unwrap();
    assert_eq!((sent["sent"].as_u64(), sent["kept"].as_u64()), (Some(1), Some(0)));
    let again = r.job(r.call(json!({ "op": "cloudPushFiles", "crates": [c] }))).unwrap();
    assert_eq!(again["kept"], 1);
    let files = dump();
    check(&files);
    for (n, b) in &files {
        assert!(b.starts_with(b"ODPENC1\0"), "{n} est chiffré");
        assert!(!b.windows(4).any(|w| w == b"RIFF"));
    }

    // Autre ordinateur : bibliothèque restaurée puis morceaux récupérés.
    let b = Rig::at(r.dir.clone(), "autre");
    setup(&b);
    b.app.secrets.set("cloud-passphrase", "fausse").unwrap();
    assert!(b.job(b.call(json!({ "op": "cloudRestore", "name": list[0] }))).is_err(), "mauvaise phrase");
    b.app.secrets.set("cloud-passphrase", "phrase longue").unwrap();
    assert!(b.try_call(json!({ "op": "cloudRestore", "name": "../../x.db" })).is_err());
    let f = b.job(b.call(json!({ "op": "cloudPullFiles" }))).unwrap();
    assert_eq!((f["received"].as_u64(), f["rejected"].as_u64()), (Some(1), Some(0)), "{f}");
    assert!(b.path("autre/music/Cloud/Lune - Chanson.wav").is_file());
    b.job(b.call(json!({ "op": "cloudRestore", "name": list[0] }))).unwrap();
    let b = b.restart("autre");
    let q = b.call(json!({ "op": "search", "query": { "text": "chanson", "limit": 5 } }));
    assert_eq!(q["tracks"][0]["rating"], 4, "{q}");
    assert!(
        std::fs::read_dir(b.path("autre/data/sauvegardes"))
            .unwrap()
            .flatten()
            .any(|e| { e.file_name().to_string_lossy().starts_with("avant-restauration") })
    );
}

#[test]
fn cloud_over_webdav() {
    let (s, port) = storage(false);
    s.dirs.lock().push("/dav".into());
    let d = s.clone();
    cloud_round_trip(
        json!({ "kind": "webdav", "url": format!("http://127.0.0.1:{port}/dav/"), "user": "moi", "keep": 2 }),
        &[("cloud", "secret"), ("cloud-passphrase", "phrase longue")],
        |f| {
            assert!(
                f.iter().all(|x| x.0.starts_with("/dav/opendeck/")),
                "{:?}",
                f.iter().map(|x| &x.0).collect::<Vec<_>>()
            )
        },
        move || d.files.lock().clone().into_iter().collect(),
    );
    assert!(s.log.lock().iter().any(|l| l.starts_with("DELETE")));
}

#[test]
fn cloud_over_s3() {
    let (s, port) = storage(true);
    cloud_round_trip(
        json!({ "kind": "s3", "url": format!("http://127.0.0.1:{port}"), "user": "clef", "bucket": "seau", "keep": 2 }),
        &[("cloud-secret-key", "tres/secret"), ("cloud-passphrase", "phrase longue")],
        |f| assert!(f.iter().all(|x| x.0.starts_with("/seau/opendeck/"))),
        move || s.files.lock().clone().into_iter().collect(),
    );
}

#[test]
fn cloud_over_a_shared_folder() {
    let d = Arc::new(tempfile::tempdir().unwrap());
    let d2 = d.clone();
    cloud_round_trip(
        json!({ "kind": "folder", "folder": d.path(), "keep": 2 }),
        &[("cloud-passphrase", "phrase longue")],
        |f| assert_eq!(f.len(), 4),
        move || {
            let mut out = vec![];
            for sub in ["bibliotheque", "morceaux"] {
                for e in std::fs::read_dir(d2.path().join("opendeck").join(sub)).unwrap().flatten() {
                    out.push((e.path().display().to_string(), std::fs::read(e.path()).unwrap()));
                }
            }
            out
        },
    );
}

#[test]
fn lights_follow_the_beat_over_artnet() {
    let Ok(u) = UdpSocket::bind("127.0.0.1:6454") else { return };
    u.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let r = Rig::new();
    let ids = r.import(&[track(&r.path("m"), "a.wav", 120.0, 12.0)]);
    r.load(0, ids[0]);
    r.deck_cmd(0, json!({ "t": "play" }));
    r.call(json!({ "op": "settings", "patch": { "dmx": { "enabled": true, "universe": 3, "fixtures": [1, 4], "mode": "beatChase" } } }));
    let mut b = [0u8; 600];
    let mut lit = std::collections::BTreeSet::new();
    for _ in 0..80 {
        let n = u.recv(&mut b).unwrap();
        assert!(n == 530 && &b[..8] == b"Art-Net\0" && b[14] == 3);
        for (i, at) in [18, 21].into_iter().enumerate() {
            if b[at + 2] > 100 {
                lit.insert(i);
            }
        }
    }
    assert_eq!(lit.len(), 2, "les deux projecteurs se sont allumés à tour de rôle");
    r.call(json!({ "op": "settings", "patch": { "dmx": { "enabled": false } } }));
    let mut last = 1;
    u.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    while let Ok(n) = u.recv(&mut b) {
        last = b[18..n].iter().map(|x| *x as u32).sum();
    }
    assert_eq!(last, 0, "extinction finale");
}

fn post_json(url: &str, body: &Value) -> (u16, String) {
    let a: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into();
    let mut r = a.post(url).header("Content-Type", "application/json").send(body.to_string().as_bytes()).unwrap();
    (r.status().as_u16(), r.body_mut().read_to_string().unwrap_or_default())
}

#[test]
fn phone_remote_drives_the_mix_and_nothing_else() {
    let r = Rig::new();
    let m = r.path("m");
    let ids = r.import(&[track(&m, "Nina - Premier.wav", 124.0, 20.0), track(&m, "Omar - Second.wav", 126.0, 20.0)]);
    r.load(0, ids[0]);
    // Le portail d'envoi seul ne donne aucun contrôle.
    let url = r.call(json!({ "op": "portalOpen" }))["url"].as_str().unwrap().to_string();
    assert_eq!(http("GET", &format!("{url}etat"), b"").0, 404);
    assert_eq!(post_json(&format!("{url}commande"), &json!({ "do": "play", "deck": 0 })).0, 404);
    let p = r.call(json!({ "op": "portalOpen", "remote": true }));
    assert!(p["remote"] == true && p["connected"] == false && p["secondsLeft"].as_u64().unwrap() > 20_000);
    let url = p["url"].as_str().unwrap().to_string();
    assert!(http("GET", &url, b"").1.contains("Crossfader"));
    assert!(http("GET", &format!("{url}envoi"), b"").1.contains("Envoyer des morceaux"));
    let state = || -> Value { serde_json::from_str(&http("GET", &format!("{url}etat"), b"").1).unwrap() };
    let send = |v: Value| post_json(&format!("{url}commande"), &v);
    assert_eq!(state()["decks"][0]["title"], "Premier");
    assert_eq!(r.state()["portal"]["connected"], true);
    let found: Value = serde_json::from_str(&http("GET", &format!("{url}recherche?q=omar"), b"").1).unwrap();
    assert!(found[0]["title"] == "Second" && found[0]["path"].is_null(), "aucun chemin ne sort : {found}");
    assert_eq!(send(json!({ "do": "load", "deck": 1, "id": found[0]["id"] })).0, 200);
    until("chargé depuis le téléphone", 10.0, || state()["decks"][1]["title"] == "Second" && r.deck(1).bpm > 0.0);
    for c in [
        json!({ "do": "play", "deck": 0 }),
        json!({ "do": "sync", "deck": 1 }),
        json!({ "do": "volume", "deck": 1, "value": 0.25 }),
        json!({ "do": "kill", "deck": 1, "band": 0, "on": true }),
        json!({ "do": "crossfader", "value": 1.0 }),
        json!({ "do": "master", "db": 12.0 }),
        json!({ "do": "loop", "deck": 0, "beats": 4.0 }),
    ] {
        assert_eq!(send(c.clone()).0, 200, "{c}");
    }
    until("commandes appliquées", 3.0, || {
        let s = r.st();
        s.decks[0].playing
            && s.decks[0].loop_active
            && s.decks[1].sync == 2
            && s.decks[1].eq_kill == 1
            && (s.decks[1].fader - 0.25).abs() < 0.01
            && s.crossfader > 0.99
            && s.master_db <= 0.0
    });
    // Deck en lecture : même protection que dans l'application.
    assert_eq!(send(json!({ "do": "load", "deck": 0, "id": ids[1] })).0, 422);
    for bad in [
        json!({ "op": "settings", "patch": {} }),
        json!({ "do": "play", "deck": 9 }),
        json!({ "do": "tracksRemove", "ids": ids }),
        json!({ "do": "volume", "deck": 0, "value": "x" }),
        json!({ "do": "hotcue", "deck": 0, "index": 200 }),
        json!({ "do": "play", "deck": 0, "shell": "rm" }),
    ] {
        assert_eq!(send(bad.clone()).0, 422, "{bad}");
    }
    // Un formulaire d'un autre site n'a pas le bon type de contenu.
    assert_eq!(http("POST", &format!("{url}commande"), br#"{"do":"play","deck":0}"#).0, 422);
    r.call(json!({ "op": "portalClose" }));
}

fn music_server(song: Vec<u8>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let l = log.clone();
    let port = serve(move |mut s| {
        let mut r = BufReader::new(s.try_clone().unwrap());
        while let Some(q) = head(&mut r) {
            let n: usize = q.headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            let mut body = vec![0u8; n];
            let _ = r.read_exact(&mut body);
            let target = q.line.split(' ').nth(1).unwrap().to_string();
            l.lock().push(target.clone());
            let arg = |k: &str| {
                target
                    .split(['?', '&'])
                    .find_map(|p| p.strip_prefix(&format!("{k}=")))
                    .map(unescape)
                    .unwrap_or_default()
            };
            let auth = q.headers.get("authorization").cloned().unwrap_or_default();
            // Empreinte de « secret » + sel, recalculée par le serveur comme le fait Navidrome.
            let good = {
                use md5::Digest as _;
                let h = md5::Md5::digest(format!("secret{}", arg("s")).as_bytes());
                arg("t") == h.iter().map(|b| format!("{b:02x}")).collect::<String>() && arg("u") == "dj"
            };
            let sub = |v: Value| (200, json!({ "subsonic-response": v }).to_string().into_bytes());
            let songs = json!([{ "id": "s1", "title": "Lagon", "artist": "Zoé", "album": "Bleu", "year": 2020, "duration": 6, "suffix": "wav" },
                               { "id": "faux", "title": "../../Piège", "artist": "X", "suffix": "mp3" }]);
            let jelly = auth.contains("Token=\"jeton123\"");
            let (code, out) = match target.split('?').next().unwrap() {
                p if p.starts_with("/rest/") && !good => sub(json!({ "status": "failed", "error": { "code": 40, "message": "Wrong" } })),
                "/rest/getAlbumList2.view" => sub(json!({ "status": "ok", "albumList2": { "album": [{ "id": "a1", "name": "Bleu", "artist": "Zoé", "songCount": 2 }] } })),
                "/rest/search3.view" => sub(json!({ "status": "ok", "searchResult3": { "song": songs } })),
                "/rest/getAlbum.view" => sub(json!({ "status": "ok", "album": { "song": songs } })),
                "/rest/download.view" if arg("id") == "s1" => (200, song.clone()),
                "/rest/download.view" => (200, b"<html>pas un mp3, vraiment pas du tout, et assez long pour le test</html>".to_vec()),
                "/Users/AuthenticateByName" => match serde_json::from_slice::<Value>(&body).unwrap() {
                    b if b["Username"] == "dj" && b["Pw"] == "secret" => {
                        (200, json!({ "AccessToken": "jeton123", "User": { "Id": "u-1" } }).to_string().into_bytes())
                    }
                    _ => (401, vec![]),
                },
                "/Users/u-1/Items" if jelly && target.contains("MusicAlbum") => (200, json!({ "Items": [{ "Id": "al", "Name": "Vert", "AlbumArtist": "Ida" }] }).to_string().into_bytes()),
                "/Users/u-1/Items" if jelly => (200, json!({ "Items": [{ "Id": "j1", "Name": "Forêt", "Artists": ["Ida", "Max"], "RunTimeTicks": 60_000_000i64, "MediaSources": [{ "Container": "wav", "Size": 9 }] }] }).to_string().into_bytes()),
                "/Items/j1/Download" if jelly => (200, song.clone()),
                _ => (404, vec![]),
            };
            let _ = write!(s, "HTTP/1.1 {code} x\r\nContent-Length: {}\r\n\r\n", out.len());
            let _ = s.write_all(&out);
        }
    });
    (port, log)
}

#[test]
fn personal_music_server() {
    let r = Rig::new();
    let song = std::fs::read(track(&r.path("m"), "x.wav", 125.0, 6.0)).unwrap();
    let (port, log) = music_server(song);
    assert!(r.try_call(json!({ "op": "serverSearch", "text": "" })).is_err(), "aucun mot de passe");
    let set = |kind: &str, url: String| {
        r.call(json!({ "op": "settings", "patch": { "server": { "kind": kind, "url": url, "user": "dj" } } }))
    };
    r.call(json!({ "op": "secretSet", "name": "server", "value": "faux" }));
    set("subsonic", format!("http://127.0.0.1:{port}/"));
    assert!(r.try_call(json!({ "op": "serverSearch", "text": "" })).unwrap_err().contains("mot de passe"));
    r.call(json!({ "op": "secretSet", "name": "server", "value": "secret" }));
    let a = r.call(json!({ "op": "serverSearch", "text": "" }));
    assert_eq!(a["albums"][0]["title"], "Bleu");
    let t = r.call(json!({ "op": "serverAlbum", "id": "a1" }));
    assert_eq!((t[0]["title"].as_str(), t[0]["format"].as_str()), (Some("Lagon"), Some("wav")));
    let pick = |t: &Value| json!({ "id": t["id"], "title": t["title"], "artist": t["artist"], "format": t["format"] });
    let done = r.job(r.call(json!({ "op": "serverFetch", "tracks": [pick(&t[0]), pick(&t[1])] }))).unwrap();
    assert_eq!((done["received"].as_u64(), done["failed"].as_array().unwrap().len()), (Some(1), 1), "{done}");
    assert!(r.path("app/music/Serveur/Zoé - Lagon.wav").is_file());
    assert!(!log.lock().iter().any(|l| l.contains("secret")), "le mot de passe ne voyage pas");

    set("jellyfin", format!("http://127.0.0.1:{port}"));
    let f = r.call(json!({ "op": "serverSearch", "text": "forêt & co" }));
    assert_eq!((f["tracks"][0]["artist"].as_str(), f["tracks"][0]["duration"].as_f64()), (Some("Ida, Max"), Some(6.0)));
    r.job(r.call(json!({ "op": "serverFetch", "tracks": [pick(&f["tracks"][0])] }))).unwrap();
    assert!(r.path("app/music/Serveur/Ida, Max - Forêt.wav").is_file());
    let left = std::fs::read_dir(r.path("app/music/Serveur")).unwrap().flatten().count();
    assert_eq!(left, 2, "aucun fichier temporaire oublié");
    until("importés", 10.0, || r.call(json!({ "op": "facets" }))["stats"]["tracks"] == 2);
    set("subsonic", "http://exemple.fr".into());
    assert!(r.try_call(json!({ "op": "serverSearch", "text": "a" })).unwrap_err().contains("HTTPS"));
    assert!(!r.state().to_string().contains("\"secret\""));
}
