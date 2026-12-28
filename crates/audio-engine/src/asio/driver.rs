//! Interface binaire d'un pilote ASIO : la table de fonctions de l'objet COM et les structures échangées.
//!
//! Ces déclarations ont été écrites pour ce projet. Aucun fichier du kit de Steinberg n'est utilisé ni nécessaire :
//! il est sous GPLv3 ou contrat propriétaire, et OpenDeck Pro est sous MIT.

use std::ffi::c_void;
use std::ptr::NonNull;

pub const OK: i32 = 0;
/// Valeur que certains pilotes renvoient à la place de `OK` après `future`.
const SUCCESS: i32 = 0x3f48_47a0;

/// Messages que le pilote envoie à l'application.
pub mod selector {
    pub const SUPPORTED: i32 = 1;
    pub const ENGINE_VERSION: i32 = 2;
    pub const RESET: i32 = 3;
    pub const RESYNC: i32 = 5;
    pub const LATENCIES: i32 = 6;
    pub const OVERLOAD: i32 = 15;
}

#[repr(C)]
pub struct Object {
    pub vtbl: *const Vtbl,
}

/// Sur les Windows 64 bits il n'y a qu'une convention d'appel : `system` convient aux méthodes C++ du pilote.
#[repr(C)]
pub struct Vtbl {
    pub query_interface: unsafe extern "system" fn(*mut Object, *const c_void, *mut *mut c_void) -> i32,
    pub add_ref: unsafe extern "system" fn(*mut Object) -> u32,
    pub release: unsafe extern "system" fn(*mut Object) -> u32,
    pub init: unsafe extern "system" fn(*mut Object, *mut c_void) -> i32,
    pub driver_name: unsafe extern "system" fn(*mut Object, *mut u8),
    pub driver_version: unsafe extern "system" fn(*mut Object) -> i32,
    pub error_message: unsafe extern "system" fn(*mut Object, *mut u8),
    pub start: unsafe extern "system" fn(*mut Object) -> i32,
    pub stop: unsafe extern "system" fn(*mut Object) -> i32,
    pub channels: unsafe extern "system" fn(*mut Object, *mut i32, *mut i32) -> i32,
    pub latencies: unsafe extern "system" fn(*mut Object, *mut i32, *mut i32) -> i32,
    pub buffer_size: unsafe extern "system" fn(*mut Object, *mut i32, *mut i32, *mut i32, *mut i32) -> i32,
    pub can_sample_rate: unsafe extern "system" fn(*mut Object, f64) -> i32,
    pub sample_rate: unsafe extern "system" fn(*mut Object, *mut f64) -> i32,
    pub set_sample_rate: unsafe extern "system" fn(*mut Object, f64) -> i32,
    pub clock_sources: unsafe extern "system" fn(*mut Object, *mut c_void, *mut i32) -> i32,
    pub set_clock_source: unsafe extern "system" fn(*mut Object, i32) -> i32,
    pub sample_position: unsafe extern "system" fn(*mut Object, *mut c_void, *mut c_void) -> i32,
    pub channel_info: unsafe extern "system" fn(*mut Object, *mut ChannelInfo) -> i32,
    pub create_buffers: unsafe extern "system" fn(*mut Object, *mut BufferInfo, i32, i32, *const Callbacks) -> i32,
    pub dispose_buffers: unsafe extern "system" fn(*mut Object) -> i32,
    pub control_panel: unsafe extern "system" fn(*mut Object) -> i32,
    pub future: unsafe extern "system" fn(*mut Object, i32, *mut c_void) -> i32,
    pub output_ready: unsafe extern "system" fn(*mut Object) -> i32,
}

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct BufferInfo {
    pub is_input: i32,
    pub channel: i32,
    pub buffers: [*mut u8; 2],
}

#[repr(C)]
pub struct ChannelInfo {
    pub channel: i32,
    pub is_input: i32,
    pub is_active: i32,
    pub group: i32,
    pub sample_type: i32,
    pub name: [u8; 32],
}

#[repr(C)]
pub struct Callbacks {
    pub buffer_switch: extern "system" fn(i32, i32),
    pub rate_changed: extern "system" fn(f64),
    pub message: extern "system" fn(i32, i32, *mut c_void, *mut f64) -> i32,
    pub buffer_switch_time: extern "system" fn(*mut c_void, i32, i32) -> *mut c_void,
}

/// Tailles de tampon acceptées, en trames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buffers {
    pub min: u32,
    pub max: u32,
    pub preferred: u32,
    /// Pas entre deux tailles ; -1 = puissances de deux, 0 = une seule taille.
    pub step: i32,
}

impl Buffers {
    /// Taille acceptée la plus proche de celle demandée.
    pub fn nearest(&self, want: u32) -> u32 {
        let want = want.clamp(self.min, self.max);
        let sizes: Box<dyn Iterator<Item = u32>> = match self.step {
            0 => return self.preferred,
            s if s < 0 => Box::new(std::iter::successors(Some(self.min), |n| n.checked_mul(2))),
            s => Box::new((self.min..=self.max).step_by(s as usize)),
        };
        let sizes = sizes.take_while(|n| *n <= self.max).chain([self.preferred]);
        sizes.min_by_key(|n| n.abs_diff(want)).unwrap_or(self.preferred)
    }
}

/// Pilote chargé et initialisé. Il appartient au thread ASIO : c'est un objet COM à thread unique.
pub struct Driver(NonNull<Object>);

macro_rules! call {
    ($d:expr, $f:ident $(, $a:expr)*) => {{
        let o = $d.0.as_ptr();
        // SAFETY : l'objet reste vivant tant que `Driver` existe, et ses méthodes sont appelées depuis son thread.
        unsafe { ((*(*o).vtbl).$f)(o $(, $a)*) }
    }};
}

fn text(b: &[u8]) -> String {
    // Les pilotes répondent dans la page de code de Windows : octet = caractère couvre l'Europe de l'Ouest.
    let b = &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())];
    std::str::from_utf8(b).map_or_else(|_| b.iter().map(|c| *c as char).collect(), str::to_string).trim().to_string()
}

impl Driver {
    /// Initialise l'objet fourni par Windows. `window` : fenêtre parente des dialogues du pilote.
    ///
    /// # Safety
    /// `raw` doit être un objet ASIO valide dont l'appelant cède la référence.
    pub unsafe fn init(raw: NonNull<Object>, window: *mut c_void) -> Result<Self, String> {
        let d = Self(raw);
        match call!(d, init, window) {
            0 => Err(match d.error() {
                m if m.is_empty() => "la carte n'est pas branchée ou un autre logiciel l'utilise".into(),
                m => m,
            }),
            _ => Ok(d),
        }
    }

    pub fn raw(&self) -> NonNull<Object> {
        self.0
    }

    fn error(&self) -> String {
        let mut b = [0u8; 512];
        call!(self, error_message, b.as_mut_ptr());
        text(&b)
    }

    fn check(&self, code: i32) -> Result<(), String> {
        if code == OK || code == SUCCESS {
            return Ok(());
        }
        let what = match code {
            -1000 => "carte absente",
            -999 => "panne matérielle",
            -998 => "réglage refusé",
            -997 => "mode refusé",
            -996 => "horloge arrêtée",
            -995 => "pas d'horloge pour cette fréquence",
            -994 => "mémoire insuffisante",
            _ => "erreur du pilote",
        };
        Err(match self.error() {
            m if m.is_empty() => format!("{what} ({code})"),
            m => format!("{what} : {m}"),
        })
    }

    /// (entrées, sorties)
    pub fn channels(&self) -> Result<(u16, u16), String> {
        let (mut i, mut o) = (0, 0);
        self.check(call!(self, channels, &mut i, &mut o))?;
        Ok((i.clamp(0, 512) as u16, o.clamp(0, 512) as u16))
    }

    pub fn buffers(&self) -> Result<Buffers, String> {
        let (mut min, mut max, mut preferred, mut step) = (0, 0, 0, 0);
        self.check(call!(self, buffer_size, &mut min, &mut max, &mut preferred, &mut step))?;
        if preferred <= 0 || preferred > 1 << 20 {
            return Err(format!("taille de tampon inattendue ({preferred})"));
        }
        let (min, max) = if min > 0 && max >= min { (min, max) } else { (preferred, preferred) };
        Ok(Buffers { min: min as u32, max: max as u32, preferred: preferred as u32, step })
    }

    pub fn accepts_rate(&self, rate: u32) -> bool {
        self.check(call!(self, can_sample_rate, rate as f64)).is_ok()
    }

    pub fn rate(&self) -> Option<u32> {
        let mut r = 0.0;
        self.check(call!(self, sample_rate, &mut r)).ok()?;
        (r >= 8_000.0).then(|| r.round() as u32)
    }

    pub fn set_rate(&self, rate: u32) -> Result<(), String> {
        if self.rate() == Some(rate) {
            return Ok(());
        }
        self.check(call!(self, set_sample_rate, rate as f64))
    }

    /// Format des échantillons d'une voie.
    pub fn sample_type(&self, input: bool, channel: u16) -> Result<i32, String> {
        let mut i = ChannelInfo {
            channel: channel as i32,
            is_input: input as i32,
            is_active: 0,
            group: 0,
            sample_type: -1,
            name: [0; 32],
        };
        self.check(call!(self, channel_info, &mut i))?;
        Ok(i.sample_type)
    }

    pub fn create_buffers(&self, infos: &mut [BufferInfo], frames: u32, cb: &'static Callbacks) -> Result<(), String> {
        self.check(call!(self, create_buffers, infos.as_mut_ptr(), infos.len() as i32, frames as i32, cb))?;
        if infos.iter().any(|i| ({ i.buffers }).iter().any(|p| p.is_null())) {
            self.dispose_buffers();
            return Err("le pilote n'a pas fourni ses tampons".into());
        }
        Ok(())
    }

    pub fn dispose_buffers(&self) {
        call!(self, dispose_buffers);
    }

    pub fn start(&self) -> Result<(), String> {
        self.check(call!(self, start))
    }

    pub fn stop(&self) {
        call!(self, stop);
    }

    /// Le pilote veut-il être prévenu dès que les sorties sont écrites ? Il gagne alors un tampon de latence.
    pub fn wants_ready(&self) -> bool {
        call!(self, output_ready) == OK
    }

    pub fn control_panel(&self) -> Result<(), String> {
        self.check(call!(self, control_panel))
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        call!(self, release);
    }
}
