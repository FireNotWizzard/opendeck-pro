//! Modèles ONNX, tous calculés sur le spectre complexe : la STFT reste hors du graphe, en virgule flottante.
//! MDX-Net a un réseau par source ; SCNet et Mel-Band RoFormer donnent toutes leurs sources d'un coup.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use opendeck_engine::Frame;
use opendeck_engine::stemset::{BASS, DRUMS, MELODY, OTHER, VOCALS};
use ort::session::Session;
use ort::value::{Outlet, TensorRef};
use realfft::num_complex::Complex32;

use crate::runtime::{Provider, Runtime};
use crate::schedule::{Backend, Model, StemBlock};
use crate::stft::Stft;
use crate::{Result, StemError};

fn rt(e: impl std::fmt::Display) -> StemError {
    StemError::Runtime(e.to_string())
}

fn dims(o: Option<&Outlet>) -> Vec<i64> {
    o.and_then(|o| o.dtype().tensor_shape().map(|s| s.to_vec())).unwrap_or_default()
}

/// Stems d'un modèle à quatre sources, et d'un modèle qui n'isole que la voix.
const FOUR: u8 = 1 << VOCALS | 1 << DRUMS | 1 << BASS | 1 << MELODY;
const VOICE: u8 = 1 << VOCALS | 1 << OTHER;

/// Spectres des deux canaux rangés comme les réseaux les attendent : pour chaque source et chaque canal,
/// partie réelle puis partie imaginaire, `[cases][trames]`.
struct Planes {
    bins: usize,
    frames: usize,
    data: Vec<f32>,
}

impl Planes {
    fn new(bins: usize, frames: usize) -> Self {
        Self { bins, frames, data: vec![0.0; 4 * bins * frames] }
    }

    fn fill(&mut self, stft: &Stft, input: &[Frame], gain: f32) {
        let (bins, frames) = (self.bins, self.frames);
        for c in 0..2 {
            let x: Vec<f32> = input.iter().map(|f| f[c]).collect();
            let (re, im) = self.data[c * 2 * bins * frames..(c + 1) * 2 * bins * frames].split_at_mut(bins * frames);
            stft.forward(&x, |t, s| {
                for (b, v) in s.iter().take(bins).enumerate() {
                    re[b * frames + t] = v.re * gain;
                    im[b * frames + t] = v.im * gain;
                }
            });
        }
    }

    fn run(&self, session: &mut Session, sources: usize, each: &mut dyn FnMut(&[f32])) -> Result<()> {
        let shape = [1i64, 4, self.bins as i64, self.frames as i64];
        let value = TensorRef::from_array_view((shape, self.data.as_slice())).map_err(rt)?;
        let res = session.run(ort::inputs![value]).map_err(rt)?;
        let (_, data) = res[0].try_extract_tensor::<f32>().map_err(rt)?;
        if data.len() != sources * self.data.len() {
            return Err(StemError::Model("taille de sortie inattendue".into()));
        }
        each(data);
        Ok(())
    }

    /// Ajoute à `out` la source décrite par quatre plans consécutifs.
    fn add(&self, stft: &Stft, planes: &[f32], gain: f32, out: &mut [Frame]) {
        let (bins, frames) = (self.bins, self.frames);
        let mut y = vec![0.0f32; out.len()];
        for c in 0..2 {
            let (re, im) = planes[c * 2 * bins * frames..(c + 1) * 2 * bins * frames].split_at(bins * frames);
            stft.inverse(&mut y, |t, s| {
                s.fill(Complex32::default());
                for (b, v) in s.iter_mut().take(bins).enumerate() {
                    *v = Complex32::new(re[b * frames + t] * gain, im[b * frames + t] * gain);
                }
            });
            out.iter_mut().zip(&y).for_each(|(o, y)| o[c] += y);
        }
    }
}

/// Paramètres spectraux d'un réseau MDX-Net.
#[derive(Clone, Copy, Debug)]
pub struct MdxSpec {
    pub stem: usize,
    pub n_fft: usize,
}

impl MdxSpec {
    pub const VOCALS: Self = Self { stem: VOCALS, n_fft: 6_144 };
    pub const DRUMS: Self = Self { stem: DRUMS, n_fft: 4_096 };
    pub const BASS: Self = Self { stem: BASS, n_fft: 16_384 };
    pub const OTHER: Self = Self { stem: MELODY, n_fft: 8_192 };
}

const DIM_F: usize = 2_048;
const DIM_T: usize = 512;
const HOP: usize = 1_024;

struct Net {
    spec: MdxSpec,
    stft: Stft,
    session: Session,
}

pub struct MdxNet {
    nets: Vec<Net>,
    backend: Backend,
    planes: Planes,
    refine: bool,
}

impl MdxNet {
    pub fn open(rt: &Runtime, files: &[(MdxSpec, PathBuf)], provider: Provider, threads: usize) -> Result<Self> {
        let mut nets = vec![];
        let mut backend = Backend { label: "CPU", refused: None };
        for (spec, path) in files {
            let (session, used) = rt.session(path, provider, threads)?;
            let s = dims(session.inputs().first());
            let ok = s.len() == 4
                && [(1, 4), (2, DIM_F as i64), (3, DIM_T as i64)].iter().all(|(i, v)| s[*i] == *v || s[*i] < 0);
            if !ok || session.outputs().len() != 1 {
                return Err(StemError::Model(format!("{} n'est pas un réseau MDX-Net attendu", path.display())));
            }
            backend = used;
            nets.push(Net { spec: *spec, stft: Stft::new(spec.n_fft, HOP), session });
        }
        Ok(Self { nets, backend, planes: Planes::new(DIM_F, DIM_T), refine: false })
    }
}

impl Model for MdxNet {
    fn rate(&self) -> u32 {
        44_100
    }
    fn segment(&self) -> usize {
        HOP * (DIM_T - 1)
    }
    fn margin(&self) -> usize {
        self.nets.iter().map(|n| n.spec.n_fft / 2).max().unwrap_or(0)
    }
    fn backend(&self) -> Backend {
        self.backend
    }
    fn parts(&self) -> u8 {
        if self.nets.len() == 1 { VOICE } else { FOUR }
    }
    fn rest(&self) -> usize {
        if self.nets.len() == 1 { OTHER } else { MELODY }
    }
    fn refine(&mut self, on: bool) {
        self.refine = on;
    }

    fn run(&mut self, input: &[Frame], out: &mut StemBlock, cancel: &AtomicBool) -> Result<()> {
        for net in &mut self.nets {
            // Deuxième passe en phase inversée : le bruit propre au réseau s'annule, la musique reste.
            let passes: &[f32] = if self.refine { &[1.0, -1.0] } else { &[1.0] };
            for sign in passes {
                if cancel.load(Ordering::Relaxed) {
                    return Err(StemError::Cancelled);
                }
                self.planes.fill(&net.stft, input, *sign);
                let (planes, stft) = (&self.planes, &net.stft);
                let dst = &mut out[net.spec.stem];
                let gain = sign / passes.len() as f32;
                planes.run(&mut net.session, 1, &mut |d| planes.add(stft, d, gain, dst))?;
            }
        }
        Ok(())
    }
}

/// Réseau spectral dont l'entrée est `[1, 4, cases, trames]` et la sortie `[1, 4 × sources, cases, trames]`.
pub struct SpecNet {
    session: Session,
    stft: Stft,
    gain: f32,
    /// Stem de destination de chaque source du réseau.
    map: &'static [usize],
    planes: Planes,
    backend: Backend,
}

impl SpecNet {
    pub fn open(rt: &Runtime, model: &Path, provider: Provider, threads: usize) -> Result<Self> {
        let (session, backend) = rt.session(model, provider, threads)?;
        let (i, o) = (dims(session.inputs().first()), dims(session.outputs().first()));
        let bad = || StemError::Model(format!("{} n'est pas un réseau spectral attendu", model.display()));
        if i.len() != 4 || o.len() != 4 || i[1] != 4 || i[2] != o[2] || i[3] != o[3] || i[3] < 16 {
            return Err(bad());
        }
        let (bins, frames) = (i[2] as usize, i[3] as usize);
        let (stft, gain, map): (_, _, &'static [usize]) = match (bins, o[1]) {
            // SCNet : trames de 4096 sans fenêtre, normalisées ; batterie, basse, autres, voix.
            (2_049, 16) => (Stft::flat(4_096, 1_024), 1.0 / 64.0, &[DRUMS, BASS, MELODY, VOCALS]),
            // Mel-Band RoFormer : trames de 2048 à fenêtre de Hann, pas de 10 ms ; voix.
            (1_025, 4) => (Stft::new(2_048, 441), 1.0, &[VOCALS]),
            _ => return Err(bad()),
        };
        Ok(Self { session, stft, gain, map, planes: Planes::new(bins, frames), backend })
    }
}

impl Model for SpecNet {
    fn rate(&self) -> u32 {
        44_100
    }
    fn segment(&self) -> usize {
        self.stft.hop * (self.planes.frames - 1)
    }
    fn margin(&self) -> usize {
        self.stft.n / 2
    }
    fn backend(&self) -> Backend {
        self.backend
    }
    fn parts(&self) -> u8 {
        if self.map.len() == 1 { VOICE } else { FOUR }
    }
    fn rest(&self) -> usize {
        if self.map.len() == 1 { OTHER } else { MELODY }
    }
    fn standardized(&self) -> bool {
        self.map.len() == 4
    }

    fn run(&mut self, input: &[Frame], out: &mut StemBlock, _cancel: &AtomicBool) -> Result<()> {
        self.planes.fill(&self.stft, input, self.gain);
        let (planes, stft, map, gain) = (&self.planes, &self.stft, self.map, 1.0 / self.gain);
        let size = planes.data.len();
        planes.run(&mut self.session, map.len(), &mut |d| {
            for (d, stem) in d.chunks(size).zip(map) {
                planes.add(stft, d, gain, &mut out[*stem]);
            }
        })
    }
}
