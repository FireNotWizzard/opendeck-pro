//! Fil unique qui relie contrôleurs réels, simulateur, profils et application.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::action::{ActionEvent, AppView};
use crate::learn::{Learned, Learner};
use crate::mapping::{Mapper, MidiMsg, Profile};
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
    /// Démarre ou arrête le MIDI Learn.
    Learn(bool),
    /// Recopie les messages bruts reçus, pour l'écran de diagnostic.
    Monitor(bool),
    /// Test de la console : les gestes sont lus sans agir sur les decks. Expire au bout de [`QUIET`] sans
    /// renouvellement : une fenêtre fermée brutalement ne doit pas laisser une console muette en plein set.
    Quiet(bool),
    Simulator(Option<SimTransport>),
    Sim(SimInput),
    Rescan,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStatus {
    pub name: String,
    /// `hid`, `midi`, `simulator`
    pub transport: String,
    pub connected: bool,
    /// Profil appliqué, ou `None` si l'appareil n'est pas encore configuré.
    pub profile: Option<String>,
    pub problem: Option<String>,
}

#[derive(Clone, Debug)]
pub enum HwEvent {
    Action(ActionEvent),
    Devices(Vec<DeviceStatus>),
    Learned(Learned),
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
    },
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    Opened {
        key: String,
        status: DeviceStatus,
        out: Sender<Vec<u8>>,
        mk2_hid: bool,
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

struct Unit {
    status: DeviceStatus,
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
    _scan: Option<crate::native::Scanner>,
}

const SIM: &str = "simulateur";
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
            _scan: scan,
        })
    }

    pub fn send(&self, c: HubCmd) {
        #[cfg(feature = "native")]
        if matches!(c, HubCmd::Rescan)
            && let Some(s) = &self._scan
        {
            s.rescan();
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
    learner: Option<(Learner, Instant)>,
    monitor: bool,
    quiet: Option<Instant>,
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

    fn handle(&mut self, m: In) {
        match m {
            In::Cmd(c) => self.command(c),
            In::Midi { port, data, len } => {
                if self.monitor {
                    (self.emit)(HwEvent::Raw(port.clone(), data[..len].to_vec()));
                }
                self.midi(&port, &data[..len]);
            }
            In::Hid { key, data } => {
                if self.monitor {
                    (self.emit)(HwEvent::Raw(key.clone(), data.clone()));
                }
                self.hid(&key, &data);
            }
            In::Opened { key, status, out, mk2_hid } => {
                let logic = self.logic_for(&status.name, mk2_hid);
                self.add(key, status, Some(out), logic);
            }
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
                            self.units.insert(key, Unit { status: s, out: None, logic: Logic::Unknown });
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

    fn logic_for(&self, name: &str, mk2_hid: bool) -> Logic {
        // Un profil créé par l'utilisateur prime sur la prise en charge intégrée en MIDI.
        if let Some(p) = self.profiles.iter().find(|p| p.matches(name)).filter(|_| !mk2_hid) {
            return Logic::Mapped(Box::new(Mapper::new(p.clone())));
        }
        let lower = name.to_lowercase();
        if mk2_hid || layout().midi_ports.iter().any(|p| lower.contains(&p.to_lowercase())) {
            return Logic::Mk2 {
                decoder: Decoder::default(),
                driver: Box::new(Mk2Driver::new(self.config.clone())),
                leds: None,
                midi: !mk2_hid,
            };
        }
        Logic::Unknown
    }

    fn add(&mut self, key: String, mut status: DeviceStatus, out: Option<Sender<Vec<u8>>>, logic: Logic) {
        status.profile = match &logic {
            Logic::Mk2 { .. } => Some(layout().name.clone()),
            Logic::Mapped(m) => Some(m.profile.name.clone()),
            Logic::Unknown => None,
        };
        if let (Logic::Mk2 { midi: true, .. }, Some(o)) = (&logic, &out) {
            // Demande au boîtier la position actuelle de ses potentiomètres.
            let _ = o.send(layout().midi.init.to_vec());
        }
        self.units.insert(key, Unit { status, out, logic });
        self.publish();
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
                let keys: Vec<(String, bool)> = self
                    .units
                    .iter()
                    .filter(|(k, u)| u.out.is_some() && *k != SIM)
                    .map(|(k, u)| (k.clone(), u.status.transport == "hid"))
                    .collect();
                for (k, hid) in keys {
                    if let Some(u) = self.units.remove(&k) {
                        let logic = self.logic_for(&u.status.name, hid);
                        self.add(k, u.status, u.out, logic);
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
            HubCmd::Learn(on) => self.learner = on.then(|| (Learner::default(), Instant::now())),
            HubCmd::Monitor(on) => self.monitor = on,
            HubCmd::Quiet(on) => self.quiet = on.then(Instant::now),
            HubCmd::Simulator(t) => {
                self.sim = t.map(|t| (Mk2Sim::new(), t));
                self.units.remove(SIM);
                let Some(t) = t else {
                    self.publish();
                    return;
                };
                let logic = Logic::Mk2 {
                    decoder: Decoder::default(),
                    driver: Box::new(Mk2Driver::new(self.config.clone())),
                    leds: None,
                    midi: t == SimTransport::Midi,
                };
                let status = DeviceStatus {
                    name: "Hercules Mk2 (simulateur)".into(),
                    transport: "simulator".into(),
                    connected: true,
                    profile: None,
                    problem: None,
                };
                self.add(SIM.into(), status, None, logic);
                // Comme un vrai boîtier, le premier rapport donne la position des potentiomètres.
                if t == SimTransport::Hid
                    && let Some(r) = self.sim.as_ref().map(|s| s.0.report().to_vec())
                {
                    self.hid(SIM, &r);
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
                                    (self.emit)(HwEvent::Raw(SIM.into(), m.to_vec()));
                                }
                                self.midi(SIM, &m);
                            }
                            (SimTransport::Midi, None) => {
                                tracing::debug!("ce contrôle n'existe pas en MIDI");
                            }
                            (SimTransport::Hid, _) => {
                                if self.monitor {
                                    (self.emit)(HwEvent::Raw(SIM.into(), report.clone()));
                                }
                                self.hid(SIM, &report);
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

    fn hid(&mut self, key: &str, data: &[u8]) {
        let now = self.now();
        let view = self.view;
        let mut ev = vec![];
        if let Some(Unit { logic: Logic::Mk2 { decoder, driver, .. }, .. }) = self.units.get_mut(key) {
            for e in decoder.hid(data) {
                ev.extend(driver.event(&e, now, &view));
            }
        }
        self.act(ev);
    }

    fn midi(&mut self, port: &str, data: &[u8]) {
        let Some(m) = MidiMsg::parse(data) else { return };
        if let Some((l, t)) = &mut self.learner {
            *t = Instant::now();
            if let Some(r) = l.feed(m) {
                self.learner = None;
                (self.emit)(HwEvent::Learned(r));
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
                Logic::Mapped(m) => frames.extend(m.leds(&self.view).into_iter().map(|m| m.to_vec())),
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
        if let Some((l, t)) = &self.learner
            && t.elapsed() > Duration::from_millis(600)
            && let Some(r) = l.settle()
        {
            self.learner = None;
            (self.emit)(HwEvent::Learned(r));
        }
        self.act(ev);
    }
}
