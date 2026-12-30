//! Présence de la voix sur les decks : estimée dès le chargement, exacte dès que le stem de voix existe.

use std::sync::Arc;

use opendeck_analyzer::vocals::{Spans, estimate, from_stem};
use opendeck_engine::stemset::VOCALS;

use crate::App;

/// Ce qui a servi à trouver la voix d'un deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    load_id: u64,
    stem: bool,
}

impl App {
    /// Lance, une seule fois par morceau et par source, la recherche des passages chantés.
    pub(crate) fn poll_vocals(self: &Arc<Self>) {
        let mut g = self.decks.lock();
        for (d, slot) in g.iter_mut().enumerate() {
            let Some(audio) = slot.audio.clone().filter(|a| a.is_complete()) else { continue };
            // Le mode sans réseau de neurones ne sépare pas assez la voix pour servir de preuve.
            let whole = slot.stems.state == "ready" && slot.stems.ai && slot.stems.parts >> VOCALS & 1 == 1;
            let stem = slot.stem_set.as_ref().filter(|_| whole).map(|s| s.stems[VOCALS].clone());
            let from = Source { load_id: slot.load_id, stem: stem.is_some() };
            let bpm = slot.track.as_ref().and_then(|t| t.bpm);
            // L'estimation compare au tempo : elle attend l'analyse du morceau.
            let waiting = stem.is_none() && bpm.is_none() && slot.analysis.is_none();
            if waiting || slot.vocals_from == Some(from) {
                continue;
            }
            slot.vocals_from = Some(from);
            let bpm = bpm.unwrap_or(120.0);
            let app = Arc::downgrade(self);
            let work = move || {
                let spans: Spans = match &stem {
                    Some(t) => from_stem(t.len(), t.sample_rate(), |i| t.frame(i as isize)),
                    None => estimate(audio.len(), audio.sample_rate(), bpm, |i| {
                        let f = audio.frame(i as isize);
                        (f[0] + f[1]) * 0.5
                    }),
                };
                let Some(app) = app.upgrade() else { return };
                let mut g = app.decks.lock();
                if g[d].vocals_from == Some(from) {
                    g[d].vocals = spans;
                    drop(g);
                    app.touch();
                }
            };
            if let Err(e) = std::thread::Builder::new().name("odp-voix".into()).spawn(work) {
                tracing::warn!(error = %e, "recherche de la voix impossible");
            }
        }
    }
}
