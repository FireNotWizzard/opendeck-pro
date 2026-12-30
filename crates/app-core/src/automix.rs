//! Automix : enchaîne une file de titres sur les decks 1 et 2, calés sur la mesure.

use std::sync::Arc;

use opendeck_analyzer::SectionKind;
use opendeck_engine::commands::{CrossSide, DeckCmd, MixerCmd, SyncMode};
use opendeck_engine::shared::{DeckState, EngineState};
use opendeck_engine::stemset::{BASS, DRUMS, MELODY, OTHER, VOCALS};
use opendeck_engine::timeline::TransitionStyle;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{App, Level, Result, text};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub uid: u64,
    pub track_id: i64,
    pub title: String,
    pub artist: String,
    pub bpm: Option<f64>,
    pub camelot: Option<String>,
    pub duration: f64,
}

/// Ordres proposés pour la file.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Order {
    /// Chaque titre s'enchaîne au mieux avec le précédent : tonalité, tempo, énergie.
    Match,
    Tempo,
    Energy,
    Shuffle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    /// Un seul deck joue.
    Playing,
    /// Transition en cours.
    Mixing {
        from: usize,
        to: usize,
        /// Position du morceau sortant, en temps, au début de la transition.
        start: f64,
        beats: f64,
        style: TransitionStyle,
        /// Vrai si les deux morceaux ont une grille : transition mesurée en temps, sinon en secondes.
        gridded: bool,
    },
}

#[derive(Default)]
pub struct Automix {
    pub on: bool,
    pub queue: Vec<Item>,
    uid: u64,
    phase: Phase,
    cur: usize,
    /// Morceau préparé sur l'autre deck.
    next: Option<i64>,
    /// Déclenche la transition sans attendre la fin.
    skip: bool,
    /// Retour progressif au tempo d'origine : `(deck, tempo de départ, temps de départ)`.
    glide: Option<(usize, f64, f64)>,
    recent: Vec<i64>,
}

impl Automix {
    pub fn view(&self) -> Value {
        let phase = match self.phase {
            Phase::Idle => "idle",
            Phase::Playing => "playing",
            Phase::Mixing { .. } => "mixing",
        };
        json!({ "on": self.on, "queue": self.queue, "phase": phase, "deck": self.cur, "next": self.next })
    }

    pub fn move_item(&mut self, uid: u64, to: usize) -> bool {
        let Some(i) = self.queue.iter().position(|q| q.uid == uid) else { return false };
        let it = self.queue.remove(i);
        self.queue.insert(to.min(self.queue.len()), it);
        true
    }
}

/// Réglages des deux decks à l'avancement `p` (0..1) d'une transition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixPoint {
    /// 0 = morceau sortant, 1 = morceau entrant.
    pub x: f32,
    pub low: [f32; 2],
    pub filter: [f32; 2],
    /// Stems coupés (bit = stem), sortant puis entrant.
    pub mutes: [u8; 2],
}

pub fn mix_point(style: TransitionStyle, p: f64) -> MixPoint {
    let p = p.clamp(0.0, 1.0) as f32;
    let ramp = |a: f32, b: f32| ((p - a) / (b - a)).clamp(0.0, 1.0);
    let mut m = MixPoint { x: p, low: [1.0, 1.0], filter: [0.0, 0.0], mutes: [0, 0] };
    match style {
        TransitionStyle::Crossfade => {}
        TransitionStyle::BassSwap => {
            // L'entrant arrive sans ses graves, puis les basses s'échangent au milieu.
            m.x = 0.5 * ramp(0.0, 0.25) + 0.5 * ramp(0.75, 1.0);
            let s = ramp(0.48, 0.52);
            m.low = [1.0 - s, s];
        }
        TransitionStyle::Filter => {
            m.x = 0.5 * ramp(0.0, 0.3) + 0.5 * ramp(0.7, 1.0);
            m.filter = [0.85 * ramp(0.3, 1.0), -0.7 * (1.0 - ramp(0.0, 0.5))];
        }
        TransitionStyle::StemBlend => {
            m.x = 0.5 * ramp(0.0, 0.1) + 0.5 * ramp(0.9, 1.0);
            let bit = |s: usize| 1u8 << s;
            // Batterie, puis voix et basse à mi-parcours, puis mélodie : jamais deux voix ni deux basses.
            m.mutes = match p {
                p if p < 0.25 => [0, bit(VOCALS) | bit(BASS) | bit(MELODY) | bit(OTHER)],
                p if p < 0.5 => [bit(DRUMS), bit(VOCALS) | bit(BASS) | bit(MELODY)],
                p if p < 0.75 => [bit(DRUMS) | bit(VOCALS) | bit(BASS), bit(MELODY)],
                _ => [bit(DRUMS) | bit(VOCALS) | bit(BASS) | bit(MELODY), 0],
            };
        }
    }
    m
}

const SIDES: [f32; 2] = [-1.0, 1.0];

impl App {
    pub fn automix_add(self: &Arc<Self>, ids: &[i64], at: Option<usize>) -> Result<()> {
        let tracks = self.lib.tracks_by_ids(ids).map_err(text)?;
        let mut g = self.automix.lock();
        for (k, t) in tracks.into_iter().enumerate() {
            g.uid += 1;
            let it = Item {
                uid: g.uid,
                track_id: t.id,
                title: t.title,
                artist: t.artist,
                bpm: t.bpm,
                camelot: t.camelot,
                duration: t.duration,
            };
            let i = at.map_or(g.queue.len(), |a| a + k).min(g.queue.len());
            g.queue.insert(i, it);
        }
        drop(g);
        self.touch();
        Ok(())
    }

    pub fn automix_edit(&self, f: impl FnOnce(&mut Automix) -> bool) {
        if f(&mut self.automix.lock()) {
            self.touch();
        }
    }

    pub fn automix_set(self: &Arc<Self>, on: bool) -> Result<()> {
        let mut g = self.automix.lock();
        if on && !g.on {
            let st = self.engine.state();
            let playing = (0..2).find(|d| st.decks[*d].playing);
            if playing.is_none() && g.queue.is_empty() {
                return Err(self
                    .tr("Ajoutez d'abord des titres à la file Automix.", "Add tracks to the Automix queue first.")
                    .into());
            }
            g.cur = playing.unwrap_or(0);
            g.phase = if playing.is_some() { Phase::Playing } else { Phase::Idle };
            g.next = None;
            g.on = true;
            drop(g);
            for (d, side) in [(0, CrossSide::A), (1, CrossSide::B)] {
                self.deck_cmd(d, DeckCmd::Assign { side });
                self.deck_cmd(d, DeckCmd::Fader { value: 1.0 });
            }
        } else if !on && g.on {
            let phase = std::mem::take(&mut g.phase);
            g.on = false;
            g.next = None;
            g.glide = None;
            drop(g);
            if let Phase::Mixing { from, to, .. } = phase {
                // On rend la main avec des decks sains, sans couper le son.
                self.reset_deck(from);
                self.reset_deck(to);
            }
        }
        self.touch();
        Ok(())
    }

    pub fn automix_skip(&self) {
        self.automix.lock().skip = true;
    }

    /// Écarte le titre prévu ensuite : le suivant de la file prend sa place.
    pub fn automix_next(&self) -> Result<()> {
        let endless = self.settings.read().automix.endless;
        let mut g = self.automix.lock();
        if g.queue.is_empty() && !endless {
            return Err(self.tr("Aucun autre titre dans la file.", "No other track in the queue.").into());
        }
        match g.phase {
            Phase::Mixing { .. } => {
                return Err(self.tr("Une transition est en cours.", "A transition is in progress.").into());
            }
            Phase::Playing if g.on => g.next = None,
            _ if g.queue.is_empty() => {}
            _ => drop(g.queue.remove(0)),
        }
        drop(g);
        self.touch();
        Ok(())
    }

    /// Range la file une fois pour toutes ; elle reste modifiable ensuite.
    pub fn automix_sort(&self, by: Order) -> Result<()> {
        let mut g = self.automix.lock();
        let ids: Vec<i64> = g.queue.iter().map(|i| i.track_id).collect();
        let from = g.next.or_else(|| g.recent.last().copied());
        let tracks: std::collections::HashMap<i64, opendeck_library::model::Track> =
            self.lib.tracks_by_ids(&ids).map_err(text)?.into_iter().map(|t| (t.id, t)).collect();
        match by {
            Order::Shuffle => {
                let mut r = opendeck_engine::synth::Rng::new(self.shuffle_seed());
                g.queue.sort_by_cached_key(|_| (r.bipolar() * 1e9) as i64);
            }
            Order::Tempo => g.queue.sort_by(|a, b| a.bpm.unwrap_or(999.0).total_cmp(&b.bpm.unwrap_or(999.0))),
            Order::Energy => g.queue.sort_by_key(|i| tracks.get(&i.track_id).and_then(|t| t.energy).unwrap_or(11)),
            Order::Match => {
                // De proche en proche : à chaque pas, le titre qui s'enchaîne le mieux avec le précédent.
                let w = self.settings.read().automix.weights;
                let mut last = from.and_then(|i| self.lib.track(i).ok());
                let mut rest = std::mem::take(&mut g.queue);
                while !rest.is_empty() {
                    let fit = |i: &Item| match (&last, tracks.get(&i.track_id)) {
                        (Some(a), Some(b)) => crate::suggest::score(&crate::suggest::compare(a, b).0, &w),
                        _ => 0.0,
                    };
                    let best = (0..rest.len()).max_by(|a, b| fit(&rest[*a]).total_cmp(&fit(&rest[*b])).then(b.cmp(a)));
                    let it = rest.remove(best.unwrap_or(0));
                    last = tracks.get(&it.track_id).cloned().or(last);
                    g.queue.push(it);
                }
            }
        }
        drop(g);
        self.touch();
        Ok(())
    }

    /// Un titre illisible quitte la file, sinon la répétition le proposerait sans fin.
    fn automix_drop(&self, id: i64, why: String) {
        self.automix.lock().queue.retain(|i| i.track_id != id);
        self.toast(Level::Warning, why);
    }

    fn shuffle_seed(&self) -> u32 {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        t.map_or(1, |d| d.subsec_nanos() ^ d.as_secs() as u32) | 1
    }

    fn reset_deck(&self, d: usize) {
        self.deck_cmd(d, DeckCmd::Eq { band: 0, gain: 1.0 });
        self.deck_cmd(d, DeckCmd::Color { value: 0.0 });
        (0..5).for_each(|s| self.deck_cmd(d, DeckCmd::StemMute { stem: s, on: false }));
    }

    fn cross(&self, x: f32) {
        let _ = self.engine_cmd(MixerCmd::Crossfader { value: x }.into());
    }

    pub(crate) fn automix_ended(self: &Arc<Self>, deck: usize) {
        let mut g = self.automix.lock();
        if g.on && g.phase == Phase::Playing && g.cur == deck {
            // Fin atteinte sans transition possible (morceau trop court) : enchaînement immédiat.
            g.skip = true;
        }
    }

    /// Où commencer à mixer le morceau sortant, en secondes, pour une transition de `beats` temps.
    fn mix_out(&self, deck: usize, d: &DeckState, beats: f64) -> f64 {
        let g = self.decks.lock();
        let (a, grid) = (&g[deck].analysis, &g[deck].grid);
        let end = a.as_ref().map(|a| a.silence.tail).filter(|t| *t > 1.0).unwrap_or(d.duration).min(d.duration);
        let Some(grid) = grid else { return (end - 8.0).max(0.0) };
        let len = beats * 60.0 / grid.bpm_at(end).max(20.0);
        let outro =
            a.as_ref().and_then(|a| a.sections.iter().rev().find(|s| s.kind == SectionKind::Outro)).map(|s| s.start);
        let at = outro.filter(|o| end - o >= len * 0.75).unwrap_or(end - len).min(end - len.min(end * 0.5));
        // Toujours sur un début de phrase de quatre mesures.
        grid.pos_at((grid.beat_at(at.max(0.0)) / 16.0).floor() * 16.0).max(0.0)
    }

    /// Point d'entrée du morceau suivant : premier temps de mesure audible.
    fn mix_in(&self, deck: usize) -> f64 {
        let g = self.decks.lock();
        let head = g[deck].analysis.as_ref().map_or(0.0, |a| a.silence.head);
        match &g[deck].grid {
            Some(grid) => {
                let b = (grid.beat_at(head) / 4.0 - 0.02).ceil() * 4.0;
                grid.pos_at(b).max(0.0)
            }
            None => head,
        }
    }

    fn pop_next(self: &Arc<Self>, reference: Option<i64>) -> Option<i64> {
        let mut g = self.automix.lock();
        if !g.queue.is_empty() {
            let it = g.queue.remove(0);
            if self.settings.read().automix.repeat {
                g.uid += 1;
                let uid = g.uid;
                g.queue.push(Item { uid, ..it.clone() });
            }
            return Some(it.track_id);
        }
        let recent = g.recent.clone();
        drop(g);
        if !self.settings.read().automix.endless {
            return None;
        }
        let s = self.suggest(reference?, 1, &recent, None).ok()?;
        s.into_iter().next().map(|s| s.track.id)
    }

    pub(crate) fn automix_tick(self: &Arc<Self>, st: &EngineState) {
        let (on, phase, cur, next, skip, glide) = {
            let g = self.automix.lock();
            (g.on, g.phase, g.cur, g.next, g.skip, g.glide)
        };
        if !on {
            return;
        }
        if let Some((d, t0, b0)) = glide {
            // Retour au tempo d'origine étalé sur 32 temps, inaudible avec le Master Tempo.
            let k = ((st.decks[d].beat - b0) / 32.0).clamp(0.0, 1.0);
            self.deck_cmd(d, DeckCmd::SetTempo { value: t0 * (1.0 - k) });
            if k >= 1.0 || !st.decks[d].playing {
                self.automix.lock().glide = None;
            }
        }
        match phase {
            Phase::Idle => {
                let last = self.automix.lock().recent.last().copied();
                let Some(id) = self.pop_next(last) else {
                    let _ = self.automix_set(false);
                    self.toast(Level::Info, self.tr("Automix terminé.", "Automix finished."));
                    return;
                };
                self.reset_deck(cur);
                self.cross(SIDES[cur]);
                self.deck_cmd(cur, DeckCmd::SetSync { mode: SyncMode::Off });
                self.deck_cmd(cur, DeckCmd::SetTempo { value: 0.0 });
                match self.load_track(cur, id, true) {
                    Ok(()) => {
                        let mut g = self.automix.lock();
                        g.phase = Phase::Playing;
                        g.recent.push(id);
                    }
                    Err(e) => self.automix_drop(id, e),
                }
                self.touch();
            }
            Phase::Playing => self.automix_playing(st, cur, next, skip),
            Phase::Mixing { from, to, start, beats, style, gridded } => {
                let d = &st.decks[from];
                let at = if gridded { d.beat } else { d.position };
                let ended = !d.playing || !st.decks[to].playing && st.decks[to].position > 0.0 && at - start > 1.0;
                let p = if ended { 1.0 } else { (at - start) / beats };
                self.apply_mix(from, to, &mix_point(style, p));
                if p >= 1.0 {
                    self.finish_mix(st, from, to);
                }
            }
        }
    }

    fn automix_playing(self: &Arc<Self>, st: &EngineState, cur: usize, next: Option<i64>, skip: bool) {
        let d = &st.decks[cur];
        let to = 1 - cur;
        // Le chargement n'est pas instantané : le moteur doit d'abord annoncer le bon morceau.
        let (load_id, cur_id, other) = {
            let g = self.decks.lock();
            (g[cur].load_id, g[cur].track.as_ref().map(|t| t.id), g[to].track.as_ref().map(|t| t.id))
        };
        if d.load_id != load_id || load_id == 0 {
            return;
        }
        let Some(next) = next else {
            if st.decks[to].playing {
                return;
            }
            // Préparation : dès que le titre courant est lancé.
            if let Some(id) = self.pop_next(cur_id) {
                match self.load_track(to, id, false) {
                    Ok(()) => {
                        let mut g = self.automix.lock();
                        g.next = Some(id);
                        g.recent.push(id);
                        let n = g.recent.len().saturating_sub(200);
                        g.recent.drain(..n);
                    }
                    Err(e) => self.automix_drop(id, e),
                }
                self.touch();
            } else if !d.playing && d.position > 0.0 {
                let mut g = self.automix.lock();
                g.phase = Phase::Idle;
                g.skip = false;
            }
            return;
        };
        if other != Some(next) {
            // Le deck préparé a été remplacé à la main : on prépare un autre titre.
            self.automix.lock().next = None;
            return;
        }
        let s = self.settings.read().automix.clone();
        let (a, b, ready, stems) = {
            let g = self.decks.lock();
            let analyzed =
                g[to].track.as_ref().is_some_and(|t| t.analyzed) || self.meters.lock().failed.contains(&next);
            // Le mélange par stems échange basses et batteries : voix et instrumental seuls n'y suffisent pas.
            let four = |d: usize| g[d].stem_set.is_some() && g[d].stems.parts >> BASS & 1 == 1;
            let stems = four(cur) && four(to);
            (g[cur].grid.is_some(), g[to].grid.is_some(), analyzed, stems)
        };
        let gridded = a && b;
        let end = d.duration > 0.0 && d.duration - d.position < 12.0;
        if st.decks[to].load_id == 0 || (!ready && !end && !skip) {
            return;
        }
        let out = self.mix_out(cur, d, s.beats);
        if d.playing && d.position < out && !skip {
            return;
        }
        let style = match s.style {
            TransitionStyle::StemBlend if !stems => TransitionStyle::BassSwap,
            _ if !gridded => TransitionStyle::Crossfade,
            x => x,
        };
        // Ne pas demander plus de temps qu'il n'en reste.
        let left = if gridded {
            (d.duration - d.position).max(0.0) * d.bpm / 60.0
        } else {
            (d.duration - d.position).max(0.0)
        };
        let want = if gridded { s.beats } else { 8.0 };
        let beats = if d.playing { want.min(left * 0.95).max(1.0) } else { 0.001 };
        self.reset_deck(to);
        self.apply_mix(cur, to, &mix_point(style, 0.0));
        self.deck_cmd(to, DeckCmd::Seek { sec: self.mix_in(to) });
        if gridded && d.playing {
            self.deck_cmd(cur, DeckCmd::SetSync { mode: SyncMode::Off });
            self.deck_cmd(cur, DeckCmd::SetLeader);
            self.deck_cmd(to, DeckCmd::SetSync { mode: SyncMode::Smart });
        } else {
            self.deck_cmd(to, DeckCmd::SetSync { mode: SyncMode::Off });
            self.deck_cmd(to, DeckCmd::SetTempo { value: 0.0 });
        }
        self.deck_cmd(to, DeckCmd::Play);
        let mut g = self.automix.lock();
        g.glide = None;
        g.skip = false;
        g.phase =
            Phase::Mixing { from: cur, to, start: if gridded { d.beat } else { d.position }, beats, style, gridded };
        drop(g);
        self.touch();
    }

    fn apply_mix(&self, from: usize, to: usize, m: &MixPoint) {
        self.cross(SIDES[from] + (SIDES[to] - SIDES[from]) * m.x);
        for (k, d) in [from, to].into_iter().enumerate() {
            let st = &self.engine.shared().decks[d];
            if (st.eq[0].get() - m.low[k]).abs() > 1e-3 {
                self.deck_cmd(d, DeckCmd::Eq { band: 0, gain: m.low[k] });
            }
            if (st.color.get() - m.filter[k]).abs() > 1e-3 {
                self.deck_cmd(d, DeckCmd::Color { value: m.filter[k] });
            }
            let now = st.stem_mutes.load(std::sync::atomic::Ordering::Relaxed);
            for s in 0..5u8 {
                if (now ^ m.mutes[k]) >> s & 1 == 1 {
                    self.deck_cmd(d, DeckCmd::StemMute { stem: s, on: m.mutes[k] >> s & 1 == 1 });
                }
            }
        }
    }

    fn finish_mix(&self, st: &EngineState, from: usize, to: usize) {
        self.deck_cmd(from, DeckCmd::Pause);
        self.reset_deck(from);
        self.reset_deck(to);
        self.cross(SIDES[to]);
        self.deck_cmd(to, DeckCmd::SetLeader);
        self.deck_cmd(to, DeckCmd::SetSync { mode: SyncMode::Off });
        let d = &st.decks[to];
        let restore = self.settings.read().automix.restore_tempo;
        // Vitesse réelle au moment où la synchronisation est relâchée.
        let t = d.rate - 1.0;
        let mut g = self.automix.lock();
        g.glide = (restore && t.abs() > 1e-4 && d.sync > 0).then_some((to, t, d.beat));
        g.phase = Phase::Playing;
        g.cur = to;
        g.next = None;
        g.skip = false;
        drop(g);
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_start_and_end_cleanly() {
        use TransitionStyle::*;
        for s in [Crossfade, BassSwap, Filter, StemBlend] {
            let (a, b) = (mix_point(s, 0.0), mix_point(s, 1.0));
            assert_eq!((a.x, b.x), (0.0, 1.0), "{s:?}");
            assert_eq!((a.low[0], a.filter[0], a.mutes[0]), (1.0, 0.0, 0), "{s:?} : sortant intact au départ");
            assert_eq!((b.low[1], b.filter[1], b.mutes[1]), (1.0, 0.0, 0), "{s:?} : entrant intact à l'arrivée");
        }
        for k in 0..=100 {
            let m = mix_point(BassSwap, k as f64 / 100.0);
            assert!(m.low[0] + m.low[1] <= 1.01, "jamais deux basses pleines");
            let m = mix_point(StemBlend, k as f64 / 100.0);
            for s in [VOCALS, BASS] {
                assert!(m.mutes[0] >> s & 1 == 1 || m.mutes[1] >> s & 1 == 1, "voix et basse uniques");
            }
        }
    }
}
