//! Accès aux périphériques réels : énumération à chaud, lecture HID et ports MIDI.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hidapi::HidApi;
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

use crate::hub::{DeviceStatus, In};
use crate::mk2::layout;

pub struct Scanner {
    stop: Arc<AtomicBool>,
    now: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Scanner {
    pub fn start(tx: Sender<In>) -> std::io::Result<Self> {
        let (stop, now) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(true)));
        let (s, n) = (stop.clone(), now.clone());
        let thread = std::thread::Builder::new().name("odp-hw-scan".into()).spawn(move || {
            let mut hid = HidScan::new(tx.clone());
            let mut midi = MidiScan::new(tx);
            let mut last = Instant::now();
            while !s.load(Ordering::Acquire) {
                if n.swap(false, Ordering::AcqRel) || last.elapsed() > Duration::from_millis(1_500) {
                    last = Instant::now();
                    hid.scan();
                    midi.scan();
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        })?;
        Ok(Self { stop, now, thread: Some(thread) })
    }

    pub fn rescan(&self) {
        self.now.store(true, Ordering::Release);
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct HidScan {
    tx: Sender<In>,
    api: Option<HidApi>,
    open: HashMap<String, Arc<AtomicBool>>,
}

impl HidScan {
    fn new(tx: Sender<In>) -> Self {
        // Seul le fabricant du Mk2 est énuméré ensuite (`scan`).
        HidApi::disable_device_discovery();
        let api = HidApi::new().map_err(|e| tracing::warn!(error = %e, "HID indisponible")).ok();
        Self { tx, api, open: HashMap::new() }
    }

    fn scan(&mut self) {
        let Some(api) = &mut self.api else { return };
        let l = layout();
        // Un seul fabricant est interrogé : on n'ouvre jamais claviers ni clés de sécurité.
        if api.reset_devices().is_err() || api.add_devices(l.usb.vendor, 0).is_err() {
            return;
        }
        self.open.retain(|_, alive| alive.load(Ordering::Acquire));
        let found: Vec<_> = api.device_list().filter(|d| l.usb.products.contains(&d.product_id())).cloned().collect();
        for d in found {
            let key = format!("hid:{}", d.path().to_string_lossy());
            if self.open.contains_key(&key) {
                continue;
            }
            let mut status = DeviceStatus {
                name: l.name.clone(),
                transport: "hid".into(),
                connected: true,
                profile: None,
                problem: None,
            };
            match d.open_device(api) {
                Ok(dev) => {
                    let alive = Arc::new(AtomicBool::new(true));
                    let (otx, orx) = channel::<Vec<u8>>();
                    let (tx, a, k) = (self.tx.clone(), alive.clone(), key.clone());
                    let spawned = std::thread::Builder::new()
                        .name("odp-mk2-hid".into())
                        .spawn(move || hid_loop(&dev, &k, &tx, &orx, &a));
                    if spawned.is_ok() {
                        self.open.insert(key.clone(), alive);
                        let _ = self.tx.send(In::Opened { key, status, out: otx, mk2_hid: true });
                    }
                }
                Err(e) => {
                    status.connected = false;
                    status.problem = Some(if cfg!(target_os = "linux") {
                        "Accès USB refusé. Lancez deploy/linux/install-udev.sh puis rebranchez le contrôleur.".into()
                    } else {
                        format!("Ouverture impossible : {e}")
                    });
                    let _ = self.tx.send(In::Problem { key, status: Some(status) });
                }
            }
        }
    }
}

fn hid_loop(dev: &hidapi::HidDevice, key: &str, tx: &Sender<In>, out: &Receiver<Vec<u8>>, alive: &AtomicBool) {
    let mut buf = [0u8; 64];
    loop {
        while let Ok(f) = out.try_recv() {
            if let Err(e) = dev.write(&f) {
                tracing::debug!(error = %e, "voyants Mk2 non transmis");
            }
        }
        match dev.read_timeout(&mut buf, 4) {
            Ok(0) => {}
            Ok(n) => {
                if tx.send(In::Hid { key: key.into(), data: buf[..n].to_vec() }).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    alive.store(false, Ordering::Release);
    let _ = tx.send(In::Closed { key: key.into() });
}

struct MidiScan {
    tx: Sender<In>,
    open: HashMap<String, MidiInputConnection<()>>,
}

impl MidiScan {
    fn new(tx: Sender<In>) -> Self {
        Self { tx, open: HashMap::new() }
    }

    fn scan(&mut self) {
        let Ok(probe) = MidiInput::new("OpenDeck Pro") else { return };
        let ports = probe.ports();
        let names: Vec<(String, _)> = ports
            .iter()
            .filter_map(|p| Some((probe.port_name(p).ok()?, p.clone())))
            // Ports virtuels du système et nos propres connexions.
            .filter(|(n, _)| !n.contains("Midi Through") && !n.contains("OpenDeck Pro") && !n.contains("RtMidi"))
            .collect();
        let gone: Vec<String> =
            self.open.keys().filter(|k| !names.iter().any(|(n, p)| **k == key(n, &p.id()))).cloned().collect();
        for k in gone {
            if let Some(c) = self.open.remove(&k) {
                c.close();
            }
            let _ = self.tx.send(In::Closed { key: k });
        }
        for (name, port) in names {
            let k = key(&name, &port.id());
            if self.open.contains_key(&k) {
                continue;
            }
            let Ok(mut inp) = MidiInput::new("OpenDeck Pro") else { return };
            inp.ignore(Ignore::All);
            let (tx, id) = (self.tx.clone(), k.clone());
            let conn = inp.connect(
                &port,
                "opendeck-in",
                move |_, m, ()| {
                    if !m.is_empty() {
                        let mut data = [0u8; 3];
                        let len = m.len().min(3);
                        data[..len].copy_from_slice(&m[..len]);
                        let _ = tx.send(In::Midi { port: id.clone(), data, len });
                    }
                },
                (),
            );
            let mut status = DeviceStatus {
                name: name.clone(),
                transport: "midi".into(),
                connected: true,
                profile: None,
                problem: None,
            };
            match conn {
                Ok(c) => {
                    self.open.insert(k.clone(), c);
                    let (otx, orx) = channel::<Vec<u8>>();
                    if let Some(out) = open_output(&name) {
                        let _ =
                            std::thread::Builder::new().name("odp-midi-out".into()).spawn(move || midi_out(out, &orx));
                    }
                    let _ = self.tx.send(In::Opened { key: k, status, out: otx, mk2_hid: false });
                }
                Err(e) => {
                    status.connected = false;
                    status.problem = Some(format!("port MIDI occupé ou inaccessible : {e}"));
                    let _ = self.tx.send(In::Problem { key: k, status: Some(status) });
                }
            }
        }
    }
}

fn key(name: &str, id: &str) -> String {
    format!("midi:{name}:{id}")
}

/// Sortie MIDI du même appareil. Sous Linux le nom porte un numéro de port qui peut différer.
fn open_output(name: &str) -> Option<MidiOutputConnection> {
    let base = |n: &str| n.split(':').next().unwrap_or(n).trim().to_lowercase();
    let out = MidiOutput::new("OpenDeck Pro").ok()?;
    let ports = out.ports();
    let named: Vec<_> = ports.iter().filter_map(|p| Some((out.port_name(p).ok()?, p))).collect();
    let port = named
        .iter()
        .find(|(n, _)| n == name)
        .or_else(|| named.iter().find(|(n, _)| base(n) == base(name)))
        .map(|(_, p)| (*p).clone())?;
    out.connect(&port, "opendeck-out").ok()
}

fn midi_out(mut c: MidiOutputConnection, rx: &Receiver<Vec<u8>>) {
    while let Ok(m) = rx.recv() {
        if c.send(&m).is_err() {
            break;
        }
    }
    c.close();
}
