//! Sources musicales contre de faux services locaux : connexion, playlists, lecture en flux, coupures, refus.

mod common;

use std::io::{BufReader, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use common::net::*;
use common::*;
use opendeck_core::sources::Endpoints;
use parking_lot::Mutex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn prefs(r: &Rig, v: Value) {
    r.call(json!({ "op": "settings", "patch": v }));
}

fn secret(r: &Rig, name: &str, value: &str) {
    r.call(json!({ "op": "secretSet", "name": name, "value": value }));
}

fn browse(r: &Rig, source: &str, more: Value) -> Result<Value, String> {
    let mut q = json!({ "op": "sourceBrowse", "source": source });
    q.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    r.try_call(q)
}

/// Ce que l'interface renvoie d'un morceau affiché.
fn pick(t: &Value) -> Value {
    json!({ "id": t["id"], "title": t["title"], "artist": t["artist"], "album": t["album"], "duration": t["duration"],
        "format": t["format"], "link": t["link"] })
}

fn playlist(r: &Rig, id: &Value) -> Vec<Value> {
    let q = json!({ "op": "search", "query": { "crateId": id, "limit": 100, "sort": "position" } });
    r.call(q)["tracks"].as_array().unwrap().clone()
}

/// Adresses des faux services. Le port de retour est libre : plusieurs essais tournent à la fois.
fn fake(r: &Rig, port: u16) {
    let u = format!("http://127.0.0.1:{port}");
    r.app.set_source_endpoints(Endpoints {
        lyrics_api: u.clone(),
        spotify_api: format!("{u}/v1"),
        spotify_login: u.clone(),
        deezer_api: u.clone(),
        soundcloud_api: u.clone(),
        soundcloud_login: u.clone(),
        callback_port: 0,
        media: vec![format!("{u}/")],
        browser: false,
    });
}

/// Le navigateur de l'utilisateur : suit l'adresse de retour avec ce code et cet état.
fn come_back(url: &str, state: Option<&str>, more: &str) -> u16 {
    let q = |k: &str| unescape(url.split(['?', '&']).find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap());
    let state = state.map_or_else(|| q("state"), String::from);
    let to = format!("{}?{more}&state={state}", q("redirect_uri"));
    let r = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent().get(&to).call();
    r.unwrap().status().as_u16()
}

// --- Serveurs personnels ---------------------------------------------------------------------------------

fn music_server(song: Vec<u8>) -> (u16, Arc<Mutex<Vec<String>>>) {
    web(move |q| {
        // Empreinte de « secret » + sel, recalculée par le serveur comme le fait Navidrome.
        let good = {
            use md5::Digest as _;
            let h = md5::Md5::digest(format!("secret{}", q.arg("s")).as_bytes());
            q.arg("t") == h.iter().map(|b| format!("{b:02x}")).collect::<String>() && q.arg("u") == "dj"
        };
        let sub = |mut v: Value| {
            v["status"] = json!("ok");
            json_ok(json!({ "subsonic-response": v }))
        };
        let songs = json!([
            { "id": "s1", "title": "Lagon", "artist": "Zoé", "album": "Bleu", "year": 2020, "duration": 6, "suffix": "wav", "coverArt": "c1" },
            { "id": "faux", "title": "../../Piège", "artist": "X", "suffix": "mp3" }]);
        let jelly = q.header("authorization").contains("Token=\"jeton123\"");
        let forest = json!({ "Items": [{ "Id": "j1", "Name": "Forêt", "Artists": ["Ida", "Max"], "RunTimeTicks": 60_000_000i64,
            "MediaSources": [{ "Container": "wav", "Size": 9 }] }] });
        match q.path.as_str() {
            p if p.starts_with("/rest/") && !good => json_ok(
                json!({ "subsonic-response": { "status": "failed", "error": { "code": 40, "message": "Wrong" } } }),
            ),
            "/rest/ping.view" => sub(json!({})),
            "/rest/getAlbumList2.view" => sub(
                json!({ "albumList2": { "album": [{ "id": "a1", "name": "Bleu", "artist": "Zoé", "songCount": 2 }] } }),
            ),
            "/rest/getPlaylists.view" => {
                sub(json!({ "playlists": { "playlist": [{ "id": "p1", "name": "Été", "songCount": 2 }] } }))
            }
            "/rest/getPlaylist.view" if q.arg("id") == "p1" => sub(json!({ "playlist": { "entry": songs } })),
            "/rest/getStarred2.view" => sub(json!({ "starred2": { "song": [songs[0]] } })),
            "/rest/search3.view" => sub(json!({ "searchResult3": { "song": songs } })),
            "/rest/getAlbum.view" => sub(json!({ "album": { "song": songs } })),
            "/rest/getCoverArt.view" => (200, String::new(), b"\x89PNG\r\n\x1a\n____________".to_vec()),
            "/rest/download.view" if q.arg("id") == "s1" => (200, String::new(), song.clone()),
            "/rest/download.view" => (
                200,
                String::new(),
                b"<html>pas un mp3, vraiment pas du tout, et assez long pour le test</html>".to_vec(),
            ),
            "/Users/AuthenticateByName" => match serde_json::from_slice::<Value>(&q.body).unwrap() {
                b if b["Username"] == "dj" && b["Pw"] == "secret" => {
                    json_ok(json!({ "AccessToken": "jeton123", "User": { "Id": "u-1" } }))
                }
                _ => (401, String::new(), vec![]),
            },
            "/Users/u-1/Items" if jelly && q.target.contains("MusicAlbum") => {
                json_ok(json!({ "Items": [{ "Id": "al", "Name": "Vert", "AlbumArtist": "Ida" }] }))
            }
            "/Users/u-1/Items" if jelly && q.target.contains("Playlist") => {
                json_ok(json!({ "Items": [{ "Id": "pl", "Name": "Nuit", "ChildCount": 1 }] }))
            }
            "/Users/u-1/Items" | "/Playlists/pl/Items" if jelly => json_ok(forest),
            "/Items/j1/Download" if jelly => (200, String::new(), song.clone()),
            _ => (404, String::new(), vec![]),
        }
    })
}

#[test]
fn personal_music_server() {
    let r = Rig::new();
    let song = std::fs::read(track(&r.path("m"), "x.wav", 125.0, 6.0)).unwrap();
    let (port, log) = music_server(song);
    assert!(browse(&r, "server", json!({})).is_err(), "aucun mot de passe");
    let set = |kind: &str, url: String| prefs(&r, json!({ "server": { "kind": kind, "url": url, "user": "dj" } }));
    secret(&r, "server", "faux");
    set("subsonic", format!("http://127.0.0.1:{port}/"));
    assert!(browse(&r, "server", json!({})).unwrap_err().contains("mot de passe"));
    secret(&r, "server", "secret");
    let home = browse(&r, "server", json!({})).unwrap();
    let kinds: Vec<_> = home["lists"].as_array().unwrap().iter().map(|l| l["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["likes", "playlist", "album"]);
    assert_eq!(home["lists"][2]["title"], "Bleu");
    let t = browse(&r, "server", json!({ "list": home["lists"][2]["id"] })).unwrap()["tracks"].clone();
    assert_eq!(
        (t[0]["title"].as_str(), t[0]["format"].as_str(), &t[0]["local"]),
        (Some("Lagon"), Some("wav"), &Value::Null)
    );
    let cover = |reference: &Value| {
        r.app.blob(
            serde_json::from_value(json!({ "blob": "sourceCover", "source": "server", "reference": reference }))
                .unwrap(),
        )
    };
    assert_eq!(cover(&t[0]["cover"]).unwrap().unwrap().mime, "image/png");

    let done = r
        .job(r.call(json!({ "op": "sourceFetch", "source": "server", "tracks": [pick(&t[0]), pick(&t[1])] })))
        .unwrap();
    assert_eq!((done["received"].as_u64(), done["failed"].as_array().unwrap().len()), (Some(1), 1), "{done}");
    assert!(r.path("app/music/Serveur/Zoé - Lagon.wav").is_file());
    assert!(!log.lock().iter().any(|l| l.contains("secret")), "le mot de passe ne voyage pas");
    let star = browse(&r, "server", json!({ "list": "star:" })).unwrap();
    assert!(star["tracks"][0]["local"].is_i64(), "le fichier copié est reconnu : {star}");

    // Une playlist du serveur devient une playlist locale, jouable sans rien copier.
    let sync = || {
        r.job(r.call(json!({ "op": "sourceSync", "source": "server", "list": "playlist:p1", "name": "Été" }))).unwrap()
    };
    let s = sync();
    assert_eq!((s["total"].as_u64(), s["matched"].as_u64()), (Some(2), Some(1)));
    assert_eq!(playlist(&r, &s["crate"]).len(), 2);
    assert_eq!(sync()["crate"], s["crate"], "la même playlist est mise à jour");
    assert_eq!(playlist(&r, &s["crate"]).len(), 2);
    let home = browse(&r, "server", json!({})).unwrap();
    assert!(home["lists"][1]["synced"].is_i64());

    set("jellyfin", format!("http://127.0.0.1:{port}"));
    let home = browse(&r, "server", json!({})).unwrap();
    assert_eq!((home["lists"][1]["title"].as_str(), home["lists"][2]["title"].as_str()), (Some("Nuit"), Some("Vert")));
    assert_eq!(browse(&r, "server", json!({ "list": "playlist:pl" })).unwrap()["tracks"][0]["title"], "Forêt");
    let f = browse(&r, "server", json!({ "text": "forêt & co" })).unwrap();
    assert_eq!((f["tracks"][0]["artist"].as_str(), f["tracks"][0]["duration"].as_f64()), (Some("Ida, Max"), Some(6.0)));
    r.job(r.call(json!({ "op": "sourceFetch", "source": "server", "tracks": [pick(&f["tracks"][0])] }))).unwrap();
    assert!(r.path("app/music/Serveur/Ida, Max - Forêt.wav").is_file());
    let left = std::fs::read_dir(r.path("app/music/Serveur")).unwrap().flatten().count();
    assert_eq!(left, 2, "aucun fichier temporaire oublié");
    set("subsonic", "http://exemple.fr".into());
    assert!(browse(&r, "server", json!({ "text": "a" })).unwrap_err().contains("HTTPS"));
    assert!(!r.state().to_string().contains("\"secret\""));
}

/// Dossier WebDAV dont la première réception est lente, puis coupée au milieu du morceau.
fn slow_folder(song: Vec<u8>, go: Arc<AtomicBool>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let (l, gets) = (log.clone(), AtomicUsize::new(0));
    let port = serve(move |mut s| {
        let mut r = BufReader::new(s.try_clone().unwrap());
        while let Some(q) = head(&mut r) {
            let n: usize = q.headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            std::io::copy(&mut std::io::Read::take(&mut r, n as u64), &mut std::io::sink()).unwrap();
            let range = q.headers.get("range").cloned().unwrap_or_default();
            l.lock().push(format!("{} {range}", q.line));
            let mut reply = |code: u16, extra: &str, out: &[u8], announced: usize| {
                let _ = write!(s, "HTTP/1.1 {code} x\r\n{extra}Content-Length: {announced}\r\n\r\n");
                let _ = s.write_all(out);
            };
            let good = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("dj:clé"));
            if q.headers.get("authorization") != Some(&good) {
                reply(401, "", &[], 0);
                continue;
            }
            let item = |h: &str, size: usize| {
                let kind = if size == 0 { "<d:collection/>" } else { "" };
                format!(
                    "<d:response><d:href>{h}</d:href><d:propstat><d:prop><d:resourcetype>{kind}</d:resourcetype><d:getcontentlength>{size}</d:getcontentlength></d:prop></d:propstat></d:response>"
                )
            };
            let list = |v: &[String]| {
                format!("<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\">{}</d:multistatus>", v.concat())
            };
            match q.line.split(' ').take(2).collect::<Vec<_>>()[..] {
                ["PROPFIND", "/dav/"] => {
                    let x = list(&[
                        item("/dav/", 0),
                        item("/dav/Techno%20%26%20co/", 0),
                        item("/dav/notes.txt", 3),
                        item("/dav/.cache/", 0),
                    ]);
                    reply(207, "", x.as_bytes(), x.len());
                }
                ["PROPFIND", "/dav/Techno%20%26%20co/"] => {
                    let x = list(&[
                        item("/dav/Techno%20%26%20co/", 0),
                        item("/dav/Techno%20%26%20co/Zo%C3%A9%20-%20Lagon.wav", song.len()),
                    ]);
                    reply(207, "", x.as_bytes(), x.len());
                }
                ["GET", "/dav/Techno%20%26%20co/Zo%C3%A9%20-%20Lagon.wav"] if range.is_empty() => {
                    if gets.fetch_add(1, Ordering::SeqCst) > 0 {
                        reply(200, "", &song, song.len());
                        continue;
                    }
                    // Un tiers du fichier, une attente, puis la ligne coupe.
                    reply(200, "", &song[..song.len() / 3], song.len());
                    while !go.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    let _ = s.shutdown(std::net::Shutdown::Both);
                    return;
                }
                ["GET", _] if !range.is_empty() => {
                    let at: usize = range.trim_start_matches("bytes=").trim_end_matches('-').parse().unwrap();
                    let total = song.len();
                    let extra = format!("Content-Range: bytes {at}-{}/{total}\r\n", total - 1);
                    reply(206, &extra, &song[at..], total - at);
                }
                _ => reply(404, "", &[], 0),
            }
        }
    });
    (port, log)
}

#[test]
fn a_remote_track_plays_while_it_arrives() {
    let r = Rig::new();
    let song = std::fs::read(track(&r.path("m"), "x.wav", 125.0, 24.0)).unwrap();
    let go = Arc::new(AtomicBool::new(false));
    let (port, log) = slow_folder(song.clone(), go.clone());
    prefs(&r, json!({ "sources": { "davUrl": format!("http://127.0.0.1:{port}/dav"), "davUser": "dj" } }));
    secret(&r, "dav", "faux");
    assert!(browse(&r, "webdav", json!({})).unwrap_err().contains("mot de passe"));
    secret(&r, "dav", "clé");
    let home = browse(&r, "webdav", json!({})).unwrap();
    assert_eq!(
        home["lists"].as_array().unwrap().len(),
        1,
        "ni fichier caché, ni ce qui n'est pas de la musique : {home}"
    );
    assert_eq!(
        (home["lists"][0]["title"].as_str(), home["lists"][0]["kind"].as_str()),
        (Some("Techno & co"), Some("folder"))
    );
    let l = browse(&r, "webdav", json!({ "list": home["lists"][0]["id"] })).unwrap();
    assert_eq!((l["tracks"][0]["artist"].as_str(), l["tracks"][0]["title"].as_str()), (Some("Zoé"), Some("Lagon")));
    let found = browse(&r, "webdav", json!({ "text": "zoe lagon" })).unwrap();
    assert_eq!(found["tracks"][0]["id"], l["tracks"][0]["id"], "la recherche ignore les accents");

    r.call(json!({ "op": "sourceLoad", "source": "webdav", "track": pick(&l["tracks"][0]), "deck": 0, "play": true }));
    until("lecture du début", 15.0, || r.deck(0).playing && r.deck(0).position > 0.5);
    let id = r.state()["decks"][0]["track"]["id"].as_i64().unwrap();
    let t = |r: &Rig| r.call(json!({ "op": "track", "id": id }));
    assert_eq!(t(&r)["analyzed"], false, "le fichier n'est pas encore entier");
    go.store(true, Ordering::SeqCst);
    until("fichier entier et analysé", 60.0, || t(&r)["analyzed"] == true);
    assert!((t(&r)["bpm"].as_f64().unwrap() - 125.0).abs() < 0.5);
    let asked = log.lock().clone();
    let resumed = asked.iter().find(|l| l.contains("bytes=")).expect("reprise après la coupure");
    assert!(resumed.ends_with(&format!("bytes={}-", song.len() / 3)), "aucun octet redemandé : {resumed}");
    let file = std::path::PathBuf::from(t(&r)["path"].as_str().unwrap());
    assert!(std::fs::read(&file).unwrap() == song, "la copie est identique");
    assert!(r.deck(0).playing, "la coupure n'a pas arrêté le morceau");
    until("la grille est arrivée sur le deck", 10.0, || r.deck(0).bpm > 100.0);

    // Repères et playlists comme pour un fichier local ; le cache vidé, le morceau revient du serveur.
    r.deck_cmd(0, json!({ "t": "hotcueAssign", "index": 2, "sec": 4.0 }));
    until("repère enregistré", 10.0, || {
        r.call(json!({ "op": "trackDetails", "id": id }))["cues"].as_array().unwrap().len() == 1
    });
    r.deck_cmd(0, json!({ "t": "pause" }));
    until("pause", 5.0, || !r.deck(0).playing);
    r.call(json!({ "op": "eject", "deck": 0 }));
    std::fs::remove_file(&file).unwrap();
    r.call(json!({ "op": "relocate", "roots": [] }));
    r.call(json!({ "op": "load", "deck": 1, "id": id }));
    until("revenu du serveur", 20.0, || file.is_file());
    assert_eq!(t(&r)["missing"], false);
    until("repère retrouvé", 10.0, || r.deck(1).hotcues[2].is_some());
    let again = browse(&r, "webdav", json!({ "list": "dir:Techno & co" })).unwrap();
    assert_eq!(again["tracks"][0]["local"].as_i64(), Some(id));

    // Une clé USB reçoit le vrai fichier, même absent du cache.
    let c = r.call(json!({ "op": "crateCreate", "name": "Clé" }));
    let c = c.as_i64().or_else(|| c["id"].as_i64()).unwrap();
    r.call(json!({ "op": "crateAdd", "id": c, "tracks": [id] }));
    r.call(json!({ "op": "eject", "deck": 1 }));
    std::fs::remove_file(&file).unwrap();
    let usb = r.path("usb");
    std::fs::create_dir_all(&usb).unwrap();
    r.job(r.call(json!({ "op": "exportUsb", "dir": usb, "crates": [c] }))).unwrap();
    assert!(file.is_file());

    // L'autre compte ne peut pas servir ce morceau.
    prefs(&r, json!({ "sources": { "davUser": "autre" } }));
    std::fs::remove_file(&file).unwrap();
    assert!(r.try_call(json!({ "op": "load", "deck": 2, "id": id })).is_ok());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!file.exists());
}

// --- Services à compte -----------------------------------------------------------------------------------

#[derive(Default)]
struct Account {
    challenge: Mutex<String>,
    /// Numéro du jeton d'accès valable.
    good: AtomicUsize,
    /// Refuse désormais tout renouvellement.
    revoked: AtomicBool,
    busy: AtomicUsize,
}

impl Account {
    /// Échange d'un code ou d'un jeton de renouvellement, comme Spotify et SoundCloud.
    fn token(&self, q: &Ask) -> Reply {
        let no = (400, String::new(), br#"{"error":"invalid_grant"}"#.to_vec());
        let n = self.good.load(Ordering::SeqCst);
        match q.arg("grant_type").as_str() {
            "authorization_code" => {
                let sum = Sha256::digest(q.arg("code_verifier").as_bytes());
                let sum = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sum);
                if q.arg("code") != "bon" || sum != *self.challenge.lock() {
                    return no;
                }
            }
            // Chaque jeton de renouvellement ne sert qu'une fois.
            "refresh_token" if self.revoked.load(Ordering::SeqCst) || q.arg("refresh_token") != format!("r{n}") => {
                return no;
            }
            _ => {}
        }
        self.good.store(n + 1, Ordering::SeqCst);
        json_ok(
            json!({ "access_token": format!("acces-{}", n + 1), "refresh_token": format!("r{}", n + 1), "expires_in": 3600 }),
        )
    }

    fn allows(&self, q: &Ask, scheme: &str) -> bool {
        q.header("authorization") == format!("{scheme} acces-{}", self.good.load(Ordering::SeqCst))
    }
}

/// Connexion complète, avec d'abord une visite malveillante qui ne connaît pas `state`.
fn connect(r: &Rig, source: &str, a: &Account) -> Result<Value, String> {
    let c = r.call(json!({ "op": "sourceConnect", "source": source }));
    let url = c["url"].as_str().unwrap();
    assert!(url.contains("code_challenge_method=S256") && !url.contains("code_verifier"));
    *a.challenge.lock() = url.split('&').find_map(|p| p.strip_prefix("code_challenge=")).unwrap().into();
    assert_eq!(come_back(url, Some("devine"), "code=vole"), 404);
    assert_eq!(come_back(url, None, "code=bon"), 200);
    r.job(c["job"].clone())
}

#[test]
fn spotify_lists_find_their_local_files() {
    let r = Rig::new();
    let m = r.path("m");
    let ids = r.import(&[track(&m, "Zoé - Lagon.wav", 125.0, 8.0), track(&m, "Ida - Forêt.wav", 120.0, 8.0)]);
    let a = Arc::new(Account::default());
    let s = a.clone();
    let song = |id: &str, title: &str, artist: &str, ms: u64| {
        json!({ "id": id, "name": title, "artists": [{ "name": artist }], "duration_ms": ms, "album": { "name": "Bleu", "release_date": "2020-05-01",
            "images": [{ "url": "https://i.scdn.co/image/x", "width": 300 }] }, "external_urls": { "spotify": format!("https://open.spotify.com/track/{id}") } })
    };
    let (port, log) = web(move |q| match q.path.as_str() {
        "/api/token" => s.token(q),
        p if p.starts_with("/v1") && !s.allows(q, "Bearer") => (401, String::new(), vec![]),
        // Un refus pour cadence trop élevée, puis la réponse.
        "/v1/me" if s.busy.fetch_add(1, Ordering::SeqCst) < 1 => (429, "Retry-After: 1\r\n".into(), vec![]),
        "/v1/me" => json_ok(json!({ "id": "u1", "display_name": "DJ Milieu" })),
        "/v1/me/playlists" => json_ok(
            json!({ "items": [{ "id": "pl", "name": "Été", "owner": { "display_name": "DJ" }, "items": { "total": 3 }, "images": [] }], "next": null }),
        ),
        "/v1/playlists/pl/items" if q.arg("offset") == "0" => json_ok(json!({ "next": "suite", "items": [
            { "item": song("1", "Lagon (Original Mix)", "Zoe", 9_000) },
            { "track": song("2", "Forêt", "Ida", 60_000) }, { "item": null }] })),
        "/v1/playlists/pl/items" => {
            json_ok(json!({ "next": null, "items": [{ "item": song("3", "Inconnu", "Max", 200_000) }] }))
        }
        "/v1/search" => json_ok(json!({ "tracks": { "items": [song("1", "Lagon", "Zoé", 8_000)], "next": null } })),
        _ => (404, String::new(), vec![]),
    });
    fake(&r, port);
    assert!(r.try_call(json!({ "op": "sourceConnect", "source": "spotify" })).unwrap_err().contains("Client ID"));
    prefs(&r, json!({ "sources": { "spotifyClient": " abc-123 \n" } }));
    assert_eq!(connect(&r, "spotify", &a).unwrap()["account"], "DJ Milieu");
    let view = |id: &str| {
        r.call(json!({ "op": "sources" })).as_array().unwrap().iter().find(|s| s["id"] == id).unwrap().clone()
    };
    let v = view("spotify");
    assert_eq!(
        (v["ready"].as_bool(), v["account"].as_str(), v["capability"].as_str()),
        (Some(true), Some("DJ Milieu"), Some("lists"))
    );

    let home = browse(&r, "spotify", json!({})).unwrap();
    assert_eq!((home["lists"][0]["kind"].as_str(), home["lists"][1]["tracks"].as_u64()), (Some("likes"), Some(3)));
    let l = browse(&r, "spotify", json!({ "list": "pl" })).unwrap();
    // Même titre malgré la version et l'accent, durée à une seconde près ; la durée très différente ne trompe pas.
    assert_eq!((l["tracks"][0]["local"].as_i64(), &l["tracks"][1]["local"]), (Some(ids[0]), &Value::Null));
    assert_eq!(l["tracks"][0]["link"], "https://open.spotify.com/track/1");

    let s = r.job(r.call(json!({ "op": "sourceSync", "source": "spotify", "list": "pl", "name": "Été" }))).unwrap();
    assert_eq!((s["total"].as_u64(), s["matched"].as_u64(), s["missing"].as_u64()), (Some(3), Some(1), Some(2)), "{s}");
    assert_eq!(playlist(&r, &s["crate"])[0]["id"].as_i64(), Some(ids[0]));
    let w = r.call(json!({ "op": "wanted" }));
    assert_eq!(w.as_array().unwrap().len(), 2, "{w}");

    let shown =
        json!({ "op": "sourceMatch", "source": "spotify", "tracks": [pick(&l["tracks"][0]), pick(&l["tracks"][1])] });
    assert_eq!(r.call(shown), json!([ids[0], null]));

    // Aucun audio, sous aucune forme.
    for op in [
        json!({ "op": "sourceLoad", "source": "spotify", "track": pick(&l["tracks"][0]), "deck": 0 }),
        json!({ "op": "sourceAdd", "source": "spotify", "tracks": [pick(&l["tracks"][0])] }),
        json!({ "op": "sourceFetch", "source": "spotify", "tracks": [pick(&l["tracks"][0])] }),
        json!({ "op": "sourceClip", "source": "spotify", "id": "1" }),
    ] {
        assert!(r.try_call(op.clone()).is_err(), "{op}");
    }

    // Le titre manquant arrive : il rejoint sa playlist et quitte la liste d'achats.
    r.import(&[track(&m, "Max - Inconnu.wav", 122.0, 200.0)]);
    until("titre arrivé rangé", 10.0, || r.call(json!({ "op": "wanted" })).as_array().unwrap().len() == 1);
    assert_eq!(playlist(&r, &s["crate"]).len(), 2);

    let text = format!("{}{}", r.state(), r.call(json!({ "op": "secrets" })));
    assert!(!text.contains("acces-") && !text.contains("token"), "aucun jeton ne sort du cœur");
    assert!(!log.lock().iter().any(|l| l.contains("acces-")), "le jeton ne passe jamais dans une adresse");

    // Connexion révoquée chez Spotify : on le dit, puis déconnexion.
    a.revoked.store(true, Ordering::SeqCst);
    a.good.store(90, Ordering::SeqCst);
    assert!(browse(&r, "spotify", json!({ "text": "lagon" })).unwrap_err().contains("Reconnectez-vous"));
    assert_eq!(view("spotify")["ready"], false);
    r.call(json!({ "op": "sourceDisconnect", "source": "spotify" }));
    let w = r.call(json!({ "op": "wanted" }));
    assert_eq!((w[0]["source"].as_str(), w[0]["link"].as_str()), (Some(""), Some("")), "plus aucune trace du service");
    assert!(view("spotify")["account"].is_null());
}

#[test]
fn soundcloud_renews_single_use_tokens() {
    let r = Rig::new();
    let a = Arc::new(Account::default());
    let s = a.clone();
    let host = Arc::new(Mutex::new(String::new()));
    let h = host.clone();
    let (port, log) = web(move |q| {
        let t = |n: u32| {
            json!({ "urn": format!("soundcloud:tracks:{n}"), "title": format!("Titre {n}"), "duration": 1000 * n, "user": { "username": "Zoé" },
            "permalink_url": format!("https://soundcloud.com/zoe/{n}"), "access": "playable" })
        };
        match q.path.as_str() {
            "/oauth/token" if q.arg("client_secret") == "s3cret" => s.token(q),
            "/disconnect" => (204, String::new(), vec![]),
            _ if !s.allows(q, "OAuth") => (401, String::new(), vec![]),
            "/me" => json_ok(json!({ "username": "zoe" })),
            "/me/playlists" => json_ok(
                json!({ "collection": [{ "urn": "soundcloud:playlists:7", "title": "Nuit", "track_count": 2 }] }),
            ),
            "/me/likes/tracks" if q.arg("cursor").is_empty() => {
                json_ok(json!({ "collection": [t(1)], "next_href": format!("{}/me/likes/tracks?cursor=2", h.lock()) }))
            }
            "/me/likes/tracks" => json_ok(json!({ "collection": [t(2)], "next_href": "http://127.0.0.1:1/vol" })),
            _ => (404, String::new(), vec![]),
        }
    });
    *host.lock() = format!("http://127.0.0.1:{port}");
    fake(&r, port);
    prefs(&r, json!({ "sources": { "soundcloudClient": "id42" } }));
    assert!(
        r.try_call(json!({ "op": "sourceConnect", "source": "soundcloud" })).unwrap_err().contains("Client Secret")
    );
    secret(&r, "soundcloud-secret", "s3cret");
    // Refus dans le navigateur.
    let c = r.call(json!({ "op": "sourceConnect", "source": "soundcloud" }));
    come_back(c["url"].as_str().unwrap(), None, "error=access_denied");
    assert!(r.job(c["job"].clone()).unwrap_err().contains("refusée"));
    assert_eq!(connect(&r, "soundcloud", &a).unwrap()["account"], "zoe");

    // Le service invalide le jeton d'accès : le renouvellement est gardé, deux fois de suite.
    for _ in 0..2 {
        let n = a.good.load(Ordering::SeqCst);
        // Oublie le jeton d'accès, qui ne vit qu'en mémoire : comme après un redémarrage.
        fake(&r, port);
        assert_eq!(browse(&r, "soundcloud", json!({})).unwrap()["lists"][1]["title"], "Nuit");
        assert_eq!(a.good.load(Ordering::SeqCst), n + 1);
    }
    let l = browse(&r, "soundcloud", json!({ "list": "likes" })).unwrap();
    assert_eq!((l["tracks"][0]["title"].as_str(), l["tracks"][0]["duration"].as_f64()), (Some("Titre 1"), Some(1.0)));
    let l = browse(&r, "soundcloud", json!({ "list": "likes", "cursor": l["next"] })).unwrap();
    assert_eq!(l["tracks"][0]["title"], "Titre 2");
    // Une suite qui mène ailleurs n'est pas suivie : la première page revient, le jeton reste ici.
    let l = browse(&r, "soundcloud", json!({ "list": "likes", "cursor": l["next"] })).unwrap();
    assert_eq!(l["tracks"][0]["title"], "Titre 1");
    let refused = json!({ "op": "sourceLoad", "source": "soundcloud", "track": pick(&l["tracks"][0]), "deck": 0 });
    assert!(r.try_call(refused).is_err());
    r.call(json!({ "op": "sourceDisconnect", "source": "soundcloud" }));
    assert!(log.lock().iter().any(|l| l.starts_with("POST /disconnect")));
}

#[test]
fn deezer_public_lists_and_clips() {
    let r = Rig::new();
    let clip = std::fs::read(track(&r.path("m"), "clip.wav", 125.0, 3.0)).unwrap();
    let mode = Arc::new(AtomicUsize::new(0));
    let (m, host) = (mode.clone(), Arc::new(Mutex::new(String::new())));
    let h = host.clone();
    let (port, _) = web(move |q| {
        let t = json!({ "id": 3135556, "title": "Lagon", "duration": 200, "artist": { "name": "Zoé" }, "album": { "title": "Bleu", "cover_medium": "" },
            "link": "https://www.deezer.com/track/3135556", "preview": format!("{}/clip.mp3", h.lock()) });
        match (m.load(Ordering::SeqCst), q.path.as_str()) {
            (1, _) => {
                json_ok(json!({ "error": { "type": "Exception", "message": "Quota limit exceeded", "code": 4 } }))
            }
            (2, _) => (403, String::new(), vec![]),
            (_, "/user/2529/playlists") => json_ok(json!({ "data": [
                { "id": 1, "title": "Coups de cœur", "is_loved_track": true, "nb_tracks": 1, "creator": { "name": "DJ" } }, { "id": 908, "title": "Été", "nb_tracks": 1 }] })),
            (_, "/playlist/908/tracks" | "/search") => json_ok(json!({ "data": [t] })),
            (_, "/track/3135556") => json_ok(t),
            (_, "/clip.mp3") => (200, String::new(), clip.clone()),
            _ => json_ok(json!({ "error": { "type": "DataException", "message": "no data", "code": 800 } })),
        }
    });
    *host.lock() = format!("http://127.0.0.1:{port}");
    fake(&r, port);
    assert!(browse(&r, "deezer", json!({})).is_err(), "éteint tant que l'utilisateur ne l'a pas activé");
    prefs(&r, json!({ "sources": { "deezer": true, "deezerProfile": "https://www.deezer.com/fr/profile/2529" } }));
    let home = browse(&r, "deezer", json!({})).unwrap();
    assert_eq!((home["lists"][0]["kind"].as_str(), home["lists"][1]["id"].as_str()), (Some("likes"), Some("908")));
    for q in [
        json!({ "list": "908" }),
        json!({ "text": "lagon" }),
        json!({ "text": "https://www.deezer.com/fr/playlist/908?x=1" }),
    ] {
        assert_eq!(browse(&r, "deezer", q).unwrap()["tracks"][0]["title"], "Lagon");
    }
    r.call(json!({ "op": "sourceClip", "source": "deezer", "id": "3135556" }));
    assert_eq!(r.state()["timeline"]["track"], "deezer:3135556");
    r.call(json!({ "op": "previewStop" }));
    assert!(std::fs::read_dir(r.path("app/cache/flux")).map_or(0, Iterator::count) == 0, "l'extrait n'est pas écrit");
    assert!(r.try_call(json!({ "op": "sourceClip", "source": "deezer", "id": "../x" })).is_err());
    assert!(browse(&r, "deezer", json!({ "list": "404" })).unwrap_err().contains("Introuvable"));
    mode.store(1, Ordering::SeqCst);
    assert!(browse(&r, "deezer", json!({ "text": "a" })).unwrap_err().contains("trop de demandes"));
    mode.store(2, Ordering::SeqCst);
    assert!(browse(&r, "deezer", json!({ "text": "a" })).is_err());
}

#[test]
fn lists_from_files_and_exports_to_other_software() {
    let r = Rig::new();
    let m = r.path("m");
    let ids = r.import(&[track(&m, "Zoé - Lagon.wav", 125.0, 8.0)]);
    let csv = r.path("Ma liste.csv");
    std::fs::write(&csv, "Track Name,Artist Name(s),Duration (ms)\nLagon,Zoe,8200\n\"=cmd()\",Max,180000\n").unwrap();
    let d = r.job(r.call(json!({ "op": "listImport", "path": csv }))).unwrap();
    assert_eq!((d["total"].as_u64(), d["matched"].as_u64(), d["missing"].as_u64()), (Some(2), Some(1), Some(1)), "{d}");
    r.call(json!({ "op": "wantedAdd", "source": null, "tracks": [{ "title": "Autre", "artist": "Ida", "link": "https://pirate.net/x" }] }));
    let w = r.call(json!({ "op": "wanted" }));
    assert_eq!(w.as_array().unwrap().len(), 2);
    assert!(!w.to_string().contains("pirate"));
    for f in ["achats.csv", "achats.m3u8"] {
        r.call(json!({ "op": "wantedExport", "path": r.path(f) }));
        assert!(std::fs::read_to_string(r.path(f)).unwrap().contains("Autre"));
    }
    assert!(
        !std::fs::read_to_string(r.path("achats.csv")).unwrap().contains(",=cmd"),
        "aucune formule pour le tableur"
    );
    r.call(json!({ "op": "wantedRemove", "ids": [w[0]["id"], w[1]["id"]] }));
    assert_eq!(r.call(json!({ "op": "wanted" })), json!([]));

    for (f, name) in [("traktor", "x.nml"), ("cue", "x.cue"), ("rekordbox", "x.xml")] {
        let e = r.call(json!({ "op": "exportCrate", "id": null, "path": r.path(name), "format": f }));
        assert_eq!(e["tracks"], 1);
        r.job(r.call(json!({ "op": "importCollection", "path": e["path"] }))).unwrap();
    }
    let e = r.call(json!({ "op": "exportCrate", "id": null, "path": r.path(""), "format": "serato" }));
    assert!(std::path::Path::new(e["path"].as_str().unwrap()).is_file(), "{e}");
    assert_eq!(r.call(json!({ "op": "facets" }))["stats"]["tracks"], 1, "aucun doublon : {ids:?}");

    for url in ["https://pirate.net/", "file:///etc/passwd", "https://open.spotify.com.pirate.net/"] {
        assert!(r.try_call(json!({ "op": "openLink", "url": url })).is_err(), "{url}");
    }
    assert!(r.try_call(json!({ "op": "secretSet", "name": "spotify-token", "value": "x" })).is_err());
    assert!(r.try_call(json!({ "op": "sourceBrowse", "source": "spotify", "token": "x" })).is_err());
}

/// Le fichier posé à côté du morceau passe avant internet, et rien ne sort sans accord.
#[test]
fn lyrics_come_from_the_disk_first_and_from_the_web_on_request() {
    let r = Rig::new();
    let id = r.import(&[track(&r.path("m"), "Nora & Co - Nuit+Jour.wav", 120.0, 6.0)])[0];
    let (port, log) = web(|q| match q.path.as_str() {
        "/api/get" => (404, String::new(), b"{}".to_vec()),
        "/api/search" => {
            assert_eq!((q.arg("artist_name"), q.arg("track_name")), ("Nora & Co".into(), "Nuit+Jour".into()));
            json_ok(json!([
                { "duration": 240.0, "syncedLyrics": "[00:01.00]autre version" },
                { "duration": 6.5, "plainLyrics": "sans temps" },
                { "duration": 7.0, "syncedLyrics": "[00:01.00]La bonne\n[00:03.50]Suite" },
            ]))
        }
        p => panic!("{p}"),
    });
    fake(&r, port);
    let none = r.call(json!({ "op": "lyrics", "id": id }));
    assert_eq!(none["source"], "");
    assert!(log.lock().is_empty(), "aucune demande sans accord");

    let web = r.call(json!({ "op": "lyrics", "id": id, "online": true }));
    assert_eq!(web["source"], "online");
    assert_eq!(web["lines"], json!([{ "t": 1.0, "text": "La bonne" }, { "t": 3.5, "text": "Suite" }]));
    let n = log.lock().len();
    assert_eq!(r.call(json!({ "op": "lyrics", "id": id }))["lines"], web["lines"], "gardées sur le disque");
    assert_eq!(log.lock().len(), n);

    std::fs::write(r.path("m").join("Nora & Co - Nuit+Jour.lrc"), "[00:02.00]À moi").unwrap();
    let own = r.call(json!({ "op": "lyrics", "id": id }));
    assert_eq!((own["source"].as_str(), own["synced"].as_bool()), (Some("file"), Some(true)));
}
