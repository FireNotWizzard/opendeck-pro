//! Télécommande : une page servie par le portail, pour piloter le mix depuis un téléphone.
//!
//! Même protection que l'envoi de morceaux (réseau local, jeton aléatoire, durée limitée), et une liste
//! fermée d'actions : le téléphone ne peut ni lire de fichier, ni changer de réglage, ni rien effacer.

use std::sync::Arc;

use opendeck_engine::NUM_DECKS;
use opendeck_engine::commands::{DeckCmd, EngineCmd, MixerCmd, SamplerCmd, SyncMode};
use opendeck_library::Query;
use opendeck_library::validate::clean_text;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::decks::check_deck;
use crate::{App, Result, text};

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Remote {
    Play {
        deck: u8,
    },
    /// Retour au point CUE, à l'arrêt.
    Stop {
        deck: u8,
    },
    Sync {
        deck: u8,
    },
    Volume {
        deck: u8,
        value: f32,
    },
    /// Coupe ou rétablit les basses, les médiums ou les aigus.
    Kill {
        deck: u8,
        band: u8,
        on: bool,
    },
    Filter {
        deck: u8,
        value: f32,
    },
    Hotcue {
        deck: u8,
        index: u8,
    },
    Loop {
        deck: u8,
        beats: f64,
    },
    Listen {
        deck: u8,
        on: bool,
    },
    Load {
        deck: u8,
        id: i64,
    },
    Crossfader {
        value: f32,
    },
    Master {
        db: f32,
    },
    Automix {
        on: bool,
    },
    Next,
    Queue {
        id: i64,
    },
    Sample {
        slot: u8,
    },
}

impl App {
    /// État réduit au nécessaire : le téléphone l'interroge plusieurs fois par seconde.
    pub(crate) fn remote_state(&self) -> Value {
        let st = self.engine.state();
        let decks: Vec<Value> = {
            let g = self.decks.lock();
            (0..NUM_DECKS)
                .map(|i| {
                    let (d, s) = (&st.decks[i], &g[i]);
                    let t = s.track.as_ref();
                    let cues: Vec<Value> = d
                        .hotcues
                        .iter()
                        .take(8)
                        .enumerate()
                        .map(|(n, c)| {
                            let k = s.cues.iter().find(|k| k.kind == opendeck_library::CueKind::Hot && k.idx as usize == n);
                            json!(c.as_ref().map(|_| k.map(|k| k.color.clone()).unwrap_or_default()))
                        })
                        .collect();
                    json!({
                        "title": t.map(|t| &t.title), "artist": t.map(|t| &t.artist), "key": t.and_then(|t| t.camelot.clone()),
                        "bpm": d.bpm, "playing": d.playing, "pos": d.position,
                        "dur": d.duration, "volume": d.fader, "level": d.peak[0].max(d.peak[1]), "listen": d.pfl,
                        "sync": d.sync, "leader": d.leader, "loop": d.loop_active, "kill": d.eq_kill, "filter": d.color, "cues": cues,
                    })
                })
                .collect()
        };
        let (on, next) = {
            let a = self.automix.lock();
            (a.on, a.queue.iter().take(20).map(|q| json!(q)).collect::<Vec<_>>())
        };
        json!({ "decks": decks, "crossfader": st.crossfader, "master": st.master_db, "level": st.master_peak[0].max(st.master_peak[1]),
            "bpm": st.clock_bpm, "beat": st.clock_beat, "automix": on, "queue": next })
    }

    pub(crate) fn remote_search(&self, q: &str) -> Result<Value> {
        let q = Query { text: clean_text(q, 120), limit: 40, ..Default::default() };
        let p = self.lib.search(&q).map_err(text)?;
        Ok(json!(
            p.tracks
                .iter()
                .filter(|t| !t.missing)
                .map(|t| json!({ "id": t.id, "title": t.title, "artist": t.artist, "bpm": t.bpm, "key": t.camelot, "duration": t.duration }))
                .collect::<Vec<_>>()
        ))
    }

    pub(crate) fn remote_command(self: &Arc<Self>, c: Remote) -> Result<()> {
        let unit = |v: f32| if v.is_finite() { Ok(v.clamp(0.0, 1.0)) } else { Err("valeur invalide".to_string()) };
        let deck = |d: u8, c: DeckCmd| self.engine_cmd(EngineCmd::deck(check_deck(d)?, c));
        match c {
            Remote::Play { deck: d } => deck(d, DeckCmd::TogglePlay),
            Remote::Stop { deck: d } => deck(d, DeckCmd::CueDown).and_then(|()| deck(d, DeckCmd::CueUp)),
            Remote::Sync { deck: d } => {
                let on = self.engine.state().decks[check_deck(d)?].sync != 0;
                deck(d, DeckCmd::SetSync { mode: if on { SyncMode::Off } else { SyncMode::Smart } })
            }
            Remote::Volume { deck: d, value } => deck(d, DeckCmd::Fader { value: unit(value)? }),
            Remote::Kill { deck: d, band, on } if band < 3 => deck(d, DeckCmd::EqKill { band, on }),
            Remote::Kill { .. } => Err("bande inconnue".into()),
            Remote::Filter { deck: d, value } => deck(d, DeckCmd::Color { value: unit(value)? * 2.0 - 1.0 }),
            Remote::Hotcue { deck: d, index } if index < 8 => {
                // Le téléphone ne pose pas de repère : un appui sur une case vide ne fait rien.
                if self.engine.state().decks[check_deck(d)?].hotcues.get(index as usize).is_some_and(Option::is_some) {
                    deck(d, DeckCmd::HotcuePress { index }).and_then(|()| deck(d, DeckCmd::HotcueRelease { index }))
                } else {
                    Ok(())
                }
            }
            Remote::Hotcue { .. } => Err("repère inconnu".into()),
            Remote::Loop { deck: d, beats } => {
                if self.engine.state().decks[check_deck(d)?].loop_active {
                    deck(d, DeckCmd::LoopExit)
                } else if (0.0625..=64.0).contains(&beats) {
                    deck(d, DeckCmd::AutoLoop { beats })
                } else {
                    Err("longueur de boucle invalide".into())
                }
            }
            Remote::Listen { deck: d, on } => deck(d, DeckCmd::Cue { on }),
            Remote::Load { deck: d, id } => self.load_track(check_deck(d)?, id, false),
            Remote::Crossfader { value } => {
                self.engine_cmd(MixerCmd::Crossfader { value: unit(value)? * 2.0 - 1.0 }.into())
            }
            // Pas au-dessus de 0 dB depuis un téléphone : un geste maladroit ne doit pas saturer la salle.
            Remote::Master { db } if db.is_finite() => {
                self.engine_cmd(MixerCmd::MasterGain { db: db.clamp(-60.0, 0.0) }.into())
            }
            Remote::Master { .. } => Err("valeur invalide".into()),
            Remote::Automix { on } => self.automix_set(on),
            Remote::Next => {
                self.automix_skip();
                Ok(())
            }
            Remote::Queue { id } => self.automix_add(&[id], None),
            Remote::Sample { slot } if slot < 16 => self.engine_cmd(SamplerCmd::Press { slot }.into()),
            Remote::Sample { .. } => Err("sample inconnu".into()),
        }
    }
}
