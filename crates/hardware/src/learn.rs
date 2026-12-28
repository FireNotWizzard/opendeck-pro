//! Apprentissage : devine la nature d'une commande à partir de ce qu'elle envoie pendant qu'on la manipule.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::mapping::{Encoder, Kind, MidiMsg, Source, hid_field, hid_ticks};

/// Ce que la fonction choisie attend. Lève le doute quand un même geste peut se lire de deux façons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Need {
    Button,
    Absolute,
    Relative,
    #[default]
    Any,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Learned {
    pub source: Source,
    pub kind: Kind,
}

/// Accumule les messages d'un geste. [`Learner::feed`] renvoie un résultat dès qu'il est sans ambiguïté.
#[derive(Default)]
pub struct Learner {
    pub need: Need,
    seen: Vec<MidiMsg>,
}

impl Learner {
    pub fn new(need: Need) -> Self {
        Self { need, seen: vec![] }
    }

    pub fn feed(&mut self, m: MidiMsg) -> Option<Learned> {
        let src = m.source()?;
        let note = matches!(src, Source::Note { .. });
        // Tourner un plateau, c'est aussi le toucher ; appuyer dessus le fait souvent bouger un peu.
        match self.need {
            Need::Absolute | Need::Relative if note => return None,
            Need::Button if !note && m.d2 != 0 && m.d2 != 127 => return None,
            _ => {}
        }
        self.seen.push(m);
        if self.seen.len() > 256 {
            self.seen.remove(0);
        }
        self.decide(false)
    }

    /// À appeler quand l'utilisateur ne touche plus à rien depuis environ 600 ms.
    pub fn settle(&self) -> Option<Learned> {
        self.decide(true)
    }

    fn decide(&self, idle: bool) -> Option<Learned> {
        let last = *self.seen.last()?;
        let src = last.source()?;
        let same: Vec<MidiMsg> = self.seen.iter().copied().filter(|m| m.source() == Some(src)).collect();
        let abs = Kind::Absolute { curve: Default::default(), invert: false, soft_takeover: true };
        match src {
            Source::Note { .. } => {
                // Appui et relâchement vus, ou geste terminé.
                let up = same.iter().any(|m| !m.is_down());
                (up || idle).then_some(Learned { source: src, kind: Kind::Button { invert: false } })
            }
            Source::PitchBend { .. } => (same.len() >= 4 || idle).then_some(Learned { source: src, kind: abs }),
            Source::Cc { channel, number } => {
                // 14 bits : le même canal alterne n et n + 32.
                let pair = if number >= 32 { number - 32 } else { number + 32 };
                let partner =
                    self.seen.iter().filter(|m| m.source() == Some(Source::Cc { channel, number: pair })).count();
                if number.min(pair) < 32 && partner >= 3 && same.len() >= 3 {
                    return Some(Learned { source: Source::Cc14 { channel, number: number.min(pair) }, kind: abs });
                }
                let vals: Vec<u8> = same.iter().map(|m| m.d2).collect();
                let set: BTreeSet<u8> = vals.iter().copied().collect();
                let toggles = set.iter().all(|v| *v == 0 || *v == 127) && set.contains(&127);
                match self.need {
                    Need::Button => {
                        let both = toggles && set.len() == 2;
                        return both.then_some(Learned { source: src, kind: Kind::Button { invert: false } });
                    }
                    Need::Any if toggles && (set.len() == 2 || idle) => {
                        return Some(Learned { source: src, kind: Kind::Button { invert: false } });
                    }
                    _ => {}
                }
                // Encodeur : valeurs groupées près de 0/127 ou de 64, sans progression continue.
                let near = |c: i32| set.iter().all(|v| (*v as i32 - c).abs() <= 8);
                let wraps = set.iter().all(|v| *v <= 8 || *v >= 120);
                let steps = vals.windows(2).filter(|w| w[0].abs_diff(w[1]) == 1).count();
                if same.len() >= 6 || idle {
                    let moving = match self.need {
                        Need::Relative => false,
                        Need::Absolute => true,
                        _ => steps * 2 > vals.len(),
                    };
                    let turning = (wraps && !set.contains(&0)) || (near(64) && same.len() >= 3);
                    if self.need == Need::Relative || (!moving && turning) {
                        return Some(Learned { source: src, kind: rel(encoder_of(&set)) });
                    }
                    if self.need != Need::Relative && (set.len() >= 3 || idle) {
                        return Some(Learned { source: src, kind: abs });
                    }
                }
                None
            }
            Source::Cc14 { .. } | Source::Hid { .. } => None,
        }
    }
}

/// Codage d'un encodeur d'après les valeurs vues. Dans un seul sens, 65 veut presque toujours dire « un cran après 64 ».
fn encoder_of(set: &BTreeSet<u8>) -> Encoder {
    let any = |lo: u8, hi: u8| set.range(lo..=hi).next().is_some();
    if any(40, 64) {
        Encoder::Offset64
    } else if any(65, 88) {
        if any(1, 24) { Encoder::SignMagnitude } else { Encoder::Offset64 }
    } else {
        Encoder::TwosComplement
    }
}

fn rel(encoder: Encoder) -> Kind {
    Kind::Relative { encoder, step: 0.01 }
}

/// Octets d'un rapport HID qui bougent pendant le geste.
#[derive(Default)]
struct Track {
    last: Vec<u8>,
    /// Valeurs successives de chaque octet, sans répétition immédiate.
    seen: Vec<Vec<u8>>,
}

/// Apprentissage pour un contrôleur sans MIDI. Le fabricant ne dit pas où se trouve chaque commande dans le rapport :
/// on compare les rapports entre eux pendant le geste.
#[derive(Default)]
pub struct HidLearner {
    pub need: Need,
    reports: HashMap<u8, Track>,
}

/// Au-delà, l'historique d'un octet n'apprend plus rien.
const HISTORY: usize = 512;

impl HidLearner {
    pub fn new(need: Need) -> Self {
        Self { need, reports: HashMap::new() }
    }

    /// État de l'appareil avant le geste : beaucoup n'envoient un rapport que lorsque quelque chose change.
    pub fn before(&mut self, report: u8, data: &[u8]) {
        self.reports
            .entry(report)
            .or_insert_with(|| Track { last: data.to_vec(), seen: data.iter().map(|b| vec![*b]).collect() });
    }

    /// Renvoie `true` si le rapport contient autre chose que le tremblement d'un potentiomètre au repos.
    pub fn feed(&mut self, report: u8, data: &[u8]) -> bool {
        self.before(report, data);
        let t = self.reports.entry(report).or_default();
        if t.last.len() != data.len() {
            return false;
        }
        let mut moved = false;
        for (i, (new, old)) in data.iter().zip(&t.last).enumerate() {
            if new != old {
                moved |= new.abs_diff(*old) > 2 || t.seen[i].len() < 3;
                if t.seen[i].len() < HISTORY {
                    t.seen[i].push(*new);
                }
            }
        }
        t.last.copy_from_slice(data);
        moved
    }

    /// Oublie un geste resté sans conclusion, pour que le suivant soit jugé seul. Un bouton encore tenu est gardé.
    pub fn restart(&mut self) {
        for t in self.reports.values_mut() {
            for (v, b) in t.seen.iter_mut().zip(&t.last).filter(|(v, _)| v.len() > 2) {
                *v = vec![*b];
            }
        }
    }

    /// Geste d'un bouton terminé : un seul bit s'est allumé puis éteint, et rien d'autre n'a vraiment bougé.
    /// À lire après un court calme : un potentiomètre qui tremble aura basculé plus d'une fois entre-temps.
    pub fn button(&self) -> Option<Learned> {
        if !matches!(self.need, Need::Button | Need::Any) {
            return None;
        }
        let mut found = None;
        for (report, t) in &self.reports {
            for (i, v) in t.seen.iter().enumerate() {
                let distinct: BTreeSet<u8> = v.iter().copied().collect();
                match (distinct.len(), v.as_slice()) {
                    (1, _) => {}
                    (2, [a, b, z]) if a == z && (a ^ b).count_ones() == 1 && b & !a != 0 => {
                        if found.is_some() {
                            return None;
                        }
                        let bit = i as u16 * 8 + (a ^ b).trailing_zeros() as u16;
                        found = Some(Source::Hid { report: *report, bit, size: 1, max: 0 });
                    }
                    // Un potentiomètre voisin qui tremble ne doit pas empêcher d'apprendre le bouton.
                    (n, _) if n <= 6 && spread(&distinct) <= 6 => {}
                    _ => return None,
                }
            }
        }
        found.map(|source| Learned { source, kind: Kind::Button { invert: false } })
    }

    /// Geste continu terminé, après environ 600 ms de calme : fader, potentiomètre ou encodeur.
    pub fn settle(&self) -> Option<Learned> {
        if let Some(b) = self.button() {
            return Some(b);
        }
        if self.need == Need::Button {
            return None;
        }
        // L'octet qui a pris le plus de valeurs est le poids faible de la commande.
        let bytes = self.reports.iter().flat_map(|(r, t)| t.seen.iter().enumerate().map(move |(i, v)| (r, t, i, v)));
        let variety = |v: &[u8]| v.iter().collect::<BTreeSet<_>>().len();
        let (report, t, i, v) = bytes.max_by_key(|(_, _, _, v)| (variety(v), v.len()))?;
        if variety(v) < 3 {
            return None;
        }
        let at = |bit: u16, size: u8, max: u32| Source::Hid { report: *report, bit, size, max };
        let bit = i as u16 * 8;
        let next = t.seen.get(i + 1).filter(|n| (2..=v.len()).contains(&n.len()));
        let counter = |size: u8, from: u16, vals: &[u8]| {
            let vals: Vec<u32> = vals.iter().filter_map(|x| hid_field(&[*x], from % 8, size)).collect();
            let step = vals.windows(2).map(|w| hid_ticks(w[0], w[1], size).unsigned_abs()).max().unwrap_or(0);
            let wraps = vals.windows(2).any(|w| w[0].abs_diff(w[1]) > (1u32 << size) / 2);
            (step, wraps)
        };
        // Encodeur sur un demi-octet : l'autre moitié ne change pas.
        for (from, mask) in [(0u16, 0xF0u8), (4, 0x0F)] {
            if v.iter().all(|x| x & mask == v[0] & mask) {
                let (step, wraps) = counter(4, from, v);
                if step <= 3 && (wraps || self.need == Need::Relative) {
                    return Some(Learned { source: at(bit + from, 4, 0), kind: rel(Encoder::TwosComplement) });
                }
            }
        }
        if self.need == Need::Relative || (self.need == Need::Any && next.is_none() && counter(8, 0, v).1) {
            // Compteur large : l'octet suivant avance quand celui-ci repasse par zéro.
            let size = if next.is_some_and(|n| n.windows(2).all(|w| hid_ticks(w[0].into(), w[1].into(), 8).abs() == 1))
            {
                16
            } else {
                8
            };
            return Some(Learned { source: at(bit, size, 0), kind: rel(Encoder::TwosComplement) });
        }
        let top = |m: u32| (m.max(1) + 1).next_power_of_two() - 1;
        let source = match next {
            // La résolution réelle se lit sur la butée haute atteinte : 10, 12, 14 ou 16 bits.
            Some(n) => {
                let hi = n.iter().copied().max().unwrap_or(0) as u32;
                at(bit, 16, top(hi) << 8 | 0xFF)
            }
            None => at(bit, 8, top(v.iter().copied().max().unwrap_or(0) as u32)),
        };
        Some(Learned { source, kind: Kind::Absolute { curve: Default::default(), invert: false, soft_takeover: true } })
    }
}

fn spread(v: &BTreeSet<u8>) -> u8 {
    v.last().zip(v.first()).map_or(0, |(a, b)| a - b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(v: &[(u8, u8, u8)]) -> Option<Learned> {
        let mut l = Learner::default();
        for (s, a, b) in v {
            if let Some(r) = l.feed(MidiMsg { status: *s, d1: *a, d2: *b }) {
                return Some(r);
            }
        }
        l.settle()
    }

    #[test]
    fn recognises_each_kind_of_control() {
        let b = run(&[(0x91, 11, 127), (0x81, 11, 0)]).unwrap();
        assert_eq!(
            b,
            Learned { source: Source::Note { channel: 1, number: 11 }, kind: Kind::Button { invert: false } }
        );
        assert!(matches!(run(&[(0xB0, 20, 127), (0xB0, 20, 0)]).unwrap().kind, Kind::Button { .. }));
        let fader: Vec<_> = (40..60).map(|v| (0xB0, 7, v)).collect();
        assert!(matches!(run(&fader).unwrap().kind, Kind::Absolute { .. }));
        let enc: Vec<_> = [1, 1, 2, 127, 126, 1, 1].iter().map(|v| (0xB2, 9, *v)).collect();
        assert_eq!(run(&enc).unwrap().kind, rel(Encoder::TwosComplement));
        let enc: Vec<_> = [65, 65, 63, 66, 63, 65, 63].iter().map(|v| (0xB2, 9, *v)).collect();
        assert_eq!(run(&enc).unwrap().kind, rel(Encoder::Offset64));
        let wide: Vec<_> =
            (0..12).map(|i| if i % 2 == 0 { (0xB0, 5, 60 + i / 6) } else { (0xB0, 37, i * 9) }).collect();
        assert_eq!(run(&wide).unwrap().source, Source::Cc14 { channel: 0, number: 5 });
        assert!(matches!(
            run(&[(0xE3, 0, 64), (0xE3, 9, 70), (0xE3, 9, 71), (0xE3, 9, 75)]).unwrap().source,
            Source::PitchBend { channel: 3 }
        ));
        assert!(run(&[(0xF8, 0, 0)]).is_none());
    }

    #[test]
    fn a_platter_is_learned_apart_from_its_touch_sensor() {
        let gesture = [(0x90, 0x36, 127), (0xB0, 0x22, 65), (0xB0, 0x22, 66), (0xB0, 0x22, 65), (0x90, 0x36, 0)];
        let learn = |need| {
            let mut l = Learner::new(need);
            gesture.iter().find_map(|(s, a, b)| l.feed(MidiMsg { status: *s, d1: *a, d2: *b })).or_else(|| l.settle())
        };
        assert_eq!(learn(Need::Button).unwrap().source, Source::Note { channel: 0, number: 0x36 });
        let turn = learn(Need::Relative).unwrap();
        assert_eq!(turn.source, Source::Cc { channel: 0, number: 0x22 });
        assert_eq!(turn.kind, rel(Encoder::Offset64), "0x41 vers la droite : repos à 64");
    }

    /// Rapport de 12 octets : boutons, compteur 4 bits, plateau 16 bits, fader 12 bits qui tremble, potentiomètre 8 bits.
    struct Fake([u8; 12]);
    impl Fake {
        fn new() -> Self {
            Self([0x00, 0x00, 0x00, 0x05, 0x10, 0xFE, 0x00, 0x08, 0xF0, 0x01, 0x40, 0x00])
        }
    }

    fn learn(need: Need, n: usize, step: impl Fn(&mut [u8; 12], usize)) -> Option<Learned> {
        let mut l = HidLearner::new(need);
        let mut f = Fake::new();
        l.before(1, &f.0);
        for k in 0..n {
            step(&mut f.0, k);
            // Un autre fader tremble en permanence, comme sur un vrai contrôleur.
            f.0[8] = 0xF0 + (k % 2) as u8;
            l.feed(1, &f.0);
        }
        l.settle()
    }

    #[test]
    fn finds_each_control_inside_a_raw_report() {
        let hid = |bit, size, max| Source::Hid { report: 1, bit, size, max };
        let press = |r: &mut [u8; 12], k: usize| r[1] = if (2..5).contains(&k) { 0x20 } else { 0 };
        let b = learn(Need::Button, 9, press).unwrap();
        assert_eq!(b, Learned { source: hid(13, 1, 0), kind: Kind::Button { invert: false } });

        let e = learn(Need::Any, 20, |r, _| r[3] = (r[3] & 0xF0) | ((r[3] + 1) & 0x0F)).unwrap();
        assert_eq!((e.source, e.kind), (hid(24, 4, 0), rel(Encoder::TwosComplement)));

        let jog = |r: &mut [u8; 12], _: usize| {
            let v = u16::from_le_bytes([r[4], r[5]]).wrapping_add(37);
            r[4..6].copy_from_slice(&v.to_le_bytes());
        };
        assert_eq!(learn(Need::Relative, 60, jog).unwrap().source, hid(32, 16, 0));

        let fader = |r: &mut [u8; 12], _: usize| {
            let v = (u16::from_le_bytes([r[6], r[7]]) + 61).min(4_095);
            r[6..8].copy_from_slice(&v.to_le_bytes());
        };
        let a = learn(Need::Absolute, 40, fader).unwrap();
        assert_eq!(a.source, hid(48, 16, 4_095));
        assert!(matches!(a.kind, Kind::Absolute { .. }));

        let knob = |r: &mut [u8; 12], _: usize| r[10] = r[10].saturating_add(5);
        assert_eq!(learn(Need::Absolute, 45, knob).unwrap().source, hid(80, 8, 255));
        assert!(learn(Need::Button, 45, knob).is_none(), "un potentiomètre n'est pas un bouton");
        assert!(learn(Need::Button, 30, |_, _| {}).is_none(), "le tremblement seul n'apprend rien");
        assert!(learn(Need::Absolute, 30, |_, _| {}).is_none(), "le tremblement seul n'apprend rien");
    }

    #[test]
    fn counters_wrap_the_short_way() {
        assert_eq!((hid_ticks(15, 0, 4), hid_ticks(0, 15, 4), hid_ticks(65_530, 4, 16)), (1, -1, 10));
        assert_eq!(hid_field(&[0x00, 0xFF, 0x0F], 8, 12), Some(0xFFF));
        assert_eq!(hid_field(&[0x00], 4, 8), None);
    }
}
