use std::sync::atomic::Ordering::SeqCst;

use super::driver::{Buffers, selector};
use super::fake::{CALLS, CONSOLE, HEARD, LOADED, PANELS, PLUGGED, STEREO};
use super::*;
use crate::commands::DeckCmd;
use crate::control::EngineHandle;
use crate::device::{AudioIo, DeviceConfig, list_devices};

/// Le flux ASIO est unique dans le programme : ces tests passent un par un.
static ONE: Mutex<()> = Mutex::new(());

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(8);
    while !f() {
        assert!(Instant::now() < limit, "trop long : {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn config(output: &str) -> DeviceConfig {
    DeviceConfig { output: Some(format!("{PREFIX}{output}")), ..Default::default() }
}

fn tone(h: &EngineHandle) {
    let tone: Vec<crate::Frame> = (0..48_000 * 20).map(|i| [(i as f32 * 0.05).sin() * 0.5; 2]).collect();
    let track = crate::deck::LoadedTrack {
        load_id: 0,
        audio: Arc::new(crate::buffer::TrackBuffer::from_frames(48_000, &tone)),
        grid: None,
        stems: None,
        gain_db: 0.0,
        cue_sec: 0.0,
        hotcues: [None; crate::NUM_HOTCUES],
    };
    h.load(0, track);
    h.deck(0, DeckCmd::Fader { value: 1.0 });
    h.deck(0, DeckCmd::Cue { on: true });
    h.deck(0, DeckCmd::Play);
}

#[test]
fn buffer_sizes_follow_the_driver() {
    let b = |min, max, preferred, step| Buffers { min, max, preferred, step };
    assert_eq!(b(64, 1_024, 256, -1).nearest(300), 256);
    assert_eq!(b(64, 1_024, 256, -1).nearest(5_000), 1_024);
    assert_eq!(b(100, 500, 240, 100).nearest(290), 300);
    assert_eq!(b(100, 500, 240, 100).nearest(240), 240);
    assert_eq!(b(256, 256, 256, 0).nearest(64), 256);
}

#[test]
fn plays_room_and_phones_and_survives_the_cable() {
    let _one = ONE.lock();
    let (e, h) = EngineHandle::new(48_000);
    tone(&h);
    let mut io = AudioIo::start(e, h.clone(), DeviceConfig { buffer_frames: Some(200), ..config(CONSOLE) });
    let s = io.status().clone();
    assert_eq!((s.mode.as_str(), s.output_channels), ("real", 4), "{:?}", s.message);
    assert_eq!((s.device_rate, s.buffer_frames), (48_000, 256), "taille admise par le pilote");
    until("salle et casque", || HEARD.lock().unwrap().iter().all(|p| *p > 0.05));
    let known = list_devices().into_iter().find(|d| d.id == format!("{PREFIX}{CONSOLE}")).unwrap();
    assert_eq!(known.sample_rates, [44_100, 48_000, 88_200, 96_000], "toutes, même pendant la lecture");
    assert_eq!((known.host.as_str(), known.known, known.outputs, known.inputs), (HOST, true, 4, 6));

    // Le pilote demande une réouverture après un réglage dans sa fenêtre.
    control_panel(CONSOLE).unwrap();
    until("fenêtre", || PANELS.load(SeqCst) == 1);
    let calls = CALLS.lock().unwrap().unwrap();
    let ask = |what, value| (calls.message)(what, value, std::ptr::null_mut(), std::ptr::null_mut());
    assert_eq!(ask(selector::SUPPORTED, selector::RESET), 1);
    assert_eq!(ask(selector::ENGINE_VERSION, 0), 2);
    assert_eq!(ask(selector::RESET, 0), 1);
    until("réouverture", || io.supervise());
    assert_eq!(io.status().mode, "real", "{:?}", io.status().message);

    // Câble arraché : la musique continue sur la sortie virtuelle, puis revient.
    PLUGGED.store(false, SeqCst);
    until("débranchement", || io.supervise());
    assert_eq!(io.status().mode, "lost");
    let at = h.state().frames;
    until("lecture sans carte", || h.state().frames > at + 4_800);
    PLUGGED.store(true, SeqCst);
    until("retour", || io.supervise());
    assert_eq!(io.status().mode, "real", "{:?}", io.status().message);
    assert!(h.state().decks[0].playing && h.state().decks[0].fader > 0.99);

    // Un autre pilote prend la suite, puis tout est rendu.
    io.reconfigure(config(STEREO)).unwrap();
    assert_eq!(io.status().output_channels, 2);
    assert_eq!(LOADED.load(SeqCst), 1);
    assert!(io.reconfigure(config("Pilote désinstallé")).is_err());
    until("pilote rendu", || LOADED.load(SeqCst) == 0);
}

#[test]
fn input_and_output_share_the_card() {
    let _one = ONE.lock();
    let (e, h) = EngineHandle::new(48_000);
    let cfg = DeviceConfig { input: Some(format!("{PREFIX}{CONSOLE}")), sample_rate: Some(44_100), ..config(CONSOLE) };
    let mut io = AudioIo::start(e, h, cfg);
    assert_eq!(io.status().message, None);
    assert_eq!(io.status().input.as_deref(), Some("Console d'essai 4 voies"));
    assert_eq!(LOADED.load(SeqCst), 1);
    // Un second pilote ne peut pas servir au casque en même temps, et l'application le dit.
    let phones = Some(format!("{PREFIX}{STEREO}"));
    io.reconfigure(DeviceConfig { phones, ..config(CONSOLE) }).unwrap();
    assert!(io.status().message.as_ref().is_some_and(|m| m.contains("un seul pilote")), "{:?}", io.status().message);
    drop(io);

    let d = find(CONSOLE).unwrap();
    let cfg = d.default_input_config().unwrap();
    assert_eq!(cfg.channels(), 4, "entrées utiles seulement");
    let got = Arc::new(Mutex::new([0.0f32; 4]));
    let to = got.clone();
    let s = d.build_input_stream(
        cfg.config(),
        move |b: &[f32], _: &InputCallbackInfo| to.lock().copy_from_slice(&b[b.len() - 4..]),
        |_| {},
        None,
    );
    let s = s.unwrap();
    s.play().unwrap();
    let want = [0.1f32, 0.2, 0.3, 0.4];
    until("entrées", || got.lock().iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4));
    drop(s);
    until("pilote rendu", || LOADED.load(SeqCst) == 0);
}
