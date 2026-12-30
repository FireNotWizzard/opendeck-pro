//! Le binaire réel, lancé comme le ferait l'utilisateur ou un minuteur systemd.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};

use opendeck_engine::synth::{groove, write_wav};
use serde_json::{Value, json};

fn cli(data: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_opendeck-cli"));
    c.arg("--data-dir").arg(data);
    c
}

fn ok(o: Output) -> String {
    let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{out}\n{err}");
    out.into_owned()
}

fn js(c: &mut Command) -> Value {
    serde_json::from_str(&ok(c.arg("--json").output().unwrap())).unwrap()
}

fn track(p: &Path, bpm: f64) {
    write_wav(p, 44_100, &groove(bpm, 12.0, 44_100, 0.0, Some(&[220.0, 277.2, 329.6]))).unwrap();
}

#[test]
fn batch_workflow() {
    let t = tempfile::tempdir().unwrap();
    let (data, music) = (t.path().join("d"), t.path().join("m"));
    std::fs::create_dir_all(&music).unwrap();
    track(&music.join("Ada - Un.wav"), 122.0);
    track(&music.join("Bob - Deux.wav"), 128.0);
    std::fs::copy(music.join("Bob - Deux.wav"), music.join("copie.wav")).unwrap();
    std::fs::write(music.join("piege.mp3"), "ceci n'est pas de la musique ".repeat(9)).unwrap();

    let r = js(cli(&data).arg("import").arg(&music));
    assert_eq!((r["added"].as_u64(), r["rejected"].as_array().unwrap().len()), (Some(3), 1));
    let r = js(cli(&data).args(["analyze", "--workers", "3"]));
    assert_eq!((r["analyzed"].as_u64(), r["tracks"].as_u64()), (Some(3), Some(3)));
    assert_eq!(js(cli(&data).arg("duplicates"))[0]["tracks"].as_array().unwrap().len(), 2);

    let root = t.path().join("rangé");
    std::fs::create_dir_all(&root).unwrap();
    let plan = ok(cli(&data).arg("organize").arg(&root).args(["--template", "{artiste}/{titre}"]).output().unwrap());
    assert!(plan.contains("--apply") && music.join("Ada - Un.wav").exists(), "sans --apply rien ne bouge");
    let r = js(cli(&data).arg("organize").arg(&root).args(["--template", "{artiste}/{titre}", "--apply"]));
    assert_eq!(r["done"], 3);
    assert!(root.join("Ada/Un.wav").exists());
    let r = js(cli(&data).args(["organize-undo", &r["batch"].to_string()]));
    assert_eq!(r["done"], 3);

    let f = t.path().join("tout");
    let r = js(cli(&data).arg("export-playlist").arg(&f).args(["--format", "csv"]));
    assert_eq!(r["tracks"], 3);
    assert!(std::fs::read_to_string(t.path().join("tout.csv")).unwrap().contains("Ada"));
    ok(cli(&data).arg("export-playlist").arg(t.path().join("l.m3u8")).output().unwrap());
    let r = js(cli(&data).arg("import-collection").arg(t.path().join("l.m3u8")));
    assert_eq!(r["crates"], 1);
    let c = js(cli(&data).arg("crates"));
    assert_eq!((c[0]["name"].as_str(), c[0]["count"].as_u64()), (Some("l"), Some(3)));
    let usb = t.path().join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    assert_eq!(js(cli(&data).arg("export-usb").arg(&usb).arg("L"))["copied"], 3);
    assert!(!cli(&data).arg("export-usb").arg(&usb).arg("inconnue").output().unwrap().status.success());
    let b = js(cli(&data).arg("backup"));
    assert!(Path::new(b["file"].as_str().unwrap()).exists());

    let clip = |id: u32, at: f64| {
        json!({ "id": format!("c{id}"), "trackId": id, "title": "x", "artist": "y", "lane": id % 2, "start": at,
            "sourceIn": 0.0, "sourceOut": 4.0, "rate": 1.0, "keyShift": 0.0, "gainDb": 0.0, "bpm": 122.0 })
    };
    std::fs::write(
        t.path().join("p.json"),
        json!({ "name": "Nuit", "clips": [clip(1, 0.0), clip(2, 3.0)] }).to_string(),
    )
    .unwrap();
    let r =
        js(cli(&data).arg("render").arg(t.path().join("p.json")).arg("--out").arg(t.path()).args(["--format", "flac"]));
    assert!(r["file"].as_str().unwrap().ends_with("Nuit.flac") && t.path().join("Nuit.cue").exists());
    let d: Value = serde_json::from_str(&ok(cli(&data).arg("diag").output().unwrap())).unwrap();
    assert_eq!(d["selfTest"]["finite"], true);

    let s = js(cli(&data).args([
        "controller",
        "simulate",
        "load:0:1",
        "a.play",
        "crossfader=128",
        "crossfader=0",
        "a.pfl",
    ]));
    let changes = s["steps"].to_string();
    assert!(changes.contains("decks[1].playing = true") && changes.contains("decks[1].pfl = true"), "{changes}");
    assert!((s["state"]["crossfader"].as_f64().unwrap() + 1.0).abs() < 1e-3);
    assert!(!cli(&data).args(["controller", "simulate", "z.nope"]).output().unwrap().status.success());
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn local_server_refuses_other_sites() {
    let t = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(t.path().join("web")).unwrap();
    std::fs::write(t.path().join("web/index.html"), "<!doctype html><title>ok</title>").unwrap();
    let mut c = cli(&t.path().join("d"));
    c.args(["serve", "--virtual", "--port", "0", "--web"]).arg(t.path().join("web"));
    let mut s = Server(c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap());
    let mut line = String::new();
    BufReader::new(s.0.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let addr = line.trim().rsplit("//").next().unwrap().to_string();
    let send = |head: &str, body: &str| {
        let mut c = TcpStream::connect(&addr).unwrap();
        write!(c, "{head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut o = String::new();
        c.read_to_string(&mut o).unwrap();
        o
    };
    // Le serveur répond avant l'application : l'écran de démarrage suit ses étapes.
    let boot = |host: &str| send(&format!("GET /api/boot HTTP/1.1\r\nHost: {host}"), "");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !boot(&addr).contains(r#""ready":true"#) {
        assert!(std::time::Instant::now() < end, "{}", boot(&addr));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(boot("pirate.example").contains("403"));
    let post = |extra: &str, body: &str| send(&format!("POST /api/call HTTP/1.1\r\n{extra}"), body);
    let good = format!("Host: {addr}\r\nContent-Type: application/json");
    let state = r#"{"op":"state"}"#;
    assert!(post(&good, state).contains("200 OK"));
    assert!(post(&format!("{good}\r\nOrigin: http://127.0.0.1:1420"), state).contains("200 OK"));
    assert!(post(&format!("{good}\r\nOrigin: https://pirate.example"), state).contains("403"));
    assert!(post("Host: pirate.example\r\nContent-Type: application/json", state).contains("403"), "réassociation DNS");
    assert!(post("Host: 127.0.0.1.pirate.example:80\r\nContent-Type: application/json", state).contains("403"));
    assert!(post(&format!("Host: {addr}\r\nContent-Type: text/plain"), state).contains("415"));
    assert!(post(&good, r#"{"op":"exec","cmd":"id"}"#).contains("422"));
    let page = send(&format!("GET / HTTP/1.1\r\nHost: {addr}"), "");
    assert!(
        page.contains("<title>ok</title>") && page.contains("content-security-policy: default-src 'self'"),
        "{page}"
    );
    let up = send(&format!("GET /../d/data/bibliotheque.db HTTP/1.1\r\nHost: {addr}"), "");
    assert!(!up.contains("SQLite"), "aucun fichier hors du dossier servi");
}
