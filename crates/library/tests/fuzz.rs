//! Entrées hostiles : fichiers audio, tags, collections et profils déformés au hasard.
//!
//! Rien ne doit paniquer, boucler ni gonfler la mémoire. Durée réglable : `OPENDECK_FUZZ_SECS=300`.
//! Un échec est gardé dans `target/fuzz-echecs/` avec sa graine, pour être rejoué.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use opendeck_engine::decode::{Decoder, decode_with, ffmpeg_command};
use opendeck_engine::encode::{AudioFormat, encode_file};
use opendeck_engine::synth::groove;
use opendeck_library::interop::{m3u, rekordbox, serato, traktor};
use opendeck_library::smart::Rule;
use opendeck_library::tags::{self, TagEdit};
use opendeck_library::validate;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Déforme `b` : octets, tailles limites, coupes, copies, greffes d'un autre fichier du corpus.
fn mutate(r: &mut Rng, mut b: Vec<u8>, other: &[u8]) -> Vec<u8> {
    const EDGE: [u32; 9] = [0, 1, 0x7F, 0x80, 0xFF, 0x7FFF, 0xFFFF, 0x7FFF_FFFF, 0xFFFF_FFFF];
    for _ in 0..=r.below(6) {
        if b.is_empty() {
            b.push(r.next() as u8);
        }
        // Les en-têtes concentrent les champs dangereux : une fois sur deux, on vise le début.
        let span = if r.below(2) == 0 { b.len().min(512) } else { b.len() };
        let at = r.below(span);
        match r.below(8) {
            0 => b[at] ^= 1 << r.below(8),
            1 => b[at] = r.next() as u8,
            2 | 3 => {
                let v = EDGE[r.below(EDGE.len())];
                let v = if r.below(2) == 0 { v.to_le_bytes() } else { v.to_be_bytes() };
                for (k, x) in v.into_iter().enumerate() {
                    if let Some(d) = b.get_mut(at + k) {
                        *d = x;
                    }
                }
            }
            4 => b.truncate(at),
            5 => {
                let n = r.below(256).min(b.len() - at);
                let part = b[at..at + n].to_vec();
                let to = r.below(b.len());
                b.splice(to..to, part);
            }
            6 => {
                let n = r.below(1_024).min(b.len() - at);
                b.drain(at..at + n);
            }
            _ => {
                let from = r.below(other.len());
                let n = r.below(1_024).min(other.len() - from);
                b.splice(at..at, other[from..from + n].iter().copied());
            }
        }
    }
    b
}

fn budget() -> Duration {
    Duration::from_secs_f64(std::env::var("OPENDECK_FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(3.0))
}

/// Mémoire virtuelle de crête : une taille annoncée de 4 Gio ne doit jamais être réservée.
fn peak_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find_map(|l| l.strip_prefix("VmHWM:")?.split_whitespace().next()?.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1_024.0)
}

fn run(name: &str, corpus: &[(String, Vec<u8>)], mut f: impl FnMut(&Path)) {
    let dir = tempfile::tempdir().unwrap();
    let seed = std::env::var("OPENDECK_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut r = Rng(seed);
    let before = peak_mb();
    let (end, mut n, mut failures) = (Instant::now() + budget(), 0u64, Vec::new());
    while Instant::now() < end && failures.len() < 5 {
        let (file, data) = &corpus[r.below(corpus.len())];
        let other = &corpus[r.below(corpus.len())].1;
        let bytes = mutate(&mut r, data.clone(), other);
        let p = dir.path().join(file);
        std::fs::write(&p, &bytes).unwrap();
        let t = Instant::now();
        let ok = catch_unwind(AssertUnwindSafe(|| f(&p))).is_ok();
        let slow = t.elapsed() > Duration::from_secs(10);
        if !ok || slow {
            let keep = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fuzz-echecs");
            std::fs::create_dir_all(&keep).unwrap();
            let q = keep.join(format!("{name}-{n}-{file}"));
            std::fs::write(&q, &bytes).unwrap();
            failures.push(format!("{} ({})", q.display(), if ok { "trop lent" } else { "panique" }));
        }
        n += 1;
    }
    let grown = peak_mb() - before;
    eprintln!("{name} : {n} entrées, mémoire de crête +{grown:.0} Mo");
    assert!(failures.is_empty(), "graine {seed} : {failures:#?}");
    assert!(n > 20, "trop peu d'entrées essayées : {n}");
    assert!(grown < 700.0, "mémoire de crête +{grown:.0} Mo");
}

fn audio_corpus() -> Vec<(String, Vec<u8>)> {
    let dir = tempfile::tempdir().unwrap();
    let g = groove(128.0, 1.2, 44_100, 0.0, Some(&[220.0, 277.2]));
    let mut files: Vec<PathBuf> = Vec::new();
    for (f, ext) in [(AudioFormat::Wav, "wav"), (AudioFormat::Flac, "flac"), (AudioFormat::Ogg, "ogg")] {
        let p = dir.path().join(format!("a.{ext}"));
        encode_file(&p, f, 44_100, &g).unwrap();
        files.push(p);
    }
    // Formats que nous ne savons pas écrire : fabriqués par FFmpeg quand il est là.
    for args in [
        &["-c:a", "libmp3lame", "b.mp3"][..],
        &["-c:a", "aac", "c.m4a"],
        &["-c:a", "alac", "d.m4a"],
        &["-c:a", "pcm_s16be", "e.aiff"],
        &["-c:a", "libopus", "f.opus"],
        &["-c:a", "pcm_f32le", "g.wav"],
    ] {
        let (out, opts) = args.split_last().unwrap();
        let p = dir.path().join(out);
        let done = ffmpeg_command()
            .is_some_and(|mut c| c.arg("-i").arg(&files[0]).args(opts).arg(&p).status().is_ok_and(|s| s.success()));
        if done {
            files.push(p);
        }
    }
    let s = |v: &str| Some(v.to_string());
    for p in &files {
        let _ = tags::write(
            p,
            &TagEdit { artist: s("Artiste"), title: s("Titre é"), genre: s("House"), ..Default::default() },
        );
    }
    files.iter().map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(p).unwrap())).collect()
}

#[test]
fn audio_files_and_tags() {
    let corpus = audio_corpus();
    run("audio", &corpus, |p| {
        let _ = validate::check_audio(p, 1 << 30);
        let _ = tags::read(p);
        let _ = tags::cover(p);
        let _ = serato::read_cues(p);
        // Décodeur interne seul : lancer FFmpeg à chaque essai mesurerait surtout son démarrage.
        if Decoder::is_native(p) {
            let mut total = 0usize;
            let _ = decode_with(p, 48_000, &AtomicBool::new(false), |f| {
                assert!(f.iter().flatten().all(|x| x.is_finite()), "échantillon non fini");
                total += f.len();
                Ok(())
            });
        }
    });
}

#[test]
fn collections_and_playlists() {
    let xml = br#"<?xml version="1.0" encoding="UTF-8"?><DJ_PLAYLISTS Version="1.0.0"><COLLECTION Entries="1"><TRACK TrackID="1" Name="A &amp; B" Artist="C" Location="file://localhost/m/a%20b.mp3" AverageBpm="128.00" Tonality="8A" TotalTime="200"><TEMPO Inizio="0.1" Bpm="128.0" Metro="4/4" Battito="1"/><POSITION_MARK Name="Drop" Type="0" Start="12.5" Num="0" Red="40" Green="226" Blue="20"/><POSITION_MARK Name="L" Type="4" Start="1.5" End="3.5" Num="1"/></TRACK></COLLECTION><PLAYLISTS><NODE Type="0" Name="ROOT" Count="1"><NODE Name="P" Type="1" KeyType="0" Entries="1"><TRACK Key="1"/></NODE></NODE></PLAYLISTS></DJ_PLAYLISTS>"#;
    let nml = br#"<?xml version="1.0" encoding="UTF-8" standalone="no" ?><NML VERSION="19"><COLLECTION ENTRIES="1"><ENTRY TITLE="T" ARTIST="A"><LOCATION DIR="/:m/:" FILE="a.mp3" VOLUME="C:" VOLUMEID="x"></LOCATION><INFO GENRE="House" PLAYTIME="200" KEY="8m" RANKING="255"></INFO><TEMPO BPM="128.000000" BPM_QUALITY="100.0"></TEMPO><CUE_V2 NAME="AutoGrid" DISPL_ORDER="0" TYPE="4" START="55.2" LEN="0.0" REPEATS="-1" HOTCUE="0"></CUE_V2></ENTRY></COLLECTION><PLAYLISTS><NODE TYPE="FOLDER" NAME="$ROOT"><SUBNODES COUNT="1"><NODE TYPE="PLAYLIST" NAME="P"><PLAYLIST ENTRIES="1" TYPE="LIST" UUID="1"><ENTRY><PRIMARYKEY TYPE="TRACK" KEY="C:/:m/:a.mp3"></PRIMARYKEY></ENTRY></PLAYLIST></NODE></SUBNODES></NODE></PLAYLISTS></NML>"#;
    let mut krate = b"vrsn\x00\x00\x00\x08\x001\x00.\x000\x00/otrk\x00\x00\x00\x12ptrk\x00\x00\x00\x0a".to_vec();
    krate.extend("m/a.m".encode_utf16().flat_map(u16::to_be_bytes));
    let markers = b"\x01\x01CUE\x00\x00\x00\x00\x0d\x00\x01\x00\x00\x10\x00\x00\xcc\x00\x00\x00\x00A\x00LOOP\x00\x00\x00\x00\x15\x00\x02\x00\x00\x10\x00\x00\x00\x20\x00\xff\xff\xff\xff\x00\x27\xaa\xe1\x00\x00B\x00\x00";
    let corpus = [
        ("a.xml", xml.to_vec()),
        ("b.nml", nml.to_vec()),
        ("c.m3u8", "#EXTM3U\n#EXTINF:12,A - É\n../a b.mp3\nfile:///m/%C3%A9.mp3\r\n".as_bytes().to_vec()),
        ("d.crate", krate),
        ("e.bin", markers.to_vec()),
        ("f.json", br#"{"type":"group","join":"and","rules":[{"type":"cond","field":"bpm","op":"between","value":120,"value2":128}]}"#.to_vec()),
    ]
    .map(|(n, b)| (n.to_string(), b));
    run("collections", &corpus, |p| {
        let _ = rekordbox::read(p);
        let _ = traktor::read(p);
        let _ = m3u::read(p);
        let _ = serato::read_crate(p, Path::new("/"));
        let b = std::fs::read(p).unwrap();
        for c in serato::parse_markers2(&b) {
            assert!(c.sec.is_finite());
        }
        if let Ok(r) = serde_json::from_slice::<Rule>(&b) {
            let _ = serde_json::to_string(&r);
        }
        let s = String::from_utf8_lossy(&b);
        let _ = opendeck_analyzer::Key::parse(&s);
        let clean = validate::clean_text(&s, 300);
        assert!(clean.chars().count() <= 300 && !clean.chars().any(char::is_control));
        let _ = opendeck_analyzer::Waveform::from_bytes(&b);
        let _ = opendeck_analyzer::fingerprint::from_bytes(&b);
    });
}
