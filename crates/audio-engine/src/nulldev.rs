//! Sortie virtuelle : fait tourner le moteur sans carte son (serveur de test, CI, machine sans audio).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::engine::Engine;

pub struct NullDevice {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Engine>>,
}

impl NullDevice {
    /// Démarre un fil qui appelle le moteur au rythme réel, par tampons de `frames` trames.
    pub fn start(mut engine: Engine, frames: usize, channels: usize) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let sr = engine.sample_rate() as f64;
        let thread = std::thread::Builder::new().name("odp-null-audio".into()).spawn(move || {
            let mut buf = vec![0.0f32; frames * channels];
            let period = Duration::from_secs_f64(frames as f64 / sr);
            let mut next = Instant::now();
            while !s.load(Ordering::Acquire) {
                engine.process(&mut buf, channels);
                next += period;
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                } else if now - next > Duration::from_millis(500) {
                    // Machine suspendue ou surchargée : on repart sans rafale de rattrapage.
                    next = now;
                }
            }
            engine
        })?;
        Ok(Self { stop, thread: Some(thread) })
    }

    /// Arrête la sortie et rend le moteur, avec tout son état.
    pub fn stop(mut self) -> Option<Engine> {
        self.stop.store(true, Ordering::Release);
        self.thread.take().and_then(|t| t.join().ok())
    }
}

impl Drop for NullDevice {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
