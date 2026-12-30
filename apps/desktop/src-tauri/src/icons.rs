//! Icônes de la barre des tâches et de la zone de notification, nettes et lisibles sur fond clair comme sombre.

use std::sync::Arc;

use opendeck_core::App;
use tauri::AppHandle;

/// À appeler une fois la fenêtre principale ouverte.
pub fn install(h: &AppHandle, app: &Arc<App>) {
    #[cfg(any(windows, target_os = "macos"))]
    if let Err(e) = tray::install(h, app) {
        // Confort seulement : l'application reste entière sans elle.
        tracing::warn!(error = %e, "icône près de l'horloge indisponible");
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = app;
    refresh(h);
}

/// L'échelle de l'écran ou le thème du système a pu changer.
pub fn refresh(h: &AppHandle) {
    #[cfg(windows)]
    {
        use tauri::Manager;
        if let Some(w) = h.get_webview_window("main").and_then(|w| w.hwnd().ok()) {
            win::sharpen(w.0);
        }
        tray::follow_theme(h);
    }
    #[cfg(not(windows))]
    let _ = h;
}

#[cfg(any(windows, target_os = "macos"))]
mod tray {
    use std::sync::Arc;

    use opendeck_core::App;
    use tauri::image::Image;
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri::{AppHandle, Manager};

    const ID: &str = "opendeck";

    fn icon() -> tauri::Result<Image<'static>> {
        #[cfg(target_os = "macos")]
        let bytes = include_bytes!("../icons/tray-template.png").as_slice();
        #[cfg(windows)]
        let bytes = if super::win::light_taskbar() {
            include_bytes!("../icons/tray-light.png").as_slice()
        } else {
            include_bytes!("../icons/tray-dark.png").as_slice()
        };
        Image::from_bytes(bytes)
    }

    fn show(h: &AppHandle) {
        if let Some(w) = h.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    }

    pub fn install(h: &AppHandle, app: &Arc<App>) -> tauri::Result<()> {
        let open =
            MenuItem::with_id(h, "open", app.tr("Afficher OpenDeck Pro", "Show OpenDeck Pro"), true, None::<&str>)?;
        let quit = MenuItem::with_id(h, "quit", app.tr("Quitter", "Quit"), true, None::<&str>)?;
        TrayIconBuilder::with_id(ID)
            .icon_templated(icon()?)
            .tooltip("OpenDeck Pro")
            .menu(&Menu::with_items(h, &[&open, &quit])?)
            .show_menu_on_left_click(cfg!(target_os = "macos"))
            .on_menu_event(|h, e| match e.id().as_ref() {
                "open" => show(h),
                // Fermer la fenêtre plutôt que quitter : la question posée pendant un set reste posée.
                "quit" => {
                    show(h);
                    if let Some(w) = h.get_webview_window("main") {
                        let _ = w.close();
                    }
                }
                _ => {}
            })
            .on_tray_icon_event(|t, e| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e
                    && cfg!(windows)
                {
                    show(t.app_handle());
                }
            })
            .build(h)?;
        Ok(())
    }

    #[cfg(windows)]
    pub fn follow_theme(h: &AppHandle) {
        use std::sync::atomic::{AtomicU8, Ordering};
        static LAST: AtomicU8 = AtomicU8::new(2);
        let light = u8::from(super::win::light_taskbar());
        if LAST.swap(light, Ordering::Relaxed) != light
            && let Some(t) = h.tray_by_id(ID)
        {
            let _ = icon().and_then(|i| t.set_icon(Some(i)));
        }
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, LoadImageW, SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON,
    };
    use windows_sys::w;

    /// Numéro sous lequel Tauri range icon.ico dans l'exécutable.
    const RESOURCE: usize = 32_512;

    /// Donne à Windows les images dessinées à la taille exacte de cet écran. Sans cela, il réduit la plus grande
    /// à la volée, et le logo bave dans la barre des tâches.
    pub fn sharpen(window: *mut c_void) {
        // SAFETY : la fenêtre appartient à ce processus. `LR_SHARED` laisse à Windows la durée de vie des images.
        unsafe {
            let dpi = GetDpiForWindow(window);
            for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
                let n = GetSystemMetricsForDpi(metric, dpi);
                let i = LoadImageW(GetModuleHandleW(null()), RESOURCE as *const u16, IMAGE_ICON, n, n, LR_SHARED);
                if !i.is_null() {
                    SendMessageW(window, WM_SETICON, kind as usize, i as isize);
                }
            }
        }
    }

    /// Vrai si la barre des tâches est claire : ce réglage est distinct de celui des applications.
    pub fn light_taskbar() -> bool {
        let (mut value, mut size) = (0u32, 4u32);
        // SAFETY : `size` donne la place exacte de `value`, et les chaînes sont constantes.
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("SystemUsesLightTheme"),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&raw mut value).cast(),
                &raw mut size,
            )
        };
        r == 0 && value == 1
    }
}
