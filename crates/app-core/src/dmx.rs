//! Éclairage DMX minimal par Art-Net (UDP). Désactivé par défaut.

use std::net::{Ipv4Addr, UdpSocket};

use opendeck_engine::shared::EngineState;

use crate::App;
use crate::config::{DmxMode, DmxPrefs};

#[derive(Default)]
pub struct Dmx {
    socket: Option<UdpSocket>,
    seq: u8,
    was_on: bool,
}

/// Paquet ArtDmx (Art-Net 4) pour un univers complet.
pub fn packet(seq: u8, universe: u16, data: &[u8; 512]) -> Vec<u8> {
    let mut p = Vec::with_capacity(530);
    p.extend(b"Art-Net\0");
    p.extend(0x5000u16.to_le_bytes());
    p.extend(14u16.to_be_bytes());
    p.extend([seq, 0]);
    p.extend(universe.to_le_bytes());
    p.extend(512u16.to_be_bytes());
    p.extend(data);
    p
}

fn hue(h: f64) -> [f32; 3] {
    let f = |n: f64| {
        let k = (n + h.rem_euclid(1.0) * 6.0).rem_euclid(6.0);
        (1.0 - k.min(4.0 - k).clamp(0.0, 1.0)) as f32
    };
    [f(5.0), f(3.0), f(1.0)]
}

/// Couleur de chaque projecteur RVB pour l'état courant. `energy` : 0..1.
pub fn scene(p: &DmxPrefs, beat: f64, level: f32, energy: f32) -> [u8; 512] {
    let mut out = [0u8; 512];
    let base = p.color.map(|c| c as f32 / 255.0);
    let n = p.fixtures.len().max(1);
    let decay = (1.0 - beat.rem_euclid(1.0) as f32).powi(2);
    for (i, addr) in p.fixtures.iter().enumerate() {
        let (c, v) = match p.mode {
            DmxMode::BeatChase => {
                let on = (beat.floor().rem_euclid(n as f64)) as usize == i;
                (base, if on { decay } else { 0.06 })
            }
            DmxMode::Energy => {
                (hue(0.66 - 0.66 * energy as f64 + i as f64 / n as f64 * 0.15), 0.25 + 0.75 * energy * decay)
            }
            DmxMode::Pulse => (base, level.clamp(0.0, 1.0).sqrt()),
        };
        for (k, x) in c.iter().enumerate() {
            if let Some(o) = out.get_mut(*addr as usize - 1 + k) {
                *o = (x * v * p.brightness * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

impl App {
    pub(crate) fn dmx_tick(&self, st: &EngineState) {
        let p = {
            let s = self.settings.read();
            if !s.dmx.enabled && !self.dmx.lock().was_on {
                return;
            }
            s.dmx.clone()
        };
        let Ok(ip) = p.target.parse::<Ipv4Addr>() else { return };
        let mut d = self.dmx.lock();
        if d.socket.is_none() {
            d.socket = UdpSocket::bind("0.0.0.0:0")
                .ok()
                .filter(|s| s.set_nonblocking(true).is_ok() && s.set_broadcast(true).is_ok());
        }
        let data = if p.enabled {
            let g = self.decks.lock();
            let lead =
                st.decks.iter().position(|d| d.leader && d.playing).or_else(|| st.decks.iter().position(|d| d.playing));
            let energy = lead
                .and_then(|i| {
                    let a = g[i].analysis.as_ref()?;
                    let pos = st.decks[i].position;
                    a.sections.iter().find(|s| (s.start..s.end).contains(&pos)).map(|s| s.energy)
                })
                .unwrap_or(0.0);
            drop(g);
            scene(&p, st.clock_beat, st.master_peak[0].max(st.master_peak[1]), energy)
        } else {
            // Extinction propre au moment où l'éclairage est désactivé.
            [0; 512]
        };
        d.was_on = p.enabled;
        d.seq = d.seq.checked_add(1).unwrap_or(1);
        let pkt = packet(d.seq, p.universe, &data);
        if let Some(s) = &d.socket {
            let _ = s.send_to(&pkt, (ip, 6_454));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artnet_packet_layout() {
        let mut d = [0u8; 512];
        d[0] = 255;
        let p = packet(7, 0x0102, &d);
        assert_eq!(p.len(), 530);
        assert_eq!(&p[..8], b"Art-Net\0");
        assert_eq!(p[8..18], [0x00, 0x50, 0, 14, 7, 0, 0x02, 0x01, 2, 0]);
        assert_eq!(p[18], 255);
    }

    #[test]
    fn scenes_stay_in_range() {
        for mode in [DmxMode::BeatChase, DmxMode::Energy, DmxMode::Pulse] {
            let p = DmxPrefs { mode, fixtures: vec![1, 510], ..Default::default() };
            let a = scene(&p, 4.0, 1.0, 1.0);
            assert!(a[..3].iter().any(|x| *x > 100), "{mode:?}");
            scene(&p, f64::from(-3), 9.0, -1.0);
        }
        assert_eq!(hue(0.0), [1.0, 0.0, 0.0]);
    }
}
