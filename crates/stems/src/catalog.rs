//! Modèles proposés. Aucun poids n'est distribué avec l'application : ils sont téléchargés à la
//! demande depuis leur dépôt d'origine et refusés si leur SHA-256 diffère.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    /// Traitement du signal, sans réseau de neurones.
    Lite,
    /// Voix par réseau de neurones, batterie et basse par DSP sur l'instrumental.
    MdxVocals,
    Mdx4,
    HtDemucs,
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
    pub description: &'static str,
    pub license: &'static str,
    pub kind: ModelKind,
    pub files: &'static [RemoteFile],
}

impl ModelInfo {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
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

const VOCALS: RemoteFile = mdx!("vocals", "daba83c2ee1afee9139766ad64c9b6808d6b6f092fff04bed3338be50baac721");
const DRUMS: RemoteFile = mdx!("drums", "40f586b7091934dd6f5563f0cba8f14bad57ce88440da1098bf388ea716c2901");
const BASS: RemoteFile = mdx!("bass", "0c3e77b9963185b1ea6bb46a4b8924137d9370fc1ccdefec7b1b416ef550dcaa");
const OTHER: RemoteFile = mdx!("other", "7b67a1dcb5f232153528c59960b4c7bf8dc736b8114de360af0e719633f53358");

pub const CATALOG: &[ModelInfo] = &[
    ModelInfo {
        id: "lite",
        name: "Lite (DSP)",
        description: "Immédiat, sans téléchargement. Qualité approximative, surtout sur les morceaux mono.",
        license: "MIT",
        kind: ModelKind::Lite,
        files: &[],
    },
    ModelInfo {
        id: "mdx-vocals",
        name: "MDX-Net voix",
        description: "Voix par IA, batterie et basse par DSP. Le plus léger des modèles IA.",
        license: "MIT (KUIELab)",
        kind: ModelKind::MdxVocals,
        files: &[VOCALS],
    },
    ModelInfo {
        id: "mdx-4",
        name: "MDX-Net 4 stems",
        description: "Voix, batterie, basse et mélodie par IA. Bon compromis sur processeur.",
        license: "MIT (KUIELab)",
        kind: ModelKind::Mdx4,
        files: &[VOCALS, DRUMS, BASS, OTHER],
    },
    ModelInfo {
        id: "htdemucs-fp16",
        name: "HTDemucs (fp16)",
        description: "Très bonne qualité, poids compacts. Carte graphique conseillée pour le direct.",
        license: "MIT (Meta, export StemSplitio)",
        kind: ModelKind::HtDemucs,
        files: &[RemoteFile {
            name: "htdemucs_fp16weights.onnx",
            url: "https://huggingface.co/StemSplitio/htdemucs-onnx/resolve/main/htdemucs_fp16weights.onnx",
            sha256: "d05c269d0178d2a72ad484b10b11dd370193fc923201c3b27a99f848745db70a",
            size: 166_000_000,
        }],
    },
    ModelInfo {
        id: "htdemucs",
        name: "HTDemucs",
        description: "Même modèle en précision complète.",
        license: "MIT (Meta, export StemSplitio)",
        kind: ModelKind::HtDemucs,
        files: &[RemoteFile {
            name: "htdemucs.onnx",
            url: "https://huggingface.co/StemSplitio/htdemucs-onnx/resolve/main/htdemucs.onnx",
            sha256: "68d0bf16428ef66e692cdff8a9ccf28f1ef3f69440d57e58605a4cc55fcc5e74",
            size: 316_000_000,
        }],
    },
    ModelInfo {
        id: "htdemucs-6s",
        name: "HTDemucs 6 sources (fp16)",
        description: "Sépare aussi guitare et piano, regroupés dans le stem mélodie.",
        license: "MIT (Meta, export StemSplitio)",
        kind: ModelKind::HtDemucs,
        files: &[RemoteFile {
            name: "htdemucs_6s_fp16weights.onnx",
            url: "https://huggingface.co/StemSplitio/htdemucs-6s-onnx/resolve/main/htdemucs_6s_fp16weights.onnx",
            sha256: "7ce55792e2231c93fbf92de95f5fd5b3a5e6c89f7db690dfd693e8f1dce56869",
            size: 136_000_000,
        }],
    },
];

pub fn find(id: &str) -> Option<&'static ModelInfo> {
    CATALOG.iter().find(|m| m.id == id)
}
