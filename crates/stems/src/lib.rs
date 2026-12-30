//! Séparation de sources d'OpenDeck Pro.
//!
//! Un même ordonnanceur ([`separate`]) alimente tous les modèles : MDX-Net, SCNet et Mel-Band RoFormer via
//! ONNX Runtime, et des filtres sans IA, à choisir explicitement. Les segments sont traités en commençant par
//! la tête de lecture ; ce que le modèle n'attribue à personne rejoint l'instrumental ou la mélodie, si bien que
//! la somme des stems redonne toujours exactement le morceau.

mod bench;
pub mod cache;
pub mod catalog;
pub mod download;
mod lite;
mod neural;
pub mod resample;
mod runtime;
mod schedule;
mod stft;

pub use bench::{Trial, trials};
pub use catalog::{CATALOG, ModelInfo, ModelKind, Precision};
pub use lite::Lite;
pub use neural::{MdxNet, MdxSpec, SpecNet};
pub use runtime::{Provider, Runtime, RuntimePackage, best_package, installed_library, runtime_packages};
pub use schedule::{Backend, Model, Quality, Report, StemBlock, separate};

#[derive(Debug, thiserror::Error)]
pub enum StemError {
    #[error("opération annulée")]
    Cancelled,
    #[error("fichier : {0}")]
    Io(#[from] std::io::Error),
    #[error("téléchargement : {0}")]
    Download(String),
    #[error("empreinte SHA-256 incorrecte, fichier supprimé")]
    BadHash,
    #[error("ONNX Runtime : {0}")]
    Runtime(String),
    #[error("modèle incompatible : {0}")]
    Model(String),
    #[error("le modèle a rendu des valeurs invalides sur cet accélérateur")]
    Invalid,
}

pub type Result<T> = std::result::Result<T, StemError>;

/// Ouvre un modèle du catalogue. `dir` contient les fichiers téléchargés.
pub fn open_model(
    info: &ModelInfo,
    dir: &std::path::Path,
    runtime: Option<&Runtime>,
    provider: Provider,
    threads: usize,
) -> Result<Box<dyn Model>> {
    let rt = || runtime.ok_or_else(|| StemError::Runtime("moteur d'inférence non installé".into()));
    Ok(match info.kind {
        ModelKind::Dsp => Box::new(Lite::new()),
        ModelKind::MdxVocals => {
            Box::new(MdxNet::open(rt()?, &[(MdxSpec::VOCALS, dir.join(info.files[0].name))], provider, threads)?)
        }
        ModelKind::Mdx4 => {
            let specs = [MdxSpec::VOCALS, MdxSpec::DRUMS, MdxSpec::BASS, MdxSpec::OTHER];
            let files: Vec<_> = specs.into_iter().zip(info.files).map(|(s, f)| (s, dir.join(f.name))).collect();
            Box::new(MdxNet::open(rt()?, &files, provider, threads)?)
        }
        ModelKind::Spectral => Box::new(SpecNet::open(rt()?, &dir.join(info.files[0].name), provider, threads)?),
    })
}
