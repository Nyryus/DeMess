//! Prove sul disco: aprire, aggiungere, spostare, rinominare e annullare.

use demess_core::library::Library;
use demess_core::ops::{self, Assignment, Mode};
use demess_core::plan::{analyze, Plan, Source};
use demess_core::Task;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use tempfile::TempDir;

static NO: AtomicBool = AtomicBool::new(false);
fn task() -> Task<'static> {
    Task { report: &|_| {}, cancel: &NO }
}

struct World {
    _tmp: TempDir,
    root: PathBuf,
    source: PathBuf,
    data: PathBuf,
}

fn photo(p: &Path, seed: u8) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8 * 3, y as u8 * 4, seed])).save(p).unwrap();
}

fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let p = |n: &str| tmp.path().join(n);
    let w = World { root: p("foto"), source: p("telefono"), data: p("dati"), _tmp: tmp };
    photo(&w.root.join("Viaggi/Conero/IMG_20220810_100000.jpg"), 1);
    photo(&w.root.join("Viaggi/Conero/IMG_20220810_100100.jpg"), 2);
    photo(&w.root.join("Compleanno/a.png"), 3);
    photo(&w.root.join("sciolta_20210101_120000.jpg"), 4);
    fs::write(w.root.join("Compleanno/note.txt"), "x").unwrap();
    fs::create_dir_all(w.root.join("Vuoto")).unwrap();
    for i in 0..14u8 {
        photo(&w.source.join(format!("DCIM/IMG_20230514_10{i:02}00.jpg")), 100 + i);
    }
    fs::write(w.source.join("DCIM/IMG_20230514_100000.xmp"), "<x/>").unwrap();
    w
}

/// Tutti i file con il loro contenuto: due stati uguali sono davvero uguali.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .map(|e| e.unwrap())
        .map(|e| (e.path().to_path_buf(), e.file_type().is_file().then(|| fs::read(e.path()).unwrap())))
        .collect()
}

fn open(w: &World) -> Library {
    let lib = Library::open(&w.root, &w.data).unwrap();
    lib.scan(&task()).unwrap();
    lib
}

fn accept(plan: &Plan) -> Vec<Assignment> {
    let picks = plan.groups.iter().flat_map(|g| g.items.iter().map(|i| (*i, g.candidates[0].album.clone())));
    picks.filter(|(i, _)| plan.items[*i].duplicate_of.is_none()).map(|(item, album)| Assignment { item, album }).collect()
}

/// L'indice in memoria deve coincidere con quello che si otterrebbe rileggendo tutto da capo.
fn assert_index_matches_disk(w: &World, lib: &Library) {
    let rels = |l: &Library| l.list(None).into_iter().map(|f| (f.rel, f.size, f.hash)).collect::<Vec<_>>();
    let fresh_data = tempfile::tempdir().unwrap();
    let fresh = Library::open(&w.root, fresh_data.path()).unwrap();
    fresh.scan(&task()).unwrap();
    assert_eq!(rels(lib), rels(&fresh));
    let albums = |l: &Library| l.albums().into_iter().map(|a| (a.path, a.photos)).filter(|a| !a.0.is_empty()).collect::<Vec<_>>();
    assert_eq!(albums(lib), albums(&fresh));
}

#[test]
fn existing_folder_is_opened_as_is() {
    let w = world();
    let before = snapshot(&w.root);
    let lib = open(&w);
    // Le miniature si preparano solo per l'album aperto.
    lib.warm_thumbnails("Viaggi/Conero", &task()).unwrap();
    let thumbs = walkdir::WalkDir::new(w.data.join("thumbs")).into_iter().filter(|e| e.as_ref().unwrap().file_type().is_file());
    assert_eq!(thumbs.count(), 2);
    let albums: Vec<_> = lib.albums().into_iter().map(|a| (a.path, a.photos)).collect();
    let expect = [("", 1), ("Compleanno", 1), ("Viaggi", 0), ("Viaggi/Conero", 2), ("Vuoto", 0)];
    assert_eq!(albums, expect.map(|(a, n)| (a.to_string(), n)));
    assert_eq!(before, snapshot(&w.root), "aprire una cartella non deve cambiare nulla");

    // Alla seconda apertura non c'è niente da rileggere.
    drop(lib);
    let r = Library::open(&w.root, &w.data).unwrap().scan(&task()).unwrap();
    assert_eq!((r.added, r.removed, r.total), (0, 0, 4));
}

#[test]
fn the_open_album_is_read_first() {
    let w = world();
    for i in 0..300 {
        fs::create_dir_all(w.root.join("Altro")).unwrap();
        fs::copy(w.root.join("Compleanno/a.png"), w.root.join(format!("Altro/{i}.png"))).unwrap();
    }
    let lib = Library::open(&w.root, &w.data).unwrap();
    lib.focus(Some("Viaggi/Conero"));
    lib.scan(&task()).unwrap();
    let first: Vec<_> = lib.list(None).into_iter().filter(|f| f.id <= 2).map(|f| f.album).collect();
    assert_eq!(first, ["Viaggi/Conero", "Viaggi/Conero"]);
    assert_index_matches_disk(&w, &lib);
}

#[test]
fn scan_follows_outside_changes() {
    let w = world();
    let lib = open(&w);
    fs::remove_file(w.root.join("Compleanno/a.png")).unwrap();
    photo(&w.root.join("Nuovo/b.jpg"), 9);
    let r = lib.scan(&task()).unwrap();
    assert_eq!((r.added, r.removed), (1, 1));
    assert_index_matches_disk(&w, &lib);
    // Se la cartella sparisce (disco scollegato) l'indice non viene svuotato.
    fs::rename(&w.root, w.root.with_extension("via")).unwrap();
    assert!(lib.scan(&task()).is_err());
    assert_eq!(lib.list(None).len(), 4);
}

#[test]
fn add_copies_with_companions_and_undo_restores_everything() {
    let w = world();
    let lib = open(&w);
    let (root, source) = (snapshot(&w.root), snapshot(&w.source));
    let plan = analyze(&lib, Source::Paths(vec![w.source.clone()]), &task()).unwrap();
    assert_eq!((plan.items.len(), plan.groups.len()), (14, 1));
    assert_eq!(plan.groups[0].candidates[0].album, "2023-05-14");
    let r = ops::apply(&lib, &plan, &accept(&plan), Mode::Copy, &task()).unwrap();
    assert_eq!((r.copied, r.errors.len()), (14, 0));
    assert_eq!(source, snapshot(&w.source), "gli originali non si toccano");
    assert!(w.root.join("2023-05-14/IMG_20230514_100000.xmp").exists());
    assert_index_matches_disk(&w, &lib);

    // Aggiungerle di nuovo: sono tutte già presenti.
    let again = analyze(&lib, Source::Paths(vec![w.source.clone()]), &task()).unwrap();
    assert!(again.items.iter().all(|i| i.duplicate_of.as_deref().is_some_and(|d| d.starts_with("2023-05-14/"))));

    let u = ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert_eq!(u.skipped, Vec::<String>::new());
    assert_eq!(root, snapshot(&w.root));
    assert_index_matches_disk(&w, &lib);
    assert!(ops::undo(&lib, r.batch.unwrap(), &task()).is_err());
}

#[test]
fn an_added_folder_can_keep_its_layout() {
    let w = world();
    photo(&w.source.join("Web/Gara/IMG_20231007_100000.jpg"), 50);
    photo(&w.source.join("sciolta.png"), 51);
    let lib = open(&w);
    let mut plan = analyze(&lib, Source::Paths(vec![w.source.clone()]), &task()).unwrap();
    assert!(plan.groups.iter().all(|g| !g.candidates[0].album.contains("DCIM") && !g.candidates[0].album.contains("Web")));
    plan.groups = std::mem::take(&mut plan.kept);
    let r = ops::apply(&lib, &plan, &accept(&plan), Mode::Copy, &task()).unwrap();
    assert_eq!((r.copied, r.errors.len()), (16, 0));
    for f in ["DCIM/IMG_20230514_100000.jpg", "Web/Gara/IMG_20231007_100000.jpg", "telefono/sciolta.png"] {
        assert!(w.root.join(f).exists(), "{f}");
    }
    assert_index_matches_disk(&w, &lib);

    // Le foto già in libreria e i file scelti uno per uno non hanno una disposizione da tenere.
    let one = analyze(&lib, Source::Paths(vec![w.source.join("sciolta.png")]), &task()).unwrap();
    assert!(one.kept.is_empty());
}

#[test]
fn undo_keeps_a_copy_whose_original_is_gone() {
    let w = world();
    let lib = open(&w);
    let plan = analyze(&lib, Source::Paths(vec![w.source.clone()]), &task()).unwrap();
    let r = ops::apply(&lib, &plan, &accept(&plan), Mode::Copy, &task()).unwrap();
    fs::remove_file(w.source.join("DCIM/IMG_20230514_100300.jpg")).unwrap();
    let u = ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert_eq!(u.skipped.len(), 1);
    assert!(w.root.join("2023-05-14/IMG_20230514_100300.jpg").exists());
    assert_index_matches_disk(&w, &lib);
}

#[test]
fn move_from_outside_and_back() {
    let w = world();
    let lib = open(&w);
    let (root, source) = (snapshot(&w.root), snapshot(&w.source));
    let plan = analyze(&lib, Source::Paths(vec![w.source.clone()]), &task()).unwrap();
    let r = ops::apply(&lib, &plan, &accept(&plan), Mode::Move, &task()).unwrap();
    assert_eq!(r.moved, 14);
    assert_eq!(fs::read_dir(w.source.join("DCIM")).unwrap().count(), 0);
    ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert_eq!((root, source), (snapshot(&w.root), snapshot(&w.source)));
    assert_index_matches_disk(&w, &lib);
}

#[test]
fn name_clashes_never_overwrite() {
    let w = world();
    photo(&w.root.join("Album/IMG_1.jpg"), 50);
    photo(&w.root.join("IMG_1.JPG"), 51);
    photo(&w.root.join("IMG_1.png"), 52);
    fs::write(w.root.join("IMG_1.xmp"), "x").unwrap();
    let lib = open(&w);
    let before = snapshot(&w.root);
    let ids: Vec<i64> = lib.list(Some("")).into_iter().filter(|f| f.name.starts_with("IMG_1")).map(|f| f.id).collect();
    // Il nome dell'album è scritto con altre maiuscole: deve finire in quello esistente.
    let r = ops::move_to_album(&lib, &ids, "album", &task()).unwrap();
    assert_eq!(r.moved, 2, "{:?}", r.errors);
    let mut names: Vec<_> = fs::read_dir(w.root.join("Album")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["IMG_1 (1).JPG", "IMG_1 (1).png", "IMG_1 (1).xmp", "IMG_1.jpg"]);
    assert_eq!(fs::read(w.root.join("Album/IMG_1.jpg")).unwrap(), *before[&w.root.join("Album/IMG_1.jpg")].as_ref().unwrap());
    assert_index_matches_disk(&w, &lib);
    ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert_eq!(before, snapshot(&w.root));
}

#[test]
fn rename_album_and_undo() {
    let w = world();
    let lib = open(&w);
    let before = snapshot(&w.root);
    assert!(ops::rename_album(&lib, "Compleanno", "Vuoto").is_err());
    assert!(ops::rename_album(&lib, "Viaggi", "Viaggi/Altro").is_err());
    assert!(ops::rename_album(&lib, "Compleanno", "../fuori").is_err());
    assert_eq!(ops::history(&lib).unwrap().len(), 0);
    ops::rename_album(&lib, "Viaggi", "Gite").unwrap();
    assert!(w.root.join("Gite/Conero/IMG_20220810_100000.jpg").exists());
    assert_index_matches_disk(&w, &lib);
    let id = ops::history(&lib).unwrap()[0].id;
    ops::undo(&lib, id, &task()).unwrap();
    assert_eq!(before, snapshot(&w.root));
    assert_index_matches_disk(&w, &lib);
}

#[test]
fn bad_album_names_change_nothing() {
    let w = world();
    let lib = open(&w);
    let before = snapshot(&w.root);
    let id = lib.list(Some(""))[0].id;
    for bad in ["../fuori", "a:b", "", "CON"] {
        assert!(ops::move_to_album(&lib, &[id], bad, &task()).is_err(), "{bad}");
    }
    assert_eq!(before, snapshot(&w.root));
}

#[test]
fn cancelling_leaves_a_consistent_state() {
    let w = world();
    let lib = open(&w);
    let plan = analyze(&lib, Source::Paths(vec![w.source.clone()]), &task()).unwrap();
    let cancel = AtomicBool::new(false);
    let stop_after_five = |p: demess_core::Progress| {
        if p.done == 5 {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    };
    let t = Task { report: &stop_after_five, cancel: &cancel };
    let r = ops::apply(&lib, &plan, &accept(&plan), Mode::Copy, &t).unwrap();
    assert!(r.cancelled && r.copied < 14);
    assert_index_matches_disk(&w, &lib);
    ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert!(!w.root.join("2023-05-14").exists());
}

#[test]
fn create_album_and_undo() {
    let w = world();
    let lib = open(&w);
    let before = snapshot(&w.root);
    for bad in ["Vuoto", "vuoto/", "../fuori", "a:b", ""] {
        assert!(ops::create_album(&lib, bad).is_err(), "{bad}");
    }
    assert_eq!(ops::history(&lib).unwrap().len(), 0);
    // Le cartelle che esistono già tengono le loro maiuscole.
    let r = ops::create_album(&lib, "viaggi/Umbria/Assisi").unwrap();
    assert_eq!(r.album, "Viaggi/Umbria/Assisi");
    assert!(w.root.join("Viaggi/Umbria/Assisi").is_dir());
    assert_index_matches_disk(&w, &lib);
    assert_eq!(ops::undo(&lib, r.batch, &task()).unwrap().skipped, Vec::<String>::new());
    assert_eq!(before, snapshot(&w.root));
    assert_index_matches_disk(&w, &lib);

    // Se intanto ci è finito dentro qualcosa la cartella resta, e si dice perché.
    let r = ops::create_album(&lib, "Nuova").unwrap();
    fs::write(w.root.join("Nuova/note.txt"), "x").unwrap();
    assert_eq!(ops::undo(&lib, r.batch, &task()).unwrap().skipped.len(), 1);
    assert!(w.root.join("Nuova/note.txt").exists());
    assert_index_matches_disk(&w, &lib);
}

#[test]
fn delete_album_only_when_empty_and_undo() {
    let w = world();
    fs::create_dir_all(w.root.join("Note")).unwrap();
    fs::write(w.root.join("Note/.nascosto"), "x").unwrap();
    fs::create_dir_all(w.root.join("Fuori/Dentro")).unwrap();
    let lib = open(&w);
    let before = snapshot(&w.root);
    // Con foto, con altre cartelle anche vuote, con file che DeMess non mostra, fuori dalla libreria.
    for full in ["Viaggi/Conero", "Viaggi", "Fuori", "Note", "", "..", "../telefono", "Inesistente"] {
        assert!(ops::delete_album(&lib, full).is_err(), "{full}");
    }
    assert!(ops::delete_album(&lib, "Note").unwrap_err().to_string().contains(".nascosto"));
    assert_eq!(before, snapshot(&w.root));
    assert_eq!(ops::history(&lib).unwrap().len(), 0);

    let batch = ops::delete_album(&lib, "Fuori/Dentro").unwrap();
    assert!(!w.root.join("Fuori/Dentro").exists());
    assert_index_matches_disk(&w, &lib);
    // Ora è vuota anche quella che la conteneva. Annullare la prima le rimette entrambe.
    ops::delete_album(&lib, "Fuori").unwrap();
    assert_index_matches_disk(&w, &lib);
    ops::undo(&lib, batch, &task()).unwrap();
    assert_eq!(before, snapshot(&w.root));
    assert_index_matches_disk(&w, &lib);

    // Cancellata da un altro programma: sparisce anche dall'elenco.
    fs::remove_dir(w.root.join("Vuoto")).unwrap();
    assert!(ops::delete_album(&lib, "Vuoto").is_err());
    assert_index_matches_disk(&w, &lib);
}

#[test]
fn move_album_and_undo() {
    let w = world();
    photo(&w.root.join("Vuoto/Compleanno/b.png"), 60);
    let lib = open(&w);
    let before = snapshot(&w.root);
    let bad = [
        ("Viaggi", "Viaggi"),
        ("Viaggi", "Viaggi/Conero"),
        ("Viaggi/Conero", "Viaggi"),
        ("Viaggi", ""),
        ("Compleanno", "Vuoto"), // lì ce n'è già una con lo stesso nome
        ("", "Vuoto"),
        ("Inesistente", "Vuoto"),
        ("Compleanno", "Inesistente"),
        ("../telefono", ""),
        ("Compleanno", ".."),
    ];
    for (album, into) in bad {
        assert!(ops::move_album(&lib, album, into).is_err(), "{album} in {into}");
    }
    assert_eq!(before, snapshot(&w.root));
    assert_eq!(ops::history(&lib).unwrap().len(), 0);

    // Con le sottocartelle e i file che DeMess non mostra.
    let ids = |l: &Library| l.list(None).into_iter().map(|f| (f.id, f.name)).collect::<BTreeMap<_, _>>();
    let same = ids(&lib);
    let a = ops::move_album(&lib, "Viaggi", "Compleanno").unwrap();
    assert_eq!(a.album, "Compleanno/Viaggi");
    assert!(w.root.join("Compleanno/Viaggi/Conero/IMG_20220810_100000.jpg").exists());
    assert_index_matches_disk(&w, &lib);
    let b = ops::move_album(&lib, "Compleanno/Viaggi/Conero", "").unwrap();
    assert_eq!(b.album, "Conero");
    assert_index_matches_disk(&w, &lib);
    assert_eq!(same, ids(&lib));

    ops::undo(&lib, b.batch, &task()).unwrap();
    ops::undo(&lib, a.batch, &task()).unwrap();
    assert_eq!(before, snapshot(&w.root));
    assert_index_matches_disk(&w, &lib);
}

#[test]
fn album_cover_is_the_oldest_photo() {
    let w = world();
    let lib = open(&w);
    let cover = |p: &str| lib.albums().into_iter().find(|a| a.path == p).unwrap().cover.map(|f| f.name);
    assert_eq!(cover("Viaggi/Conero").as_deref(), Some("IMG_20220810_100000.jpg"));
    assert_eq!(cover("Viaggi"), None);
}
