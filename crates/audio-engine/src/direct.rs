//! Voie directe entre les contrôleurs et le moteur : ni verrou, ni file à saturer, ni détour par l'interface.
//!
//! Deux chemins, choisis selon la nature du geste :
//! - un fader ou un potentiomètre donne une position : seule la dernière compte. Elle est écrite dans une case
//!   atomique ([`Direct`]) que le thread audio relit à chaque bloc. Mille messages par seconde ou un seul, la
//!   position finale est toujours exacte ;
//! - un bouton ou un cran de plateau compte à l'unité : il passe par une file à un seul émetteur ([`HardwarePort`]),
//!   distincte de celle de l'interface.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::time::Instant;

use rtrb::Producer;

use crate::commands::{BusId, DeckCmd, EngineCmd, FX_SLOTS, FxCmd, MixerCmd};
use crate::shared::Shared;
use crate::{NUM_DECKS, NUM_STEMS};

/// Réglage continu à position absolue, dans l'unité du moteur (dB, gain, -1..1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Param {
    Tempo(u8),
    Trim(u8),
    Eq(u8, u8),
    Color(u8),
    Fader(u8),
    StemGain(u8, u8),
    FxWet(u8, u8),
    Crossfader,
    Master,
    Booth,
    Phones,
    PhonesMix,
}

const PER_DECK: usize = 7 + NUM_STEMS + FX_SLOTS;
const GLOBAL: usize = NUM_DECKS * PER_DECK;
pub const NUM_PARAMS: usize = GLOBAL + 5;

impl Param {
    /// Case du réglage, `None` si le deck, la bande ou l'emplacement n'existe pas.
    pub fn index(self) -> Option<usize> {
        let at = |d: u8, k: usize| ((d as usize) < NUM_DECKS).then_some(d as usize * PER_DECK + k);
        match self {
            Self::Tempo(d) => at(d, 0),
            Self::Trim(d) => at(d, 1),
            Self::Color(d) => at(d, 2),
            Self::Fader(d) => at(d, 3),
            Self::Eq(d, b) if b < 3 => at(d, 4 + b as usize),
            Self::StemGain(d, s) if (s as usize) < NUM_STEMS => at(d, 7 + s as usize),
            Self::FxWet(d, s) if (s as usize) < FX_SLOTS => at(d, 7 + NUM_STEMS + s as usize),
            Self::Crossfader => Some(GLOBAL),
            Self::Master => Some(GLOBAL + 1),
            Self::Booth => Some(GLOBAL + 2),
            Self::Phones => Some(GLOBAL + 3),
            Self::PhonesMix => Some(GLOBAL + 4),
            _ => None,
        }
    }

    pub fn from_index(i: usize) -> Option<Self> {
        if i >= NUM_PARAMS {
            return None;
        }
        if i >= GLOBAL {
            return Some([Self::Crossfader, Self::Master, Self::Booth, Self::Phones, Self::PhonesMix][i - GLOBAL]);
        }
        let (d, k) = ((i / PER_DECK) as u8, i % PER_DECK);
        Some(match k {
            0 => Self::Tempo(d),
            1 => Self::Trim(d),
            2 => Self::Color(d),
            3 => Self::Fader(d),
            4..7 => Self::Eq(d, k as u8 - 4),
            _ if k < 7 + NUM_STEMS => Self::StemGain(d, k as u8 - 7),
            _ => Self::FxWet(d, (k - 7 - NUM_STEMS) as u8),
        })
    }

    /// Réglage visé par une commande de l'interface, et sa valeur.
    pub fn of(c: &EngineCmd) -> Option<(Self, f32)> {
        Some(match *c {
            EngineCmd::Deck { deck: d, cmd } => match cmd {
                DeckCmd::SetTempo { value } => (Self::Tempo(d), value as f32),
                DeckCmd::Trim { db } => (Self::Trim(d), db),
                DeckCmd::Eq { band, gain } => (Self::Eq(d, band), gain),
                DeckCmd::Color { value } => (Self::Color(d), value),
                DeckCmd::Fader { value } => (Self::Fader(d), value),
                DeckCmd::StemGain { stem, gain } => (Self::StemGain(d, stem), gain),
                _ => return None,
            },
            EngineCmd::Fx { cmd: FxCmd::Wet { bus: BusId::Deck(d), slot, value } } => (Self::FxWet(d, slot), value),
            EngineCmd::Mixer { cmd } => match cmd {
                MixerCmd::Crossfader { value } => (Self::Crossfader, value),
                MixerCmd::MasterGain { db } => (Self::Master, db),
                MixerCmd::BoothGain { db } => (Self::Booth, db),
                MixerCmd::PhonesGain { db } => (Self::Phones, db),
                MixerCmd::PhonesMix { value } => (Self::PhonesMix, value),
                _ => return None,
            },
            _ => return None,
        })
    }

    /// Commande équivalente.
    pub fn command(self, v: f32) -> EngineCmd {
        let deck = |deck, cmd| EngineCmd::Deck { deck, cmd };
        match self {
            Self::Tempo(d) => deck(d, DeckCmd::SetTempo { value: v as f64 }),
            Self::Trim(d) => deck(d, DeckCmd::Trim { db: v }),
            Self::Eq(d, band) => deck(d, DeckCmd::Eq { band, gain: v }),
            Self::Color(d) => deck(d, DeckCmd::Color { value: v }),
            Self::Fader(d) => deck(d, DeckCmd::Fader { value: v }),
            Self::StemGain(d, stem) => deck(d, DeckCmd::StemGain { stem, gain: v }),
            Self::FxWet(d, slot) => FxCmd::Wet { bus: BusId::Deck(d), slot, value: v }.into(),
            Self::Crossfader => MixerCmd::Crossfader { value: v }.into(),
            Self::Master => MixerCmd::MasterGain { db: v }.into(),
            Self::Booth => MixerCmd::BoothGain { db: v }.into(),
            Self::Phones => MixerCmd::PhonesGain { db: v }.into(),
            Self::PhonesMix => MixerCmd::PhonesMix { value: v }.into(),
        }
    }

    /// Valeur au démarrage du moteur, avant toute commande.
    fn initial(self) -> f32 {
        match self {
            Self::Eq(..) | Self::Fader(_) | Self::StemGain(..) => 1.0,
            Self::FxWet(..) => 0.5,
            _ => 0.0,
        }
    }
}

/// Position voulue de chaque réglage continu. Une case tient dans un mot : compteur d'écritures matérielles en
/// poids fort, valeur en poids faible. Elle ne peut donc jamais être lue à moitié écrite.
pub struct Direct {
    slots: [AtomicU64; NUM_PARAMS],
}

fn pack(count: u32, v: f32) -> u64 {
    (count as u64) << 32 | v.to_bits() as u64
}

fn swap_with(s: &AtomicU64, f: impl Fn(u64) -> u64) {
    let mut w = s.load(Acquire);
    while let Err(now) = s.compare_exchange_weak(w, f(w), AcqRel, Acquire) {
        w = now;
    }
}

impl Default for Direct {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|i| AtomicU64::new(pack(0, Param::from_index(i).map_or(0.0, Param::initial)))),
        }
    }
}

impl Direct {
    /// Geste d'un contrôleur : le thread audio l'applique au prochain bloc.
    pub fn write(&self, p: Param, v: f32) {
        if let Some(s) = p.index().map(|i| &self.slots[i])
            && v.is_finite()
        {
            swap_with(s, |w| pack(((w >> 32) as u32).wrapping_add(1), v));
        }
    }

    /// Valeur demandée par l'interface : la commande elle-même voyage dans sa file, dans l'ordre des autres.
    pub fn note(&self, p: Param, v: f32) {
        if let Some(s) = p.index().map(|i| &self.slots[i])
            && v.is_finite()
        {
            swap_with(s, |w| w & !0xFFFF_FFFF | v.to_bits() as u64);
        }
    }

    /// Dernière position demandée, d'où qu'elle vienne.
    pub fn get(&self, p: Param) -> f32 {
        p.index().map_or(0.0, |i| f32::from_bits(self.slots[i].load(Acquire) as u32))
    }
}

/// Côté thread audio : retient ce qui a déjà été appliqué.
pub(crate) struct DirectReader {
    table: Arc<Direct>,
    seen: [u32; NUM_PARAMS],
}

impl DirectReader {
    pub fn new(table: Arc<Direct>) -> Self {
        Self { table, seen: [0; NUM_PARAMS] }
    }

    /// Prochaine case modifiée par un contrôleur à partir de `from`.
    pub fn next(&mut self, from: usize) -> Option<(usize, Param, f32)> {
        for i in from..NUM_PARAMS {
            let w = self.table.slots[i].load(Acquire);
            let n = (w >> 32) as u32;
            if n != self.seen[i] {
                self.seen[i] = n;
                return Param::from_index(i).map(|p| (i, p, f32::from_bits(w as u32)));
            }
        }
        None
    }

    /// Le moteur a lui-même changé ce réglage (chargement, synchro) : la case suit, sauf si un geste plus récent
    /// attend encore d'être appliqué.
    pub fn settle(&self, p: Param, v: f32) {
        let Some(i) = p.index() else { return };
        let w = self.table.slots[i].load(Acquire);
        if (w >> 32) as u32 == self.seen[i] && w as u32 != v.to_bits() {
            let _ = self.table.slots[i].compare_exchange(w, pack(self.seen[i], v), AcqRel, Relaxed);
        }
    }
}

/// Taille de la file des gestes : quatre secondes de messages à 1 kHz, vidée à chaque bloc.
pub const PORT_CAPACITY: usize = 4_096;

/// Gestes gardés quand le moteur ne tourne pas (carte son absente), au lieu d'être perdus aussitôt.
const BACKLOG: usize = 16_384;

/// Entrée réservée à l'unique fil qui lit les contrôleurs.
pub struct HardwarePort {
    tx: Producer<EngineCmd>,
    waiting: VecDeque<EngineCmd>,
    shared: Arc<Shared>,
    direct: Arc<Direct>,
}

impl HardwarePort {
    pub(crate) fn new(tx: Producer<EngineCmd>, shared: Arc<Shared>, direct: Arc<Direct>) -> Self {
        Self { tx, waiting: VecDeque::new(), shared, direct }
    }

    /// Position d'un fader ou d'un potentiomètre.
    pub fn set(&mut self, p: Param, v: f32) {
        self.direct.write(p, v);
    }

    /// Bouton ou cran de plateau.
    pub fn push(&mut self, c: EngineCmd) {
        if is_trigger(&c) {
            self.shared.stamp_trigger();
        }
        self.flush();
        if self.waiting.is_empty() {
            match self.tx.push(c) {
                Ok(()) => return,
                Err(rtrb::PushError::Full(c)) => self.waiting.push_back(c),
            }
        } else {
            self.waiting.push_back(c);
        }
        if self.waiting.len() > BACKLOG {
            self.waiting.pop_front();
            self.shared.hw_dropped.fetch_add(1, Relaxed);
        }
    }

    /// Transmet ce qui attendait que le moteur reprenne. À appeler de temps en temps.
    pub fn flush(&mut self) {
        while let Some(c) = self.waiting.pop_front() {
            if let Err(rtrb::PushError::Full(c)) = self.tx.push(c) {
                self.waiting.push_front(c);
                return;
            }
        }
    }
}

/// Geste dont le délai jusqu'au son se remarque.
pub(crate) fn is_trigger(c: &EngineCmd) -> bool {
    use crate::commands::{JamCmd, PatternCmd, SamplerCmd};
    use DeckCmd::*;
    match c {
        EngineCmd::Deck { cmd, .. } => matches!(
            cmd,
            Play | TogglePlay
                | CueDown
                | HotcuePress { .. }
                | PitchPlay { .. }
                | RollBegin { .. }
                | SlicerPress { .. }
                | BeatJump { .. }
                | LoopToggle
                | AutoLoop { .. }
        ),
        EngineCmd::Sampler { cmd } => matches!(cmd, SamplerCmd::Press { .. }),
        EngineCmd::Pattern { cmd } => matches!(cmd, PatternCmd::Run { on: true }),
        EngineCmd::Jam { cmd } => matches!(cmd, JamCmd::NoteOn { .. }),
        _ => false,
    }
}

static START: OnceLock<Instant> = OnceLock::new();

/// Horloge commune aux fils, en nanosecondes. Jamais zéro, qui veut dire « rien ».
pub fn now_ns() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_has_its_own_slot_and_command() {
        let mut used = std::collections::HashSet::new();
        for i in 0..NUM_PARAMS {
            let p = Param::from_index(i).unwrap();
            assert_eq!(p.index(), Some(i), "{p:?}");
            assert!(used.insert(p));
            assert_eq!(Param::of(&p.command(0.25)), Some((p, 0.25)));
        }
        assert_eq!(Param::from_index(NUM_PARAMS), None);
        for p in [Param::Tempo(4), Param::Eq(0, 3), Param::StemGain(0, 5), Param::FxWet(9, 0), Param::FxWet(0, 3)] {
            assert_eq!(p.index(), None);
        }
    }

    #[test]
    fn the_engine_never_overwrites_a_pending_gesture() {
        let t = Arc::new(Direct::default());
        let mut r = DirectReader::new(t.clone());
        assert_eq!(r.next(0), None);
        t.write(Param::Tempo(0), 0.3);
        r.settle(Param::Tempo(0), 0.0);
        assert_eq!(t.get(Param::Tempo(0)), 0.3);
        assert_eq!(r.next(0), Some((0, Param::Tempo(0), 0.3)));
        assert_eq!(r.next(0), None);
        r.settle(Param::Tempo(0), 0.1);
        assert_eq!(t.get(Param::Tempo(0)), 0.1);
        // Une demande de l'interface change la cible sans refaire passer la commande.
        t.note(Param::Tempo(0), 0.2);
        assert_eq!((t.get(Param::Tempo(0)), r.next(0)), (0.2, None));
        // Valeur illisible : ignorée.
        t.write(Param::Tempo(0), f32::NAN);
        assert_eq!((t.get(Param::Tempo(0)), r.next(0)), (0.2, None));
    }

    #[test]
    fn a_flood_from_another_thread_always_ends_on_the_last_value() {
        let t = Arc::new(Direct::default());
        let mut r = DirectReader::new(t.clone());
        let w = t.clone();
        let writer = std::thread::spawn(move || {
            for i in 0..200_000u32 {
                w.write(Param::Crossfader, (i % 1000) as f32);
            }
            w.write(Param::Crossfader, 0.625);
        });
        let mut last = 0.0;
        while !writer.is_finished() {
            while let Some((_, _, v)) = r.next(0) {
                last = v;
                r.settle(Param::Crossfader, v);
            }
        }
        writer.join().unwrap();
        while let Some((_, _, v)) = r.next(0) {
            last = v;
        }
        assert_eq!((last, t.get(Param::Crossfader)), (0.625, 0.625));
    }
}
