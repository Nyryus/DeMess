//! Prove di Unmess su disco: gruppi, copie esatte, Cestino e ritorno.

mod common;

use demess_core::choices::{self, Choice};
use demess_core::library::Library;
use demess_core::similar::{self, Level, Options, SetKind, Unmess};
use demess_core::{ops, Task};
use image::imageops;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Once;
use tempfile::TempDir;

static NO: AtomicBool = AtomicBool::new(false);
fn task() -> Task<'static> {
    Task { report: &|_| {}, cancel: &NO }
}

struct World {
    tmp: TempDir,
    root: PathBuf,
}

fn world() -> World {
    // Fuori da Windows il Cestino di prova sta nella cartella temporanea, non in quello vero.
    static TRASH: Once = Once::new();
    TRASH.call_once(|| {
        let dir = std::env::temp_dir().join(format!("demess-cestino-{}", std::process::id()));
        // SAFETY: succede una volta sola, prima che qualunque prova legga l'ambiente.
        unsafe { std::env::set_var("XDG_DATA_HOME", dir) };
    });
    let tmp = tempfile::tempdir().unwrap();
    World { root: tmp.path().join("foto"), tmp }
}

/// Una scena vista da un punto un po' diverso (`shift`) e più o meno mossa (`blur`).
fn shot(w: &World, rel: &str, seed: u32, shift: u32, blur: f32) {
    let mut view = common::scene(seed, shift);
    if blur > 0.0 {
        view = imageops::blur(&view, blur);
    }
    common::save(&view, &w.root.join(rel));
}

fn open(w: &World) -> Library {
    let lib = Library::open(&w.root, &w.tmp.path().join("dati")).unwrap();
    lib.scan(&task()).unwrap();
    lib
}

fn find(lib: &Library, minutes: u32) -> Unmess {
    let ids: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
    similar::find(lib, &ids, Options { minutes, level: Level::Normal, undated: false, remember: true, retouch: false }, &task()).unwrap()
}

fn names(u: &Unmess, kind: SetKind) -> Vec<Vec<&str>> {
    let sets = u.sets.iter().filter(|s| s.kind == kind);
    sets.map(|s| s.shots.iter().map(|x| x.file.name.as_str()).collect()).collect()
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .map(|e| e.unwrap())
        .map(|e| (e.path().to_path_buf(), e.file_type().is_file().then(|| fs::read(e.path()).unwrap())))
        .collect()
}

fn id(lib: &Library, name: &str) -> i64 {
    lib.list(None).iter().find(|f| f.name == name).unwrap_or_else(|| panic!("manca {name}")).id
}

#[test]
fn groups_similar_shots_close_in_time_and_suggests_the_sharpest() {
    let w = world();
    shot(&w, "A/IMG_20230514_100000.jpg", 1, 0, 2.5);
    shot(&w, "A/IMG_20230514_100004.jpg", 1, 14, 0.0);
    shot(&w, "A/IMG_20230514_100009.jpg", 1, 30, 1.5);
    // Altro soggetto nello stesso momento, e stesso soggetto tre ore dopo.
    shot(&w, "A/IMG_20230514_100012.jpg", 2, 0, 0.0);
    shot(&w, "B/IMG_20230514_130000.jpg", 1, 6, 0.0);
    let lib = open(&w);
    let before = snapshot(&w.root);
    let u = find(&lib, 10);
    assert_eq!(names(&u, SetKind::Similar), [["IMG_20230514_100000.jpg", "IMG_20230514_100004.jpg", "IMG_20230514_100009.jpg"]]);
    let s = &u.sets[0];
    assert_eq!(s.best, 1, "{:?}", s.shots.iter().map(|x| &x.notes).collect::<Vec<_>>());
    assert!(s.shots[1].notes.contains(&"La più nitida".to_string()));
    assert!(s.shots[0].notes.contains(&"Meno nitida".to_string()));
    assert_eq!((u.compared, u.undated, u.unreadable), (5, 0, 0));
    assert_eq!(before, snapshot(&w.root), "cercare non deve cambiare nulla");
    // Allargando l'intervallo rientra anche quella del pomeriggio.
    assert_eq!(names(&find(&lib, 240), SetKind::Similar)[0].len(), 4);
}

#[test]
fn exact_copies_are_found_whatever_their_date() {
    let w = world();
    shot(&w, "Mare/IMG_20230514_100000.jpg", 1, 0, 0.0);
    fs::copy(w.root.join("Mare/IMG_20230514_100000.jpg"), w.root.join("vacanza.jpg")).unwrap();
    fs::copy(w.root.join("Mare/IMG_20230514_100000.jpg"), w.root.join("IMG_20190101_090000.jpg")).unwrap();
    // Una foto simile a quella che conviene tenere deve ancora trovarla.
    shot(&w, "Mare/IMG_20230514_100003.jpg", 1, 10, 0.0);
    let lib = open(&w);
    let u = find(&lib, 10);
    let copies = &u.sets[0];
    assert_eq!((copies.kind, copies.shots.len()), (SetKind::Copies, 3));
    assert_eq!(copies.shots[copies.best].file.album, "Mare");
    assert_eq!(names(&u, SetKind::Similar).len(), 1);
}

#[test]
fn raw_follows_its_photo_and_unclear_files_are_left_alone() {
    let w = world();
    shot(&w, "A/IMG_20230514_100000.jpg", 1, 0, 2.0);
    shot(&w, "A/IMG_20230514_100004.jpg", 1, 10, 0.0);
    fs::write(w.root.join("A/IMG_20230514_100000.dng"), "raw").unwrap();
    // Un video con lo stesso nome ma di un altro giorno non è una Live Photo.
    fs::write(w.root.join("A/IMG_20230514_100004.mp4"), "video").unwrap();
    let lib = open(&w);
    // Anche se il RAW non è stato selezionato.
    let ids = [id(&lib, "IMG_20230514_100000.jpg"), id(&lib, "IMG_20230514_100004.jpg")];
    let u = similar::find(&lib, &ids, Options { minutes: 10, level: Level::Normal, undated: false, remember: true, retouch: false }, &task()).unwrap();
    let s = &u.sets[0];
    assert_eq!(s.shots[0].others.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["IMG_20230514_100000.dng"]);
    assert_eq!(s.best, 1);
}

#[test]
fn undated_photos_are_compared_only_on_request() {
    let w = world();
    for (name, shift) in [("a.jpg", 0), ("b.jpg", 10)] {
        shot(&w, &format!("A/{name}"), 1, shift, 0.0);
    }
    shot(&w, "B/c.jpg", 1, 5, 0.0);
    // WhatsApp scrive solo il giorno.
    shot(&w, "W/IMG-20230514-WA0001.jpg", 3, 0, 0.0);
    shot(&w, "W/IMG-20230514-WA0009.jpg", 3, 10, 0.0);
    shot(&w, "W/IMG-20230515-WA0001.jpg", 3, 5, 0.0);
    let lib = open(&w);
    let u = find(&lib, 10);
    assert_eq!(u.undated, 3);
    assert_eq!(names(&u, SetKind::Similar), [["IMG-20230514-WA0001.jpg", "IMG-20230514-WA0009.jpg"]]);
    let ids: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
    let u = similar::find(&lib, &ids, Options { minutes: 10, level: Level::Normal, undated: true, remember: true, retouch: false }, &task()).unwrap();
    assert!(names(&u, SetKind::Similar).contains(&vec!["a.jpg", "b.jpg"]));
    assert_eq!(u.sets.len(), 2);
}

#[test]
fn discard_goes_to_the_trash_and_comes_back() {
    let w = world();
    shot(&w, "A/IMG_20230514_100000.jpg", 1, 0, 0.0);
    shot(&w, "A/IMG_20230514_100004.jpg", 1, 10, 0.0);
    shot(&w, "A/perché no è così.jpg", 2, 10, 0.0);
    fs::write(w.root.join("A/IMG_20230514_100000.xmp"), "<x/>").unwrap();
    fs::write(w.root.join("A/IMG_20230514_100000.jpg.json"), "{}").unwrap();
    let lib = open(&w);
    let before = snapshot(&w.root);
    let r = ops::discard(&lib, &[id(&lib, "IMG_20230514_100000.jpg"), id(&lib, "perché no è così.jpg")], &task()).unwrap();
    assert_eq!((r.discarded, r.errors), (2, vec![]));
    assert_eq!(fs::read_dir(w.root.join("A")).unwrap().count(), 1, "anche XMP e JSON seguono la foto");
    assert_eq!(lib.list(None).len(), 1);
    assert_eq!(ops::history(&lib).unwrap()[0].label, "Spostate 2 foto nel Cestino");

    let u = ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert_eq!(u.skipped, Vec::<String>::new());
    assert_eq!(before, snapshot(&w.root));
    let rels = |l: &Library| l.list(None).into_iter().map(|f| (f.rel, f.size, f.hash)).collect::<Vec<_>>();
    let fresh = Library::open(&w.root, &w.tmp.path().join("altri")).unwrap();
    fresh.scan(&task()).unwrap();
    assert_eq!(rels(&lib), rels(&fresh));
}

#[test]
fn discard_leaves_shared_sidecars_and_changed_files() {
    let w = world();
    shot(&w, "A/IMG_1.jpg", 1, 0, 0.0);
    shot(&w, "A/IMG_2.jpg", 2, 0, 0.0);
    fs::write(w.root.join("A/IMG_1.dng"), "raw").unwrap();
    fs::write(w.root.join("A/IMG_1.xmp"), "<x/>").unwrap();
    let lib = open(&w);
    fs::write(w.root.join("A/IMG_2.jpg"), "un altro file con lo stesso nome").unwrap();
    let r = ops::discard(&lib, &[id(&lib, "IMG_1.jpg"), id(&lib, "IMG_2.jpg")], &task()).unwrap();
    assert_eq!((r.discarded, r.errors.len()), (1, 1));
    for (name, there) in [("IMG_1.jpg", false), ("IMG_1.dng", true), ("IMG_1.xmp", true), ("IMG_2.jpg", true)] {
        assert_eq!(w.root.join("A").join(name).exists(), there, "{name}");
    }
}

#[test]
fn undo_never_overwrites_a_new_file() {
    let w = world();
    shot(&w, "A/IMG_1.jpg", 1, 0, 0.0);
    let lib = open(&w);
    let r = ops::discard(&lib, &[id(&lib, "IMG_1.jpg")], &task()).unwrap();
    fs::write(w.root.join("A/IMG_1.jpg"), "nuovo").unwrap();
    let u = ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert_eq!((u.restored, u.skipped.len()), (0, 1));
    assert_eq!(fs::read(w.root.join("A/IMG_1.jpg")).unwrap(), b"nuovo");
}

fn strict(lib: &Library, remember: bool) -> Unmess {
    let ids: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
    similar::find(lib, &ids, Options { minutes: 10, level: Level::Strict, undated: false, remember, retouch: false }, &task()).unwrap()
}

#[test]
fn strict_wants_the_same_subject_and_not_just_the_same_background() {
    let w = world();
    shot(&w, "A/IMG_20230514_100000.jpg", 1, 0, 0.0);
    shot(&w, "A/IMG_20230514_100001.jpg", 1, 6, 0.0);
    // Stesso posto, ma qualcuno si è messo davanti e copre un terzo dell'inquadratura.
    let mut view = common::scene(1, 3);
    imageops::replace(&mut view, &imageops::crop_imm(&common::scene(2, 0), 0, 0, 400, 400).to_image(), 200, 200);
    common::save(&view, &w.root.join("A/IMG_20230514_100003.jpg"));
    let lib = open(&w);
    assert_eq!(names(&find(&lib, 10), SetKind::Similar)[0].len(), 3);
    assert_eq!(names(&strict(&lib, true), SetKind::Similar), [["IMG_20230514_100000.jpg", "IMG_20230514_100001.jpg"]]);
}

#[test]
fn turning_the_camera_is_another_framing() {
    let w = world();
    // Una panoramica larga tre scene, inquadrata in tre punti.
    let mut wide = image::RgbImage::new(2400, 600);
    for i in 0..3 {
        imageops::replace(&mut wide, &common::scene(i + 1, 0), i as i64 * 800, 0);
    }
    for (i, x) in [0, 100, 460].into_iter().enumerate() {
        common::save(&imageops::crop_imm(&wide, x, 0, 800, 600).to_image(), &w.root.join(format!("A/IMG_20230514_10000{i}.jpg")));
    }
    let lib = open(&w);
    let ids: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
    let sizes = |level| {
        let u = similar::find(&lib, &ids, Options { minutes: 10, level, undated: false, remember: true, retouch: false }, &task()).unwrap();
        u.sets.iter().map(|s| s.shots.len()).collect::<Vec<_>>()
    };
    assert_eq!((sizes(Level::Normal), sizes(Level::Wide)), (vec![2], vec![3]));
}

#[test]
fn choices_are_remembered_until_asked_to_forget() {
    let w = world();
    for (i, shift) in [0, 6, 12].into_iter().enumerate() {
        shot(&w, &format!("A/IMG_20230514_10000{i}.jpg"), 1, shift, 0.0);
    }
    let lib = open(&w);
    let [a, b, c] = [0, 1, 2].map(|i| id(&lib, &format!("IMG_20230514_10000{i}.jpg")));
    let choose = |kept: &[i64], dropped: &[i64]| {
        choices::remember(&lib, &[Choice { copies: false, kept: kept.into(), dropped: dropped.into() }]).unwrap()
    };
    let drops = |u: &Unmess| u.sets[0].shots.iter().map(|s| s.drop).collect::<Vec<_>>();

    // Uscendo senza spostare nulla, la volta dopo il gruppo torna con le stesse scelte.
    choose(&[c], &[a, b]);
    assert_eq!(drops(&find(&lib, 10)), [true, true, false]);
    // Cambiare idea sostituisce la scelta di prima.
    choose(&[a, c], &[b]);
    assert_eq!(drops(&find(&lib, 10)), [false, true, false]);
    choose(&[a, b, c], &[]);
    let u = find(&lib, 10);
    assert_eq!((u.sets.len(), u.settled), (0, 1));

    // Spostare le foto non fa perdere le scelte; una foto nuova riapre il gruppo.
    ops::move_to_album(&lib, &[a, b, c], "B", &task()).unwrap();
    assert_eq!(find(&lib, 10).settled, 1);
    shot(&w, "B/IMG_20230514_100009.jpg", 1, 9, 3.0);
    lib.scan(&task()).unwrap();
    let u = find(&lib, 10);
    assert_eq!((drops(&u), u.settled), (vec![false, false, false, true], 0));
    assert!(u.sets[0].shots[0].notes.contains(&"Già tenuta".to_string()));

    let all: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
    choose(&all, &[]);
    let stop = AtomicBool::new(true);
    let forget = Options { minutes: 10, level: Level::Normal, undated: false, remember: false, retouch: false };
    assert!(similar::find(&lib, &all, forget, &Task { report: &|_| {}, cancel: &stop }).unwrap().cancelled);
    assert_eq!(find(&lib, 10).settled, 1, "una ricerca interrotta non cancella nulla");
    assert_eq!(similar::find(&lib, &all, forget, &task()).unwrap().sets.len(), 1);
    let u = find(&lib, 10);
    assert_eq!((drops(&u).iter().filter(|d| !**d).count(), u.settled), (1, 0));
}

#[test]
fn forgetting_stays_in_the_album_being_searched() {
    let w = world();
    for (album, seed) in [("A", 1), ("B", 2)] {
        shot(&w, &format!("{album}/IMG_20230514_10000{seed}.jpg"), seed, 0, 0.0);
        shot(&w, &format!("{album}/IMG_20230514_10001{seed}.jpg"), seed, 6, 0.0);
    }
    let lib = open(&w);
    let ids = |album: &str| lib.list(Some(album)).iter().map(|f| f.id).collect::<Vec<_>>();
    for album in ["A", "B"] {
        choices::remember(&lib, &[Choice { copies: false, kept: ids(album), dropped: vec![] }]).unwrap();
    }
    assert_eq!(find(&lib, 10).settled, 2);
    let forget = Options { minutes: 10, level: Level::Normal, undated: false, remember: false, retouch: false };
    assert_eq!(similar::find(&lib, &ids("A"), forget, &task()).unwrap().sets.len(), 1);
    let u = find(&lib, 10);
    assert_eq!((u.sets.len(), u.settled), (1, 1));
    assert_eq!(u.sets[0].shots[0].file.album, "A");
}

#[test]
fn copies_kept_on_purpose_are_not_asked_again() {
    let w = world();
    shot(&w, "A/IMG_20230514_100000.jpg", 1, 0, 0.0);
    let again = |rel: &str| {
        fs::create_dir_all(w.root.join(rel).parent().unwrap()).unwrap();
        fs::copy(w.root.join("A/IMG_20230514_100000.jpg"), w.root.join(rel)).unwrap();
    };
    again("B/uno.jpg");
    let lib = open(&w);
    let ids: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
    choices::remember(&lib, &[Choice { copies: true, kept: ids, dropped: vec![] }]).unwrap();
    let u = find(&lib, 10);
    assert_eq!((u.sets.len(), u.settled), (0, 1));
    again("C/due.jpg");
    lib.scan(&task()).unwrap();
    assert_eq!(find(&lib, 10).sets[0].shots.len(), 3, "una copia in più va mostrata");
}
