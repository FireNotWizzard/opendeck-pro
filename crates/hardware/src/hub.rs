//! Fil unique qui relie contrôleurs réels, simulateur, profils et application.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::action::{ActionEvent, AppView};
use crate::builtin;
use crate::learn::{HidLearner, Learned, Learner, Need};
use crate::mapping::{Mapper, MidiMsg, Profile, UsbId};
use crate::mk2::{ButtonMode, Decoder, LedState, Mk2Config, Mk2Driver, Mk2Sim, SimInput, SimState, layout};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SimTransport {
    #[default]
    Hid,
    Midi,
}

#[derive(Clone, Debug)]
pub enum HubCmd {
    View(Box<AppView>),
    Profiles(Vec<Profile>),
    Mk2(Mk2Config),
    /// Démarre l'apprentissage d'une commande de la nature voulue, ou l'arrête.
    Learn(Option<Need>),
    /// Recopie les messages bruts reçus, pour l'écran de diagnostic.
    Monitor(bool),
    /// Test de la console : les gestes sont lus sans agir sur les decks. Expire au bout de [`QUIET`] sans
    /// renouvellement : une fenêtre fermée brutalement ne doit pas laisser une console muette en plein set.
    Quiet(bool),
    Simulator(Option<SimTransport>),
    Sim(SimInput),
    Rescan,
}

/// D'où vient la prise en charge d'un contrôleur branché.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Support {
    /// À configurer.
    #[default]
    None,
    /// Profil fait par l'utilisateur.
    User,
    /// Profil fourni avec l'application.
    Builtin,
    /// Pilote dédié, avec réglage fin et calibration.
    Driver,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStatus {
    /// Nom lisible, sans les numéros que chaque système ajoute.
    pub name: String,
    /// `hid`, `midi`, `simulator`
    pub transport: String,
    pub connected: bool,
    /// Profil appliqué, ou `None` si l'appareil n'est pas encore configuré.
    pub profile: Option<String>,
    pub support: Support,
    /// Pour un contrôleur USB sans MIDI.
    pub usb: Option<UsbId>,
    pub problem: Option<String>,
}

/// Appareil USB HID proposé à l'utilisateur quand son contrôleur n'a pas de port MIDI.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HidInfo {
    pub usb: UsbId,
    pub name: String,
}

/// Nom d'un port tel qu'on le lit sur l'appareil : « DDJ-FLX4:DDJ-FLX4 MIDI 1 24:0 » sous Linux, « 2- DDJ-FLX4 » sous
/// Windows. Les numéros changent d'un branchement à l'autre et ne doivent pas entrer dans un profil.
pub fn clean_name(port: &str) -> String {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut s = port.trim();
    if let Some((head, tail)) = s.rsplit_once(' ')
        && tail.split_once(':').is_some_and(|(a, b)| digits(a) && digits(b))
    {
        s = head.split_once(':').map_or(head, |(client, _)| client);
    }
    if let Some((n, rest)) = s.split_once("- ")
        && digits(n)
    {
        s = rest;
    }
    if s.trim().is_empty() { port.trim().to_string() } else { s.trim().to_string() }
}

#[derive(Clone, Debug)]
pub enum HwEvent {
    Action(ActionEvent),
    Devices(Vec<DeviceStatus>),
    /// (appareil, commande apprise)
    Learned(DeviceStatus, Learned),
    /// (appareil, octets)
    Raw(String, Vec<u8>),
    Sim(SimState),
    /// Mode des boutons, mode vinyle et deck visé, par côté : pour l'affichage à l'écran.
    Mk2Mode([(ButtonMode, bool, u8); 2]),
}

/// Messages internes venant des fils d'entrée.
pub(crate) enum In {
    Cmd(HubCmd),
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    Midi {
        port: String,
        data: [u8; 3],
        len: usize,
    },
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    Hid {
        key: String,
        data: Vec<u8>,
        /// Le premier octet est un numéro de rapport.
        numbered: bool,
    },
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    Opened {
        key: String,
        status: DeviceStatus,
        out: Sender<Vec<u8>>,
        link: Link,
    },
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    Closed {
        key: String,
    },
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    Problem {
        key: String,
        status: Option<DeviceStatus>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Link {
    Midi,
    /// Rapport HID lu par le pilote dédié.
    Driver,
    /// Rapport HID lu par un profil.
    Hid,
}

struct Unit {
    status: DeviceStatus,
    /// Nom complet donné par le système.
    port: String,
    link: Link,
    /// Dernier rapport HID de chaque numéro : sert de point de comparaison.
    reports: HashMap<u8, Vec<u8>>,
    out: Option<Sender<Vec<u8>>>,
    logic: Logic,
}

enum Logic {
    Mk2 { decoder: Decoder, driver: Box<Mk2Driver>, leds: Option<LedState>, midi: bool },
    Mapped(Box<Mapper>),
    Unknown,
}

pub struct Hub {
    tx: Sender<In>,
    thread: Option<JoinHandle<()>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(feature = "native")]
    scan: Option<crate::native::Scanner>,
}

const SIM: &str = "simulateur";
/// Nom du contrôleur simulé, tel que l'utilisateur le voit.
const VIRTUAL: &str = "Contrôleur virtuel";
const QUIET: Duration = Duration::from_secs(60);

impl Hub {
    /// `on_event` est appelé depuis le fil du hub : il doit rendre la main vite.
    pub fn start(on_event: impl FnMut(HwEvent) + Send + 'static) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::Builder::new()
            .name("odp-hardware".into())
            .spawn(move || Worker::new(Box::new(on_event)).run(rx, &s))?;
        #[cfg(feature = "native")]
        let scan = crate::native::Scanner::start(tx.clone())
            .map_err(|e| tracing::warn!(error = %e, "recherche de contrôleurs indisponible"))
            .ok();
        Ok(Self {
            tx,
            thread: Some(thread),
            stop,
            #[cfg(feature = "native")]
            scan,
        })
    }

    /// Appareils USB sans MIDI parmi lesquels l'utilisateur peut désigner son contrôleur.
    /// La réponse arrive plus tard : l'appelant n'a pas à garder le hub pendant la recherche.
    pub fn hid_devices(&self) -> Receiver<Vec<HidInfo>> {
        let (reply, answer) = channel();
        #[cfg(feature = "native")]
        if let Some(s) = &self.scan {
            s.list(reply);
            return answer;
        }
        let _ = reply.send(vec![]);
        answer
    }

    pub fn send(&self, c: HubCmd) {
        #[cfg(feature = "native")]
        if let Some(s) = &self.scan {
            match &c {
                HubCmd::Rescan => s.rescan(),
                HubCmd::Profiles(p) => s.want(p.iter().filter_map(|p| p.usb).collect()),
                _ => {}
            }
        }
        let _ = self.tx.send(In::Cmd(c));
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Worker {
    emit: Box<dyn FnMut(HwEvent) + Send>,
    units: HashMap<String, Unit>,
    profiles: Vec<Profile>,
    config: Mk2Config,
    view: AppView,
    learner: Option<(Learner, HidLearner, Instant)>,
    monitor: bool,
    quiet: Option<Instant>,
    /// Dernier appareil manipulé pendant un apprentissage.
    touched: Option<String>,
    sim: Option<(Mk2Sim, SimTransport)>,
    start: Instant,
    last_mode: Option<[(ButtonMode, bool, u8); 2]>,
}

impl Worker {
    fn new(emit: Box<dyn FnMut(HwEvent) + Send>) -> Self {
        Self {
            emit,
            units: HashMap::new(),
            profiles: vec![],
            config: Mk2Config::default(),
            view: AppView::default(),
            learner: None,
            monitor: false,
            quiet: None,
            touched: None,
            sim: None,
            start: Instant::now(),
            last_mode: None,
        }
    }

    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn run(mut self, rx: Receiver<In>, stop: &std::sync::atomic::AtomicBool) {
        let mut next = Instant::now();
        while !stop.load(std::sync::atomic::Ordering::Acquire) {
            let wait = next.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(m) => self.handle(m),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if Instant::now() >= next {
                next = Instant::now() + Duration::from_millis(5);
                self.tick();
            }
        }
    }

    fn act(&mut self, ev: Vec<ActionEvent>) {
        // Pendant un apprentissage ou un test, les contrôles ne doivent rien déclencher.
        if self.learner.is_none() && self.quiet.is_none_or(|t| t.elapsed() > QUIET) {
            ev.into_iter().for_each(|e| (self.emit)(HwEvent::Action(e)));
        }
    }

    /// Les octets sont signés du nom que l'utilisateur voit dans la liste des contrôleurs.
    fn raw(&mut self, key: &str, bytes: Vec<u8>) {
        let name = self.units.get(key).map_or_else(|| key.to_string(), |u| u.status.name.clone());
        (self.emit)(HwEvent::Raw(name, bytes));
    }

    fn handle(&mut self, m: In) {
        match m {
            In::Cmd(c) => self.command(c),
            In::Midi { port, data, len } => {
                if self.monitor {
                    self.raw(&port, data[..len].to_vec());
                }
                self.midi(&port, &data[..len]);
            }
            In::Hid { key, data, numbered } => {
                if self.monitor {
                    self.raw(&key, data.clone());
                }
                self.hid(&key, &data, numbered);
            }
            In::Opened { key, status, out, link } => self.open(key, status, Some(out), link),
            In::Closed { key } => {
                if self.units.remove(&key).is_some() {
                    self.publish();
                }
            }
            In::Problem { key, status } => {
                let changed = match status {
                    Some(s) => {
                        let same = self.units.get(&key).is_some_and(|u| u.status == s);
                        if !same {
                            let port = s.name.clone();
                            self.units.insert(
                                key,
                                Unit {
                                    status: s,
                                    port,
                                    link: Link::Midi,
                                    reports: HashMap::new(),
                                    out: None,
                                    logic: Logic::Unknown,
                                },
                            );
                        }
                        !same
                    }
                    None => self.units.get(&key).is_some_and(|u| u.out.is_none()) && self.units.remove(&key).is_some(),
                };
                if changed {
                    self.publish();
                }
            }
        }
    }

    fn logic_for(&self, status: &DeviceStatus, port: &str, link: Link) -> (Logic, Support) {
        let mapped = |p: &Profile| Logic::Mapped(Box::new(Mapper::new(p.clone())));
        let driver = || Logic::Mk2 {
            decoder: Decoder::default(),
            driver: Box::new(Mk2Driver::new(self.config.clone())),
            leds: None,
            midi: link == Link::Midi,
        };
        let named = |p: &&Profile| p.matches(port) || p.matches(&status.name);
        match link {
            Link::Driver => return (driver(), Support::Driver),
            Link::Hid => {
                let own = self.profiles.iter().find(|p| p.usb.is_some() && p.usb == status.usb);
                return own.map_or((Logic::Unknown, Support::None), |p| (mapped(p), Support::User));
            }
            Link::Midi => {}
        }
        // Un profil créé par l'utilisateur prime sur la prise en charge intégrée.
        if let Some(p) = self.profiles.iter().find(named) {
            return (mapped(p), Support::User);
        }
        let lower = port.to_lowercase();
        if port == VIRTUAL || layout().midi_ports.iter().any(|p| lower.contains(&p.to_lowercase())) {
            return (driver(), Support::Driver);
        }
        match builtin::find(port) {
            Some(m) => (mapped(&m.profile), Support::Builtin),
            None => (Logic::Unknown, Support::None),
        }
    }

    fn open(&mut self, key: String, mut status: DeviceStatus, out: Option<Sender<Vec<u8>>>, link: Link) {
        let port = std::mem::take(&mut status.name);
        status.name = clean_name(&port);
        self.attach(key, status, port, out, link);
    }

    fn attach(
        &mut self,
        key: String,
        mut status: DeviceStatus,
        port: String,
        out: Option<Sender<Vec<u8>>>,
        link: Link,
    ) {
        let (logic, support) = self.logic_for(&status, &port, link);
        status.support = support;
        status.profile = match &logic {
            Logic::Mk2 { .. } => Some(layout().name.clone()),
            Logic::Mapped(m) => Some(m.profile.name.clone()),
            Logic::Unknown => None,
        };
        if let (Logic::Mk2 { midi: true, .. }, Some(o)) = (&logic, &out) {
            // Demande au boîtier la position actuelle de ses potentiomètres.
            let _ = o.send(layout().midi.init.to_vec());
        }
        self.units.insert(key, Unit { status, port, link, reports: HashMap::new(), out, logic });
        self.publish();
    }

    /// `port` absent : la commande vient du dernier appareil manipulé.
    fn learned(&mut self, port: Option<&str>, r: Learned) {
        self.learner = None;
        let port = port.map(str::to_string).or(self.touched.take()).unwrap_or_default();
        let from = self.units.get(&port).map(|u| u.status.clone()).unwrap_or_default();
        (self.emit)(HwEvent::Learned(from, r));
    }

    fn publish(&mut self) {
        let mut v: Vec<DeviceStatus> = self.units.values().map(|u| u.status.clone()).collect();
        v.sort_by(|a, b| a.name.cmp(&b.name).then(a.transport.cmp(&b.transport)));
        (self.emit)(HwEvent::Devices(v));
    }

    fn command(&mut self, c: HubCmd) {
        match c {
            HubCmd::View(v) => self.view = *v,
            HubCmd::Profiles(p) => {
                self.profiles = p;
                let keys: Vec<String> = self
                    .units
                    .iter()
                    .filter(|(k, u)| (u.out.is_some() || *k == SIM) && u.link != Link::Driver)
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in keys {
                    if let Some(u) = self.units.remove(&k) {
                        self.attach(k, u.status, u.port, u.out, u.link);
                    }
                }
            }
            HubCmd::Mk2(cfg) => {
                self.config = cfg.sanitized();
                for u in self.units.values_mut() {
                    if let Logic::Mk2 { driver, .. } = &mut u.logic {
                        driver.config = self.config.clone();
                    }
                }
            }
            HubCmd::Learn(need) => {
                self.learner = need.map(|n| (Learner::new(n), HidLearner::new(n), Instant::now()));
            }
            HubCmd::Monitor(on) => self.monitor = on,
            HubCmd::Quiet(on) => self.quiet = on.then(Instant::now),
            HubCmd::Simulator(t) => {
                self.sim = t.map(|t| (Mk2Sim::new(), t));
                self.units.remove(SIM);
                let Some(t) = t else {
                    self.publish();
                    return;
                };
                let status = DeviceStatus {
                    name: VIRTUAL.into(),
                    transport: "simulator".into(),
                    connected: true,
                    ..DeviceStatus::default()
                };
                // En MIDI, un profil de l'utilisateur s'y applique comme à un vrai port.
                let link = if t == SimTransport::Midi { Link::Midi } else { Link::Driver };
                self.attach(SIM.into(), status, VIRTUAL.into(), None, link);
                // Comme un vrai boîtier, le premier rapport donne la position des potentiomètres.
                if t == SimTransport::Hid
                    && let Some(r) = self.sim.as_ref().map(|s| s.0.report().to_vec())
                {
                    self.hid(SIM, &r, true);
                }
                self.publish_sim();
            }
            HubCmd::Sim(i) => {
                let Some((sim, t)) = &mut self.sim else { return };
                match sim.input(&i) {
                    Ok((report, midi)) => {
                        // Les contrôles absents du MIDI (joystick, Source) passent toujours en HID.
                        match (*t, midi) {
                            (SimTransport::Midi, Some(m)) => {
                                if self.monitor {
                                    self.raw(SIM, m.to_vec());
                                }
                                self.midi(SIM, &m);
                            }
                            (SimTransport::Midi, None) => {
                                tracing::debug!("ce contrôle n'existe pas en MIDI");
                            }
                            (SimTransport::Hid, _) => {
                                if self.monitor {
                                    self.raw(SIM, report.clone());
                                }
                                self.hid(SIM, &report, true);
                            }
                        }
                        self.publish_sim();
                    }
                    Err(e) => tracing::warn!(error = %e, "geste simulé refusé"),
                }
            }
            HubCmd::Rescan => self.publish(),
        }
    }

    fn publish_sim(&mut self) {
        if let Some((s, _)) = &self.sim {
            (self.emit)(HwEvent::Sim(s.state()));
        }
    }

    fn hid(&mut self, key: &str, data: &[u8], numbered: bool) {
        let now = self.now();
        let view = self.view;
        let (report, body) = match data {
            [id, body @ ..] if numbered => (*id, body),
            _ => (0, data),
        };
        let Some(u) = self.units.get_mut(key) else { return };
        let old = (u.link == Link::Hid).then(|| u.reports.insert(report, body.to_vec())).flatten();
        if u.link == Link::Hid
            && let Some((_, l, t)) = &mut self.learner
        {
            if let Some(o) = &old {
                l.before(report, o);
            }
            // Seul un vrai mouvement repousse la fin du geste : un fader au repos tremble sans arrêt.
            if l.feed(report, body) {
                *t = Instant::now();
                self.touched = Some(key.to_string());
            }
            return;
        }
        let mut ev = vec![];
        match &mut u.logic {
            Logic::Mk2 { decoder, driver, .. } => {
                for e in decoder.hid(data) {
                    ev.extend(driver.event(&e, now, &view));
                }
            }
            Logic::Mapped(m) => ev = m.hid(report, body, old.as_deref(), &view),
            Logic::Unknown => {}
        }
        self.act(ev);
    }

    fn midi(&mut self, port: &str, data: &[u8]) {
        let Some(m) = MidiMsg::parse(data) else { return };
        if let Some((l, _, t)) = &mut self.learner {
            *t = Instant::now();
            if let Some(r) = l.feed(m) {
                self.learned(Some(port), r);
            } else {
                self.touched = Some(port.to_string());
            }
            return;
        }
        let now = self.now();
        let view = self.view;
        // Si le Mk2 est déjà lu en HID, son port MIDI répéterait chaque geste.
        let hid_mk2 = self.units.iter().any(|(k, u)| k != SIM && matches!(u.logic, Logic::Mk2 { midi: false, .. }));
        let mut ev = vec![];
        match self.units.get_mut(port).map(|u| &mut u.logic) {
            Some(Logic::Mk2 { decoder, driver, .. }) if port == SIM || !hid_mk2 => {
                if let Some(e) = decoder.midi(m) {
                    ev = driver.event(&e, now, &view);
                }
            }
            Some(Logic::Mapped(map)) => ev = map.midi(m, &view),
            _ => {}
        }
        self.act(ev);
    }

    fn tick(&mut self) {
        let now = self.now();
        let mut ev = vec![];
        let mut sim_out: Vec<Vec<u8>> = vec![];
        let mut mode = None;
        for (k, u) in &mut self.units {
            let mut frames: Vec<Vec<u8>> = vec![];
            match &mut u.logic {
                Logic::Mk2 { driver, leds, midi, .. } => {
                    ev.extend(driver.tick(now));
                    let l = driver.leds(&self.view);
                    if leds.as_ref() != Some(&l) {
                        if *midi {
                            frames.extend(l.midi_diff(leds.as_ref()).into_iter().map(|m| m.to_vec()));
                        } else {
                            frames.push(l.to_hid());
                        }
                        *leds = Some(l);
                    }
                    mode = Some([0, 1].map(|s| (driver.mode(s), driver.vinyl(s), driver.deck(s))));
                }
                Logic::Mapped(m) => {
                    ev.extend(m.tick());
                    frames.extend(m.leds(&self.view).into_iter().map(|m| m.to_vec()));
                }
                Logic::Unknown => {}
            }
            if k == SIM {
                sim_out = frames;
            } else if let Some(o) = &u.out {
                frames.into_iter().for_each(|f| {
                    let _ = o.send(f);
                });
            }
        }
        if !sim_out.is_empty() {
            if let Some((s, t)) = &mut self.sim {
                for f in sim_out {
                    match (*t, <[u8; 3]>::try_from(f.as_slice())) {
                        (SimTransport::Midi, Ok(m)) => s.led_midi(m),
                        _ => s.led_hid(&f),
                    }
                }
            }
            self.publish_sim();
        }
        if mode.is_some() && mode != self.last_mode {
            self.last_mode = mode;
            if let Some(m) = mode {
                (self.emit)(HwEvent::Mk2Mode(m));
            }
        }
        if let Some((midi, hid, t)) = &mut self.learner {
            let calm = t.elapsed();
            let done = calm > Duration::from_millis(600);
            let quick = (calm > Duration::from_millis(150)).then(|| hid.button()).flatten();
            match quick.or_else(|| done.then(|| midi.settle().or_else(|| hid.settle())).flatten()) {
                Some(r) => self.learned(None, r),
                None if done => {
                    hid.restart();
                    *t = Instant::now();
                }
                None => {}
            }
        }
        self.act(ev);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use super::*;
    use crate::action::{Action, Value};
    use crate::mapping::{Binding, Kind, Source};

    /// Hub sans fil ni périphérique : on lui donne les messages qu'enverrait un vrai port.
    fn worker() -> (Worker, Receiver<HwEvent>) {
        let (tx, rx) = channel();
        let w = Worker::new(Box::new(move |e| {
            let _ = tx.send(e);
        }));
        (w, rx)
    }

    fn plug(w: &mut Worker, name: &str, link: Link, usb: Option<UsbId>) -> Receiver<Vec<u8>> {
        let (out, rx) = channel();
        let status = DeviceStatus { name: name.into(), connected: true, usb, ..DeviceStatus::default() };
        w.handle(In::Opened { key: name.into(), status, out, link });
        rx
    }

    fn devices(rx: &Receiver<HwEvent>) -> Vec<DeviceStatus> {
        rx.try_iter().filter_map(|e| if let HwEvent::Devices(d) = e { Some(d) } else { None }).last().unwrap()
    }

    fn midi(w: &mut Worker, port: &str, data: [u8; 3]) {
        w.handle(In::Midi { port: port.into(), data, len: 3 });
    }

    #[test]
    fn names_lose_what_changes_between_two_connections() {
        for (raw, clean) in [
            ("DDJ-FLX4:DDJ-FLX4 MIDI 1 24:0", "DDJ-FLX4"),
            ("2- DJControl Inpulse 500 MIDI", "DJControl Inpulse 500 MIDI"),
            ("nanoKONTROL2 SLIDER/KNOB", "nanoKONTROL2 SLIDER/KNOB"),
            (" 24:0", "24:0"),
        ] {
            assert_eq!(clean_name(raw), clean, "{raw}");
        }
    }

    #[test]
    fn any_midi_controller_can_be_learned_then_used() {
        let (mut w, rx) = worker();
        let port = "Boîte Inconnue:Boîte Inconnue MIDI 1 20:0";
        let out = plug(&mut w, port, Link::Midi, None);
        let d = devices(&rx);
        assert_eq!((d[0].name.as_str(), d[0].support), ("Boîte Inconnue", Support::None));

        w.command(HubCmd::Learn(Some(Need::Button)));
        midi(&mut w, port, [0x95, 40, 127]);
        midi(&mut w, port, [0x85, 40, 0]);
        let got = rx.try_iter().find_map(|e| if let HwEvent::Learned(d, l) = e { Some((d, l)) } else { None });
        let (from, l) = got.unwrap();
        assert_eq!((from.name.as_str(), l.source), ("Boîte Inconnue", Source::Note { channel: 5, number: 40 }));

        let play = Action::Play { deck: 2 };
        let led = crate::mapping::Led { action: play, target: l.source, on: 127, off: 0 };
        let bindings = vec![Binding { source: l.source, kind: l.kind, action: play, shift: None }];
        let p =
            Profile { name: "À moi".into(), ports: vec![from.name], bindings, leds: vec![led], ..Profile::default() };
        w.command(HubCmd::Profiles(vec![p]));
        assert_eq!(devices(&rx)[0].support, Support::User);
        midi(&mut w, port, [0x95, 40, 127]);
        assert!(rx.try_iter().any(|e| matches!(e, HwEvent::Action(a) if a == ActionEvent::press(play))));
        w.view.decks[2].playing = true;
        w.tick();
        assert_eq!(out.try_iter().last(), Some(vec![0x95, 40, 127]), "le voyant s'allume");
    }

    #[test]
    fn known_controllers_work_at_once_and_yield_to_a_personal_profile() {
        let (mut w, rx) = worker();
        plug(&mut w, "DDJ-FLX4", Link::Midi, None);
        assert_eq!(devices(&rx)[0].support, Support::Builtin);
        midi(&mut w, "DDJ-FLX4", [0x90, 0x0B, 127]);
        let play = ActionEvent::press(Action::Play { deck: 0 });
        assert!(rx.try_iter().any(|e| matches!(e, HwEvent::Action(a) if a == play)));
        w.command(HubCmd::Profiles(vec![Profile {
            name: "Le mien".into(),
            ports: vec!["ddj-flx4".into()],
            ..Profile::default()
        }]));
        let d = devices(&rx);
        assert_eq!((d[0].support, d[0].profile.as_deref()), (Support::User, Some("Le mien")));
    }

    #[test]
    fn a_controller_without_midi_is_learned_from_its_raw_reports() {
        let (mut w, rx) = worker();
        let usb = UsbId::try_from("17cc:1720".to_string()).unwrap();
        let empty = Profile { name: "USB".into(), usb: Some(usb), ..Profile::default() };
        w.command(HubCmd::Profiles(vec![empty.clone()]));
        plug(&mut w, "Traktor Kontrol", Link::Hid, Some(usb));
        let send = |w: &mut Worker, b: [u8; 4]| {
            w.handle(In::Hid { key: "Traktor Kontrol".into(), data: b.to_vec(), numbered: true });
        };
        // L'appareil n'écrit que lorsque quelque chose change : le premier rapport date d'avant l'apprentissage.
        send(&mut w, [1, 0, 0, 0]);
        w.command(HubCmd::Learn(Some(Need::Button)));
        send(&mut w, [1, 0, 0x08, 0]);
        send(&mut w, [1, 0, 0, 0]);
        std::thread::sleep(Duration::from_millis(170));
        w.tick();
        let l = rx.try_iter().find_map(|e| if let HwEvent::Learned(_, l) = e { Some(l) } else { None }).unwrap();
        assert_eq!(l.source, Source::Hid { report: 1, bit: 11, size: 1, max: 0 });

        let fader = Binding {
            source: Source::Hid { report: 1, bit: 16, size: 8, max: 0 },
            kind: Kind::Absolute { curve: Default::default(), invert: false, soft_takeover: false },
            action: Action::Crossfader,
            shift: None,
        };
        let cue = Binding { source: l.source, kind: l.kind, action: Action::Cue { deck: 0 }, shift: None };
        w.command(HubCmd::Profiles(vec![Profile { bindings: vec![cue, fader], ..empty }]));
        send(&mut w, [1, 0, 0, 0]);
        send(&mut w, [1, 0, 0x08, 0xFF]);
        send(&mut w, [1, 0, 0, 0xFF]);
        let a: Vec<ActionEvent> =
            rx.try_iter().filter_map(|e| if let HwEvent::Action(a) = e { Some(a) } else { None }).collect();
        let cue = |v| ActionEvent::new(Action::Cue { deck: 0 }, v);
        let fade = |v| ActionEvent::new(Action::Crossfader, Value::Abs(v));
        assert_eq!(a, [fade(0.0), cue(Value::Press), fade(1.0), cue(Value::Release)]);
    }
}
