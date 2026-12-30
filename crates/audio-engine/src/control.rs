//! Poignée côté application : envoie les commandes, récupère les événements, libère la mémoire.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::commands::{DeckCmd, EngineCmd};
use crate::deck::{LoadedTrack, RtEvent};
use crate::direct::{Direct, HardwarePort, PORT_CAPACITY, Param, is_trigger, now_ns};
use crate::engine::{CMD_CAPACITY, Engine, Msg};
use crate::shared::{EngineState, Shared};

struct Inner {
    // Le verrou ne protège que les émetteurs hors temps réel ; le thread audio ne le voit jamais.
    tx: Mutex<Producer<Msg>>,
    events: Mutex<Consumer<RtEvent>>,
    shared: Arc<Shared>,
    direct: Arc<Direct>,
    next_load: AtomicU64,
    stop: AtomicBool,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[derive(Clone)]
pub struct EngineHandle {
    inner: Arc<Inner>,
}

impl EngineHandle {
    /// Crée le moteur et sa poignée. Un fil dédié libère les morceaux déchargés.
    pub fn new(sample_rate: u32) -> (Engine, EngineHandle) {
        let shared = Arc::new(Shared::new(sample_rate));
        let direct = Arc::new(Direct::default());
        // Première lecture ici : le thread audio n'aura plus qu'à consulter l'horloge.
        now_ns();
        let (tx, rx) = RingBuffer::new(CMD_CAPACITY);
        let (gtx, mut grx) = RingBuffer::<Msg>::new(CMD_CAPACITY);
        let (etx, erx) = RingBuffer::new(1_024);
        let engine = Engine::build(sample_rate, shared.clone(), direct.clone(), rx, gtx, etx);
        let inner = Arc::new(Inner {
            tx: Mutex::new(tx),
            events: Mutex::new(erx),
            shared,
            direct,
            next_load: AtomicU64::new(1),
            stop: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&inner);
        let spawned = std::thread::Builder::new().name("odp-collect".into()).spawn(move || {
            loop {
                while let Ok(m) = grx.pop() {
                    drop(m);
                }
                if grx.is_abandoned() || weak.upgrade().is_none_or(|i| i.stop.load(Ordering::Acquire)) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "fil de récupération indisponible");
        }
        (engine, EngineHandle { inner })
    }

    pub fn post(&self, m: Msg) -> bool {
        let ok = self.inner.tx.lock().push(m).is_ok();
        if !ok {
            self.inner.shared.dropped_cmds.fetch_add(1, Ordering::Relaxed);
        }
        ok
    }

    pub fn send(&self, cmd: impl Into<EngineCmd>) -> bool {
        let c = cmd.into();
        if let Some((p, v)) = Param::of(&c) {
            self.inner.direct.note(p, v);
        }
        if is_trigger(&c) {
            self.inner.shared.stamp_trigger();
        }
        self.post(Msg::Cmd(c))
    }

    /// Ouvre l'entrée directe des contrôleurs. Une seule sert à la fois : la nouvelle remplace la précédente.
    pub fn hardware_port(&self) -> HardwarePort {
        let (tx, rx) = RingBuffer::new(PORT_CAPACITY);
        self.post(Msg::Hardware(Some(Box::new(rx))));
        HardwarePort::new(tx, self.inner.shared.clone(), self.inner.direct.clone())
    }

    /// Position demandée de chaque réglage continu.
    pub fn direct(&self) -> &Arc<Direct> {
        &self.inner.direct
    }

    /// Envoie une longue série sans saturer la file : attend que le moteur la consomme (une seconde au plus).
    pub fn send_all(&self, cmds: impl IntoIterator<Item = EngineCmd>) -> bool {
        let until = std::time::Instant::now() + Duration::from_secs(1);
        for c in cmds {
            while self.inner.tx.lock().is_full() {
                if std::time::Instant::now() > until {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            if !self.send(c) {
                return false;
            }
        }
        true
    }

    pub fn deck(&self, deck: usize, cmd: DeckCmd) -> bool {
        self.send(EngineCmd::deck(deck, cmd))
    }

    /// Charge un morceau et renvoie son identifiant de chargement.
    pub fn load(&self, deck: usize, mut track: LoadedTrack) -> u64 {
        let id = self.inner.next_load.fetch_add(1, Ordering::Relaxed);
        track.load_id = id;
        self.post(Msg::Load { deck: deck as u8, track: Some(Box::new(track)) });
        id
    }

    pub fn eject(&self, deck: usize) {
        self.post(Msg::Load { deck: deck as u8, track: None });
    }

    pub fn poll_event(&self) -> Option<RtEvent> {
        self.inner.events.lock().pop().ok()
    }

    pub fn shared(&self) -> &Shared {
        &self.inner.shared
    }

    pub fn shared_arc(&self) -> Arc<Shared> {
        self.inner.shared.clone()
    }

    pub fn state(&self) -> EngineState {
        self.inner.shared.snapshot()
    }

    pub fn sample_rate(&self) -> u32 {
        self.inner.shared.sample_rate.load(Ordering::Relaxed)
    }
}
