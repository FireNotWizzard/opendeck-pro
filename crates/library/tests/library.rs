//! Tests de la bibliothèque sur de vrais fichiers audio de synthèse.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use opendeck_analyzer::{Options, analyze};
use opendeck_engine::Frame;
use opendeck_engine::encode::{AudioFormat, encode_file};
use opendeck_engine::grid::{Anchor, BeatGrid};
use opendeck_engine::synth::{groove, write_wav};
use opendeck_library::duplicates::Match;
use opendeck_library::interop::{TracklistFormat, TracklistRow, m3u, rekordbox, serato, tracklist, traktor, usb};
use opendeck_library::organize::{DEFAULT_TEMPLATE, Skip};
use opendeck_library::smart::Rule;
use opendeck_library::tags::{self, TagEdit};
use opendeck_library::*;

const SR: u32 = 44_100;
static GO: AtomicBool = AtomicBool::new(false);

fn wav(dir: &Path, name: &str, bpm: f64, secs: f64) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join(name);
    write_wav(&p, SR, &groove(bpm, secs, SR, 0.0, Some(&[220.0, 277.2, 329.6]))).unwrap();
    p
}

fn tagged(dir: &Path, name: &str, artist: &str, title: &str, genre: &str, year: Option<i32>) -> PathBuf {
    // Durées différentes pour que les tailles le soient aussi.
    let p = wav(dir, name, 120.0, 0.6 + (name.len() % 17) as f64 * 0.01);
    let s = |v: &str| Some(v.to_string());
    tags::write(&p, &TagEdit { artist: s(artist), title: s(title), genre: s(genre), year, ..Default::default() })
        .unwrap();
    p
}

fn text(q: &str) -> Query {
    Query { text: q.into(), ..Default::default() }
}

fn rule(json: &str) -> Rule {
    serde_json::from_str(json).unwrap()
}

fn titles(p: &Page) -> Vec<&str> {
    p.tracks.iter().map(|t| t.title.as_str()).collect()
}

#[test]
fn import_search_and_hostile_input() {
    let d = tempfile::tempdir().unwrap();
    let music = d.path().join("m");
    tagged(&music, "a.wav", "Beyoncé", "Déjà Vu", "R&B", Some(2006));
    tagged(&music, "b.wav", "Robert'); DROP TABLE tracks;--", "<script>alert(1)</script>", "House", None);
    tagged(&music, "c.wav", "Daft Punk", "Around the World", "House", Some(1997));
    std::fs::write(
        music.join("virus.mp3"),
        b"MZ\x90\x00 ceci n'est pas un mp3, vraiment pas du tout, il fait plus de 64 octets",
    )
    .unwrap();
    std::fs::write(music.join("notes.txt"), b"rien").unwrap();
    let l = Library::open(&d.path().join("db/lib.db")).unwrap();
    let r = l.import(std::slice::from_ref(&music), "local", &GO, &|_, _| {}).unwrap();
    assert_eq!((r.added.len(), r.rejected_count), (3, 1), "{:?}", r.rejected);
    assert_eq!(l.import(std::slice::from_ref(&music), "local", &GO, &|_, _| {}).unwrap().unchanged, 3);
    assert_eq!(l.search(&text("beyonce deja")).unwrap().total, 1, "accents ignorés");
    assert_eq!(l.search(&text("daf wor")).unwrap().total, 1, "préfixes");
    // Aucune saisie ne doit casser la requête ni la base.
    for q in [
        "\"",
        "' OR 1=1 --",
        "a* OR b*",
        "NEAR(",
        "title:x",
        "^",
        "* * *",
        "\\",
        "%_%",
        "#",
        "#'; DROP TABLE tags;--",
        "é\u{0}x",
        "AND OR NOT",
    ] {
        l.search(&text(q)).unwrap_or_else(|e| panic!("{q:?} : {e}"));
    }
    assert_eq!(l.stats().unwrap().tracks, 3);
    assert_eq!(l.search(&text("drop table")).unwrap().total, 1);
    let t = &l.search(&text("alert")).unwrap().tracks[0];
    assert_eq!(t.title, "<script>alert(1)</script>", "stocké tel quel, échappé par l'affichage");

    // Étiquettes, tri et pagination.
    let ids: Vec<i64> = l.all_ids().unwrap();
    l.update_track(
        ids[0],
        &TrackPatch {
            tags: Some(vec!["#Peak Time".into(), "vocal".into(), "vocal".into()]),
            rating: Some(9),
            color: Some("red;}".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let t = l.track(ids[0]).unwrap();
    assert_eq!((t.tags.len(), t.rating, t.color.as_str()), (2, 5, ""));
    assert_eq!(l.search(&text("#vocal")).unwrap().total, 1);
    let p = l.search(&Query { sort: SortKey::Year, desc: true, limit: 2, ..Default::default() }).unwrap();
    assert_eq!((p.total, p.tracks.len(), p.tracks[0].year), (3, 2, Some(2006)));
    assert!(l.update_track(ids[0], &TrackPatch { key: Some("X9".into()), ..Default::default() }).is_err());
    assert!(l.check_integrity().unwrap().is_empty());
}

#[test]
fn smart_crates_with_nested_rules() {
    let l = Library::in_memory().unwrap();
    let d = tempfile::tempdir().unwrap();
    let rows = [
        ("A", "House", 124.0, "8A", 2020, 5),
        ("B", "House", 126.0, "9A", 2021, 3),
        ("C", "Techno", 132.0, "8B", 2019, 4),
        ("D", "House", 128.0, "2B", 2022, 0),
        ("E", "Drum & Bass", 174.0, "3A", 2018, 5),
    ];
    for (i, (t, g, bpm, key, year, stars)) in rows.iter().enumerate() {
        let p = tagged(d.path(), &format!("{}{t}.wav", "x".repeat(i)), "Art", t, g, Some(*year));
        let id = l.add_file(&p, "local").unwrap().id();
        l.update_track(id, &TrackPatch { key: Some(key.to_string()), rating: Some(*stars), ..Default::default() })
            .unwrap();
        l.set_grid(id, &BeatGrid::constant(0.0, *bpm), false).unwrap();
    }
    let run = |json: &str| {
        let mut v: Vec<String> = l
            .search(&Query { rule: Some(rule(json)), ..Default::default() })
            .unwrap()
            .tracks
            .into_iter()
            .map(|t| t.title)
            .collect();
        v.sort();
        v.concat()
    };
    assert_eq!(run(r#"{"type":"cond","field":"genre","op":"is","value":"house"}"#), "ABD");
    assert_eq!(run(r#"{"type":"cond","field":"bpm","op":"between","value":130,"value2":"125"}"#), "BD");
    assert_eq!(run(r#"{"type":"cond","field":"key","op":"compatible","value":"8A"}"#), "ABC");
    assert_eq!(run(r#"{"type":"cond","field":"key","op":"compatible","value":"Am","value2":"boost"}"#), "ABCE");
    assert_eq!(run(r#"{"type":"cond","field":"playedDays","op":"isEmpty"}"#), "ABCDE");
    let nested = r#"{"type":"group","join":"and","rules":[
        {"type":"group","join":"or","rules":[
            {"type":"cond","field":"genre","op":"contains","value":"hou"},
            {"type":"cond","field":"genre","op":"is","value":"Techno"}]},
        {"type":"cond","field":"rating","op":"gte","value":3},
        {"type":"group","join":"not","rules":[{"type":"cond","field":"year","op":"lt","value":2020}]}]}"#;
    assert_eq!(run(nested), "AB");
    let id = l.create_crate("Chauffe", None, Some(&rule(nested))).unwrap();
    assert_eq!(l.crates().unwrap()[0].count, 2);
    assert_eq!(l.search(&Query { crate_id: Some(id), ..Default::default() }).unwrap().total, 2);
    assert!(l.crate_add(id, &[1]).is_err(), "une crate intelligente ne se remplit pas à la main");
    // Jokers LIKE et injections neutralisés, valeurs absurdes refusées.
    for (v, n) in [("%", 0), ("_", 0), ("' OR '1'='1", 0), ("\\", 0)] {
        let r = Rule::Cond {
            field: smart::Field::Genre,
            op: smart::Op::Contains,
            value: Some(smart::Operand::Text(v.into())),
            value2: None,
        };
        assert_eq!(l.count_rule(&r).unwrap(), n, "{v}");
    }
    assert!(serde_json::from_str::<Rule>(r#"{"type":"cond","field":"1=1; DROP","op":"is","value":1}"#).is_err());
    assert!(
        l.create_crate("x", None, Some(&rule(r#"{"type":"cond","field":"bpm","op":"gt","value":"abc"}"#))).is_err()
    );
    let mut deep = rule(r#"{"type":"cond","field":"bpm","op":"gt","value":1}"#);
    for _ in 0..12 {
        deep = Rule::Group { join: smart::Join::Not, rules: vec![deep] };
    }
    assert!(l.count_rule(&deep).is_err());
}

#[test]
fn crate_tree_order_and_history() {
    let d = tempfile::tempdir().unwrap();
    let l = Library::in_memory().unwrap();
    let ids: Vec<i64> = (0..4)
        .map(|i| {
            l.add_file(
                &tagged(d.path(), &format!("{}.wav", "t".repeat(i + 1)), "A", &format!("T{i}"), "X", None),
                "local",
            )
            .unwrap()
            .id()
        })
        .collect();
    let root = l.create_crate("Soirées", None, None).unwrap();
    let sub = l.create_crate("Mariage", Some(root), None).unwrap();
    l.crate_add(sub, &ids).unwrap();
    l.crate_add(sub, &[ids[0], 9_999]).unwrap();
    l.crate_reorder(sub, &[ids[3], ids[1], ids[0], ids[2]]).unwrap();
    let q = Query { crate_id: Some(sub), sort: SortKey::Position, ..Default::default() };
    assert_eq!(titles(&l.search(&q).unwrap()), ["T3", "T1", "T0", "T2"]);
    assert_eq!(l.search(&Query { crate_id: Some(root), recursive: true, ..Default::default() }).unwrap().total, 4);
    assert!(l.move_crate(root, Some(sub), 0).is_err(), "pas de cycle");
    let s = l.start_session("Test").unwrap();
    l.start_session("Vide").unwrap();
    l.log_play(s, ids[0], 0).unwrap();
    l.log_play(s, ids[1], 1).unwrap();
    l.prune_sessions(10).unwrap();
    assert_eq!((l.sessions().unwrap().len(), l.plays(s).unwrap().len()), (1, 2));
    assert_eq!(l.track(ids[0]).unwrap().play_count, 1);
    // Supprimer un morceau garde la trace de sa lecture ; supprimer la racine emporte ses enfants.
    l.remove_tracks(&[ids[0]]).unwrap();
    assert_eq!(l.plays(s).unwrap()[0].title, "T0");
    assert!(d.path().join("t.wav").exists(), "le fichier n'est jamais effacé");
    l.delete_crate(root).unwrap();
    assert!(l.crates().unwrap().is_empty());
    assert!(l.check_integrity().unwrap().is_empty());
}

#[test]
fn organize_preview_apply_undo_and_recovery() {
    let d = tempfile::tempdir().unwrap();
    let (src, root) = (d.path().join("vrac"), d.path().join("Musique"));
    std::fs::create_dir_all(&root).unwrap();
    let l = Library::open(&d.path().join("l.db")).unwrap();
    let files = [
        tagged(&src, "1.wav", "Daft Punk", "One More Time", "House", Some(2000)),
        tagged(&src.join("sous"), "22.wav", "Daft Punk", "One More Time", "House", Some(2000)),
        tagged(&src, "333.wav", "../../../../etc", "../passwd", "..", None),
        tagged(&src, "4444.wav", "AC/DC", "CON", "Rock\\..\\..", Some(1980)),
        tagged(&src, "55555.wav", "", "x\0y:*?\"<>|", "", None),
    ];
    let ids: Vec<i64> = files.iter().map(|f| l.add_file(f, "local").unwrap().id()).collect();
    let plan = l.organize_preview(&ids, &root, DEFAULT_TEMPLATE).unwrap();
    let real = dunce::canonicalize(&root).unwrap();
    assert!(files.iter().all(|f| f.exists()), "l'aperçu ne touche à rien");
    for m in &plan {
        assert!(Path::new(&m.to).starts_with(&real), "{}", m.to);
        assert!(!Path::new(&m.to).components().any(|c| c == std::path::Component::ParentDir), "{}", m.to);
        assert_eq!(Path::new(&m.to).strip_prefix(&real).unwrap().components().count(), 3, "{}", m.to);
    }
    assert!(Path::new(&plan[0].to).ends_with("House/2000/Daft Punk - One More Time.wav"), "{}", plan[0].to);
    assert!(!plan[0].to.starts_with(r"\\"), "préfixe Windows illisible ailleurs : {}", plan[0].to);
    assert!(plan[1].renamed && plan[1].to.ends_with("One More Time (2).wav"));
    let r = l.organize_apply(&plan, &root, &|_, _| {}).unwrap();
    assert_eq!((r.done, r.failed.len()), (5, 0), "{:?}", r.failed);
    assert!(files.iter().all(|f| !f.exists()) && plan.iter().all(|m| Path::new(&m.to).exists()));
    assert_eq!(l.track(ids[0]).unwrap().path, plan[0].to);
    let again = l.organize_preview(&ids[..1], &root, DEFAULT_TEMPLATE).unwrap();
    assert_eq!(again[0].skip, Some(Skip::AlreadyInPlace));
    // Un aperçu falsifié est refusé.
    let mut forged = plan.clone();
    forged[0].from = "/etc/hostname".into();
    assert!(l.organize_apply(&forged, &root, &|_, _| {}).is_err());
    let mut forged = l.organize_preview(&ids[..1], &root, "{titre}").unwrap();
    forged[0].to = d.path().join("dehors.wav").to_string_lossy().into_owned();
    assert!(l.organize_apply(&forged, &root, &|_, _| {}).is_err());
    let u = l.organize_undo(r.batch).unwrap();
    assert_eq!((u.done, u.failed.len()), (5, 0), "{:?}", u.failed);
    assert!(files.iter().all(|f| f.exists()));
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "dossiers vides nettoyés");
    assert_eq!(l.track(ids[1]).unwrap().path, std::path::absolute(&files[1]).unwrap().to_string_lossy());
    for bad in ["", "{inconnu}", "{genre"] {
        assert!(l.organize_preview(&ids, &root, bad).is_err());
    }
}

#[test]
fn duplicates_exact_and_reencoded() {
    let d = tempfile::tempdir().unwrap();
    let l = Library::in_memory().unwrap();
    // Mélodie distincte par morceau : l'empreinte doit porter sur l'enregistrement, pas sur le kick.
    let song = |seed: u32| -> Vec<Frame> {
        let mut r = opendeck_engine::synth::Rng::new(seed);
        let mut out = vec![];
        for _ in 0..80 {
            let f = 200.0 * 2f32.powf((r.bipolar() * 14.0).round() / 12.0);
            for i in 0..SR / 4 {
                let t = i as f32 / SR as f32;
                let v = ((std::f32::consts::TAU * f * t).sin() + 0.4 * (std::f32::consts::TAU * f * 2.0 * t).sin())
                    * 0.3
                    * (-3.0 * t).exp();
                out.push([v, v]);
            }
        }
        out
    };
    let a = song(1);
    write_wav(&d.path().join("a.wav"), SR, &a).unwrap();
    std::fs::copy(d.path().join("a.wav"), d.path().join("copie.wav")).unwrap();
    encode_file(&d.path().join("a.ogg"), AudioFormat::Ogg, SR, &a).unwrap();
    write_wav(&d.path().join("b.wav"), SR, &song(2)).unwrap();
    let mut ids = vec![];
    for n in ["a.wav", "copie.wav", "a.ogg", "b.wav"] {
        let p = d.path().join(n);
        let id = l.add_file(&p, "local").unwrap().id();
        let f = opendeck_engine::decode::decode_all(&p, SR, &GO).unwrap();
        l.save_analysis(id, &analyze(&f, SR, &Options::default(), &GO, &|_| {}).unwrap()).unwrap();
        ids.push(id);
    }
    let g = l.duplicates(&GO, &|_| {}).unwrap();
    assert_eq!(g.len(), 2, "{:?}", g.iter().map(|g| (g.kind, g.tracks.len())).collect::<Vec<_>>());
    let exact = g.iter().find(|g| g.kind == Match::Identical).unwrap();
    assert_eq!(exact.tracks.len(), 2);
    let same = g.iter().find(|g| g.kind == Match::SameRecording).unwrap();
    assert!(same.tracks.iter().any(|t| t.id == ids[2]) && !same.tracks.iter().any(|t| t.id == ids[3]));
    assert_eq!(l.track(same.keep).unwrap().codec, "wav", "la version sans perte est conseillée");
    // Fusion : crates et repères suivent le morceau gardé.
    let c = l.create_crate("C", None, None).unwrap();
    l.crate_add(c, &[ids[1]]).unwrap();
    l.set_cue(
        ids[1],
        &Cue { kind: CueKind::Hot, idx: 0, sec: 3.0, loop_sec: 0.0, name: "Drop".into(), color: "#FF0000".into() },
    )
    .unwrap();
    l.merge_duplicates(ids[0], &[ids[1], ids[0]]).unwrap();
    assert_eq!(l.cues(ids[0]).unwrap()[0].name, "Drop");
    assert_eq!(l.search(&Query { crate_id: Some(c), ..Default::default() }).unwrap().tracks[0].id, ids[0]);
    assert!(l.track(ids[1]).is_err() && d.path().join("copie.wav").exists());
}

#[test]
fn user_corrections_survive_reanalysis() {
    let d = tempfile::tempdir().unwrap();
    let l = Library::in_memory().unwrap();
    let p = wav(d.path(), "x.wav", 126.0, 30.0);
    let id = l.add_file(&p, "local").unwrap().id();
    let f = opendeck_engine::decode::decode_all(&p, SR, &GO).unwrap();
    let o = analyze(&f, SR, &Options::default(), &GO, &|_| {}).unwrap();
    l.save_analysis(id, &o).unwrap();
    let t = l.track(id).unwrap();
    assert!((t.bpm.unwrap() - 126.0).abs() < 0.05 && t.analyzed && t.key.is_some());
    assert!(l.unanalyzed().unwrap().is_empty());
    assert!(l.waveform(id, true).unwrap().unwrap().len() < l.waveform(id, false).unwrap().unwrap().len());
    l.set_grid(id, &BeatGrid::constant(0.1, 63.0), true).unwrap();
    l.update_track(id, &TrackPatch { key: Some("5B".into()), ..Default::default() }).unwrap();
    l.save_analysis(id, &o).unwrap();
    let t = l.track(id).unwrap();
    assert_eq!((t.bpm, t.camelot.as_deref()), (Some(63.0), Some("5B")));
    l.unlock_analysis(id).unwrap();
    l.save_analysis(id, &o).unwrap();
    assert!((l.track(id).unwrap().bpm.unwrap() - 126.0).abs() < 0.05);
}

#[test]
fn rekordbox_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let a = Library::in_memory().unwrap();
    // Windows interdit les guillemets dans un nom de fichier.
    let name = if cfg!(windows) { "Été & 'co' #1.wav" } else { "Été & \"co\" #1.wav" };
    let p = tagged(d.path(), name, "A & <B>", "Titre 'x'", "House", Some(2011));
    let id = a.add_file(&p, "local").unwrap().id();
    a.update_track(
        id,
        &TrackPatch {
            rating: Some(4),
            key: Some("8A".into()),
            comment: Some("]]> &amp; ok".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let g = BeatGrid::new(vec![
        Anchor { pos: 0.12, beat: 1.0, bpm: 125.0 },
        Anchor { pos: 0.12 + 16.0 * 0.48, beat: 17.0, bpm: 127.5 },
    ])
    .unwrap();
    a.set_grid(id, &g, true).unwrap();
    let cues = [
        Cue { kind: CueKind::Hot, idx: 0, sec: 1.5, loop_sec: 0.0, name: "Intro".into(), color: "#28e214".into() },
        Cue { kind: CueKind::Hot, idx: 3, sec: 4.0, loop_sec: 1.92, name: "Boucle <1>".into(), color: String::new() },
        Cue { kind: CueKind::Memory, idx: 0, sec: 9.0, loop_sec: 0.0, name: String::new(), color: String::new() },
    ];
    for c in &cues {
        a.set_cue(id, c).unwrap();
    }
    let x = d.path().join("export.xml");
    rekordbox::write(&a, &x, &[a.track(id).unwrap()], &[("Ma <liste>".into(), vec![id])], &|t| PathBuf::from(&t.path))
        .unwrap();
    let b = Library::in_memory().unwrap();
    let r = b.import_foreign(&rekordbox::read(&x).unwrap(), "rekordbox").unwrap();
    assert_eq!((r.tracks, r.cues, r.grids, r.crates, r.missing), (1, 3, 1, 1, 0));
    let t = &b.search(&Query { crate_id: Some(b.crates().unwrap()[0].id), ..Default::default() }).unwrap().tracks[0];
    assert_eq!(
        (t.title.as_str(), t.artist.as_str(), t.rating, t.camelot.as_deref()),
        ("Titre 'x'", "A & <B>", 4, Some("8A"))
    );
    assert_eq!(b.crates().unwrap()[0].name, "Ma <liste>");
    assert_eq!(b.cues(t.id).unwrap(), a.cues(id).unwrap());
    let (ga, gb) = (a.grid(id).unwrap().unwrap(), b.grid(t.id).unwrap().unwrap());
    for s in [0.5, 5.0, 12.0] {
        let e = (ga.beat_at(s) - gb.beat_at(s)).rem_euclid(4.0);
        assert!(!(0.01..=3.99).contains(&e), "grille décalée de {e} temps");
    }
    for junk in ["", "<html></html>", "<DJ_PLAYLISTS><COLLECTION><TRACK", "\u{0}\u{1}"] {
        std::fs::write(&x, junk).unwrap();
        assert!(rekordbox::read(&x).map(|l| l.tracks.len()).unwrap_or(0) == 0);
    }
}

#[test]
fn traktor_serato_and_m3u() {
    let d = tempfile::tempdir().unwrap();
    let dir = dunce::canonicalize(d.path()).unwrap();
    let p = tagged(&dir, "son.wav", "A", "B", "", None);
    // Traktor sépare le volume, vide sous Linux et `C:` sous Windows, du reste du chemin.
    let flat = dir.to_string_lossy().replace('\\', "/");
    let (vol, rest) = flat.split_once('/').unwrap();
    let tdir = rest.split('/').map(|s| format!("/:{s}")).collect::<String>();
    let nml = format!(
        r#"<?xml version="1.0"?><NML VERSION="19"><COLLECTION ENTRIES="1"><ENTRY TITLE="Le Son" ARTIST="Moi &amp; toi"><LOCATION DIR="{tdir}/:" FILE="son.wav" VOLUME="{vol}"></LOCATION>
        <INFO GENRE="Techno" RANKING="204" RELEASE_DATE="2015/1/1"></INFO><TEMPO BPM="130.000"></TEMPO><MUSICAL_KEY VALUE="21"></MUSICAL_KEY>
        <CUE_V2 NAME="AutoGrid" TYPE="4" START="125.0" LEN="0" HOTCUE="0"></CUE_V2><CUE_V2 NAME="Drop" TYPE="0" START="2000.5" LEN="0" HOTCUE="1"></CUE_V2>
        <CUE_V2 NAME="n.n." TYPE="5" START="300" LEN="150" HOTCUE="2"></CUE_V2></ENTRY></COLLECTION>
        <PLAYLISTS><NODE TYPE="FOLDER" NAME="$ROOT"><SUBNODES><NODE TYPE="FOLDER" NAME="Club"><SUBNODES><NODE TYPE="PLAYLIST" NAME="Peak"><PLAYLIST><ENTRY>
        <PRIMARYKEY TYPE="TRACK" KEY="{vol}{tdir}/:son.wav"></PRIMARYKEY></ENTRY></PLAYLIST></NODE></SUBNODES></NODE></SUBNODES></NODE></PLAYLISTS></NML>"#
    );
    let n = dir.join("collection.nml");
    std::fs::write(&n, nml).unwrap();
    let l = Library::in_memory().unwrap();
    let r = l.import_foreign(&traktor::read(&n).unwrap(), "traktor").unwrap();
    assert_eq!((r.tracks, r.cues, r.grids, r.missing), (1, 3, 1, 0));
    let t = &l.search(&text("son")).unwrap().tracks[0];
    assert_eq!(
        (t.genre.as_str(), t.rating, t.year, t.bpm, t.camelot.as_deref()),
        ("Techno", 4, Some(2015), Some(130.0), Some("8A"))
    );
    assert!((l.grid(t.id).unwrap().unwrap().beat_at(0.125)).abs() < 1e-9);
    let tree: Vec<_> = l.crates().unwrap().into_iter().map(|c| (c.name, c.parent_id.is_some(), c.count)).collect();
    assert!(tree.contains(&("Club".into(), false, 0)) && tree.contains(&("Peak".into(), true, 1)), "{tree:?}");

    // Serato : crate binaire construite octet par octet.
    let u16be = |s: &str| s.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
    let tlv = |k: &[u8], v: &[u8]| [k, &(v.len() as u32).to_be_bytes(), v].concat();
    let rel = p.strip_prefix(&dir).unwrap().to_string_lossy().into_owned();
    let body =
        [tlv(b"vrsn", &u16be("1.0/Serato ScratchLive Crate")), tlv(b"otrk", &tlv(b"ptrk", &u16be(&rel)))].concat();
    let s = dir.join("_Serato_");
    std::fs::create_dir_all(s.join("Subcrates")).unwrap();
    std::fs::write(s.join("Subcrates/Été%%Plage.crate"), &body).unwrap();
    let f = serato::read_library(&s).unwrap();
    assert_eq!(
        (f.lists[0].folders.clone(), f.lists[0].name.as_str(), f.lists[0].paths.clone()),
        (vec!["Été".to_string()], "Plage", vec![p.clone()])
    );
    for cut in 0..body.len() {
        std::fs::write(s.join("x.crate"), &body[..cut]).unwrap();
        let _ = serato::read_crate(&s.join("x.crate"), &dir);
    }
    // Markers2 : un cue bleu et une boucle.
    let entry = |n: &str, v: &[u8]| [n.as_bytes(), &[0], &(v.len() as u32).to_be_bytes(), v].concat();
    let cue = [&[0u8, 2][..], &12_345u32.to_be_bytes(), &[0, 0, 0, 0xCC, 0, 0], b"Voix\0"].concat();
    let lp = [
        &[0u8, 1][..],
        &1_000u32.to_be_bytes(),
        &3_000u32.to_be_bytes(),
        &[0xFF; 4],
        &[0, 0xAA, 0xE1, 0xFF, 0, 0],
        b"L\0",
    ]
    .concat();
    let raw = [&[1u8, 1][..], &entry("COLOR", &[0, 1, 2, 3]), &entry("CUE", &cue), &entry("LOOP", &lp), &[0]].concat();
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD_NO_PAD.encode(&raw);
    let data = [&[1u8, 1][..], b64.as_bytes(), &[0, 0]].concat();
    let c = serato::parse_markers2(&data);
    assert_eq!(c.len(), 2, "{c:?}");
    assert_eq!((c[0].idx, c[0].sec, c[0].color.as_str(), c[0].name.as_str()), (2, 12.345, "#0000cc", "Voix"));
    assert_eq!((c[1].kind, c[1].sec, c[1].loop_sec), (CueKind::Loop, 1.0, 2.0));
    for i in 0..data.len() {
        let _ = serato::parse_markers2(&data[..i]);
    }

    let m = dir.join("l.m3u8");
    m3u::write(&m, &[(t.clone(), p.clone())], Some(&dir)).unwrap();
    assert!(std::fs::read_to_string(&m).unwrap().contains("\nson.wav\n"));
    assert_eq!(m3u::read(&m).unwrap(), vec![p.clone()]);
    std::fs::write(&m, "\u{feff}#EXTM3U\r\nhttp://pirate/x.mp3\r\nson.wav\r\n").unwrap();
    assert_eq!(m3u::read(&m).unwrap(), vec![p]);
}

#[test]
fn usb_export_is_verified_and_incremental() {
    let d = tempfile::tempdir().unwrap();
    let l = Library::in_memory().unwrap();
    let key = d.path().join("usb");
    std::fs::create_dir_all(&key).unwrap();
    let ids: Vec<i64> = [("a.wav", "../../x", "T1"), ("bb.wav", "B", "T/2"), ("ccc.wav", "B", "T/2")]
        .iter()
        .map(|(n, a, t)| l.add_file(&tagged(d.path(), n, a, t, "G", None), "local").unwrap().id())
        .collect();
    let c = l.create_crate("Ma: soirée/1", None, None).unwrap();
    l.crate_add(c, &ids).unwrap();
    let r = l.export_usb(&key, &[c], &GO, &|_, _| {}).unwrap();
    assert_eq!((r.copied, r.reused, r.failed.len(), r.playlists), (3, 0, 0, 1), "{:?}", r.failed);
    assert!(usb::verify(&key, &GO).unwrap().is_empty());
    let list = std::fs::read_dir(key.join("OpenDeck/Playlists")).unwrap().next().unwrap().unwrap().path();
    let files = m3u::read(&list).unwrap();
    assert!(files.len() == 3 && files.iter().all(|f| f.is_file()), "{files:?}");
    let xml = rekordbox::read(&key.join("OpenDeck/rekordbox.xml")).unwrap();
    assert!(xml.tracks.len() == 3 && xml.tracks.iter().all(|t| t.path.is_file()));
    assert!(l.export_usb(&key, &[c], &GO, &|_, _| {}).unwrap().reused >= 2);
    // Un octet abîmé doit être détecté.
    let mut b = std::fs::read(&files[0]).unwrap();
    let n = b.len();
    b[n - 10] ^= 0xFF;
    std::fs::write(&files[0], b).unwrap();
    assert_eq!(usb::verify(&key, &GO).unwrap().len(), 1);
    std::fs::write(
        key.join("OpenDeck/opendeck-manifest.json"),
        r#"[{"path":"../../../etc/passwd","size":1,"sha256":"00"}]"#,
    )
    .unwrap();
    assert_eq!(usb::verify(&key, &GO).unwrap(), ["../../../etc/passwd"]);
}

#[test]
fn missing_files_are_relocated() {
    let d = tempfile::tempdir().unwrap();
    let l = Library::in_memory().unwrap();
    let (old, new) = (d.path().join("vieux"), d.path().join("nouveau/profond"));
    let a = tagged(&old, "a.wav", "A", "A", "", None);
    let b = tagged(&old, "bbbbbb.wav", "B", "B", "", None);
    let ids: Vec<i64> = [&a, &b].iter().map(|p| l.add_file(p, "local").unwrap().id()).collect();
    std::fs::create_dir_all(&new).unwrap();
    std::fs::rename(&a, new.join("a.wav")).unwrap();
    std::fs::rename(&b, new.join("renommé.wav")).unwrap();
    assert_eq!(l.check_missing().unwrap(), 2);
    let r = l.relocate(&[d.path().to_path_buf()], &GO).unwrap();
    assert_eq!(r.len(), 2);
    assert!(r.iter().any(|x| x.track_id == ids[0] && x.confidence == 1.0));
    let moves: Vec<_> = r.iter().map(|x| (x.track_id, PathBuf::from(&x.to))).collect();
    assert_eq!(l.apply_relocations(&moves).unwrap(), 2);
    assert_eq!(l.check_missing().unwrap(), 0);
}

#[test]
fn backups_rotate_and_open() {
    let d = tempfile::tempdir().unwrap();
    let db = d.path().join("lib.db");
    let l = Library::open(&db).unwrap();
    l.set_setting("theme", &"nuit").unwrap();
    let dir = d.path().join("sauvegardes");
    let mut last = PathBuf::new();
    for _ in 0..5 {
        last = l.backup(&dir, 3).unwrap();
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
    assert!(last.exists());
    assert_eq!(Library::open(&last).unwrap().setting::<String>("theme").unwrap().as_deref(), Some("nuit"));
    // Une base plus récente n'est pas ouverte, donc pas abîmée.
    let c = rusqlite::Connection::open(&last).unwrap();
    c.pragma_update(None, "user_version", 999).unwrap();
    drop(c);
    assert!(Library::open(&last).is_err());
    l.save_doc("fx", "Mon preset", r#"{"a":1}"#).unwrap();
    assert!(l.save_doc("fx", "cassé", "{").is_err());
    assert_eq!(l.docs("fx").unwrap().len(), 1);
}

#[test]
fn watched_folder_waits_for_the_copy_to_finish() {
    let d = tempfile::tempdir().unwrap();
    let dir = dunce::canonicalize(d.path()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let _w = watch::FolderWatcher::start(std::slice::from_ref(&dir), Duration::from_millis(300), move |f| {
        let _ = tx.send(f);
    })
    .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let full = std::fs::read(wav(tmp.path(), "s.wav", 120.0, 2.0)).unwrap();
    let t = Instant::now();
    use std::io::Write;
    let mut f = std::fs::File::create(dir.join("lent.wav")).unwrap();
    for c in full.chunks(full.len() / 6 + 1) {
        f.write_all(c).unwrap();
        f.flush().unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    let got = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(t.elapsed() > Duration::from_millis(550), "signalé avant la fin de la copie");
    assert_eq!(got, vec![(dir.join("lent.wav"), true)]);
    assert!(Library::in_memory().unwrap().add_file(&got[0].0, "watch").is_ok());
}

#[test]
fn tracklists_escape_their_format() {
    let rows = [
        TracklistRow {
            sec: Some(0.0),
            artist: "=HYPERLINK(\"http://x\")".into(),
            title: "a|b, \"c\"".into(),
            bpm: Some(128.0),
            key: Some("8A".into()),
            label: String::new(),
        },
        TracklistRow {
            sec: Some(3_725.0),
            artist: "<b>".into(),
            title: "T".into(),
            bpm: None,
            key: None,
            label: String::new(),
        },
    ];
    let csv = tracklist(&rows, "Mix", TracklistFormat::Csv).unwrap();
    assert!(csv.contains("\"'=HYPERLINK(\"\"http://x\"\")\"") && csv.contains("1:02:05"), "{csv}");
    let md = tracklist(&rows, "Mix", TracklistFormat::Markdown).unwrap();
    assert!(md.contains("a\\|b") && md.contains("&lt;b>"), "{md}");
    assert!(tracklist(&rows, "Mix", TracklistFormat::Txt).unwrap().contains("02. [1:02:05] <b> - T"));
    let j: serde_json::Value = serde_json::from_str(&tracklist(&rows, "Mix", TracklistFormat::Json).unwrap()).unwrap();
    assert_eq!(j["tracks"].as_array().unwrap().len(), 2);
}

#[test]
fn import_can_be_cancelled() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..5 {
        wav(d.path(), &format!("{i}.wav"), 120.0, 0.2);
    }
    let c = AtomicBool::new(true);
    let l = Library::in_memory().unwrap();
    assert!(matches!(l.import(&[d.path().to_path_buf()], "x", &c, &|_, _| {}), Err(LibError::Cancelled)));
    c.store(false, Ordering::Relaxed);
    assert_eq!(l.import(&[d.path().to_path_buf()], "x", &c, &|_, _| {}).unwrap().added.len(), 5);
}

/// Un MP4 commence par des octets nuls : il ne doit pas être pris pour un fichier abîmé.
#[test]
fn m4a_files_are_recognized() {
    let Some(ff) = opendeck_engine::decode::ffmpeg_path() else { return };
    let d = tempfile::tempdir().unwrap();
    let w = wav(d.path(), "a.wav", 120.0, 3.0);
    let out = d.path().join("b.m4a");
    let ok =
        std::process::Command::new(ff).args(["-v", "error", "-i"]).arg(&w).args(["-c:a", "aac"]).arg(&out).status();
    assert!(ok.unwrap().success());
    let l = Library::in_memory().unwrap();
    let r = l.import(&[out], "test", &GO, &|_, _| {}).unwrap();
    assert_eq!(r.added.len(), 1, "{:?}", r.rejected);
    assert!((l.track(r.added[0]).unwrap().duration - 3.0).abs() < 0.1);
}
