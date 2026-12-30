//! Secrets dans le trousseau du système. Sans trousseau, ils ne vivent que le temps de la session.

use std::collections::HashMap;

use parking_lot::Mutex;

const SERVICE: &str = "OpenDeck Pro";

/// Emplacements que l'interface peut remplir : jamais un nom arbitraire.
pub const NAMES: [&str; 7] =
    ["broadcast", "cloud", "cloud-secret-key", "cloud-passphrase", "server", "dav", "soundcloud-secret"];
/// Jetons obtenus par l'application elle-même, hors de portée de l'interface.
const TOKENS: [&str; 2] = ["spotify-token", "soundcloud-token"];

#[derive(Default)]
pub struct Secrets {
    session: Mutex<HashMap<String, String>>,
    /// N'utilise jamais le trousseau (tests, mode portable).
    volatile: bool,
}

impl Secrets {
    pub fn new(volatile: bool) -> Self {
        Self { volatile, ..Default::default() }
    }

    fn entry(&self, name: &str) -> Option<keyring::Entry> {
        if self.volatile { None } else { keyring::Entry::new(SERVICE, name).ok() }
    }

    /// Enregistre un secret (vide = supprime). Renvoie faux s'il n'a pu être gardé que pour la session.
    pub fn set(&self, name: &str, value: &str) -> Result<bool, String> {
        if !NAMES.contains(&name) && !TOKENS.contains(&name) {
            return Err("secret inconnu".into());
        }
        if value.is_empty() {
            self.session.lock().remove(name);
            if let Some(e) = self.entry(name) {
                let _ = e.delete_credential();
            }
            return Ok(true);
        }
        if let Some(e) = self.entry(name) {
            match e.set_password(value) {
                Ok(()) => {
                    self.session.lock().remove(name);
                    return Ok(true);
                }
                Err(_) => tracing::warn!("trousseau du système indisponible, secret gardé en mémoire seulement"),
            }
        }
        self.session.lock().insert(name.into(), value.into());
        Ok(false)
    }

    pub fn get(&self, name: &str) -> Option<String> {
        if let Some(v) = self.session.lock().get(name) {
            return Some(v.clone());
        }
        self.entry(name)?.get_password().ok()
    }

    /// Indique lesquels existent, sans jamais renvoyer leur valeur.
    pub fn present(&self) -> HashMap<&'static str, bool> {
        NAMES.iter().map(|n| (*n, self.get(n).is_some())).collect()
    }
}
