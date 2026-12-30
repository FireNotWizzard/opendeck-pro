//! Accès aux périphériques réels : énumération à chaud, lecture HID et ports MIDI.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender as InSender;
use hidapi::HidApi;
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

use crate::hub::{DeviceStatus, HidInfo, In, Link};
use crate::mapping::UsbId;
use crate::mk2::layout;

type Wanted = Arc<Mutex<Vec<UsbId>>>;

/// Recherche de contrôleurs. Tous les accès passent par un seul fil, qui vit autant que le processus :
/// sur macOS, le gestionnaire HID et le client CoreMIDI restent attachés à la boucle d'événements du
/// premier fil qui les utilise. Si ce fil se termine, l'énumération suivante lit un objet libéré.
pub struct Scanner {
    id: u64,
    now: Arc<AtomicBool>,
    ctl: Sender<Ctl>,
    /// Appareils sans MIDI que les profils de l'utilisateur demandent d'ouvrir.
    wanted: Wanted,
}

enum Ctl {
    Add { id: u64, tx: InSender<In>, now: Arc<AtomicBool>, wanted: Wanted },
    List { reply: Sender<Vec<HidInfo>> },
    Remove { id: u64, done: Sender<()> },
}

struct Watch {
    id: u64,
    now: Arc<AtomicBool>,
    last: Instant,
    /// Prévenu une fois, quand la première recherche est finie, même sans rien trouver.
    first: Option<InSender<In>>,
    hid: HidScan,
    midi: MidiScan,
}

/// Fil partagé, lancé au premier besoin et jamais arrêté.
fn service() -> std::io::Result<Sender<Ctl>> {
    static CTL: Mutex<Option<Sender<Ctl>>> = Mutex::new(None);
    let mut g = CTL.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(c) = &*g {
        return Ok(c.clone());
    }
    let (tx, rx) = channel();
    std::thread::Builder::new().name("odp-hw-scan".into()).spawn(move || serve(&rx))?;
    *g = Some(tx.clone());
    Ok(tx)
}

fn serve(rx: &Receiver<Ctl>) {
    let mut watches: Vec<Watch> = vec![];
    loop {
        // Personne à servir : le fil dort sans consommer.
        let msg = if watches.is_empty() {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(Duration::from_millis(50))
        };
        match msg {
            Ok(Ctl::List { reply }) => {
                let _ = reply.send(list_hid());
            }
            Ok(Ctl::Add { id, tx, now, wanted }) => {
                let (hid, midi) = (HidScan::new(tx.clone(), wanted), MidiScan::new(tx.clone()));
                watches.push(Watch { id, now, last: Instant::now(), first: Some(tx), hid, midi });
            }
            Ok(Ctl::Remove { id, done }) => {
                watches.retain(|w| w.id != id);
                let _ = done.send(());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        for w in &mut watches {
            if w.now.swap(false, Ordering::AcqRel) || w.last.elapsed() > Duration::from_millis(1_500) {
                w.last = Instant::now();
                w.hid.scan();
                w.midi.scan();
                if let Some(tx) = w.first.take() {
                    let _ = tx.send(In::Cmd(crate::HubCmd::Rescan));
                }
            }
        }
    }
}

impl Scanner {
    pub fn start(tx: InSender<In>) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (id, now) = (NEXT.fetch_add(1, Ordering::Relaxed), Arc::new(AtomicBool::new(true)));
        let (ctl, wanted) = (service()?, Wanted::default());
        ctl.send(Ctl::Add { id, tx, now: now.clone(), wanted: wanted.clone() }).map_err(std::io::Error::other)?;
        Ok(Self { id, now, ctl, wanted })
    }

    pub fn want(&self, ids: Vec<UsbId>) {
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = ids;
        self.rescan();
    }

    /// Appareils HID branchés, hors claviers, souris et clés de sécurité.
    pub fn list(&self, reply: Sender<Vec<HidInfo>>) {
        let _ = self.ctl.send(Ctl::List { reply });
    }

    pub fn rescan(&self) {
        self.now.store(true, Ordering::Release);
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        let (done, wait) = channel();
        if self.ctl.send(Ctl::Remove { id: self.id, done }).is_ok() {
            // Les ports sont refermés au retour : l'appelant peut les rouvrir aussitôt.
            let _ = wait.recv_timeout(Duration::from_secs(5));
        }
    }
}

/// Saisie et sécurité : jamais ouverts, jamais proposés, même si un profil importé les nomme.
fn private(d: &hidapi::DeviceInfo) -> bool {
    matches!((d.usage_page(), d.usage()), (0x01, 0x02 | 0x06 | 0x07) | (0x0D, _) | (0xF1D0, _))
}

fn hid_name(d: &hidapi::DeviceInfo) -> String {
    let clean = |s: Option<&str>| s.unwrap_or("").trim().to_string();
    let (maker, product) = (clean(d.manufacturer_string()), clean(d.product_string()));
    if product.is_empty() {
        format!("USB {:04x}:{:04x}", d.vendor_id(), d.product_id())
    } else if maker.is_empty() || product.to_lowercase().starts_with(&maker.to_lowercase()) {
        product
    } else {
        format!("{maker} {product}")
    }
}

/// Parcours complet, seulement quand l'utilisateur le demande.
fn list_hid() -> Vec<HidInfo> {
    HidApi::disable_device_discovery();
    let Ok(mut api) = HidApi::new() else { return vec![] };
    if api.add_devices(0, 0).is_err() {
        return vec![];
    }
    let id = |d: &hidapi::DeviceInfo| UsbId { vendor: d.vendor_id(), product: d.product_id() };
    // Un récepteur sans fil regroupe souvent souris et clavier sous le même identifiant : on l'écarte en entier.
    let hidden: Vec<UsbId> = api.device_list().filter(|d| private(d)).map(id).collect();
    let mut v: Vec<HidInfo> = vec![];
    for d in api.device_list() {
        let usb = id(d);
        if usb.vendor > 0 && !hidden.contains(&usb) && !v.iter().any(|x| x.usb == usb) {
            v.push(HidInfo { usb, name: hid_name(d) });
        }
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// Vrai si le descripteur de l'appareil numérote ses rapports : leur premier octet n'est alors pas une donnée.
fn numbered(desc: &[u8]) -> bool {
    let mut i = 0;
    while let Some(b) = desc.get(i) {
        if b & 0xFC == 0x84 {
            return true;
        }
        i += match b {
            0xFE => 3 + desc.get(i + 1).copied().unwrap_or(0) as usize,
            _ => 1 + [0, 1, 2, 4][(b & 3) as usize],
        };
    }
    false
}

struct HidScan {
    tx: InSender<In>,
    wanted: Wanted,
    api: Option<HidApi>,
    /// Appareils ouverts : le drapeau passe à faux quand la lecture s'arrête, ou pour l'arrêter.
    open: HashMap<String, (Arc<AtomicBool>, JoinHandle<()>)>,
}

impl Drop for HidScan {
    fn drop(&mut self) {
        // macOS ouvre l'appareil en exclusivité : il doit être rendu avant qu'une autre recherche commence.
        for (alive, thread) in std::mem::take(&mut self.open).into_values() {
            alive.store(false, Ordering::Release);
            let _ = thread.join();
        }
    }
}

impl HidScan {
    fn new(tx: InSender<In>, wanted: Wanted) -> Self {
        // Seuls les contrôleurs connus ou demandés sont énumérés ensuite (`scan`).
        HidApi::disable_device_discovery();
        let api = HidApi::new().map_err(|e| tracing::warn!(error = %e, "HID indisponible")).ok();
        Self { tx, wanted, api, open: HashMap::new() }
    }

    fn scan(&mut self) {
        let Some(api) = &mut self.api else { return };
        let l = layout();
        let driver = |u: &UsbId| u.vendor == l.usb.vendor && l.usb.products.contains(&u.product);
        let mut ids: Vec<UsbId> = l.usb.products.iter().map(|p| UsbId { vendor: l.usb.vendor, product: *p }).collect();
        ids.extend(self.wanted.lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|u| !driver(u)));
        // Chaque appareil est nommé : on n'ouvre jamais claviers ni clés de sécurité.
        if api.reset_devices().is_err() {
            return;
        }
        for u in &ids {
            let _ = api.add_devices(u.vendor, u.product);
        }
        self.open.retain(|_, (alive, _)| alive.load(Ordering::Acquire));
        let found: Vec<_> = api.device_list().filter(|d| !private(d)).cloned().collect();
        for d in found {
            let key = format!("hid:{}", d.path().to_string_lossy());
            if self.open.contains_key(&key) {
                continue;
            }
            let usb = UsbId { vendor: d.vendor_id(), product: d.product_id() };
            let own = driver(&usb);
            let mut status = DeviceStatus {
                name: if own { l.name.clone() } else { hid_name(&d) },
                transport: "hid".into(),
                connected: true,
                usb: (!own).then_some(usb),
                ..DeviceStatus::default()
            };
            match d.open_device(api) {
                Ok(dev) => {
                    let alive = Arc::new(AtomicBool::new(true));
                    let (otx, orx) = channel::<Vec<u8>>();
                    let (tx, a, k) = (self.tx.clone(), alive.clone(), key.clone());
                    let spawned = std::thread::Builder::new()
                        .name("odp-hid".into())
                        .spawn(move || hid_loop(&dev, &k, &tx, &orx, &a));
                    if let Ok(thread) = spawned {
                        self.open.insert(key.clone(), (alive, thread));
                        let _ = self.tx.send(In::Opened {
                            key,
                            status,
                            out: otx,
                            link: if own { Link::Driver } else { Link::Hid },
                        });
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

fn hid_loop(dev: &hidapi::HidDevice, key: &str, tx: &InSender<In>, out: &Receiver<Vec<u8>>, alive: &AtomicBool) {
    let mut buf = [0u8; 1_024];
    let numbered = {
        let mut desc = [0u8; 4_096];
        dev.get_report_descriptor(&mut desc).is_ok_and(|n| numbered(&desc[..n.min(4_096)]))
    };
    while alive.load(Ordering::Acquire) {
        while let Ok(f) = out.try_recv() {
            if let Err(e) = dev.write(&f) {
                tracing::debug!(error = %e, "voyants non transmis");
            }
        }
        match dev.read_timeout(&mut buf, 4) {
            Ok(0) => {}
            Ok(n) => {
                if tx.send(In::Hid { key: key.into(), data: buf[..n].to_vec(), numbered }).is_err() {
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
    tx: InSender<In>,
    open: HashMap<String, MidiInputConnection<()>>,
}

impl MidiScan {
    fn new(tx: InSender<In>) -> Self {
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
            let (tx, id) = (self.tx.clone(), Arc::<str>::from(k.as_str()));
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
                ..DeviceStatus::default()
            };
            match conn {
                Ok(c) => {
                    self.open.insert(k.clone(), c);
                    let (otx, orx) = channel::<Vec<u8>>();
                    if let Some(out) = open_output(&name) {
                        let _ =
                            std::thread::Builder::new().name("odp-midi-out".into()).spawn(move || midi_out(out, &orx));
                    }
                    let _ = self.tx.send(In::Opened { key: k, status, out: otx, link: Link::Midi });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_numbers_are_read_from_the_descriptor() {
        // Page fabricant, un rapport numéroté 1 ; puis le même sans numéro, avec 0x85 comme simple donnée.
        assert!(numbered(&[0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x01, 0x75, 0x08, 0xC0]));
        assert!(!numbered(&[0x06, 0x85, 0xFF, 0x09, 0x85, 0xA1, 0x01, 0x75, 0x08, 0xC0]));
        assert!(!numbered(&[]));
    }

    /// Plusieurs recherches qui démarrent et s'arrêtent depuis des fils différents : sur macOS, c'est ce qui
    /// arrêtait brutalement le processus quand chacune avait son propre fil.
    #[test]
    fn scans_restart_from_any_thread() {
        let t: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..5 {
                        let (tx, _rx) = crossbeam_channel::unbounded();
                        let s = Scanner::start(tx).unwrap();
                        s.rescan();
                        std::thread::sleep(Duration::from_millis(30));
                    }
                })
            })
            .collect();
        t.into_iter().for_each(|t| t.join().unwrap());
    }
}
