use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::stemset::*;
use opendeck_engine::{Frame, synth};
use opendeck_stems::cache::{Cache, Meta};
use opendeck_stems::catalog::RemoteFile;
use opendeck_stems::*;

static NO: AtomicBool = AtomicBool::new(false);

/// Modèle factice : la voix est l'entrée multipliée par `gain` ; note l'ordre des segments.
struct Half {
    rate: u32,
    gain: f32,
    seen: Arc<Mutex<Vec<f32>>>,
}
fn half(rate: u32) -> Half {
    Half { rate, gain: 0.5, seen: Default::default() }
}
impl Model for Half {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn segment(&self) -> usize {
        65_536
    }
    fn margin(&self) -> usize {
        2_048
    }
    fn backend(&self) -> Backend {
        Backend { label: "test", refused: None }
    }
    fn parts(&self) -> u8 {
        0b10001
    }
    fn run(&mut self, x: &[Frame], out: &mut StemBlock, _: &AtomicBool) -> Result<()> {
        self.seen.lock().unwrap().push(x[x.len() / 2][1]);
        out[VOCALS].iter_mut().zip(x).for_each(|(o, x)| *o = x.map(|x| x * self.gain));
        Ok(())
    }
}

fn split(m: &mut dyn Model, t: &TrackBuffer, q: Quality) -> StemSet {
    let set = StemSet::partial(t.sample_rate(), t.len(), m.parts());
    separate(m, t, &set, q, &|| 0.0, &NO, &|_, _| {}).unwrap();
    set
}

/// Phase en double précision : en simple, son arrondi ferait un bruit plus fort que les écarts mesurés.
fn track_tone(i: usize, sr: u32) -> f32 {
    ((i as f64 * 440.0 / sr as f64).fract() * std::f64::consts::TAU).sin() as f32 * 0.5
}

fn track(sr: u32, secs: f32) -> TrackBuffer {
    let n = (sr as f32 * secs) as usize;
    // Canal droit : rampe lente servant d'horodatage.
    let f: Vec<Frame> = (0..n).map(|i| [track_tone(i, sr), i as f32 / n as f32 * 0.9]).collect();
    TrackBuffer::from_frames(sr, &f)
}

/// Reconstruction : somme exacte, ni trou, ni valeur invalide, ni écrêtage, ni décalage, à toute fréquence.
fn assert_rebuilds(set: &StemSet, t: &TrackBuffer, what: &str) {
    assert!(set.stems.iter().all(|s| s.is_complete() && s.len() == t.len()), "{what} : longueur");
    let (mut err, mut power, mut worst) = (0.0f64, 0.0f64, 0.0f32);
    for i in 0..t.len() as isize {
        let (x, mut y) = (t.frame(i), [0.0f32; 2]);
        for s in &set.stems {
            let f = s.frame(i);
            assert!(f[0].is_finite() && f[1].is_finite() && f[0].abs().max(f[1].abs()) < 1.99, "{what} : {f:?}");
            y = [y[0] + f[0], y[1] + f[1]];
        }
        for c in 0..2 {
            worst = worst.max((x[c] - y[c]).abs());
            err += ((x[c] - y[c]) as f64).powi(2);
            power += (x[c] as f64).powi(2);
        }
    }
    let snr = 10.0 * (power / err.max(1e-20)).log10();
    println!("{what} : somme des stems à {snr:.0} dB du morceau, pire écart {worst:.6}");
    assert!(snr > 75.0 && worst < 5.0 / 16_384.0, "{what} : {snr:.1} dB, pire écart {worst}");
    // Le moindre décalage ferait chuter la corrélation d'un signal large bande : on cherche le meilleur alignement.
    let sum = |i: isize| set.stems.iter().map(|b| b.frame(i)[0]).sum::<f32>();
    let score =
        |lag: isize| (8_192..40_000isize).step_by(3).map(|i| (sum(i + lag) - t.frame(i)[0]).powi(2)).sum::<f32>();
    let best = (-32..=32).min_by(|a, b| score(*a).total_cmp(&score(*b)));
    assert_eq!(best, Some(0), "{what} : décalage");
}

#[test]
fn segments_join_seamlessly_and_sum_to_the_mix() {
    for sr in [44_100, 48_000, 96_000] {
        for q in [Quality::Fast, Quality::Max] {
            let t = track(sr, 9.3);
            let set = split(&mut half(44_100), &t, q);
            assert_rebuilds(&set, &t, &format!("{sr} Hz {q:?}"));
            // Le gain est constant : toute erreur de fenêtre s'entendrait comme un pompage aux raccords.
            let edge = sr as isize / 40..t.len() as isize - sr as isize / 40;
            let e = edge.map(|i| (set.stems[VOCALS].frame(i)[0] - t.frame(i)[0] * 0.5).abs()).fold(0.0, f32::max);
            assert!(e < 1.5e-4, "{sr} Hz {q:?} : raccords {e}");
        }
    }
}

#[test]
fn a_loud_stem_is_neither_clipped_nor_lost_in_the_cache() {
    let t = track(44_100, 4.0);
    // Une voix plus forte que le morceau, compensée par l'instrumental : courant sur un titre très compressé.
    let mut m = Half { gain: 3.0, ..half(44_100) };
    let set = split(&mut m, &t, Quality::Fast);
    let peak = |s: &StemSet| (0..t.len() as isize).map(|i| s.stems[VOCALS].frame(i)[0].abs()).fold(0.0, f32::max);
    assert!((peak(&set) - 1.5).abs() < 0.01, "{}", peak(&set));
    let d = tempfile::tempdir().unwrap();
    let c = Cache::new(d.path()).unwrap();
    let k = Cache::key(b"a", "m", Quality::Fast);
    c.store(&k, &set, &meta(&t)).unwrap();
    let back = c.load(&k, 44_100, &Arc::default()).unwrap();
    back.wait().unwrap();
    assert!((peak(&back.set) - 1.5).abs() < 0.01, "{}", peak(&back.set));
}

#[test]
fn invalid_values_are_reported_and_silence_is_skipped() {
    let t = track(44_100, 4.0);
    let set = StemSet::new(44_100, t.len());
    let mut m = Half { gain: f32::NAN, ..half(44_100) };
    let r = separate(&mut m, &t, &set, Quality::Fast, &|| 0.0, &NO, &|_, _| {});
    assert!(matches!(r, Err(StemError::Invalid)), "jamais de stem troué en silence");
    let quiet = TrackBuffer::from_frames(44_100, &vec![[0.0; 2]; 200_000]);
    let mut m = half(44_100);
    let set = split(&mut m, &quiet, Quality::Max);
    assert!(m.seen.lock().unwrap().is_empty() && set.stems[OTHER].is_complete());
}

#[test]
fn playhead_is_served_first_and_cancel_is_quick() {
    let t = track(44_100, 12.0);
    let set = StemSet::new(44_100, t.len());
    let mut m = half(44_100);
    separate(&mut m, &t, &set, Quality::Fast, &|| 7.0, &NO, &|_, _| {}).unwrap();
    let s = std::mem::take(&mut *m.seen.lock().unwrap());
    let first = s[0] / 0.9 * 12.0;
    assert!((5.5..9.0).contains(&first), "premier segment vers {first} s");
    assert!(s[1] > s[0], "puis on avance");
    let (n, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
    let set = StemSet::new(44_100, t.len());
    let r = separate(&mut m, &t, &set, Quality::Fast, &|| 0.0, &stop, &|_, _| {
        n.fetch_add(1, Ordering::Relaxed);
        stop.store(true, Ordering::Relaxed);
    });
    assert!(matches!(r, Err(StemError::Cancelled)) && n.load(Ordering::Relaxed) == 1);
}

fn meta(t: &TrackBuffer) -> Meta {
    Meta { model: "m".into(), backend: "CPU".into(), parts: 0b10001, frames: t.len(), rate: t.sample_rate() }
}

fn energy(b: &TrackBuffer, f: impl Fn(usize) -> bool) -> f32 {
    (0..b.len()).filter(|i| f(*i)).map(|i| b.frame(i as isize).iter().map(|x| x * x).sum::<f32>()).sum()
}

/// Batterie au centre, basse au centre, « voix » harmonique centrale, nappe très large.
fn song(secs: f64) -> (Vec<Frame>, [Vec<Frame>; 4]) {
    let sr = 44_100u32;
    let n = (secs * sr as f64) as usize;
    let mut parts: [Vec<Frame>; 4] = std::array::from_fn(|_| vec![[0.0; 2]; n]);
    let (kick, snare) = (synth::drum(0, sr as f32), synth::drum(1, sr as f32));
    for b in 0..(secs * 2.0) as usize {
        let d = if b % 2 == 0 { &kick } else { &snare };
        for (i, s) in d.iter().enumerate() {
            if let Some(o) = parts[DRUMS].get_mut(b * sr as usize / 2 + i) {
                *o = [o[0] + s[0] * 0.4, o[1] + s[1] * 0.4];
            }
        }
    }
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let osc = |f: f32| (t * f * std::f32::consts::TAU).sin();
        let b = osc(65.4) * 0.2;
        parts[BASS][i] = [b, b];
        let v = (1..8).map(|h| osc(440.0 * h as f32 * (1.0 + 0.00002 * osc(5.0))) / h as f32).sum::<f32>() * 0.08;
        parts[VOCALS][i] = [v, v];
        parts[MELODY][i] = [osc(523.3) * 0.12 + osc(784.0) * 0.08, osc(659.3) * 0.12 + osc(987.8) * 0.08];
    }
    let mix = (0..n).map(|i| std::array::from_fn(|c| parts.iter().map(|p| p[i][c]).sum())).collect();
    (mix, parts)
}

/// Rapport signal sur distorsion d'un stem, en dB.
fn sdr(est: &TrackBuffer, truth: &[Frame]) -> f32 {
    let (mut s, mut e) = (1e-9f32, 1e-9f32);
    for (i, t) in truth.iter().enumerate() {
        let x = est.frame(i as isize);
        for c in 0..2 {
            s += t[c] * t[c];
            e += (t[c] - x[c]).powi(2);
        }
    }
    10.0 * (s / e).log10()
}

#[test]
fn filters_separate_without_any_model() {
    let (mix, parts) = song(12.0);
    let t = TrackBuffer::from_frames(44_100, &mix);
    let set = split(&mut Lite::new(), &t, Quality::Fast);
    let s: Vec<f32> = [VOCALS, DRUMS, BASS, MELODY].iter().map(|k| sdr(&set.stems[*k], &parts[*k])).collect();
    println!("SDR voix/batterie/basse/mélodie : {s:.1?}");
    assert!(s.iter().all(|x| *x > 3.0), "{s:?}");
    assert_rebuilds(&set, &t, "filtres");
}

#[test]
fn cache_round_trip_purge_and_hostile_keys() {
    let d = tempfile::tempdir().unwrap();
    let c = Cache::new(d.path()).unwrap();
    let t = track(44_100, 2.0);
    let set = split(&mut half(44_100), &t, Quality::Fast);
    let keys: Vec<String> = (0..3).map(|i| Cache::key(&[i], "m", Quality::Fast)).collect();
    assert_ne!(keys[0], Cache::key(&[0], "m", Quality::Max));
    for k in &keys {
        c.store(k, &set, &meta(&t)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let never = Arc::new(AtomicBool::new(false));
    let back = c.load(&keys[0], 44_100, &never).unwrap();
    back.wait().unwrap();
    assert_eq!(back.meta, meta(&t));
    assert!(back.set.stems[DRUMS].is_ready_at(40_000) && back.set.stems[DRUMS].frame(40_000) == [0.0; 2]);
    let sum = |i: isize| back.set.stems.iter().map(|b| b.frame(i)[0]).sum::<f32>();
    let worst = (0..t.len() as isize).map(|i| (sum(i) - t.frame(i)[0]).abs()).fold(0.0, f32::max);
    assert!(worst < 4.0 / 16_384.0, "{worst}");
    let one = c.size() / 3;
    assert_eq!(c.purge(one * 2 + 100), 1);
    assert!(c.contains(&keys[0]) && !c.contains(&keys[1]), "la plus anciennement utilisée part");
    for k in ["../../etc", "", "zz", "/etc/passwd"] {
        assert!(!c.contains(k) && c.load(k, 44_100, &never).is_none() && c.store(k, &set, &meta(&t)).is_err());
    }
    std::fs::write(d.path().join(&keys[0]).join("vocals.flac"), b"abime").unwrap();
    assert!(c.load(&keys[0], 44_100, &never).is_none() && !c.contains(&keys[0]));
}

/// Petit serveur HTTP local avec reprise.
fn server(body: Vec<u8>, status_plain: bool) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let log = Arc::new(Mutex::new(vec![]));
    let g = log.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut from = 0;
            let mut line = String::new();
            while r.read_line(&mut line).unwrap_or(0) > 2 {
                if let Some(v) = line.to_lowercase().trim().strip_prefix("range: bytes=") {
                    from = v.trim_end_matches('-').parse().unwrap();
                }
                g.lock().unwrap().push(line.trim().to_string());
                line.clear();
            }
            let from = if status_plain { 0 } else { from };
            let head = if from > 0 { "206 Partial Content" } else { "200 OK" };
            let mut s = s;
            let _ = write!(s, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len() - from);
            let _ = s.write_all(&body[from..]);
        }
    });
    (url, log)
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

#[test]
fn downloads_are_verified_resumed_and_https_only() {
    let body: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("ref");
    std::fs::write(&p, &body).unwrap();
    let sha = leak(download::sha256_hex(&p).unwrap());
    let (url, log) = server(body.clone(), false);
    let f = RemoteFile { name: "m.onnx", url: "https://exemple.invalid/m.onnx", sha256: sha, size: body.len() as u64 };
    // Reprise d'un téléchargement interrompu, via un miroir.
    std::fs::write(d.path().join("m.onnx.part"), &body[..300_000]).unwrap();
    let out = download::fetch(&f, d.path(), Some(&url), &NO, &|_, _| {}).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), body);
    let l = log.lock().unwrap().clone();
    assert!(l.iter().any(|x| x.to_lowercase().contains("bytes=300000-")), "{l:?}");
    let n = l.len();
    download::fetch(&f, d.path(), Some(&url), &NO, &|_, _| {}).unwrap();
    assert_eq!(log.lock().unwrap().len(), n, "fichier déjà valide : aucun appel réseau");
    // Mauvaise empreinte : rien ne reste sur le disque.
    let bad = RemoteFile { name: "x.onnx", sha256: leak("0".repeat(64)), ..f };
    assert!(matches!(download::fetch(&bad, d.path(), Some(&url), &NO, &|_, _| {}), Err(StemError::BadHash)));
    assert!(!d.path().join("x.onnx").exists() && !d.path().join("x.onnx.part").exists());
    let small = RemoteFile { name: "y.onnx", size: 10, ..f };
    let (big, _) = server(vec![0; 3 << 20], true);
    assert!(matches!(download::fetch(&small, d.path(), Some(&big), &NO, &|_, _| {}), Err(StemError::Download(_))));
    let stop = AtomicBool::new(true);
    let c = RemoteFile { name: "z.onnx", ..f };
    assert!(matches!(download::fetch(&c, d.path(), Some(&url), &stop, &|_, _| {}), Err(StemError::Cancelled)));
    for m in
        ["http://exemple.org", "ftp://x", "file:///etc", "http://127.0.0.1.pirate.org", "http://localhost.pirate.org"]
    {
        assert!(download::resolve(&f, Some(m)).is_err(), "{m}");
    }
}

#[test]
fn catalogue_is_consistent_and_free() {
    for m in CATALOG {
        assert!(
            m.files.iter().all(|f| f.sha256.len() == 64 && f.url.starts_with("https://") && f.url.ends_with(f.name))
        );
        assert_eq!(m.files.is_empty(), m.kind == ModelKind::Dsp);
        assert_eq!(m.is_ai(), !m.files.is_empty());
        assert!(m.license.starts_with("MIT") && matches!(m.stems, 2 | 4), "{}", m.id);
        // Une licence s'affiche avec sa preuve, et une adresse Hugging Face désigne une révision figée.
        assert!(!m.is_ai() || m.source.starts_with("https://"));
        assert!(m.files.iter().all(|f| !f.url.contains("huggingface.co") || !f.url.contains("/main/")));
        // Les poids de Demucs sont réservés à la recherche.
        assert!(!m.id.contains("demucs"));
    }
    assert!(catalog::recommended(4).size() < catalog::recommended(16).size());
    assert!(best_package().is_none_or(|b| runtime_packages().iter().any(|p| p.id == b.id)));
    assert_eq!(serde_json::to_string(&Provider::DirectMl).unwrap(), "\"directml\"", "nom attendu par l'interface");
    for p in runtime_packages() {
        assert!(
            p.archives.iter().all(|(f, files)| f.sha256.len() == 64 && f.url.ends_with(f.name) && !files.is_empty())
        );
    }
}

/// Écriture minimale d'un graphe ONNX, pour tester la chaîne d'inférence sans aucun poids externe.
mod onnx {
    fn var(mut v: u64) -> Vec<u8> {
        let mut o = vec![];
        while v > 127 {
            o.push(v as u8 | 128);
            v >>= 7;
        }
        o.push(v as u8);
        o
    }
    fn int(f: u64, v: u64) -> Vec<u8> {
        [var(f << 3), var(v)].concat()
    }
    fn msg(f: u64, b: &[u8]) -> Vec<u8> {
        [var(f << 3 | 2), var(b.len() as u64), b.to_vec()].concat()
    }
    fn info(name: &str, dims: &[u64]) -> Vec<u8> {
        let shape: Vec<u8> = dims.iter().flat_map(|d| msg(1, &int(1, *d))).collect();
        let t = [int(1, 1), msg(2, &shape)].concat();
        [msg(1, name.as_bytes()), msg(2, &msg(1, &t))].concat()
    }
    fn node(op: &str, i: &[&str], o: &str) -> Vec<u8> {
        let mut n: Vec<u8> = i.iter().flat_map(|x| msg(1, x.as_bytes())).collect();
        n.extend(msg(2, o.as_bytes()));
        n.extend(msg(4, op.as_bytes()));
        n
    }
    fn floats(name: &str, dims: &[u64], v: &[f32]) -> Vec<u8> {
        let raw: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        [dims.iter().flat_map(|d| int(1, *d)).collect(), int(2, 1), msg(8, name.as_bytes()), msg(9, &raw)].concat()
    }
    fn model(nodes: &[Vec<u8>], init: &[Vec<u8>], i: Vec<u8>, o: Vec<u8>) -> Vec<u8> {
        let mut g: Vec<u8> = nodes.iter().flat_map(|n| msg(1, n)).collect();
        g.extend(msg(2, b"g"));
        g.extend(init.iter().flat_map(|n| msg(5, n)));
        g.extend(msg(11, &i));
        g.extend(msg(12, &o));
        [int(1, 7), msg(7, &g), msg(8, &int(2, 13))].concat()
    }
    /// Sortie = entrée × `gain`, au format des réseaux MDX-Net.
    pub fn mdx(gain: f32) -> Vec<u8> {
        let d = [1, 4, 2048, 512];
        model(
            &[node("Mul", &["input", "k"], "output")],
            &[floats("k", &[1], &[gain])],
            info("input", &d),
            info("output", &d),
        )
    }
    /// Réseau spectral : chaque source est l'entrée multipliée par son poids.
    pub fn spectral(bins: u64, frames: u64, w: &[f32]) -> Vec<u8> {
        let n = w.len() as u64;
        // Un poids par plan de sortie, appliqué à l'entrée répétée autant de fois qu'il y a de sources.
        let k: Vec<f32> = w.iter().flat_map(|w| [*w; 4]).collect();
        let copies = vec!["mix_spec"; w.len()];
        let axis = [msg(1, b"axis"), int(3, 1), int(20, 2)].concat();
        let concat = [node("Concat", &copies, "r"), msg(5, &axis)].concat();
        model(
            &[concat, node("Mul", &["r", "w"], "stems_spec")],
            &[floats("w", &[1, 4 * n, 1, 1], &k)],
            info("mix_spec", &[1, 4, bins, frames]),
            info("stems_spec", &[1, 4 * n, bins, frames]),
        )
    }
}

/// Dossier contenant ONNX Runtime ; la CI le fournit, sinon ces tests s'annoncent comme non exécutés.
fn ort_dir() -> Option<PathBuf> {
    let d = std::env::var_os("OPENDECK_TEST_ORT").map(PathBuf::from);
    if d.is_none() {
        eprintln!("NON EXÉCUTÉ : définir OPENDECK_TEST_ORT pour tester l'inférence");
    }
    d
}

#[test]
fn onnx_pipeline_with_generated_models() {
    let Some(dir) = ort_dir() else { return };
    let rt = Runtime::load(&installed_library(&dir).expect("ONNX Runtime")).unwrap();
    let d = tempfile::tempdir().unwrap();
    let put = |n: &str, b: Vec<u8>| {
        let p = d.path().join(n);
        std::fs::write(&p, b).unwrap();
        p
    };
    // Sans la rampe du canal droit, dont la moyenne n'est pas nulle comme celle d'une vraie musique.
    let f: Vec<Frame> = (0..48_000 * 25).map(|i| track_tone(i, 48_000)).map(|x| [x, x * 0.5]).collect();
    let t = TrackBuffer::from_frames(48_000, &f);
    let near = |s: &StemSet, k: usize, g: f32| {
        let gap = |i: isize| (s.stems[k].frame(i)[0] - t.frame(i)[0] * g).abs();
        let worst = (4_000..t.len() as isize - 4_000).step_by(97).map(gap).fold(0.0, f32::max);
        println!("{} : écart {worst:.6}", STEM_NAMES[k]);
        worst < 0.001
    };
    // CUDA est demandé mais absent : le processeur prend la suite, et le refus est annoncé.
    let files = [(MdxSpec::VOCALS, put("v", onnx::mdx(0.5))), (MdxSpec::BASS, put("b", onnx::mdx(0.25)))];
    let mut m = MdxNet::open(&rt, &files, Provider::Cuda, 2).unwrap();
    assert_eq!(m.backend(), Backend { label: "CPU", refused: Some("CUDA") });
    assert_eq!(MdxNet::open(&rt, &files, Provider::Auto, 2).unwrap().backend().refused, None);
    for q in [Quality::Fast, Quality::Max] {
        let s = split(&mut m, &t, q);
        assert!(near(&s, VOCALS, 0.5) && near(&s, BASS, 0.25) && near(&s, MELODY, 0.25), "MDX {q:?}");
        assert_rebuilds(&s, &t, "MDX-Net");
    }
    let mut voice = MdxNet::open(&rt, &files[..1], Provider::Cpu, 2).unwrap();
    let s = split(&mut voice, &t, Quality::Fast);
    assert!(near(&s, VOCALS, 0.5) && near(&s, OTHER, 0.5) && near(&s, DRUMS, 0.0), "voix et instrumental");
    // SCNet : trames sans fenêtre, morceau centré et réduit ; Mel-RoFormer : fenêtre de Hann, voix seule.
    let sc = put("s", onnx::spectral(2_049, 476, &[0.1, 0.2, 0.3, 0.4]));
    let s = split(&mut SpecNet::open(&rt, &sc, Provider::Cpu, 2).unwrap(), &t, Quality::Max);
    assert!(near(&s, DRUMS, 0.1) && near(&s, BASS, 0.2) && near(&s, MELODY, 0.3) && near(&s, VOCALS, 0.4), "SCNet");
    assert_rebuilds(&s, &t, "SCNet");
    let mel = put("m", onnx::spectral(1_025, 801, &[0.7]));
    let s = split(&mut SpecNet::open(&rt, &mel, Provider::Cpu, 2).unwrap(), &t, Quality::Max);
    assert!(near(&s, VOCALS, 0.7) && near(&s, OTHER, 0.3), "Mel-RoFormer");
    assert_rebuilds(&s, &t, "Mel-RoFormer");
    // Fichiers inattendus : erreur claire, pas de plantage.
    assert!(MdxNet::open(&rt, &[(MdxSpec::VOCALS, sc.clone())], Provider::Cpu, 1).is_err());
    assert!(SpecNet::open(&rt, &files[0].1, Provider::Cpu, 1).is_err());
    assert!(SpecNet::open(&rt, &put("j", b"pas un modele".to_vec()), Provider::Cpu, 1).is_err());
}

/// Vrais modèles du catalogue, à lancer à la main : voir docs/VALIDATION_REPORT.md.
/// Seuls ceux présents dans le dossier `OPENDECK_TEST_MODELS` sont essayés, après contrôle de leur empreinte.
#[test]
#[ignore = "nécessite OPENDECK_TEST_ORT et OPENDECK_TEST_MODELS"]
fn real_models() {
    let (Some(dir), Some(models)) = (ort_dir(), std::env::var_os("OPENDECK_TEST_MODELS")) else { return };
    let models = Path::new(&models);
    let rt = Runtime::load(&installed_library(&dir).expect("ONNX Runtime")).unwrap();
    let (mix, parts) = song(24.0);
    let t = TrackBuffer::from_frames(44_100, &mix);
    let mut tried = 0;
    for info in CATALOG.iter().filter(|m| m.is_ai() && m.files.iter().all(|f| models.join(f.name).is_file())) {
        for f in info.files {
            assert_eq!(download::sha256_hex(&models.join(f.name)).unwrap(), f.sha256, "{}", f.name);
        }
        let mut m = open_model(info, models, Some(&rt), Provider::Cpu, 4).unwrap();
        assert_eq!(m.parts(), info.parts(), "{}", info.id);
        let set = StemSet::partial(44_100, t.len(), m.parts());
        let r = separate(&mut *m, &t, &set, Quality::Fast, &|| 0.0, &NO, &|_, _| {}).unwrap();
        let known = (0..4).filter(|k| info.parts() >> k & 1 == 1);
        let s: Vec<String> =
            known.map(|k| format!("{} {:.1} dB", STEM_NAMES[k], sdr(&set.stems[k], &parts[k]))).collect();
        println!("{} : {:.2} fois le temps réel, SDR {}", info.id, r.speed, s.join(", "));
        assert_rebuilds(&set, &t, info.id);
        if info.stems == 4 {
            assert!(sdr(&set.stems[DRUMS], &parts[DRUMS]) > 5.0 && sdr(&set.stems[BASS], &parts[BASS]) > 5.0);
        }
        assert!(energy(&set.stems[VOCALS], |_| true).is_finite());
        tried += 1;
    }
    assert!(tried > 0, "aucun modèle du catalogue dans {}", models.display());
}
