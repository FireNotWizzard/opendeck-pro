//! Rafales : le contrôleur envoie bien plus vite que l'écran ne se dessine, rien ne doit se perdre.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use opendeck_hardware::{
    Action, Hub, HubCmd, HwEvent, InputPrefs, TakeoverMode, Targets, Value, builtin,
    mapping::{Mapper, MidiMsg},
};

const PORT: &str = "DJControl Inpulse 200 Mk2";

/// Le moteur : la dernière valeur reçue par chaque réglage.
#[derive(Default)]
struct Engine {
    knobs: [AtomicU32; 32],
    moves: AtomicUsize,
    jogs: AtomicUsize,
}

impl Engine {
    fn slot(a: Action) -> Option<usize> {
        let deck = |d: u8, n: usize| Some(1 + n + d as usize * 8);
        match a {
            Action::Crossfader => Some(0),
            Action::Fader { deck: d } => deck(d, 0),
            Action::Filter { deck: d } => deck(d, 1),
            Action::Eq { deck: d, band } => deck(d, 2 + band as usize),
            Action::Trim { deck: d } => deck(d, 5),
            Action::Tempo { deck: d } => deck(d, 6),
            _ => None,
        }
    }
    fn get(&self, a: Action) -> f32 {
        f32::from_bits(self.knobs[Self::slot(a).unwrap()].load(Relaxed))
    }
    fn apply(&self, a: Action, v: Value) {
        match v {
            Value::Abs(x) => {
                self.knobs[Self::slot(a).unwrap()].store(x.to_bits(), Relaxed);
                self.moves.fetch_add(1, Relaxed);
            }
            Value::Rel(_) => {
                self.jogs.fetch_add(1, Relaxed);
            }
            _ => {}
        }
    }
}

struct Knobs(Arc<Engine>);
impl Targets for Knobs {
    fn target(&self, a: Action) -> Option<f32> {
        Engine::slot(a).map(|_| self.0.get(a))
    }
}

/// Toutes les commandes continues d'un deck : adresse, réglage, sens.
fn controls() -> Vec<(u8, u8, Action, bool)> {
    let mut all = vec![(0xB0, 0, Action::Crossfader, false)];
    for deck in 0..2 {
        for (n, a, inv) in [
            (0, Action::Fader { deck }, false),
            (1, Action::Filter { deck }, false),
            (2, Action::Eq { deck, band: 0 }, false),
            (4, Action::Eq { deck, band: 2 }, false),
            (5, Action::Trim { deck }, false),
            (8, Action::Tempo { deck }, true),
        ] {
            all.push((0xB1 + deck, n, a, inv));
        }
    }
    all
}

fn wait(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < end, "attente trop longue");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_storm_from_every_control_loses_nothing() {
    for mode in [TakeoverMode::Jump, TakeoverMode::Cross, TakeoverMode::Relative] {
        let engine = Arc::new(Engine::default());
        let (seen, shown) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (e, s, f) = (engine.clone(), seen.clone(), shown.clone());
        let hub = Hub::start(Arc::new(Knobs(engine.clone())), move |ev| match ev {
            HwEvent::Action(a) => e.apply(a.action, a.value),
            HwEvent::Monitor(m) => {
                s.store(m.received as usize, Relaxed);
                f.fetch_add(1, Relaxed);
            }
            _ => {}
        })
        .unwrap();
        hub.send(HubCmd::Prefs(InputPrefs { takeover: mode, ..InputPrefs::default() }));
        hub.send(HubCmd::Monitor(true));
        let plug = hub.plug(PORT);
        let push = |b| plug.send(b);
        let mut sent = 0;
        let started = Instant::now();
        // Chaque commande balaye toute sa course dix fois, toutes en même temps, molettes comprises.
        for round in 0..10u8 {
            for step in 0..64u8 {
                let v = if round % 2 == 0 { step * 2 } else { 126 - step * 2 };
                for (st, n, ..) in controls() {
                    push([st, n, v]);
                    push([st, n + 0x20, v]);
                    sent += 2;
                }
                push([0xB1, 0x0A, 1]);
                push([0xB2, 0x0A, 127]);
                sent += 2;
            }
        }
        for (st, n, ..) in controls() {
            push([st, n, 0]);
            push([st, n + 0x20, 0]);
            push([st, n, 127]);
            push([st, n + 0x20, 127]);
            sent += 4;
        }
        wait(|| seen.load(Relaxed) == sent);
        let took = started.elapsed();
        assert!(took < Duration::from_secs(2), "{sent} messages en {took:?}");
        assert_eq!(engine.jogs.load(Relaxed), 1280, "{mode:?} : un cran de molette perdu");
        for (_, _, a, inv) in controls() {
            assert_eq!(engine.get(a), if inv { 0.0 } else { 1.0 }, "{mode:?} {a:?}");
        }
        // L'écran, lui, ne reçoit qu'un résumé toutes les 16 ms.
        assert!(shown.load(Relaxed) as u128 <= took.as_millis() / 16 + 4);
    }
}

#[test]
fn full_travel_in_three_jumps_or_two_milliseconds() {
    for mode in [TakeoverMode::Jump, TakeoverMode::Cross, TakeoverMode::Relative] {
        for at in [0.0f32, 0.13, 0.5, 0.97, 1.0] {
            for (st, n, a, inv) in controls() {
                let engine = Arc::new(Engine::default());
                let knobs = Knobs(engine.clone());
                let mut m = Mapper::new(builtin::find(PORT).unwrap().profile.clone());
                m.prefs.takeover = mode;
                engine.apply(a, Value::Abs(at));
                let mut go = |v: u8| {
                    for (n, v) in [(n, v), (n + 0x20, v)] {
                        for e in m.midi(MidiMsg::parse(&[st, n, v]).unwrap(), &knobs) {
                            assert_eq!(e.action, a);
                            engine.apply(e.action, e.value);
                        }
                    }
                };
                let end = |top: bool| if top != inv { 1.0 } else { 0.0 };
                for v in [0, 71, 127] {
                    go(v);
                }
                assert_eq!(engine.get(a), end(true), "{mode:?} {a:?} depuis {at}");
                for v in (0..=127).rev() {
                    go(v);
                }
                assert_eq!(engine.get(a), end(false), "{mode:?} {a:?} depuis {at}");
            }
        }
    }
}
