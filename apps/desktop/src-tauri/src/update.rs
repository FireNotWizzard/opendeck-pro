//! Mise à jour depuis l'application. Rien ne part vers GitHub tant que l'interface ne le demande pas, et rien ne
//! s'installe sans une signature faite avec la clé du projet, pour la version annoncée et plus récente que celle-ci.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use opendeck_core::App;
use serde::Serialize;
use tauri::async_runtime::Mutex;
use tauri::ipc::Channel;
use tauri::utils::platform::bundle_type;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

#[derive(Default)]
pub struct Found {
    /// Version trouvée par la dernière recherche, et son paquet une fois téléchargé et vérifié.
    update: Mutex<Option<(Update, Option<Vec<u8>>)>>,
    /// Le cœur a été arrêté pour laisser la place à l'installateur de Windows.
    closed: Arc<AtomicBool>,
}

#[derive(Serialize)]
pub struct Release {
    version: String,
    notes: String,
}

fn explain(app: &App, e: &Error) -> String {
    tracing::warn!(error = %e, "mise à jour");
    match e {
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => app.tr(
            "Le fichier reçu n'est pas signé par OpenDeck Pro. Rien n'a été installé.",
            "The downloaded file is not signed by OpenDeck Pro. Nothing was installed.",
        ),
        Error::Reqwest(_) | Error::Network(_) => app.tr(
            "GitHub ne répond pas. Vérifiez la connexion internet, puis réessayez.",
            "GitHub is not responding. Check your internet connection, then try again.",
        ),
        Error::ReleaseNotFound => {
            app.tr("Aucune version publiée n'est accessible.", "No published version can be reached.")
        }
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => app.tr(
            "La nouvelle version n'existe pas encore pour ce système.",
            "The new version is not available for this system yet.",
        ),
        _ => app.tr(
            "La mise à jour n'a pas pu s'installer. Réessayez, ou téléchargez-la sur la page des versions.",
            "The update could not be installed. Try again, or download it from the releases page.",
        ),
    }
    .into()
}

/// Cherche une version plus récente.
#[tauri::command]
pub async fn update_check(
    h: AppHandle,
    core: State<'_, Arc<App>>,
    found: State<'_, Found>,
) -> Result<Option<Release>, String> {
    if bundle_type().is_none() {
        return Err(core
            .tr(
                "Cette copie a été compilée à la main : elle ne se met pas à jour seule.",
                "This copy was built by hand: it does not update itself.",
            )
            .into());
    }
    let (closing, handle, closed) = (core.inner().clone(), h.clone(), found.closed.clone());
    let checked = h
        .updater_builder()
        // Pas de durée totale : le téléchargement peut être long, il ne doit seulement pas rester muet.
        .configure_client(|c| c.connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(30)))
        // Windows arrête l'application dès que l'installateur démarre : tout est sauvegardé juste avant.
        .on_before_exit(move || {
            closed.store(true, Ordering::Release);
            closing.shutdown();
            handle.cleanup_before_exit();
        })
        .build();
    let update = match checked {
        Ok(u) => u.check().await,
        Err(e) => Err(e),
    }
    .map_err(|e| explain(&core, &e))?;
    let release = update
        .as_ref()
        .map(|u| Release { version: u.version.clone(), notes: u.body.clone().unwrap_or_default().trim().to_owned() });
    tracing::info!(version = release.as_ref().map(|r| r.version.as_str()), "recherche de mise à jour");
    *found.update.lock().await = update.map(|u| (u, None));
    Ok(release)
}

/// Télécharge la version trouvée puis l'installe et relance l'application. Rend `false`, paquet gardé en mémoire, si la
/// musique joue : un set ne s'arrête jamais pour une mise à jour.
#[tauri::command]
pub async fn update_install(
    h: AppHandle,
    core: State<'_, Arc<App>>,
    found: State<'_, Found>,
    progress: Channel<f64>,
) -> Result<bool, String> {
    let core = core.inner().clone();
    let mut slot =
        found.update.try_lock().map_err(|_| core.tr("Mise à jour déjà en cours.", "Update already running."))?;
    let (update, package) =
        slot.as_mut().ok_or_else(|| core.tr("Aucune mise à jour à installer.", "Nothing to install."))?;
    let bytes = match package.take() {
        Some(b) => b,
        None => {
            let (mut got, mut shown) = (0_u64, 0.0);
            let on_chunk = |n: usize, total: Option<u64>| {
                got += n as u64;
                let part = total.filter(|t| *t > 0).map_or(0.0, |t| (got as f64 / t as f64).min(1.0));
                // Un paquet arrive en milliers de morceaux : un message par pour cent suffit.
                if part - shown >= 0.01 {
                    shown = part;
                    let _ = progress.send(part);
                }
            };
            update.download(on_chunk, || {}).await.map_err(|e| explain(&core, &e))?
        }
    };
    if core.on_air() {
        *package = Some(bytes);
        return Ok(false);
    }
    tracing::info!(version = update.version, "installation de la mise à jour");
    let update = update.clone();
    match tauri::async_runtime::spawn_blocking(move || update.install(bytes)).await {
        Ok(Ok(())) => h.restart(),
        // L'installateur n'a pas pu démarrer alors que tout est déjà arrêté : la version actuelle se rouvre.
        _ if found.closed.load(Ordering::Acquire) => h.restart(),
        Ok(Err(e)) => Err(explain(&core, &e)),
        Err(e) => {
            tracing::error!(error = %e, "installation interrompue");
            Err("erreur interne".into())
        }
    }
}
