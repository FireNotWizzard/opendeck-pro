//! Suggestions du prochain titre et radar de compatibilité.

use std::collections::HashSet;

use opendeck_analyzer::Key;
use opendeck_library::model::{Query, SortKey, Track};
use opendeck_library::smart::{Field, Join, Op, Operand, Rule};
use serde::Serialize;

use crate::config::Weights;
use crate::{App, Result, text};

/// Scores 0..1 par critère, dans l'ordre d'affichage du radar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Parts {
    pub key: f32,
    pub bpm: f32,
    pub energy: f32,
    pub genre: f32,
    pub mood: f32,
    pub vocal: f32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub track: Track,
    pub score: f32,
    pub parts: Parts,
    /// Variation de tempo nécessaire, en pour cent.
    pub tempo_shift: f64,
    /// Nombre de fois où vous avez déjà joué ce titre juste après.
    pub followed: u32,
}

/// Écart de tempo à compenser pour caler `b` sur `a`, double et moitié admis.
pub fn tempo_shift(a: f64, b: f64) -> f64 {
    [b, b * 2.0, b * 0.5].into_iter().map(|b| a / b - 1.0).min_by(|x, y| x.abs().total_cmp(&y.abs())).unwrap_or(0.0)
}

fn near(a: Option<u8>, b: Option<u8>, scale: f32) -> f32 {
    match (a, b) {
        (Some(a), Some(b)) => (1.0 - (a as f32 - b as f32).abs() / scale).max(0.0),
        _ => 0.5,
    }
}

pub fn compare(a: &Track, b: &Track) -> (Parts, f64) {
    let shift = match (a.bpm, b.bpm) {
        (Some(x), Some(y)) if x > 0.0 && y > 0.0 => tempo_shift(x, y),
        _ => 1.0,
    };
    let genre = match (a.genre.trim().to_lowercase(), b.genre.trim().to_lowercase()) {
        (x, y) if x.is_empty() || y.is_empty() => 0.4,
        (x, y) if x == y => 1.0,
        // « Tech House » et « Deep House » partagent un mot.
        (x, y) if x.split_whitespace().any(|w| w.len() > 2 && y.split_whitespace().any(|v| v == w)) => 0.7,
        _ => 0.0,
    };
    // Deux voix qui se superposent gênent ; une seule ou aucune, non.
    let vocal = match (a.vocal, b.vocal) {
        (Some(x), Some(y)) => 1.0 - (x as f32 / 100.0) * (y as f32 / 100.0),
        _ => 0.5,
    };
    let key = match (a.key, b.key) {
        (Some(x), Some(y)) => Key(x).compatibility(Key(y)),
        _ => 0.4,
    };
    let parts = Parts {
        key,
        bpm: (-(shift / 0.045).powi(2)).exp() as f32,
        energy: near(a.energy, b.energy, 6.0),
        genre,
        mood: near(a.mood, b.mood, 60.0),
        vocal,
    };
    (parts, shift * 100.0)
}

pub fn score(p: &Parts, w: &Weights) -> f32 {
    let pairs = [
        (p.key, w.key),
        (p.bpm, w.bpm),
        (p.energy, w.energy),
        (p.genre, w.genre),
        (p.mood, w.mood),
        (p.vocal, w.vocal),
    ];
    let total: f32 = pairs.iter().map(|x| x.1).sum();
    if total <= 0.0 { 0.0 } else { pairs.iter().map(|(v, w)| v * w).sum::<f32>() / total }
}

impl App {
    /// Meilleurs enchaînements pour un morceau, sans ceux de `exclude`.
    pub fn suggest(&self, id: i64, limit: usize, exclude: &[i64], crate_id: Option<i64>) -> Result<Vec<Suggestion>> {
        let a = self.lib.track(id).map_err(text)?;
        let w = self.settings.read().automix.weights;
        let cond = |field, op, lo: f64, hi: Option<f64>| Rule::Cond {
            field,
            op,
            value: Some(Operand::Num(lo)),
            value2: hi.map(Operand::Num),
        };
        let mut rules = vec![
            Rule::Cond { field: Field::Analyzed, op: Op::Is, value: Some(Operand::Bool(true)), value2: None },
            Rule::Cond { field: Field::Missing, op: Op::Is, value: Some(Operand::Bool(false)), value2: None },
        ];
        if let Some(b) = a.bpm.filter(|b| *b > 0.0 && w.bpm > 0.0) {
            // Un écart de tempo de plus de 12 % ne se mixe pas : on n'examine même pas ces morceaux.
            let r = [b, b * 2.0, b * 0.5].map(|b| cond(Field::Bpm, Op::Between, b * 0.88, Some(b * 1.12)));
            rules.push(Rule::Group { join: Join::Or, rules: r.to_vec() });
        }
        let q = Query {
            crate_id,
            rule: Some(Rule::Group { join: Join::And, rules }),
            sort: SortKey::LastPlayed,
            limit: 5_000,
            ..Default::default()
        };
        let mut skip: HashSet<i64> = exclude.iter().copied().collect();
        skip.insert(id);
        let mut out: Vec<Suggestion> = self
            .lib
            .search(&q)
            .map_err(text)?
            .tracks
            .into_iter()
            .filter(|t| !skip.contains(&t.id))
            .map(|t| {
                let (parts, tempo_shift) = compare(&a, &t);
                Suggestion { score: score(&parts, &w), parts, tempo_shift, followed: 0, track: t }
            })
            .collect();
        // Un enchaînement déjà choisi en soirée passe devant ses équivalents, sans effacer les critères.
        let known = self.lib.followers(id).map_err(text)?;
        for s in &mut out {
            s.followed = known.get(&s.track.id).copied().unwrap_or(0);
            s.score = (s.score + 0.04 * s.followed.min(3) as f32).min(1.0);
        }
        out.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.track.id.cmp(&y.track.id)));
        out.truncate(limit.clamp(1, 200));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_considers_half_and_double() {
        assert!(tempo_shift(174.0, 87.0).abs() < 1e-9);
        assert!((tempo_shift(126.0, 120.0) - 0.05).abs() < 1e-9);
        assert!(tempo_shift(70.0, 140.0).abs() < 1e-9);
    }

    #[test]
    fn weights_change_the_ranking() {
        let p = Parts { key: 1.0, ..Default::default() };
        let q = Parts { bpm: 1.0, ..Default::default() };
        let w = Weights { key: 1.0, bpm: 0.2, energy: 0.0, genre: 0.0, mood: 0.0, vocal: 0.0 };
        assert!(score(&p, &w) > score(&q, &w));
        assert_eq!(score(&p, &Weights { key: 0.0, bpm: 0.0, energy: 0.0, genre: 0.0, mood: 0.0, vocal: 0.0 }), 0.0);
    }
}
