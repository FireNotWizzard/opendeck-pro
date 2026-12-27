//! Journaux JSON avec rotation quotidienne. Ni chemins, ni titres, ni secrets n'y figurent.

use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

/// À garder en vie : vide les journaux en attente à la fermeture.
pub struct LogGuard(#[allow(dead_code)] Option<WorkerGuard>);

pub fn init(dir: &Path, stderr: bool) -> LogGuard {
    let filter = || EnvFilter::try_from_env("OPENDECK_LOG").unwrap_or_else(|_| EnvFilter::new("warn,opendeck=info"));
    if stderr {
        let _ = tracing_subscriber::fmt().with_env_filter(filter()).with_writer(std::io::stderr).try_init();
        return LogGuard(None);
    }
    // La rotation lit ce dossier avant de le créer, et s'en plaint au premier lancement.
    let _ = std::fs::create_dir_all(dir);
    let file = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("opendeck")
        .filename_suffix("log")
        .max_log_files(7)
        .build(dir);
    match file {
        Ok(f) => {
            let (w, g) = tracing_appender::non_blocking(f);
            let _ = tracing_subscriber::fmt().json().with_env_filter(filter()).with_writer(w).try_init();
            LogGuard(Some(g))
        }
        Err(e) => {
            eprintln!("journaux désactivés : {e}");
            LogGuard(None)
        }
    }
}
