//! Diffusion en direct vers Icecast (PUT ou SOURCE) et Shoutcast v1, avec reconnexion automatique.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::Engine as _;
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use opendeck_engine::Frame;
use opendeck_engine::control::EngineHandle;
use opendeck_engine::decode::ffmpeg_command;
use opendeck_engine::encode::{EncodeError, Encoder, vorbis_stream};
use opendeck_engine::engine::Msg;
use parking_lot::Mutex;
use rtrb::RingBuffer;
use serde::Serialize;

use crate::config::{BroadcastPrefs, Protocol};
use crate::{App, Result, text};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// `connecting`, `live`, `retrying` ou `failed`.
    pub state: &'static str,
    pub message: Option<String>,
    pub seconds: f64,
    pub bytes: u64,
    pub title: String,
}

pub struct Broadcast {
    status: Arc<Mutex<Status>>,
    titles: Sender<(String, String)>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    engine: EngineHandle,
}

/// Erreur qu'un nouvel essai ne corrigera pas (mot de passe, point de montage refusé).
struct Fatal(String);
enum Fail {
    Retry(String),
    Fatal(Fatal),
}
impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self {
        Self::Retry(e.to_string())
    }
}
impl From<EncodeError> for Fail {
    fn from(e: EncodeError) -> Self {
        match e {
            EncodeError::NeedsFfmpeg => Self::Fatal(Fatal(e.to_string())),
            e => Self::Retry(e.to_string()),
        }
    }
}

trait Wire: Read + Write + Send {}
impl<T: Read + Write + Send> Wire for T {}

fn dial(p: &BroadcastPrefs, port: u16) -> std::result::Result<Box<dyn Wire>, Fail> {
    let addr =
        (p.host.as_str(), port).to_socket_addrs()?.next().ok_or_else(|| Fail::Retry("serveur introuvable".into()))?;
    let s = TcpStream::connect_timeout(&addr, Duration::from_secs(8))?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(8)))?;
    s.set_write_timeout(Some(Duration::from_secs(8)))?;
    if !p.tls {
        return Ok(Box::new(s));
    }
    use rustls_platform_verifier::ConfigVerifierExt;
    // `ring` se compile partout sans CMake ni NASM ; l'échange de clés post-quantique n'est pas requis ici.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cfg = rustls::ClientConfig::with_platform_verifier().map_err(|e| Fail::Retry(e.to_string()))?;
    let name = rustls::pki_types::ServerName::try_from(p.host.clone())
        .map_err(|_| Fail::Fatal(Fatal("nom de serveur invalide".into())))?;
    let c = rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| Fail::Retry(e.to_string()))?;
    Ok(Box::new(rustls::StreamOwned::new(c, s)))
}

/// Lit une réponse HTTP jusqu'à la ligne vide, sans consommer au-delà de 8 Ko.
fn response(w: &mut dyn Wire) -> std::io::Result<String> {
    let mut b = Vec::new();
    let mut c = [0u8; 1];
    while b.len() < 8_192 && !b.ends_with(b"\r\n\r\n") && !b.ends_with(b"\n\n") {
        if w.read(&mut c)? == 0 {
            break;
        }
        b.push(c[0]);
    }
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn auth(p: &BroadcastPrefs, password: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(format!("{}:{password}", p.user))
}

/// Ouvre la source et renvoie la connexion prête à recevoir l'audio.
fn connect(p: &BroadcastPrefs, password: &str) -> std::result::Result<Box<dyn Wire>, Fail> {
    let fatal = |m: &str| Fail::Fatal(Fatal(m.into()));
    if p.protocol == Protocol::Shoutcast {
        // Protocole historique : le mot de passe seul, sur le port suivant.
        let mut w = dial(p, p.port.checked_add(1).ok_or_else(|| fatal("port invalide"))?)?;
        w.write_all(format!("{password}\r\n").as_bytes())?;
        let mut line = Vec::new();
        let mut c = [0u8; 1];
        while line.len() < 512 && !line.ends_with(b"\n") && w.read(&mut c)? == 1 {
            line.push(c[0]);
        }
        if !String::from_utf8_lossy(&line).starts_with("OK") {
            return Err(fatal("mot de passe refusé par le serveur"));
        }
        write!(
            w,
            "icy-name:{}\r\nicy-genre:{}\r\nicy-pub:{}\r\nicy-br:192\r\ncontent-type:audio/mpeg\r\n\r\n",
            p.name,
            p.genre,
            u8::from(p.public)
        )?;
        return Ok(w);
    }
    let mime = if p.mp3 { "audio/mpeg" } else { "application/ogg" };
    for put in [true, false] {
        let mut w = dial(p, p.port)?;
        let head = if put {
            format!("PUT {} HTTP/1.1\r\nExpect: 100-continue", p.mount)
        } else {
            format!("SOURCE {} HTTP/1.0", p.mount)
        };
        write!(
            w,
            "{head}\r\nHost: {}:{}\r\nAuthorization: Basic {}\r\nUser-Agent: OpenDeckPro\r\nContent-Type: {mime}\r\n\
             Ice-Name: {}\r\nIce-Genre: {}\r\nIce-Public: {}\r\n\r\n",
            p.host,
            p.port,
            auth(p, password),
            p.name,
            p.genre,
            u8::from(p.public)
        )?;
        w.flush()?;
        let r = response(&mut *w)?;
        match r.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()) {
            Some(100 | 200) => return Ok(w),
            Some(401) => return Err(fatal("identifiant ou mot de passe refusé par le serveur")),
            Some(403) => return Err(Fail::Retry("point de montage déjà utilisé ou interdit".into())),
            // Anciennes versions d'Icecast : méthode SOURCE.
            _ if put => {}
            Some(c) => return Err(Fail::Retry(format!("réponse {c} du serveur"))),
            None => return Err(Fail::Retry("le serveur ne répond pas comme un serveur Icecast".into())),
        }
    }
    Err(Fail::Retry("connexion refusée".into()))
}

/// Destination de l'encodeur : tampon partagé, vidé vers le réseau par la boucle principale.
#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);
impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// MP3 par FFmpeg isolé : PCM sur l'entrée standard, MP3 sur la sortie standard.
struct Mp3 {
    child: Child,
    input: Option<ChildStdin>,
}
impl Mp3 {
    fn new(sink: Sink, sr: u32) -> std::result::Result<Self, EncodeError> {
        let mut child = ffmpeg_command()
            .ok_or(EncodeError::NeedsFfmpeg)?
            .args(["-f", "f32le", "-ac", "2", "-ar", &sr.to_string(), "-i", "pipe:0"])
            .args(["-c:a", "libmp3lame", "-b:a", "192k", "-ar", "44100", "-flush_packets", "1", "-f", "mp3", "pipe:1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take();
        if let Some(mut o) = child.stdout.take() {
            std::thread::Builder::new().name("odp-cast-mp3".into()).spawn(move || {
                let mut b = [0u8; 4_096];
                while let Ok(n) = o.read(&mut b) {
                    if n == 0 {
                        break;
                    }
                    sink.0.lock().extend_from_slice(&b[..n]);
                }
            })?;
        }
        Ok(Self { child, input })
    }
}
impl Encoder for Mp3 {
    fn write(&mut self, f: &[Frame]) -> std::result::Result<(), EncodeError> {
        let b: Vec<u8> = f.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
        self.input.as_mut().ok_or(EncodeError::Ffmpeg)?.write_all(&b).map_err(|_| EncodeError::Ffmpeg)
    }
    fn finish(mut self: Box<Self>) -> std::result::Result<(), EncodeError> {
        self.input = None;
        self.child.wait()?;
        Ok(())
    }
}
impl Drop for Mp3 {
    fn drop(&mut self) {
        self.input = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn encoder(
    p: &BroadcastPrefs,
    sink: &Sink,
    sr: u32,
    t: &(String, String),
) -> std::result::Result<Box<dyn Encoder>, EncodeError> {
    if p.mp3 || p.protocol == Protocol::Shoutcast {
        Ok(Box::new(Mp3::new(sink.clone(), sr)?))
    } else {
        vorbis_stream(sink.clone(), sr, &[("TITLE", &t.0), ("ARTIST", &t.1)])
    }
}

fn encode_query(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Titre des flux MP3 : requête d'administration séparée. L'Ogg porte ses propres commentaires.
fn update_title(p: &BroadcastPrefs, password: &str, t: &(String, String)) -> std::result::Result<(), Fail> {
    let song = encode_query(&if t.1.is_empty() { t.0.clone() } else { format!("{} - {}", t.1, t.0) });
    let mut w = dial(p, p.port)?;
    let path = match p.protocol {
        Protocol::Icecast => format!("/admin/metadata?mount={}&mode=updinfo&song={song}", encode_query(&p.mount)),
        Protocol::Shoutcast => format!("/admin.cgi?pass={}&mode=updinfo&song={song}", encode_query(password)),
    };
    write!(
        w,
        "GET {path} HTTP/1.0\r\nHost: {}\r\nAuthorization: Basic {}\r\nUser-Agent: Mozilla OpenDeckPro\r\n\r\n",
        p.host,
        auth(p, password)
    )?;
    let mut l = String::new();
    BufReader::new(w).read_line(&mut l)?;
    Ok(())
}

impl Broadcast {
    pub fn start(engine: &EngineHandle, p: BroadcastPrefs, password: String, first: (String, String)) -> Result<Self> {
        let status = Arc::new(Mutex::new(Status { state: "connecting", ..Default::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let (titles, rx) = unbounded();
        let (st, sp, e) = (status.clone(), stop.clone(), engine.clone());
        let thread = std::thread::Builder::new()
            .name("odp-broadcast".into())
            .spawn(move || run(&e, &p, &password, first, &rx, &st, &sp))
            .map_err(text)?;
        Ok(Self { status, titles, stop, thread: Some(thread), engine: engine.clone() })
    }

    pub fn announce(&self, title: &str, artist: &str) {
        let _ = self.titles.send((title.into(), artist.into()));
    }

    pub fn status(&self) -> Status {
        self.status.lock().clone()
    }
}

impl Drop for Broadcast {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.engine.post(Msg::Broadcast(None));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(
    engine: &EngineHandle,
    p: &BroadcastPrefs,
    password: &str,
    mut title: (String, String),
    titles: &Receiver<(String, String)>,
    status: &Mutex<Status>,
    stop: &AtomicBool,
) {
    let mut wait = 2;
    while !stop.load(Ordering::Acquire) {
        let r = stream(engine, p, password, &mut title, titles, status, stop, &mut wait);
        engine.post(Msg::Broadcast(None));
        match r {
            Ok(()) => return,
            Err(Fail::Fatal(Fatal(m))) => {
                let mut s = status.lock();
                s.state = "failed";
                s.message = Some(m);
                return;
            }
            Err(Fail::Retry(m)) => {
                tracing::warn!(wait, "diffusion interrompue, nouvel essai");
                {
                    let mut s = status.lock();
                    s.state = "retrying";
                    s.message = Some(m);
                }
                let until = Instant::now() + Duration::from_secs(wait);
                while Instant::now() < until && !stop.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                wait = (wait * 2).min(30);
            }
        }
    }
}

fn stream(
    engine: &EngineHandle,
    p: &BroadcastPrefs,
    password: &str,
    title: &mut (String, String),
    titles: &Receiver<(String, String)>,
    status: &Mutex<Status>,
    stop: &AtomicBool,
    wait: &mut u64,
) -> std::result::Result<(), Fail> {
    let sr = engine.sample_rate();
    let mut wire = connect(p, password)?;
    let sink = Sink::default();
    let mut enc = encoder(p, &sink, sr, title)?;
    let (tx, mut rx) = RingBuffer::<Frame>::new(sr as usize * 4);
    engine.post(Msg::Broadcast(Some(Box::new(tx))));
    {
        let mut s = status.lock();
        (s.state, s.message, s.title) = ("live", None, title.0.clone());
    }
    let started = Instant::now();
    let mut buf: Vec<Frame> = Vec::with_capacity(8_192);
    // Les requêtes de titre MP3 partent d'un fil à part pour ne jamais retarder l'audio.
    let (mt, mr) = bounded::<(String, String)>(4);
    let is_mp3 = p.mp3 || p.protocol == Protocol::Shoutcast;
    if is_mp3 {
        let (p, pw) = (p.clone(), password.to_string());
        let _ = std::thread::Builder::new().name("odp-cast-meta".into()).spawn(move || {
            while let Ok(t) = mr.recv() {
                let _ = update_title(&p, &pw, &t);
            }
        });
        let _ = mt.try_send(title.clone());
    }
    let flush = |wire: &mut Box<dyn Wire>| -> std::result::Result<u64, Fail> {
        let out = std::mem::take(&mut *sink.0.lock());
        wire.write_all(&out)?;
        Ok(out.len() as u64)
    };
    loop {
        if let Some(t) = titles.try_iter().last() {
            *title = t;
            status.lock().title = title.0.clone();
            if is_mp3 {
                let _ = mt.try_send(title.clone());
            } else {
                // Ogg enchaîné : un nouveau flux logique porte les nouveaux commentaires.
                enc.finish()?;
                enc = encoder(p, &sink, sr, title)?;
            }
        }
        while buf.len() < 8_192 {
            match rx.pop() {
                Ok(f) => buf.push(f),
                Err(_) => break,
            }
        }
        if !buf.is_empty() {
            enc.write(&buf)?;
            buf.clear();
        }
        let sent = flush(&mut wire)?;
        {
            let mut s = status.lock();
            s.bytes += sent;
            s.seconds = started.elapsed().as_secs_f64();
        }
        if started.elapsed() > Duration::from_secs(30) {
            *wait = 2;
        }
        if stop.load(Ordering::Acquire) {
            enc.finish()?;
            flush(&mut wire)?;
            wire.flush()?;
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl App {
    pub fn broadcast_start(&self) -> Result<()> {
        let p = self.settings.read().broadcast.clone();
        if p.host.is_empty() {
            return Err(self
                .tr("Indiquez d'abord le serveur dans les réglages.", "Set the server in settings first.")
                .into());
        }
        let pw = self
            .secrets
            .get("broadcast")
            .ok_or_else(|| self.tr("Mot de passe de diffusion manquant.", "Streaming password missing.").to_string())?;
        let st = self.engine.state();
        let first = self
            .decks
            .lock()
            .iter()
            .enumerate()
            .find(|(d, s)| s.track.is_some() && crate::decks::audible(&st.decks[*d], st.crossfader))
            .and_then(|(_, s)| s.track.as_ref().map(|t| (t.title.clone(), t.artist.clone())))
            .unwrap_or_else(|| (p.name.clone(), String::new()));
        let old = self.broadcast.lock().take();
        drop(old);
        *self.broadcast.lock() = Some(Broadcast::start(&self.engine, p, pw, first)?);
        self.touch();
        Ok(())
    }

    pub fn broadcast_stop(&self) {
        let old = self.broadcast.lock().take();
        drop(old);
        self.touch();
    }
}
