//! Console Mk2 simulée : chaque geste traverse le protocole réel et change l'état du moteur.

mod common;

use common::*;
use serde_json::{Value, json};

/// `1` vaut vrai en HID : le bouton Source, qui sert de Shift, n'existe pas dans le protocole MIDI.
struct Mk2<'a>(&'a Rig, bool);

impl Mk2<'_> {
    fn sim(&self, input: Value) {
        self.0.call(json!({ "op": "hwSim", "input": input }));
    }
    fn button(&self, id: &str, down: bool) {
        self.sim(json!({ "type": "button", "id": id, "down": down }));
    }
    fn tap(&self, id: &str) {
        self.button(id, true);
        std::thread::sleep(std::time::Duration::from_millis(15));
        self.button(id, false);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    fn shifted(&self, side: &str, id: &str) {
        self.button(&format!("{side}.source"), true);
        self.tap(id);
        self.button(&format!("{side}.source"), false);
    }
    fn abs(&self, id: &str, value: u8) {
        self.sim(json!({ "type": "absolute", "id": id, "value": value }));
    }
    fn turn(&self, id: &str, ticks: i32) {
        self.sim(json!({ "type": "relative", "id": id, "ticks": ticks }));
    }
}

fn drive(transport: &str) {
    let r = Rig::new();
    let m = r.path("m");
    let ids = r.import(&[track(&m, "a.wav", 124.0, 40.0), track(&m, "b.wav", 126.0, 40.0)]);
    r.load(0, ids[0]);
    r.load(1, ids[1]);
    let events = r.app.bus.subscribe();
    r.call(json!({ "op": "hwSimulator", "transport": transport }));
    until("console vue", 5.0, || r.state()["hardware"]["devices"].as_array().is_some_and(|d| !d.is_empty()));
    let c = Mk2(&r, transport == "hid");
    let near = |a: f32, b: f32| (a - b).abs() < 0.03;

    // Une fenêtre ouverte après coup retrouve les positions et les voyants.
    until("état du simulateur", 2.0, || r.call(json!({ "op": "hwSimState" }))["values"].is_object());

    for (side, d) in [("a", 0usize), ("b", 1)] {
        let id = |n: &str| format!("{side}.{n}");
        // Transport
        c.tap(&id("play"));
        until("lecture", 2.0, || r.deck(d).playing);
        c.tap(&id("play"));
        until("pause", 2.0, || !r.deck(d).playing);
        if c.1 {
            c.shifted(side, &id("cue"));
        } else {
            r.deck_cmd(d as u8, json!({ "t": "seek", "sec": 0.0 }));
        }
        until("retour au début", 2.0, || r.deck(d).position.abs() < 0.01);
        c.tap(&id("next"));
        until("saut de quatre temps", 2.0, || (r.deck(d).position - 4.0 * 60.0 / r.deck(d).bpm).abs() < 0.05);
        c.tap(&id("prev"));
        until("saut arrière", 2.0, || r.deck(d).position.abs() < 0.05);
        c.button(&id("cue"), true);
        until("CUE tenu", 2.0, || r.deck(d).playing);
        c.button(&id("cue"), false);
        until("CUE lâché", 2.0, || !r.deck(d).playing);

        // Tempo
        let k = r.deck(d).keylock;
        c.tap(&id("masterTempo"));
        until("Master Tempo", 2.0, || r.deck(d).keylock != k);
        c.turn(&id("pitch"), 20);
        until("pitch", 2.0, || r.deck(d).tempo > 1.005);
        if c.1 {
            c.shifted(side, &id("masterTempo"));
        } else {
            r.deck_cmd(d as u8, json!({ "t": "setTempo", "value": 0.0 }));
        }
        until("tempo remis à zéro", 2.0, || (r.deck(d).tempo - 1.0).abs() < 1e-6);
        c.tap(&id("play"));
        until("lecture", 2.0, || r.deck(d).playing);
        c.button(&id("bendUp"), true);
        until("pitch bend", 2.0, || r.deck(d).rate > 1.03);
        c.button(&id("bendUp"), false);
        until("fin du bend", 2.0, || (r.deck(d).rate - 1.0).abs() < 1e-3);
        c.button(&id("bendDown"), true);
        until("pitch bend bas", 2.0, || r.deck(d).rate < 0.97);
        c.button(&id("bendDown"), false);

        // Table de mixage, avec reprise en douceur : on part de la position réelle.
        for (n, band) in [("low", 0), ("mid", 1), ("high", 2)] {
            c.abs(&id(n), 120);
            c.abs(&id(n), 0);
            until(n, 2.0, || r.deck(d).eq[band] < 0.01);
            c.abs(&id(n), 128);
            until(n, 2.0, || near(r.deck(d).eq[band], 1.0));
        }
        c.abs(&id("volume"), 250);
        c.abs(&id("volume"), 128);
        until("volume", 2.0, || near(r.deck(d).fader, 0.5));
        c.abs(&id("volume"), 255);
        until("volume plein", 2.0, || near(r.deck(d).fader, 1.0));
        c.tap(&id("pfl"));
        until("pré-écoute", 2.0, || r.deck(d).pfl);

        // Boutons 1 à 3 dans chacun de leurs quatre modes
        c.tap(&id("btn2"));
        until("effet 2", 2.0, || r.state()["mirror"]["fx"][d][1]["on"] == true);
        c.tap(&id("btn2"));
        until("effet 2 coupé", 2.0, || r.state()["mirror"]["fx"][d][1]["on"] == false);
        c.tap(&id("mode"));
        c.tap(&id("btn1"));
        until("hot cue 1", 2.0, || r.deck(d).hotcues[0].is_some());
        until("hot cue en base", 2.0, || r.app.lib.cues(ids[d]).unwrap().len() == 1);
        c.tap(&id("mode"));
        c.tap(&id("btn1"));
        until("boucle", 2.0, || r.deck(d).loop_active);
        let len = r.deck(d).loop_out.unwrap() - r.deck(d).loop_in.unwrap();
        c.tap(&id("btn2"));
        until("boucle divisée", 2.0, || {
            let s = r.deck(d);
            (s.loop_out.unwrap() - s.loop_in.unwrap() - len / 2.0).abs() < 0.01
        });
        c.tap(&id("btn3"));
        c.tap(&id("btn1"));
        until("boucle quittée", 2.0, || !r.deck(d).loop_active);
        c.tap(&id("mode"));
        c.tap(&id("btn3"));
        until("grave coupé", 2.0, || r.deck(d).eq_kill == 1);
        c.tap(&id("btn3"));
        until("grave rétabli", 2.0, || r.deck(d).eq_kill == 0);

        // Vinyle : appui long, puis le plateau tient le disque
        c.button(&id("masterTempo"), true);
        std::thread::sleep(std::time::Duration::from_millis(500));
        c.button(&id("masterTempo"), false);
        let p = r.deck(d).position;
        for _ in 0..10 {
            c.turn(&id("jog"), -8);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        until("scratch", 1.0, || r.deck(d).scratching);
        until("retour arrière au scratch", 1.0, || r.deck(d).position < p);
        until("disque lâché", 2.0, || !r.deck(d).scratching && r.deck(d).playing);
    }

    c.tap("b.sync");
    until("synchro", 2.0, || r.deck(1).sync == 2);
    // `bpm` est le tempo entendu : il tient déjà compte de la vitesse.
    until("même tempo", 3.0, || {
        let (a, b) = (r.deck(0), r.deck(1));
        (a.bpm - b.bpm).abs() < 0.05 && (b.rate - 124.0 / 126.0).abs() < 0.002
    });
    c.abs("crossfader", 128);
    c.abs("crossfader", 0);
    until("crossfader à gauche", 2.0, || r.st().crossfader < -0.99);
    c.tap("split");
    until("split cue", 2.0, || r.st().split_cue);
    c.tap("mix");
    until("mix casque", 2.0, || near(r.st().phones_mix, 0.5));

    // Les voyants reviennent du moteur vers la console.
    until("voyant PLAY allumé", 3.0, || {
        events.try_iter().filter(|e| e.contains("\"type\":\"sim\"")).any(|e| {
            let v: Value = serde_json::from_str(&e).unwrap();
            v["state"]["leds"].as_object().is_some_and(|l| l.iter().any(|(k, on)| k.contains("play") && on == true))
        })
    });
    // Le joystick et LOAD parlent à l'interface.
    c.tap("a.load");
    if transport == "hid" {
        c.abs("joyY", 255);
    }
    let mut seen = vec![];
    until("gestes d'interface", 3.0, || {
        for e in events.try_iter().filter(|e| e.contains("\"type\":\"ui\"")) {
            seen.push(serde_json::from_str::<Value>(&e).unwrap()["action"].as_str().unwrap().to_string());
        }
        seen.iter().any(|a| a == "load") && (transport != "hid" || seen.iter().any(|a| a == "browse"))
    });
    r.call(json!({ "op": "hwSimulator", "transport": null }));
    until("console retirée", 5.0, || {
        !r.state()["hardware"]["devices"].as_array().unwrap().iter().any(|d| d["connected"] == true)
    });
}

#[test]
fn every_gesture_reaches_the_engine_over_hid() {
    drive("hid");
}

#[test]
fn every_gesture_reaches_the_engine_over_midi() {
    drive("midi");
}
