//! Séparation de sources d'OpenDeck Pro.
//!
//! Un même ordonnanceur ([`separate`]) alimente trois familles de modèles : MDX-Net et HTDemucs via
//! ONNX Runtime, et un repli purement DSP qui fonctionne sans aucun téléchargement. Les segments sont
//! traités en commençant par la tête de lecture ; ce qui n'est pas attribué à une source va dans
//! `other`, si bien que la somme des cinq stems redonne toujours exactement le morceau.

pub mod cache;
pub mod catalog;
pub mod download;
mod lite;
mod neural;
mod runtime;
mod schedule;
mod stft;

pub use catalog::{CATALOG, ModelInfo, ModelKind};
pub use lite::Lite;
pub use neural::{HtDemucs, MdxNet, MdxSpec};
pub use runtime::{Provider, Runtime, RuntimePackage, installed_library, runtime_packages};
pub use schedule::{Model, StemBlock, separate};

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
        ModelKind::Lite => Box::new(Lite::new()),
        ModelKind::MdxVocals => {
            Box::new(MdxNet::open(rt()?, &[(MdxSpec::VOCALS, dir.join(info.files[0].name))], provider, threads)?)
        }
        ModelKind::Mdx4 => {
            let specs = [MdxSpec::VOCALS, MdxSpec::DRUMS, MdxSpec::BASS, MdxSpec::OTHER];
            let files: Vec<_> = specs.into_iter().zip(info.files).map(|(s, f)| (s, dir.join(f.name))).collect();
            Box::new(MdxNet::open(rt()?, &files, provider, threads)?)
        }
        ModelKind::HtDemucs => Box::new(HtDemucs::open(rt()?, &dir.join(info.files[0].name), provider, threads)?),
    })
}
