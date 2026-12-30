//! Liste d'achats, morceaux distants, et aller-retour par les formats de Serato, Traktor et CUE.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use opendeck_engine::grid::{Anchor, BeatGrid};
use opendeck_engine::synth::{groove, write_wav};
use opendeck_library::interop::lists::Listed;
use opendeck_library::interop::{cue, serato, traktor};
use opendeck_library::remote::{Announced, Origin};
use opendeck_library::wanted::{to_csv, to_m3u8};
use opendeck_library::{Cue, CueKind, Library, TrackPatch};

fn wav(dir: &Path, name: &str, secs: f64) -> PathBuf {
    let p = dir.join(name);
    write_wav(&p, 44_100, &groove(124.0, secs, 44_100, 0.0, None)).unwrap();
    p
}

fn add(l: &Library, p: &Path) -> i64 {
    l.import(&[p.into()], "test", &AtomicBool::new(false), &|_, _| {}).unwrap().added[0]
}

fn listed(title: &str, artist: &str, secs: f64) -> Listed {
    Listed {
        title: title.into(),
        artist: artist.into(),
        duration: Some(secs),
        link: "https://open.spotify.com/track/x".into(),
        ..Default::default()
    }
}

#[test]
fn wanted_tracks_find_their_file_and_their_playlist() {
    let d = tempfile::tempdir().unwrap();
    let l = Library::in_memory().unwrap();
    let c = l.create_crate("Été", None, None).unwrap();
    let items = [listed("Lagon (feat. Ida)", "Zoé", 4.0), listed("=Forêt", "Max", 200.0), listed("", "X", 1.0)];
    assert_eq!(l.wish(&items, "spotify", Some(c)).unwrap(), 2);
    assert_eq!(l.wish(&items[..1], "deezer", Some(c)).unwrap(), 0, "pas de doublon");
    let w = l.wanted().unwrap();
    assert_eq!((w.len(), w[0].crates.clone()), (2, vec![c]));
    assert!(to_csv(&w).contains("Max,'=Forêt,,3:20,https://open.spotify.com/track/x"), "{}", to_csv(&w));
    assert!(to_m3u8(&w).contains("#EXTINF:200,Max - =Forêt\nhttps://open.spotify.com/track/x\n"));

    assert_eq!(l.settle_wanted(&l.match_index().unwrap()).unwrap(), 0);
    let id = add(&l, &wav(d.path(), "Zoé - Lagon.wav", 4.0));
    assert_eq!(l.settle_wanted(&l.match_index().unwrap()).unwrap(), 1);
    assert_eq!(l.crates().unwrap()[0].count, 1);
    assert_eq!(l.wanted().unwrap().len(), 1);

    l.link_list("spotify", "liked", c).unwrap();
    assert_eq!(l.list_crate("spotify", "liked").unwrap(), Some(c));
    l.forget_source("spotify").unwrap();
    assert!(l.linked_lists("spotify").unwrap().is_empty() && l.wanted().unwrap()[0].link.is_empty());
    assert_eq!(l.crates().unwrap()[0].count, 1, "la playlist reste");
    l.remove_tracks(&[id]).unwrap();
}

#[test]
fn remote_tracks_are_never_lost() {
    let d = tempfile::tempdir().unwrap();
    let l = Library::in_memory().unwrap();
    let path = d.path().join("cache.wav");
    let o = |id: &str| Origin { source: "server".into(), account: "https://a|dj".into(), id: id.into() };
    let a = Announced { title: "Lagon".into(), artist: "Zoé".into(), duration: 200.0, ..Default::default() };
    let id = l.remote_track(&o("1"), &a, &path).unwrap();
    assert_eq!(l.remote_track(&o("1"), &a, &path).unwrap(), id);
    assert_ne!(l.remote_track(&o("2"), &a, &d.path().join("autre.wav")).unwrap(), id);
    assert_eq!(l.origin(id).unwrap(), Some(o("1")));
    assert_eq!(l.remote_known("server", "https://a|dj").unwrap().len(), 2);
    assert_eq!(l.check_missing().unwrap(), 0, "absent du cache, pas perdu");
    assert!(l.remote_arrived(id, &path).is_err(), "rien n'est arrivé");
    wav(d.path(), "cache.wav", 3.0);
    l.update_track(id, &TrackPatch { title: Some("Corrigé".into()), ..Default::default() }).unwrap();
    assert!(l.remote_arrived(id, &path).unwrap(), "à analyser");
    let t = l.track(id).unwrap();
    assert_eq!((t.title.as_str(), t.codec.as_str(), t.duration.round()), ("Corrigé", "wav", 3.0));
    l.remove_tracks(&[id]).unwrap();
    assert_eq!(l.remote_known("server", "https://a|dj").unwrap().len(), 1);
}

#[test]
fn serato_traktor_and_cue_round_trips() {
    let d = tempfile::tempdir().unwrap();
    let dir = dunce::canonicalize(d.path()).unwrap();
    let l = Library::in_memory().unwrap();
    let files = [wav(&dir, "Zoé - Lagon.wav", 5.0), wav(&dir, "Ida & Max - Forêt.wav", 4.0)];
    let ids: Vec<i64> = files.iter().map(|f| add(&l, f)).collect();
    let grid = BeatGrid::new(vec![Anchor { pos: -0.1, beat: 2.0, bpm: 124.0 }]).unwrap();
    l.set_grid(ids[0], &grid, true).unwrap();
    let hot = Cue { kind: CueKind::Hot, idx: 2, sec: 1.5, loop_sec: 0.0, name: "Drop <1>".into(), color: "".into() };
    l.set_cue(ids[0], &hot).unwrap();
    l.update_track(ids[0], &TrackPatch { key: Some("8A".into()), rating: Some(4), ..Default::default() }).unwrap();
    let tracks = l.tracks_by_ids(&ids).unwrap();

    let p = serato::write_crate(&dir, "Mon été", &files).unwrap();
    assert!(p.ends_with("_Serato_/Subcrates/Mon été.crate"));
    let root = if cfg!(windows) { dir.components().take(2).collect() } else { PathBuf::from("/") };
    assert_eq!(serato::read_crate(&p, &root).unwrap(), files);

    let nml = dir.join("c.nml");
    traktor::write(&l, &nml, &tracks, &[("Mon été".into(), ids.clone())]).unwrap();
    let f = traktor::read(&nml).unwrap();
    assert_eq!((f.tracks.len(), f.lists.len(), f.lists[0].name.as_str()), (2, 1, "Mon été"));
    assert_eq!(f.lists[0].paths, files);
    let t = f.tracks.iter().find(|t| t.path == files[0]).unwrap();
    assert_eq!((t.title.as_str(), t.rating), ("Lagon", Some(4)));
    assert_eq!(t.key.as_deref().and_then(opendeck_analyzer::Key::parse), opendeck_analyzer::Key::parse("8A"));
    let c = t.cues.iter().find(|c| c.kind == CueKind::Hot).unwrap();
    assert_eq!((c.idx, c.name.as_str(), (c.sec * 1_000.0).round()), (2, "Drop <1>", 1_500.0));
    // Premier temps de mesure positif : deux temps après l'ancre.
    let first = t.grid.as_ref().unwrap().anchors()[0];
    assert!((grid.beat_at(first.pos).rem_euclid(4.0)).min(4.0 - grid.beat_at(first.pos).rem_euclid(4.0)) < 1e-3);
    assert!(first.pos >= 0.0 && first.pos < 4.0 * 60.0 / 124.0);

    let sheet = dir.join("liste.cue");
    cue::write(&sheet, "Mon été", &tracks).unwrap();
    let f = cue::read(&sheet).unwrap();
    assert_eq!((f.lists[0].name.as_str(), f.lists[0].paths.len(), f.tracks.len()), ("Mon été", 2, 2));
    assert!(f.tracks.iter().all(|t| t.cues.is_empty() && files.contains(&t.path)));
    let r = Library::in_memory().unwrap().import_foreign(&f, "cue").unwrap();
    assert_eq!((r.tracks, r.crates, r.missing), (2, 1, 0));
}
