//! Garanties temps réel : aucune allocation ni libération (Rust comme C++) dans le rappel audio,
//! et une charge moyenne compatible avec de petits tampons.
//!
//! `malloc` et compagnie sont remplacés dans ce binaire de test par des versions qui comptent les
//! appels faits pendant `Engine::process`. Cela couvre aussi le time-stretch C++, qu'un simple
//! `#[global_allocator]` ne verrait pas.
#![cfg(all(target_os = "linux", target_env = "gnu"))]

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::Instant;

use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::commands::*;
use opendeck_engine::deck::LoadedTrack;
use opendeck_engine::direct::{NUM_PARAMS, Param};
use opendeck_engine::engine::Msg;
use opendeck_engine::fx::{FxSetup, PRESETS};
use opendeck_engine::grid::BeatGrid;
use opendeck_engine::sampler::Sample;
use opendeck_engine::synth::{drum, groove};
use opendeck_engine::{Engine, EngineHandle};

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

fn note() {
    let _ = ARMED.try_with(|a| {
        if a.get() {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
        }
    });
}

unsafe extern "C" {
    fn __libc_malloc(n: usize) -> *mut c_void;
    fn __libc_calloc(n: usize, s: usize) -> *mut c_void;
    fn __libc_realloc(p: *mut c_void, n: usize) -> *mut c_void;
    fn __libc_free(p: *mut c_void);
    fn __libc_memalign(a: usize, n: usize) -> *mut c_void;
}

// SAFETY: simples relais vers l'allocateur de la glibc, avec les mêmes contrats.
#[unsafe(no_mangle)]
unsafe extern "C" fn malloc(n: usize) -> *mut c_void {
    note();
    unsafe { __libc_malloc(n) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn calloc(n: usize, s: usize) -> *mut c_void {
    note();
    unsafe { __libc_calloc(n, s) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn realloc(p: *mut c_void, n: usize) -> *mut c_void {
    note();
    unsafe { __libc_realloc(p, n) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn free(p: *mut c_void) {
    if !p.is_null() {
        note();
    }
    unsafe { __libc_free(p) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aligned_alloc(a: usize, n: usize) -> *mut c_void {
    note();
    unsafe { __libc_memalign(a, n) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn posix_memalign(out: *mut *mut c_void, a: usize, n: usize) -> i32 {
    note();
    unsafe {
        *out = __libc_memalign(a, n);
        if (*out).is_null() { libc::ENOMEM } else { 0 }
    }
}

const SR: u32 = 48_000;

fn guarded(f: impl FnOnce()) -> u64 {
    COUNT.with(|c| c.set(0));
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    COUNT.with(|c| c.get())
}

fn track(bpm: f64) -> LoadedTrack {
    LoadedTrack {
        load_id: 0,
        audio: Arc::new(TrackBuffer::from_frames(SR, &groove(bpm, 40.0, SR, 0.0, Some(&[220.0, 277.0, 330.0])))),
        grid: Some(Arc::new(BeatGrid::constant(0.0, bpm))),
        stems: None,
        gain_db: -3.0,
        cue_sec: 0.0,
        hotcues: [None; opendeck_engine::NUM_HOTCUES],
    }
}

struct Meter {
    worst: f64,
    total: f64,
    audio: f64,
    allocs: u64,
}

impl Meter {
    fn run(&mut self, e: &mut Engine, out: &mut [f32], secs: f64) {
        let frames = out.len() / 6;
        for _ in 0..(secs * SR as f64 / frames as f64) as usize {
            let t = Instant::now();
            let n = guarded(|| e.process(out, 6));
            let d = t.elapsed().as_secs_f64();
            let p = frames as f64 / SR as f64;
            self.worst = self.worst.max(d / p);
            self.total += d;
            self.audio += p;
            self.allocs += n;
        }
    }
}

#[test]
fn the_probe_sees_rust_and_cpp_allocations() {
    assert!(guarded(|| drop(std::hint::black_box(vec![0u8; 64]))) >= 2);
    // `Stretch::new` alloue côté C++ : le compteur doit le voir.
    let rust_only = guarded(|| drop(std::hint::black_box(Box::new([0u8; 64]))));
    let cpp = guarded(|| drop(std::hint::black_box(opendeck_stretch::Stretch::new(SR))));
    assert!(cpp > rust_only + 10, "{cpp}");
    assert_eq!(guarded(|| {}), 0);
}

#[test]
fn no_allocation_in_the_audio_callback() {
    let (mut e, h) = EngineHandle::new(SR);
    let mut out = vec![0.0f32; 128 * 6];
    let mut m = Meter { worst: 0.0, total: 0.0, audio: 0.0, allocs: 0 };
    let (rec_tx, mut rec_rx) = rtrb::RingBuffer::new(SR as usize * 4);
    h.post(Msg::Recorder(Some(Box::new(rec_tx))));
    let hit = Arc::new(Sample { frames: drum(0, SR as f32).into_boxed_slice(), bpm: 0.0 });
    for s in 0..16 {
        h.post(Msg::Sample { bank: 0, slot: s, sample: Some(hit.clone()) });
    }
    for d in 0..4 {
        h.load(d, track(118.0 + 4.0 * d as f64));
        h.deck(d, DeckCmd::Play);
        h.deck(d, DeckCmd::SetTempo { value: 0.02 * d as f64 + 0.01 });
        if d > 0 {
            h.deck(d, DeckCmd::SetSync { mode: SyncMode::Smart });
        }
    }
    h.send(PatternCmd::Run { on: true });
    h.send(MixerCmd::Metronome { out: MetronomeOut::Phones });
    h.send(JamCmd::Arp { mode: ArpMode::UpDown, beats: 0.25 });
    h.send(JamCmd::Echo { value: 0.6 });
    for note in [48, 60, 63, 67] {
        h.send(JamCmd::NoteOn { note, velocity: 100 });
    }
    m.run(&mut e, &mut out, 0.5);

    // Tous les presets d'effets, tournant sur les decks et le master.
    for (i, p) in PRESETS.iter().enumerate() {
        let bus = if i % 5 == 4 { BusId::Master } else { BusId::Deck((i % 5) as u8) };
        h.send(FxCmd::Load { bus, slot: (i % 3) as u8, setup: p.setup });
        h.send(FxCmd::Enable { bus, slot: (i % 3) as u8, on: true });
        m.run(&mut e, &mut out, 0.08);
    }
    // Pads d'effet : tenus à plusieurs, réglés, lâchés.
    for index in 0..8u8 {
        h.send(FxCmd::PadSetup { index, setup: PRESETS[index as usize * 7].setup });
        h.send(FxCmd::Pad { deck: index % 4, index, on: true });
        h.send(FxCmd::Pad { deck: index % 4, index: (index + 1) % 8, on: true });
        m.run(&mut e, &mut out, 0.05);
        h.send(FxCmd::Pad { deck: index % 4, index, on: false });
        h.send(FxCmd::Pad { deck: index % 4, index: (index + 1) % 8, on: false });
    }
    // Toutes les familles de commandes pendant la lecture.
    use DeckCmd::*;
    let cmds = [
        AutoLoop { beats: 4.0 },
        LoopScale { factor: 0.5 },
        LoopMove { beats: 1.0 },
        LoopExit,
        RollBegin { beats: 0.25 },
        RollEnd,
        SlicerPress { index: 3 },
        SlicerRelease,
        CensorBegin,
        CensorEnd,
        ScratchBegin,
        ScratchMove { sec: 0.05 },
        ScratchMove { sec: -0.05 },
        ScratchEnd,
        SetReverse { on: true },
        SetReverse { on: false },
        SetKeyShift { semitones: 3.0 },
        SetKeyShift { semitones: 0.0 },
        SetKeylock { on: false },
        SetKeylock { on: true },
        HotcueSet { index: 1 },
        BeatJump { beats: 4.0 },
        HotcuePress { index: 1 },
        HotcueRelease { index: 1 },
        PitchPlay { index: 1, semitones: 5.0 },
        CueLoop { index: 1, beats: 2.0 },
        Spin { back: true, beats: 0.5 },
        Spin { back: false, beats: 0.5 },
        HotcueRelease { index: 1 },
        SetKeyShift { semitones: 0.0 },
        FlipRecord { on: true },
        BeatJump { beats: -4.0 },
        FlipRecord { on: false },
        FlipPlay { on: true, looped: true },
        FlipClear,
        SetSlip { on: true },
        SetSlip { on: false },
        EqKill { band: 0, on: true },
        EqKill { band: 0, on: false },
        Color { value: 0.7 },
        Color { value: 0.0 },
        Cue { on: true },
        Seek { sec: 5.0 },
        Pause,
        CueDown,
        CueUp,
        Play,
    ];
    let mut port = h.hardware_port();
    for (i, c) in cmds.into_iter().enumerate() {
        h.deck(i % 4, c);
        // Le même geste par la voie des contrôleurs, et tous les faders en mouvement.
        port.push(EngineCmd::deck((i + 1) % 4, c));
        for p in (0..NUM_PARAMS).filter_map(Param::from_index) {
            port.set(p, (i % 5) as f32 * 0.1);
        }
        h.send(SamplerCmd::Press { slot: (i % 16) as u8 });
        m.run(&mut e, &mut out, 0.04);
        while rec_rx.pop().is_ok() {}
    }
    // Remplacer un morceau en pleine lecture : l'ancien doit repartir vers le fil de nettoyage.
    for d in 0..4 {
        h.load(d, track(100.0 + d as f64));
        m.run(&mut e, &mut out, 0.1);
        h.eject(d);
        m.run(&mut e, &mut out, 0.1);
    }
    println!(
        "charge moyenne {:.1} %, pire bloc de 128 trames {:.1} %, {} allocations sur {:.1} s",
        100.0 * m.total / m.audio,
        100.0 * m.worst,
        m.allocs,
        m.audio
    );
    assert_eq!(m.allocs, 0);
    assert!(m.total / m.audio < 0.6, "charge moyenne trop élevée");
}

#[test]
fn worst_case_load_four_stretched_decks_with_effects() {
    let (mut e, h) = EngineHandle::new(SR);
    for d in 0..4usize {
        h.load(d, track(120.0));
        h.deck(d, DeckCmd::SetTempo { value: 0.07 });
        h.deck(d, DeckCmd::Play);
        for slot in 0..3u8 {
            let setup: FxSetup = PRESETS[(d * 3 + slot as usize) * 5 % PRESETS.len()].setup;
            h.send(FxCmd::Load { bus: BusId::Deck(d as u8), slot, setup });
            h.send(FxCmd::Enable { bus: BusId::Deck(d as u8), slot, on: true });
        }
    }
    let mut out = vec![0.0f32; 256 * 6];
    let mut m = Meter { worst: 0.0, total: 0.0, audio: 0.0, allocs: 0 };
    m.run(&mut e, &mut out, 15.0);
    println!("4 decks + 12 effets : {:.1} % en moyenne, pic {:.1} %", 100.0 * m.total / m.audio, 100.0 * m.worst);
    assert_eq!(m.allocs, 0);
    assert!(m.total / m.audio < 0.5);
}
