//! Partie temps réel : le pilote appelle `buffer_switch` à chaque tampon, sans donnée utilisateur. L'état du flux est
//! donc global, ce qui convient puisqu'un seul pilote tourne à la fois.
//!
//! Le thread audio ne fait qu'essayer de prendre le verrou, sans jamais attendre. Les autres threads ne le gardent
//! que le temps de changer un pointeur, et attendent leur tour sans s'endormir dessus : le rendre ne coûte alors aucun
//! appel système au thread audio.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Mutex, MutexGuard};

use super::driver::{Callbacks, Object, selector};

/// Traitement d'un tampon entrelacé.
pub type Hook = Box<dyn FnMut(&mut [f32]) + Send>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    I16,
    I24,
    /// Entier de 32 bits dont seuls les `n` bits de poids faible servent.
    I32(u32),
    F32,
    F64,
}

impl Format {
    pub fn from_code(c: i32) -> Option<Self> {
        Some(match c {
            16 => Self::I16,
            17 => Self::I24,
            18 => Self::I32(32),
            19 => Self::F32,
            20 => Self::F64,
            24 => Self::I32(16),
            25 => Self::I32(18),
            26 => Self::I32(20),
            27 => Self::I32(24),
            _ => return None,
        })
    }

    pub fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32(_) | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    /// Écrit une voie d'un tampon entrelacé.
    fn write(self, from: impl Iterator<Item = f32>, to: &mut [u8]) {
        fn int(x: f32, bits: u32) -> i32 {
            let full = (1i64 << (bits - 1)) as f64;
            (x as f64 * full).round().clamp(-full, full - 1.0) as i32
        }
        let out = to.chunks_exact_mut(self.bytes()).zip(from);
        match self {
            Self::I16 => out.for_each(|(o, x)| o.copy_from_slice(&(int(x, 16) as i16).to_le_bytes())),
            Self::I24 => out.for_each(|(o, x)| o.copy_from_slice(&int(x, 24).to_le_bytes()[..3])),
            Self::I32(b) => out.for_each(|(o, x)| o.copy_from_slice(&int(x, b).to_le_bytes())),
            Self::F32 => out.for_each(|(o, x)| o.copy_from_slice(&x.to_le_bytes())),
            Self::F64 => out.for_each(|(o, x)| o.copy_from_slice(&(x as f64).to_le_bytes())),
        }
    }

    fn read<'a>(self, from: &[u8], to: impl Iterator<Item = &'a mut f32>) {
        let int = |v: i32, bits: u32| (v as f64 / (1i64 << (bits - 1)) as f64) as f32;
        for (b, o) in from.chunks_exact(self.bytes()).zip(to) {
            *o = match (self, b) {
                (Self::I16, &[a, b]) => int(i16::from_le_bytes([a, b]) as i32, 16),
                // Les trois octets sont placés en haut du mot pour garder le signe.
                (Self::I24, &[a, b, c]) => int(i32::from_le_bytes([0, a, b, c]), 32),
                (Self::I32(n), &[a, b, c, d]) => int(i32::from_le_bytes([a, b, c, d]), n),
                (Self::F32, &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
                (Self::F64, &[a, b, c, d, e, f, g, h]) => f64::from_le_bytes([a, b, c, d, e, f, g, h]) as f32,
                _ => 0.0,
            };
        }
    }
}

/// Une voie : le pilote joue une moitié du double tampon pendant que nous préparons l'autre.
pub struct Port {
    pub halves: [NonNull<u8>; 2],
    pub format: Format,
}

pub struct Stream {
    pub frames: usize,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    /// Pilote à prévenir une fois les sorties écrites, s'il l'a demandé.
    pub ready: Option<NonNull<Object>>,
    scratch: Vec<f32>,
    on_input: Option<Hook>,
    on_output: Option<Hook>,
}

// SAFETY : les pointeurs visent la mémoire du pilote, valable jusqu'à `dispose_buffers`, qui n'est appelé qu'après avoir
// retiré le flux de `CURRENT`. `output_ready` est la seule méthode que le pilote autorise depuis son thread audio.
unsafe impl Send for Stream {}

impl Stream {
    pub fn new(frames: u32, inputs: Vec<Port>, outputs: Vec<Port>, ready: Option<NonNull<Object>>) -> Self {
        let frames = frames as usize;
        let mut s = Self {
            frames,
            scratch: vec![0.0; frames * inputs.len().max(outputs.len())],
            inputs,
            outputs,
            ready,
            on_input: None,
            on_output: None,
        };
        for half in 0..2 {
            s.write(half, true);
        }
        s
    }

    fn slot(&mut self, d: Dir) -> &mut Option<Hook> {
        match d {
            Dir::Input => &mut self.on_input,
            Dir::Output => &mut self.on_output,
        }
    }

    fn write(&mut self, half: usize, silence: bool) {
        let n = self.outputs.len();
        for (c, p) in self.outputs.iter().enumerate() {
            // SAFETY : chaque moitié contient `frames` échantillons du format annoncé par le pilote.
            let mem =
                unsafe { std::slice::from_raw_parts_mut(p.halves[half].as_ptr(), self.frames * p.format.bytes()) };
            if silence {
                mem.fill(0);
            } else {
                p.format.write(self.scratch[c..].iter().step_by(n).copied(), mem);
            }
        }
    }

    fn run(&mut self, half: usize) {
        let n = self.inputs.len();
        if let Some(f) = self.on_input.as_mut().filter(|_| n > 0) {
            for (c, p) in self.inputs.iter().enumerate() {
                // SAFETY : comme dans `write`.
                let mem =
                    unsafe { std::slice::from_raw_parts(p.halves[half].as_ptr(), self.frames * p.format.bytes()) };
                p.format.read(mem, self.scratch[c..].iter_mut().step_by(n));
            }
            f(&mut self.scratch[..self.frames * n]);
        }
        let n = self.outputs.len();
        match self.on_output.as_mut() {
            Some(f) if n > 0 => {
                f(&mut self.scratch[..self.frames * n]);
                self.write(half, false);
            }
            _ => self.write(half, true),
        }
        if let Some(o) = self.ready {
            // SAFETY : l'objet n'est libéré qu'après le retrait du flux.
            unsafe { ((*(*o.as_ptr()).vtbl).output_ready)(o.as_ptr()) };
        }
    }
}

static CURRENT: Mutex<Option<Stream>> = Mutex::new(None);
/// Tampons traités depuis le démarrage : immobile = le pilote ne tourne plus.
pub static TICKS: AtomicU32 = AtomicU32::new(0);
pub static OVERLOADS: AtomicU32 = AtomicU32::new(0);
/// Le pilote demande à être rouvert : réglage changé dans sa fenêtre, carte débranchée ou fréquence modifiée.
pub static RESET: AtomicBool = AtomicBool::new(false);
static RATE: AtomicU32 = AtomicU32::new(0);

fn lock() -> Result<MutexGuard<'static, Option<Stream>>, String> {
    let limit = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(g) = CURRENT.try_lock() {
            return Ok(g);
        }
        if Instant::now() > limit {
            return Err("le pilote ASIO est bloqué".into());
        }
        std::thread::sleep(Duration::from_micros(200));
    }
}

/// Met un flux en place, ou retire l'actuel. Après un retrait, plus aucun rappel ne touche aux tampons du pilote.
pub fn install(s: Option<Stream>, rate: u32) -> Result<(), String> {
    RATE.store(rate, Ordering::Release);
    RESET.store(false, Ordering::Release);
    let old = std::mem::replace(&mut *lock()?, s);
    drop(old);
    Ok(())
}

/// Branche ou débranche un traitement sans arrêter l'autre sens. L'ancien est libéré ici, hors du thread audio.
pub fn hook(d: Dir, h: Option<Hook>) -> Result<(), String> {
    let old = match lock()?.as_mut() {
        Some(s) => std::mem::replace(s.slot(d), h),
        None => return Err("le flux ASIO est fermé".into()),
    };
    drop(old);
    Ok(())
}

pub fn hooked(d: Dir) -> bool {
    lock().is_ok_and(|mut g| g.as_mut().is_some_and(|s| s.slot(d).is_some()))
}

extern "system" fn buffer_switch(half: i32, _direct: i32) {
    match CURRENT.try_lock() {
        Some(mut g) => {
            if let Some(s) = g.as_mut() {
                s.run((half & 1) as usize);
                TICKS.fetch_add(1, Ordering::Release);
            }
        }
        // Le tampon précédent n'est pas fini, ou un branchement est en cours : celui-ci est perdu.
        None => {
            OVERLOADS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

extern "system" fn buffer_switch_time(time: *mut c_void, half: i32, direct: i32) -> *mut c_void {
    buffer_switch(half, direct);
    time
}

extern "system" fn rate_changed(rate: f64) {
    let now = RATE.load(Ordering::Acquire);
    if rate >= 8_000.0 && now != 0 && rate.round() as u32 != now {
        RESET.store(true, Ordering::Release);
    }
}

extern "system" fn message(what: i32, value: i32, _: *mut c_void, _: *mut f64) -> i32 {
    use selector::*;
    match what {
        SUPPORTED => matches!(value, ENGINE_VERSION | RESET | RESYNC | LATENCIES | OVERLOAD) as i32,
        ENGINE_VERSION => 2,
        RESET => {
            self::RESET.store(true, Ordering::Release);
            1
        }
        RESYNC | OVERLOAD => {
            OVERLOADS.fetch_add(1, Ordering::Relaxed);
            1
        }
        LATENCIES => 1,
        // Dont le changement de taille à chaud : refusé, le pilote demande alors une réouverture.
        _ => 0,
    }
}

pub static CALLBACKS: Callbacks = Callbacks { buffer_switch, rate_changed, message, buffer_switch_time };

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_round_trips() {
        let x = [0.0f32, 0.5, -0.25, 1.0, -1.0, 1.7, -3.0];
        for (code, step) in
            [(16, 1e-4), (17, 1e-6), (18, 1e-6), (19, 0.0), (20, 0.0), (24, 1e-4), (25, 1e-5), (26, 1e-5), (27, 1e-6)]
        {
            let f = Format::from_code(code).unwrap();
            let mut mem = vec![0u8; x.len() * f.bytes()];
            f.write(x.iter().copied(), &mut mem);
            let mut y = [9.0f32; 7];
            f.read(&mem, y.iter_mut());
            for (a, b) in x.iter().zip(y) {
                let a = if matches!(f, Format::F32 | Format::F64) { *a } else { a.clamp(-1.0, 1.0) };
                assert!((a - b).abs() <= step, "{f:?} : {a} devient {b}");
            }
        }
        assert_eq!(Format::from_code(2), None, "ordre des octets des anciens Mac");
        assert_eq!(Format::from_code(32), None, "DSD");
    }
}
