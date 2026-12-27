//! Modèles ONNX : MDX-Net (un réseau par source, STFT hors du graphe) et HTDemucs (forme d'onde).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use opendeck_engine::Frame;
use opendeck_engine::stemset::{BASS, DRUMS, MELODY, OTHER, VOCALS};
use ort::session::Session;
use ort::value::TensorRef;
use realfft::num_complex::Complex32;

use crate::lite::Lite;
use crate::runtime::{Provider, Runtime};
use crate::schedule::{Model, StemBlock};
use crate::stft::Stft;
use crate::{Result, StemError};

fn rt(e: impl std::fmt::Display) -> StemError {
    StemError::Runtime(e.to_string())
}

fn label(p: Provider) -> &'static str {
    match p {
        Provider::Cuda => "CUDA",
        Provider::DirectMl => "DirectML",
        Provider::CoreMl => "CoreML",
        Provider::Auto | Provider::Cpu => "CPU",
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
    backend: &'static str,
    /// Complète les sources manquantes quand seul le réseau « voix » est utilisé.
    lite: Option<Lite>,
    tensor: Vec<f32>,
}

impl MdxNet {
    pub fn open(rt: &Runtime, files: &[(MdxSpec, PathBuf)], provider: Provider, threads: usize) -> Result<Self> {
        let mut nets = vec![];
        let mut used = Provider::Cpu;
        for (spec, path) in files {
            let (session, p) = rt.session(path, provider, threads)?;
            let shape = session.inputs().first().and_then(|i| i.dtype().tensor_shape().map(|s| s.to_vec()));
            let ok = shape.is_some_and(|s| {
                s.len() == 4
                    && [(1, 4), (2, DIM_F as i64), (3, DIM_T as i64)].iter().all(|(i, v)| s[*i] == *v || s[*i] < 0)
            });
            if !ok || session.outputs().len() != 1 {
                return Err(StemError::Model(format!("{} n'est pas un réseau MDX-Net attendu", path.display())));
            }
            used = p;
            nets.push(Net { spec: *spec, stft: Stft::new(spec.n_fft, HOP), session });
        }
        let lite = (nets.len() == 1).then(Lite::new);
        Ok(Self { nets, backend: label(used), lite, tensor: vec![0.0; 4 * DIM_F * DIM_T] })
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
        self.nets.iter().map(|n| n.spec.n_fft / 2).max().unwrap_or(0).max(self.lite.as_ref().map_or(0, Model::margin))
    }
    fn backend(&self) -> &str {
        self.backend
    }

    fn run(&mut self, input: &[Frame], out: &mut StemBlock, cancel: &AtomicBool) -> Result<()> {
        let chans = [0, 1].map(|c| input.iter().map(|f| f[c]).collect::<Vec<f32>>());
        let mut y = vec![0.0f32; input.len()];
        for net in &mut self.nets {
            if cancel.load(Ordering::Relaxed) {
                return Err(StemError::Cancelled);
            }
            // Plans du tenseur : gauche réel, gauche imaginaire, droite réel, droite imaginaire.
            let tensor = &mut self.tensor;
            let at = |plane: usize, b: usize, t: usize| (plane * DIM_F + b) * DIM_T + t;
            for (c, x) in chans.iter().enumerate() {
                net.stft.forward(x, |t, s| {
                    for (b, v) in s.iter().take(DIM_F).enumerate() {
                        tensor[at(c * 2, b, t)] = v.re;
                        tensor[at(c * 2 + 1, b, t)] = v.im;
                    }
                });
            }
            let shape = [1i64, 4, DIM_F as i64, DIM_T as i64];
            let value = TensorRef::from_array_view((shape, tensor.as_slice())).map_err(rt)?;
            let res = net.session.run(ort::inputs![value]).map_err(rt)?;
            let (_, data) = res[0].try_extract_tensor::<f32>().map_err(rt)?;
            if data.len() != tensor.len() {
                return Err(StemError::Model("taille de sortie inattendue".into()));
            }
            for c in 0..2 {
                net.stft.inverse(&mut y, |t, s| {
                    s.fill(Complex32::default());
                    for (b, v) in s.iter_mut().take(DIM_F).enumerate() {
                        *v = Complex32::new(data[at(c * 2, b, t)], data[at(c * 2 + 1, b, t)]);
                    }
                });
                out[net.spec.stem].iter_mut().zip(&y).for_each(|(o, y)| o[c] = *y);
            }
        }
        if let Some(l) = &self.lite {
            let inst: Vec<Frame> = input.iter().zip(&out[VOCALS]).map(|(x, v)| [x[0] - v[0], x[1] - v[1]]).collect();
            l.split(&inst, out, false, cancel)?;
        }
        Ok(())
    }
}

pub struct HtDemucs {
    session: Session,
    segment: usize,
    /// Stem de destination de chaque sortie du réseau.
    map: Vec<usize>,
    backend: &'static str,
    tensor: Vec<f32>,
}

impl HtDemucs {
    pub fn open(rt: &Runtime, model: &Path, provider: Provider, threads: usize) -> Result<Self> {
        let (session, used) = rt.session(model, provider, threads)?;
        let dims = |o: Option<&ort::value::Outlet>| {
            o.and_then(|o| o.dtype().tensor_shape().map(|s| s.to_vec())).unwrap_or_default()
        };
        let (i, o) = (dims(session.inputs().first()), dims(session.outputs().first()));
        let bad = || StemError::Model(format!("{} n'est pas un export HTDemucs attendu", model.display()));
        if i.len() != 3 || i[1] != 2 || i[2] < 65_536 || o.len() != 4 {
            return Err(bad());
        }
        // Ordre d'origine : batterie, basse, autres, voix (, guitare, piano).
        let map = match o[1] {
            4 => vec![DRUMS, BASS, MELODY, VOCALS],
            6 => vec![DRUMS, BASS, OTHER, VOCALS, MELODY, MELODY],
            _ => return Err(bad()),
        };
        let segment = i[2] as usize;
        Ok(Self { session, segment, map, backend: label(used), tensor: vec![0.0; 2 * segment] })
    }
}

impl Model for HtDemucs {
    fn rate(&self) -> u32 {
        44_100
    }
    fn segment(&self) -> usize {
        self.segment
    }
    fn margin(&self) -> usize {
        self.segment / 12
    }
    fn backend(&self) -> &str {
        self.backend
    }

    fn run(&mut self, input: &[Frame], out: &mut StemBlock, _cancel: &AtomicBool) -> Result<()> {
        let n = self.segment;
        for (i, f) in input.iter().enumerate() {
            self.tensor[i] = f[0];
            self.tensor[n + i] = f[1];
        }
        let value = TensorRef::from_array_view(([1i64, 2, n as i64], self.tensor.as_slice())).map_err(rt)?;
        let res = self.session.run(ort::inputs![value]).map_err(rt)?;
        let (_, data) = res[0].try_extract_tensor::<f32>().map_err(rt)?;
        if data.len() != self.map.len() * 2 * n {
            return Err(StemError::Model("taille de sortie inattendue".into()));
        }
        for (s, dst) in self.map.iter().enumerate() {
            let (l, r) = data[s * 2 * n..(s + 1) * 2 * n].split_at(n);
            for (i, o) in out[*dst].iter_mut().enumerate() {
                o[0] += l[i];
                o[1] += r[i];
            }
        }
        Ok(())
    }
}
