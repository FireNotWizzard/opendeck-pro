//! Ce que Windows fournit : la liste des pilotes au registre, leur chargement par COM et la boucle de messages.

use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSIDFromString, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetDesktopWindow, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW,
    QS_ALLINPUT, TranslateMessage,
};
use windows_sys::core::GUID;

use super::driver::Driver;

pub struct Entry {
    /// Clé du registre : c'est l'identifiant stable du pilote.
    pub name: String,
    pub label: String,
    class: GUID,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn value(root: HKEY, path: &str, name: &str) -> Option<String> {
    let (path, name) = (wide(path), wide(name));
    let mut b = [0u16; 1_024];
    let mut len = size_of_val(&b) as u32;
    // `RRF_RT_REG_SZ` couvre aussi les textes à variables d'environnement, que Windows développe lui-même.
    // SAFETY : les textes finissent par zéro et `len` donne la taille du tampon en octets.
    let r = unsafe {
        RegGetValueW(root, path.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(), b.as_mut_ptr().cast(), &mut len)
    };
    let end = b.iter().position(|c| *c == 0)?;
    (r == ERROR_SUCCESS && end > 0).then(|| String::from_utf16_lossy(&b[..end]).trim().to_string())
}

/// Pilotes 64 bits installés. Ceux dont le programme a été désinstallé sans nettoyer le registre sont écartés.
pub fn drivers() -> Vec<Entry> {
    const ROOT: &str = "SOFTWARE\\ASIO";
    let mut key: HKEY = null_mut();
    // SAFETY : `key` n'est lu que si l'ouverture réussit, et fermé une seule fois.
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide(ROOT).as_ptr(), 0, KEY_READ, &mut key) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut v = Vec::new();
    for i in 0..256 {
        let mut b = [0u16; 256];
        let mut len = b.len() as u32;
        // SAFETY : `len` donne la taille du tampon en caractères ; les autres sorties sont facultatives.
        let r = unsafe { RegEnumKeyExW(key, i, b.as_mut_ptr(), &mut len, null(), null_mut(), null_mut(), null_mut()) };
        if r != ERROR_SUCCESS {
            break;
        }
        let name = String::from_utf16_lossy(&b[..len as usize]);
        let path = format!("{ROOT}\\{name}");
        let Some(id) = value(HKEY_LOCAL_MACHINE, &path, "CLSID") else { continue };
        let mut class = GUID::from_u128(0);
        // SAFETY : texte terminé par zéro, sortie de la bonne taille.
        if unsafe { CLSIDFromString(wide(&id).as_ptr(), &mut class) } != 0
            || value(HKEY_CLASSES_ROOT, &format!("CLSID\\{id}\\InprocServer32"), "").is_none()
        {
            continue;
        }
        let label = value(HKEY_LOCAL_MACHINE, &path, "Description").unwrap_or_else(|| name.clone());
        v.push(Entry { name, label, class });
    }
    // SAFETY : clé ouverte plus haut.
    unsafe { RegCloseKey(key) };
    v
}

/// À appeler depuis le thread ASIO, après `Session::start`.
pub fn load(e: &Entry) -> Result<Driver, String> {
    let mut p: *mut c_void = null_mut();
    // Les pilotes ASIO répondent à leur propre identifiant de classe en guise d'interface.
    // SAFETY : COM est initialisé sur ce thread et `p` reçoit une référence que `Driver` libérera.
    let r = unsafe { CoCreateInstance(&e.class, null_mut(), CLSCTX_INPROC_SERVER, &e.class, &mut p) };
    let raw = NonNull::new(p.cast()).filter(|_| r >= 0);
    let raw = raw.ok_or_else(|| format!("chargement impossible, réinstallez-le (0x{:08x})", r as u32))?;
    // SAFETY : `raw` vient de la classe déclarée comme pilote ASIO.
    unsafe { Driver::init(raw, GetDesktopWindow()) }
}

/// COM, initialisé pour la durée du thread.
pub struct Session(bool);

impl Session {
    pub fn start() -> Self {
        // SAFETY : premier appel COM de ce thread, équilibré par `drop`.
        Self(unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) } >= 0)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY : équilibre `CoInitializeEx`.
            unsafe { CoUninitialize() };
        }
    }
}

/// Traite les messages en attente des fenêtres du pilote.
pub fn pump() {
    // SAFETY : `MSG` est une structure simple, remplie par `PeekMessageW` avant d'être lue.
    unsafe {
        let mut m: MSG = std::mem::zeroed();
        while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

/// Réveil du thread ASIO, compatible avec l'attente de messages.
pub struct Signal(HANDLE);

// SAFETY : un évènement Windows s'utilise depuis n'importe quel thread.
unsafe impl Send for Signal {}
unsafe impl Sync for Signal {}

impl Signal {
    pub fn new() -> Option<Self> {
        // SAFETY : évènement anonyme à réarmement automatique.
        let h = unsafe { CreateEventW(null(), 0, 0, null()) };
        (!h.is_null()).then_some(Self(h))
    }

    pub fn set(&self) {
        // SAFETY : la poignée vit autant que `self`.
        unsafe { SetEvent(self.0) };
    }

    /// Attend un réveil, un message ou la fin du délai.
    pub fn wait(&self, limit: Option<Duration>) {
        let ms = limit.map_or(INFINITE, |d| d.as_millis() as u32);
        // SAFETY : une seule poignée valide.
        unsafe { MsgWaitForMultipleObjectsEx(1, &self.0, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY : fermée une seule fois.
        unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_and_loop_do_not_need_a_driver() {
        for e in drivers() {
            assert!(!e.name.is_empty() && !e.label.is_empty());
        }
        let s = Signal::new().unwrap();
        s.set();
        s.wait(None);
        s.wait(Some(Duration::from_millis(5)));
        pump();
    }
}
