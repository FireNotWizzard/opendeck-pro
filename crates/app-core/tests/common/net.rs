//! Petits serveurs HTTP écrits pour les essais.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

use parking_lot::Mutex;

pub struct Req {
    pub line: String,
    pub headers: BTreeMap<String, String>,
}

pub fn head(r: &mut impl BufRead) -> Option<Req> {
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

pub fn serve(f: impl Fn(TcpStream) + Send + Sync + 'static) -> u16 {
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

pub fn unescape(s: &str) -> String {
    opendeck_library::paths::percent_decode(s)
}

/// Demande reçue par [`web`].
pub struct Ask {
    pub method: String,
    pub path: String,
    /// Tout ce qui suit le nom du serveur.
    pub target: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl Ask {
    /// Champ de l'adresse, ou du formulaire envoyé.
    pub fn arg(&self, k: &str) -> String {
        let form = String::from_utf8_lossy(&self.body);
        let query = self.target.split_once('?').map_or("", |x| x.1);
        let get = |t: &str| t.split('&').find_map(|p| p.strip_prefix(&format!("{k}=")).map(unescape));
        get(query).or_else(|| get(&form)).unwrap_or_default()
    }
    pub fn header(&self, k: &str) -> &str {
        self.headers.get(k).map_or("", String::as_str)
    }
}

/// Code, en-têtes supplémentaires et contenu.
pub type Reply = (u16, String, Vec<u8>);

pub fn json_ok(v: serde_json::Value) -> Reply {
    (200, String::new(), v.to_string().into_bytes())
}

/// Serveur web : `f` répond à chaque demande. Renvoie son port et le journal des adresses demandées.
pub fn web(f: impl Fn(&Ask) -> Reply + Send + Sync + 'static) -> (u16, Arc<Mutex<Vec<String>>>) {
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let l = log.clone();
    let port = serve(move |mut s| {
        let mut r = BufReader::new(s.try_clone().unwrap());
        while let Some(q) = head(&mut r) {
            let n: usize = q.headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            let mut body = vec![0u8; n];
            let _ = r.read_exact(&mut body);
            let mut w = q.line.split(' ').map(String::from);
            let (method, target) = (w.next().unwrap(), w.next().unwrap());
            let path = unescape(target.split('?').next().unwrap());
            l.lock().push(format!("{method} {target} {}", q.headers.get("range").map_or("", String::as_str)));
            let (code, extra, out) = f(&Ask { method, path, target, headers: q.headers, body });
            let _ = write!(s, "HTTP/1.1 {code} x\r\n{extra}Content-Length: {}\r\n\r\n", out.len());
            let _ = s.write_all(&out);
        }
    });
    (port, log)
}
