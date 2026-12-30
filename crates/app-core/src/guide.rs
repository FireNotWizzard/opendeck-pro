//! Guide de calage : pour chaque deck, faut-il ralentir, accélérer, pousser ou retenir le plateau ?
//!
//! Le même calcul sert aux flèches lumineuses du contrôleur et à celles de l'écran, sur les quatre decks et avec
//! n'importe quel contrôleur. Il est refait toutes les 20 ms.

use opendeck_engine::NUM_DECKS;
use opendeck_engine::shared::{DeckState, EngineState};
use serde::Serialize;

/// Écart de tempo, en BPM, qui allume puis éteint une flèche.
const TEMPO_ON: f64 = 0.25;
const TEMPO_OFF: f64 = 0.12;
/// Décalage, en fraction de temps, qui allume puis éteint une flèche : 20 puis 10 ms à 120 BPM.
const BEAT_ON: f64 = 0.04;
const BEAT_OFF: f64 = 0.02;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckGuide {
    /// 1 = trop rapide, ralentir ; -1 = trop lent, accélérer ; 0 = bon tempo.
    pub tempo: i8,
    /// 1 = en retard, pousser vers l'avant ; -1 = en avance, retenir ; 0 = calé.
    pub beat: i8,
    /// Écart de tempo avec le deck maître, en BPM. Un tempo double ou moitié compte comme identique.
    pub bpm_diff: Option<f64>,
    /// Décalage avec le temps le plus proche du maître, de -0,5 à 0,5. Positif : ce deck est en retard.
    pub offset: Option<f64>,
    /// Fin du morceau : 0 = loin, 1 = moins de 30 s, 2 = moins de 15 s.
    pub ending: u8,
}

#[derive(Clone, Debug, Default)]
pub struct BeatmatchGuideEngine {
    decks: [DeckGuide; NUM_DECKS],
}

/// Flèche avec deux seuils : elle ne tremble pas quand l'écart hésite autour de la limite.
fn arrow(v: Option<f64>, was: i8, on: f64, off: f64) -> i8 {
    match v {
        Some(v) if v > on || (was > 0 && v > off) => 1,
        Some(v) if v < -on || (was < 0 && v < -off) => -1,
        _ => 0,
    }
}

/// Écart entre deux tempos, au double ou à la moitié près.
fn bpm_diff(bpm: f64, master: f64) -> Option<f64> {
    if !(bpm > 0.0 && master > 0.0) {
        return None;
    }
    [1.0, 0.5, 2.0].map(|k| bpm * k - master).into_iter().min_by(|a, b| a.abs().total_cmp(&b.abs()))
}

fn ending(d: &DeckState) -> u8 {
    // Une boucle tourne : la fin n'approche pas.
    if !d.playing || d.duration <= 0.0 || d.loop_active || d.reverse {
        return 0;
    }
    let left = (d.duration - d.position) / d.tempo.max(0.1);
    u8::from(left < 30.0) + u8::from(left < 15.0)
}

impl BeatmatchGuideEngine {
    pub fn update(&mut self, st: &EngineState) -> &[DeckGuide; NUM_DECKS] {
        let master = st.decks.iter().find(|d| d.leader && d.load_id > 0);
        for (g, d) in self.decks.iter_mut().zip(&st.decks) {
            let other = master.filter(|_| d.load_id > 0 && !d.leader);
            let diff = other.and_then(|m| bpm_diff(d.bpm, m.bpm));
            let offset = other.filter(|m| m.playing && d.playing && !d.scratching).and(d.phase).map(|p| p - p.round());
            *g = DeckGuide {
                tempo: arrow(diff, g.tempo, TEMPO_ON, TEMPO_OFF),
                beat: arrow(offset, g.beat, BEAT_ON, BEAT_OFF),
                bpm_diff: diff,
                offset,
                ending: ending(d),
            };
        }
        &self.decks
    }

    pub fn decks(&self) -> &[DeckGuide; NUM_DECKS] {
        &self.decks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(bpm: [f64; 4]) -> EngineState {
        let mut st = opendeck_engine::shared::Shared::new(48_000).snapshot();
        for (i, d) in st.decks.iter_mut().enumerate() {
            (d.load_id, d.playing, d.bpm, d.tempo, d.duration) = (1 + i as u64, true, bpm[i], 1.0, 300.0);
            d.phase = Some(0.0);
        }
        st.decks[0].leader = true;
        st.decks[0].phase = None;
        st
    }

    #[test]
    fn every_deck_is_guided_towards_the_master() {
        let mut g = BeatmatchGuideEngine::default();
        let mut st = state([128.0, 128.5, 127.2, 64.05]);
        let t = |g: &mut BeatmatchGuideEngine, st: &EngineState| g.update(st).map(|d| d.tempo);
        // Le quatrième joue à moitié vitesse : 64,05 vaut 128,1.
        assert_eq!(t(&mut g, &st), [0, 1, -1, 0]);
        // Entre les deux seuils, la flèche allumée le reste, une flèche éteinte ne s'allume pas.
        st.decks[1].bpm = 128.2;
        st.decks[3].bpm = 64.1;
        assert_eq!(t(&mut g, &st), [0, 1, -1, 0]);
        st.decks[1].bpm = 128.1;
        st.decks[2].bpm = 127.9;
        assert_eq!(t(&mut g, &st), [0, 0, 0, 0]);
        // Un autre deck prend la tête : tout se mesure à lui.
        st.decks[0].leader = false;
        st.decks[2].leader = true;
        st.decks[2].bpm = 126.0;
        assert_eq!(t(&mut g, &st), [1, 1, 0, 1]);
        // Aucun maître, ou aucun tempo connu : aucune flèche.
        st.decks[2].leader = false;
        assert_eq!(t(&mut g, &st), [0; 4]);
        st.decks[2].leader = true;
        st.decks[1].bpm = 0.0;
        assert_eq!(t(&mut g, &st)[1], 0);
    }

    #[test]
    fn beat_arrows_follow_the_nearest_beat() {
        let mut g = BeatmatchGuideEngine::default();
        let mut st = state([128.0; 4]);
        let mut at = |p: f64| {
            st.decks[1].phase = Some(p);
            let d = g.update(&st)[1];
            (d.beat, d.offset.unwrap())
        };
        // Un temps entier de décalage reste calé au temps près.
        for whole in [-2.0, -1.0, 0.0, 1.0] {
            assert_eq!(at(whole + 0.01).0, 0, "{whole}");
            assert_eq!(at(whole + 0.05).0, 1, "{whole}");
            assert_eq!(at(whole + 0.03).0, 1, "{whole} : encore au-dessus du seuil bas");
            assert_eq!(at(whole + 0.015).0, 0, "{whole}");
            assert_eq!(at(whole - 0.05).0, -1, "{whole}");
            assert_eq!(at(whole).0, 0, "{whole}");
        }
        assert!(at(1.45).1 > 0.4 && at(1.55).1 < -0.4);
        st.decks[1].playing = false;
        assert_eq!(g.update(&st)[1], DeckGuide { bpm_diff: Some(0.0), ..DeckGuide::default() });
    }

    #[test]
    fn the_end_is_announced_in_real_seconds() {
        let mut st = state([128.0; 4]);
        let mut at = |left: f64, tempo: f64| {
            (st.decks[1].position, st.decks[1].tempo) = (300.0 - left, tempo);
            BeatmatchGuideEngine::default().update(&st)[1].ending
        };
        assert_eq!([at(31.0, 1.0), at(29.0, 1.0), at(14.0, 1.0), at(0.0, 1.0)], [0, 1, 2, 2]);
        // À 8 % plus vite, 32 secondes de musique en durent moins de 30.
        assert_eq!(at(32.0, 1.08), 1);
        st.decks[1].position = 299.0;
        st.decks[1].loop_active = true;
        assert_eq!(BeatmatchGuideEngine::default().update(&st)[1].ending, 0);
    }
}
