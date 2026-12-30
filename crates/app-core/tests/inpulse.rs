//! Inpulse 200 MK2 branché à l'application complète : ce que le contrôleur envoie, ce que le moteur joue, ce que le
//! contrôleur allume.

mod common;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use common::*;
use opendeck_hardware::Plug;
use serde_json::{Value, json};

const NAME: &str = "DJControl Inpulse 200 Mk2";

/// Contenu d'un événement de ce type.
fn event(text: &str, kind: &str, field: &str) -> Option<Value> {
    let mut v: Value = serde_json::from_str(text).unwrap();
    (v["type"] == kind).then(|| v[field].take())
}

struct Inpulse {
    plug: Plug,
    lights: HashMap<(u8, u8), u8>,
}

impl Inpulse {
    fn new(r: &Rig) -> Self {
        let plug = r.app.plug_controller(NAME).unwrap();
        until("contrôleur reconnu", 5.0, || {
            r.state()["hardware"]["devices"].as_array().is_some_and(|d| {
                d.iter().any(|x| x["profile"] == "Hercules DJControl Inpulse 200 MK2" && x["support"] == "builtin")
            })
        });
        Self { plug, lights: HashMap::new() }
    }
    fn tap(&self, status: u8, note: u8) {
        self.plug.send([status, note, 0x7F]);
        std::thread::sleep(Duration::from_millis(12));
        self.plug.send([status, note, 0]);
        std::thread::sleep(Duration::from_millis(12));
    }
    /// Une position sur 14 bits, comme le fait l'appareil.
    fn cc(&self, status: u8, number: u8, v: u8) {
        self.plug.send([status, number, v]);
        self.plug.send([status, number + 0x20, v]);
    }
    fn light(&mut self, status: u8, note: u8) -> u8 {
        for m in self.plug.received() {
            self.lights.insert((m[0], m[1]), m[2]);
        }
        self.lights.get(&(status, note)).copied().unwrap_or(0)
    }
    fn lit(&mut self, what: &str, status: u8, note: u8, on: bool) {
        until(what, 4.0, || (self.light(status, note) > 0) == on);
    }
}

#[test]
fn a_thousand_messages_per_second_reach_the_engine_untouched() {
    let r = Rig::new();
    let events = r.app.bus.subscribe();
    let c = Inpulse::new(&r);
    r.call(json!({ "op": "hwMonitor", "on": true }));
    let before = r.st();
    // Deux secondes à plus de mille messages par seconde, toutes les commandes en même temps.
    let start = Instant::now();
    let mut sent = 0u32;
    let mut late = Duration::ZERO;
    for ms in 0..2_000u32 {
        let v = if ms / 128 % 2 == 0 { ms % 128 } else { 127 - ms % 128 } as u8;
        match ms % 4 {
            0 => c.cc(0xB1, 0x00, v),
            1 => c.cc(0xB0, 0x00, v),
            2 => c.cc(0xB2, 0x08, v),
            _ => {
                c.plug.send([0xB1, 0x0A, 1]);
                c.plug.send([0xB2, 0x01, v]);
            }
        }
        sent += 2;
        if ms % 50 == 0 {
            // Le moteur suit le fader pendant la rafale, pas après.
            let t = Instant::now();
            c.cc(0xB2, 0x00, v);
            sent += 2;
            let want = v as f32 / 127.0;
            until("fader suivi en direct", 0.5, || (r.deck(1).fader - want).abs() < 0.01);
            late = late.max(t.elapsed());
        }
        let due = start + Duration::from_millis(ms as u64 + 1);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    let took = start.elapsed().as_secs_f64();
    println!("{sent} messages en {took:.2} s, retard maximal {late:?}");

    // Arrêt net sur des positions précises, à l'issue de trois sauts puis d'une chute en deux millisecondes.
    let knobs = [(0xB1, 0), (0xB2, 0), (0xB1, 1), (0xB2, 1), (0xB1, 2), (0xB2, 4), (0xB1, 5), (0xB1, 8), (0xB0, 0)];
    for v in [0, 64, 127] {
        knobs.iter().for_each(|(s, n)| c.cc(*s, *n, v));
        sent += 2 * knobs.len() as u32;
    }
    until("butée haute exacte", 1.0, || {
        let (st, a, b) = (r.st(), r.deck(0), r.deck(1));
        (a.fader, b.fader, a.color, b.color, a.trim_db, st.crossfader) == (1.0, 1.0, 1.0, 1.0, 12.0, 1.0)
            && a.eq[0] > 1.9
            && b.eq[2] > 1.9
            && (a.tempo - 0.9).abs() < 1e-6
    });
    for v in (0..=127).rev() {
        knobs.iter().for_each(|(s, n)| c.cc(*s, *n, v));
        sent += 2 * knobs.len() as u32;
    }
    until("butée basse exacte", 1.0, || {
        let (st, a, b) = (r.st(), r.deck(0), r.deck(1));
        (a.fader, b.fader, a.color, b.color, a.trim_db, st.crossfader) == (0.0, 0.0, -1.0, -1.0, -12.0, -1.0)
            && (a.eq[0], b.eq[2]) == (0.0, 0.0)
            && (a.tempo - 1.1).abs() < 1e-6
    });
    let after = r.st();
    assert_eq!(after.dropped_cmds, before.dropped_cmds, "aucun message perdu");

    // Le moniteur a tout compté, sans noyer l'interface.
    std::thread::sleep(Duration::from_millis(60));
    let (mut frames, mut last) = (0, None);
    for e in events.try_iter() {
        if let Some(frame) = event(&e, "monitor", "frame") {
            frames += 1;
            last = Some(frame);
        }
    }
    let last = last.expect("moniteur muet");
    assert_eq!(last["received"], sent);
    assert!(frames as f64 <= (took + 1.0) * 63.0, "{frames} images en {took:.1} s");
    c.cc(0xB0, 0, 127);
    let seen = wait("valeur brute et valeur appliquée côte à côte", 1.0, || {
        events.try_iter().filter_map(|e| event(&e, "monitor", "frame")).find_map(|f| {
            f["controls"].as_array().unwrap().iter().find(|c| c["action"] == "crossfader" && c["raw"] == 1.0).cloned()
        })
    });
    assert_eq!((&seen["dsp"], &seen["waiting"], &seen["device"]), (&json!(1.0), &json!(false), &json!(NAME)));
}

#[test]
fn takeover_modes_and_mouse_moves() {
    let r = Rig::new();
    let c = Inpulse::new(&r);
    let mode = |m: &str| {
        r.call(json!({ "op": "settings", "patch": { "controllers": { "takeover": m } } }));
        std::thread::sleep(Duration::from_millis(20));
    };
    let mouse = |v: f32| {
        r.deck_cmd(0, json!({ "t": "fader", "value": v }));
        until("souris", 1.0, || r.deck(0).fader == v);
    };
    let at = |v: f32| until("fader", 1.0, || (r.deck(0).fader - v).abs() < 0.01);
    // Par défaut le contrôleur a toujours raison.
    c.cc(0xB1, 0, 20);
    at(20.0 / 128.0);
    mouse(0.8);
    c.cc(0xB1, 0, 21);
    at(21.0 / 128.0);
    // Croisement : rien ne bouge avant de rejoindre la valeur affichée, même en un seul saut.
    mode("cross");
    mouse(0.8);
    c.cc(0xB1, 0, 60);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(r.deck(0).fader, 0.8);
    c.cc(0xB1, 0, 127);
    at(1.0);
    c.cc(0xB1, 0, 0);
    at(0.0);
    // Relatif : le geste s'ajoute à la valeur affichée.
    mode("relative");
    mouse(0.5);
    c.cc(0xB1, 0, 2);
    std::thread::sleep(Duration::from_millis(60));
    assert!((r.deck(0).fader - 0.5).abs() < 0.02, "{}", r.deck(0).fader);
    c.cc(0xB1, 0, 127);
    at(1.0);
}

#[test]
fn guide_arrows_pads_and_lights() {
    let r = Rig::new();
    let m = r.path("m");
    let ids = r.import(&[track(&m, "a.wav", 124.0, 60.0), track(&m, "b.wav", 126.0, 60.0)]);
    let events = r.app.bus.subscribe();
    let mut c = Inpulse::new(&r);
    c.lit("anneau du sélecteur", 0x90, 0x05, true);
    r.load(0, ids[0]);
    r.load(1, ids[1]);

    // Deck 1 en lecture : il mène. Le deck 2, plus rapide, doit ralentir ; à l'arrêt son bouton PLAY bat le temps.
    c.tap(0x91, 0x07);
    until("lecture", 2.0, || r.deck(0).playing);
    until("deck maître", 2.0, || r.deck(0).leader);
    for n in [0x1E, 0x23] {
        c.lit("deck 2 trop rapide", 0x92, n, true);
        c.lit("deck 1 maître", 0x91, n, false);
    }
    c.lit("PLAY clignote", 0x92, 0x07, true);
    c.lit("PLAY clignote", 0x92, 0x07, false);
    let g = |d: usize| {
        let mut last = None;
        wait("guide à l'écran", 1.0, || {
            for e in events.try_iter() {
                last = event(&e, "engine", "state").map(|s| s["guide"][d].clone()).or(last.take());
            }
            last.clone()
        })
    };
    assert_eq!(g(1)["tempo"], 1);
    assert!((g(1)["bpmDiff"].as_f64().unwrap() - 2.0).abs() < 0.2);

    // SYNC : tempo et temps calés, toutes les flèches s'éteignent.
    c.tap(0x92, 0x07);
    until("lecture", 2.0, || r.deck(1).playing);
    c.tap(0x92, 0x05);
    until("synchro", 3.0, || r.deck(1).sync > 0 && r.deck(1).phase.is_some_and(|p| p.abs() < 0.01));
    for n in [0x1C, 0x1D, 0x1E, 0x1F] {
        c.lit("calé", 0x92, n, false);
    }
    // Synchro coupée puis plateau retenu : en retard, la flèche gauche demande de pousser.
    c.tap(0x92, 0x05);
    until("synchro coupée", 2.0, || r.deck(1).sync == 0);
    c.tap(0x92, 0x03 + 0x06);
    r.deck_cmd(1, json!({ "t": "nudge", "beats": -0.2 }));
    c.lit("en retard", 0x92, 0x1C, true);
    // Bouton GUIDE du contrôleur : tout s'éteint et l'écran suit.
    c.tap(0x90, 0x01);
    until("guide coupé", 2.0, || r.state()["settings"]["controllers"]["guide"] == false);
    c.lit("flèche éteinte", 0x92, 0x1C, false);
    c.tap(0x90, 0x01);
    c.lit("flèche rallumée", 0x92, 0x1C, true);

    // SHIFT + SYNC : le deck 2 devient maître, l'anneau passe au rouge.
    c.tap(0x95, 0x05);
    until("maître imposé", 2.0, || r.deck(1).leader && !r.deck(0).leader);
    until("anneau rouge", 2.0, || c.light(0x90, 0x05) == 0x60);

    // Pads : hot cue posé, effet tenu puis lâché, sampler, stems sans séparation.
    c.tap(0x96, 0x02);
    until("hot cue 3", 2.0, || r.deck(0).hotcues[2].is_some());
    c.lit("pad allumé", 0x96, 0x02, true);
    c.plug.send([0x96, 0x21, 0x7F]);
    until("effet tenu", 2.0, || r.deck(0).pad_fx == 0b10);
    c.lit("pad d'effet allumé", 0x96, 0x21, true);
    // Relâché alors que Shift est tenu : même note, huit plus loin.
    c.plug.send([0x96, 0x29, 0]);
    until("effet lâché", 2.0, || r.deck(0).pad_fx == 0);
    c.tap(0x96, 0x10);
    until("séparation demandée", 5.0, || r.state()["decks"][0]["stems"]["state"] != "none");

    // Boucle de quatre temps, moitié, puis sortie.
    c.tap(0x91, 0x03);
    let long =
        wait("boucle", 2.0, || Some(r.deck(0)).filter(|d| d.loop_active).and_then(|d| Some(d.loop_out? - d.loop_in?)));
    assert!((long - 4.0 * 60.0 / 124.0).abs() < 0.02, "{long}");
    c.tap(0x91, 0x09);
    until("moitié", 2.0, || {
        r.deck(0).loop_out.zip(r.deck(0).loop_in).is_some_and(|(o, i)| (o - i - long / 2.0).abs() < 0.02)
    });
    c.tap(0x91, 0x03);
    until("sortie", 2.0, || !r.deck(0).loop_active);

    // Les volumes MASTER et casque restent ceux du contrôleur.
    let s = r.st();
    c.cc(0xB0, 0x03, 0);
    c.cc(0xB0, 0x04, 0);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!((r.st().master_db, r.st().phones_db), (s.master_db, s.phones_db));

    // Test d'un voyant : il s'allume et l'application n'y touche plus, puis tout revient.
    let lamp = |v: serde_json::Value| r.call(json!({ "op": "hwLamp", "device": NAME, "source": v, "value": 127 }));
    lamp(json!({ "type": "note", "channel": 0, "number": 3 }));
    c.lit("voyant essayé", 0x90, 0x03, true);
    lamp(json!(null));
    c.lit("voyant rendu", 0x90, 0x03, false);
}
