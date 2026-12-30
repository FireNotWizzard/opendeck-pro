//! Bibliothèque ONNX Runtime : installation depuis les versions officielles et ouverture des sessions.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use ort::environment::Environment;
use ort::ep;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::catalog::RemoteFile;
use crate::schedule::Backend;
use crate::{Result, StemError, download};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    /// Carte graphique si elle est utilisable, sinon processeur.
    #[default]
    Auto,
    Cpu,
    Cuda,
    #[serde(rename = "directml", alias = "directMl")]
    DirectMl,
    #[serde(rename = "coreml", alias = "coreMl")]
    CoreMl,
}

impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Provider::Cuda => "CUDA",
            Provider::DirectMl => "DirectML",
            Provider::CoreMl => "CoreML",
            Provider::Auto | Provider::Cpu => "CPU",
        }
    }

    /// Accélérateurs à essayer sur ce système, du plus rapide au plus répandu.
    pub fn accelerators() -> &'static [Provider] {
        if cfg!(target_os = "macos") {
            &[Provider::CoreMl]
        } else if cfg!(windows) {
            &[Provider::Cuda, Provider::DirectMl]
        } else {
            &[Provider::Cuda]
        }
    }
}

/// Variante installable d'ONNX Runtime pour la plateforme courante.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimePackage {
    pub id: &'static str,
    pub name: &'static str,
    /// Archives à télécharger, puis fichiers à en extraire.
    #[serde(skip)]
    pub archives: &'static [(RemoteFile, &'static [&'static str])],
}

impl RuntimePackage {
    pub fn size(&self) -> u64 {
        self.archives.iter().map(|a| a.0.size).sum()
    }
}

macro_rules! gh {
    ($file:literal, $sha:literal, $size:literal) => {
        RemoteFile {
            name: $file,
            url: concat!("https://github.com/microsoft/onnxruntime/releases/download/v1.22.0/", $file),
            sha256: $sha,
            size: $size,
        }
    };
}

/// Paquets disponibles, le premier étant le choix par défaut.
pub fn runtime_packages() -> &'static [RuntimePackage] {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        &[
            RuntimePackage {
                id: "cpu",
                name: "Processeur",
                archives: &[(
                    gh!(
                        "onnxruntime-linux-x64-1.22.0.tgz",
                        "8344d55f93d5bc5021ce342db50f62079daf39aaafb5d311a451846228be49b3",
                        7_798_730
                    ),
                    &["lib/libonnxruntime.so.1.22.0"],
                )],
            },
            RuntimePackage {
                id: "cuda",
                name: "NVIDIA CUDA 12",
                archives: &[(
                    gh!(
                        "onnxruntime-linux-x64-gpu-1.22.0.tgz",
                        "2a19dbfa403672ec27378c3d40a68f793ac7a6327712cd0e8240a86be2b10c55",
                        227_317_516
                    ),
                    &[
                        "lib/libonnxruntime.so.1.22.0",
                        "lib/libonnxruntime_providers_shared.so",
                        "lib/libonnxruntime_providers_cuda.so",
                    ],
                )],
            },
        ]
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        &[RuntimePackage {
            id: "cpu",
            name: "Processeur",
            archives: &[(
                gh!(
                    "onnxruntime-linux-aarch64-1.22.0.tgz",
                    "bb76395092d150b52c7092dc6b8f2fe4d80f0f3bf0416d2f269193e347e24702",
                    6_849_865
                ),
                &["lib/libonnxruntime.so.1.22.0"],
            )],
        }]
    } else if cfg!(target_os = "macos") {
        &[RuntimePackage {
            id: "cpu",
            name: "Processeur et CoreML",
            archives: &[(
                gh!(
                    "onnxruntime-osx-universal2-1.22.0.tgz",
                    "cfa6f6584d87555ed9f6e7e8a000d3947554d589efe3723b8bfa358cd263d03c",
                    54_820_264
                ),
                &["lib/libonnxruntime.1.22.0.dylib"],
            )],
        }]
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        &[
            RuntimePackage {
                id: "cpu",
                name: "Processeur",
                archives: &[(
                    gh!(
                        "onnxruntime-win-x64-1.22.0.zip",
                        "174c616efc0271194488642a72f1a514e01487da4dfe84c49296d66e40ebe0da",
                        72_368_545
                    ),
                    &["lib/onnxruntime.dll"],
                )],
            },
            RuntimePackage {
                id: "directml",
                name: "Toutes cartes graphiques (DirectML)",
                archives: &[
                    (
                        RemoteFile {
                            name: "microsoft.ml.onnxruntime.directml.1.22.0.nupkg",
                            url: "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime.directml/1.22.0/microsoft.ml.onnxruntime.directml.1.22.0.nupkg",
                            sha256: "29f9872d786236b79aa83f94482f3a17c14297e4833768d6d0ed4883ee732e60",
                            size: 17_898_472,
                        },
                        &["win-x64/native/onnxruntime.dll", "win-x64/native/onnxruntime_providers_shared.dll"],
                    ),
                    (
                        RemoteFile {
                            name: "microsoft.ai.directml.1.15.4.nupkg",
                            url: "https://api.nuget.org/v3-flatcontainer/microsoft.ai.directml/1.15.4/microsoft.ai.directml.1.15.4.nupkg",
                            sha256: "4e7cb7ddce8cf837a7a75dc029209b520ca0101470fcdf275c1f49736a3615b9",
                            size: 202_292_617,
                        },
                        &["bin/x64-win/DirectML.dll"],
                    ),
                ],
            },
            RuntimePackage {
                id: "cuda",
                name: "NVIDIA CUDA 12",
                archives: &[(
                    gh!(
                        "onnxruntime-win-x64-gpu-1.22.0.zip",
                        "5b5241716b2628c1ab5e79ee620be767531021149ee68f30fc46c16263fb94dd",
                        312_740_706
                    ),
                    &[
                        "lib/onnxruntime.dll",
                        "lib/onnxruntime_providers_shared.dll",
                        "lib/onnxruntime_providers_cuda.dll",
                    ],
                )],
            },
        ]
    } else {
        &[]
    }
}

/// Vrai si toutes ces bibliothèques se trouvent là où le système les chercherait.
fn libraries_present(names: &[&str]) -> bool {
    let var = if cfg!(windows) { "PATH" } else { "LD_LIBRARY_PATH" };
    let mut dirs: Vec<PathBuf> = std::env::var_os(var).map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
    if !cfg!(windows) {
        let usual = ["/usr/lib/x86_64-linux-gnu", "/usr/lib64", "/usr/lib", "/usr/local/lib", "/usr/local/cuda/lib64"];
        dirs.extend(usual.map(PathBuf::from));
        dirs.push("/opt/cuda/lib64".into());
    }
    names.iter().all(|n| dirs.iter().any(|d| d.join(n).exists()))
}

/// Variante conseillée ici : CUDA si une carte NVIDIA et toutes ses bibliothèques sont là, DirectML pour les
/// autres cartes sous Windows, sinon le paquet de base.
pub fn best_package() -> Option<&'static RuntimePackage> {
    let find = |id: &str| runtime_packages().iter().find(|p| p.id == id);
    let cuda: &[&str] = if cfg!(windows) {
        &["nvcuda.dll", "cublasLt64_12.dll", "cudnn64_9.dll"]
    } else {
        &["libcuda.so.1", "libcublasLt.so.12", "libcudnn.so.9"]
    };
    find("cuda").filter(|_| libraries_present(cuda)).or_else(|| find("directml")).or_else(|| runtime_packages().first())
}

impl RuntimePackage {
    /// Télécharge, vérifie et extrait les seules bibliothèques nécessaires dans `dir/<id>`.
    pub fn install(
        &self,
        dir: &Path,
        mirror: Option<&str>,
        cancel: &AtomicBool,
        progress: &dyn Fn(u64, u64),
    ) -> Result<PathBuf> {
        let out = dir.join(self.id);
        std::fs::create_dir_all(&out)?;
        let total = self.size();
        let mut base = 0;
        for (file, wanted) in self.archives {
            let a = download::fetch(file, dir, mirror, cancel, &|n, _| progress(base + n, total))?;
            extract(&a, wanted, &out)?;
            std::fs::remove_file(&a)?;
            base += file.size;
        }
        installed_library(&out).ok_or_else(|| StemError::Runtime("bibliothèque absente de l'archive".into()))
    }
}

/// Extrait uniquement les fichiers attendus, sous leur nom simple : aucun chemin de l'archive n'est suivi.
fn extract(archive: &Path, wanted: &[&str], out: &Path) -> Result<()> {
    let target = |name: &str| {
        let hit = wanted.iter().find(|w| name == **w || name.ends_with(&format!("/{w}")))?;
        Some(out.join(hit.rsplit('/').next()?))
    };
    let mut left = wanted.len();
    let mut save = |r: &mut dyn std::io::Read, to: &Path| -> Result<()> {
        let tmp = to.with_extension("tmp");
        let mut f = File::create(&tmp)?;
        std::io::copy(r, &mut f)?;
        f.flush()?;
        drop(f);
        std::fs::rename(&tmp, to)?;
        left -= 1;
        Ok(())
    };
    let bad = |e: zip::result::ZipError| StemError::Download(format!("archive illisible : {e}"));
    if archive.extension().is_some_and(|e| e == "tgz") {
        let mut t = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive)?));
        for e in t.entries()? {
            let mut e = e?;
            let name = e.path()?.to_string_lossy().replace('\\', "/");
            if let Some(to) = target(&name).filter(|_| e.header().entry_type().is_file()) {
                save(&mut e, &to)?;
            }
        }
    } else {
        let mut z = zip::ZipArchive::new(File::open(archive)?).map_err(bad)?;
        for i in 0..z.len() {
            let mut e = z.by_index(i).map_err(bad)?;
            if let Some(to) = target(&e.name().map_err(bad)?.replace('\\', "/")).filter(|_| e.is_file()) {
                save(&mut e, &to)?;
            }
        }
    }
    if left == 0 { Ok(()) } else { Err(StemError::Download("archive incomplète".into())) }
}

/// Bibliothèque principale présente dans un dossier.
pub fn installed_library(dir: &Path) -> Option<PathBuf> {
    [
        "libonnxruntime.so.1.22.0",
        "libonnxruntime.so",
        "libonnxruntime.1.22.0.dylib",
        "libonnxruntime.dylib",
        "onnxruntime.dll",
    ]
    .iter()
    .map(|n| dir.join(n))
    .find(|p| p.is_file())
}

/// ONNX Runtime chargé en mémoire. La bibliothèque ne peut être chargée qu'une fois par processus.
#[derive(Clone)]
pub struct Runtime {
    env: Arc<Environment>,
    pub library: PathBuf,
}

static LOADED: Mutex<Option<Runtime>> = Mutex::new(None);

impl Runtime {
    pub fn load(library: &Path) -> Result<Self> {
        let mut g = LOADED.lock();
        if let Some(r) = &*g {
            if r.library != library {
                tracing::info!("un autre ONNX Runtime est déjà chargé, le changement prendra effet au redémarrage");
            }
            return Ok(r.clone());
        }
        let e = |e: &dyn std::fmt::Display| StemError::Runtime(e.to_string());
        let env = ort::init_from(library)
            .map_err(|x| e(&x))?
            .with_name("opendeck")
            .with_telemetry(false)
            .build()
            .map_err(|x| e(&x))?;
        let r = Self { env: Arc::new(env), library: library.to_path_buf() };
        *g = Some(r.clone());
        Ok(r)
    }

    /// Ouvre une session ; dit aussi ce qui calcule réellement, et l'accélérateur demandé s'il a été refusé.
    pub(crate) fn session(&self, model: &Path, provider: Provider, threads: usize) -> Result<(Session, Backend)> {
        let open = |p: Provider| -> Result<Session> {
            let e = |e: &dyn std::fmt::Display| StemError::Runtime(e.to_string());
            let dispatch = match p {
                Provider::Cuda => Some(ep::CUDA::default().build().error_on_failure()),
                Provider::DirectMl => Some(ep::DirectML::default().build().error_on_failure()),
                Provider::CoreMl => Some(ep::CoreML::default().build().error_on_failure()),
                Provider::Auto | Provider::Cpu => None,
            };
            let mut b = Session::builder(&self.env)
                .map_err(|x| e(&x))?
                .with_optimization_level(GraphOptimizationLevel::All)
                .map_err(|x| e(&x))?
                .with_intra_threads(threads.max(1))
                .map_err(|x| e(&x))?
                // Sans attente active : le processeur reste disponible pour le thread audio.
                .with_intra_op_spinning(false)
                .map_err(|x| e(&x))?;
            if let Some(d) = dispatch {
                b = b.with_execution_providers([d]).map_err(|x| e(&x))?;
            }
            b.commit_from_file(model).map_err(|x| e(&x))
        };
        let one = [provider];
        let order: &[Provider] = match provider {
            Provider::Cpu => &[],
            Provider::Auto => Provider::accelerators(),
            _ => &one,
        };
        for p in order {
            match open(*p) {
                Ok(s) => return Ok((s, Backend { label: p.label(), refused: None })),
                Err(e) => tracing::info!(provider = ?p, error = %e, "accélérateur indisponible"),
            }
        }
        let refused = (!matches!(provider, Provider::Cpu | Provider::Auto)).then(|| provider.label());
        Ok((open(Provider::Cpu)?, Backend { label: Provider::Cpu.label(), refused }))
    }
}
