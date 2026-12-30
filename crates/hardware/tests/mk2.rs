//! Le Mk2 simulé doit couvrir chaque contrôle, en HID et en MIDI, voyants compris.

use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use opendeck_hardware::hub::{SimTransport, Support};
use opendeck_hardware::mapping::{Binding, Curve, Kind, Led, Mapper, MidiMsg, Source};
use opendeck_hardware::mk2::*;
use opendeck_hardware::*;

/// Réglages de l'application, tous au même endroit sauf ceux que le test déplace.
#[derive(Default)]
struct Knobs(Vec<(Action, f32)>);

impl Targets for Knobs {
    fn target(&self, a: Action) -> Option<f32> {
        self.0.iter().find(|x| x.0 == a).map(|x| x.1)
    }
}

struct Rig {
    knobs: Knobs,
    sim: Mk2Sim,
    dec: Decoder,
    drv: Mk2Driver,
    view: AppView,
    now: u64,
    midi: bool,
}

impl Rig {
    fn new(midi: bool) -> Self {
        let mut r = Self {
            knobs: Knobs::default(),
            sim: Mk2Sim::new(),
            dec: Decoder::default(),
            drv: Mk2Driver::new(Mk2Config { jog_inertia: 0.0, ..Default::default() }),
            view: AppView::default(),
            now: 1_000,
            midi,
        };
        if !midi {
            let rep = r.sim.report().to_vec();
            r.dec.hid(&rep);
        }
        r
    }

    fn put(&mut self, i: SimInput) -> Vec<ActionEvent> {
        let (hid, m) = self.sim.input(&i).unwrap();
        self.now += 60;
        let ev: Vec<Mk2Event> = if self.midi {
            m.and_then(|m| self.dec.midi(MidiMsg::parse(&m).unwrap())).into_iter().collect()
        } else {
            self.dec.hid(&hid)
        };
        ev.iter().flat_map(|e| self.drv.event(e, self.now, &self.knobs)).collect()
    }

    fn press(&mut self, id: &str) -> Vec<ActionEvent> {
        self.put(SimInput::Button { id: id.into(), down: true })
    }
    fn release(&mut self, id: &str) -> Vec<ActionEvent> {
        self.put(SimInput::Button { id: id.into(), down: false })
    }
    fn tap(&mut self, id: &str) -> Vec<ActionEvent> {
        let mut v = self.press(id);
        v.extend(self.release(id));
        v
    }
    fn tick(&mut self, ms: u64) -> Vec<ActionEvent> {
        self.now += ms;
        self.drv.tick(self.now)
    }
}

fn p(a: Action) -> ActionEvent {
    ActionEvent::press(a)
}

#[test]
fn every_control_produces_an_action_on_both_transports() {
    for midi in [false, true] {
        let mut r = Rig::new(midi);
        let mut silent = BTreeSet::new();
        for c in &layout().controls {
            if midi && c.midi.is_none() {
                continue;
            }
            let id = c.id.clone();
            let mut ev = match c.kind {
                ControlKind::Button => r.tap(&id),
                ControlKind::Absolute => {
                    (0..=255).step_by(5).flat_map(|v| r.put(SimInput::Absolute { id: id.clone(), value: v })).collect()
                }
                ControlKind::Relative => r.put(SimInput::Relative { id: id.clone(), ticks: 3 }),
            };
            ev.extend(r.tick(20));
            if ev.is_empty() {
                silent.insert(id);
            }
        }
        // Mode et Source changent l'état interne ; ils sont vérifiés plus bas.
        let want: BTreeSet<String> = ["a.mode", "b.mode"]
            .into_iter()
            .chain(["a.source", "b.source"].into_iter().filter(|_| !midi))
            .map(String::from)
            .collect();
        assert_eq!(silent, want, "midi={midi}");
    }
}

#[test]
fn buttons_follow_mode_shift_and_layer() {
    let mut r = Rig::new(false);
    use Action::*;
    assert_eq!(r.press("a.play"), [p(Play { deck: 0 })]);
    assert_eq!(r.release("a.play"), [ActionEvent::new(Play { deck: 0 }, Value::Release)]);
    assert_eq!(r.press("b.btn2")[0], p(FxToggle { deck: 1, slot: 1 }));
    r.release("b.btn2");
    r.tap("b.mode");
    assert_eq!(r.drv.mode(1), ButtonMode::Cue);
    assert_eq!(r.press("b.btn3")[0], p(Hotcue { deck: 1, index: 2 }));
    // Changer de mode bouton enfoncé : le relâchement concerne toujours le hot cue.
    r.tap("b.mode");
    assert_eq!(r.release("b.btn3"), [ActionEvent::new(Hotcue { deck: 1, index: 2 }, Value::Release)]);
    assert_eq!(r.press("b.btn1")[0], p(LoopAuto { deck: 1, beats: 4.0 }));
    r.release("b.btn1");
    r.tap("b.mode");
    assert_eq!(r.press("b.btn1")[0], p(EqKill { deck: 1, band: 2 }));
    r.release("b.btn1");
    // Source maintenu = Shift ; Shift + Mode = deck 3/4.
    r.press("a.source");
    assert_eq!(r.press("a.cue")[0], p(ToStart { deck: 0 }));
    r.release("a.cue");
    r.tap("a.mode");
    r.release("a.source");
    assert_eq!(r.press("a.play")[0], p(Play { deck: 2 }));
    assert_eq!(r.drv.mode(0), ButtonMode::Fx);
}

#[test]
fn jog_bends_or_scratches_and_ignores_bounces() {
    let mut r = Rig::new(false);
    let jog = |r: &mut Rig, t: i32| r.put(SimInput::Relative { id: "a.jog".into(), ticks: t });
    assert!(jog(&mut r, 8).is_empty(), "le bend passe par l'inertie");
    let ev = r.tick(5);
    assert_eq!(ev, [ActionEvent::new(Action::Jog { deck: 0 }, Value::Rel(8.0 / 128.0))]);
    // Appui long sur MASTER TEMPO : mode vinyle, sans basculer le keylock.
    r.press("a.masterTempo");
    assert_eq!(r.tick(450), [p(Action::ScratchMode { deck: 0 })]);
    assert!(r.release("a.masterTempo").is_empty());
    assert_eq!(
        jog(&mut r, 4),
        [p(Action::ScratchTouch { deck: 0 }), ActionEvent::new(Action::Scratch { deck: 0 }, Value::Rel(4.0 / 128.0))]
    );
    assert_eq!(jog(&mut r, -4), [ActionEvent::new(Action::Scratch { deck: 0 }, Value::Rel(-4.0 / 128.0))]);
    assert!(r.tick(50).is_empty());
    assert_eq!(r.tick(100), [ActionEvent::new(Action::ScratchTouch { deck: 0 }, Value::Release)]);
    // Rebond : un cran inverse isolé et rapproché est effacé, deux crans inverses passent.
    let ev = |r: &mut Rig, t: i32, dt: u64| {
        r.now += dt;
        r.drv.event(&Mk2Event::Relative { id: "a.jog", ticks: t }, r.now, &r.knobs)
    };
    ev(&mut r, 1, 200);
    assert!(ev(&mut r, -1, 5).is_empty());
    let sum: f32 =
        ev(&mut r, 1, 5).iter().filter_map(|e| if let Value::Rel(v) = e.value { Some(v) } else { None }).sum();
    assert!((sum - 1.0 / 128.0).abs() < 1e-6);
    assert!(ev(&mut r, -1, 5).is_empty());
    let sum: f32 =
        ev(&mut r, -1, 5).iter().filter_map(|e| if let Value::Rel(v) = e.value { Some(v) } else { None }).sum();
    assert!((sum + 2.0 / 128.0).abs() < 1e-6);
}

#[test]
fn encoders_wrap_and_first_report_is_only_a_reference() {
    let mut d = Decoder::default();
    let mut s = Mk2Sim::new();
    let i = |t| SimInput::Relative { id: "b.jog".into(), ticks: t };
    s.input(&i(-3)).unwrap();
    let first = d.hid(s.report());
    assert!(!first.iter().any(|e| matches!(e, Mk2Event::Relative { .. })), "pas de saut au branchement");
    assert_eq!(first.iter().filter(|e| matches!(e, Mk2Event::Absolute { .. })).count(), 11, "positions initiales");
    for t in [5, -7, 60, -60] {
        let (r, _) = s.input(&i(t)).unwrap();
        assert_eq!(d.hid(&r), [Mk2Event::Relative { id: "b.jog", ticks: t }]);
    }
    for junk in [&[][..], &[1], &[2; 21], &[1; 20]] {
        assert!(d.hid(junk).is_empty());
    }
}

#[test]
fn soft_takeover_prevents_jumps() {
    let mut r = Rig::new(false);
    r.drv.takeover = TakeoverMode::Cross;
    let fader = Action::Fader { deck: 2 };
    r.knobs.0 = vec![(fader, 0.2)];
    // Passage au deck 3 : le fader physique est à fond, le deck 3 est à 20 %.
    r.press("a.source");
    r.tap("a.mode");
    r.release("a.source");
    let vol = |r: &mut Rig, v: u8| r.put(SimInput::Absolute { id: "a.volume".into(), value: v });
    assert!(vol(&mut r, 240).is_empty() && vol(&mut r, 120).is_empty());
    let ev = vol(&mut r, 50);
    assert_eq!(ev[0].action, Action::Fader { deck: 2 });
    r.knobs.0 = vec![(fader, 50.0 / 255.0)];
    assert!(!vol(&mut r, 70).is_empty(), "une fois accroché, il suit");
}

#[test]
fn leds_round_trip_on_both_transports() {
    let mut r = Rig::new(false);
    r.view.decks[0] =
        DeckView { loaded: true, playing: true, sync: true, keylock: true, kills: 0b001, ..r.view.decks[0] };
    r.view.decks[1] = DeckView { loaded: true, at_cue: true, ..r.view.decks[1] };
    let l = r.drv.leds(&r.view);
    let ids: Vec<_> = l.0.iter().copied().collect();
    assert_eq!(ids, ["a.btn1", "a.masterTempo", "a.play", "a.sync", "b.btn1", "b.cue", "b.playBlink"]);
    assert_eq!(LedState::from_hid(&l.to_hid()), l);
    assert_eq!(l.to_hid(), [0, 0x04 | 0x01 | 0x08 | 0x20, 0x01 | 0x10, 0x01]);
    let mut s = Mk2Sim::new();
    l.midi_diff(None).into_iter().for_each(|m| s.led_midi(m));
    assert_eq!(*s.leds(), l);
    for _ in 0..3 {
        r.tap("a.mode");
    }
    let k = r.drv.leds(&r.view);
    assert!(k.0.contains("a.btn1") && k.0.contains("a.btn2") && !k.0.contains("a.btn3"), "grave coupé = voyant éteint");
    assert_eq!(k.midi_diff(Some(&l)).len(), 1);
}

fn wait<T>(rx: &Receiver<HwEvent>, mut f: impl FnMut(HwEvent) -> Option<T>) -> T {
    loop {
        if let Some(v) = f(rx.recv_timeout(Duration::from_secs(3)).expect("rien reçu en 3 s")) {
            return v;
        }
    }
}

#[test]
fn hub_drives_the_simulator_end_to_end() {
    for t in [SimTransport::Hid, SimTransport::Midi] {
        let (tx, rx) = channel();
        let hub = Hub::start(std::sync::Arc::new(()), move |e| {
            let _ = tx.send(e);
        })
        .unwrap();
        hub.send(HubCmd::Simulator(Some(t)));
        // La première liste peut précéder la console : sans accès aux ports, elle est publiée dès le départ, vide.
        let ready =
            |d: Vec<_>| d.iter().any(|d: &DeviceStatus| d.transport == "simulator" && d.support == Support::Driver);
        wait(&rx, |e| if let HwEvent::Devices(d) = e { ready(d).then_some(()) } else { None });
        hub.send(HubCmd::Sim(SimInput::Button { id: "b.cue".into(), down: true }));
        let a = wait(&rx, |e| if let HwEvent::Action(a) = e { (a.value == Value::Press).then_some(a) } else { None });
        assert_eq!(a, p(Action::Cue { deck: 1 }));
        let mut v = AppView::default();
        v.decks[1].playing = true;
        hub.send(HubCmd::View(Box::new(v)));
        wait(&rx, |e| if let HwEvent::Sim(s) = e { s.leds["b.play"].then_some(()) } else { None });
        // Pendant le test de la console, les octets passent mais rien n'agit.
        hub.send(HubCmd::Monitor(true));
        hub.send(HubCmd::Quiet(true));
        hub.send(HubCmd::Sim(SimInput::Button { id: "b.play".into(), down: true }));
        hub.send(HubCmd::Sim(SimInput::Button { id: "b.play".into(), down: false }));
        let mut raw = 0;
        let end = std::time::Instant::now() + Duration::from_millis(200);
        while std::time::Instant::now() < end {
            let Ok(e) = rx.recv_timeout(Duration::from_millis(50)) else { continue };
            assert!(!matches!(e, HwEvent::Action(_)), "{e:?}");
            raw += if let HwEvent::Monitor(m) = e { m.lines.len() } else { 0 };
        }
        assert!(raw >= 2, "{raw}");
        hub.send(HubCmd::Quiet(false));
        // Un geste inconnu ou incohérent n'arrête pas le fil.
        hub.send(HubCmd::Sim(SimInput::Absolute { id: "b.cue".into(), value: 3 }));
        hub.send(HubCmd::Sim(SimInput::Button { id: "inconnu".into(), down: true }));
        hub.send(HubCmd::Sim(SimInput::Button { id: "a.play".into(), down: true }));
        wait(&rx, |e| if let HwEvent::Action(a) = e { (a == p(Action::Play { deck: 0 })).then_some(()) } else { None });
    }
}

#[test]
fn declarative_profiles_curves_shift_and_leds() {
    let cc = |n| Source::Cc { channel: 0, number: n };
    let prof = Profile {
        usb: None,
        name: "Test".into(),
        ports: vec!["mini kontrol".into()],
        shift: Some(Source::Note { channel: 0, number: 99 }),
        bindings: vec![
            Binding {
                source: Source::Note { channel: 0, number: 1 },
                kind: Kind::Button { invert: false },
                action: Action::Play { deck: 0 },
                shift: Some(false),
            },
            Binding {
                source: Source::Note { channel: 0, number: 1 },
                kind: Kind::Button { invert: false },
                action: Action::Censor { deck: 0 },
                shift: Some(true),
            },
            Binding {
                source: cc(7),
                kind: Kind::Absolute { curve: Curve::Slow, invert: true, takeover: None },
                action: Action::Fader { deck: 0 },
                shift: None,
            },
            Binding {
                source: Source::Cc14 { channel: 0, number: 8 },
                kind: Kind::Absolute { curve: Curve::Linear, invert: false, takeover: None },
                action: Action::Tempo { deck: 0 },
                shift: None,
            },
            Binding {
                source: cc(20),
                kind: Kind::Relative { encoder: Default::default(), step: 1.0 },
                action: Action::BrowseY,
                shift: None,
            },
        ],
        leds: vec![Led {
            action: Action::Play { deck: 0 },
            target: Source::Note { channel: 0, number: 1 },
            on: 127,
            off: 1,
        }],
        layers: vec![],
        same_pad: vec![],
        init: vec![],
        script: None,
    };
    let json = serde_json::to_string(&prof).unwrap();
    assert_eq!(Profile::parse(&json).unwrap(), prof);
    assert!(prof.matches("Korg Mini Kontrol 28:0") && !prof.matches("Autre"));
    let mut m = Mapper::new(prof);
    let v = AppView::default();
    let mut go = |s, a, b| m.midi(MidiMsg::parse(&[s, a, b]).unwrap(), &());
    assert_eq!(go(0x90, 1, 100), [p(Action::Play { deck: 0 })]);
    go(0x90, 99, 127);
    assert_eq!(go(0x90, 1, 100), [p(Action::Censor { deck: 0 })]);
    go(0x80, 99, 0);
    assert_eq!(go(0xB0, 7, 0)[0].value, Value::Abs(1.0));
    assert_eq!(go(0xB0, 7, 127)[0].value, Value::Abs(0.0));
    // Le poids fort agit seul, l'autre moitié affine.
    assert_eq!(go(0xB0, 8, 64)[0].value, Value::Abs(0.5));
    let Value::Abs(x) = go(0xB0, 40, 127)[0].value else { panic!() };
    assert!(x > 0.5 && x < 0.508, "{x}");
    assert_eq!(go(0xB0, 20, 126)[0].value, Value::Rel(-2.0));
    std::thread::sleep(Duration::from_millis(16));
    assert_eq!(m.leds(&v), [[0x90, 1, 1]]);
    assert!(m.leds(&v).is_empty());
    for bad in [
        "{",
        r#"{"bindings":[{"source":{"type":"cc","channel":0,"number":1},"kind":{"type":"relative","step":1e30},"action":"play","deck":0}]}"#,
        r#"{"script":"fn x(){}"}"#,
    ] {
        assert!(Profile::parse(bad).is_err(), "{bad}");
    }
}
