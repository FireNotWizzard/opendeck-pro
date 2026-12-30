//! Timeline Studio : aperçu, montage automatique et export ; pré-écoute de la bibliothèque.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use opendeck_analyzer::SectionKind;
use opendeck_engine::Frame;
use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::control::EngineHandle;
use opendeck_engine::decode::StreamingLoad;
use opendeck_engine::encode::{AudioFormat, create};
use opendeck_engine::engine::Msg;
use opendeck_engine::recorder::{cue_sheet, sanitize_file_name, tracklist_text};
use opendeck_engine::shared::AF64;
use opendeck_engine::timeline::{Clip, ClipAudio, Project, Renderer, TransitionStyle};
use rtrb::RingBuffer;
use serde_json::{Value, json};

use crate::{App, Level, Result, text};

struct Running {
    stop: Arc<AtomicBool>,
    pos: Arc<AF64>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    fn stop(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[derive(Default)]
pub struct Preview {
    timeline: Option<Running>,
    /// Morceau écouté : sa fiche, ou `service:identifiant` pour un extrait en ligne.
    track: Option<(Value, Running)>,
}

impl Preview {
    pub fn view(&self) -> Value {
        let live = |r: &Running| r.thread.as_ref().is_some_and(|t| !t.is_finished());
        json!({ "playing": self.timeline.as_ref().is_some_and(live),
            "track": self.track.as_ref().filter(|t| live(&t.1)).map(|t| &t.0) })
    }

    pub fn position(&self) -> Option<f64> {
        self.timeline.as_ref().map(|r| r.pos.get())
    }

    pub fn stop(&mut self, e: &EngineHandle) {
        if let Some(r) = self.timeline.take() {
            e.post(Msg::MasterStream(None));
            r.stop();
        }
        if let Some((_, r)) = self.track.take() {
            e.post(Msg::PreviewStream(None));
            r.stop();
        }
    }
}

impl App {
    /// Charge l'audio d'un clip ; les stems ne sont calculés que si une courbe les utilise.
    fn clip_audio(self: &Arc<Self>, c: &Clip, rate: u32, cancel: &Arc<AtomicBool>) -> Result<ClipAudio> {
        let t = self.lib.track(c.track_id).map_err(text)?;
        let path = &self.whole_file(&t)?;
        let frames =
            opendeck_engine::decode::decode_all(path, rate, cancel).map_err(|e| format!("{} : {e}", t.display()))?;
        let stems = if c.automation.stems.iter().any(|s| !s.0.is_empty()) {
            let used = c.automation.stems.iter().enumerate().filter(|s| !s.1.0.is_empty());
            Some(self.stems_for(path, rate, used.fold(0, |m, (i, _)| m | 1 << i), cancel, &|_| {})?)
        } else {
            None
        };
        Ok(ClipAudio { audio: Arc::new(TrackBuffer::from_frames(rate, &frames)), stems })
    }

    pub fn timeline_play(self: &Arc<Self>, project: Project, from: f64) -> Result<()> {
        let project = project.sanitized()?;
        self.timeline_stop();
        let sr = self.engine.sample_rate();
        let (mut tx, rx) = RingBuffer::<Frame>::new(sr as usize / 2);
        let stop = Arc::new(AtomicBool::new(false));
        let pos = Arc::new(AF64::default());
        pos.set(from.max(0.0));
        let (app, s, p) = (self.clone(), stop.clone(), pos.clone());
        let thread = std::thread::Builder::new()
            .name("odp-timeline".into())
            .spawn(move || {
                // Le clip suivant se décode pendant que le précédent joue : son entrée ne crée pas de blanc.
                let (a, c, clips) = (app.clone(), s.clone(), project.clips.clone());
                let mut ahead: Option<(String, JoinHandle<Result<ClipAudio>>)> = None;
                let r = Renderer::new(project, sr, from, move |clip| {
                    let ready = ahead.take().filter(|(id, _)| *id == clip.id).and_then(|(_, t)| t.join().ok());
                    let next = clips.iter().position(|x| x.id == clip.id).and_then(|i| clips.get(i + 1)).cloned();
                    if let Some(n) = next {
                        let (a, c, id) = (a.clone(), c.clone(), n.id.clone());
                        ahead = std::thread::Builder::new()
                            .name("odp-clip".into())
                            .spawn(move || a.clip_audio(&n, sr, &c))
                            .ok()
                            .map(|t| (id, t));
                    }
                    ready.unwrap_or_else(|| a.clip_audio(clip, sr, &c))
                });
                let mut r = match r {
                    Ok(r) => r,
                    Err(e) => return app.toast(Level::Error, e),
                };
                let mut buf = vec![[0.0f32; 2]; 1_024];
                let mut attached = Some(rx);
                loop {
                    let n = match r.render(&mut buf) {
                        Ok(n) => n,
                        Err(e) if !s.load(Ordering::Relaxed) => return app.toast(Level::Error, e),
                        Err(_) => return,
                    };
                    if n == 0 {
                        break;
                    }
                    // Branché au moteur seulement une fois le premier bloc prêt : pas de blanc audible.
                    if let Some(rx) = attached.take() {
                        app.engine.post(Msg::MasterStream(Some(Box::new(rx))));
                        app.touch();
                    }
                    for f in &buf[..n] {
                        while tx.push(*f).is_err() {
                            if s.load(Ordering::Relaxed) {
                                return;
                            }
                            p.set((r.position() as f64 - tx.buffer().capacity() as f64) / sr as f64);
                            std::thread::sleep(Duration::from_millis(4));
                        }
                    }
                }
                while tx.slots() < tx.buffer().capacity() && !s.load(Ordering::Relaxed) {
                    p.set((r.position() as f64 - (tx.buffer().capacity() - tx.slots()) as f64) / sr as f64);
                    std::thread::sleep(Duration::from_millis(10));
                }
                app.engine.post(Msg::MasterStream(None));
                app.touch();
            })
            .map_err(text)?;
        self.preview.lock().timeline = Some(Running { stop, pos, thread: Some(thread) });
        self.touch();
        Ok(())
    }

    pub fn timeline_stop(&self) {
        let r = self.preview.lock().timeline.take();
        if let Some(r) = r {
            self.engine.post(Msg::MasterStream(None));
            r.stop();
        }
        self.touch();
    }

    /// Pré-écoute au casque d'un morceau de la bibliothèque.
    pub fn preview_track(self: &Arc<Self>, id: i64, from: f64) -> Result<()> {
        self.preview_stop();
        let t = self.lib.track(id).map_err(text)?;
        let load = self.open_audio(&t)?.0;
        self.preview_stream(json!(id), load, from)
    }

    /// Écoute au casque, jamais sur la sortie du public. `tag` : ce que l'interface affiche comme écouté.
    pub(crate) fn preview_stream(self: &Arc<Self>, tag: Value, load: StreamingLoad, from: f64) -> Result<()> {
        self.preview_stop();
        let sr = self.engine.sample_rate();
        let (mut tx, rx) = RingBuffer::<Frame>::new(sr as usize / 4);
        self.engine.post(Msg::PreviewStream(Some(Box::new(rx))));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, app) = (stop.clone(), self.clone());
        let thread = std::thread::Builder::new()
            .name("odp-preview".into())
            .spawn(move || {
                let mut i = (from.max(0.0) * sr as f64) as isize;
                while !s.load(Ordering::Relaxed) {
                    let more = (i as usize) < load.buffer.len();
                    if !more && load.buffer.is_complete() {
                        break;
                    }
                    // Longueur encore inconnue, bloc pas encore reçu ou tampon plein : on patiente.
                    if !more || !load.buffer.is_ready_at(i) || tx.push(load.buffer.frame(i)).is_err() {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    i += 1;
                }
                load.cancel.store(true, Ordering::Release);
                app.touch();
            })
            .map_err(text)?;
        self.preview.lock().track = Some((tag, Running { stop, pos: Arc::default(), thread: Some(thread) }));
        self.touch();
        Ok(())
    }

    pub fn preview_stop(&self) {
        let r = self.preview.lock().track.take();
        if let Some((_, r)) = r {
            self.engine.post(Msg::PreviewStream(None));
            r.stop();
        }
        self.touch();
    }

    /// Monte une sélection en mix continu : points d'entrée et de sortie tirés de l'analyse.
    pub fn timeline_build(&self, name: &str, ids: &[i64], beats: f64, style: TransitionStyle) -> Result<Project> {
        let mut p = Project { name: name.into(), ..Default::default() };
        let mut at = 0.0;
        for (i, id) in ids.iter().take(500).enumerate() {
            let t = self.lib.track(*id).map_err(text)?;
            let a = self.lib.analysis(*id).map_err(text)?;
            let grid = self.lib.grid(*id).map_err(text)?;
            let (head, tail) = a.as_ref().map_or((0.0, t.duration), |a| (a.silence.head, a.silence.tail));
            let bar = |x: f64, up: bool| match &grid {
                Some(g) => {
                    let b = g.beat_at(x) / 4.0;
                    g.pos_at(if up { (b - 0.02).ceil() } else { b.floor() } * 4.0).clamp(0.0, t.duration)
                }
                None => x,
            };
            let end = tail.min(t.duration);
            // Une longue fin sans énergie est raccourcie à la moitié de l'outro.
            let end = a
                .as_ref()
                .and_then(|a| a.sections.iter().rev().find(|s| s.kind == SectionKind::Outro))
                .map_or(end, |s| end.min(s.start + ((end - s.start) * 0.5).max(beats * 60.0 / t.bpm.unwrap_or(120.0))));
            let (source_in, source_out) = (bar(head, true), bar(end, false));
            if source_out - source_in < 2.0 {
                return Err(format!("{} : morceau trop court pour la timeline", t.display()));
            }
            p.clips.push(Clip {
                id: format!("c{}", i + 1),
                track_id: *id,
                title: t.title.clone(),
                artist: t.artist.clone(),
                lane: (i % 2) as u8,
                start: at,
                source_in,
                source_out,
                rate: 1.0,
                key_shift: 0.0,
                gain_db: t.auto_gain,
                bpm: t.bpm.unwrap_or(0.0),
                automation: Default::default(),
                fx: None,
            });
            if i > 0 && !p.auto_transition(i - 1, i, beats, style) {
                p.clips[i].start = (p.clips[i - 1].end() - 4.0).max(p.clips[i - 1].start);
            }
            at = p.clips[i].end();
        }
        p.sanitized()
    }

    /// Exporte le mix complet, sa feuille CUE et sa tracklist.
    pub fn timeline_export(
        self: &Arc<Self>,
        project: Project,
        format: AudioFormat,
        dir: Option<PathBuf>,
    ) -> Result<u64> {
        let project = project.sanitized()?;
        if project.clips.is_empty() {
            return Err(self.tr("La timeline est vide.", "The timeline is empty.").into());
        }
        let dir = dir.unwrap_or_else(|| self.paths.music.join("Mixes"));
        std::fs::create_dir_all(&dir).map_err(text)?;
        let app = self.clone();
        self.jobs.spawn(&self.bus, "export", project.name.clone(), move |c| {
            let sr = 44_100;
            let base = sanitize_file_name(if project.name.is_empty() { "Mix" } else { &project.name });
            let file = opendeck_library::paths::unique_path(&dir.join(format!("{base}.{}", format.extension())), |p| {
                p.exists()
            });
            let part = file.with_extension(format!("part.{}", format.extension()));
            let markers = project.markers();
            let (a, cancel) = (app.clone(), c.cancel.clone());
            let mut r = Renderer::new(project, sr, 0.0, move |clip| a.clip_audio(clip, sr, &cancel))?;
            let total = r.total_frames().max(1);
            let write = || -> Result<()> {
                let mut enc = create(&part, format, sr).map_err(text)?;
                let mut buf = vec![[0.0f32; 2]; 16_384];
                loop {
                    if c.cancelled() {
                        return Err("export annulé".into());
                    }
                    let n = r.render(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    enc.write(&buf[..n]).map_err(text)?;
                    c.progress(r.position() as f32 / total as f32);
                }
                enc.finish().map_err(text)
            };
            if let Err(e) = { write }() {
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
            std::fs::rename(&part, &file).map_err(text)?;
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            std::fs::write(file.with_extension("cue"), cue_sheet(&base, &name, format, &markers)).map_err(text)?;
            std::fs::write(file.with_extension("txt"), tracklist_text(&markers)).map_err(text)?;
            Ok(json!({ "file": file, "seconds": total as f64 / sr as f64 }))
        })
    }
}
