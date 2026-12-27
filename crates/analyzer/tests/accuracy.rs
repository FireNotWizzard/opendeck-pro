//! Précision de l'analyse sur des signaux de synthèse dont la vérité est connue.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use opendeck_analyzer::{AnalyzeError, Key, Options, Output, SectionKind, analyze, fingerprint};
use opendeck_engine::Frame;
use opendeck_engine::synth::{Rng, drum, groove};

fn run(f: &[Frame], sr: u32) -> Output {
    analyze(f, sr, &Options::default(), &AtomicBool::new(false), &|_| {}).unwrap()
}

#[test]
fn tempo_and_grid_match_ground_truth() {
    for sr in [44_100, 48_000] {
        for (bpm, off) in
            [(90.0, 0.31), (120.0, 0.0), (128.0, 0.137), (140.0, 0.42), (174.0, 0.09), (124.37, 0.2), (100.0, 0.05)]
        {
            let a = run(&groove(bpm, 60.0, sr, off, Some(&[220.0, 261.6, 329.6])), sr).analysis;
            let got = a.bpm.unwrap();
            assert!((got - bpm).abs() < 0.05, "{bpm} BPM mesuré {got}");
            let g = a.grid.unwrap();
            assert!(!g.is_flexible());
            let beat = g.beat_at(off + 32.0 * 60.0 / bpm);
            let err_ms = (beat - beat.round()) * 60_000.0 / bpm;
            assert!(err_ms.abs() < 6.0, "{bpm} BPM : grille décalée de {err_ms:.1} ms");
            assert_eq!((beat.round() as i64).rem_euclid(4), 0, "{bpm} BPM : premier temps faux");
            assert!(a.bpm_confidence > 0.4, "{}", a.bpm_confidence);
        }
    }
}

/// Morceau de club complet : intro, montées et pause sans grosse caisse, charleston à contretemps.
/// La pulsation suivie s'y décale parfois d'un demi-temps ; la grille, elle, doit rester droite.
#[test]
fn breakdowns_do_not_bend_the_grid() {
    let sr = 44_100;
    let hats: Vec<Frame> = drum(3, sr as f32);
    for (bpm, root) in [(118.0, 246.9), (124.0, 164.8), (132.0, 220.0)] {
        let beat = 60.0 / bpm;
        let mut x = vec![[0.0f32; 2]; ((288.0 * beat) * sr as f64) as usize];
        let mut add = |t: f64, s: &[Frame], g: f32| {
            let p = (t * sr as f64) as usize;
            x.iter_mut().skip(p).zip(s).for_each(|(o, f)| {
                o[0] += f[0] * g;
                o[1] += f[1] * g;
            });
        };
        let (kick, clap) = (drum(0, sr as f32), drum(2, sr as f32));
        // (nombre de mesures, grosse caisse, claps, nappe)
        let plan = [
            (8, true, false, 0.0),
            (8, true, true, 0.0),
            (8, true, true, 0.1),
            (16, true, true, 0.06),
            (8, false, true, 0.2),
            (16, true, true, 0.06),
            (8, true, false, 0.0),
        ];
        let mut b = 0usize;
        for (bars, k, c, pad) in plan {
            for i in 0..bars * 4 {
                let t = (b + i) as f64 * beat;
                if k {
                    add(t, &kick, 0.6);
                }
                if c && i % 2 == 1 {
                    add(t, &clap, 0.35);
                }
                add(t + beat / 2.0, &hats, 0.35);
                if pad > 0.0 && i % 8 == 0 {
                    // Accord changé toutes les deux mesures.
                    let f = root * [1.0, 0.7937, 1.1892, 0.8909][i / 8 % 4];
                    let mut v = vec![];
                    chord(&[f, f * 1.189, f * 1.498], beat * 8.0, sr, &mut v);
                    add(t, &v, pad);
                }
            }
            b += bars * 4;
        }
        let g = run(&x, sr).analysis.grid.unwrap();
        assert!(!g.is_flexible(), "{bpm} BPM : grille variable à tort");
        assert!((g.base_bpm() - bpm).abs() < 0.02, "{bpm} BPM mesuré {}", g.base_bpm());
        let at = g.beat_at(64.0 * beat);
        assert!(
            (at - at.round()).abs() * beat < 0.008,
            "{bpm} BPM : décalage de {:.1} ms",
            (at - at.round()) * beat * 1e3
        );
        assert_eq!((at.round() as i64).rem_euclid(4), 0, "{bpm} BPM : premier temps faux");
    }
}

/// Batteur humain : le tempo passe progressivement de 118 à 126.
#[test]
fn drifting_tempo_gets_a_flexible_grid() {
    let sr = 44_100;
    let n = sr as usize * 90;
    let mut x = vec![[0.0f32; 2]; n];
    let (kick, clap) = (drum(0, sr as f32), drum(2, sr as f32));
    let mut truth = vec![];
    let (mut t, mut i) = (0.2f64, 0);
    while t < 89.0 {
        truth.push(t);
        let p = (t * sr as f64) as usize;
        for (s, g) in [(&kick, 0.8), (&clap, if i % 2 == 1 { 0.4 } else { 0.0 })] {
            for (k, f) in s.iter().enumerate() {
                if p + k < n {
                    x[p + k][0] += f[0] * g;
                    x[p + k][1] += f[1] * g;
                }
            }
        }
        t += 60.0 / (118.0 + 8.0 * t / 90.0);
        i += 1;
    }
    let g = run(&x, sr).analysis.grid.unwrap();
    assert!(g.is_flexible());
    let mut worst = 0.0f64;
    for t in &truth[8..truth.len() - 8] {
        let b = g.beat_at(*t);
        worst = worst.max((b - b.round()).abs() * 60_000.0 / g.bpm_at(*t));
    }
    assert!(worst < 25.0, "écart maximal {worst:.1} ms");
}

fn chord(freqs: &[f64], secs: f64, sr: u32, out: &mut Vec<Frame>) {
    let n = (secs * sr as f64) as usize;
    let t0 = out.len();
    for i in 0..n {
        let t = (t0 + i) as f64 / sr as f64;
        let env = (1.0 - (i as f64 / n as f64)).powf(0.5) * (i as f64 / 400.0).min(1.0);
        let v: f64 = freqs
            .iter()
            .map(|f| {
                [1.0, 0.45, 0.25, 0.12]
                    .iter()
                    .enumerate()
                    .map(|(h, a)| a * (std::f64::consts::TAU * f * (h + 1) as f64 * t).sin())
                    .sum::<f64>()
            })
            .sum();
        let v = (v * env * 0.09) as f32;
        out.push([v, v]);
    }
}

#[test]
fn key_is_found_for_all_24_keys() {
    let sr = 44_100;
    let hz = |semi: i32| 220.0 * 2f64.powf(semi as f64 / 12.0);
    let mut wrong = vec![];
    for pc in 0..12 {
        for minor in [false, true] {
            // Cadence I–IV–V–I (ou i–iv–V–i), basse doublée.
            let root = (pc + 3) % 12 - 9 + 12; // La = 0
            let third = if minor { 3 } else { 4 };
            let tri = |r: i32, t: i32| vec![hz(r - 24), hz(r - 12), hz(r - 12 + t), hz(r - 5)];
            let mut x = vec![];
            for _ in 0..4 {
                chord(&tri(root, third), 1.0, sr, &mut x);
                chord(&tri(root + 5, third), 1.0, sr, &mut x);
                chord(&tri(root + 7, 4), 1.0, sr, &mut x);
                chord(&tri(root, third), 1.0, sr, &mut x);
            }
            let k =
                opendeck_analyzer::key::analyze(&x.iter().map(|f| f[0]).collect::<Vec<_>>(), sr, &|| false).unwrap();
            let want = Key::new(((root + 9).rem_euclid(12)) as u8, minor);
            if k.key != want {
                wrong.push(format!("{} lu {}", want.classical(), k.key.classical()));
            }
            assert!(k.tuning_cents.abs() < 6.0, "{}", k.tuning_cents);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Morceau structuré : 16 mesures d'intro (charleston), 32 de drop, 16 de break, 32 de drop, 16 d'outro.
fn arranged(bpm: f64, sr: u32) -> Vec<Frame> {
    let bar = 240.0 / bpm;
    let full = groove(bpm, bar * 112.0, sr, 0.0, Some(&[110.0, 220.0, 277.2, 329.6]));
    let mut hp = [0.0f32; 2];
    let mut prev = [0.0f32; 2];
    full.iter()
        .enumerate()
        .map(|(i, f)| {
            let b = i as f64 / sr as f64 / bar;
            let y: Frame = std::array::from_fn(|c| {
                hp[c] = 0.93 * (hp[c] + f[c] - prev[c]);
                prev[c] = f[c];
                hp[c]
            });
            match b {
                b if b < 16.0 => y.map(|v| v * 0.6),
                b if (48.0..64.0).contains(&b) => y.map(|v| v * 0.7),
                b if b >= 96.0 => y.map(|v| v * 0.5),
                _ => *f,
            }
        })
        .collect()
}

#[test]
fn sections_drops_and_silence() {
    let sr = 44_100;
    let mut x = vec![[0.0f32; 2]; sr as usize];
    x.extend(arranged(126.0, sr));
    x.extend(vec![[0.0f32; 2]; sr as usize * 2]);
    let t = Instant::now();
    let a = run(&x, sr).analysis;
    println!("analyse de {:.0} s en {:.2} s", a.duration, t.elapsed().as_secs_f64());
    assert!(
        (a.silence.head - 1.0).abs() < 0.03 && (a.silence.tail - (a.duration - 2.0)).abs() < 0.6,
        "{:?}",
        a.silence
    );
    let bar = 240.0 / 126.0;
    let kinds: Vec<_> = a.sections.iter().map(|s| (s.kind, ((s.start - 1.0) / bar).round() as i32, s.bars)).collect();
    let drops: Vec<i32> = kinds.iter().filter(|k| k.0 == SectionKind::Drop).map(|k| k.1).collect();
    assert_eq!(drops, vec![16, 64], "{kinds:?}");
    assert_eq!(kinds[0].0, SectionKind::Intro, "{kinds:?}");
    assert!(kinds.iter().any(|k| k.0 == SectionKind::Break && k.1 == 48), "{kinds:?}");
    assert_eq!(kinds.last().unwrap().0, SectionKind::Outro, "{kinds:?}");
}

#[test]
fn descriptors_rank_tracks_sensibly() {
    let sr = 44_100;
    let hard = run(&groove(150.0, 40.0, sr, 0.0, Some(&[110.0, 220.0])), sr).analysis;
    let mut soft = vec![];
    for _ in 0..10 {
        chord(&[110.0, 164.8, 220.0], 4.0, sr, &mut soft);
    }
    soft.iter_mut().flatten().for_each(|v| *v *= 0.2);
    let soft = run(&soft, sr).analysis;
    assert!(hard.descriptors.energy > soft.descriptors.energy + 2, "{:?} / {:?}", hard.descriptors, soft.descriptors);
    assert!(
        hard.descriptors.danceability > soft.descriptors.danceability + 20,
        "{:?} / {:?}",
        hard.descriptors,
        soft.descriptors
    );
    assert!(hard.auto_gain_db < 0.01 + soft.auto_gain_db);
}

fn melody(seed: u32, secs: f64, sr: u32) -> Vec<Frame> {
    let mut r = Rng::new(seed);
    let mut x = groove(120.0, secs, sr, 0.0, None);
    let mut m = vec![];
    while m.len() < x.len() {
        let f = 220.0 * 2f64.powf(((r.bipolar() * 12.0) as i32) as f64 / 12.0);
        chord(&[f, f * 1.5], 0.35, sr, &mut m);
    }
    for (a, b) in x.iter_mut().zip(&m) {
        a[0] = (a[0] * 0.5 + b[0] * 2.0).clamp(-1.0, 1.0);
        a[1] = (a[1] * 0.5 + b[1] * 2.0).clamp(-1.0, 1.0);
    }
    x
}

#[test]
fn fingerprint_survives_gain_noise_shift_and_rate() {
    let mono = |f: &[Frame]| f.iter().map(|x| (x[0] + x[1]) * 0.5).collect::<Vec<f32>>();
    let a = melody(1, 40.0, 44_100);
    let fa = fingerprint::compute(&mono(&a), 44_100);
    let mut r = Rng::new(7);
    let noisy: Vec<Frame> =
        a.iter().skip(26_000).map(|f| [f[0] * 0.4 + r.bipolar() * 0.004, f[1] * 0.4 + r.bipolar() * 0.004]).collect();
    let same = fingerprint::similarity(&fa, &fingerprint::compute(&mono(&noisy), 44_100));
    let resampled = fingerprint::similarity(&fa, &fingerprint::compute(&mono(&melody(1, 40.0, 48_000)), 48_000));
    let other = fingerprint::similarity(&fa, &fingerprint::compute(&mono(&melody(2, 40.0, 44_100)), 44_100));
    assert!(same > 0.8 && resampled > 0.8 && other < 0.7, "{same} {resampled} {other}");
    assert_eq!(fingerprint::from_bytes(&fingerprint::to_bytes(&fa)), fa);
}

#[test]
fn silence_noise_and_cancellation_are_handled() {
    let sr = 44_100;
    let a = run(&vec![[0.0; 2]; sr as usize * 10], sr).analysis;
    assert!(a.bpm.is_none() && a.key.is_none() && a.lufs.is_none());
    let mut r = Rng::new(3);
    let noise: Vec<Frame> = (0..sr as usize * 20).map(|_| [r.bipolar(), r.bipolar()]).collect();
    let n = run(&noise, sr).analysis;
    assert!(n.bpm_confidence < 0.3, "{}", n.bpm_confidence);
    let nan = vec![[f32::NAN, f32::INFINITY]; sr as usize * 3];
    let _ = analyze(&nan, sr, &Options::default(), &AtomicBool::new(false), &|_| {});
    assert!(matches!(
        analyze(&[[0.0; 2]; 10], sr, &Options::default(), &AtomicBool::new(false), &|_| {}),
        Err(AnalyzeError::TooShort)
    ));
    let c = AtomicBool::new(false);
    let r = analyze(&noise, sr, &Options::default(), &c, &|p| {
        if p > 0.1 {
            c.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(r, Err(AnalyzeError::Cancelled)));
}
