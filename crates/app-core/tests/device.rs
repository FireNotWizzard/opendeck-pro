//! La vraie chaîne audio, de l'application jusqu'à un serveur JACK, avec débranchement à chaud.
//! `cargo test -p opendeck-core --features hardware --test device` (paquet `jackd2` nécessaire).
#![cfg(all(target_os = "linux", feature = "hardware"))]

mod common;

use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use opendeck_core::{App, Options, Paths};
use serde_json::json;

const SERVER: &str = "opendeck-test";

struct Jack(Child);

impl Jack {
    fn start() -> Option<Self> {
        let c = Command::new("jackd")
            .args(["-n", SERVER, "-r", "-d", "dummy", "-r", "48000", "-p", "256"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        Some(Self(c.ok()?))
    }
}

impl Drop for Jack {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn ports() -> Vec<String> {
    let o = Command::new("jack_lsp").output().unwrap();
    String::from_utf8_lossy(&o.stdout).lines().map(str::to_owned).collect()
}

/// Niveau moyen de chaque voie, enregistrée par un programme indépendant.
fn levels(r: &Rig, ports: &[String]) -> Vec<f64> {
    let f = r.path("sortie.wav");
    let ok = Command::new("jack_rec").arg("-f").arg(&f).args(["-d", "2", "-b", "16"]).args(ports).output().unwrap();
    assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
    let mut w = hound::WavReader::open(&f).unwrap();
    let n = w.spec().channels as usize;
    let s: Vec<f64> = w.samples::<i16>().map(|x| f64::from(x.unwrap()) / 32_768.0).collect();
    (0..n).map(|c| (s.iter().skip(c).step_by(n).map(|x| x * x).sum::<f64>() / (s.len() / n) as f64).sqrt()).collect()
}

#[test]
fn sound_reaches_the_card_and_survives_unplugging() {
    // SAFETY: premier et seul test de ce programme, aucun autre fil d'exécution n'existe encore.
    unsafe { std::env::set_var("JACK_DEFAULT_SERVER", SERVER) };
    let (Some(server), true) = (Jack::start(), Command::new("jack_rec").output().is_ok()) else {
        eprintln!("NON EXÉCUTÉ : installez jackd2 et les outils JACK pour tester la sortie audio");
        return;
    };
    until("serveur JACK", 10.0, || ports().iter().any(|p| p == "system:playback_1"));

    let dir = Arc::new(tempfile::tempdir().unwrap());
    let o = Options { volatile_secrets: true, ..Default::default() };
    let r = Rig { app: App::start(Paths::within(&dir.path().join("app")), o).unwrap(), dir };
    let audio = || r.state()["audio"].clone();

    // Le nom de la carte ne dépend pas du lancement : il peut être gardé dans les réglages.
    let cards = r.call(json!({ "op": "audioDevices" }));
    assert!(cards.as_array().unwrap().iter().any(|c| c["id"] == "jack:output"), "{cards}");
    r.call(json!({ "op": "settings", "patch": { "audio": { "output": "jack:output", "input": "jack:input" } } }));
    until("carte ouverte", 10.0, || audio()["mode"] == "real" && audio()["outputChannels"] == 4);

    let id = r.import(&[track(&r.path("m"), "Test.wav", 124.0, 90.0)])[0];
    r.load(0, id);
    r.deck_cmd(0, json!({ "t": "play" }));
    until("lecture", 3.0, || r.deck(0).playing);

    let mine = || ports().into_iter().filter(|p| p.contains("_out:out_")).collect::<Vec<_>>();
    let out = mine();
    assert_eq!(out.len(), 4, "{out:?}");
    let l = levels(&r, &out);
    assert!(l[0] > 0.02 && l[1] > 0.02, "salle muette : {l:?}");
    assert!(l[2] < 1e-4 && l[3] < 1e-4, "casque sans pré-écoute : {l:?}");
    r.deck_cmd(0, json!({ "t": "cue", "on": true }));
    std::thread::sleep(Duration::from_millis(200));
    let l = levels(&r, &out);
    assert!(l[2] > 0.02 && l[3] > 0.02, "casque muet : {l:?}");

    // Le casque rebranché sur l'entrée doit être entendu par le micro. Pas la salle : elle reçoit le micro.
    let input = ports().into_iter().find(|p| p.contains("_in:in_0")).expect("entrée ouverte");
    let _ = Command::new("jack_disconnect").args(["system:capture_1", &input]).output();
    assert!(Command::new("jack_connect").args([&out[2], &input]).status().unwrap().success());
    let mic =
        |on| r.call(json!({ "op": "engine", "cmds": [{ "target": "mixer", "cmd": { "t": "micOn", "on": on } }] }));
    mic(true);
    until("micro", 5.0, || r.st().mic_peak > 0.02);
    mic(false);

    // Carte débranchée : la musique continue sans elle, puis la retrouve.
    drop(server);
    until("carte perdue", 10.0, || audio()["mode"] == "lost");
    let at = r.deck(0).beat;
    until("lecture maintenue", 5.0, || r.deck(0).beat > at + 4.0);
    let _server = Jack::start().unwrap();
    until("carte retrouvée", 30.0, || audio()["mode"] == "real");
    let l = levels(&r, &mine());
    assert!(l[0] > 0.02, "salle muette après rebranchement : {l:?}");
    assert!(r.deck(0).playing);
}
