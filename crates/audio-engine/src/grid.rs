//! Grille rythmique flexible : ancres multiples, tempo constant ou variable.

use serde::{Deserialize, Serialize};

/// Ancre : le temps numéro `beat` tombe à `pos` secondes ; le tempo vaut `bpm` jusqu'à l'ancre suivante.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub pos: f64,
    pub beat: f64,
    pub bpm: f64,
}

/// Grille rythmique. Le temps 0 est un premier temps de mesure (« 1.1 »), mesures à 4 temps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BeatGrid {
    anchors: Vec<Anchor>,
}

pub const MIN_BPM: f64 = 20.0;
pub const MAX_BPM: f64 = 400.0;

impl BeatGrid {
    pub fn constant(first_downbeat: f64, bpm: f64) -> Self {
        Self::new(vec![Anchor { pos: first_downbeat, beat: 0.0, bpm }])
            .unwrap_or_else(|| Self { anchors: vec![Anchor { pos: 0.0, beat: 0.0, bpm: 120.0 }] })
    }

    /// Construit une grille à partir d'ancres. Le tempo entre deux ancres est recalculé pour
    /// que la grille soit continue. Renvoie `None` si les ancres sont incohérentes.
    pub fn new(mut anchors: Vec<Anchor>) -> Option<Self> {
        anchors.retain(|a| a.pos.is_finite() && a.beat.is_finite() && a.bpm.is_finite());
        anchors.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        if anchors.is_empty() || anchors.len() > 100_000 {
            return None;
        }
        for i in 0..anchors.len() - 1 {
            let (a, b) = (anchors[i], anchors[i + 1]);
            if b.pos <= a.pos || b.beat <= a.beat {
                return None;
            }
            anchors[i].bpm = (b.beat - a.beat) * 60.0 / (b.pos - a.pos);
        }
        anchors.iter().all(|a| (MIN_BPM..=MAX_BPM).contains(&a.bpm)).then_some(Self { anchors })
    }

    pub fn anchors(&self) -> &[Anchor] {
        &self.anchors
    }

    pub fn is_flexible(&self) -> bool {
        self.anchors.len() > 1
    }

    /// Tempo de référence : celui qui couvre la plus longue durée.
    pub fn base_bpm(&self) -> f64 {
        let mut best = (0.0, self.anchors[self.anchors.len() - 1].bpm);
        for w in self.anchors.windows(2) {
            let d = w[1].pos - w[0].pos;
            if d > best.0 {
                best = (d, w[0].bpm);
            }
        }
        best.1
    }

    #[inline]
    fn segment_at_pos(&self, pos: f64) -> &Anchor {
        let i = self.anchors.partition_point(|a| a.pos <= pos);
        &self.anchors[i.saturating_sub(1)]
    }

    #[inline]
    pub fn beat_at(&self, pos: f64) -> f64 {
        let a = self.segment_at_pos(pos);
        a.beat + (pos - a.pos) * a.bpm / 60.0
    }

    #[inline]
    pub fn pos_at(&self, beat: f64) -> f64 {
        let i = self.anchors.partition_point(|a| a.beat <= beat);
        let a = &self.anchors[i.saturating_sub(1)];
        a.pos + (beat - a.beat) * 60.0 / a.bpm
    }

    #[inline]
    pub fn bpm_at(&self, pos: f64) -> f64 {
        self.segment_at_pos(pos).bpm
    }

    /// Position de la division de `step` temps la plus proche.
    #[inline]
    pub fn snap(&self, pos: f64, step: f64) -> f64 {
        if step <= 0.0 {
            return pos;
        }
        self.pos_at((self.beat_at(pos) / step).round() * step)
    }

    /// Décale toute la grille de `dt` secondes.
    pub fn shifted(&self, dt: f64) -> Self {
        Self { anchors: self.anchors.iter().map(|a| Anchor { pos: a.pos + dt, ..*a }).collect() }
    }

    /// Multiplie le tempo (×2, ÷2...) en gardant le premier temps en place.
    pub fn scaled(&self, factor: f64) -> Option<Self> {
        Self::new(
            self.anchors.iter().map(|a| Anchor { pos: a.pos, beat: a.beat * factor, bpm: a.bpm * factor }).collect(),
        )
    }

    /// Fait de la position donnée un premier temps de mesure (décalage entier de la numérotation).
    pub fn with_downbeat_at(&self, pos: f64) -> Self {
        let k = self.beat_at(pos).round();
        Self { anchors: self.anchors.iter().map(|a| Anchor { beat: a.beat - k, ..*a }).collect() }
    }

    /// Ajoute ou déplace une ancre : le temps entier le plus proche est épinglé sur `pos`.
    pub fn with_anchor(&self, pos: f64) -> Option<Self> {
        let beat = self.beat_at(pos).round();
        let bpm = self.bpm_at(pos);
        let mut v: Vec<Anchor> = self.anchors.iter().copied().filter(|a| (a.beat - beat).abs() > 0.5).collect();
        v.push(Anchor { pos, beat, bpm });
        Self::new(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beat_and_position_are_inverse() {
        let g = BeatGrid::new(vec![
            Anchor { pos: 0.5, beat: 0.0, bpm: 0.0 },
            Anchor { pos: 10.5, beat: 20.0, bpm: 0.0 },
            Anchor { pos: 18.5, beat: 40.0, bpm: 150.0 },
        ])
        .unwrap();
        assert!((g.bpm_at(3.0) - 120.0).abs() < 1e-9);
        assert!((g.bpm_at(12.0) - 150.0).abs() < 1e-9);
        for b in [-8.0, 0.0, 3.25, 20.0, 27.5, 90.0] {
            assert!((g.beat_at(g.pos_at(b)) - b).abs() < 1e-9);
        }
    }

    #[test]
    fn rejects_nonsense() {
        assert!(BeatGrid::new(vec![]).is_none());
        assert!(BeatGrid::new(vec![Anchor { pos: 0.0, beat: 0.0, bpm: f64::NAN }]).is_none());
        assert!(
            BeatGrid::new(vec![Anchor { pos: 0.0, beat: 4.0, bpm: 120.0 }, Anchor { pos: 1.0, beat: 2.0, bpm: 120.0 }])
                .is_none()
        );
        assert!(BeatGrid::new(vec![Anchor { pos: 0.0, beat: 0.0, bpm: 5_000.0 }]).is_none());
    }

    #[test]
    fn editing_keeps_the_grid_consistent() {
        let g = BeatGrid::constant(1.0, 120.0);
        assert_eq!(g.scaled(2.0).unwrap().bpm_at(5.0), 240.0);
        assert!((g.with_downbeat_at(1.5).beat_at(1.5)).abs() < 1e-9);
        let g2 = g.with_anchor(11.1).unwrap();
        assert!((g2.beat_at(11.1) - 20.0).abs() < 1e-9);
        assert!((g.snap(1.7, 1.0) - 1.5).abs() < 1e-9);
    }
}
