//! Profils déclaratifs, MIDI ou USB : sources, courbes, encodeurs, reprise en douceur, voyants.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::action::{Action, ActionEvent, AppView, Targets, Value};

/// Origine d'un geste, indépendante de sa valeur : message MIDI ou champ d'un rapport USB HID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Source {
    Note {
        channel: u8,
        number: u8,
    },
    Cc {
        channel: u8,
        number: u8,
    },
    /// Contrôleur 14 bits : MSB sur `number`, LSB sur `number + 32`.
    Cc14 {
        channel: u8,
        number: u8,
    },
    PitchBend {
        channel: u8,
    },
    /// Contrôleur sans MIDI : champ de `size` bits, poids faible en premier, à partir du bit `bit` du rapport.
    /// `max` est la butée haute d'une commande absolue, 0 pour un bouton ou un compteur.
    Hid {
        report: u8,
        bit: u16,
        size: u8,
        #[serde(default)]
        max: u32,
    },
}

/// Valeur d'un champ HID ; `None` s'il dépasse du rapport reçu.
pub fn hid_field(data: &[u8], bit: u16, size: u8) -> Option<u32> {
    let (from, size) = (bit as usize, size as usize);
    if size == 0 || size > 32 || from + size > data.len() * 8 {
        return None;
    }
    let raw = data[from / 8..(from + size).div_ceil(8)].iter().rev().fold(0u64, |a, b| a << 8 | *b as u64);
    Some((raw >> (from % 8) & ((1u64 << size) - 1)) as u32)
}

/// Avance d'un compteur sans fin de `size` bits, en passant par zéro au plus court.
pub fn hid_ticks(old: u32, new: u32, size: u8) -> i32 {
    let span = 1i64 << size.min(32);
    let d = (new as i64 - old as i64).rem_euclid(span);
    (if d >= span / 2 { d - span } else { d }) as i32
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Encoder {
    /// 1..63 = +, 65..127 = - (complément à deux).
    #[default]
    TwosComplement,
    /// 65.. = +, 1.. = - (bit de signe).
    SignMagnitude,
    /// 64 = repos.
    Offset64,
}

impl Encoder {
    pub fn decode(self, v: u8) -> i32 {
        let v = v as i32;
        match self {
            Self::TwosComplement => {
                if v < 64 {
                    v
                } else {
                    v - 128
                }
            }
            Self::SignMagnitude => {
                if v >= 64 {
                    v - 64
                } else {
                    -v
                }
            }
            Self::Offset64 => v - 64,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Curve {
    #[default]
    Linear,
    /// Plus de précision en bas de course.
    Slow,
    /// Plus de précision en haut de course.
    Fast,
    /// Précise au centre (EQ, filtre).
    SCurve,
}

impl Curve {
    pub fn apply(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Linear => x,
            Self::Slow => x * x,
            Self::Fast => 1.0 - (1.0 - x) * (1.0 - x),
            Self::SCurve => {
                let c = 2.0 * x - 1.0;
                0.5 + 0.5 * (0.35 * c + 0.65 * c * c * c)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Kind {
    Button {
        #[serde(default)]
        invert: bool,
    },
    Absolute {
        #[serde(default)]
        curve: Curve,
        #[serde(default)]
        invert: bool,
        /// Absent : le choix général des réglages s'applique.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        takeover: Option<TakeoverMode>,
    },
    Relative {
        #[serde(default)]
        encoder: Encoder,
        /// Unités de l'action par cran.
        #[serde(default = "tick")]
        step: f32,
    },
}

fn tick() -> f32 {
    0.01
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub source: Source,
    pub kind: Kind,
    #[serde(flatten)]
    pub action: Action,
    /// Ne réagit que si la touche Shift du profil est dans cet état ; `None` = toujours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<bool>,
}

/// Voyant : message envoyé quand l'état de l'application change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Led {
    #[serde(flatten)]
    pub action: Action,
    pub target: Source,
    #[serde(default = "led_on")]
    pub on: u8,
    #[serde(default)]
    pub off: u8,
}

fn led_on() -> u8 {
    127
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub name: String,
    /// Fragments de nom de port MIDI qui activent ce profil.
    pub ports: Vec<String>,
    /// Contrôleur USB sans MIDI, `fabricant:produit` en hexadécimal. Seuls les appareils nommés ici sont ouverts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usb: Option<UsbId>,
    pub shift: Option<SourceOpt>,
    pub bindings: Vec<Binding>,
    pub leds: Vec<Led>,
    /// Le contrôleur change de message quand sa touche Shift est tenue.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<ShiftLayer>,
    /// Pads dont un même appui peut arriver sous plusieurs numéros selon le micrologiciel.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub same_pad: Vec<SamePad>,
    /// Messages envoyés au branchement, par exemple pour demander la position des faders.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub init: Vec<[u8; 3]>,
    /// Script Rhai facultatif, exécuté en bac à sable.
    pub script: Option<String>,
}

/// Note envoyée à la place d'une autre quand Shift est tenu. Un bouton pressé sur une couche et relâché sur
/// l'autre reste le même bouton : sans cela, un pad ou un plateau resterait enfoncé.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShiftLayer {
    pub channel: u8,
    /// Canal de la même touche sans Shift.
    pub base: u8,
    /// Bits du numéro ajoutés par Shift.
    #[serde(default)]
    pub bits: u8,
}

/// Notes d'un canal qui désignent le même pad quand leurs bits `mask` sont égaux.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SamePad {
    pub channel: u8,
    pub mask: u8,
}

/// Réglages communs à tous les contrôleurs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InputPrefs {
    pub takeover: TakeoverMode,
    /// Deux appuis identiques plus rapprochés que cela n'en font qu'un. 0 = aucun filtre.
    pub double_ms: u16,
}

impl Default for InputPrefs {
    fn default() -> Self {
        Self { takeover: TakeoverMode::Jump, double_ms: 8 }
    }
}

pub type SourceOpt = Source;

/// Identifiant USB, écrit `17cc:1720` dans les profils.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct UsbId {
    pub vendor: u16,
    pub product: u16,
}

impl TryFrom<String> for UsbId {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        let hex = |x: &str| u16::from_str_radix(x, 16).ok().filter(|n| *n > 0);
        s.split_once(':')
            .and_then(|(v, p)| Some(Self { vendor: hex(v)?, product: hex(p)? }))
            .ok_or_else(|| format!("identifiant USB invalide : {s}"))
    }
}

impl From<UsbId> for String {
    fn from(u: UsbId) -> Self {
        format!("{:04x}:{:04x}", u.vendor, u.product)
    }
}

impl Profile {
    /// Lit un profil JSON externe en bornant sa taille et ses valeurs.
    pub fn parse(json: &str) -> Result<Self, String> {
        if json.len() > 2_000_000 {
            return Err("profil trop volumineux".into());
        }
        let p: Self = serde_json::from_str(json).map_err(|e| format!("profil illisible : {e}"))?;
        if p.bindings.len() + p.leds.len() > 4_000 || p.layers.len() + p.same_pad.len() + p.init.len() > 64 {
            return Err("profil trop long".into());
        }
        if p.init.iter().any(|m| MidiMsg::parse(m).is_none()) {
            return Err("message de démarrage invalide".into());
        }
        for b in &p.bindings {
            if let Kind::Relative { step, .. } = b.kind
                && !(step.is_finite() && step.abs() <= 100.0)
            {
                return Err("pas d'encodeur invalide".into());
            }
            if let Source::Hid { size, .. } = b.source
                && !(1..=32).contains(&size)
            {
                return Err("champ USB invalide".into());
            }
        }
        if let Some(s) = &p.script {
            crate::script::Script::compile(s)?;
        }
        Ok(p)
    }

    pub fn matches(&self, port: &str) -> bool {
        let port = port.to_lowercase();
        self.ports.iter().any(|p| !p.is_empty() && port.contains(&p.to_lowercase()))
    }
}

/// Message MIDI canal décodé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiMsg {
    pub status: u8,
    pub d1: u8,
    pub d2: u8,
}

impl MidiMsg {
    pub fn parse(b: &[u8]) -> Option<Self> {
        match b {
            [s, a, v, ..] if (0x80..0xF0).contains(s) && *a < 128 && *v < 128 => {
                Some(Self { status: *s, d1: *a, d2: *v })
            }
            _ => None,
        }
    }

    pub fn source(self) -> Option<Source> {
        let channel = self.status & 0x0F;
        match self.status & 0xF0 {
            0x80 | 0x90 => Some(Source::Note { channel, number: self.d1 }),
            0xB0 => Some(Source::Cc { channel, number: self.d1 }),
            0xE0 => Some(Source::PitchBend { channel }),
            _ => None,
        }
    }

    pub fn is_down(self) -> bool {
        match self.status & 0xF0 {
            0x80 => false,
            _ => self.d2 > 0,
        }
    }
}

/// Ce que fait une commande physique qui n'est pas à la position affichée à l'écran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TakeoverMode {
    /// Le réglage saute à la position de la commande.
    #[default]
    Jump,
    /// La commande n'agit qu'après avoir croisé la valeur affichée.
    Cross,
    /// La valeur affichée suit les mouvements, et rejoint la commande au plus tard en butée.
    Relative,
}

/// Écart entre la dernière valeur envoyée et celle du moteur, dû au seul calcul en virgule flottante.
const SAME: f32 = 0.002;

/// Accord entre une commande physique et le réglage qu'elle pilote.
#[derive(Clone, Copy, Debug, Default)]
pub struct Takeover {
    prev: Option<f32>,
    /// Dernière valeur appliquée par cette commande, tant qu'elle tient le réglage.
    sent: Option<f32>,
}

impl Takeover {
    /// Valeur à appliquer quand la commande arrive en `v`, `None` tant qu'elle n'a pas pris la main.
    ///
    /// `target` est lue dans le moteur au moment même : un mouvement rapide ne peut plus être pris pour une
    /// intervention extérieure, ce qui figeait la commande.
    pub fn feed(&mut self, v: f32, target: Option<f32>, mode: TakeoverMode) -> Option<f32> {
        let prev = self.prev.replace(v);
        let Some(target) = target.filter(|_| mode != TakeoverMode::Jump) else {
            self.sent = Some(v);
            return self.sent;
        };
        // Quelqu'un d'autre a déplacé le réglage (souris, autre contrôleur) : la commande le lâche.
        let held = self.sent.filter(|s| (s - target).abs() <= SAME);
        self.sent = match mode {
            TakeoverMode::Relative => {
                let from = held.unwrap_or(target);
                let prev = prev?;
                // Le reste de la course physique couvre le reste de la course du réglage.
                Some(if v == prev {
                    from
                } else if v >= 1.0 {
                    1.0
                } else if v <= 0.0 {
                    0.0
                } else if v > prev {
                    from + (1.0 - from) * (v - prev) / (1.0 - prev)
                } else {
                    from * v / prev
                })
            }
            _ => {
                let crossed = prev.is_some_and(|p| (p <= target && v >= target) || (p >= target && v <= target));
                (held.is_some() || crossed).then_some(v)
            }
        };
        self.sent
    }

    /// La commande pilote maintenant autre chose : elle devra reprendre la main.
    pub fn release(&mut self) {
        self.sent = None;
    }
}

/// Position 0..1 d'une valeur MIDI. Le centre tombe juste : 64 sur 7 bits et 8 192 sur 14 bits valent 0,5.
fn unit(v: u16, bits: u32) -> f32 {
    let (mid, top) = (1u16 << (bits - 1), (1u16 << bits) - 1);
    if v <= mid { v as f32 / (2 * mid) as f32 } else { 0.5 + (v - mid) as f32 / (2 * (top - mid)) as f32 }
}

/// Un cran central mécanique ne tombe jamais exactement au milieu.
fn detent(a: Action, v: f32) -> f32 {
    let play = match a {
        Action::Filter { .. } => 0.015,
        Action::Tempo { .. } => 0.004,
        _ => return v,
    };
    if (v - 0.5).abs() <= play { 0.5 } else { v }
}

/// Commande 14 bits en deux messages, le poids fort puis le poids faible.
#[derive(Clone, Copy, Debug, Default)]
struct Wide {
    msb: Option<u8>,
    lsb: u8,
    /// L'appareil envoie bien des poids faibles.
    fine: bool,
}

impl Wide {
    fn value(&self) -> Option<f32> {
        let m = self.msb? as u16;
        Some(if self.fine { unit(m << 7 | self.lsb as u16, 14) } else { unit(m, 7) })
    }

    /// Le poids fort agit tout de suite. En attendant l'autre moitié, on prend le bord de la nouvelle case le plus
    /// proche du mouvement : la valeur n'oscille pas, et rien ne reste bloqué si le second message n'arrive jamais.
    fn coarse(&mut self, m: u8) -> Option<f32> {
        match self.msb {
            Some(old) if m > old => self.lsb = 0,
            Some(old) if m < old => self.lsb = 127,
            _ => {}
        }
        self.msb = Some(m);
        self.value()
    }

    fn fine(&mut self, l: u8) -> Option<f32> {
        (self.lsb, self.fine) = (l, true);
        self.value()
    }
}

/// Dernier passage d'une commande, pour le moniteur de l'écran Diagnostic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trace {
    pub raw: f32,
    pub out: Option<f32>,
}

/// Temps minimal entre deux messages vers le même voyant.
const LED_GAP: Duration = Duration::from_millis(15);

struct Lamp {
    target: Source,
    /// Voyants du profil qui partagent cette lampe ; le dernier allumé donne sa valeur.
    leds: Vec<usize>,
    sent: Option<(u8, Instant)>,
}

/// Interprète un profil pour un port donné.
pub struct Mapper {
    pub profile: Profile,
    index: HashMap<Source, Vec<usize>>,
    pub prefs: InputPrefs,
    takeover: HashMap<usize, Takeover>,
    /// Pour chaque association, celle qui tient l'état de reprise : un fader reste le même avec ou sans Shift.
    home: Vec<usize>,
    wide: HashMap<(u8, u8), Wide>,
    shift: bool,
    lamps: Vec<Lamp>,
    /// Boutons enfoncés, par touche physique : le relâchement vise la même fonction que l'appui.
    down: HashMap<(u8, u8), Vec<Action>>,
    /// Appuis des dernières millisecondes, contre les messages en double.
    recent: Vec<(Action, Option<(u8, u8)>, Instant)>,
    /// Mouvements des commandes absolues depuis le dernier relevé, si le moniteur est ouvert.
    pub trace: Option<HashMap<usize, Trace>>,
    script: Option<crate::script::Script>,
    /// Dernière position transmise de chaque commande HID absolue.
    settled: HashMap<usize, f32>,
    platters: [Platter; 4],
}

/// Plateau d'un deck : la plupart des contrôleurs envoient le même message pour rattraper et pour scratcher.
#[derive(Clone, Copy, Debug, Default)]
struct Platter {
    /// Le profil a un bouton « plateau touché » pour ce deck.
    sensor: bool,
    vinyl: bool,
    touched: bool,
    /// Sans capteur, le scratch dure tant que le plateau bouge.
    moved: Option<Instant>,
}

/// Immobilité qui met fin au scratch d'un plateau sans capteur.
const RELEASE: Duration = Duration::from_millis(120);

/// Bruit d'un potentiomètre HID au repos, en fraction de la course.
const HID_NOISE: f32 = 0.002;

impl Mapper {
    pub fn new(profile: Profile) -> Self {
        let mut index: HashMap<Source, Vec<usize>> = HashMap::new();
        for (i, b) in profile.bindings.iter().enumerate() {
            index.entry(b.source).or_default().push(i);
        }
        let mut platters = [Platter::default(); 4];
        for b in &profile.bindings {
            if let Action::ScratchTouch { deck } = b.action
                && let Some(p) = platters.get_mut(deck as usize)
            {
                *p = Platter { sensor: true, vinyl: true, ..Platter::default() };
            }
        }
        let script = profile.script.as_deref().and_then(|s| {
            crate::script::Script::compile(s).map_err(|e| tracing::warn!(error = %e, "script de profil ignoré")).ok()
        });
        let home = |b: &Binding, i: usize| {
            let base = |ch: u8| profile.layers.iter().find(|l| l.channel == ch && l.bits == 0).map(|l| l.base);
            let twin = match b.source {
                Source::Cc { channel, number } => base(channel).map(|channel| Source::Cc { channel, number }),
                Source::Cc14 { channel, number } => base(channel).map(|channel| Source::Cc14 { channel, number }),
                _ => None,
            };
            twin.and_then(|t| profile.bindings.iter().position(|o| o.source == t && o.action == b.action)).unwrap_or(i)
        };
        let home = profile.bindings.iter().enumerate().map(|(i, b)| home(b, i)).collect();
        let mut lamps: Vec<Lamp> = vec![];
        for (i, l) in profile.leds.iter().enumerate() {
            match lamps.iter_mut().find(|x| x.target == l.target) {
                Some(x) => x.leds.push(i),
                None => lamps.push(Lamp { target: l.target, leds: vec![i], sent: None }),
            }
        }
        Self {
            index,
            profile,
            prefs: InputPrefs::default(),
            takeover: HashMap::new(),
            home,
            wide: HashMap::new(),
            shift: false,
            lamps,
            down: HashMap::new(),
            recent: vec![],
            trace: None,
            script,
            settled: HashMap::new(),
            platters,
        }
    }

    /// Un plateau touché scratche, relâché il rattrape. Sans capteur, c'est le mode vinyle qui décide.
    fn spin(&mut self, events: Vec<ActionEvent>) -> Vec<ActionEvent> {
        let mut out = Vec::with_capacity(events.len());
        for e in events {
            let (Action::ScratchTouch { deck }
            | Action::Scratch { deck }
            | Action::Jog { deck }
            | Action::ScratchMode { deck }) = e.action
            else {
                out.push(e);
                continue;
            };
            let Some(p) = self.platters.get_mut(deck as usize) else { continue };
            let touch = |down| ActionEvent::button(Action::ScratchTouch { deck }, down);
            match e.action {
                Action::ScratchTouch { .. } => {
                    let down = e.value == Value::Press && p.vinyl;
                    if down != p.touched {
                        p.touched = down;
                        out.push(e);
                    }
                }
                Action::ScratchMode { .. } if e.value == Value::Press => {
                    p.vinyl = !p.vinyl;
                    if std::mem::take(&mut p.touched) {
                        out.push(touch(false));
                    }
                    p.moved = None;
                    out.push(ActionEvent::button(e.action, p.vinyl));
                }
                Action::ScratchMode { .. } => {}
                _ => {
                    let scratch = p.vinyl || matches!(e.action, Action::Scratch { .. });
                    if !p.sensor && scratch {
                        p.moved = Some(Instant::now());
                        if !p.touched {
                            p.touched = true;
                            out.push(touch(true));
                        }
                    }
                    let action = if p.touched { Action::Scratch { deck } } else { Action::Jog { deck } };
                    out.push(ActionEvent::new(action, e.value));
                }
            }
        }
        out
    }

    /// À appeler régulièrement : relâche les plateaux sans capteur qui ne bougent plus.
    pub fn tick(&mut self) -> Vec<ActionEvent> {
        let mut out = vec![];
        for (deck, p) in (0..).zip(&mut self.platters) {
            if p.moved.is_some_and(|t| t.elapsed() > RELEASE) {
                p.moved = None;
                p.touched = false;
                out.push(ActionEvent::new(Action::ScratchTouch { deck }, Value::Release));
            }
        }
        out
    }

    /// Rapport d'un contrôleur sans MIDI : seuls les champs qui diffèrent du précédent, `old`, produisent une action.
    pub fn hid(&mut self, report: u8, data: &[u8], old: Option<&[u8]>, knobs: &dyn Targets) -> Vec<ActionEvent> {
        let ev = self.read_hid(report, data, old, knobs);
        self.spin(ev)
    }

    /// Position d'une commande absolue, passée par sa courbe et la règle de reprise.
    fn absolute(&mut self, i: usize, x: f32, knobs: &dyn Targets) -> Option<ActionEvent> {
        let b = &self.profile.bindings[i];
        let Kind::Absolute { curve, invert, takeover } = b.kind else { return None };
        let v = detent(b.action, curve.apply(if invert { 1.0 - x } else { x }));
        let mode = takeover.unwrap_or(self.prefs.takeover);
        let out = self.takeover.entry(self.home[i]).or_default().feed(v, knobs.target(b.action), mode);
        if let Some(t) = &mut self.trace {
            t.insert(i, Trace { raw: v, out });
        }
        out.map(|v| ActionEvent::new(b.action, Value::Abs(v)))
    }

    /// Vrai si cet appui n'est que l'écho du précédent.
    fn echo(&mut self, a: Action, key: Option<(u8, u8)>) -> bool {
        let gap = Duration::from_millis(self.prefs.double_ms.into());
        let now = Instant::now();
        self.recent.retain(|(_, _, t)| now - *t < gap);
        let pad = key.filter(|(c, _)| self.profile.same_pad.iter().any(|p| p.channel == *c));
        let twice = self.recent.iter().any(|(b, k, _)| *b == a || (pad.is_some() && *k == pad));
        if !twice && !gap.is_zero() {
            self.recent.push((a, pad, now));
        }
        twice
    }

    fn read_hid(&mut self, report: u8, data: &[u8], old: Option<&[u8]>, knobs: &dyn Targets) -> Vec<ActionEvent> {
        let mut out = vec![];
        let read = |s: Source| match s {
            Source::Hid { report: r, bit, size, max } if r == report => {
                let now = hid_field(data, bit, size)?;
                Some((now, old.and_then(|o| hid_field(o, bit, size)), size, max))
            }
            _ => None,
        };
        if let Some((now, ..)) = self.profile.shift.and_then(&read) {
            self.shift = now > 0;
        }
        for i in 0..self.profile.bindings.len() {
            let b = self.profile.bindings[i].clone();
            let Some((now, was, size, max)) = read(b.source) else { continue };
            if b.shift.is_some_and(|s| s != self.shift) {
                continue;
            }
            match b.kind {
                // Le premier rapport donne l'état de repos : il ne vaut pas un appui.
                Kind::Button { invert } => {
                    if was.is_some_and(|w| (w > 0) != (now > 0)) {
                        out.push(ActionEvent::button(b.action, (now > 0) != invert));
                    }
                }
                Kind::Absolute { .. } => {
                    let top = if max > 0 { max } else { ((1u64 << size) - 1) as u32 };
                    let x = (now as f32 / top as f32).min(1.0);
                    let still = self.settled.get(&i).is_some_and(|s| (s - x).abs() < HID_NOISE && x > 0.0 && x < 1.0);
                    if was == Some(now) || still {
                        continue;
                    }
                    self.settled.insert(i, x);
                    out.extend(self.absolute(i, x, knobs));
                }
                Kind::Relative { step, .. } => {
                    let t = was.map_or(0, |w| hid_ticks(w, now, size));
                    if t != 0 {
                        out.push(ActionEvent::new(b.action, Value::Rel(t as f32 * step)));
                    }
                }
            }
        }
        out
    }

    pub fn midi(&mut self, m: MidiMsg, knobs: &dyn Targets) -> Vec<ActionEvent> {
        let ev = self.read_midi(m, knobs);
        self.spin(ev)
    }

    /// Touche physique d'une note, la même avec ou sans Shift.
    fn key(&self, s: Source) -> Option<(u8, u8)> {
        let (Source::Note { channel, number } | Source::Cc { channel, number }) = s else { return None };
        let layer = self.profile.layers.iter().find(|l| {
            l.channel == channel && matches!(s, Source::Note { .. }) && (l.bits == 0 || number & l.bits == l.bits)
        });
        Some(layer.map_or((channel, number), |l| (l.base, number & !l.bits)))
    }

    fn press(&mut self, src: Source, action: Action, out: &mut Vec<ActionEvent>) {
        let key = self.key(src);
        let pad = key.map(|(c, n)| {
            let mask = self.profile.same_pad.iter().find(|p| p.channel == c).map_or(0x7F, |p| p.mask);
            (c, n & mask)
        });
        if self.echo(action, pad) {
            return;
        }
        if let Some(k) = key {
            let held = self.down.entry(k).or_default();
            if !held.contains(&action) {
                held.push(action);
            }
        }
        out.push(ActionEvent::press(action));
    }

    fn read_midi(&mut self, m: MidiMsg, knobs: &dyn Targets) -> Vec<ActionEvent> {
        let mut out = vec![];
        let Some(src) = m.source() else { return out };
        if self.profile.shift == Some(src) {
            self.shift = m.is_down();
            return out;
        }
        if let Some(s) = &mut self.script {
            match s.midi(m, self.shift) {
                Ok((ev, handled)) => {
                    out.extend(ev);
                    if handled {
                        return out;
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "script de profil désactivé après une erreur");
                    self.script = None;
                }
            }
        }
        let mut key = src;
        let mut abs = unit(m.d2.into(), 7);
        match src {
            Source::PitchBend { .. } => abs = unit((m.d2 as u16) << 7 | m.d1 as u16, 14),
            Source::Cc { channel, number } if number < 64 => {
                let base = Source::Cc14 { channel, number: number % 32 };
                // Un numéro qui a sa propre fonction n'est pas la moitié d'une autre commande.
                if self.index.contains_key(&base) && !self.index.contains_key(&src) {
                    let w = self.wide.entry((channel, number % 32)).or_default();
                    let Some(v) = (if number < 32 { w.coarse(m.d2) } else { w.fine(m.d2) }) else { return out };
                    (key, abs) = (base, v);
                }
            }
            _ => {}
        }
        // Le relâchement d'une touche dont l'appui est connu, même si Shift a changé de position entre-temps.
        if !m.is_down()
            && let Some(held) = self.key(src).and_then(|k| self.down.remove(&k))
        {
            out.extend(held.into_iter().map(|a| ActionEvent::button(a, false)));
            return out;
        }
        for i in self.index.get(&key).cloned().unwrap_or_default() {
            let b = &self.profile.bindings[i];
            if b.shift.is_some_and(|s| s != self.shift) {
                continue;
            }
            match b.kind {
                Kind::Button { invert } => {
                    let a = b.action;
                    if m.is_down() != invert {
                        self.press(src, a, &mut out);
                    } else {
                        out.push(ActionEvent::button(a, false));
                    }
                }
                Kind::Absolute { .. } => out.extend(self.absolute(i, abs, knobs)),
                Kind::Relative { encoder, step } => {
                    let t = encoder.decode(m.d2);
                    if t != 0 {
                        out.push(ActionEvent::new(b.action, Value::Rel(t as f32 * step)));
                    }
                }
            }
        }
        out
    }

    /// Messages à envoyer pour mettre les voyants à jour : seulement les changements, et jamais en rafale.
    pub fn leds(&mut self, view: &AppView) -> Vec<[u8; 3]> {
        let mut out = vec![];
        let now = Instant::now();
        for lamp in &mut self.lamps {
            let leds = lamp.leds.iter().map(|i| &self.profile.leds[*i]);
            let lit = |a: Action| match a {
                Action::ScratchMode { deck } => self.platters.get(deck as usize).is_some_and(|p| p.vinyl),
                a => is_lit(a, view),
            };
            let on = leds.clone().filter(|l| lit(l.action)).last().map(|l| l.on);
            let v = on.or_else(|| leds.clone().next().map(|l| l.off)).unwrap_or(0) & 0x7F;
            // Un voyant pressé de changer attend son tour : seul son dernier état compte.
            if lamp.sent.is_some_and(|(old, t)| old == v || now - t < LED_GAP) {
                continue;
            }
            // Les voyants d'un contrôleur sans MIDI dépendent de chaque modèle : rien à envoyer.
            if let Some(m) = lamp.target.message(v) {
                lamp.sent = Some((v, now));
                out.push(m);
            }
        }
        out
    }

    /// Éteint tout, à la fermeture de l'application.
    pub fn dark(&self) -> Vec<[u8; 3]> {
        let off = |l: &Lamp| l.leds.first().map_or(0, |i| self.profile.leds[*i].off);
        self.lamps.iter().filter(|l| l.sent.is_some()).filter_map(|l| l.target.message(off(l))).collect()
    }

    /// Oublie l'état des voyants, par exemple après un test : tous seront renvoyés.
    pub fn reset_leds(&mut self) {
        self.lamps.iter_mut().for_each(|l| l.sent = None);
    }
}

impl Source {
    /// Message qui donne la valeur `v` à ce voyant.
    pub fn message(self, v: u8) -> Option<[u8; 3]> {
        Some(match self {
            Self::Note { channel, number } => [0x90 | (channel & 15), number & 0x7F, v & 0x7F],
            Self::Cc { channel, number } | Self::Cc14 { channel, number } => {
                [0xB0 | (channel & 15), number & 0x7F, v & 0x7F]
            }
            Self::PitchBend { channel } => [0xE0 | (channel & 15), 0, v & 0x7F],
            Self::Hid { .. } => return None,
        })
    }
}

pub fn is_lit(a: Action, v: &AppView) -> bool {
    let d = |i: u8| v.decks.get(i as usize).copied().unwrap_or_default();
    match a {
        // En lecture, fixe puis de plus en plus pressé à l'approche de la fin. À l'arrêt, il bat le temps du maître.
        Action::Play { deck } => match d(deck) {
            d if d.playing => match d.ending {
                0 => true,
                1 => v.slow,
                _ => v.fast,
            },
            d => d.loaded && v.blink,
        },
        Action::Cue { deck } => d(deck).loaded && !d(deck).playing,
        Action::Sync { deck } => d(deck).sync,
        Action::Keylock { deck } => d(deck).keylock,
        Action::Hotcue { deck, index } => d(deck).hotcues >> index.min(7) & 1 == 1,
        Action::Quantize { deck } => d(deck).quantize,
        Action::Slip { deck } => d(deck).slip,
        Action::LoopToggle { deck }
        | Action::LoopAuto { deck, .. }
        | Action::LoopIn { deck }
        | Action::LoopOut { deck } => d(deck).loop_active,
        Action::FxToggle { deck, slot } => d(deck).fx >> slot.min(7) & 1 == 1,
        Action::EqKill { deck, band } => d(deck).kills >> band.min(2) & 1 == 1,
        Action::Pfl { deck } => d(deck).pfl,
        Action::Leader { deck } => d(deck).leader,
        Action::PadFx { deck, index } => d(deck).pad_fx >> index.min(7) & 1 == 1,
        Action::StemMute { deck, stem } => d(deck).stems >> stem.min(7) & 1 == 1,
        Action::TempoArrow { deck, up } => d(deck).tempo_arrow == if up { 1 } else { -1 },
        Action::BeatArrow { deck, left } => d(deck).beat_arrow == if left { 1 } else { -1 },
        Action::TempoZero { deck } => d(deck).tempo_zero,
        Action::Sampler { slot } => v.sampler >> slot.min(15) & 1 == 1,
        Action::Record => v.recording,
        Action::Automix => v.automix,
        Action::GuideToggle => v.guide,
        Action::Power => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHEEL: Source = Source::Cc { channel: 0, number: 6 };
    const TOUCH: Source = Source::Note { channel: 0, number: 6 };
    const VINYL: Source = Source::Note { channel: 0, number: 7 };

    fn mapper(sources: &[(Source, Action)]) -> Mapper {
        let kind = |s| match s {
            Source::Cc { .. } => Kind::Relative { encoder: Encoder::TwosComplement, step: 0.5 },
            _ => Kind::Button { invert: false },
        };
        let bindings =
            sources.iter().map(|(s, a)| Binding { source: *s, kind: kind(*s), action: *a, shift: None }).collect();
        let mut m = Mapper::new(Profile { bindings, ..Profile::default() });
        // Les messages du test se suivent à la microseconde près.
        m.prefs.double_ms = 0;
        m
    }

    fn send(m: &mut Mapper, b: [u8; 3]) -> Vec<ActionEvent> {
        m.midi(MidiMsg::parse(&b).unwrap(), &())
    }

    #[test]
    fn a_single_wheel_nudges_and_scratches_when_touched() {
        let (jog, scratch) = (Action::Jog { deck: 0 }, Action::Scratch { deck: 0 });
        let touch = Action::ScratchTouch { deck: 0 };
        let mode = Action::ScratchMode { deck: 0 };
        let mut m = mapper(&[(WHEEL, jog), (TOUCH, touch), (VINYL, mode)]);
        let turn = |a| vec![ActionEvent::new(a, Value::Rel(0.5))];
        assert_eq!(send(&mut m, [0xB0, 6, 1]), turn(jog));
        assert_eq!(send(&mut m, [0x90, 6, 127]), [ActionEvent::press(touch)]);
        assert_eq!(send(&mut m, [0xB0, 6, 1]), turn(scratch));
        // Mode vinyle coupé plateau touché : le deck est relâché tout de suite.
        let off = [ActionEvent::button(touch, false), ActionEvent::button(mode, false)];
        assert_eq!(send(&mut m, [0x90, 7, 127]), off);
        assert_eq!(send(&mut m, [0x90, 7, 0]), []);
        assert_eq!(send(&mut m, [0xB0, 6, 1]), turn(jog));
        assert_eq!(send(&mut m, [0x90, 6, 0]), []);
        assert_eq!(send(&mut m, [0x90, 6, 127]), []);
        assert_eq!(send(&mut m, [0x90, 7, 127]), [ActionEvent::press(mode)]);
        assert_eq!(send(&mut m, [0x90, 6, 0]), []);
    }

    #[test]
    fn a_wheel_without_touch_sensor_scratches_while_it_moves() {
        let mut m = mapper(&[(WHEEL, Action::Jog { deck: 2 }), (VINYL, Action::ScratchMode { deck: 2 })]);
        let touch = |down| ActionEvent::button(Action::ScratchTouch { deck: 2 }, down);
        assert_eq!(send(&mut m, [0xB0, 6, 127]), [ActionEvent::new(Action::Jog { deck: 2 }, Value::Rel(-0.5))]);
        send(&mut m, [0x90, 7, 127]);
        let scratch = ActionEvent::new(Action::Scratch { deck: 2 }, Value::Rel(0.5));
        assert_eq!(send(&mut m, [0xB0, 6, 1]), [touch(true), scratch]);
        assert_eq!(send(&mut m, [0xB0, 6, 1]), [scratch]);
        assert_eq!(m.tick(), []);
        std::thread::sleep(RELEASE + Duration::from_millis(20));
        assert_eq!(m.tick(), [touch(false)]);
        assert_eq!(m.tick(), []);
    }
}
