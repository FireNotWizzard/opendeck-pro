//! Un singe devant la console : toutes les commandes du moteur, au hasard, valeurs extrêmes comprises.
//!
//! Les commandes et leurs champs sont découverts en interrogeant serde : une commande ajoutée demain est
//! essayée sans toucher à ce fichier. Durée réglable : `OPENDECK_FUZZ_SECS=300`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use opendeck_engine::EngineHandle;
use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::commands::{DeckCmd, EngineCmd};
use opendeck_engine::deck::LoadedTrack;
use opendeck_engine::fx::PRESETS;
use opendeck_engine::grid::BeatGrid;
use opendeck_engine::synth::groove;
use serde_json::{Map, Value, json};

const SR: u32 = 48_000;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[derive(Clone, Debug)]
enum Field {
    Float,
    Unsigned,
    Signed,
    Bool,
    Word(Vec<String>),
    /// Énumérations `{ kind, index }` : bus, entrées et sorties.
    Kind(Vec<(String, bool)>),
    Setup,
    Null(Box<Field>),
}

impl Field {
    fn sample(&self, r: &mut Rng) -> Value {
        const EDGE: [f64; 12] = [0.0, -0.0, 1.0, -1.0, 1e-12, 1e12, -1e12, 3e38, 0.03125, 64.0, 128.0, 30.0];
        match self {
            // Le plus souvent plausible, parfois absurde.
            Self::Float => match r.below(6) {
                0 => json!(EDGE[r.below(EDGE.len())]),
                1 => json!((r.unit() - 0.5) * 200.0),
                2 => json!([0.25, 0.5, 1.0, 2.0, 4.0, 8.0][r.below(6)]),
                _ => json!(r.unit() * 2.0 - 0.5),
            },
            Self::Unsigned => json!(if r.below(5) == 0 { r.below(256) } else { r.below(9) }),
            Self::Signed => json!(r.below(40) as i64 - 20),
            Self::Bool => json!(r.below(2) == 0),
            Self::Word(w) => json!(w[r.below(w.len())]),
            Self::Kind(k) => {
                let (kind, index) = &k[r.below(k.len())];
                if *index { json!({ "kind": kind, "index": r.below(7) }) } else { json!({ "kind": kind }) }
            }
            Self::Setup => {
                let mut v = serde_json::to_value(PRESETS[r.below(PRESETS.len())].setup).unwrap();
                v["params"] = json!([Self::Float.sample(r), Self::Float.sample(r), Self::Float.sample(r)]);
                v
            }
            Self::Null(f) => {
                if r.below(4) == 0 {
                    Value::Null
                } else {
                    f.sample(r)
                }
            }
        }
    }
}

fn parse(target: &str, cmd: &Map<String, Value>) -> Result<EngineCmd, String> {
    let mut v = json!({ "target": target, "cmd": cmd });
    if target == "deck" {
        v["deck"] = json!(0);
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// Noms entre apostrophes inversées dans un message de serde.
fn quoted(e: &str) -> Vec<String> {
    e.split('`').skip(1).step_by(2).map(str::to_owned).collect()
}

fn fields(target: &str, tag: &str) -> BTreeMap<String, Field> {
    let mut known = BTreeMap::new();
    let mut cmd = Map::from_iter([("t".to_string(), json!(tag))]);
    loop {
        let name = match parse(target, &cmd) {
            Ok(_) => return known,
            Err(e) if e.contains("missing field") => quoted(&e)[0].clone(),
            Err(e) => panic!("{target}.{tag} : {e}"),
        };
        // Accepté si serde ne se plaint plus de ce champ, mais au plus d'un autre qui manque encore.
        let mut accepts = |v: Value| {
            cmd.insert(name.clone(), v);
            match parse(target, &cmd) {
                Ok(_) => true,
                Err(e) => e.contains("missing field") && quoted(&e)[0] != name,
            }
        };
        let kind = if accepts(serde_json::to_value(PRESETS[0].setup).unwrap()) {
            Field::Setup
        } else if accepts(json!(true)) {
            Field::Bool
        } else if accepts(json!(0.5)) {
            Field::Float
        } else if accepts(json!(-1)) {
            Field::Signed
        } else if accepts(json!(0)) {
            Field::Unsigned
        } else {
            cmd.insert(name.clone(), json!({ "kind": "?" }));
            let e = parse(target, &cmd).unwrap_err();
            if e.contains("unknown variant `?`") {
                let mut kinds = Vec::new();
                for k in quoted(&e).split_off(1) {
                    cmd.insert(name.clone(), json!({ "kind": k }));
                    let index = parse(target, &cmd).is_err_and(|e| e.contains("`index`"));
                    kinds.push((k, index));
                }
                let (kind, index) = &kinds[0];
                cmd.insert(
                    name.clone(),
                    if *index { json!({ "kind": kind, "index": 0 }) } else { json!({ "kind": kind }) },
                );
                known.insert(name, Field::Kind(kinds));
                continue;
            }
            cmd.insert(name.clone(), json!("?"));
            let e = parse(target, &cmd).unwrap_err();
            assert!(e.contains("unknown variant"), "{target}.{tag}.{name} : type inconnu de ce test ({e})");
            let words = quoted(&e).split_off(1);
            cmd.insert(name.clone(), json!(words[0]));
            Field::Word(words)
        };
        known.insert(name, kind);
    }
}

fn commands() -> Vec<(&'static str, String, BTreeMap<String, Field>)> {
    let mut all = Vec::new();
    for target in ["deck", "mixer", "fx", "sampler", "pattern", "jam"] {
        let e = parse(target, &Map::from_iter([("t".into(), json!("?"))])).unwrap_err();
        for tag in quoted(&e).split_off(1) {
            let mut f = fields(target, &tag);
            // Champs facultatifs : invisibles dans les erreurs, essayés s'ils sont acceptés.
            if tag == "loopIn" {
                f.insert("sec".into(), Field::Null(Box::new(Field::Float)));
            }
            all.push((target, tag, f));
        }
    }
    all
}

fn track(bpm: f64, secs: f64) -> LoadedTrack {
    LoadedTrack {
        load_id: 0,
        audio: Arc::new(TrackBuffer::from_frames(SR, &groove(bpm, secs, SR, 0.1, Some(&[220.0, 330.0])))),
        grid: Some(Arc::new(BeatGrid::constant(0.1, bpm))),
        stems: None,
        gain_db: 0.0,
        cue_sec: 0.0,
        hotcues: [None; opendeck_engine::NUM_HOTCUES],
    }
}

#[test]
fn no_sequence_of_commands_breaks_the_engine() {
    let all = commands();
    assert!(all.len() > 90, "{} commandes découvertes", all.len());
    let secs = std::env::var("OPENDECK_FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(4.0);
    let seed = std::env::var("OPENDECK_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0xD1CE_5EED);
    let mut r = Rng(seed);
    let (mut e, h) = EngineHandle::new(SR);
    for (d, bpm) in [120.0, 128.0, 87.0, 174.0].into_iter().enumerate() {
        h.load(d, track(bpm, 12.0));
    }
    let mut out = vec![0.0f32; 512 * 8];
    let mut log: Vec<String> = Vec::new();
    let (end, mut blocks, mut sent) = (Instant::now() + Duration::from_secs_f64(secs), 0u64, 0u64);
    while Instant::now() < end {
        for _ in 0..r.below(5) {
            let (target, tag, f) = &all[r.below(all.len())];
            let mut cmd = Map::from_iter([("t".to_string(), json!(tag))]);
            cmd.extend(f.iter().map(|(k, v)| (k.clone(), v.sample(&mut r))));
            let mut v = json!({ "target": target, "cmd": cmd });
            if *target == "deck" {
                v["deck"] = json!(if r.below(20) == 0 { r.below(256) } else { r.below(4) });
            }
            let text = v.to_string();
            let Ok(c) = serde_json::from_value::<EngineCmd>(v) else { continue };
            log.push(text);
            if log.len() > 60 {
                log.remove(0);
            }
            sent += u64::from(h.send(c));
        }
        // Relances régulières : sans elles, tout finirait par s'arrêter et plus rien ne serait éprouvé.
        if blocks.is_multiple_of(400) {
            let d = r.below(4);
            h.load(d, track(80.0 + r.unit() * 100.0, 4.0 + r.unit() * 10.0));
            h.deck(d, DeckCmd::Play);
        }
        let frames = [32, 64, 128, 256, 512, 333][r.below(6)];
        let ch = [2, 4, 8][r.below(3)];
        let o = &mut out[..frames * ch];
        e.process(o, ch);
        blocks += 1;
        let bad = o.iter().find(|x| !(x.is_finite() && x.abs() <= 1.0));
        assert!(bad.is_none(), "graine {seed}, bloc {blocks}, sortie {bad:?} après {log:#?}");
        let s = h.state();
        for (i, d) in s.decks.iter().enumerate() {
            let fine = d.position.is_finite() && d.rate.is_finite() && d.tempo.is_finite() && d.bpm.is_finite();
            assert!(fine, "graine {seed}, deck {i} : {d:?} après {log:#?}");
        }
    }
    eprintln!("{} commandes différentes, {sent} envoyées, {blocks} blocs", all.len());
}
