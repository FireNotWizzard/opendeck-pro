//! Empreinte acoustique (Haitsma & Kalker, 2002) : reconnaît le même enregistrement malgré un
//! réencodage, un changement de volume ou un décalage de début.

use crate::spectral::Stft;

const BANDS: usize = 33;
/// Empreintes par seconde.
pub const RATE: f64 = 10.0;
/// Portion analysée, à partir du premier son audible.
const MAX_SECS: f64 = 150.0;

pub fn compute(x: &[f32], sr: u32) -> Vec<u32> {
    let start = x.iter().position(|v| v.abs() > 0.01).unwrap_or(0);
    let x = &x[start..];
    let size = if sr >= 88_200 { 32_768 } else { 16_384 };
    let mut st = Stft::new(size);
    let bin = sr as f64 / size as f64;
    // Bandes logarithmiques 300–2000 Hz : survivent aux MP3 bas débit et aux petites enceintes.
    let edges: Vec<usize> = (0..=BANDS)
        .map(|i| (300.0 * (2_000.0f64 / 300.0).powf(i as f64 / BANDS as f64) / bin).round() as usize)
        .collect();
    let hop = sr as f64 / RATE;
    let n = ((x.len() as f64 / hop) as usize).min((MAX_SECS * RATE) as usize);
    let mut prev = [0.0f32; BANDS];
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let m = st.at(x, (i as f64 * hop) as usize);
        let e: [f32; BANDS] =
            std::array::from_fn(|b| m[edges[b]..edges[b + 1].max(edges[b] + 1)].iter().map(|v| v * v).sum());
        let mut h = 0u32;
        for b in 0..BANDS - 1 {
            let d = (e[b] - e[b + 1]) - (prev[b] - prev[b + 1]);
            h |= u32::from(d > 0.0) << b;
        }
        prev = e;
        if i > 0 {
            out.push(h);
        }
    }
    out
}

pub fn to_bytes(f: &[u32]) -> Vec<u8> {
    f.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn from_bytes(b: &[u8]) -> Vec<u32> {
    b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

/// Similarité 0..1 en testant des décalages de ±3 s. Au-delà de 0,8 il s'agit du même enregistrement ;
/// deux morceaux sans rapport donnent environ 0,5.
pub fn similarity(a: &[u32], b: &[u32]) -> f32 {
    let mut best = 0.0f32;
    for off in -30i64..=30 {
        let (mut bits, mut n) = (0u64, 0u64);
        for (i, x) in a.iter().enumerate() {
            let j = i as i64 + off;
            if j >= 0 && (j as usize) < b.len() {
                bits += (x ^ b[j as usize]).count_ones() as u64;
                n += 32;
            }
        }
        if n >= 32 * 80 {
            best = best.max(1.0 - bits as f32 / n as f32);
        }
    }
    best
}
