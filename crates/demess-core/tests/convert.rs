use demess_core::convert::{self, ConvertReport, Options, Target};
use demess_core::library::Library;
use demess_core::{ops, Task};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Once;
use std::time::{Duration, SystemTime};

mod common;
use common::{save, scene};

struct Env {
    dir: tempfile::TempDir,
}

static NO: AtomicBool = AtomicBool::new(false);

impl Env {
    fn new() -> Env {
        static BIN: Once = Once::new();
        // Fuori da Windows il Cestino di prova sta nella stessa cartella temporanea delle foto.
        BIN.call_once(|| std::env::set_var("XDG_DATA_HOME", std::env::temp_dir().join(format!("demess-cestino-{}", std::process::id()))));
        let e = Env { dir: tempfile::tempdir().unwrap() };
        fs::create_dir(e.root()).unwrap();
        e
    }
    fn root(&self) -> PathBuf {
        self.dir.path().join("Foto")
    }
    fn lib(&self) -> Library {
        let l = Library::open(&self.root(), &self.dir.path().join("dati")).unwrap();
        l.scan(&Task { report: &|_| {}, cancel: &NO }).unwrap();
        l
    }
    fn photo(&self, rel: &str, seed: u32) -> PathBuf {
        let p = self.root().join(rel);
        save(&scene(seed, 0), &p);
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        fs::File::options().write(true).open(&p).unwrap().set_modified(old).unwrap();
        p
    }
    /// Contenuto e data di ogni file.
    fn snapshot(&self) -> BTreeMap<String, (Vec<u8>, SystemTime)> {
        let files = walkdir::WalkDir::new(self.root()).into_iter().flatten().filter(|e| e.file_type().is_file());
        files
            .map(|e| {
                let rel = e.path().strip_prefix(self.root()).unwrap().to_string_lossy().replace('\\', "/");
                (rel, (fs::read(e.path()).unwrap(), e.metadata().unwrap().modified().unwrap()))
            })
            .collect()
    }
    fn names(&self) -> Vec<String> {
        self.snapshot().into_keys().collect()
    }
}

fn run(lib: &Library, target: Target, keep: bool) -> ConvertReport {
    let ids: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
    let task = Task { report: &|_| {}, cancel: &NO };
    convert::run(lib, &ids, Options { target, quality: 92, keep }, &task).unwrap()
}

fn undo(lib: &Library, batch: i64) -> ops::UndoReport {
    ops::undo(lib, batch, &Task { report: &|_| {}, cancel: &NO }).unwrap()
}

fn index(lib: &Library) -> Vec<String> {
    let mut v: Vec<String> = lib.list(None).into_iter().map(|f| f.rel).collect();
    v.sort();
    v
}

#[test]
fn jpegs_go_to_jxl_and_come_back_identical() {
    let e = Env::new();
    e.photo("Mare/IMG_1.jpg", 1);
    e.photo("Mare/IMG_2.JPEG", 2);
    e.photo("sciolta.jpg", 3);
    fs::write(e.root().join("Mare/IMG_1.jpg.json"), r#"{"photoTakenTime":{"timestamp":"1690000000"}}"#).unwrap();
    fs::write(e.root().join("Mare/clip.mp4"), "video").unwrap();
    let before = e.snapshot();
    let lib = e.lib();
    let id = lib.list(Some("Mare")).iter().find(|f| f.name == "IMG_1.jpg").unwrap().id;
    let taken = lib.get(id).unwrap().meta.taken;

    let r = run(&lib, Target::Jxl, false);
    assert_eq!((r.converted, r.exact, r.larger, r.skipped.len()), (3, 3, 0, 0), "{r:?}");
    assert!(r.after < r.before);
    assert_eq!(e.names(), ["Mare/IMG_1.jxl", "Mare/IMG_1.jxl.json", "Mare/IMG_2.jxl", "Mare/clip.mp4", "sciolta.jxl"]);
    assert_eq!(index(&lib), ["Mare/IMG_1.jxl", "Mare/IMG_2.jxl", "Mare/clip.mp4", "sciolta.jxl"]);
    // Stesso identificativo e stessa data, anche dopo una nuova lettura della cartella.
    assert_eq!((lib.get(id).unwrap().name.as_str(), lib.get(id).unwrap().meta.taken), ("IMG_1.jxl", taken));
    let again = lib.scan(&Task { report: &|_| {}, cancel: &NO }).unwrap();
    assert_eq!((again.added, again.removed), (0, 0));

    // Riportate in JPG: gli stessi byte di partenza.
    let r = run(&lib, Target::Jpg, false);
    assert_eq!((r.converted, r.exact), (3, 3), "{r:?}");
    let after = e.snapshot();
    for (old, new) in [("Mare/IMG_1.jpg", "Mare/IMG_1.jpg"), ("Mare/IMG_2.JPEG", "Mare/IMG_2.jpg"), ("sciolta.jpg", "sciolta.jpg")] {
        assert_eq!(before[old], after[new], "{old}");
    }
    let h = ops::history(&lib).unwrap();
    assert_eq!((h[0].label.as_str(), h[0].files), ("Convertite 3 foto in JPG", 3));
}

#[test]
fn undo_restores_everything_even_without_the_bin() {
    let e = Env::new();
    e.photo("Mare/a.jpg", 4);
    let p = e.photo("Mare/b.png", 5);
    fs::write(e.root().join("Mare/a.jpg.json"), "{}").unwrap();
    let before = e.snapshot();
    let lib = e.lib();
    let r = run(&lib, Target::Jxl, false);
    assert_eq!((r.converted, r.exact), (2, 1), "{r:?}");
    let u = undo(&lib, r.batch.unwrap());
    assert!(u.skipped.is_empty(), "{u:?}");
    assert_eq!(e.snapshot(), before);
    assert_eq!(index(&lib), ["Mare/a.jpg", "Mare/b.png"]);

    // Cestino svuotato: il JPG si rifà dal JXL, il PNG no e la sua copia resta.
    let r = run(&lib, Target::Jxl, false);
    let db = walkdir::WalkDir::new(e.dir.path().join("dati")).into_iter().flatten().find(|f| f.file_name() == "index.db").unwrap();
    let db = rusqlite::Connection::open(db.path()).unwrap();
    let mut q = db.prepare("SELECT dst FROM ops WHERE kind='trash' AND batch=?1").unwrap();
    for place in q.query_map([r.batch.unwrap()], |r| r.get::<_, String>(0)).unwrap().flatten().filter(|p| !p.is_empty()) {
        fs::remove_file(place).unwrap();
    }
    let u = undo(&lib, r.batch.unwrap());
    assert_eq!(e.names(), ["Mare/a.jpg", "Mare/a.jpg.json", "Mare/b.jxl"], "{u:?}");
    assert_eq!(e.snapshot()["Mare/a.jpg"], before["Mare/a.jpg"]);
    assert_eq!(u.skipped.len(), 2, "{u:?}");
    assert!(!p.exists());
}

#[test]
fn keeping_the_originals_avoids_existing_names() {
    let e = Env::new();
    e.photo("a.jpg", 6);
    e.photo("a.png", 7);
    fs::write(e.root().join("a.xmp"), "<x/>").unwrap();
    let before = e.snapshot();
    let lib = e.lib();
    let r = run(&lib, Target::Jxl, true);
    assert_eq!(r.converted, 2, "{r:?}");
    assert_eq!(e.names(), ["a (1).jxl", "a (1).xmp", "a.jpg", "a.jxl", "a.png", "a.xmp"]);
    assert_eq!(index(&lib).len(), 4);
    let u = undo(&lib, r.batch.unwrap());
    assert!(u.skipped.is_empty(), "{u:?}");
    assert_eq!(e.snapshot(), before);
    assert_eq!(index(&lib), ["a.jpg", "a.png"]);
}

#[test]
fn png_round_trip_keeps_every_pixel() {
    let e = Env::new();
    let p = e.photo("a.png", 8);
    let pixels = image::open(&p).unwrap();
    let lib = e.lib();
    assert_eq!(run(&lib, Target::Jxl, false).converted, 1);
    assert_eq!(run(&lib, Target::Png, false).converted, 1);
    assert_eq!(image::open(&p).unwrap(), pixels);
    let r = run(&lib, Target::Jpg, false);
    assert_eq!((r.converted, r.exact), (1, 0));
    assert_eq!(e.names(), ["a.jpg"]);
}

#[test]
fn unsuitable_files_stay_as_they_are() {
    let e = Env::new();
    let small = e.root().join("rotta.jpg");
    fs::write(&small, b"\xFF\xD8non sono un jpeg").unwrap();
    fs::write(e.root().join("grezza.dng"), "raw").unwrap();
    e.photo("cambiata.jpg", 9);
    let lib = e.lib();
    fs::write(e.root().join("cambiata.jpg"), "altro").unwrap();
    let before = e.snapshot();
    let r = run(&lib, Target::Jxl, false);
    assert_eq!((r.converted, r.batch, r.skipped.len()), (0, None, 2), "{r:?}");
    assert_eq!(e.snapshot(), before);
    assert!(ops::history(&lib).unwrap().is_empty());
}

/// Le foto in movimento di Google e Samsung hanno un video in coda al JPEG.
#[test]
fn data_after_the_jpeg_survives() {
    let e = Env::new();
    let p = e.photo("PXL_1.MP.jpg", 11);
    let mut b = fs::read(&p).unwrap();
    let mut x = 1u32;
    b.extend((0..3_000_000).map(|_| {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 24) as u8
    }));
    fs::write(&p, &b).unwrap();
    let lib = e.lib();
    let r = run(&lib, Target::Jxl, false);
    assert_eq!((r.converted, r.exact), (1, 1), "{r:?}");
    assert_eq!(run(&lib, Target::Jpg, false).exact, 1);
    assert_eq!(fs::read(&p).unwrap(), b);
}

#[test]
fn cancelled_conversions_change_nothing() {
    let e = Env::new();
    e.photo("a.jpg", 10);
    let lib = e.lib();
    let ids: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
    let stop = AtomicBool::new(true);
    let o = Options { target: Target::Jxl, quality: 92, keep: false };
    let r = convert::run(&lib, &ids, o, &Task { report: &|_| {}, cancel: &stop }).unwrap();
    assert!(r.cancelled && r.batch.is_none() && Path::new(&e.root().join("a.jpg")).exists());
}
