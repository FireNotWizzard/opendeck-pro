//! Clips vidéo et karaoké : images décodées par un FFmpeg isolé, paroles CD+G lues à côté du MP3.

use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use opendeck_engine::decode::ffmpeg_command;
use parking_lot::{Condvar, Mutex};

use crate::{App, Result, text};

const FPS: f64 = 25.0;
/// Images gardées en avance : trois secondes.
const AHEAD: usize = 75;
const MAX_CDG: u64 = 64 << 20;

pub fn is_video(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["mp4", "m4v", "mov"].iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Fichier `.cdg` associé à un morceau (karaoké MP3+G).
pub fn cdg_path(p: &Path) -> Option<PathBuf> {
    ["cdg", "CDG"].iter().map(|e| p.with_extension(e)).find(|c| c.is_file())
}

#[derive(Default)]
struct Ring {
    frames: VecDeque<(f64, Arc<[u8]>)>,
    done: bool,
}

struct Stream {
    path: PathBuf,
    child: Child,
    ring: Arc<(Mutex<Ring>, Condvar)>,
    start: f64,
    used: Instant,
}

impl Stream {
    fn open(path: &Path, at: f64) -> Result<Self> {
        let mut child = ffmpeg_command()
            .ok_or("la vidéo nécessite FFmpeg, qui n'est pas installé sur cet ordinateur")?
            .args(["-ss", &format!("{at:.3}")])
            .arg("-i")
            .arg(path)
            .args(["-an", "-sn", "-dn", "-t", "14400", "-vf", "fps=25,scale='min(960,iw)':-2"])
            .args(["-c:v", "mjpeg", "-q:v", "5", "-f", "image2pipe", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(text)?;
        let ring: Arc<(Mutex<Ring>, Condvar)> = Arc::default();
        let mut out = child.stdout.take().ok_or("FFmpeg sans sortie")?;
        let r = Arc::downgrade(&ring);
        std::thread::Builder::new()
            .name("odp-video".into())
            .spawn(move || {
                let mut acc: Vec<u8> = Vec::new();
                let mut b = vec![0u8; 64 * 1024];
                let mut n = 0u64;
                let mut scan = 0;
                while let Ok(k) = out.read(&mut b) {
                    let Some(ring) = r.upgrade() else { return };
                    if k == 0 {
                        ring.0.lock().done = true;
                        return;
                    }
                    acc.extend_from_slice(&b[..k]);
                    // Une image JPEG se termine par FF D9, impossible à l'intérieur des données compressées.
                    while let Some(e) = acc[scan..].windows(2).position(|w| w == [0xFF, 0xD9]) {
                        let end = scan + e + 2;
                        let img: Arc<[u8]> = acc[..end].into();
                        acc.drain(..end);
                        scan = 0;
                        let mut g = ring.0.lock();
                        while g.frames.len() >= AHEAD {
                            if ring.1.wait_for(&mut g, Duration::from_secs(8)).timed_out() {
                                // Plus personne ne regarde : le flux sera rouvert au besoin.
                                g.done = true;
                                return;
                            }
                        }
                        g.frames.push_back((at + n as f64 / FPS, img));
                        n += 1;
                    }
                    scan = acc.len().saturating_sub(1);
                    if acc.len() > 16 << 20 {
                        return;
                    }
                }
            })
            .map_err(text)?;
        Ok(Self { path: path.into(), child, ring, start: at, used: Instant::now() })
    }

    fn frame(&mut self, at: f64) -> Option<Arc<[u8]>> {
        self.used = Instant::now();
        let mut g = self.ring.0.lock();
        while g.frames.len() > 1 && g.frames[1].0 <= at {
            g.frames.pop_front();
        }
        self.ring.1.notify_all();
        g.frames.front().map(|f| f.1.clone())
    }

    /// Vrai si la position demandée peut être servie sans rouvrir le fichier.
    fn covers(&self, at: f64) -> bool {
        let g = self.ring.0.lock();
        let first = g.frames.front().map_or(self.start, |f| f.0);
        let last = g.frames.back().map_or(self.start, |f| f.0);
        at >= first - 0.1 && (at <= last + 4.0) && !(g.done && at > last + 1.0 && g.frames.len() <= 1)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.ring.1.notify_all();
    }
}

#[derive(Default)]
pub struct Videos {
    decks: [Mutex<Option<Stream>>; 4],
}

impl App {
    fn deck_path(&self, deck: usize) -> Result<PathBuf> {
        let g = self.decks.lock();
        g[deck].track.as_ref().map(|t| t.path.clone().into()).ok_or_else(|| "aucun morceau".into())
    }

    /// Image JPEG à la position de lecture du deck.
    pub fn video_frame(&self, deck: usize) -> Result<Option<Arc<[u8]>>> {
        let path = self.deck_path(deck)?;
        if !is_video(&path) {
            return Ok(None);
        }
        let at = self.engine.shared().decks[deck].position.get().max(0.0);
        let mut g = self.video.decks[deck].lock();
        if !g.as_ref().is_some_and(|s| s.path == path && s.covers(at)) {
            *g = None;
            *g = Some(Stream::open(&path, at)?);
        }
        Ok(g.as_mut().and_then(|s| s.frame(at)))
    }

    /// Paroles CD+G brutes ; le dessin est fait par l'interface.
    pub fn cdg_bytes(&self, deck: usize) -> Result<Vec<u8>> {
        let p = cdg_path(&self.deck_path(deck)?).ok_or("pas de fichier de paroles")?;
        if std::fs::metadata(&p).map_err(text)?.len() > MAX_CDG {
            return Err("fichier de paroles trop volumineux".into());
        }
        std::fs::read(p).map_err(text)
    }
}
