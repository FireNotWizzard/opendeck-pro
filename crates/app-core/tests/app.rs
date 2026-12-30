//! L'application complète, pilotée comme le fait l'interface, avec le vrai moteur.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use common::*;
use opendeck_core::api::BlobRequest;
use opendeck_core::diag::self_test;
use opendeck_engine::decode::decode_all;
use opendeck_engine::dvs::TimecodeDecoder;
use opendeck_engine::encode::{AudioFormat, encode_file};
use opendeck_engine::synth::{groove, write_wav};
use serde_json::{Value, json};

#[test]
fn library_decks_and_persistence() {
    let r = Rig::new();
    let m = r.path("m");
    let ids = r.import(&[track(&m, "Alpha - Un.wav", 124.0, 24.0), track(&m, "Beta - Deux.wav", 128.0, 24.0)]);
    let q = r.call(json!({ "op": "search", "query": { "text": "alpha", "limit": 10 } }));
    assert_eq!(q["total"], 1, "{q}");
    let bpm = q["tracks"][0]["bpm"].as_f64().unwrap();
    assert!((bpm - 124.0).abs() < 0.2, "{bpm}");

    // Crate intelligente
    let rule = json!({ "type": "cond", "field": "bpm", "op": "gt", "value": 126 });
    assert_eq!(r.call(json!({ "op": "ruleCount", "rule": rule })), 1);
    let c = r.call(json!({ "op": "crateCreate", "name": "Rapides", "parent": null, "rules": rule }));
    let q = r.call(json!({ "op": "search", "query": { "crateId": c, "limit": 10 } }));
    assert_eq!(q["tracks"][0]["id"], ids[1]);
    assert_eq!(r.call(json!({ "op": "facets" }))["stats"]["analyzed"], 2);

    r.load(0, ids[0]);
    let w = r.app.blob(serde_json::from_value::<BlobRequest>(json!({ "blob": "waveform", "id": ids[0] })).unwrap());
    let w = w.unwrap().unwrap();
    assert_eq!(&w.bytes[..4], b"ODW1");
    assert!(w.bytes.len() > 24 * 300 * 4);

    // Le morceau en cours de lecture est protégé.
    r.deck_cmd(0, json!({ "t": "play" }));
    until("lecture", 2.0, || r.deck(0).playing);
    assert!(r.try_call(json!({ "op": "load", "deck": 0, "id": ids[1] })).is_err());
    assert!(r.try_call(json!({ "op": "load", "deck": 9, "id": ids[1] })).is_err());
    r.deck_cmd(0, json!({ "t": "pause" }));
    until("pause", 2.0, || !r.deck(0).playing);

    // Hot cue nommé, boucle enregistrée, grille corrigée
    r.deck_cmd(0, json!({ "t": "hotcueAssign", "index": 2, "sec": 5.0 }));
    until("hot cue", 2.0, || !r.state()["decks"][0]["cues"].as_array().unwrap().is_empty());
    r.call(json!({ "op": "cueEdit", "deck": 0, "kind": "hot", "index": 2, "name": "Drop <b>", "color": "#12AB34" }));
    r.deck_cmd(0, json!({ "t": "loopSet", "startSec": 3.0, "endSec": 5.0, "active": false }));
    until("boucle", 2.0, || r.deck(0).loop_in.is_some());
    r.call(json!({ "op": "loopSave", "deck": 0, "index": 4 }));
    r.deck_cmd(0, json!({ "t": "loopSet", "startSec": 8.0, "endSec": 9.0, "active": true }));
    r.call(json!({ "op": "loopRecall", "deck": 0, "index": 4 }));
    until("boucle rappelée", 2.0, || r.deck(0).loop_in.is_some_and(|x| (x - 3.0).abs() < 1e-6));
    r.call(json!({ "op": "grid", "deck": 0, "edit": { "edit": "shift", "ms": 12.0 } }));
    r.call(json!({ "op": "grid", "deck": 0, "edit": { "edit": "scale", "factor": 0.5 } }));
    until("demi-tempo", 2.0, || (r.deck(0).bpm - bpm / 2.0).abs() < 0.2);
    assert!(r.try_call(json!({ "op": "grid", "deck": 0, "edit": { "edit": "bpm", "bpm": 1e9 } })).is_err());

    // Séquence Flip
    r.deck_cmd(0, json!({ "t": "loopExit" }));
    r.deck_cmd(0, json!({ "t": "seek", "sec": 6.0 }));
    r.deck_cmd(0, json!({ "t": "play" }));
    r.deck_cmd(0, json!({ "t": "flipRecord", "on": true }));
    std::thread::sleep(std::time::Duration::from_millis(300));
    r.deck_cmd(0, json!({ "t": "hotcuePress", "index": 2 }));
    std::thread::sleep(std::time::Duration::from_millis(300));
    r.deck_cmd(0, json!({ "t": "flipRecord", "on": false }));
    until("Flip prêt", 2.0, || r.state()["decks"][0]["flipReady"] == true);
    r.call(json!({ "op": "flipSave", "deck": 0, "name": "Intro" }));
    r.deck_cmd(0, json!({ "t": "pause" }));
    r.deck_cmd(0, json!({ "t": "setCuePoint", "sec": 7.5 }));
    until("point CUE", 2.0, || (r.deck(0).cue_point - 7.5).abs() < 1e-6 && !r.deck(0).playing);
    r.call(json!({ "op": "trackUpdate", "id": ids[1], "patch": { "rating": 5, "tags": ["été"] } }));
    r.call(
        json!({ "op": "settings", "patch": { "lang": "en", "ui": { "theme": "day" }, "mixer": { "curve": 99.0 } } }),
    );

    // Tout revient après un redémarrage.
    let r = r.restart("app");
    assert_eq!(r.app.settings().mixer.curve, 1.0, "valeur bornée");
    assert_eq!(r.state()["settings"]["ui"]["theme"], "day");
    r.load(1, ids[0]);
    let d = &r.state()["decks"][1];
    let hot = d["cues"].as_array().unwrap().iter().find(|c| c["kind"] == "hot").unwrap().clone();
    assert_eq!((hot["name"].as_str(), hot["color"].as_str()), (Some("Drop <b>"), Some("#12ab34")));
    assert_eq!(d["flips"][0]["name"], "Intro");
    assert!(d["flips"][0]["jumps"].as_u64().unwrap() >= 1);
    assert!((r.deck(1).cue_point - 7.5).abs() < 1e-3);
    assert!((r.deck(1).bpm - bpm / 2.0).abs() < 0.2);
    let flip = d["flips"][0]["id"].clone();
    r.call(json!({ "op": "flipLoad", "deck": 1, "id": flip }));
    let t = r.call(json!({ "op": "track", "id": ids[1] }));
    assert_eq!((t["rating"].as_u64(), t["tags"][0].as_str()), (Some(5), Some("été")));
    assert!(std::fs::read_dir(r.path("app/data/sauvegardes")).unwrap().count() >= 1, "sauvegarde de fermeture");
}

#[test]
fn a_loaded_deck_shows_where_someone_sings() {
    let r = Rig::new();
    let p = r.path("m").join("voix.wav");
    std::fs::create_dir_all(r.path("m")).unwrap();
    let mut f = groove(124.0, 40.0, 44_100, 0.0, None);
    for (i, s) in f.iter_mut().enumerate() {
        let t = i as f64 / 44_100.0;
        // Des syllabes de durées inégales, sur les harmoniques d'une voix.
        let k = (t * 4.3 + (t * 1.7).sin() * 0.9 + (t * 0.61).cos() * 1.3).fract().abs();
        let env = (std::f64::consts::PI * k).sin().powi(2) * f64::from(u8::from((14.0..28.0).contains(&t)));
        let phase = std::f64::consts::TAU * 220.0 * t - 60.0 * (t * 0.9).cos();
        let v = ((2..14).map(|h| (phase * h as f64).sin() / h as f64).sum::<f64>() * env * 0.4) as f32;
        *s = [s[0] * 0.5 + v, s[1] * 0.5 + v];
    }
    write_wav(&p, 44_100, &f).unwrap();
    let id = r.import(&[p])[0];
    r.load(0, id);
    until("passages chantés", 20.0, || r.state()["decks"][0]["vocals"].as_array().is_some_and(|v| !v.is_empty()));
    let v = r.state()["decks"][0]["vocals"].clone();
    let (a, b) = (v[0][0].as_f64().unwrap(), v[0][1].as_f64().unwrap());
    assert!((a - 14.0).abs() < 3.0 && (b - 28.0).abs() < 3.0, "{v}");
}

#[test]
fn automix_chains_tracks_without_silence() {
    let r = Rig::new();
    let m = r.path("m");
    let bpms = [122.0, 125.0, 128.0];
    let files: Vec<_> = bpms.iter().enumerate().map(|(i, b)| track(&m, &format!("{i}.wav"), *b, 22.0)).collect();
    let ids = r.import(&files);
    let s = r.call(json!({ "op": "suggest", "id": ids[0], "limit": 5 }));
    assert_eq!(s.as_array().unwrap().len(), 2);
    assert!(s[0]["score"].as_f64().unwrap() >= s[1]["score"].as_f64().unwrap());
    assert_eq!(s[0]["track"]["id"], ids[1], "le tempo le plus proche d'abord");

    r.call(json!({ "op": "settings", "patch": { "automix": { "beats": 8, "style": "bassSwap" } } }));
    assert!(r.try_call(json!({ "op": "automixSet", "on": true })).is_err(), "file vide");
    r.call(json!({ "op": "automixAdd", "ids": [ids[0], ids[2], ids[1]] }));
    let uid = r.state()["automix"]["queue"][2]["uid"].clone();
    r.call(json!({ "op": "automixMove", "uid": uid, "to": 1 }));
    r.call(json!({ "op": "automixSet", "on": true }));
    until("premier titre", 5.0, || r.deck(0).playing);
    until("deuxième titre préparé", 5.0, || r.state()["automix"]["next"] == ids[1]);

    let mut silent = 0;
    let mut seen_mix = 0;
    let mut worst_phase = 0.0f64;
    let mut last = String::new();
    let mut order = vec![];
    wait("fin du mix", 75.0, || {
        let st = r.st();
        let a = r.state()["automix"].clone();
        let phase = a["phase"].as_str().unwrap().to_string();
        if phase == "mixing" && last != "mixing" {
            seen_mix += 1;
            let from = st.decks.iter().take(2).map(|d| d.position).fold(0.0, f64::max);
            assert!((12.0..20.0).contains(&from), "transition lancée à {from} s");
        }
        let both = st.decks[0].playing && st.decks[1].playing;
        if phase == "mixing" && both {
            // Au milieu de la transition les deux morceaux battent ensemble.
            let d = (st.decks[0].beat - st.decks[1].beat).rem_euclid(1.0);
            let d = d.min(1.0 - d);
            let k = st.crossfader.abs();
            if k < 0.9 {
                worst_phase = worst_phase.max(d);
            }
        }
        last = phase;
        let on = a["on"] == true;
        if on && st.decks.iter().any(|d| d.playing) {
            silent = if st.master_rms < 1e-3 { silent + 1 } else { 0 };
            assert!(silent < 100, "plus d'une demi-seconde de silence");
        }
        let deck = a["deck"].as_u64().unwrap() as usize;
        if let Some(id) = r.state()["decks"][deck]["track"]["id"].as_i64().filter(|i| order.last() != Some(i)) {
            order.push(id);
        }
        (!on).then_some(())
    });
    assert_eq!(seen_mix, 2, "deux transitions");
    assert_eq!(order, [ids[0], ids[1], ids[2]], "ordre de la file respecté");
    assert!(worst_phase < 0.06, "battements décalés de {worst_phase} temps");
    let s = r.st();
    assert!(s.decks.iter().take(2).all(|d| (d.eq[0] - 1.0).abs() < 1e-3 && d.color == 0.0), "decks rendus propres");
    // Au moins vingt secondes à l'antenne : journalisé.
    until("historique", 3.0, || !r.call(json!({ "op": "sessions" })).as_array().unwrap().is_empty());
}

#[test]
fn sampler_fx_patterns_survive_a_restart() {
    let r = Rig::new();
    let ids = r.import(&[track(&r.path("m"), "a.wav", 120.0, 20.0)]);
    assert_eq!(r.state()["sampler"][0][0]["name"].as_str().map(str::is_empty), Some(false), "kit d'usine");
    r.load(0, ids[0]);
    r.deck_cmd(0, json!({ "t": "seek", "sec": 4.0 }));
    r.deck_cmd(0, json!({ "t": "autoLoop", "beats": 4.0 }));
    until("boucle", 2.0, || r.deck(0).loop_active);
    r.call(json!({ "op": "samplerCapture", "deck": 0, "bank": 1, "slot": 3 }));
    let s = r.state()["sampler"][1][3].clone();
    assert!(
        (s["seconds"].as_f64().unwrap() - 2.0).abs() < 0.01 && (s["bpm"].as_f64().unwrap() - 120.0).abs() < 0.1,
        "{s}"
    );
    assert!(r.try_call(json!({ "op": "samplerCapture", "deck": 2, "bank": 1, "slot": 3 })).is_err());
    r.call(json!({ "op": "samplerEdit", "bank": 1, "slot": 3, "name": "Ma boucle", "color": "#ff0000" }));
    let engine = |cmds: Value| r.call(json!({ "op": "engine", "cmds": cmds }));
    engine(json!([
        { "target": "sampler", "cmd": { "t": "bank", "index": 1 } },
        { "target": "sampler", "cmd": { "t": "quantize", "beats": 0.0 } },
        { "target": "sampler", "cmd": { "t": "mode", "slot": 3, "mode": "loop" } },
        { "target": "sampler", "cmd": { "t": "press", "slot": 3 } },
        { "target": "pattern", "cmd": { "t": "step", "pattern": 0, "track": 5, "step": 7, "velocity": 99 } },
        { "target": "fx", "cmd": { "t": "load", "bus": { "kind": "master" }, "slot": 1,
            "setup": { "kind": "tapeEcho", "params": [0.5, 0.5, 0.5], "wet": 0.4, "beats": 0.75 } } }
    ]));
    until("sample joué", 2.0, || r.st().sampler_playing >> 3 & 1 == 1);
    until("sample audible", 2.0, || r.st().master_rms > 1e-3);
    r.call(json!({ "op": "docSave", "kind": "fxPreset", "name": "Mon écho",
        "data": { "kind": "echo", "params": [0.1, 0.2, 0.3], "wet": 1.0, "beats": 0.5 } }));
    assert!(r.try_call(json!({ "op": "docSave", "kind": "state", "name": "performance", "data": {} })).is_err());

    let r = r.restart("app");
    let st = r.state();
    assert_eq!(st["sampler"][1][3]["name"], "Ma boucle");
    assert_eq!(st["mirror"]["slots"][1][3]["mode"], "loop");
    assert_eq!(st["mirror"]["patterns"][0][5][7], 99);
    assert_eq!(st["mirror"]["fx"][4][1]["setup"]["kind"], "tapeEcho");
    assert_eq!(st["mirror"]["fx"][4][1]["on"], false, "aucun effet actif au démarrage");
    assert_eq!(r.call(json!({ "op": "docList", "kind": "fxPreset" }))[0]["name"], "Mon écho");
    until("banque retrouvée", 2.0, || r.st().sampler_bank == 1);
    until("sample rechargé et joué", 5.0, || {
        r.call(json!({ "op": "engine", "cmds": [{ "target": "sampler", "cmd": { "t": "press", "slot": 3 } }] }));
        std::thread::sleep(std::time::Duration::from_millis(60));
        r.st().sampler_playing != 0
    });
}

#[test]
fn a_missing_model_is_announced_and_never_replaced() {
    let r = Rig::new();
    let ids = r.import(&[track(&r.path("m"), "a.wav", 120.0, 12.0)]);
    r.load(0, ids[0]);
    let e = r.call(json!({ "op": "stemsInfo" }))["engine"].clone();
    assert_eq!((e["state"].as_str(), e["ai"].as_bool()), (Some("noModel"), Some(true)), "{e}");
    let err = r.try_call(json!({ "op": "stemsStart", "deck": 0 })).unwrap_err();
    assert!(err.contains("Aucun modèle IA"), "{err}");
    let s = r.state()["decks"][0]["stems"].clone();
    assert_eq!(s["state"], "missing", "{s}");
    assert!(!r.deck(0).stems_loaded, "aucun filtre n'a pris la place du modèle");
    assert!(r.try_call(json!({ "op": "stemsPrepare", "ids": ids })).is_err());
    assert!(r.try_call(json!({ "op": "stemsMeasure" })).is_err());
    // Un réglage d'une version précédente, dont le modèle n'existe plus, repart du modèle conseillé.
    let s = r.call(json!({ "op": "settings", "patch": { "stems": { "model": "lite", "runtime": "cpu" } } }));
    assert_eq!((s["stems"]["model"] != "lite", s["stems"]["runtime"].as_str()), (true, Some("auto")), "{}", s["stems"]);
}

#[test]
fn stems_are_computed_then_cached() {
    let r = Rig::new();
    let ids = r.import(&[track(&r.path("m"), "a.wav", 120.0, 12.0)]);
    r.call(json!({ "op": "settings", "patch": { "stems": { "model": "dsp" } } }));
    r.load(0, ids[0]);
    assert_eq!(r.state()["decks"][0]["stems"]["state"], "none");
    r.call(json!({ "op": "stemsStart", "deck": 0 }));
    let done = |d: usize| {
        until("stems prêts", 60.0, || {
            let s = r.state()["decks"][d]["stems"].clone();
            assert_ne!(s["state"], "failed", "{s}");
            s["state"] == "ready"
        })
    };
    done(0);
    until("moteur servi", 2.0, || r.deck(0).stems_loaded);
    let s = r.state()["decks"][0]["stems"].clone();
    assert_eq!(
        (s["ai"].as_bool(), s["backend"].as_str(), s["cached"].as_bool()),
        (Some(false), Some("DSP"), Some(false))
    );
    assert_eq!(s["parts"], 0b01111);
    r.deck_cmd(0, json!({ "t": "play" }));
    for s in 0..5 {
        r.deck_cmd(0, json!({ "t": "stemMute", "stem": s, "on": true }));
    }
    until("tout coupé : silence", 4.0, || r.deck(0).playing && r.st().master_rms < 1e-3);
    r.deck_cmd(0, json!({ "t": "stemMute", "stem": 1, "on": false }));
    until("batterie seule", 4.0, || r.st().master_rms > 1e-3);
    let i = r.call(json!({ "op": "stemsInfo" }));
    assert!(i["cacheBytes"].as_u64().unwrap() > 0);
    // Deuxième chargement : lu dans le cache, sans demande.
    r.load(1, ids[0]);
    done(1);
    let s = r.state()["decks"][1]["stems"].clone();
    assert_eq!(
        (s["cached"].as_bool(), s["backend"].as_str()),
        (Some(true), Some("DSP")),
        "le vrai moteur reste affiché"
    );
}

/// Le parcours d'un utilisateur avec de vrais modèles : téléchargement vérifié, essai, séparation, cache.
/// `OPENDECK_TEST_MODELS` contient les fichiers du catalogue et l'archive d'ONNX Runtime, servis ici par un miroir.
#[test]
#[ignore = "nécessite OPENDECK_TEST_MODELS"]
fn real_model_from_download_to_deck() {
    let Some(dir) = std::env::var_os("OPENDECK_TEST_MODELS").map(std::path::PathBuf::from) else { return };
    let id = std::env::var("OPENDECK_TEST_MODEL").unwrap_or_else(|_| "mdx-vocals".into());
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        for mut s in l.incoming().flatten() {
            let mut line = String::new();
            BufReader::new(s.try_clone().unwrap()).read_line(&mut line).unwrap();
            let name = line.split_whitespace().nth(1).unwrap_or("/").rsplit('/').next().unwrap_or("").to_string();
            let (code, body) = std::fs::read(dir.join(&name)).map_or(("404 Not Found", vec![]), |b| ("200 OK", b));
            let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(&body);
        }
    });
    let r = Rig::new();
    let ids = r.import(&[track(&r.path("m"), "a.wav", 120.0, 20.0)]);
    r.call(json!({ "op": "settings", "patch": { "stems": { "mirror": url } } }));
    let t = std::time::Instant::now();
    let done = r.job_within(r.call(json!({ "op": "stemsInstall", "model": id })), 900.0).unwrap();
    println!("installation et essai en {:.0} s : {done}", t.elapsed().as_secs_f32());
    let info = r.call(json!({ "op": "stemsInfo" }));
    assert_eq!(
        (info["engine"]["state"].as_str(), info["engine"]["model"].as_str()),
        (Some("ready"), Some(id.as_str()))
    );
    r.load(0, ids[0]);
    r.call(json!({ "op": "stemsStart", "deck": 0 }));
    until("stems prêts", 600.0, || {
        let s = r.state()["decks"][0]["stems"].clone();
        assert_ne!(s["state"], "failed", "{s}");
        s["state"] == "ready"
    });
    let s = r.state()["decks"][0]["stems"].clone();
    println!("{s}");
    assert!(s["ai"] == true && s["backend"].as_str().unwrap().starts_with("CPU"), "{s}");
    until("moteur servi", 2.0, || r.deck(0).stems_loaded);
    r.load(1, ids[0]);
    until("relu du disque", 20.0, || r.state()["decks"][1]["stems"]["cached"] == true);
}

#[test]
fn recording_and_timeline_produce_playable_files() {
    let r = Rig::new();
    let m = r.path("m");
    let ids = r.import(&[track(&m, "Un - A.wav", 124.0, 26.0), track(&m, "Deux - B.wav", 126.0, 26.0)]);
    // Enregistrement en pistes séparées
    r.load(0, ids[0]);
    r.deck_cmd(0, json!({ "t": "fader", "value": 1.0 }));
    r.deck_cmd(0, json!({ "t": "assign", "side": "thru" }));
    r.deck_cmd(0, json!({ "t": "play" }));
    until("lecture", 2.0, || r.deck(0).playing);
    r.call(json!({ "op": "recordStart", "format": "flac", "split": false }));
    assert!(r.try_call(json!({ "op": "recordStart" })).is_err());
    std::thread::sleep(std::time::Duration::from_secs(2));
    let f = r.call(json!({ "op": "recordStop" }));
    let secs = f["seconds"].as_f64().unwrap();
    assert!((1.6..3.0).contains(&secs), "{f}");
    let file = std::path::PathBuf::from(f["file"].as_str().unwrap());
    let info = opendeck_engine::decode::decode_all(&file, 48_000, &Default::default()).unwrap();
    assert!((info.len() as f64 / 48_000.0 - secs).abs() < 0.2);
    let cue = std::fs::read_to_string(f["cue"].as_str().unwrap()).unwrap();
    assert!(cue.contains("TITLE \"A\"") && cue.contains("INDEX 01 00:00:00"), "{cue}");
    r.deck_cmd(0, json!({ "t": "pause" }));

    // Timeline : montage automatique, écoute, export
    let p = r.call(json!({ "op": "timelineBuild", "name": "Démo / ..", "ids": ids, "beats": 16, "style": "filter" }));
    assert_eq!(p["clips"].as_array().unwrap().len(), 2);
    let (a, b) = (&p["clips"][0], &p["clips"][1]);
    let overlap = a["start"].as_f64().unwrap() + (a["sourceOut"].as_f64().unwrap() - a["sourceIn"].as_f64().unwrap())
        - b["start"].as_f64().unwrap();
    assert!((overlap - 16.0 * 60.0 / 124.0).abs() < 0.3, "{overlap}");
    r.call(json!({ "op": "timelinePlay", "project": p, "from": 5.0 }));
    until("timeline audible", 10.0, || r.st().master_rms > 1e-3 && r.state()["timeline"]["playing"] == true);
    r.call(json!({ "op": "timelineStop" }));
    until("timeline arrêtée", 3.0, || r.state()["timeline"]["playing"] == false);
    let e = r.job(r.call(json!({ "op": "timelineExport", "project": p, "format": "wav" }))).unwrap();
    let out = std::path::PathBuf::from(e["file"].as_str().unwrap());
    assert!(out.starts_with(r.path("app/music/Mixes")), "{out:?}");
    let y = opendeck_engine::decode::decode_all(&out, 44_100, &Default::default()).unwrap();
    assert!((y.len() as f64 / 44_100.0 - e["seconds"].as_f64().unwrap()).abs() < 0.1);
    let quiet = y.chunks(22_050).skip(1).rev().skip(2).filter(|c| c.iter().all(|f| f[0].abs() < 1e-3)).count();
    assert_eq!(quiet, 0, "aucun trou dans le mix");
    assert!(std::fs::read_to_string(out.with_extension("txt")).unwrap().contains("Deux - B"));
    r.call(json!({ "op": "docSave", "kind": "timeline", "name": "Démo", "data": p }));
    // Pré-écoute au casque, sans passer dans la salle
    r.call(json!({ "op": "previewTrack", "id": ids[1], "from": 2.0 }));
    until("pré-écoute", 3.0, || r.st().phones_peak > 1e-3);
    until("salle silencieuse", 3.0, || r.st().master_rms < 1e-3 && r.st().phones_peak > 1e-3);
    r.call(json!({ "op": "previewStop" }));
}

#[test]
fn covers_karaoke_and_video() {
    let r = Rig::new();
    let m = r.path("m");
    std::fs::create_dir_all(&m).unwrap();
    let mut files = vec![track(&m, "k.wav", 120.0, 8.0)];
    std::fs::write(m.join("k.cdg"), vec![9u8; 24 * 100]).unwrap();
    let ffmpeg = opendeck_engine::decode::ffmpeg_path();
    if let Some(f) = &ffmpeg {
        let ok = std::process::Command::new(f)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=320x180:r=25:d=8", "-i"])
            .arg(m.join("k.wav"))
            .args(["-c:v", "mpeg4", "-c:a", "aac", "-shortest"])
            .arg(m.join("clip.mp4"))
            .status()
            .unwrap();
        assert!(ok.success());
        files.push(m.join("clip.mp4"));
    }
    let ids = r.import(&files);
    let blob = |v: Value| r.app.blob(serde_json::from_value(v).unwrap());
    r.load(0, ids[0]);
    assert_eq!(r.state()["decks"][0]["hasLyrics"], true);
    assert_eq!(blob(json!({ "blob": "cdg", "deck": 0 })).unwrap().unwrap().bytes.len(), 2_400);
    assert!(blob(json!({ "blob": "cover", "id": ids[0] })).unwrap().is_none());
    assert!(blob(json!({ "blob": "video", "deck": 0 })).unwrap().is_none());
    if ffmpeg.is_none() {
        return;
    }
    r.load(1, ids[1]);
    assert_eq!(r.state()["decks"][1]["hasVideo"], true);
    let img = |what: &str| wait(what, 10.0, || blob(json!({ "blob": "video", "deck": 1 })).unwrap()).bytes;
    let a = img("première image");
    assert!(a.starts_with(&[0xFF, 0xD8]) && a.ends_with(&[0xFF, 0xD9]));
    r.deck_cmd(1, json!({ "t": "seek", "sec": 6.0 }));
    until("image suivante après un saut", 10.0, || {
        blob(json!({ "blob": "video", "deck": 1 })).unwrap().is_some_and(|b| b.bytes != a)
    });
}

#[test]
fn duplicates_organize_exports_and_diagnostic() {
    let r = Rig::new();
    let m = r.path("musique-secrète");
    let g = groove(121.0, 14.0, SR, 0.0, Some(&[196.0, 246.9]));
    let a = track(&m, "Zed - Original.wav", 121.0, 14.0);
    std::fs::copy(&a, m.join("copie.wav")).unwrap();
    let flac = m.join("Autre - Titre.flac");
    encode_file(&flac, AudioFormat::Flac, SR, &g).unwrap();
    let ids = r.import(&[a.clone(), m.join("copie.wav"), flac]);
    let d = r.job(r.call(json!({ "op": "duplicates" }))).unwrap();
    assert_eq!(d.as_array().unwrap().len(), 1, "{d}");
    assert_eq!(d[0]["kind"], "identical");

    let root = r.path("rangé");
    std::fs::create_dir_all(&root).unwrap();
    let q = json!({ "ids": [ids[2]], "root": root, "template": "{artiste}/{titre}" });
    let with = |op: &str| {
        let mut v = q.clone();
        v["op"] = json!(op);
        v
    };
    let p = r.call(with("organizePreview"));
    assert!(Path::new(p[0]["to"].as_str().unwrap()).ends_with("Autre/Titre.flac"), "{p}");
    r.load(0, ids[2]);
    let done = r.job(r.call(with("organizeApply"))).unwrap();
    assert_eq!(done["done"], 1);
    assert!(root.join("Autre/Titre.flac").is_file());
    assert!(r.state()["decks"][0]["track"]["path"].as_str().unwrap().contains("rangé"), "le deck suit le fichier");
    r.call(json!({ "op": "organizeUndo", "batch": done["batch"] }));
    assert!(m.join("Autre - Titre.flac").is_file());

    let out = r.path("liste");
    for (f, ext, needle) in [
        ("m3u8", "m3u8", "#EXTM3U"),
        ("rekordbox", "xml", "DJ_PLAYLISTS"),
        ("csv", "csv", "Autre"),
        ("markdown", "md", "Titre"),
        ("json", "json", "Original"),
        ("txt", "txt", "Zed"),
    ] {
        let e = r.call(json!({ "op": "exportCrate", "id": null, "path": out, "format": f }));
        let p = e["path"].as_str().unwrap();
        assert!(p.ends_with(ext) && std::fs::read_to_string(p).unwrap().contains(needle), "{f}");
    }
    let x = r.job(r.call(json!({ "op": "importCollection", "path": r.path("liste.xml") }))).unwrap();
    assert_eq!(x["crates"], 1, "{x}");

    r.app.secrets.set("broadcast", "motdepasse-ultra-secret").unwrap();
    assert!(r.try_call(json!({ "op": "secretSet", "name": "autre", "value": "x" })).is_err());
    let p = r.call(json!({ "op": "diagnosticSave", "path": r.path("diag") }));
    let t = std::fs::read_to_string(p.as_str().unwrap()).unwrap();
    for leak in ["musique-secrète", "Original", "Autre", "motdepasse", &*r.dir.path().to_string_lossy()] {
        assert!(!t.contains(leak), "le diagnostic contient « {leak} »");
    }
    let v: Value = serde_json::from_str(&t).unwrap();
    assert_eq!(v["library"]["tracks"], 3);
    assert!(!r.state().to_string().contains("motdepasse"));
    assert_eq!(r.call(json!({ "op": "secrets" }))["broadcast"], true);
}

#[test]
fn dropped_files_are_named_and_the_timecode_file_can_be_read_back() {
    let r = Rig::new();
    let m = r.path("m");
    let (a, b) = (track(&m, "a.wav", 124.0, 8.0), track(&m, "b.wav", 126.0, 8.0));
    let ids = r.import(&[a.clone(), b.clone()]);
    // Déjà en bibliothèque, dans un autre ordre, avec un fichier illisible : l'interface sait quoi charger.
    let bad = m.join("faux.wav");
    std::fs::write(&bad, b"<script>").unwrap();
    let j = r.job(r.call(json!({ "op": "import", "paths": [b, bad, a] }))).unwrap();
    assert_eq!(j["files"], json!([ids[1], ids[0]]), "{j}");
    assert_eq!((&j["ids"], &j["rejectedCount"]), (&json!([]), &json!(1)), "{j}");

    let j = r.job(r.call(json!({ "op": "dvsTimecode", "path": r.path("timecode"), "minutes": 1 }))).unwrap();
    let f = j["file"].as_str().unwrap();
    assert!(f.ends_with("timecode.wav"));
    let sr = SR as usize;
    let t = decode_all(Path::new(f), SR, &AtomicBool::new(false)).unwrap();
    assert_eq!(t.len(), 60 * sr);
    let mut d = TimecodeDecoder::new(f64::from(SR), 1_000.0);
    for c in t[30 * sr..33 * sr].chunks(256) {
        d.push(c);
    }
    let x = d.reading();
    assert!((x.speed - 1.0).abs() < 0.01, "{x:?}");
    assert!((x.position.unwrap() - 33.0).abs() < 0.1, "{x:?}");
}

#[test]
fn the_audio_loop_test_measures_a_clean_engine() {
    let t = self_test(48_000);
    assert!(t.finite && t.gain_error_db.abs() < 0.1 && t.thdn_db < -80.0, "{t:?}");
    assert!(t.latency_samples < 2_048, "{t:?}");
}

/// Deux heures de set accélérées sont dans les tests d'endurance ; ici, l'application entière tient une
/// minute sans fuite avec quatre decks, effets, enregistrement et analyse simultanés.
#[test]
fn four_decks_effects_recording_and_analysis_together() {
    let r = Rig::new();
    let m = r.path("m");
    let files: Vec<_> = (0..8).map(|i| track(&m, &format!("{i}.wav"), 118.0 + i as f64, 30.0)).collect();
    let ids = r.import(&files[..4]);
    for d in 0..4 {
        r.load(d, ids[d]);
        r.deck_cmd(d as u8, json!({ "t": "loopSet", "startSec": 2.0, "endSec": 18.0, "active": true }));
        r.deck_cmd(d as u8, json!({ "t": "setTempo", "value": 0.03 }));
        let kinds = ["echo", "reverb", "phaser"];
        for s in 0..3 {
            let bus = json!({ "kind": "deck", "index": d });
            r.call(json!({ "op": "engine", "cmds": [
                { "target": "fx", "cmd": { "t": "load", "bus": bus, "slot": s,
                    "setup": { "kind": kinds[s], "params": [0.5, 0.5, 0.5], "wet": 0.5, "beats": 0.5 } } },
                { "target": "fx", "cmd": { "t": "enable", "bus": bus, "slot": s, "on": true } }
            ] }));
        }
        r.deck_cmd(d as u8, json!({ "t": "play" }));
    }
    r.call(json!({ "op": "recordStart", "format": "wav", "split": true }));
    r.call(json!({ "op": "import", "paths": &files[4..] }));
    let events = r.app.bus.subscribe();
    let ram = || {
        let s = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
        s.split_whitespace().nth(1).and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0) * 4.0 / 1_024.0
    };
    std::thread::sleep(std::time::Duration::from_secs(4));
    r.app.wait_analysis();
    let before = ram();
    // Endurance : `OPENDECK_SOAK_SECS=1800 cargo test --release -p opendeck-core --test app -- four_decks`.
    let secs = std::env::var("OPENDECK_SOAK_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    let mut n = 0u32;
    while std::time::Instant::now() < end {
        n += 1;
        r.deck_cmd((n % 4) as u8, json!({ "t": "eq", "band": n % 3, "gain": (n % 10) as f32 / 10.0 }));
        r.call(json!({ "op": "search", "query": { "text": "", "limit": 100 } }));
        assert!(events.try_iter().count() < 1_024);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let grown = ram() - before;
    let s = r.st();
    eprintln!(
        "{secs} s : mémoire +{grown:.1} Mo, charge {:.0} %, crête {:.0} %, coupures {}",
        s.dsp_load * 100.0,
        s.dsp_peak * 100.0,
        s.xruns
    );
    assert!(grown < 60.0, "mémoire en hausse de {grown} Mo");
    assert!(s.decks.iter().all(|d| d.playing), "les quatre decks jouent toujours");
    assert_eq!(s.dropped_cmds, 0);
    let f = r.call(json!({ "op": "recordStop" }));
    // Un fichier par morceau joué, lisible, plus la feuille CUE et la liste des titres.
    let parts = f["tracks"].as_array().unwrap();
    assert!(parts.len() >= 4, "{f}");
    let len = |p: &Value| decode_all(Path::new(p.as_str().unwrap()), 48_000, &AtomicBool::new(false)).unwrap().len();
    let cut: usize = parts.iter().map(len).sum();
    let whole = len(&f["file"]);
    assert!(cut > whole / 2 && cut <= whole, "{cut} trames découpées sur {whole}");
    let cue = std::fs::read_to_string(f["cue"].as_str().unwrap()).unwrap();
    assert_eq!(cue.matches("TRACK").count(), parts.len(), "{cue}");
    assert!(std::fs::read_to_string(f["tracklist"].as_str().unwrap()).unwrap().lines().count() >= parts.len());
}

/// Le calage est coupé d'origine ; un seul réglage le donne à tous les decks et au sampler, et il est retrouvé.
#[test]
fn one_quantize_for_everything_off_by_default() {
    let r = Rig::new();
    let all = |r: &Rig, on: bool| until("calage", 2.0, || r.st().decks.iter().all(|d| d.quantize == on));
    all(&r, false);
    assert_eq!(r.state()["mirror"]["quantize"], 0.0);
    r.call(json!({ "op": "settings", "patch": { "decks": { "gridStep": 0.25 } } }));
    all(&r, true);
    assert_eq!(r.state()["mirror"]["quantize"], 0.25);
    // Un réglage d'avant, « quantize », n'empêche pas de lire les autres.
    r.call(json!({ "op": "settings", "patch": { "decks": { "quantize": true, "gridStep": 0.01, "keylock": false } } }));
    all(&r, false);
    assert_eq!(r.state()["settings"]["decks"]["keylock"], false);
    r.call(json!({ "op": "settings", "patch": { "decks": { "gridStep": 1.0 } } }));
    all(&r.restart("app"), true);
}

/// L'application répond avant sa carte son, et rien de ce qui était réglé n'est perdu si elle ne vient pas.
#[test]
fn a_slow_sound_card_never_holds_the_application() {
    let r = Rig::new();
    r.call(json!({ "op": "engine", "cmds": [{ "target": "pattern", "cmd":
        { "t": "step", "pattern": 0, "track": 5, "step": 7, "velocity": 99 } }] }));
    let dir = r.dir.clone();
    drop(r);
    let paths = || opendeck_core::Paths::within(&dir.path().join("app"));
    let slow = |s| opendeck_core::Options {
        virtual_audio: true,
        volatile_secrets: true,
        stalled_audio: s,
        ..Default::default()
    };
    let boot = Arc::<opendeck_core::Boot>::default();
    let t = std::time::Instant::now();
    let app = opendeck_core::App::start_watched(paths(), slow(60), boot.clone()).unwrap();
    assert!(t.elapsed().as_secs_f64() < 3.0, "{:?}", t.elapsed());
    let step = |b: &opendeck_core::Boot, id: &str| b.view().steps.iter().find(|s| s.id == id).unwrap().clone();
    let is = |b: &opendeck_core::Boot, id: &str, s| step(b, id).state == s;
    use opendeck_core::boot::State;
    until("étapes de fond", 10.0, || {
        ["library", "samples", "models", "controllers"].iter().all(|s| is(&boot, s, State::Done))
    });
    assert!(is(&boot, "audio", State::Run) && is(&boot, "session", State::Wait));
    assert_eq!(app.app_state()["mirror"]["patterns"][0][5][7], 99);
    app.shutdown();
    drop(app);

    let boot = Arc::<opendeck_core::Boot>::default();
    let app = opendeck_core::App::start_watched(paths(), slow(1), boot.clone()).unwrap();
    until("carte son", 5.0, || is(&boot, "audio", State::Done) && is(&boot, "session", State::Done));
    assert_eq!(app.app_state()["mirror"]["patterns"][0][5][7], 99);
    assert!(step(&boot, "audio").ms >= 900, "{:?}", step(&boot, "audio"));
    app.shutdown();
}

#[test]
fn the_automix_queue_can_be_sorted_repeated_and_skipped() {
    let r = Rig::new();
    let m = r.path("m");
    let bpms = [128.0, 100.0, 122.0, 126.0];
    let files: Vec<_> = bpms.iter().enumerate().map(|(i, b)| track(&m, &format!("{i}.wav"), *b, 12.0)).collect();
    let ids = r.import(&files);
    let queue = || -> Vec<i64> {
        r.state()["automix"]["queue"].as_array().unwrap().iter().map(|q| q["trackId"].as_i64().unwrap()).collect()
    };
    r.call(json!({ "op": "automixAdd", "ids": ids }));
    r.call(json!({ "op": "automixSort", "by": "tempo" }));
    assert_eq!(queue(), [ids[1], ids[2], ids[3], ids[0]]);
    r.call(json!({ "op": "automixSort", "by": "shuffle" }));
    let mut same = queue();
    same.sort();
    assert_eq!(same, ids, "rien ne se perd en mélangeant");

    // Au plus proche : en partant de 122 BPM, 126 puis 128, et 100 en dernier.
    r.call(json!({ "op": "automixClear" }));
    r.call(json!({ "op": "automixAdd", "ids": [ids[2], ids[1], ids[0], ids[3]] }));
    r.call(json!({ "op": "automixSort", "by": "match" }));
    assert_eq!(queue(), [ids[2], ids[3], ids[0], ids[1]]);

    r.call(json!({ "op": "settings", "patch": { "automix": { "repeat": true } } }));
    r.call(json!({ "op": "automixSet", "on": true }));
    until("deuxième titre préparé", 5.0, || r.state()["automix"]["next"] == ids[3]);
    assert_eq!(queue(), [ids[0], ids[1], ids[2], ids[3]], "les titres joués reviennent en fin de file");
    r.call(json!({ "op": "automixNext" }));
    until("titre écarté", 5.0, || r.state()["automix"]["next"] == ids[0]);

    r.call(json!({ "op": "automixSet", "on": false }));
    r.call(json!({ "op": "automixClear" }));
    assert!(r.try_call(json!({ "op": "automixNext" })).is_err(), "file vide");
}

#[test]
fn a_track_knows_its_file_its_copies_and_what_was_played_after() {
    let r = Rig::new();
    let m = r.path("m");
    let files = [
        track(&m, "Nora - Un.wav", 120.0, 12.0),
        track(&m, "Nora - Deux.wav", 121.0, 12.0),
        track(&m, "Nora - Trois.wav", 121.0, 12.0),
        track(&m.join("copie"), "Nora - Un.wav", 120.0, 12.5),
    ];
    let ids = r.import(&files);
    let f = r.call(json!({ "op": "trackFile", "id": ids[0] }));
    assert_eq!((f["here"].as_bool(), &f["stems"]), (Some(true), &Value::Null));
    assert_eq!(f["twins"][0][0], ids[3], "{f}");
    assert_eq!(f["twins"].as_array().unwrap().len(), 1);

    let lib = &r.app.lib;
    let s = lib.start_session("").unwrap();
    [ids[0], ids[2], ids[1], ids[0], ids[2]].iter().for_each(|i| lib.log_play(s, *i, 0).unwrap());
    let other = lib.start_session("").unwrap();
    lib.log_play(other, ids[1], 0).unwrap();
    let after = r.call(json!({ "op": "suggest", "id": ids[0], "limit": 5 }));
    let by = |id: i64| after.as_array().unwrap().iter().find(|s| s["track"]["id"] == id).unwrap().clone();
    assert_eq!((by(ids[2])["followed"].clone(), by(ids[1])["followed"].clone()), (json!(2), json!(0)));
    assert!(by(ids[2])["score"].as_f64() > by(ids[1])["score"].as_f64(), "l'habitude départage deux titres semblables");
}

#[test]
fn folders_are_explored_without_importing() {
    let r = Rig::new();
    let m = r.path("m");
    let a = track(&m, "b.wav", 120.0, 4.0);
    track(&m.join("Été"), "c.wav", 120.0, 4.0);
    std::fs::write(m.join("notes.txt"), "x").unwrap();
    std::fs::create_dir(m.join(".caché")).unwrap();
    let id = r.import(&[a])[0];
    track(&m, "a.wav", 120.0, 4.0);
    let f = r.call(json!({ "op": "browse", "path": m }));
    let names = |k: &str| -> Vec<String> {
        f[k].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!((names("dirs"), names("files")), (vec!["Été".to_string()], vec!["a.wav".into(), "b.wav".into()]));
    assert_eq!((&f["files"][0]["track"], &f["files"][1]["track"]), (&Value::Null, &json!(id)));
    assert_eq!(f["parent"], json!(r.dir.path().canonicalize().unwrap_or_default()).clone());
    assert!(!r.call(json!({ "op": "browse", "path": null }))["dirs"].as_array().unwrap().is_empty());
    assert!(r.try_call(json!({ "op": "browse", "path": "../etc" })).is_err(), "chemin relatif refusé");
    assert!(r.try_call(json!({ "op": "browse", "path": m.join("rien") })).is_err());
    assert_eq!(r.call(json!({ "op": "tracks", "ids": [id, 9_999] })).as_array().unwrap().len(), 1);
}
