//! Imports VirtualDJ, Mixxx et Engine DJ, détection automatique et santé de la bibliothèque.
//!
//! Les bases sont construites ici d'après la structure publiée de chaque logiciel : aucune ne vient
//! d'une installation réelle.

use std::io::Write;
use std::path::{Path, PathBuf};

use opendeck_engine::synth::{groove, write_wav};
use opendeck_library::health::{FixField, Reason};
use opendeck_library::interop::detect::{Places, Software, detect};
use opendeck_library::interop::{engine_dj, mixxx, virtualdj};
use opendeck_library::tags::{self, TagEdit};
use opendeck_library::*;

const SR: u32 = 44_100;

fn wav(dir: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join(name);
    let secs = 0.5 + name.len() as f64 * 0.013;
    write_wav(&p, SR, &groove(120.0, secs, SR, 0.0, Some(&[220.0]))).unwrap();
    dunce::canonicalize(p).unwrap()
}

fn cue(l: &Library, id: i64, kind: CueKind, idx: u8) -> Cue {
    let all = l.cues(id).unwrap();
    all.iter()
        .find(|c| c.kind == kind && c.idx == idx)
        .unwrap_or_else(|| panic!("{kind:?} {idx} absent : {all:?}"))
        .clone()
}

#[test]
fn virtualdj_database_and_folders() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (wav(&d.path().join("m"), "Été & Co.wav"), wav(&d.path().join("m"), "b.wav"));
    let home = d.path().join("VirtualDJ");
    std::fs::create_dir_all(home.join("Folders/Soirées")).unwrap();
    std::fs::create_dir_all(home.join("Playlists")).unwrap();
    let xml = |p: &Path| p.to_string_lossy().replace('&', "&amp;");
    std::fs::write(
        home.join("database.xml"),
        format!(
            r##"<?xml version="1.0" encoding="UTF-8"?>
<VirtualDJ_Database Version="2024">
 <Song FilePath="{}" FileSize="1">
  <Tags Author="Nina" Title="Voyage" Genre="House" Album="Nuit" Year="2019" Remix="Dub Mix" Stars="4" Bpm="0.5" />
  <Infos SongLength="10" PlayCount="2" />
  <Comment>Ouverture</Comment>
  <Scan Version="801" Bpm="0.46875" Key="Am" />
  <Poi Pos="0.02" Type="beatgrid" />
  <Poi Name="Intro" Pos="0.1" Num="1" Type="cue" Color="4294901760" />
  <Poi Name="Fin" Pos="0.3" Num="12" />
  <Poi Pos="0.2" Type="loop" Size="4.0" Slot="1" />
  <Poi Pos="0.05" Type="automix" Point="realStart" />
 </Song>
 <Song FilePath="{}"><Tags Title="Sans grille" Bpm="124" /></Song>
 <Song FilePath="C:\absent\x.mp3"><Tags Title="Absent" /></Song>
</VirtualDJ_Database>"##,
            xml(&a),
            xml(&b)
        ),
    )
    .unwrap();
    std::fs::write(
        home.join("Folders/Soirées/Samedi.vdjfolder"),
        format!(
            r#"<VirtualFolder noDuplicates="no"><song path="{}" idx="0"/><song path="{}" idx="1"/></VirtualFolder>"#,
            xml(&b),
            xml(&a)
        ),
    )
    .unwrap();
    std::fs::write(home.join("Playlists/Été.m3u"), format!("#EXTM3U\n{}\n", a.display())).unwrap();

    let l = Library::in_memory().unwrap();
    let r = l.import_foreign(&virtualdj::read(&home.join("database.xml")).unwrap(), "virtualdj").unwrap();
    assert_eq!((r.tracks, r.missing, r.crates, r.grids, r.cues), (2, 1, 2, 1, 3));
    let t = l.track_by_path(a.to_str().unwrap()).unwrap().unwrap();
    assert_eq!((t.title.as_str(), t.artist.as_str(), t.comment.as_str()), ("Voyage (Dub Mix)", "Nina", "Ouverture"));
    assert_eq!((t.rating, t.year, t.camelot.as_deref()), (4, Some(2019), Some("8A")));
    assert!((t.bpm.unwrap() - 128.0).abs() < 1e-6, "0,46875 s par temps");
    assert_eq!(cue(&l, t.id, CueKind::Hot, 0).color, "#ff0000");
    assert_eq!(cue(&l, t.id, CueKind::Hot, 11).name, "Fin");
    assert!((cue(&l, t.id, CueKind::Loop, 0).loop_sec - 4.0 * 0.46875).abs() < 1e-6);
    let crates = l.crates().unwrap();
    let sat = crates.iter().find(|c| c.name == "Samedi").unwrap();
    assert_eq!(crates.iter().find(|c| Some(c.id) == sat.parent_id).unwrap().name, "Soirées");
    assert_eq!(
        l.search(&Query { crate_id: Some(sat.id), sort: SortKey::Position, ..Default::default() }).unwrap().tracks[0]
            .title,
        "Sans grille"
    );
    assert!(virtualdj::read(&home.join("Folders/Soirées/Samedi.vdjfolder")).is_err());
}

fn varint(mut v: u64) -> Vec<u8> {
    let mut o = vec![];
    while v > 0x7f {
        o.push(v as u8 | 0x80);
        v >>= 7;
    }
    o.push(v as u8);
    o
}

fn message(field: u8, body: &[u8]) -> Vec<u8> {
    [&[field << 3 | 2, body.len() as u8], body].concat()
}

#[test]
fn mixxx_database() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (wav(d.path(), "a.wav"), wav(d.path(), "b.wav"));
    let db = d.path().join("mixxxdb.sqlite");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE track_locations (id INTEGER PRIMARY KEY, location TEXT, fs_deleted INTEGER);
         CREATE TABLE library (id INTEGER PRIMARY KEY, artist TEXT, title TEXT, album TEXT, year TEXT, genre TEXT,
           location INTEGER, comment TEXT, samplerate INTEGER, bpm FLOAT, mixxx_deleted INTEGER, rating INTEGER,
           key TEXT, beats BLOB, beats_version TEXT);
         CREATE TABLE cues (id INTEGER PRIMARY KEY, track_id INTEGER, type INTEGER, position INTEGER DEFAULT -1,
           length INTEGER DEFAULT 0, hotcue INTEGER DEFAULT -1, label TEXT DEFAULT '', color INTEGER);
         CREATE TABLE crates (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE crate_tracks (crate_id INTEGER, track_id INTEGER);
         CREATE TABLE Playlists (id INTEGER PRIMARY KEY, name TEXT, position INTEGER, hidden INTEGER);
         CREATE TABLE PlaylistTracks (id INTEGER PRIMARY KEY, playlist_id INTEGER, track_id INTEGER, position INTEGER);",
    )
    .unwrap();
    let bpm = [&[0x09][..], &126.5f64.to_le_bytes()].concat();
    let first = [vec![0x08], varint(4_410)].concat();
    let grid = [message(1, &bpm), message(2, &first)].concat();
    // Carte de temps : un temps toutes les 22 050 images, soit 120 BPM.
    let map: Vec<u8> = (0..32).flat_map(|i| message(1, &[vec![0x08], varint(1 + i * 22_050)].concat())).collect();
    for (i, p, title, beats, ver, gone) in [
        (1, &a, "Alpha", &grid, "BeatGrid-2.0", 0),
        (2, &b, "Bêta", &map, "BeatMap-1.0", 0),
        (3, &b, "Effacé", &map, "", 1),
    ] {
        c.execute("INSERT INTO track_locations VALUES (?1,?2,0)", rusqlite::params![i, p.to_str().unwrap()]).unwrap();
        c.execute(
            "INSERT INTO library VALUES (?1,'Omar',?2,'Disque','2021-04-02','Techno',?1,'note',44100,126.5,?3,5,'Am',?4,?5)",
            rusqlite::params![i, title, gone, beats, ver],
        )
        .unwrap();
    }
    c.execute_batch(
        "INSERT INTO cues(track_id,type,position,length,hotcue,label,color) VALUES
           (1,1,88200,0,0,'Drop',16711680), (1,1,44100,0,9,'',255), (1,4,0,88200,2,'Tourne',0), (1,2,500,0,-1,'',0), (1,1,-1,0,3,'',0);
         INSERT INTO crates VALUES (1,'Pépites'); INSERT INTO crate_tracks VALUES (1,1),(1,3);
         INSERT INTO Playlists VALUES (1,'Set',1,0),(2,'Auto DJ',2,1),(3,'2024-01-01',3,2);
         INSERT INTO PlaylistTracks(playlist_id,track_id,position) VALUES (1,1,2),(1,2,1),(2,1,1),(3,1,1);",
    )
    .unwrap();

    // Lue pendant que Mixxx la tient ouverte.
    let l = Library::in_memory().unwrap();
    let r = l.import_foreign(&mixxx::read(&db).unwrap(), "mixxx").unwrap();
    assert_eq!((r.tracks, r.grids, r.crates, r.cues), (2, 2, 2, 3));
    let t = l.track_by_path(a.to_str().unwrap()).unwrap().unwrap();
    assert_eq!((t.title.as_str(), t.year, t.rating, t.camelot.as_deref()), ("Alpha", Some(2021), 5, Some("8A")));
    let g = l.grid(t.id).unwrap().unwrap();
    assert!((g.base_bpm() - 126.5).abs() < 1e-6 && (g.anchors()[0].pos - 0.1).abs() < 1e-6);
    let q = cue(&l, t.id, CueKind::Hot, 0);
    assert!((q.sec - 1.0).abs() < 1e-9 && q.name == "Drop" && q.color == "#ff0000");
    assert!((cue(&l, t.id, CueKind::Hot, 2).loop_sec - 1.0).abs() < 1e-9);
    let u = l.track_by_path(b.to_str().unwrap()).unwrap().unwrap();
    assert!((u.bpm.unwrap() - 120.0).abs() < 1e-6);
    let set = l.crates().unwrap().into_iter().find(|c| c.name == "Set").unwrap();
    let p = l.search(&Query { crate_id: Some(set.id), sort: SortKey::Position, ..Default::default() }).unwrap();
    assert_eq!(p.tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Bêta", "Alpha"]);
    assert!(!l.crates().unwrap().iter().any(|c| c.name == "Auto DJ"));
    // Une autre base SQLite, ou un fichier quelconque, est refusée proprement.
    let other = d.path().join("autre.sqlite");
    rusqlite::Connection::open(&other).unwrap().execute_batch("CREATE TABLE x (y)").unwrap();
    assert!(mixxx::read(&other).is_err() && engine_dj::read(&other).is_err());
    assert!(mixxx::read(&a).is_err() && mixxx::read(&d.path().join("absent")).is_err());
}

fn deflate(b: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new((b.len() as u32).to_be_bytes().to_vec(), flate2::Compression::fast());
    z.write_all(b).unwrap();
    z.finish().unwrap()
}

#[test]
fn engine_dj_database() {
    let d = tempfile::tempdir().unwrap();
    // Engine DJ note des chemins relatifs à sa base : sans liens ni noms courts, `RUNNER~1` par exemple sous Windows.
    let root = dunce::canonicalize(d.path()).unwrap();
    let a = wav(&root.join("Musique"), "a.wav");
    let b = wav(&root.join("Musique"), "b.wav");
    let base = root.join("Engine Library").join("Database2");
    std::fs::create_dir_all(&base).unwrap();
    let db = base.join("m.db");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE Track (id INTEGER PRIMARY KEY, path TEXT, title TEXT, artist TEXT, album TEXT, genre TEXT,
           comment TEXT, year INTEGER, rating INTEGER, key INTEGER, bpmAnalyzed REAL);
         CREATE TABLE PerformanceData (trackId INTEGER PRIMARY KEY, beatData BLOB, quickCues BLOB, loops BLOB);
         CREATE TABLE Playlist (id INTEGER PRIMARY KEY, title TEXT, parentListId INTEGER);
         CREATE TABLE PlaylistEntity (id INTEGER PRIMARY KEY, listId INTEGER, trackId INTEGER, nextEntityId INTEGER);
         INSERT INTO Track VALUES (1,'../Musique/a.wav','Alpha','Ida','D','Disco','c',1979,80,1,125.0),
                                  (2,'../Musique/b.wav','Bêta','Ida','D','Disco','c',NULL,0,2,NULL);
         INSERT INTO Playlist VALUES (1,'Dossier',0),(2,'Liste',1);
         INSERT INTO PlaylistEntity VALUES (10,2,1,0),(11,2,2,10);",
    )
    .unwrap();
    let markers = |bpm: f64, first: f64| {
        let step = 60.0 / bpm * 44_100.0;
        let mut v = 2i64.to_be_bytes().to_vec();
        for (beat, at) in [(-4i64, first - 4.0 * step), (812, first + 812.0 * step)] {
            v.extend(at.to_le_bytes());
            v.extend(beat.to_le_bytes());
            v.extend([0; 8]);
        }
        v
    };
    let beats = [
        44_100.0f64.to_be_bytes().to_vec(),
        1e6f64.to_be_bytes().to_vec(),
        vec![1],
        markers(120.0, 100.0),
        markers(125.0, 4_410.0),
    ]
    .concat();
    let mut quick = 8i64.to_be_bytes().to_vec();
    for i in 0..8 {
        let name: &[u8] = if i == 0 { b"Refrain" } else { b"" };
        quick.push(name.len() as u8);
        quick.extend(name);
        quick.extend(if i == 0 { 22_050.0f64 } else { -1.0 }.to_be_bytes());
        quick.extend([255, 0, 128, 255]);
    }
    quick.extend([0; 17]);
    let mut loops = 2i64.to_le_bytes().to_vec();
    for (from, to, set) in [(-1.0f64, -1.0f64, 0u8), (44_100.0, 88_200.0, 1)] {
        loops.push(0);
        loops.extend(from.to_le_bytes());
        loops.extend(to.to_le_bytes());
        loops.extend([set, set, 255, 1, 2, 3]);
    }
    c.execute(
        "INSERT INTO PerformanceData VALUES (1,?1,?2,?3)",
        rusqlite::params![deflate(&beats), deflate(&quick), loops],
    )
    .unwrap();

    let l = Library::in_memory().unwrap();
    let r = l.import_foreign(&engine_dj::read(&db).unwrap(), "enginedj").unwrap();
    assert_eq!((r.tracks, r.missing, r.grids, r.crates, r.cues), (2, 0, 1, 1, 2));
    let t = l.track_by_path(a.to_str().unwrap()).unwrap().unwrap();
    assert_eq!((t.title.as_str(), t.rating, t.camelot.as_deref()), ("Alpha", 4, Some("8A")));
    let g = l.grid(t.id).unwrap().unwrap();
    assert!((g.base_bpm() - 125.0).abs() < 1e-6 && (g.anchors()[0].pos - 0.1).abs() < 1e-6, "grille corrigée : {g:?}");
    let q = cue(&l, t.id, CueKind::Hot, 0);
    assert!((q.sec - 0.5).abs() < 1e-9 && q.name == "Refrain" && q.color == "#0080ff");
    assert!((cue(&l, t.id, CueKind::Loop, 1).loop_sec - 1.0).abs() < 1e-9);
    assert_eq!(l.track_by_path(b.to_str().unwrap()).unwrap().unwrap().camelot.as_deref(), Some("9B"));
    let liste = l.crates().unwrap().into_iter().find(|c| c.name == "Liste").unwrap();
    let p = l.search(&Query { crate_id: Some(liste.id), sort: SortKey::Position, ..Default::default() }).unwrap();
    assert_eq!(p.tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Bêta", "Alpha"]);
    // Blocs abîmés : le morceau reste importé, sans repère.
    for n in [0usize, 3, 20, 60] {
        c.execute(
            "UPDATE PerformanceData SET beatData=?1, quickCues=?2, loops=?2",
            [&deflate(&beats[..n.min(beats.len())]), &loops[..n.min(loops.len())].to_vec()],
        )
        .unwrap();
        assert_eq!(engine_dj::read(&db).unwrap().tracks.len(), 2);
    }
}

#[test]
fn installed_software_is_found() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    let touch = |p: &str| {
        let p = h.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"x").unwrap();
        p
    };
    let places =
        Places { home: h.into(), data: vec![h.join("AppData")], drives: vec![h.join("usb")], ..Default::default() };
    assert!(detect(&places).is_empty());
    touch("Documents/Native Instruments/Traktor 3.4.2/collection.nml");
    let nml = touch("Documents/Native Instruments/Traktor 3.11.1/collection.nml");
    let vdj = touch("AppData/VirtualDJ/database.xml");
    let mix = touch("AppData/Mixxx/mixxxdb.sqlite");
    let eng = touch("usb/Engine Library/Database2/m.db");
    touch("Music/_Serato_/database V2");
    std::fs::create_dir_all(h.join("AppData/Pioneer/rekordbox")).unwrap();
    let f = detect(&places);
    let at = |s: Software| f.iter().find(|x| x.software == s).unwrap_or_else(|| panic!("{s:?} : {f:?}")).path.clone();
    assert_eq!(at(Software::Traktor), Some(nml), "la version la plus récente");
    assert_eq!(at(Software::VirtualDj), Some(vdj));
    assert_eq!(at(Software::Mixxx), Some(mix));
    assert_eq!(at(Software::EngineDj), Some(eng));
    assert_eq!(at(Software::Serato), Some(h.join("Music/_Serato_")));
    assert_eq!(at(Software::Rekordbox), None, "installé, mais à exporter en XML");
    let xml = touch("Documents/rekordbox.xml");
    assert_eq!(detect(&places)[0].path, Some(xml));
}

#[test]
fn tag_fixes_apply_and_undo() {
    let d = tempfile::tempdir().unwrap();
    let l = Library::in_memory().unwrap();
    let s = |v: &str| Some(v.to_string());
    let add = |file: &str, artist: &str, title: &str, genre: &str, album: &str| {
        let p = wav(d.path(), file);
        tags::write(
            &p,
            &TagEdit { artist: s(artist), title: s(title), genre: s(genre), album: s(album), ..Default::default() },
        )
        .unwrap();
        l.add_file(&p, "t").unwrap().id()
    };
    let one = add("1.wav", "", "Nina - Voyage (Official Video)", "Hip-Hop", "Nuit");
    let two = add("22.wav", "CafÃ© Tacvba", "Eres", "hip hop", "Nuit");
    let three = add("333.wav", "Omar", "Rien à dire", "Hip-Hop", "");
    let h = l.health().unwrap();
    assert_eq!((h.tracks, h.no_artist, h.unanalyzed, h.fixes), (3, 1, 3, 4));
    let f = l.tag_fixes().unwrap();
    let at = |id, field| f.iter().find(|x| x.track == id && x.field == field).map(|x| (x.to.as_str(), x.reason));
    assert_eq!(at(one, FixField::Artist), Some(("Nina", Reason::ArtistInTitle)));
    assert_eq!(at(one, FixField::Title), Some(("Voyage", Reason::ArtistInTitle)));
    assert_eq!(at(two, FixField::Artist), Some(("Café Tacvba", Reason::Encoding)));
    assert_eq!(at(two, FixField::Genre), Some(("Hip-Hop", Reason::GenreSpelling)));
    assert_eq!(at(three, FixField::Title), None);
    let b = l
        .apply_tag_fixes(&[
            (one, FixField::Artist),
            (one, FixField::Title),
            (two, FixField::Artist),
            (three, FixField::Title),
        ])
        .unwrap();
    assert_eq!(
        (b.count, l.track(one).unwrap().title.as_str(), l.track(two).unwrap().genre.as_str()),
        (3, "Voyage", "hip hop")
    );
    // Une correction faite depuis à la main n'est pas écrasée par l'annulation.
    l.update_track(two, &TrackPatch { artist: s("Café Tacuba"), ..Default::default() }).unwrap();
    assert_eq!(l.undo_tag_fixes(b.id).unwrap(), 2);
    assert_eq!(l.track(one).unwrap().title, "Nina - Voyage (Official Video)");
    assert_eq!(l.track(two).unwrap().artist, "Café Tacuba");
    assert!(l.tag_batches().unwrap()[0].undone && l.undo_tag_fixes(b.id).unwrap() == 0);
    assert!(l.undo_tag_fixes(999).is_err());
    let al = l.albums().unwrap();
    assert_eq!((al.len(), al[0].tracks, al[0].artist.as_str()), (1, 2, ""));
    assert_eq!(l.search(&Query { text: "album:nuit -eres".into(), ..Default::default() }).unwrap().total, 1);
}
