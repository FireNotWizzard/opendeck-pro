//! Formes d'onde 3 bandes en mémoire compacte.
//!
//! Format binaire `ODW1` : magie (4), colonnes par seconde en f32 LE (4), nombre de colonnes en
//! u32 LE (4), puis 4 octets par colonne : crête globale, grave, médium, aigu. L'échelle est en
//! racine carrée (`255·√x`) pour garder du détail dans les passages calmes.

use opendeck_engine::Frame;
use opendeck_engine::dsp::Isolator3;

pub const COLUMNS_PER_SEC: f64 = 300.0;
pub const OVERVIEW_COLUMNS: usize = 1_200;
const MAGIC: &[u8; 4] = b"ODW1";

#[derive(Clone, Debug, PartialEq)]
pub struct Waveform {
    pub rate: f32,
    pub data: Vec<[u8; 4]>,
}

fn quant(v: f32) -> u8 {
    (v.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8
}

impl Waveform {
    pub fn compute(frames: &[Frame], sr: u32) -> Self {
        let mut iso = Isolator3::with_crossovers(sr as f32, 200.0, 2_500.0);
        let step = sr as f64 / COLUMNS_PER_SEC;
        let n = (frames.len() as f64 / step).ceil() as usize;
        let mut data = Vec::with_capacity(n);
        for i in 0..n {
            let (a, b) = ((i as f64 * step) as usize, (((i + 1) as f64 * step) as usize).min(frames.len()));
            let mut m = [0.0f32; 4];
            for f in &frames[a.min(b)..b] {
                let s = iso.split(*f);
                m[0] = m[0].max(f[0].abs()).max(f[1].abs());
                for k in 0..3 {
                    m[k + 1] = m[k + 1].max(s[k][0].abs()).max(s[k][1].abs());
                }
            }
            data.push(m.map(quant));
        }
        Self { rate: COLUMNS_PER_SEC as f32, data }
    }

    /// Réduit à `columns` colonnes en combinant crête et moyenne : la silhouette du morceau reste lisible.
    pub fn overview(&self, columns: usize) -> Self {
        let n = self.data.len();
        let data = (0..columns.min(n))
            .map(|i| {
                let c = columns.min(n);
                let s = &self.data[i * n / c..((i + 1) * n / c).max(i * n / c + 1)];
                std::array::from_fn(|k| {
                    let peak = s.iter().map(|v| v[k]).max().unwrap_or(0) as u32;
                    let mean = s.iter().map(|v| v[k] as u32).sum::<u32>() / s.len() as u32;
                    ((peak + mean) / 2) as u8
                })
            })
            .collect::<Vec<_>>();
        let rate = if n == 0 { self.rate } else { self.rate * data.len() as f32 / n as f32 };
        Self { rate, data }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(12 + self.data.len() * 4);
        v.extend_from_slice(MAGIC);
        v.extend_from_slice(&self.rate.to_le_bytes());
        v.extend_from_slice(&(self.data.len() as u32).to_le_bytes());
        v.extend(self.data.iter().flatten());
        v
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let body = b.strip_prefix(MAGIC)?;
        let (rate, body) = body.split_first_chunk::<4>()?;
        let (n, body) = body.split_first_chunk::<4>()?;
        let rate = f32::from_le_bytes(*rate);
        if !(rate.is_finite() && rate > 0.0) || body.len() != (u32::from_le_bytes(*n) as usize).checked_mul(4)? {
            return None;
        }
        Some(Self { rate, data: body.as_chunks::<4>().0.to_vec() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_and_binary_format() {
        let sr = 48_000;
        let tone = |hz: f32| -> Vec<Frame> {
            (0..sr)
                .map(|i| {
                    let v = (std::f32::consts::TAU * hz * i as f32 / sr as f32).sin() * 0.8;
                    [v, v]
                })
                .collect()
        };
        for (hz, band) in [(60.0, 1), (800.0, 2), (9_000.0, 3)] {
            let w = Waveform::compute(&tone(hz), sr);
            assert_eq!(w.data.len(), 300);
            let c = w.data[150];
            assert_eq!((1..4).max_by_key(|k| c[*k]), Some(band), "{hz} Hz : {c:?}");
            assert!(c[0] > 220);
            assert_eq!(Waveform::from_bytes(&w.to_bytes()), Some(w.clone()));
            assert_eq!(w.overview(100).data.len(), 100);
        }
        for bad in [&b""[..], b"ODW1", b"ODW1\0\0\0\0\xff\xff\xff\xff", b"nope00000000"] {
            assert!(Waveform::from_bytes(bad).is_none());
        }
        assert_eq!(Waveform::compute(&[], sr).overview(10).data.len(), 0);
    }
}
