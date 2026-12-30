//! Modèles proposés. Aucun poids n'est distribué avec l'application : ils sont téléchargés à la
//! demande depuis leur dépôt d'origine et refusés si leur SHA-256 diffère.
//!
//! N'entrent ici que des poids dont l'auteur a publié une licence libre. Ceux de Demucs en sont exclus :
//! leur auteur les réserve à la recherche (facebookresearch/demucs, ticket 327), quoi qu'en disent leurs copies.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    /// Traitement du signal, sans réseau de neurones.
    Dsp,
    /// Un réseau MDX-Net pour la voix, l'instrumental étant ce qui reste.
    MdxVocals,
    Mdx4,
    /// SCNet (quatre sources) ou Mel-Band RoFormer (voix).
    Spectral,
}

/// Précision des poids téléchargés ; les calculs restent en 32 bits flottants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Precision {
    Fp32,
    Fp16,
    Int8,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFile {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// Français, puis anglais.
    pub description: [&'static str; 2],
    pub license: &'static str,
    /// Page où l'auteur donne ces poids et leur licence.
    pub source: &'static str,
    pub kind: ModelKind,
    /// Nombre de stems que le modèle distingue.
    pub stems: u8,
    pub precision: Precision,
    pub files: &'static [RemoteFile],
}

impl ModelInfo {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    pub fn is_ai(&self) -> bool {
        self.kind != ModelKind::Dsp
    }

    /// Stems présents (bit i = stem i) : voix et reste, ou voix, batterie, basse et mélodie.
    pub fn parts(&self) -> u8 {
        if self.stems == 2 { 0b10001 } else { 0b01111 }
    }
}

macro_rules! mdx {
    ($stem:literal, $sha:literal) => {
        RemoteFile {
            name: concat!("kuielab_a_", $stem, ".onnx"),
            url: concat!(
                "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/kuielab_a_",
                $stem,
                ".onnx"
            ),
            sha256: $sha,
            size: 29_703_204,
        }
    };
}

/// Fichier d'un dépôt Hugging Face, à une révision figée : l'adresse désigne toujours le même contenu.
macro_rules! hf {
    ($repo:literal, $rev:literal, $file:literal, $sha:literal, $size:literal) => {
        RemoteFile {
            name: $file,
            url: concat!("https://huggingface.co/", $repo, "/resolve/", $rev, "/", $file),
            sha256: $sha,
            size: $size,
        }
    };
}

const VOCALS: RemoteFile = mdx!("vocals", "daba83c2ee1afee9139766ad64c9b6808d6b6f092fff04bed3338be50baac721");
const DRUMS: RemoteFile = mdx!("drums", "40f586b7091934dd6f5563f0cba8f14bad57ce88440da1098bf388ea716c2901");
const BASS: RemoteFile = mdx!("bass", "0c3e77b9963185b1ea6bb46a4b8924137d9370fc1ccdefec7b1b416ef550dcaa");
const OTHER: RemoteFile = mdx!("other", "7b67a1dcb5f232153528c59960b4c7bf8dc736b8114de360af0e719633f53358");

pub const CATALOG: &[ModelInfo] = &[
    ModelInfo {
        id: "scnet-large",
        name: "SCNet-large",
        description: [
            "Voix, batterie, basse et mélodie. La meilleure qualité en quatre stems.",
            "Vocals, drums, bass and melody. The best four-stem quality.",
        ],
        license: "MIT (starrytong)",
        source: "https://github.com/starrytong/SCNet/issues/35",
        kind: ModelKind::Spectral,
        stems: 4,
        precision: Precision::Int8,
        files: &[hf!(
            "audiojs/scnet-large",
            "95f22d9e68f6cab78aef358f1a0de248d4edf805",
            "scnet-large.int8.onnx",
            "b2dc586a1e0e6c0afe4915e9057ea29111397b7bbf589edc3d85de91de79cd72",
            45_082_486
        )],
    },
    ModelInfo {
        id: "scnet",
        name: "SCNet",
        description: [
            "Voix, batterie, basse et mélodie. Trois fois plus rapide, pour un ordinateur modeste.",
            "Vocals, drums, bass and melody. Three times faster, for a modest computer.",
        ],
        license: "MIT (starrytong)",
        source: "https://github.com/starrytong/SCNet/issues/35",
        kind: ModelKind::Spectral,
        stems: 4,
        precision: Precision::Int8,
        files: &[hf!(
            "audiojs/scnet",
            "e71bcdb42bce1d62b7fae25ba90fcbcf90f73f46",
            "scnet.int8.onnx",
            "98228931494151762a1c4ab1ec7899a894b1f81fd4a509921a9d2f9bacc50845",
            12_900_277
        )],
    },
    ModelInfo {
        id: "mel-roformer",
        name: "Mel-RoFormer",
        description: [
            "Voix et instrumental, la voix la plus propre. Carte graphique vivement conseillée.",
            "Vocals and instrumental, the cleanest vocals. A graphics card is strongly advised.",
        ],
        license: "MIT (Kimberley Jensen)",
        source: "https://huggingface.co/KimberleyJSN/melbandroformer",
        kind: ModelKind::Spectral,
        stems: 2,
        precision: Precision::Fp16,
        files: &[hf!(
            "audiojs/mel-roformer",
            "c1aba02c00a0bee852d6754fe6ede8164f90a4b3",
            "mel-roformer.fp16.onnx",
            "adcbbb826f12453fbb86652b503242d565a9c81cdef1bca2fe0e54752eba91ef",
            464_050_097
        )],
    },
    ModelInfo {
        id: "mdx-vocals",
        name: "MDX-Net",
        description: [
            "Voix et instrumental. Le plus rapide sur processeur.",
            "Vocals and instrumental. The fastest on a CPU.",
        ],
        license: "MIT (KUIELab)",
        source: "https://github.com/kuielab/mdx-net-submission",
        kind: ModelKind::MdxVocals,
        stems: 2,
        precision: Precision::Fp32,
        files: &[VOCALS],
    },
    ModelInfo {
        id: "mdx-4",
        name: "MDX-Net 4 stems",
        description: [
            "Voix, batterie, basse et mélodie, un réseau pour chacune.",
            "Vocals, drums, bass and melody, one network each.",
        ],
        license: "MIT (KUIELab)",
        source: "https://github.com/kuielab/mdx-net-submission",
        kind: ModelKind::Mdx4,
        stems: 4,
        precision: Precision::Fp32,
        files: &[VOCALS, DRUMS, BASS, OTHER],
    },
    ModelInfo {
        id: "dsp",
        name: "Filtres, sans IA",
        description: [
            "Aucun téléchargement, mais une séparation grossière : ce ne sont que des filtres.",
            "No download, but a rough separation: these are only filters.",
        ],
        license: "MIT",
        source: "",
        kind: ModelKind::Dsp,
        stems: 4,
        precision: Precision::Fp32,
        files: &[],
    },
];

pub fn find(id: &str) -> Option<&'static ModelInfo> {
    CATALOG.iter().find(|m| m.id == id)
}

/// Modèle conseillé d'après la puissance de la machine, sans carte graphique connue.
pub fn recommended(cores: usize) -> &'static ModelInfo {
    if cores >= 8 { &CATALOG[0] } else { &CATALOG[1] }
}
