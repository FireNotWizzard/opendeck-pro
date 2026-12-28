//! Pilotes d'essai, réservés aux tests : de vrais objets à table de fonctions, avec leur propre thread audio.
//! Ils permettent d'éprouver tout le chemin ASIO sans Windows ni carte son.

use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use super::driver::{BufferInfo, Callbacks, ChannelInfo, Driver, OK, Object, Vtbl};

#[derive(Clone, Copy)]
pub struct Spec {
    name: &'static str,
    label: &'static str,
    channels: (i32, i32),
    /// Code du format, octets par échantillon.
    format: (i32, usize),
}

pub struct Entry {
    pub name: String,
    pub label: String,
    spec: Spec,
}

pub const CONSOLE: &str = "Console d'essai";
pub const STEREO: &str = "Stéréo d'essai";

pub fn drivers() -> Vec<Entry> {
    let all = [
        Spec { name: CONSOLE, label: "Console d'essai 4 voies", channels: (6, 4), format: (17, 3) },
        Spec { name: STEREO, label: STEREO, channels: (0, 2), format: (18, 4) },
    ];
    all.map(|spec| Entry { name: spec.name.into(), label: spec.label.into(), spec }).into()
}

/// Carte branchée ; sinon l'initialisation échoue et les rappels s'arrêtent.
pub static PLUGGED: AtomicBool = AtomicBool::new(true);
pub static LOADED: AtomicU32 = AtomicU32::new(0);
pub static PANELS: AtomicU32 = AtomicU32::new(0);
/// Crête entendue sur chaque sortie.
pub static HEARD: Mutex<[f32; 4]> = Mutex::new([0.0; 4]);
/// Rappels du flux en cours, pour jouer les messages d'un pilote.
pub static CALLS: Mutex<Option<&'static Callbacks>> = Mutex::new(None);

#[repr(C)]
struct Fake {
    object: Object,
    spec: Spec,
    rate: f64,
    memory: Vec<Box<[u8]>>,
    infos: Vec<BufferInfo>,
    frames: usize,
    calls: Option<&'static Callbacks>,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

pub fn load(e: &Entry) -> Result<Driver, String> {
    let f = Box::new(Fake {
        object: Object { vtbl: &VTBL },
        spec: e.spec,
        rate: 44_100.0,
        memory: vec![],
        infos: vec![],
        frames: 0,
        calls: None,
        running: Arc::default(),
        thread: None,
    });
    LOADED.fetch_add(1, Ordering::SeqCst);
    let raw = NonNull::from(Box::leak(f)).cast();
    unsafe { Driver::init(raw, null_mut()) }
}

fn me<'a>(o: *mut Object) -> &'a mut Fake {
    unsafe { &mut *o.cast::<Fake>() }
}

fn put(to: *mut u8, s: &str) {
    unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), to, s.len()) }
}

struct Half {
    input: bool,
    channel: usize,
    at: [*mut u8; 2],
}
struct Halves(Vec<Half>);
unsafe impl Send for Halves {}

impl Halves {
    /// Chaque entrée porte une valeur fixe : 0,1 pour la première, 0,2 pour la deuxième…
    fn turn(&self, half: usize, len: usize, width: usize, calls: &Callbacks) {
        for h in self.0.iter().filter(|h| h.input) {
            let mem = unsafe { std::slice::from_raw_parts_mut(h.at[half], len) };
            let v = (0.1 * (h.channel + 1) as f64 * 8_388_608.0) as i32;
            mem.as_chunks_mut::<3>().0.iter_mut().for_each(|b| b.copy_from_slice(&v.to_le_bytes()[..3]));
        }
        (calls.buffer_switch)(half as i32, 1);
        let mut heard = HEARD.lock().unwrap();
        for h in self.0.iter().filter(|h| !h.input) {
            let mem = unsafe { std::slice::from_raw_parts(h.at[half], len) };
            for b in mem.chunks_exact(width) {
                let v = if width == 3 { [0, b[0], b[1], b[2]] } else { [b[0], b[1], b[2], b[3]] };
                let x = i32::from_le_bytes(v) as f32 / 2_147_483_648.0;
                heard[h.channel] = heard[h.channel].max(x.abs());
            }
        }
    }
}

extern "system" fn query_interface(_: *mut Object, _: *const c_void, _: *mut *mut c_void) -> i32 {
    -1
}
extern "system" fn add_ref(_: *mut Object) -> u32 {
    2
}
extern "system" fn release(o: *mut Object) -> u32 {
    assert!(me(o).thread.is_none(), "libéré pendant la lecture");
    drop(unsafe { Box::from_raw(o.cast::<Fake>()) });
    LOADED.fetch_sub(1, Ordering::SeqCst);
    0
}
extern "system" fn init(_: *mut Object, _: *mut c_void) -> i32 {
    PLUGGED.load(Ordering::SeqCst) as i32
}
extern "system" fn driver_name(o: *mut Object, b: *mut u8) {
    put(b, me(o).spec.name);
}
extern "system" fn driver_version(_: *mut Object) -> i32 {
    1
}
extern "system" fn error_message(_: *mut Object, b: *mut u8) {
    if !PLUGGED.load(Ordering::SeqCst) {
        put(b, "console non branchée");
    }
}
extern "system" fn start(o: *mut Object) -> i32 {
    let f = me(o);
    let Some(calls) = f.calls else { return -997 };
    let half = |i: &BufferInfo| Half { input: i.is_input != 0, channel: i.channel as usize, at: i.buffers };
    let halves = Halves(f.infos.iter().map(half).collect());
    let (running, len, width) = (f.running.clone(), f.frames * f.spec.format.1, f.spec.format.1);
    let pause = Duration::from_secs_f64(f.frames as f64 / f.rate);
    running.store(true, Ordering::SeqCst);
    f.thread = Some(std::thread::spawn(move || {
        let mut half = 0;
        while running.load(Ordering::SeqCst) {
            if PLUGGED.load(Ordering::SeqCst) {
                halves.turn(half, len, width, calls);
                half ^= 1;
            }
            std::thread::sleep(pause);
        }
    }));
    OK
}
extern "system" fn stop(o: *mut Object) -> i32 {
    let f = me(o);
    f.running.store(false, Ordering::SeqCst);
    if let Some(t) = f.thread.take() {
        t.join().unwrap();
    }
    OK
}
extern "system" fn channels(o: *mut Object, i: *mut i32, out: *mut i32) -> i32 {
    unsafe { (*i, *out) = me(o).spec.channels };
    OK
}
extern "system" fn latencies(_: *mut Object, _: *mut i32, _: *mut i32) -> i32 {
    -1000
}
extern "system" fn buffer_size(_: *mut Object, a: *mut i32, b: *mut i32, c: *mut i32, d: *mut i32) -> i32 {
    unsafe { (*a, *b, *c, *d) = (64, 1_024, 256, -1) };
    OK
}
extern "system" fn can_sample_rate(_: *mut Object, r: f64) -> i32 {
    if r <= 96_000.0 { OK } else { -995 }
}
extern "system" fn sample_rate(o: *mut Object, r: *mut f64) -> i32 {
    unsafe { *r = me(o).rate };
    OK
}
extern "system" fn set_sample_rate(o: *mut Object, r: f64) -> i32 {
    me(o).rate = r;
    OK
}
extern "system" fn clock_sources(_: *mut Object, _: *mut c_void, _: *mut i32) -> i32 {
    -1000
}
extern "system" fn set_clock_source(_: *mut Object, _: i32) -> i32 {
    -1000
}
extern "system" fn sample_position(_: *mut Object, _: *mut c_void, _: *mut c_void) -> i32 {
    -1000
}
extern "system" fn channel_info(o: *mut Object, i: *mut ChannelInfo) -> i32 {
    unsafe { (*i).sample_type = me(o).spec.format.0 };
    OK
}
extern "system" fn create_buffers(o: *mut Object, i: *mut BufferInfo, n: i32, size: i32, c: *const Callbacks) -> i32 {
    let f = me(o);
    if !(size as u32).is_power_of_two() || !f.memory.is_empty() {
        return -998;
    }
    f.frames = size as usize;
    let infos = unsafe { std::slice::from_raw_parts_mut(i, n as usize) };
    for i in infos.iter_mut() {
        let mut half = || {
            // Du bruit : l'application doit effacer ces tampons avant le départ.
            f.memory.push(vec![0x55; size as usize * f.spec.format.1].into());
            f.memory.last_mut().unwrap().as_mut_ptr()
        };
        i.buffers = [half(), half()];
    }
    f.infos = infos.to_vec();
    f.calls = Some(unsafe { &*c });
    *CALLS.lock().unwrap() = f.calls;
    OK
}
extern "system" fn dispose_buffers(o: *mut Object) -> i32 {
    let f = me(o);
    assert!(f.thread.is_none(), "tampons libérés pendant la lecture");
    (f.memory, f.infos, f.calls) = Default::default();
    OK
}
extern "system" fn control_panel(_: *mut Object) -> i32 {
    PANELS.fetch_add(1, Ordering::SeqCst);
    OK
}
extern "system" fn future(_: *mut Object, _: i32, _: *mut c_void) -> i32 {
    -998
}
extern "system" fn output_ready(_: *mut Object) -> i32 {
    OK
}

static VTBL: Vtbl = Vtbl {
    query_interface,
    add_ref,
    release,
    init,
    driver_name,
    driver_version,
    error_message,
    start,
    stop,
    channels,
    latencies,
    buffer_size,
    can_sample_rate,
    sample_rate,
    set_sample_rate,
    clock_sources,
    set_clock_source,
    sample_position,
    channel_info,
    create_buffers,
    dispose_buffers,
    control_panel,
    future,
    output_ready,
};

pub struct Session;

impl Session {
    pub fn start() -> Self {
        Self
    }
}

pub fn pump() {}

pub struct Signal(Mutex<bool>, Condvar);

impl Signal {
    pub fn new() -> Option<Self> {
        Some(Self(Mutex::new(false), Condvar::new()))
    }

    pub fn set(&self) {
        *self.0.lock().unwrap() = true;
        self.1.notify_one();
    }

    pub fn wait(&self, limit: Option<Duration>) {
        let g = self.0.lock().unwrap();
        let limit = limit.unwrap_or(Duration::from_secs(3_600));
        *self.1.wait_timeout_while(g, limit, |set| !*set).unwrap().0 = false;
    }
}
