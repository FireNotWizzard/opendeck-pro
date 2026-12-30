fn main() {
    // Sans cette liste, toute commande serait appelable depuis n'importe quelle fenêtre.
    let commands = &[
        "boot",
        "relaunch",
        "call",
        "blob",
        "subscribe",
        "visuals_window",
        "toggle_fullscreen",
        "update_check",
        "update_install",
    ];
    let a = tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(commands));
    tauri_build::try_build(a).expect("configuration Tauri invalide");
}
