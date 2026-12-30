//! Coque de bureau : une fenêtre, sept commandes. Tout le reste vit dans `opendeck-core`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod icons;
mod update;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use opendeck_core::api::{BlobRequest, Request};
use opendeck_core::boot::BootView;
use opendeck_core::{App, Boot, Options, Paths, logs};
use parking_lot::Mutex;
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody, Response};
use tauri::{AppHandle, Manager, RunEvent, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

type Core<'a> = State<'a, Arc<App>>;

/// Un seul abonnement par fenêtre : recharger la page remplace le précédent au lieu de l'ajouter.
#[derive(Default)]
struct Subscriptions(Mutex<HashMap<String, Arc<AtomicBool>>>);

impl Subscriptions {
    fn renew(&self, window: &str) -> Arc<AtomicBool> {
        let on = Arc::new(AtomicBool::new(true));
        if let Some(old) = self.0.lock().insert(window.into(), on.clone()) {
            old.store(false, Ordering::Relaxed);
        }
        on
    }
    fn end(&self, window: &str) {
        if let Some(old) = self.0.lock().remove(window) {
            old.store(false, Ordering::Relaxed);
        }
    }
}

/// Hors du fil d'interface : une importation ou une lecture de base ne doit jamais figer la fenêtre.
async fn off_thread<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| {
        tracing::error!(error = %e, "commande interrompue");
        "erreur interne".to_owned()
    })?
}

/// La fenêtre des visuels affiche, elle ne commande rien.
fn allowed(window: &str, request: &Request) -> bool {
    window == "main" || matches!(request, Request::State | Request::Catalog)
}

/// Avancement du démarrage. Répond avant tout le reste.
#[tauri::command]
fn boot(state: State<'_, Arc<Boot>>) -> BootView {
    state.view()
}

/// Nouvel essai après un démarrage impossible.
#[tauri::command]
fn relaunch(app: AppHandle) {
    app.restart();
}

#[tauri::command]
async fn call(core: Core<'_>, window: WebviewWindow, request: Request) -> Result<Value, String> {
    if !allowed(window.label(), &request) {
        return Err("commande refusée dans cette fenêtre".into());
    }
    let app = core.inner().clone();
    off_thread(move || app.call(request)).await
}

#[tauri::command]
async fn blob(core: Core<'_>, request: BlobRequest) -> Result<Response, String> {
    let app = core.inner().clone();
    let b = off_thread(move || app.blob(request)).await?;
    Ok(Response::new(b.map(|b| b.bytes).unwrap_or_default()))
}

#[tauri::command]
fn subscribe(
    core: Core<'_>,
    subs: State<'_, Subscriptions>,
    window: WebviewWindow,
    channel: Channel<InvokeResponseBody>,
) {
    let rx = core.bus.subscribe();
    let on = subs.renew(window.label());
    tracing::info!(fenetre = window.label(), "interface prête");
    std::thread::spawn(move || {
        while let Ok(e) = rx.recv() {
            if !on.load(Ordering::Relaxed) || channel.send(InvokeResponseBody::Json(e.to_string())).is_err() {
                break;
            }
        }
    });
}

/// Ouvre les visuels, de préférence sur un écran où l'application n'est pas.
#[tauri::command]
async fn visuals_window(app: AppHandle) -> Result<(), String> {
    let text = |e: tauri::Error| e.to_string();
    if let Some(w) = app.get_webview_window("visuals") {
        return w.set_focus().map_err(text);
    }
    let mut b = WebviewWindowBuilder::new(&app, "visuals", WebviewUrl::App("index.html?view=visuals".into()))
        .title("OpenDeck Pro : visuels")
        .inner_size(1280.0, 720.0)
        .background_color(tauri::window::Color(0, 0, 0, 255));
    if let Some(f) = app.state::<WebFolder>().0.get() {
        b = b.data_directory(f.clone());
    }
    let main = app.get_webview_window("main");
    let here = main.and_then(|w| w.current_monitor().ok().flatten());
    let other = app
        .available_monitors()
        .map_err(text)?
        .into_iter()
        .find(|m| here.as_ref().is_some_and(|h| h.position() != m.position()));
    if let Some(m) = other {
        let p = m.position().to_logical::<f64>(m.scale_factor());
        b = b.position(p.x + 40.0, p.y + 40.0);
    }
    b.build().map(drop).map_err(text)
}

#[tauri::command]
async fn toggle_fullscreen(window: WebviewWindow) -> Result<(), String> {
    window.is_fullscreen().and_then(|f| window.set_fullscreen(!f)).map_err(|e| e.to_string())
}

struct Args {
    data: Option<PathBuf>,
    virtual_audio: bool,
    files: Vec<PathBuf>,
}

fn parse(args: impl Iterator<Item = String>, cwd: &Path) -> Args {
    let mut a = Args { data: None, virtual_audio: false, files: Vec::new() };
    let mut it = args.skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--data-dir" => a.data = it.next().map(|d| cwd.join(d)),
            "--virtual" => a.virtual_audio = true,
            x if x.starts_with('-') => {}
            // `join` garde tel quel un chemin déjà absolu.
            x => a.files.extend(Some(cwd.join(x)).filter(|p| p.exists())),
        }
    }
    a
}

fn import(app: &Arc<App>, paths: Vec<PathBuf>) {
    if !paths.is_empty()
        && let Err(e) = app.call(Request::Import { paths })
    {
        app.toast(opendeck_core::Level::Error, e);
    }
}

/// Un set ne doit pas s'arrêter parce que l'ordinateur s'endort.
fn stay_awake(app: Arc<App>) {
    std::thread::spawn(move || {
        let mut hold = None;
        let mut refused = false;
        loop {
            std::thread::sleep(Duration::from_secs(3));
            if !app.on_air() {
                hold = None;
            } else if hold.is_none() && !refused {
                let k = keepawake::Builder::default()
                    .display(true)
                    .idle(true)
                    .sleep(true)
                    .reason("Lecture en cours")
                    .app_name("OpenDeck Pro")
                    .app_reverse_domain("io.github.firenotwizzard.opendeck-pro")
                    .create();
                match k {
                    Ok(k) => hold = Some(k),
                    Err(e) => {
                        refused = true;
                        tracing::warn!(error = %e, "mise en veille non bloquée");
                    }
                }
            }
        }
    });
}

fn ask_before_closing(w: &tauri::Window, app: &Arc<App>) {
    let h = w.app_handle().clone();
    w.dialog()
        .message(app.tr(
            "La musique joue ou un enregistrement est en cours. Fermer arrête tout.",
            "Music is playing or a recording is running. Closing stops everything.",
        ))
        .title("OpenDeck Pro")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            app.tr("Fermer", "Close").into(),
            app.tr("Continuer", "Keep playing").into(),
        ))
        .parent(w)
        .show(move |yes| {
            if yes {
                h.exit(0);
            }
        });
}

/// Dit pourquoi l'application ne peut pas démarrer, puis la ferme.
fn give_up(h: &AppHandle, why: &str) {
    tracing::error!(error = %why, "démarrage impossible");
    let app = h.clone();
    h.dialog()
        .message(format!("OpenDeck Pro ne peut pas démarrer.\n\n{why}"))
        .title("OpenDeck Pro")
        .kind(MessageDialogKind::Error)
        .show(move |_| app.exit(1));
}

/// Dossier de travail de WebView2, quand ce n'est pas le dossier habituel.
#[derive(Default)]
struct WebFolder(OnceLock<PathBuf>);

/// Sous Windows, un WebView2 figé garde son dossier occupé, et un dossier abîmé empêche tout démarrage. Un dossier
/// de secours prend alors le relais : l'application s'ouvre quand même, et rien n'est perdu, car les réglages sont
/// rangés dans la base.
fn open_main(h: &AppHandle, cache: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let conf = h.config().app.windows.first().ok_or("fenêtre principale absente de la configuration")?;
    let open = |folder: Option<&PathBuf>| {
        let mut b = WebviewWindowBuilder::from_config(h, conf)?;
        if let Some(f) = folder {
            b = b.data_directory(f.clone());
        }
        b.build().map(drop)
    };
    if !cfg!(windows) {
        return Ok(open(None)?);
    }
    let mut last = match insist(Duration::from_secs(4), || open(None)) {
        Ok(()) => return Ok(()),
        Err(e) => e,
    };
    for spare in (1..=3).map(|n| cache.join(format!("webview-{n}"))) {
        tracing::warn!(error = %last, "WebView2 indisponible, dossier de secours");
        match insist(Duration::from_secs(1), || open(Some(&spare))) {
            Ok(()) => {
                let _ = h.state::<WebFolder>().0.set(spare);
                return Ok(());
            }
            Err(e) => last = e,
        }
    }
    Err(last.into())
}

/// Répète `f` jusqu'à ce qu'elle réussisse ou que `limit` soit écoulée.
fn insist<T, E>(limit: Duration, mut f: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    let start = Instant::now();
    loop {
        match f() {
            Err(_) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(300)),
            done => return done,
        }
    }
}

fn main() {
    let cwd = std::env::current_dir().unwrap_or_default();
    let args = parse(std::env::args(), &cwd);
    let paths = args.data.as_deref().map(Paths::within).or_else(Paths::discover);
    let _logs = paths.as_ref().map(|p| logs::init(&p.logs, false));

    let app = tauri::Builder::default()
        // En premier : un second lancement passe ses fichiers à la fenêtre ouverte, puis s'arrête.
        .plugin(tauri_plugin_single_instance::init(|h, argv, cwd| {
            if let Some(w) = h.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
            if let Some(core) = h.try_state::<Arc<App>>() {
                import(core.inner(), parse(argv.into_iter(), Path::new(&cwd)).files);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Found::default())
        .manage(Subscriptions::default())
        .manage(WebFolder::default())
        .manage(Arc::<Boot>::default())
        .invoke_handler(tauri::generate_handler![
            boot,
            relaunch,
            call,
            blob,
            subscribe,
            visuals_window,
            toggle_fullscreen,
            update::update_check,
            update::update_install
        ])
        .setup(move |t| {
            let Some(paths) = paths else {
                give_up(t.handle(), "Dossier personnel introuvable.");
                return Ok(());
            };
            // La fenêtre d'abord : elle montre l'avancement pendant que le cœur démarre dans son fil.
            let _ = std::fs::create_dir_all(&paths.cache);
            if let Err(e) = open_main(t.handle(), &paths.cache) {
                give_up(t.handle(), &e.to_string());
                return Ok(());
            }
            let h = t.handle().clone();
            std::thread::Builder::new().name("odp-start".into()).spawn(move || {
                let boot = h.state::<Arc<Boot>>().inner().clone();
                let o = Options { virtual_audio: args.virtual_audio, ..Default::default() };
                match App::start_watched(paths, o, boot.clone()) {
                    Ok(core) => {
                        h.manage(core.clone());
                        boot.ready();
                        let (h2, c2) = (h.clone(), core.clone());
                        let _ = h.run_on_main_thread(move || icons::install(&h2, &c2));
                        import(&core, args.files);
                        stay_awake(core);
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "démarrage impossible");
                        boot.fail(e);
                    }
                }
            })?;
            Ok(())
        })
        .on_window_event(|w, e| match e {
            WindowEvent::CloseRequested { api, .. } if w.label() == "main" => {
                if let Some(core) = w.try_state::<Arc<App>>()
                    && core.on_air()
                {
                    api.prevent_close();
                    ask_before_closing(w, core.inner());
                }
            }
            WindowEvent::Focused(true) | WindowEvent::ScaleFactorChanged { .. } if w.label() == "main" => {
                icons::refresh(w.app_handle());
            }
            WindowEvent::Destroyed => {
                w.state::<Subscriptions>().end(w.label());
                if w.label() == "main" {
                    w.app_handle().exit(0);
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(a) => a,
        Err(e) => {
            tracing::error!(error = %e, "interface graphique indisponible");
            eprintln!("OpenDeck Pro : {e}");
            std::process::exit(1);
        }
    };
    app.run(|h, e| {
        // Enregistrement finalisé, réglages et bibliothèque sauvegardés avant de rendre la main.
        if let RunEvent::Exit = e
            && let Some(core) = h.try_state::<Arc<App>>()
        {
            core.shutdown();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insists_until_the_limit() {
        let mut n = 0;
        let mut third = || {
            n += 1;
            if n == 3 { Ok(n) } else { Err(n) }
        };
        assert_eq!(insist(Duration::from_secs(5), &mut third), Ok(3));
        assert_eq!(insist(Duration::ZERO, || Err::<(), _>("non")), Err("non"));
    }

    #[test]
    fn arguments() {
        let d = std::env::temp_dir();
        let v = |s: &[&str]| parse(std::iter::once("opendeck-pro").chain(s.iter().copied()).map(str::to_owned), &d);
        let a = v(&["--virtual", "--data-dir", "x", "--inconnu", ".", "/n/existe/pas.mp3"]);
        assert!(a.virtual_audio);
        assert_eq!(a.data, Some(d.join("x")));
        assert_eq!(a.files, vec![d.join(".")]);
        assert!(v(&["--data-dir"]).data.is_none());
    }

    #[test]
    fn the_visuals_window_only_reads() {
        assert!(allowed("visuals", &Request::State) && allowed("visuals", &Request::Catalog));
        assert!(!allowed("visuals", &Request::Eject { deck: 0 }));
        assert!(allowed("main", &Request::Eject { deck: 0 }));
    }

    #[test]
    fn updates_are_signed_and_encrypted() {
        let c: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let u = &c["plugins"]["updater"];
        assert_eq!(u["requireSignedVersion"], true);
        assert!(!u["pubkey"].as_str().unwrap().is_empty());
        assert!(u["endpoints"].as_array().unwrap().iter().all(|e| e.as_str().unwrap().starts_with("https://")));
        assert!(!include_str!("../tauri.conf.json").contains("dangerous"));
    }

    #[test]
    fn a_new_subscription_replaces_the_previous_one() {
        let s = Subscriptions::default();
        let (a, other) = (s.renew("main"), s.renew("visuals"));
        let b = s.renew("main");
        assert!(!a.load(Ordering::Relaxed) && b.load(Ordering::Relaxed) && other.load(Ordering::Relaxed));
        s.end("main");
        assert!(!b.load(Ordering::Relaxed) && other.load(Ordering::Relaxed));
    }
}
