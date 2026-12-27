use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use opendeck_engine::buffer::TrackBuffer;
use opendeck_engine::stemset::*;
use opendeck_engine::{Frame, NUM_STEMS, synth};
use opendeck_stems::cache::Cache;
use opendeck_stems::catalog::RemoteFile;
use opendeck_stems::*;

static NO: AtomicBool = AtomicBool::new(false);

/// Modèle factice : la voix est l'entrée à moitié du volume ; note l'ordre des segments.
struct Half {
    rate: u32,
    seen: Arc<Mutex<Vec<f32>>>,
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
    fn backend(&self) -> &str {
        "test"
    }
    fn run(&mut self, x: &[Frame], out: &mut StemBlock, _: &AtomicBool) -> Result<()> {
        self.seen.lock().unwrap().push(x[x.len() / 2][1]);
        out[VOCALS].iter_mut().zip(x).for_each(|(o, x)| *o = [x[0] * 0.5, x[1] * 0.5]);
        Ok(())
    }
}

fn track(sr: u32, secs: f32) -> TrackBuffer {
    let n = (sr as f32 * secs) as usize;
    // Canal droit : rampe lente servant d'horodatage.
    let f: Vec<Frame> = (0..n)
        .map(|i| [(i as f32 * 440.0 * std::f32::consts::TAU / sr as f32).sin() * 0.5, i as f32 / n as f32 * 0.9])
        .collect();
    TrackBuffer::from_frames(sr, &f)
}

fn total(s: &StemSet, i: isize) -> f32 {
    s.stems.iter().map(|b| b.frame(i)[0]).sum()
}

#[test]
fn segments_join_seamlessly_and_sum_to_the_mix() {
    for (sr, mr) in [(44_100, 44_100), (48_000, 44_100), (96_000, 44_100)] {
        let t = track(sr, 9.3);
        let set = StemSet::new(sr, t.len());
        let mut m = Half { rate: mr, seen: Default::default() };
        separate(&mut m, &t, &set, &|| 0.0, &NO, &|_| {}).unwrap();
        assert!(set.stems.iter().all(|s| s.is_complete() && s.len() == t.len()));
        let (mut e_sum, mut e_voc) = (0.0f32, 0.0f32);
        for i in 0..t.len() as isize {
            e_sum = e_sum.max((total(&set, i) - t.frame(i)[0]).abs());
            if i > 200 && i < t.len() as isize - 200 {
                e_voc = e_voc.max((set.stems[VOCALS].frame(i)[0] - t.frame(i)[0] * 0.5).abs());
            }
        }
        assert!(e_sum < 5.0 / 32_768.0, "{sr}: somme {e_sum}");
        assert!(e_voc < 0.003, "{sr}: raccords {e_voc}");
    }
}

#[test]
fn playhead_is_served_first_and_cancel_is_quick() {
    let t = track(44_100, 12.0);
    let seen = Arc::new(Mutex::new(vec![]));
    let set = StemSet::new(44_100, t.len());
    let mut m = Half { rate: 44_100, seen: seen.clone() };
    separate(&mut m, &t, &set, &|| 7.0, &NO, &|_| {}).unwrap();
    let s = seen.lock().unwrap().clone();
    let first = s[0] / 0.9 * 12.0;
    assert!((5.5..9.0).contains(&first), "premier segment vers {first} s");
    assert!(s[1] > s[0], "puis on avance");
    let (n, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
    let set = StemSet::new(44_100, t.len());
    let r = separate(&mut m, &t, &set, &|| 0.0, &stop, &|_| {
        n.fetch_add(1, Ordering::Relaxed);
        stop.store(true, Ordering::Relaxed);
    });
    assert!(matches!(r, Err(StemError::Cancelled)) && n.load(Ordering::Relaxed) == 1);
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
fn lite_mode_separates_without_any_model() {
    let (mix, parts) = song(12.0);
    let t = TrackBuffer::from_frames(44_100, &mix);
    let set = StemSet::new(44_100, t.len());
    separate(&mut Lite::new(), &t, &set, &|| 0.0, &NO, &|_| {}).unwrap();
    let s: Vec<f32> = [VOCALS, DRUMS, BASS, MELODY].iter().map(|k| sdr(&set.stems[*k], &parts[*k])).collect();
    println!("SDR voix/batterie/basse/mélodie : {s:.1?}");
    assert!(s.iter().all(|x| *x > 3.0), "{s:?}");
    assert!((0..t.len() as isize).step_by(37).all(|i| (total(&set, i) - mix[i as usize][0]).abs() < 2e-4));
}

#[test]
fn cache_round_trip_purge_and_hostile_keys() {
    let d = tempfile::tempdir().unwrap();
    let c = Cache::new(d.path()).unwrap();
    let t = track(44_100, 2.0);
    let set = StemSet::new(44_100, t.len());
    separate(&mut Half { rate: 44_100, seen: Default::default() }, &t, &set, &|| 0.0, &NO, &|_| {}).unwrap();
    let keys: Vec<String> = (0..3).map(|i| Cache::key(&[i], "m")).collect();
    for k in &keys {
        c.store(k, &set).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let back = c.load(&keys[0], 44_100).unwrap();
    back.loads.into_iter().for_each(|l| {
        l.result.recv().unwrap().unwrap();
    });
    let worst = (0..t.len() as isize).map(|i| (total(&back.set, i) - t.frame(i)[0]).abs()).fold(0.0, f32::max);
    assert!(worst < 6.0 / 32_768.0, "{worst}");
    let one = c.size() / 3;
    assert_eq!(c.purge(one * 2 + 100), 1);
    assert!(c.contains(&keys[0]) && !c.contains(&keys[1]), "la plus anciennement utilisée part");
    for k in ["../../etc", "", "zz", "/etc/passwd"] {
        assert!(!c.contains(k) && c.load(k, 44_100).is_none() && c.store(k, &set).is_err());
    }
    std::fs::write(d.path().join(&keys[0]).join("bass.flac"), b"abime").unwrap();
    assert!(c.load(&keys[0], 44_100).is_none() && !c.contains(&keys[0]));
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
fn catalogue_is_consistent() {
    for m in CATALOG {
        assert!(
            m.files.iter().all(|f| f.sha256.len() == 64 && f.url.starts_with("https://") && f.url.ends_with(f.name))
        );
        assert_eq!(m.files.is_empty(), m.kind == ModelKind::Lite);
    }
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
    fn ints(name: &str, v: &[i64]) -> Vec<u8> {
        let raw: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        [int(1, v.len() as u64), int(2, 7), msg(8, name.as_bytes()), msg(9, &raw)].concat()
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
    /// Quatre sorties, chacune étant l'entrée multipliée par son poids.
    pub fn demucs(n: u64, w: [f32; 4]) -> Vec<u8> {
        model(
            &[node("Reshape", &["mix", "s"], "r"), node("Mul", &["r", "w"], "stems")],
            &[ints("s", &[1, 1, 2, n as i64]), floats("w", &[1, 4, 1, 1], &w)],
            info("mix", &[1, 2, n]),
            info("stems", &[1, 4, 2, n]),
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
    let t = track(48_000, 25.0);
    let run = |m: &mut dyn Model| {
        let set = StemSet::new(48_000, t.len());
        separate(m, &t, &set, &|| 0.0, &NO, &|_| {}).unwrap();
        set
    };
    // CUDA est demandé mais absent : repli annoncé sur le processeur.
    let files = [(MdxSpec::VOCALS, put("v", onnx::mdx(0.5))), (MdxSpec::BASS, put("b", onnx::mdx(0.25)))];
    let mut m = MdxNet::open(&rt, &files, Provider::Cuda, 2).unwrap();
    assert_eq!(m.backend(), "CPU");
    let s = run(&mut m);
    let near = |s: &StemSet, k: usize, g: f32| {
        (4_000..t.len() as isize - 4_000)
            .step_by(97)
            .all(|i| (s.stems[k].frame(i)[0] - t.frame(i)[0] * g).abs() < 0.004)
    };
    assert!(near(&s, VOCALS, 0.5) && near(&s, BASS, 0.25) && near(&s, OTHER, 0.25), "STFT et tenseurs MDX");
    let h = put("h", onnx::demucs(131_072, [0.1, 0.2, 0.3, 0.4]));
    let s = run(&mut HtDemucs::open(&rt, &h, Provider::Cpu, 2).unwrap());
    assert!(near(&s, DRUMS, 0.1) && near(&s, BASS, 0.2) && near(&s, MELODY, 0.3) && near(&s, VOCALS, 0.4));
    // Fichiers inattendus : erreur claire, pas de plantage.
    assert!(MdxNet::open(&rt, &[(MdxSpec::VOCALS, h.clone())], Provider::Cpu, 1).is_err());
    assert!(HtDemucs::open(&rt, &files[0].1, Provider::Cpu, 1).is_err());
    assert!(HtDemucs::open(&rt, &put("j", b"pas un modele".to_vec()), Provider::Cpu, 1).is_err());
}

/// Vrais réseaux MDX-Net (119 Mo), à lancer à la main : voir docs/VALIDATION_REPORT.md.
#[test]
#[ignore = "nécessite OPENDECK_TEST_ORT et OPENDECK_TEST_MDX"]
fn real_mdx_models() {
    let (Some(dir), Some(models)) = (ort_dir(), std::env::var_os("OPENDECK_TEST_MDX")) else { return };
    let rt = Runtime::load(&installed_library(&dir).expect("ONNX Runtime")).unwrap();
    let (mix, parts) = song(24.0);
    let t = TrackBuffer::from_frames(44_100, &mix);
    for id in ["mdx-vocals", "mdx-4"] {
        let info = catalog::find(id).unwrap();
        for f in info.files {
            assert_eq!(download::sha256_hex(&Path::new(&models).join(f.name)).unwrap(), f.sha256);
        }
        let mut m = open_model(info, Path::new(&models), Some(&rt), Provider::Cpu, 4).unwrap();
        let set = StemSet::new(44_100, t.len());
        let t0 = std::time::Instant::now();
        separate(&mut *m, &t, &set, &|| 0.0, &NO, &|_| {}).unwrap();
        let took = t0.elapsed().as_secs_f32();
        let s: Vec<f32> = [VOCALS, DRUMS, BASS, MELODY].iter().map(|k| sdr(&set.stems[*k], &parts[*k])).collect();
        println!("{id} : {took:.1} s pour 24 s d'audio, SDR voix/batterie/basse/mélodie {s:.1?}");
        assert!(s[DRUMS] > 5.0 && s[BASS] > 5.0, "{s:?}");
        assert!((0..t.len() as isize).step_by(37).all(|i| (total(&set, i) - mix[i as usize][0]).abs() < 3e-4));
        assert_eq!(NUM_STEMS, set.stems.len());
        assert!(energy(&set.stems[DRUMS], |_| true) > 0.0);
    }
}
