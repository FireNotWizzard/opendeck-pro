//! Tests d'intégration du moteur complet, en temps simulé.

use std::sync::Arc;

use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::commands::*;
use opendeck_engine::deck::{FlipSeq, LoadedTrack, RtEvent};
use opendeck_engine::direct::{NUM_PARAMS, Param};
use opendeck_engine::engine::Msg;
use opendeck_engine::grid::BeatGrid;
use opendeck_engine::stemset::StemSet;
use opendeck_engine::synth::groove;
use opendeck_engine::{Engine, EngineHandle, Frame};

const SR: u32 = 48_000;

struct Rig {
    e: Engine,
    h: EngineHandle,
    out: Vec<f32>,
}

impl Rig {
    fn new() -> Self {
        let (e, h) = EngineHandle::new(SR);
        Self { e, h, out: Vec::new() }
    }

    fn track(bpm: f64, secs: f64, offset: f64) -> LoadedTrack {
        LoadedTrack {
            load_id: 0,
            audio: Arc::new(TrackBuffer::from_frames(SR, &groove(bpm, secs, SR, offset, Some(&[220.0, 330.0])))),
            grid: Some(Arc::new(BeatGrid::constant(offset, bpm))),
            stems: None,
            gain_db: 0.0,
            cue_sec: 0.0,
            hotcues: [None; opendeck_engine::NUM_HOTCUES],
        }
    }

    fn load(&mut self, deck: usize, bpm: f64) {
        self.h.load(deck, Self::track(bpm, 60.0, 0.0));
        self.run(0.01);
    }

    /// Fait avancer le moteur de `secs` et renvoie les sorties 1/2.
    fn run(&mut self, secs: f64) -> Vec<Frame> {
        let mut n = (secs * SR as f64) as usize;
        let mut v = Vec::with_capacity(n);
        while n > 0 {
            let k = n.min(256);
            self.out.resize(k * 4, 0.0);
            self.e.process(&mut self.out, 4);
            v.extend(self.out.chunks(4).map(|c| [c[0], c[1]]));
            n -= k;
        }
        v
    }

    fn d(&mut self, deck: usize, c: DeckCmd) {
        assert!(self.h.deck(deck, c));
    }

    fn pos(&self, deck: usize) -> f64 {
        self.h.state().decks[deck].position
    }
}

fn rms(f: &[Frame]) -> f32 {
    (f.iter().map(|x| x[0] * x[0] + x[1] * x[1]).sum::<f32>() / (2 * f.len().max(1)) as f32).sqrt()
}

/// Plus grand saut entre deux échantillons successifs, rapporté au maximum toléré par le contenu.
fn max_step(f: &[Frame]) -> f32 {
    f.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max)
}

#[test]
fn transport_play_pause_cue() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.d(0, DeckCmd::SetQuantize { on: false });
    r.d(0, DeckCmd::Play);
    let y = r.run(1.0);
    assert!(rms(&y) > 0.05);
    assert!((r.pos(0) - 1.0).abs() < 0.01, "{}", r.pos(0));
    r.d(0, DeckCmd::Pause);
    r.run(0.05);
    let p = r.pos(0);
    assert!(rms(&r.run(0.5)) < 1e-6);
    assert_eq!(r.pos(0), p);
    // En pause : CUE pose le point, puis maintien = écoute, relâche = retour.
    r.d(0, DeckCmd::CueDown);
    r.d(0, DeckCmd::CueUp);
    r.run(0.01);
    assert!((r.h.state().decks[0].cue_point - p).abs() < 1e-6);
    r.d(0, DeckCmd::CueDown);
    assert!(rms(&r.run(0.5)) > 0.03);
    r.d(0, DeckCmd::CueUp);
    r.run(0.05);
    assert!((r.pos(0) - p).abs() < 0.005, "{} / {p}", r.pos(0));
    assert!(!r.h.state().decks[0].playing);
    // En lecture : CUE revient au point et s'arrête.
    r.d(0, DeckCmd::Play);
    r.run(1.0);
    r.d(0, DeckCmd::CueDown);
    r.run(0.05);
    assert!((r.pos(0) - p).abs() < 0.005, "{} / {p}", r.pos(0));
}

#[test]
fn tempo_changes_speed_with_and_without_keylock() {
    for keylock in [false, true] {
        for t in [-0.5, -0.08, 0.06, 0.16, 1.0] {
            let mut r = Rig::new();
            r.load(0, 120.0);
            r.d(0, DeckCmd::SetKeylock { on: keylock });
            r.d(0, DeckCmd::SetTempo { value: t });
            r.d(0, DeckCmd::Play);
            let y = r.run(4.0);
            let want = 4.0 * (1.0 + t);
            assert!((r.pos(0) - want).abs() < 0.01, "keylock={keylock} t={t} pos={} voulu={want}", r.pos(0));
            assert!(rms(&y) > 0.04);
            assert!((r.h.state().decks[0].bpm - 120.0 * (1.0 + t)).abs() < 1e-6);
            assert_eq!(r.h.state().decks[0].stretching, keylock);
        }
    }
}

/// Décalage (en ms) qui aligne le mieux l'énergie de deux signaux.
fn best_lag_ms(a: &[Frame], b: &[Frame]) -> f64 {
    // Enveloppe d'énergie à 4 kHz.
    let env = |y: &[Frame]| -> Vec<f64> {
        y.chunks(12).map(|c| c.iter().map(|f| (f[0] * f[0]) as f64).sum::<f64>().sqrt()).collect()
    };
    let (a, b) = (env(a), env(b));
    let score =
        |lag: i64| -> f64 { (200..a.len() as i64 - 200).map(|i| a[i as usize] * b[(i + lag) as usize]).sum::<f64>() };
    let best = (-200..=200).max_by(|x, y| score(*x).total_cmp(&score(*y))).unwrap();
    best as f64 * 0.25
}

#[test]
fn keylock_output_stays_on_the_beat() {
    for tempo in [-0.2, -0.05, 0.08, 0.3] {
        let take = |keylock: bool| {
            let mut r = Rig::new();
            r.h.load(0, Rig::track(120.0, 60.0, 0.0));
            r.d(0, DeckCmd::SetTempo { value: tempo });
            r.d(0, DeckCmd::SetKeylock { on: keylock });
            r.d(0, DeckCmd::Play);
            r.run(12.0)
        };
        let (direct, stretched) = (take(false), take(true));
        for sec in [0, 4, 8] {
            let w = sec * SR as usize..(sec + 4) * SR as usize;
            let lag = best_lag_ms(&direct[w.clone()], &stretched[w]);
            assert!(lag.abs() <= 3.0, "tempo {tempo}, t={sec}s : décalage {lag} ms");
        }
    }
}

#[test]
fn smart_sync_locks_tempo_and_phase_and_holds() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.load(1, 128.0);
    r.d(0, DeckCmd::Play);
    r.run(2.13);
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.d(1, DeckCmd::Play);
    r.run(3.0);
    let check = |r: &Rig, what: &str| {
        let s = r.h.state();
        assert!((s.decks[1].bpm - s.decks[0].bpm).abs() < 0.01, "{what}: {} / {}", s.decks[1].bpm, s.decks[0].bpm);
        let d = s.decks[0].beat - s.decks[1].beat;
        let err = (d - d.round()).abs();
        assert!(err < 0.01, "{what}: décalage de {err:.4} temps");
    };
    check(&r, "départ");
    let d = r.h.state().decks[0].beat - r.h.state().decks[1].beat;
    assert!((d / 4.0 - (d / 4.0).round()).abs() < 0.01, "premiers temps non alignés ({d})");
    // Le maître accélère : l'esclave suit sans décrocher.
    r.d(0, DeckCmd::SetTempo { value: 0.05 });
    r.run(3.0);
    check(&r, "après changement de tempo");
    r.d(0, DeckCmd::SetTempo { value: -0.03 });
    r.run(20.0);
    check(&r, "après 20 s");
    // Quitter la synchro ne doit pas provoquer de saut de tempo.
    let before = r.h.state().decks[1].tempo;
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Off });
    r.run(0.05);
    assert!((r.h.state().decks[1].tempo - before).abs() < 1e-9);
}

#[test]
fn simple_sync_matches_half_and_double_time() {
    for (a, b, want) in [(140.0, 70.0, 70.0), (87.0, 174.0, 174.0), (128.0, 126.0, 128.0)] {
        let mut r = Rig::new();
        r.load(0, a);
        r.load(1, b);
        r.d(0, DeckCmd::Play);
        r.d(1, DeckCmd::SetSync { mode: SyncMode::Simple });
        r.d(1, DeckCmd::Play);
        r.run(0.5);
        assert!((r.h.state().decks[1].bpm - want).abs() < 0.01, "{a}/{b} -> {}", r.h.state().decks[1].bpm);
    }
}

#[test]
fn loops_are_sample_accurate_and_click_free() {
    for keylock in [false, true] {
        let mut r = Rig::new();
        r.load(0, 120.0);
        if keylock {
            r.d(0, DeckCmd::SetTempo { value: 0.05 });
        }
        r.d(0, DeckCmd::Play);
        let free = max_step(&r.run(4.0));
        r.d(0, DeckCmd::AutoLoop { beats: 4.0 });
        r.run(0.02);
        let s = r.h.state().decks[0].clone();
        assert!(s.loop_active);
        let (a, b) = (s.loop_in.unwrap(), s.loop_out.unwrap());
        assert!((b - a - 2.0).abs() < 1e-6);
        assert!((a * 2.0 - (a * 2.0).round()).abs() < 1e-6, "début de boucle calé sur un temps");
        let mut y = Vec::new();
        for _ in 0..60 {
            y.extend(r.run(0.1));
            let p = r.pos(0);
            assert!(p >= a - 0.3 && p < b, "{p} hors de [{a}, {b}]");
        }
        assert!(max_step(&y) < free * 1.35, "clic de boucle : {} contre {free}", max_step(&y));
        r.d(0, DeckCmd::LoopScale { factor: 0.5 });
        r.run(0.1);
        let s = r.h.state().decks[0].clone();
        assert!((s.loop_out.unwrap() - s.loop_in.unwrap() - 1.0).abs() < 1e-6);
        r.d(0, DeckCmd::AutoLoop { beats: 2.0 });
        r.run(3.0);
        assert!(!r.h.state().decks[0].loop_active, "même longueur = sortie de boucle");
    }
}

#[test]
fn slip_roll_censor_and_slicer_return_to_the_right_place() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.d(0, DeckCmd::Play);
    r.run(4.0);
    type Pair = (DeckCmd, DeckCmd);
    let actions: [Pair; 4] = [
        (DeckCmd::RollBegin { beats: 0.25 }, DeckCmd::RollEnd),
        (DeckCmd::CensorBegin, DeckCmd::CensorEnd),
        (DeckCmd::SlicerPress { index: 5 }, DeckCmd::SlicerRelease),
        (DeckCmd::SlicerPress { index: 0 }, DeckCmd::SlicerRelease),
    ];
    let mut t = 4.01;
    for (on, off) in actions {
        r.d(0, on);
        r.run(1.3);
        assert!(r.h.state().decks[0].slip_position.is_some(), "{on:?}");
        r.d(0, off);
        r.run(0.7);
        t += 2.0;
        assert!((r.pos(0) - t).abs() < 0.03, "{on:?} : {} au lieu de {t}", r.pos(0));
        t = r.pos(0);
    }
    // Slip mode sur une boucle normale et un scratch.
    r.d(0, DeckCmd::SetSlip { on: true });
    let t0 = r.pos(0);
    r.d(0, DeckCmd::AutoLoop { beats: 1.0 });
    r.run(2.0);
    r.d(0, DeckCmd::LoopExit);
    r.d(0, DeckCmd::ScratchBegin);
    for i in 0..50 {
        r.d(0, DeckCmd::ScratchMove { sec: if i % 10 < 5 { 0.02 } else { -0.02 } });
        r.run(0.02);
    }
    r.d(0, DeckCmd::ScratchEnd);
    r.run(0.5);
    assert!((r.pos(0) - t0 - 3.5).abs() < 0.06, "{} / {}", r.pos(0) - t0, 3.5);
}

#[test]
fn brake_and_backspin_stop_the_record_or_give_it_back_in_slip() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.d(0, DeckCmd::Play);
    r.run(6.0);
    let t0 = r.pos(0);
    // Frein de deux temps, soit une seconde : la vitesse tombe en ligne droite, donc une demi-seconde de musique.
    r.d(0, DeckCmd::Spin { back: false, beats: 2.0 });
    r.run(0.5);
    let v = r.h.state().decks[0].rate;
    assert!((0.4..0.6).contains(&v), "vitesse {v} à mi-course");
    r.run(1.0);
    assert!(!r.h.state().decks[0].playing);
    assert!((r.pos(0) - t0 - 0.5).abs() < 0.05, "{}", r.pos(0) - t0);

    r.d(0, DeckCmd::Play);
    r.run(0.5);
    let t1 = r.pos(0);
    r.d(0, DeckCmd::Spin { back: true, beats: 2.0 });
    r.run(1.5);
    assert!(!r.h.state().decks[0].playing);
    assert!((1.7..2.3).contains(&(t1 - r.pos(0))), "recul de {}", t1 - r.pos(0));

    // En Slip, l'effet s'entend puis le morceau reprend là où il aurait été.
    r.d(0, DeckCmd::SetSlip { on: true });
    r.d(0, DeckCmd::Seek { sec: 8.0 });
    r.d(0, DeckCmd::Play);
    r.run(1.0);
    let t2 = r.pos(0);
    r.d(0, DeckCmd::Spin { back: true, beats: 1.0 });
    r.run(2.0);
    assert!(r.h.state().decks[0].playing);
    assert!((r.pos(0) - t2 - 2.0).abs() < 0.05, "{}", r.pos(0) - t2);

    // Lecture reprend la main pendant l'effet.
    r.d(0, DeckCmd::SetSlip { on: false });
    r.d(0, DeckCmd::Spin { back: false, beats: 4.0 });
    r.run(0.3);
    r.d(0, DeckCmd::Play);
    r.run(3.0);
    assert!(r.h.state().decks[0].playing);
}

/// Trouvé par les commandes au hasard : une boucle sans fin renvoyait la lecture à l'envers hors de toute position.
#[test]
fn a_damaged_loop_is_refused() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.d(0, DeckCmd::Seek { sec: 2.0 });
    r.run(0.1);
    let before = r.h.state().decks[0].position;
    for (start_sec, end_sec) in [(1.0, 1e30), (1e12, 1e12 + 4.0), (-1e9, 4.0), (1.0, f64::INFINITY)] {
        r.d(0, DeckCmd::LoopSet { start_sec, end_sec, active: true });
        r.run(0.1);
        assert!(!r.h.state().decks[0].loop_active, "boucle de {start_sec} à {end_sec} s");
        assert_eq!(r.h.state().decks[0].position, before, "la lecture ne bouge pas");
    }
    r.d(0, DeckCmd::LoopSet { start_sec: 1.0, end_sec: 3.0, active: true });
    r.run(0.1);
    assert!(r.h.state().decks[0].loop_active);
}

#[test]
fn a_cue_loop_starts_on_the_cue_and_stays_there() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.d(0, DeckCmd::HotcueAssign { index: 2, sec: 4.0, loop_sec: 0.0 });
    r.d(0, DeckCmd::Play);
    r.run(1.0);
    r.d(0, DeckCmd::CueLoop { index: 2, beats: 2.0 });
    r.run(3.3);
    let d = r.h.state().decks[0].clone();
    assert!(d.loop_active);
    assert!((d.loop_in.unwrap() - 4.0).abs() < 1e-3 && (d.loop_out.unwrap() - 5.0).abs() < 1e-3);
    assert!((4.0..5.0).contains(&r.pos(0)), "{}", r.pos(0));
    // Le même repère, joué normalement, repart sans boucle.
    r.d(0, DeckCmd::HotcuePress { index: 2 });
    r.run(2.0);
    assert!(!r.h.state().decks[0].loop_active && r.pos(0) > 5.5);
}

#[test]
fn hotcues_quantize_and_store() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.d(0, DeckCmd::HotcueAssign { index: 2, sec: 10.0, loop_sec: 0.0 });
    r.d(0, DeckCmd::Play);
    r.run(3.2);
    let phase = (r.pos(0) * 2.0).fract();
    r.d(0, DeckCmd::HotcuePress { index: 2 });
    r.d(0, DeckCmd::HotcueRelease { index: 2 });
    r.run(0.0054);
    let p = r.pos(0);
    assert!((p - 10.0).abs() < 0.3);
    assert!(((p * 2.0).fract() - phase).abs() < 0.03, "la phase du temps doit être conservée");
    r.d(0, DeckCmd::HotcueSet { index: 7 });
    r.run(0.01);
    let h = r.h.state().decks[0].hotcues[7].clone().unwrap();
    assert!((h.sec * 2.0 - (h.sec * 2.0).round()).abs() < 1e-6);
    let version = |r: &Rig| r.h.shared().decks[0].hotcue_version.load(std::sync::atomic::Ordering::Acquire);
    assert_eq!(version(&r), 2, "chaque modification est signalée à l'application");
    r.d(0, DeckCmd::HotcueClear { index: 7 });
    r.run(0.01);
    assert!(r.h.state().decks[0].hotcues[7].is_none());
    assert_eq!(version(&r), 3);
}

/// Un encodeur rapide envoie plusieurs crans dans le même bloc audio : aucun ne doit se perdre.
#[test]
fn relative_moves_accumulate_within_a_block() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    for _ in 0..10 {
        r.d(0, DeckCmd::AdjustTempo { delta: 0.004, range: 0.08 });
        r.d(0, DeckCmd::SeekBy { sec: 0.5 });
    }
    r.run(0.01);
    let d = r.h.state().decks[0].clone();
    assert!((d.tempo - 1.04).abs() < 1e-9 && (d.position - 5.0).abs() < 1e-6, "{} {}", d.tempo, d.position);
    (0..50).for_each(|_| r.d(0, DeckCmd::AdjustTempo { delta: -0.01, range: 0.08 }));
    r.d(0, DeckCmd::SeekBy { sec: -99.0 });
    r.run(0.01);
    let d = r.h.state().decks[0].clone();
    assert!((d.tempo - 0.92).abs() < 1e-9 && d.position == 0.0);
}

#[test]
fn flip_records_and_replays_jumps() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.d(0, DeckCmd::HotcueAssign { index: 0, sec: 20.0, loop_sec: 0.0 });
    r.d(0, DeckCmd::Play);
    r.d(0, DeckCmd::FlipRecord { on: true });
    r.run(1.0);
    r.d(0, DeckCmd::HotcuePress { index: 0 });
    r.run(1.0);
    r.d(0, DeckCmd::FlipRecord { on: false });
    r.run(0.01);
    let mut seq = FlipSeq::default();
    while let Some(e) = r.h.poll_event() {
        match e {
            RtEvent::FlipEvent { from, to, .. } => seq.events.push((from, to)),
            RtEvent::FlipDone { start, end, len, .. } => {
                assert_eq!(len, 1);
                (seq.start, seq.end) = (start, end);
            }
            _ => {}
        }
    }
    assert_eq!(seq.events.len(), 1);
    // Rechargée comme depuis la base, la séquence tourne en boucle.
    r.h.post(Msg::Flip { deck: 0, seq: Box::new(seq) });
    r.d(0, DeckCmd::FlipPlay { on: true, looped: true });
    r.run(1.5);
    assert!((r.pos(0) - 20.5).abs() < 0.05, "{}", r.pos(0));
    r.run(1.0);
    assert!(r.pos(0) < 1.2, "retour au début : {}", r.pos(0));
    r.run(1.0);
    assert!((r.pos(0) - 20.5).abs() < 0.1, "deuxième tour : {}", r.pos(0));
}

#[test]
fn mixer_crossfader_eq_and_cue_routing() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.d(0, DeckCmd::Assign { side: CrossSide::A });
    r.d(0, DeckCmd::Play);
    let full = rms(&r.run(1.0));
    r.h.send(MixerCmd::Crossfader { value: 1.0 });
    r.run(0.1);
    assert!(rms(&r.run(1.0)) < 1e-6, "crossfader à fond du côté opposé");
    r.h.send(MixerCmd::CrossfaderReverse { on: true });
    r.run(0.1);
    assert!(rms(&r.run(1.0)) > full * 0.8);
    r.h.send(MixerCmd::CrossfaderReverse { on: false });
    r.h.send(MixerCmd::Crossfader { value: -1.0 });
    for b in 0..3 {
        r.d(0, DeckCmd::EqKill { band: b, on: true });
    }
    r.run(0.2);
    assert!(rms(&r.run(0.5)) < 1e-5, "trois kills = silence");
    for b in 0..3 {
        r.d(0, DeckCmd::EqKill { band: b, on: false });
    }
    // Pré-écoute : le fader fermé ne coupe pas le casque (sorties 3/4).
    r.d(0, DeckCmd::Fader { value: 0.0 });
    r.d(0, DeckCmd::Cue { on: true });
    r.run(0.2);
    let mut out = vec![0.0f32; 4 * 4_800];
    r.e.process(&mut out, 4);
    let e = |c: usize| out.chunks(4).map(|f| f[c] * f[c]).sum::<f32>();
    assert!(e(0) < 1e-6 && e(2) > 1.0, "{} {}", e(0), e(2));
    // Split-cue : pré-écoute à gauche, master à droite.
    r.h.send(MixerCmd::SplitCue { on: true });
    r.run(0.1);
    r.e.process(&mut out, 4);
    let e = |c: usize| out.chunks(4).map(|f| f[c] * f[c]).sum::<f32>();
    assert!(e(2) > 1.0 && e(3) < 1e-6);
}

#[test]
fn external_mixer_mode_routes_each_deck() {
    let (mut e, h) = EngineHandle::new(SR);
    for d in 0..4 {
        h.load(d, Rig::track(120.0, 10.0, 0.0));
        h.deck(d, DeckCmd::Trim { db: -(d as f32) * 6.0 });
        h.deck(d, DeckCmd::Play);
        h.send(MixerCmd::Route { pair: d as u8, source: OutSource::Deck(d as u8) });
    }
    let mut out = vec![0.0f32; 8 * 24_000];
    // Premier passage : laisse les gains lissés atteindre leur cible.
    e.process(&mut out, 8);
    e.process(&mut out, 8);
    let lv: Vec<f32> = (0..4).map(|p| out.chunks(8).map(|f| f[p * 2].powi(2)).sum::<f32>().sqrt()).collect();
    for p in 0..3 {
        let db = 20.0 * (lv[p + 1] / lv[p]).log10();
        assert!((db + 6.0).abs() < 0.3, "{lv:?}");
    }
}

#[test]
fn master_never_clips_with_four_loud_decks() {
    let mut r = Rig::new();
    for d in 0..4 {
        r.load(d, 120.0 + d as f64);
        r.d(d, DeckCmd::Trim { db: 12.0 });
        r.d(d, DeckCmd::Play);
    }
    r.h.send(MixerCmd::MasterGain { db: 12.0 });
    let y = r.run(5.0);
    let peak = y.iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
    assert!(peak <= 0.9661 && peak > 0.7, "{peak}");
    assert!(r.h.state().limiter_db < -3.0);
}

fn stem_track() -> LoadedTrack {
    let n = SR as usize * 20;
    let tone = |f: f32| -> Vec<Frame> {
        (0..n)
            .map(|i| {
                let v = (std::f64::consts::TAU * f as f64 * i as f64 / SR as f64).sin() as f32 * 0.12;
                [v, v]
            })
            .collect()
    };
    let parts: Vec<Vec<Frame>> = [500.0, 1_000.0, 100.0, 2_000.0, 4_000.0].into_iter().map(tone).collect();
    let mut mix = vec![[0.0f32; 2]; n];
    for p in &parts {
        for (m, f) in mix.iter_mut().zip(p) {
            m[0] += f[0];
            m[1] += f[1];
        }
    }
    let set = StemSet::new(SR, n);
    for (s, p) in set.stems.iter().zip(&parts) {
        for (i, c) in p.chunks(opendeck_engine::buffer::CHUNK).enumerate() {
            s.publish(i, c);
        }
        s.finish(n);
    }
    LoadedTrack {
        load_id: 0,
        audio: Arc::new(TrackBuffer::from_frames(SR, &mix)),
        grid: Some(Arc::new(BeatGrid::constant(0.0, 120.0))),
        stems: Some(Arc::new(set)),
        gain_db: 0.0,
        cue_sec: 0.0,
        hotcues: [None; opendeck_engine::NUM_HOTCUES],
    }
}

fn amp_at(y: &[Frame], f: f64) -> f64 {
    let w = std::f64::consts::TAU * f / SR as f64;
    let (mut a, mut b) = (0.0, 0.0);
    for (i, v) in y.iter().enumerate() {
        a += v[0] as f64 * (w * i as f64).cos();
        b += v[0] as f64 * (w * i as f64).sin();
    }
    2.0 * (a * a + b * b).sqrt() / y.len() as f64
}

#[test]
fn stems_mute_solo_and_effects() {
    let mut r = Rig::new();
    r.h.load(0, stem_track());
    r.d(0, DeckCmd::Play);
    r.run(0.5);
    r.d(0, DeckCmd::StemMute { stem: 0, on: true });
    r.run(0.1);
    let y = r.run(1.0);
    assert!(amp_at(&y, 500.0) < 1e-3, "voix coupée");
    assert!((amp_at(&y, 2_000.0) - 0.12).abs() < 0.01, "le reste est intact");
    r.d(0, DeckCmd::StemMute { stem: 0, on: false });
    r.d(0, DeckCmd::StemSolo { stem: 0, on: true });
    r.run(0.1);
    let y = r.run(1.0);
    assert!((amp_at(&y, 500.0) - 0.12).abs() < 0.01 && amp_at(&y, 1_000.0) < 1e-3, "acapella");
    r.d(0, DeckCmd::StemSolo { stem: 0, on: false });
    // Vocal Echo : la voix sèche disparaît, l'écho décroît, l'instrumental continue.
    r.run(1.0);
    r.d(0, DeckCmd::SetStemFx { fx: StemFx::VocalEcho });
    r.run(0.1);
    let early = amp_at(&r.run(0.2), 500.0);
    r.run(2.0);
    let late = r.run(0.5);
    assert!(early > 0.04 && amp_at(&late, 500.0) < early * 0.3, "{early} {}", amp_at(&late, 500.0));
    assert!((amp_at(&late, 2_000.0) - 0.12).abs() < 0.01);
    // Instrumental Braker : l'instrumental s'arrête, la voix reste.
    r.d(0, DeckCmd::SetStemFx { fx: StemFx::InstrumentalBraker });
    r.run(1.5);
    let y = r.run(0.5);
    assert!(amp_at(&y, 2_000.0) < 0.01 && (amp_at(&y, 500.0) - 0.12).abs() < 0.02);
}

#[test]
fn stems_compare_with_the_original() {
    let mut r = Rig::new();
    // Des stems volontairement différents du morceau, pour entendre lequel des deux joue.
    let mut t = stem_track();
    let set = StemSet::new(SR, SR as usize * 20);
    for s in &set.stems {
        (0..s.num_chunks()).for_each(|c| {
            s.publish(c, &[[0.0; 2]; opendeck_engine::buffer::CHUNK]);
        });
        s.finish(SR as usize * 20);
    }
    t.stems = Some(Arc::new(set));
    r.h.load(0, t);
    r.d(0, DeckCmd::Play);
    r.run(0.5);
    let level = |r: &mut Rig, c: Option<DeckCmd>| {
        c.into_iter().for_each(|c| r.d(0, c));
        r.run(0.1);
        let y = r.run(0.4);
        // Le passage de l'un à l'autre est un fondu, jamais un saut.
        assert!(y.windows(2).all(|w| (w[1][0] - w[0][0]).abs() < 0.4));
        amp_at(&y, 2_000.0)
    };
    assert!((level(&mut r, None) - 0.12).abs() < 0.01, "rien n'est touché : le morceau d'origine");
    assert!(level(&mut r, Some(DeckCmd::SetStemListen { mode: StemListen::Sum })) < 1e-3, "somme des stems");
    assert_eq!(r.h.state().decks[0].stem_listen, 2);
    r.d(0, DeckCmd::StemMute { stem: 0, on: true });
    let a = level(&mut r, Some(DeckCmd::SetStemListen { mode: StemListen::Original }));
    assert!((a - 0.12).abs() < 0.01, "l'original ignore les réglages : {a}");
    assert!(level(&mut r, Some(DeckCmd::SetStemListen { mode: StemListen::Auto })) < 1e-3, "et ils reviennent");
    r.h.load(0, stem_track());
    r.run(0.05);
    assert_eq!(r.h.state().decks[0].stem_listen, 0, "un nouveau morceau repart de zéro");
}

#[test]
fn stems_missing_chunk_falls_back_to_the_full_mix() {
    let mut r = Rig::new();
    let mut t = stem_track();
    t.stems = Some(Arc::new(StemSet::new(SR, SR as usize * 20)));
    r.h.load(0, t);
    r.d(0, DeckCmd::StemMute { stem: 0, on: true });
    r.d(0, DeckCmd::Play);
    r.run(0.2);
    let y = r.run(1.0);
    assert!((amp_at(&y, 2_000.0) - 0.12).abs() < 0.01, "pas de trou tant que les stems n'existent pas");
}

#[test]
fn end_of_track_stops_and_reports() {
    let mut r = Rig::new();
    r.h.load(0, Rig::track(120.0, 2.0, 0.0));
    r.d(0, DeckCmd::Play);
    r.run(2.5);
    assert!(!r.h.state().decks[0].playing);
    assert_eq!(r.h.poll_event(), Some(RtEvent::TrackEnded { deck: 0 }));
}

#[test]
fn every_deck_command_survives_empty_and_hostile_state() {
    use DeckCmd::*;
    let bad = f64::NAN;
    let cmds = [
        Play,
        Pause,
        TogglePlay,
        CueDown,
        CueUp,
        SetCuePoint { sec: bad },
        Seek { sec: f64::INFINITY },
        Seek { sec: 1e300 },
        SetTempo { value: bad },
        Bend { value: bad },
        Nudge { beats: bad },
        ScratchBegin,
        ScratchMove { sec: 1e9 },
        ScratchMove { sec: bad },
        ScratchEnd,
        SetKeyShift { semitones: f32::NAN },
        HotcueSet { index: 250 },
        HotcueAssign { index: 0, sec: 1e18, loop_sec: 1e18 },
        HotcuePress { index: 0 },
        HotcueRelease { index: 9 },
        PitchPlay { index: 0, semitones: f32::INFINITY },
        CueLoop { index: 0, beats: f64::NAN },
        CueLoop { index: 200, beats: 1e9 },
        Spin { back: true, beats: f64::NAN },
        Spin { back: true, beats: 1e9 },
        Spin { back: false, beats: 1.0 },
        LoopIn,
        LoopOut,
        LoopToggle,
        AutoLoop { beats: 0.0 },
        AutoLoop { beats: 1e30 },
        LoopScale { factor: 1e30 },
        LoopScale { factor: 1e-30 },
        LoopMove { beats: -1e30 },
        LoopSet { start_sec: 5.0, end_sec: 1.0, active: true },
        LoopSet { start_sec: 1e200, end_sec: 1e201, active: true },
        RollBegin { beats: 1e-30 },
        RollEnd,
        BeatJump { beats: 1e30 },
        SetSlicer { domain_beats: bad, slice_beats: 0.0 },
        SlicerPress { index: 200 },
        SlicerPress { index: 7 },
        SlicerRelease,
        CensorBegin,
        CensorEnd,
        SetReverse { on: true },
        SetInertia { start: f32::NAN, stop: 1e9 },
        SetReverse { on: false },
        Trim { db: f32::INFINITY },
        Eq { band: 9, gain: 1.0 },
        Eq { band: 0, gain: f32::NAN },
        Color { value: f32::NAN },
        Fader { value: 1e30 },
        StemGain { stem: 77, gain: 1.0 },
        StemFxMask { mask: 255 },
        SetStemListen { mode: StemListen::Sum },
        FlipRecord { on: true },
        FlipRecord { on: false },
        FlipPlay { on: true, looped: true },
        FlipClear,
        SetDvs { mode: DvsMode::Absolute },
        SetDvs { mode: DvsMode::Internal },
    ];
    let mut r = Rig::new();
    for loaded in [false, true] {
        if loaded {
            r.h.load(0, stem_track());
        }
        for c in cmds {
            r.d(0, c);
            let y = r.run(0.01);
            assert!(y.iter().flatten().all(|v| v.is_finite()), "{c:?}");
            assert!(r.pos(0).is_finite(), "{c:?}");
        }
        r.d(0, Play);
        r.run(0.3);
    }
    r.h.send(EngineCmd::Deck { deck: 99, cmd: Play });
    r.run(0.01);
}

fn phase_err(r: &Rig, a: usize, b: usize) -> f64 {
    let s = r.h.state();
    let d = s.decks[a].beat - s.decks[b].beat;
    (d - d.round()).abs()
}

/// Appuyer sur Sync sur le deck qui mène doit agir : il cède sa place et suit l'autre.
#[test]
fn sync_on_the_leading_deck_follows_the_other_one() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.load(1, 126.0);
    r.d(0, DeckCmd::Play);
    r.run(1.27);
    r.d(1, DeckCmd::Play);
    r.run(1.0);
    assert!(r.h.state().decks[0].leader);
    r.d(0, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.run(0.5);
    let s = r.h.state();
    assert!(s.decks[1].leader && !s.decks[0].leader);
    assert!((s.decks[0].bpm - 126.0).abs() < 0.01, "{}", s.decks[0].bpm);
    assert!(phase_err(&r, 0, 1) < 0.01);
    // Sync sur le second aussi : tout est déjà calé, personne ne bouge.
    let p = r.pos(0);
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.run(1.0);
    assert!((r.pos(0) - p - 126.0 / 120.0).abs() < 0.01);
    assert!((r.h.state().decks[1].bpm - 126.0).abs() < 0.01);
}

/// Sync avant même de lancer la lecture : le tempo se cale tout de suite sur l'autre morceau chargé.
#[test]
fn sync_matches_tempo_while_everything_is_stopped() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.load(1, 128.0);
    r.d(0, DeckCmd::SetTempo { value: 0.05 });
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.run(0.05);
    assert!((r.h.state().decks[1].bpm - 126.0).abs() < 0.01, "{}", r.h.state().decks[1].bpm);
    // Les deux en Sync : aucun ne court après l'autre.
    r.d(0, DeckCmd::SetSync { mode: SyncMode::Smart });
    for _ in 0..50 {
        r.run(0.01);
        let s = r.h.state();
        assert!((s.decks[0].bpm - 126.0).abs() < 0.01 && (s.decks[1].bpm - 126.0).abs() < 0.01);
    }
    r.d(1, DeckCmd::Play);
    r.run(0.73);
    r.d(0, DeckCmd::Play);
    r.run(1.0);
    assert!(phase_err(&r, 0, 1) < 0.01);
    assert!((r.h.state().decks[0].bpm - 126.0).abs() < 0.01);
}

#[test]
fn sync_waits_for_the_analysis_then_applies() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    let mut t = Rig::track(127.0, 60.0, 0.0);
    let grid = t.grid.take();
    let id = r.h.load(1, t);
    r.d(0, DeckCmd::Play);
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.d(1, DeckCmd::Play);
    r.run(1.13);
    assert_eq!(r.h.state().decks[1].tempo, 1.0);
    r.h.post(Msg::Grid { deck: 1, load_id: id, grid });
    r.run(0.3);
    assert!((r.h.state().decks[1].bpm - 120.0).abs() < 0.01);
    assert!(phase_err(&r, 0, 1) < 0.01);
}

/// Un saut sans quantification retombe aussitôt sur le temps, sans glissade audible.
#[test]
fn synced_deck_stays_in_phase_after_any_jump() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.load(1, 125.0);
    r.d(0, DeckCmd::Play);
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.d(1, DeckCmd::SetQuantize { on: false });
    r.d(1, DeckCmd::Play);
    r.run(2.0);
    for sec in [17.31, 3.87, 30.02] {
        r.d(1, DeckCmd::Seek { sec });
        r.run(0.05);
        assert!(phase_err(&r, 0, 1) < 0.02, "{sec} : {}", phase_err(&r, 0, 1));
        assert!((r.pos(1) - sec).abs() < 0.35);
    }
    // Le décalage voulu à la main, lui, est conservé et affiché.
    r.d(1, DeckCmd::Nudge { beats: 0.1 });
    r.run(3.0);
    assert!((phase_err(&r, 0, 1) - 0.1).abs() < 0.01, "{}", phase_err(&r, 0, 1));
    let shown = r.h.state().decks[1].phase.unwrap();
    assert!((shown - shown.round() + 0.1).abs() < 0.01, "{shown}");
}

/// En Sync, les touches − et + déplacent vraiment le deck, et un nouvel appui sur SYNC le recale.
#[test]
fn bending_a_synced_deck_sticks_until_sync_is_pressed_again() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.load(1, 125.0);
    r.d(0, DeckCmd::Play);
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.d(1, DeckCmd::Play);
    r.run(2.0);
    r.d(1, DeckCmd::Bend { value: 0.04 });
    r.run(2.0);
    r.d(1, DeckCmd::Bend { value: 0.0 });
    r.run(2.0);
    let off = r.h.state().decks[1].phase.unwrap();
    assert!((-0.2..-0.1).contains(&off), "{off}");
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.run(1.0);
    let off = r.h.state().decks[1].phase.unwrap();
    assert!(off.abs() < 0.005, "{off}");
}

/// Un saut d'un temps garde le rythme mais décale la mesure : l'écart se voit, et SYNC remet les premiers temps ensemble.
#[test]
fn sync_shows_and_fixes_a_bar_offset() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.load(1, 125.0);
    r.d(0, DeckCmd::Play);
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.d(1, DeckCmd::Play);
    r.run(2.0);
    let shown = |r: &Rig| r.h.state().decks[1].phase.unwrap();
    assert!(shown(&r).abs() < 0.005, "{}", shown(&r));
    r.d(1, DeckCmd::BeatJump { beats: 1.0 });
    r.run(1.0);
    assert!((shown(&r) + 1.0).abs() < 0.02, "{}", shown(&r));
    // Un appui recale, le suivant libère.
    let press = |r: &Rig| r.h.state().decks[1].sync_press();
    assert_eq!(press(&r), SyncMode::Smart);
    r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.run(1.0);
    assert!(shown(&r).abs() < 0.005, "{}", shown(&r));
    assert_eq!(press(&r), SyncMode::Off);
}

/// Scratcher le deck qui mène ne doit pas faire trembler celui qui suit.
#[test]
fn scratching_the_leader_leaves_followers_steady() {
    for both in [false, true] {
        let mut r = Rig::new();
        r.load(0, 120.0);
        r.load(1, 124.0);
        r.d(0, DeckCmd::Play);
        r.d(1, DeckCmd::SetSync { mode: SyncMode::Smart });
        r.d(1, DeckCmd::Play);
        if both {
            r.d(0, DeckCmd::SetSync { mode: SyncMode::Smart });
        }
        r.run(2.0);
        r.d(0, DeckCmd::ScratchBegin);
        for i in 0..40 {
            r.d(0, DeckCmd::ScratchMove { sec: if i % 8 < 4 { 0.03 } else { -0.03 } });
            r.run(0.02);
            let rate = r.h.state().decks[1].rate;
            assert!((rate - 120.0 / 124.0).abs() < 1e-3, "both={both} : {rate}");
        }
        r.d(0, DeckCmd::ScratchEnd);
        r.run(6.0);
        assert!(phase_err(&r, 0, 1) < 0.01, "both={both}");
    }
}

#[test]
fn controller_moves_reach_the_engine_whatever_their_speed() {
    let mut r = Rig::new();
    let mut port = r.h.hardware_port();
    r.load(0, 120.0);
    let all: Vec<Param> = (0..NUM_PARAMS).filter_map(Param::from_index).collect();
    let dsp = |r: &Rig, p: Param| -> Option<f32> {
        let s = r.h.state();
        let d = |i: u8| s.decks[i as usize].clone();
        Some(match p {
            Param::Tempo(i) => d(i).tempo as f32 - 1.0,
            Param::Trim(i) => d(i).trim_db,
            Param::Eq(i, b) => d(i).eq[b as usize],
            Param::Color(i) => d(i).color,
            Param::Fader(i) => d(i).fader,
            Param::StemGain(i, s) => d(i).stem_gains[s as usize],
            Param::Crossfader => s.crossfader,
            Param::Master => s.master_db,
            Param::Booth => s.booth_db,
            Param::Phones => s.phones_db,
            Param::PhonesMix => s.phones_mix,
            Param::FxWet(..) => return None,
        })
    };
    // Mille messages par seconde et par commande, sur toutes les commandes à la fois, blocs de 48 trames.
    for step in 0..1_000u32 {
        for (i, p) in all.iter().enumerate() {
            port.set(*p, ((step * 7 + i as u32) % 128) as f32 / 127.0);
        }
        port.push(EngineCmd::deck(0, DeckCmd::Nudge { beats: 0.001 }));
        if step % 4 == 0 {
            r.run(0.001);
        }
    }
    for (i, p) in all.iter().enumerate() {
        port.set(*p, (i % 11) as f32 / 11.0);
    }
    r.run(0.03);
    for (i, p) in all.iter().enumerate() {
        let want = (i % 11) as f32 / 11.0;
        assert_eq!(r.h.direct().get(*p), want, "{p:?}");
        assert!(dsp(&r, *p).is_none_or(|v| (v - want).abs() < 1e-6), "{p:?} : {:?} au lieu de {want}", dsp(&r, *p));
    }
    let s = r.h.shared();
    assert_eq!(s.hw_dropped.load(std::sync::atomic::Ordering::Relaxed), 0);
}

#[test]
fn a_stopped_engine_keeps_controller_gestures_for_later() {
    let mut r = Rig::new();
    let mut port = r.h.hardware_port();
    r.load(0, 120.0);
    r.run(0.02);
    let before = r.pos(0);
    // Trois fois la taille de la file, sans qu'un seul bloc soit calculé.
    for _ in 0..12_000 {
        port.push(EngineCmd::deck(0, DeckCmd::SeekBy { sec: 0.001 }));
    }
    for _ in 0..4 {
        port.flush();
        r.run(0.01);
    }
    assert!((r.pos(0) - before - 12.0).abs() < 0.02, "{}", r.pos(0) - before);
    assert_eq!(r.h.state().dropped_cmds, 0);
}

#[test]
fn the_requested_position_follows_every_source() {
    let mut r = Rig::new();
    let mut port = r.h.hardware_port();
    r.load(0, 120.0);
    let get = |r: &Rig, p| r.h.direct().get(p);
    // Interface : visible tout de suite, avant même le prochain bloc.
    r.d(0, DeckCmd::Trim { db: 4.0 });
    assert_eq!(get(&r, Param::Trim(0)), 4.0);
    r.run(0.01);
    // Un chargement remet le gain à zéro, la case le suit.
    r.load(0, 126.0);
    assert_eq!((get(&r, Param::Trim(0)), r.h.state().decks[0].trim_db), (0.0, 0.0));
    // Quitter la synchro garde la vitesse atteinte : c'est elle qu'un fader devra rejoindre.
    r.load(1, 120.0);
    r.d(1, DeckCmd::Play);
    r.run(0.05);
    r.d(0, DeckCmd::SetSync { mode: SyncMode::Smart });
    r.d(0, DeckCmd::Play);
    r.run(0.1);
    r.d(0, DeckCmd::SetSync { mode: SyncMode::Off });
    r.run(0.01);
    assert!((get(&r, Param::Tempo(0)) - (120.0 / 126.0 - 1.0)).abs() < 1e-4, "{}", get(&r, Param::Tempo(0)));
    port.set(Param::Tempo(0), 0.01);
    r.run(0.01);
    assert!((r.h.state().decks[0].tempo - 1.01).abs() < 1e-6);
}

#[test]
fn trigger_latency_is_measured_from_the_gesture() {
    let mut r = Rig::new();
    let mut port = r.h.hardware_port();
    r.load(0, 120.0);
    port.push(EngineCmd::deck(0, DeckCmd::TogglePlay));
    std::thread::sleep(std::time::Duration::from_millis(6));
    r.run(0.001);
    let ms = r.h.state().trigger_ms;
    assert!((5.9..200.0).contains(&ms), "{ms}");
}

#[test]
fn a_held_pad_changes_the_sound_and_gives_it_back() {
    let mut r = Rig::new();
    r.load(0, 120.0);
    r.h.deck(0, DeckCmd::Play);
    r.run(1.0);
    let pad = |r: &Rig, on| r.h.send(FxCmd::Pad { deck: 0, index: 4, on });
    // Gate au demi-temps : la moitié du son disparaît.
    let open = rms(&r.run(1.0));
    pad(&r, true);
    r.run(0.2);
    let gated = r.run(1.0);
    assert_eq!(r.h.state().decks[0].pad_fx, 1 << 4);
    let quiet = gated.chunks(480).filter(|c| rms(c) < 0.01).count();
    assert!(quiet > 20, "{quiet} tranches muettes sur 100");
    pad(&r, false);
    r.run(0.2);
    let back = r.run(1.0);
    assert_eq!(r.h.state().decks[0].pad_fx, 0);
    assert!((rms(&back) / open - 1.0).abs() < 0.15, "{} contre {open}", rms(&back));
}
