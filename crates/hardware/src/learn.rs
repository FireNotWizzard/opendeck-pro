//! MIDI Learn : devine la nature d'un contrôle à partir des messages reçus pendant qu'on le manipule.

use std::collections::BTreeSet;

use crate::mapping::{Encoder, Kind, MidiMsg, Source};

#[derive(Clone, Debug, PartialEq)]
pub struct Learned {
    pub source: Source,
    pub kind: Kind,
}

/// Accumule les messages d'un geste. [`Learner::feed`] renvoie un résultat dès qu'il est sans ambiguïté.
#[derive(Default)]
pub struct Learner {
    seen: Vec<MidiMsg>,
}

impl Learner {
    pub fn feed(&mut self, m: MidiMsg) -> Option<Learned> {
        m.source()?;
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
                if set.iter().all(|v| *v == 0 || *v == 127) && set.contains(&127) && (set.len() == 2 || idle) {
                    return Some(Learned { source: src, kind: Kind::Button { invert: false } });
                }
                // Encodeur : valeurs groupées près de 0/127 ou de 64, sans progression continue.
                let near = |c: i32| set.iter().all(|v| (*v as i32 - c).abs() <= 8);
                let wraps = set.iter().all(|v| *v <= 8 || *v >= 120);
                let steps = vals.windows(2).filter(|w| w[0].abs_diff(w[1]) == 1).count();
                if same.len() >= 6 || idle {
                    let moving = steps * 2 > vals.len();
                    if !moving && wraps && !set.contains(&0) {
                        return Some(Learned { source: src, kind: rel(Encoder::TwosComplement) });
                    }
                    if !moving && near(64) && same.len() >= 3 {
                        let e = if set.contains(&64) || set.iter().any(|v| (56..64).contains(v)) {
                            Encoder::Offset64
                        } else {
                            Encoder::SignMagnitude
                        };
                        return Some(Learned { source: src, kind: rel(e) });
                    }
                    if set.len() >= 3 || idle {
                        return Some(Learned { source: src, kind: abs });
                    }
                }
                None
            }
            Source::Cc14 { .. } => None,
        }
    }
}

fn rel(encoder: Encoder) -> Kind {
    Kind::Relative { encoder, step: 0.01 }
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
}
