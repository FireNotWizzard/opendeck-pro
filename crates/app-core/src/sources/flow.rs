//! Réception d'un morceau pendant qu'il joue.
//!
//! Le fichier s'écrit dans un cache ; le décodeur le lit en même temps et attend quand il rattrape la
//! réception. Une coupure du réseau reprend là où elle s'est arrêtée.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use opendeck_engine::decode::{DecodeError, Decoder, MediaSource, StreamingLoad, stream_load_live};
use opendeck_library::validate::MAX_AUDIO;
use parking_lot::{Condvar, Mutex};

use super::Incoming;
use crate::{Result, text};

/// Réceptions simultanées tolérées avant d'abandonner celles qu'aucun deck n'utilise.
const MAX_LIVE: usize = 4;
/// Reprises sans le moindre octet reçu avant de renoncer.
const TRIES: u32 = 5;

pub struct Flow {
    dir: PathBuf,
    live: Mutex<HashMap<PathBuf, Arc<Live>>>,
    held: Arc<()>,
}

/// Tant qu'il existe, le cache n'efface rien.
pub struct Hold(#[allow(dead_code)] Arc<()>);

#[derive(Default)]
struct State {
    written: u64,
    total: Option<u64>,
    end: Option<Result<()>>,
}

/// Un morceau en cours de réception.
pub struct Live {
    part: PathBuf,
    pub file: PathBuf,
    state: Mutex<State>,
    news: Condvar,
    cancel: AtomicBool,
}

impl Flow {
    pub fn new(dir: PathBuf) -> Self {
        // Réceptions interrompues par une fermeture : elles recommenceront de zéro.
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if f.path().extension().is_some_and(|e| e == "part") {
                let _ = std::fs::remove_file(f.path());
            }
        }
        Self { dir, live: Mutex::default(), held: Arc::default() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Réception de ce fichier : celle déjà en route, sinon une nouvelle confiée à `work` dans un fil dédié.
    pub fn start(&self, file: &Path, keep: &[PathBuf], work: impl FnOnce(&Live) + Send + 'static) -> Result<Arc<Live>> {
        let mut g = self.live.lock();
        g.retain(|_, l| l.state.lock().end.is_none());
        if let Some(l) = g.get(file) {
            return Ok(l.clone());
        }
        if g.len() >= MAX_LIVE {
            g.iter().filter(|(p, _)| !keep.contains(p)).for_each(|(_, l)| l.cancel.store(true, Ordering::Release));
        }
        std::fs::create_dir_all(&self.dir).map_err(text)?;
        let mut part = file.as_os_str().to_owned();
        part.push(".part");
        let l = Arc::new(Live {
            part: part.into(),
            file: file.into(),
            state: Mutex::default(),
            news: Condvar::new(),
            cancel: AtomicBool::new(false),
        });
        g.insert(file.into(), l.clone());
        let mine = l.clone();
        std::thread::Builder::new().name("odp-flux".into()).spawn(move || work(&mine)).map_err(text)?;
        Ok(l)
    }

    /// Le plus récemment joué est le dernier effacé.
    pub fn touch(&self, file: &Path) {
        if file.starts_with(&self.dir)
            && let Ok(f) = File::options().append(true).open(file)
        {
            let _ = f.set_modified(SystemTime::now());
        }
    }

    pub fn hold(&self) -> Hold {
        Hold(self.held.clone())
    }

    /// Ramène le cache sous `max` octets, en commençant par les morceaux joués il y a le plus longtemps.
    pub fn purge(&self, max: u64, keep: &[PathBuf]) {
        if Arc::strong_count(&self.held) > 1 {
            return;
        }
        let mut files: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok().filter(|m| m.is_file())?;
                Some((m.modified().ok()?, m.len(), e.path()))
            })
            .filter(|f| f.2.extension().is_some_and(|e| e != "part"))
            .collect();
        files.sort();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        for (_, size, path) in files {
            if total <= max {
                return;
            }
            if !keep.contains(&path) && std::fs::remove_file(&path).is_ok() {
                total -= size;
            }
        }
    }
}

impl Live {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    /// Reçoit tout le fichier, en reprenant après une coupure, puis lui donne son nom définitif.
    pub fn receive(&self, open: &dyn Fn(u64) -> Result<Incoming>) -> Result<()> {
        let r = self.pull(open).and_then(|()| std::fs::rename(&self.part, &self.file).map_err(text));
        if r.is_err() {
            let _ = std::fs::remove_file(&self.part);
        }
        self.state.lock().end = Some(r.clone());
        self.news.notify_all();
        r
    }

    fn pull(&self, open: &dyn Fn(u64) -> Result<Incoming>) -> Result<()> {
        let mut f = File::create(&self.part).map_err(text)?;
        let mut buf = vec![0u8; 1 << 16];
        let (mut at, mut tries) = (0u64, 0);
        loop {
            let before = at;
            match self.pass(open, &mut f, &mut buf, &mut at) {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                // Le tout premier refus est définitif : mot de passe, morceau absent, serveur éteint.
                Err(e) if at == 0 || self.cancelled() => return Err(e),
                Err(e) => tracing::debug!(error = %e, at, "réception coupée, reprise"),
            }
            tries = if at > before { 1 } else { tries + 1 };
            if tries > TRIES {
                return Err("la réception du morceau s'est interrompue : le réseau ou le serveur ne répond plus".into());
            }
            std::thread::sleep(Duration::from_millis(250 << tries.min(4)));
        }
    }

    /// Une connexion. Vrai si le fichier est entier, faux si elle s'est arrêtée avant la fin.
    fn pass(&self, open: &dyn Fn(u64) -> Result<Incoming>, f: &mut File, buf: &mut [u8], at: &mut u64) -> Result<bool> {
        let mut r = open(*at)?;
        if r.from > *at || r.total.is_some_and(|t| t > MAX_AUDIO || t < *at) {
            return Err("le fichier a changé sur le serveur".into());
        }
        // Serveur sans reprise : ce qui est déjà reçu est relu puis ignoré.
        let mut skip = *at - r.from;
        self.state.lock().total = r.total;
        loop {
            if self.cancelled() {
                return Err("réception abandonnée".into());
            }
            let n = match r.body.read(buf) {
                Ok(0) => return Ok(r.total.is_none_or(|t| t == *at)),
                Ok(n) => n,
                Err(_) => return Ok(false),
            };
            let drop = skip.min(n as u64) as usize;
            skip -= drop as u64;
            f.write_all(&buf[drop..n]).map_err(text)?;
            *at += (n - drop) as u64;
            if *at > MAX_AUDIO {
                return Err("fichier trop volumineux".into());
            }
            self.state.lock().written = *at;
            self.news.notify_all();
        }
    }

    /// Attend la fin de la réception.
    pub fn wait(&self) -> Result<()> {
        let mut s = self.state.lock();
        loop {
            match &s.end {
                Some(r) => return r.clone(),
                None => self.news.wait(&mut s),
            }
        }
    }

    /// Attend au moins un octet au-delà de `pos`. Zéro : fin du fichier.
    fn ahead(&self, pos: u64) -> std::io::Result<u64> {
        let mut s = self.state.lock();
        loop {
            if s.written > pos {
                return Ok(s.written - pos);
            }
            match &s.end {
                Some(Ok(())) => return Ok(0),
                Some(Err(e)) => return Err(std::io::Error::other(e.clone())),
                None => self.news.wait(&mut s),
            }
        }
    }

    /// Décodage qui suit la réception ; rend la main tout de suite.
    pub fn load(self: &Arc<Self>, secs: f64, rate: u32) -> std::result::Result<StreamingLoad, DecodeError> {
        let me = self.clone();
        stream_load_live(move || me.decoder(), Some(secs), rate)
    }

    fn decoder(self: Arc<Self>) -> std::result::Result<Decoder, DecodeError> {
        let lost = |e: std::io::Error| DecodeError::Stream(e.to_string());
        // Rien reçu : l'erreur du serveur est déjà affichée par la réception.
        self.ahead(0).map_err(|_| DecodeError::Cancelled)?;
        let file = File::open(&self.part).or_else(|_| File::open(&self.file)).map_err(lost)?;
        let ext = self.file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
        let tail = Tail { file, live: self.clone(), pos: 0, seek: ext == "m4a" };
        match Decoder::open_stream(Box::new(tail), &ext) {
            Ok(d) => Ok(d),
            // Format que seul FFmpeg connaît : il lui faut le fichier entier.
            Err(_) => {
                self.wait().map_err(DecodeError::Stream)?;
                Decoder::open(&self.file)
            }
        }
    }
}

/// Lecture d'un fichier qui s'allonge.
struct Tail {
    file: File,
    live: Arc<Live>,
    pos: u64,
    /// Un MP4 garde parfois son index à la fin : il faut pouvoir y sauter, quitte à attendre.
    seek: bool,
}

impl Read for Tail {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.live.ahead(self.pos)?.min(buf.len() as u64) as usize;
        let n = self.file.read(&mut buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Tail {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let end = || self.byte_len().ok_or_else(|| std::io::Error::other("taille inconnue"));
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
            SeekFrom::End(d) => end()?.checked_add_signed(d),
        };
        let at = at.ok_or_else(|| std::io::Error::other("position invalide"))?;
        self.pos = self.file.seek(SeekFrom::Start(at))?;
        Ok(at)
    }
}

impl MediaSource for Tail {
    fn is_seekable(&self) -> bool {
        self.seek && self.byte_len().is_some()
    }
    fn byte_len(&self) -> Option<u64> {
        self.live.state.lock().total
    }
}
