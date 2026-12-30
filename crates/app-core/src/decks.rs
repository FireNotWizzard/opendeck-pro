//! Chargement des morceaux et tout ce qui les accompagne : points, grille, Flip, boucles enregistrées.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use opendeck_analyzer::Analysis;
use opendeck_analyzer::queue::Priority;
use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::commands::{CrossSide, DeckCmd};
use opendeck_engine::deck::{FlipSeq, LoadedTrack, MAX_FLIP_EVENTS, RtEvent};
use opendeck_engine::decode::DecodeError;
use opendeck_engine::decode::cues::prepare;
use opendeck_engine::engine::Msg;
use opendeck_engine::grid::{Anchor, BeatGrid};
use opendeck_engine::shared::{DeckState, EngineState};
use opendeck_engine::stemset::StemSet;
use opendeck_engine::{NUM_DECKS, NUM_HOTCUES};
use opendeck_library::TrackPatch;
use opendeck_library::model::{Cue, CueKind, Track};
use serde::{Deserialize, Serialize};

use crate::{App, Event, Level, Result, text};

/// Couleurs par défaut des hot cues, dans l'ordre des pads.
pub const CUE_COLORS: [&str; NUM_HOTCUES] = [
    "#ff5a6e", "#ff9d45", "#ffd34d", "#4cd98a", "#38cbe6", "#5b8dff", "#a97cff", "#f07bdc", "#ff5a6e", "#ff9d45",
    "#ffd34d", "#4cd98a", "#38cbe6", "#5b8dff", "#a97cff", "#f07bdc",
];

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StemView {
    /// `none`, `missing` (modèle à installer), `working`, `ready` ou `failed`.
    pub state: &'static str,
    pub progress: f32,
    pub model: String,
    /// Faux pour les filtres, jamais présentés comme de l'IA.
    pub ai: bool,
    /// Stems présents (bit i = stem i).
    pub parts: u8,
    /// Ce qui a réellement calculé : CUDA, DirectML, CoreML, CPU, CPU INT8 ou DSP.
    pub backend: String,
    /// Relu du disque, sans nouveau calcul.
    pub cached: bool,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlipInfo {
    pub id: i64,
    pub name: String,
    pub jumps: usize,
}

#[derive(Default)]
pub struct DeckSlot {
    pub load_id: u64,
    pub track: Option<Track>,
    pub audio: Option<Arc<TrackBuffer>>,
    cancel: Option<Arc<AtomicBool>>,
    result: Option<Receiver<std::result::Result<u64, DecodeError>>>,
    pub grid: Option<Arc<BeatGrid>>,
    pub analysis: Option<Analysis>,
    pub cues: Vec<Cue>,
    pub stems: StemView,
    pub stem_set: Option<Arc<StemSet>>,
    pub stem_cancel: Option<Arc<AtomicBool>>,
    pub flips: Vec<FlipInfo>,
    pub flip: FlipSeq,
    pub flip_ready: bool,
    /// Version des hot cues du moteur déjà recopiée ; `None` tant que le morceau n'y est pas chargé.
    seen_cues: Option<u32>,
    /// Passages chantés, en secondes.
    pub vocals: Vec<[f32; 2]>,
    pub(crate) vocals_from: Option<crate::vocals::Source>,
    pub on_air: f32,
    pub logged: bool,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(tag = "edit", rename_all = "camelCase")]
pub enum GridEdit {
    /// Décale toute la grille.
    Shift {
        ms: f64,
    },
    /// Fait du point de lecture un premier temps de mesure.
    Downbeat,
    /// Double ou divise le tempo.
    Scale {
        factor: f64,
    },
    Bpm {
        bpm: f64,
    },
    /// Ajoute un repère de tempo variable au point de lecture.
    Anchor,
}

fn side_gain(side: u8, x: f32) -> f32 {
    match side {
        s if s == CrossSide::A as u8 => (1.0 - x).min(1.0),
        s if s == CrossSide::B as u8 => (1.0 + x).min(1.0),
        _ => 1.0,
    }
}

/// Vrai si le deck s'entend dans la salle.
pub fn audible(d: &DeckState, crossfader: f32) -> bool {
    d.playing && d.fader > 0.1 && side_gain(d.assign, crossfader) > 0.1
}

pub(crate) fn check_deck(d: u8) -> Result<usize> {
    if (d as usize) < NUM_DECKS { Ok(d as usize) } else { Err("deck inconnu".into()) }
}

impl App {
    pub fn load_track(self: &Arc<Self>, deck: usize, id: i64, play: bool) -> Result<()> {
        let s = self.settings();
        let st = self.engine.state();
        if s.decks.lock_playing && st.decks[deck].playing && !play {
            return Err(self.tr("Ce deck est en lecture.", "This deck is playing.").into());
        }
        let track = self.lib.track(id).map_err(text)?;
        // `whole` : faux tant qu'un serveur envoie encore le morceau. L'analyse et les stems attendent la fin.
        let (load, whole) = self.open_audio(&track)?;
        self.persist_deck(deck);
        let analysis = self.lib.analysis(id).map_err(text)?;
        let grid = self.lib.grid(id).map_err(text)?.map(Arc::new);
        let cues = self.lib.cues(id).map_err(text)?;
        let mut hotcues = [None; NUM_HOTCUES];
        for c in cues.iter().filter(|c| c.kind == CueKind::Hot) {
            if let Some(h) = hotcues.get_mut(c.idx as usize) {
                *h = Some((c.sec, c.loop_sec));
            }
        }
        let cue_sec = if track.cue_sec > 0.0 { track.cue_sec } else { auto_cue(&s, analysis.as_ref()) };
        // Le CUE et les repères jouent dès l'appui, sans attendre que le décodage arrive jusqu'à eux.
        if whole {
            let at = std::iter::once(cue_sec).chain(cues.iter().map(|c| c.sec)).collect();
            prepare(std::path::Path::new(&track.path), load.buffer.clone(), at, load.cancel.clone());
        }
        let stems_key = track.id;
        let new = LoadedTrack {
            load_id: 0,
            audio: load.buffer.clone(),
            grid: grid.clone(),
            stems: None,
            gain_db: if s.decks.auto_gain { track.auto_gain } else { 0.0 },
            cue_sec,
            hotcues,
        };
        let flips = self.read_flips(id);
        // Une bibliothèque restaurée depuis le cloud n'a plus ses formes d'onde détaillées.
        let analyzed = track.analyzed && matches!(self.lib.waveform(id, false), Ok(Some(w)) if w.len() > 64);
        {
            let mut g = self.decks.lock();
            let slot = &mut g[deck];
            [&slot.cancel, &slot.stem_cancel].into_iter().flatten().for_each(|c| c.store(true, Ordering::Release));
            let load_id = self.engine.load(deck, new);
            *slot = DeckSlot {
                load_id,
                track: Some(track),
                audio: Some(load.buffer),
                cancel: Some(load.cancel),
                result: Some(load.result),
                grid,
                analysis,
                cues,
                flips,
                stems: StemView { state: "none", ..Default::default() },
                ..Default::default()
            };
        }
        for c in [
            DeckCmd::SetKeyShift { semitones: 0.0 },
            DeckCmd::SetKeylock { on: st.decks[deck].keylock || (st.decks[deck].load_id == 0 && s.decks.keylock) },
        ] {
            self.deck_cmd(deck, c);
        }
        if play {
            self.deck_cmd(deck, DeckCmd::Play);
        }
        if !analyzed && whole {
            self.analyze_tracks(&[id], Priority::Urgent);
        }
        self.touch();
        if whole {
            self.stems_on_load(deck, stems_key, s.stems.auto);
        }
        Ok(())
    }

    pub fn eject(&self, deck: usize) -> Result<()> {
        if self.settings.read().decks.lock_playing && self.engine.state().decks[deck].playing {
            return Err(self.tr("Ce deck est en lecture.", "This deck is playing.").into());
        }
        self.persist_deck(deck);
        let mut g = self.decks.lock();
        let slot = &mut g[deck];
        [&slot.cancel, &slot.stem_cancel].into_iter().flatten().for_each(|c| c.store(true, Ordering::Release));
        *slot = DeckSlot::default();
        drop(g);
        self.engine.eject(deck);
        self.touch();
        Ok(())
    }

    /// Mémorise le point CUE du morceau qui quitte le deck.
    pub(crate) fn persist_deck(&self, deck: usize) {
        let (id, load, old) = {
            let g = self.decks.lock();
            let Some(t) = &g[deck].track else { return };
            (t.id, g[deck].load_id, t.cue_sec)
        };
        let d = self.engine.shared().decks[deck].snapshot();
        if d.load_id == load && (d.cue_point - old).abs() > 0.001 && d.cue_point >= 0.0 {
            let p = TrackPatch { cue_sec: Some(d.cue_point), ..Default::default() };
            if let Err(e) = self.lib.update_track(id, &p) {
                tracing::warn!(error = %e, "point CUE non enregistré");
            }
        }
    }

    /// Fins de décodage et modifications de hot cues faites dans le moteur.
    pub(crate) fn poll_loads(self: &Arc<Self>) {
        let mut problems = vec![];
        let mut cues: Vec<(i64, Cue, bool)> = vec![];
        {
            let mut g = self.decks.lock();
            for (d, slot) in g.iter_mut().enumerate() {
                match slot.result.as_ref().map(Receiver::try_recv) {
                    Some(Ok(Ok(_))) => {
                        slot.result = None;
                        self.touch();
                    }
                    Some(Ok(Err(DecodeError::Cancelled)) | Err(TryRecvError::Disconnected)) => slot.result = None,
                    Some(Ok(Err(e))) => {
                        slot.result = None;
                        problems.push(e.to_string());
                    }
                    _ => {}
                }
                let sh = &self.engine.shared().decks[d];
                let Some(id) = slot.track.as_ref().map(|t| t.id) else { continue };
                if sh.load_id.load(Ordering::Acquire) != slot.load_id {
                    continue;
                }
                let v = sh.hotcue_version.load(Ordering::Acquire);
                match slot.seen_cues {
                    // Premier passage après le chargement : le moteur contient ce que nous lui avons donné.
                    None => slot.seen_cues = Some(v),
                    Some(o) if o != v => {
                        slot.seen_cues = Some(v);
                        for (i, h) in sh.snapshot().hotcues.into_iter().enumerate() {
                            let at = slot.cues.iter().position(|c| c.kind == CueKind::Hot && c.idx as usize == i);
                            match (h, at) {
                                (Some(h), Some(k)) => {
                                    let c = &mut slot.cues[k];
                                    if (c.sec - h.sec).abs() > 1e-6 || (c.loop_sec - h.loop_sec).abs() > 1e-6 {
                                        (c.sec, c.loop_sec) = (h.sec, h.loop_sec);
                                        cues.push((id, c.clone(), true));
                                    }
                                }
                                (Some(h), None) => {
                                    let c = Cue {
                                        kind: CueKind::Hot,
                                        idx: i as u8,
                                        sec: h.sec,
                                        loop_sec: h.loop_sec,
                                        name: String::new(),
                                        color: CUE_COLORS[i].into(),
                                    };
                                    slot.cues.push(c.clone());
                                    cues.push((id, c, true));
                                }
                                (None, Some(k)) => cues.push((id, slot.cues.remove(k), false)),
                                (None, None) => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if !cues.is_empty() {
            self.touch();
        }
        for (id, c, keep) in cues {
            let r = if keep { self.lib.set_cue(id, &c) } else { self.lib.delete_cue(id, c.kind, c.idx) };
            if let Err(e) = r {
                tracing::warn!(error = %e, "hot cue non enregistré");
            }
        }
        for p in problems {
            self.toast(Level::Error, p);
            self.touch();
        }
    }

    pub(crate) fn poll_engine(self: &Arc<Self>) {
        while let Some(e) = self.engine.poll_event() {
            match e {
                RtEvent::TrackEnded { deck } => self.automix_ended(deck as usize),
                RtEvent::FlipEvent { deck, index, from, to } => {
                    let mut g = self.decks.lock();
                    let f = &mut g[deck as usize].flip;
                    if index == 0 {
                        f.events.clear();
                    }
                    f.events.push((from, to));
                }
                RtEvent::FlipDone { deck, start, end, len } => {
                    let mut g = self.decks.lock();
                    let s = &mut g[deck as usize];
                    (s.flip.start, s.flip.end) = (start, end);
                    s.flip.events.truncate(len as usize);
                    s.flip_ready = true;
                    drop(g);
                    self.touch();
                }
            }
        }
    }

    /// Journal de session, marqueurs d'enregistrement et titre diffusé : ce que la salle entend.
    pub(crate) fn follow_audience(self: &Arc<Self>, st: &EngineState, secs: f32) {
        let mut marks = vec![];
        let mut plays = vec![];
        {
            let mut g = self.decks.lock();
            for (d, slot) in g.iter_mut().enumerate() {
                let Some(t) = &slot.track else { continue };
                if st.decks[d].load_id != slot.load_id || !audible(&st.decks[d], st.crossfader) {
                    continue;
                }
                let before = slot.on_air;
                // Au plus une seconde à la fois : une mise en veille n'est pas du temps d'antenne.
                slot.on_air += secs.min(1.0);
                if before < 3.0 && slot.on_air >= 3.0 {
                    marks.push((t.title.clone(), t.artist.clone()));
                }
                if !slot.logged && slot.on_air >= 20.0 {
                    slot.logged = true;
                    plays.push((t.id, d as u8));
                }
            }
        }
        for (title, artist) in marks {
            if let Some(r) = &*self.recording.lock() {
                r.rec.mark(&title, &artist);
            }
            if let Some(b) = &*self.broadcast.lock() {
                b.announce(&title, &artist);
            }
        }
        for (id, deck) in plays {
            if self.session.load(Ordering::Relaxed) == 0 {
                match self.lib.start_session("") {
                    Ok(s) => {
                        self.session.store(s, Ordering::Relaxed);
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                        self.session_at.store(now.map_or(0, |d| d.as_secs() as i64), Ordering::Relaxed);
                    }
                    Err(e) => tracing::warn!(error = %e, "session non créée"),
                }
            }
            if let Err(e) = self.lib.log_play(self.session.load(Ordering::Relaxed), id, deck) {
                tracing::warn!(error = %e, "lecture non journalisée");
            }
            self.bus.emit(&Event::Library);
            self.touch();
        }
    }

    fn with_track<T>(&self, deck: usize, f: impl FnOnce(&mut DeckSlot, i64) -> T) -> Result<T> {
        let mut g = self.decks.lock();
        let id = g[deck].track.as_ref().map(|t| t.id);
        match id {
            Some(id) => Ok(f(&mut g[deck], id)),
            None => Err(self.tr("Aucun morceau sur ce deck.", "No track on this deck.").into()),
        }
    }

    pub fn edit_grid(self: &Arc<Self>, deck: usize, e: GridEdit) -> Result<()> {
        let pos = self.engine.shared().decks[deck].position.get();
        let (id, old, load) = self.with_track(deck, |s, id| (id, s.grid.clone(), s.load_id))?;
        let grid = match (e, old) {
            (GridEdit::Bpm { bpm }, old) if bpm.is_finite() && (20.0..=400.0).contains(&bpm) => {
                // Le premier temps le plus proche de la tête de lecture ne bouge pas.
                let at = old.map_or(pos, |g| g.pos_at((g.beat_at(pos) / 4.0).round() * 4.0));
                BeatGrid::constant(at, bpm)
            }
            (_, None) => {
                return Err(self.tr("Ce morceau n'a pas encore de grille.", "This track has no grid yet.").into());
            }
            (GridEdit::Shift { ms }, Some(g)) if ms.is_finite() => g.shifted(ms.clamp(-5_000.0, 5_000.0) / 1_000.0),
            (GridEdit::Downbeat, Some(g)) => g.with_downbeat_at(pos),
            (GridEdit::Scale { factor }, Some(g)) if [0.5, 2.0].contains(&factor) => {
                g.scaled(factor).ok_or("tempo hors limites")?
            }
            (GridEdit::Anchor, Some(g)) => g.with_anchor(pos).ok_or("repère trop proche d'un autre")?,
            _ => return Err("valeur refusée".into()),
        };
        self.lib.set_grid(id, &grid, true).map_err(text)?;
        self.give_grid(deck, load, id, grid)?;
        Ok(())
    }

    fn give_grid(&self, deck: usize, load_id: u64, id: i64, grid: BeatGrid) -> Result<()> {
        let g = Arc::new(grid);
        let t = self.lib.track(id).map_err(text)?;
        let mut d = self.decks.lock();
        if d[deck].load_id != load_id {
            return Ok(());
        }
        d[deck].grid = Some(g.clone());
        d[deck].track = Some(t);
        drop(d);
        self.engine.post(Msg::Grid { deck: deck as u8, load_id, grid: Some(g) });
        self.touch();
        self.bus.emit(&Event::Library);
        Ok(())
    }

    /// Une analyse vient de se terminer : met à jour les decks qui portent ce morceau.
    pub(crate) fn refresh_decks(self: &Arc<Self>, id: i64) {
        let s = self.settings();
        let Ok(track) = self.lib.track(id) else { return };
        let (Ok(analysis), Ok(grid)) = (self.lib.analysis(id), self.lib.grid(id)) else { return };
        let grid = grid.map(Arc::new);
        let mut todo = vec![];
        {
            let mut g = self.decks.lock();
            for (d, slot) in g.iter_mut().enumerate() {
                if slot.track.as_ref().is_some_and(|t| t.id == id) {
                    let cue = slot.track.as_ref().map_or(0.0, |t| t.cue_sec);
                    slot.track = Some(track.clone());
                    slot.analysis = analysis.clone();
                    slot.grid = grid.clone();
                    todo.push((d, slot.load_id, cue));
                }
            }
        }
        for (d, load_id, cue) in todo {
            self.engine.post(Msg::Grid { deck: d as u8, load_id, grid: grid.clone() });
            if s.decks.auto_gain {
                self.deck_cmd(d, DeckCmd::AutoGain { db: track.auto_gain });
            }
            let st = self.engine.shared().decks[d].snapshot();
            let auto = auto_cue(&s, analysis.as_ref());
            if cue <= 0.0 && auto > 0.0 && !st.playing && st.position.abs() < 0.001 {
                self.deck_cmd(d, DeckCmd::SetCuePoint { sec: auto });
                self.deck_cmd(d, DeckCmd::Seek { sec: auto });
            }
        }
        self.touch();
    }

    /// Renomme ou recolore un point, sans le déplacer.
    pub fn edit_cue(
        &self,
        deck: usize,
        kind: CueKind,
        idx: u8,
        name: Option<String>,
        color: Option<String>,
    ) -> Result<()> {
        let (id, cue) = self.with_track(deck, |s, id| {
            let c = s.cues.iter_mut().find(|c| c.kind == kind && c.idx == idx);
            (
                id,
                c.map(|c| {
                    if let Some(n) = name {
                        c.name = opendeck_library::validate::clean_text(&n, 60);
                    }
                    if let Some(k) = color {
                        c.color = opendeck_library::model::clean_color(&k);
                    }
                    c.clone()
                }),
            )
        })?;
        let cue = cue.ok_or_else(|| self.tr("Point inexistant.", "No such cue.").to_string())?;
        self.lib.set_cue(id, &cue).map_err(text)?;
        self.touch();
        Ok(())
    }

    pub fn save_loop(&self, deck: usize, idx: u8) -> Result<()> {
        let d = self.engine.shared().decks[deck].snapshot();
        let (Some(a), Some(b)) = (d.loop_in, d.loop_out) else {
            return Err(self.tr("Posez d'abord une boucle.", "Set a loop first.").into());
        };
        if idx >= 8 {
            return Err("emplacement inconnu".into());
        }
        let cue = Cue {
            kind: CueKind::Loop,
            idx,
            sec: a,
            loop_sec: b - a,
            name: String::new(),
            color: CUE_COLORS[idx as usize].into(),
        };
        let id = self.with_track(deck, |s, id| {
            s.cues.retain(|c| c.kind != CueKind::Loop || c.idx != idx);
            s.cues.push(cue.clone());
            id
        })?;
        self.lib.set_cue(id, &cue).map_err(text)?;
        self.touch();
        Ok(())
    }

    pub fn recall_loop(&self, deck: usize, idx: u8) -> Result<()> {
        let c =
            self.with_track(deck, |s, _| s.cues.iter().find(|c| c.kind == CueKind::Loop && c.idx == idx).cloned())?;
        let c = c.ok_or_else(|| self.tr("Emplacement vide.", "Empty slot.").to_string())?;
        self.deck_cmd(deck, DeckCmd::LoopSet { start_sec: c.sec, end_sec: c.sec + c.loop_sec, active: true });
        self.deck_cmd(deck, DeckCmd::Seek { sec: c.sec });
        Ok(())
    }

    pub fn delete_loop(&self, deck: usize, idx: u8) -> Result<()> {
        let id = self.with_track(deck, |s, id| {
            s.cues.retain(|c| c.kind != CueKind::Loop || c.idx != idx);
            id
        })?;
        self.lib.delete_cue(id, CueKind::Loop, idx).map_err(text)?;
        self.touch();
        Ok(())
    }

    fn read_flips(&self, id: i64) -> Vec<FlipInfo> {
        let jumps = |j: &str| serde_json::from_str::<FlipSeq>(j).map_or(0, |f| f.events.len());
        self.lib
            .flips(id)
            .map(|v| v.into_iter().map(|(id, name, j)| FlipInfo { id, name, jumps: jumps(&j) }).collect())
            .unwrap_or_default()
    }

    pub fn save_flip(&self, deck: usize, name: &str) -> Result<()> {
        let (id, seq) = self.with_track(deck, |s, id| (id, s.flip_ready.then(|| s.flip.clone())))?;
        let seq = seq.filter(|f| !f.events.is_empty()).ok_or_else(|| {
            self.tr("Enregistrez d'abord une séquence de sauts.", "Record a jump sequence first.").to_string()
        })?;
        let name = opendeck_library::validate::clean_text(name, 60);
        let name = if name.is_empty() { format!("Flip {}", self.read_flips(id).len() + 1) } else { name };
        self.lib.save_flip(id, &name, &serde_json::to_string(&seq).map_err(text)?).map_err(text)?;
        let f = self.read_flips(id);
        self.decks.lock()[deck].flips = f;
        self.touch();
        Ok(())
    }

    pub fn load_flip(&self, deck: usize, flip: i64) -> Result<()> {
        let id = self.with_track(deck, |_, id| id)?;
        let (_, _, json) = self
            .lib
            .flips(id)
            .map_err(text)?
            .into_iter()
            .find(|f| f.0 == flip)
            .ok_or_else(|| self.tr("Séquence introuvable.", "Sequence not found.").to_string())?;
        let mut seq: FlipSeq = serde_json::from_str(&json).map_err(text)?;
        seq.events.truncate(MAX_FLIP_EVENTS);
        self.with_track(deck, |s, _| {
            s.flip = seq.clone();
            s.flip_ready = true;
        })?;
        self.engine.post(Msg::Flip { deck: deck as u8, seq: Box::new(seq) });
        self.touch();
        Ok(())
    }

    pub fn delete_flip(&self, deck: usize, flip: i64) -> Result<()> {
        self.lib.delete_flip(flip).map_err(text)?;
        let id = self.with_track(deck, |_, id| id)?;
        let f = self.read_flips(id);
        self.decks.lock()[deck].flips = f;
        self.touch();
        Ok(())
    }

    /// Copie de la grille d'un deck, pour l'affichage et les transitions.
    pub fn deck_grid(&self, deck: usize) -> Option<Vec<Anchor>> {
        self.decks.lock()[deck].grid.as_ref().map(|g| g.anchors().to_vec())
    }
}

/// Premier son audible, ramené sur le premier temps de mesure suivant quand la grille est connue.
fn auto_cue(s: &crate::Settings, a: Option<&Analysis>) -> f64 {
    let Some(a) = a.filter(|_| s.decks.auto_cue) else { return 0.0 };
    let head = a.silence.head;
    match &a.grid {
        Some(g) if a.bpm_confidence > 0.3 => {
            let beat = g.beat_at(head);
            let near = g.pos_at(beat.round());
            if (near - head).abs() < 0.06 { near.max(0.0) } else { head }
        }
        _ => head,
    }
}
