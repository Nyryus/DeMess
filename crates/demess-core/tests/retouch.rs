//! Prove dei ritocchi su disco: file nuovo, metadati, annullamento e proposta in Unmess.

mod common;

use demess_core::choices::{self, Choice};
use demess_core::library::Library;
use demess_core::retouch::{self, Edit, Request, Version};
use demess_core::similar::{self, Level, Options};
use demess_core::{drafts, ops, Task};
use exif::experimental::Writer;
use exif::{Context, Field, In, Tag, Value};
use image::{imageops, Rgb, RgbImage};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use tempfile::TempDir;

static NO: AtomicBool = AtomicBool::new(false);
fn task() -> Task<'static> {
    Task { report: &|_| {}, cancel: &NO }
}

fn open(tmp: &TempDir) -> (PathBuf, Library) {
    let root = tmp.path().join("foto");
    let lib = Library::open(&root, &tmp.path().join("dati")).unwrap();
    lib.scan(&task()).unwrap();
    (root, lib)
}

/// Un JPG come quelli dei telefoni: girato con l'EXIF, con miniatura incorporata e XMP di una foto in movimento.
fn phone_photo(path: &Path) {
    common::save(&common::scene(3, 0), path);
    let jpeg = fs::read(path).unwrap();
    let ascii = |tag, s: &str| Field { tag, ifd_num: In::PRIMARY, value: Value::Ascii(vec![s.as_bytes().to_vec()]) };
    let long = |tag, n| Field { tag, ifd_num: In::PRIMARY, value: Value::Long(vec![n]) };
    let fields = [
        ascii(Tag::Model, "Telefono"),
        ascii(Tag::DateTimeOriginal, "2023:05:14 18:12:33"),
        Field { tag: Tag::Orientation, ifd_num: In::PRIMARY, value: Value::Short(vec![6]) },
        long(Tag::PixelXDimension, 800),
        long(Tag::PixelYDimension, 600),
        Field { tag: Tag(Context::Exif, 0x927C), ifd_num: In::PRIMARY, value: Value::Undefined(vec![9; 40], 0) },
    ];
    let mut w = Writer::new();
    fields.iter().for_each(|f| w.push_field(f));
    let small = path.with_extension("tmp.jpg");
    RgbImage::from_pixel(16, 12, Rgb([1, 2, 3])).save(&small).unwrap();
    let thumb = fs::read(&small).unwrap();
    fs::remove_file(&small).unwrap();
    w.set_jpeg(&thumb, In::THUMBNAIL);
    let mut tiff = std::io::Cursor::new(vec![]);
    w.write(&mut tiff, false).unwrap();
    let mut out = vec![0xFF, 0xD8];
    let xmp = br#"<x:xmpmeta GCamera:MotionPhoto="1" xmp:Rating="4"><dc:subject><rdf:Bag><rdf:li>Anna &amp; Luca</rdf:li></rdf:Bag></dc:subject></x:xmpmeta>"#;
    for (head, body) in [(&b"Exif\0\0"[..], &tiff.into_inner()[..]), (b"http://ns.adobe.com/xap/1.0/\0", xmp)] {
        out.extend([0xFF, 0xE1]);
        out.extend(((2 + head.len() + body.len()) as u16).to_be_bytes());
        out.extend(head);
        out.extend(body);
    }
    out.extend(&jpeg[2..]);
    fs::write(path, out).unwrap();
}

#[test]
fn a_retouched_photo_is_a_new_file_that_can_be_undone() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("foto/Mare/IMG_1.jpg");
    phone_photo(&a);
    fs::write(a.with_extension("AAE"), "ritocchi di iOS").unwrap();
    fs::write(tmp.path().join("foto/Mare/IMG_1.jpg.json"), r#"{"geoData":{"latitude":44.3,"longitude":9.2}}"#).unwrap();
    // Un RAW già chiamato così: il nome va evitato, altrimenti sembrerebbero lo stesso scatto.
    fs::write(tmp.path().join("foto/Mare/IMG_1 Ritoccata.dng"), "raw").unwrap();
    let (root, lib) = open(&tmp);
    let original = fs::read(&a).unwrap();
    let id = lib.list(None).iter().find(|f| f.name == "IMG_1.jpg").unwrap().id;

    // Dritta è 600×800: metà larghezza e un quarto di altezza.
    let edit = Edit { x: 0.5, y: 0.5, w: 0.5, h: 0.25, ..Edit::NONE };
    let broken = Request { id, version: Version::Edit(Edit { w: f64::NAN, ..edit }) };
    let r = retouch::save(&lib, &[Request { id, version: Version::Edit(edit) }, broken], &task()).unwrap();
    assert_eq!((r.saved.len(), r.errors.len()), (1, 1), "{:?}", r.errors);
    assert_eq!(fs::read(&a).unwrap(), original);

    let new = lib.get(r.saved[0].id).unwrap();
    assert_eq!((new.rel.as_str(), new.meta.width, new.meta.height, new.meta.orientation), ("Mare/IMG_1 ritoccata 2.jpg", 300, 200, 1));
    let old = lib.get(id).unwrap().meta;
    assert_eq!((new.meta.taken, new.meta.camera.clone(), new.meta.gps()), (old.taken, old.camera.clone(), old.gps()));
    assert_eq!((new.meta.rating, new.meta.keywords), (Some(4), vec!["Anna & Luca".to_string()]));
    assert!(old.gps().is_some());
    assert!(!root.join("Mare/IMG_1 ritoccata 2.AAE").exists());

    let path = lib.abs(&new.rel);
    let bytes = fs::read(&path).unwrap();
    assert!(!bytes.windows(11).any(|w| w == b"MotionPhoto"));
    let e = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&bytes)).unwrap();
    let n = |t| e.get_field(t, In::PRIMARY).and_then(|f| f.value.get_uint(0));
    assert_eq!((n(Tag::PixelXDimension), n(Tag::PixelYDimension), n(Tag::Orientation)), (Some(300), Some(200), Some(1)));
    assert!(e.fields().all(|f| f.ifd_num == In::PRIMARY), "la miniatura vecchia non deve restare");

    // I pixel sono quelli del centro della foto dritta.
    let whole = imageops::rotate90(&image::load_from_memory(&original).unwrap().into_rgb8());
    let want = imageops::crop_imm(&whole, 150, 300, 300, 200).to_image();
    let got = image::load_from_memory(&bytes).unwrap().into_rgb8();
    let off: f64 = want.as_raw().iter().zip(got.as_raw()).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / want.as_raw().len() as f64;
    assert!(off < 3.0, "{off}");

    let u = ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert!(u.skipped.is_empty(), "{:?}", u.skipped);
    assert!(!path.exists() && !root.join("Mare/IMG_1 ritoccata 2.jpg.json").exists() && a.exists());
    assert!(lib.get(new.id).is_none());
}

#[test]
fn undo_never_removes_the_only_version_left() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("foto/A/IMG_1.png");
    common::save(&common::scene(1, 0), &a);
    let (root, lib) = open(&tmp);
    let id = lib.list(None)[0].id;
    let edit = Edit { turns: 1, angle: 2.0, ..Edit::NONE };
    let r = retouch::save(&lib, &[Request { id, version: Version::Edit(edit) }], &task()).unwrap();
    let new = root.join("A/IMG_1 ritoccata.png");
    assert!(new.exists(), "{:?}", r.errors);
    fs::remove_file(&a).unwrap();
    let u = ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert_eq!((u.restored, u.skipped.len()), (0, 1));
    assert!(new.exists());
}

#[test]
fn unmess_proposes_a_straightened_version_once() {
    let tmp = tempfile::tempdir().unwrap();
    // Due scatti storti di una facciata con le finestre tutte diverse.
    let tilted = |shift: f32| {
        let (s, c) = f32::to_radians(-4.0).sin_cos();
        RgbImage::from_fn(1200, 900, |x, y| {
            let (dx, dy) = (x as f32 - 600.0 + shift, y as f32 - 450.0);
            let (u, v) = (dx * c - dy * s + 2000.0, dx * s + dy * c + 2000.0);
            let (i, j) = ((u / 120.0) as u32, (v / 170.0) as u32);
            let shade = (i * 7919 + j * 104_729).wrapping_mul(2_654_435_761) >> 25;
            if u % 120.0 < 60.0 && v % 170.0 < 110.0 { Rgb([shade as u8, 40, 60]) } else { Rgb([200, 190, 170]) }
        })
    };
    common::save(&tilted(0.0), &tmp.path().join("foto/A/IMG_20230514_100000.png"));
    common::save(&tilted(9.0), &tmp.path().join("foto/A/IMG_20230514_100003.png"));
    let (_, lib) = open(&tmp);
    let find = |retouch| {
        let ids: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
        similar::find(&lib, &ids, Options { minutes: 10, level: Level::Wide, undated: false, remember: true, retouch }, &task()).unwrap()
    };
    assert!(find(false).sets[0].proposal.is_none());
    let u = find(true);
    let set = &u.sets[0];
    let p = set.proposal.as_ref().unwrap();
    assert_eq!(p.shot, set.best);
    assert!((p.edit.angle + 4.0).abs() < 0.5 && p.edit.w < 1.0, "{p:?}");
    assert_eq!(lib.list(None).len(), 2, "proporre non deve scrivere nulla");

    let best = set.shots[set.best].file.id;
    let other = set.shots[1 - set.best].file.id;
    let r = retouch::save(&lib, &[Request { id: best, version: Version::Edit(p.edit) }], &task()).unwrap();
    choices::remember(&lib, &[Choice { copies: false, kept: vec![best, other, r.saved[0].id], dropped: vec![] }]).unwrap();
    let again = find(true);
    assert_eq!((again.sets.len(), again.settled), (0, 1), "la foto salvata non deve riaprire il gruppo");
}

/// Salva come Microsoft Foto: un file temporaneo che prende il posto di quello aperto, qui senza metadati.
fn save_like_photos(file: &Path, img: &RgbImage) {
    let tmp = file.with_extension("tmp.jpg");
    img.save(&tmp).unwrap();
    fs::rename(&tmp, file).unwrap();
}

#[test]
fn a_version_from_another_program_becomes_a_new_file() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("foto/Mare/IMG_1.jpg");
    phone_photo(&a);
    let (root, lib) = open(&tmp);
    let original = fs::read(&a).unwrap();
    let old = lib.list(None)[0].clone();
    let id = old.id;

    let draft = drafts::prepare(&lib, id, Edit::NONE, false).unwrap();
    assert!(!draft.starts_with(&root) && draft.file_name().unwrap() == "IMG_1 ritoccata.jpg");
    assert_eq!(fs::read(&draft).unwrap(), original, "senza ritocchi di partenza la copia è identica");
    assert!(drafts::list(&lib, &[id]).is_empty(), "non è ancora stata ritoccata");

    let green = RgbImage::from_pixel(500, 400, Rgb([20, 160, 40]));
    save_like_photos(&draft, &green);
    let first = drafts::list(&lib, &[id]).remove(0);
    assert_eq!((first.width, first.height), (500, 400));
    // Riaprirla la riprende da dove era.
    assert_eq!(drafts::prepare(&lib, id, Edit { turns: 1, ..Edit::NONE }, false).unwrap(), draft);
    assert_eq!(drafts::list(&lib, &[id]), [first.clone()]);
    save_like_photos(&draft, &RgbImage::from_pixel(400, 400, Rgb([20, 40, 160])));
    let last = drafts::list(&lib, &[id]).remove(0);

    let ask = |hash: &str| retouch::save(&lib, &[Request { id, version: Version::Draft(hash.into()) }], &task()).unwrap();
    let r = ask(&first.hash);
    assert_eq!((r.saved.len(), r.errors.len()), (0, 1), "si salva solo quello che si è visto");
    let r = ask(&last.hash);
    assert_eq!((r.saved.len(), r.saved[0].request), (1, 0), "{:?}", r.errors);
    assert_eq!(fs::read(&a).unwrap(), original);
    let new = lib.get(r.saved[0].id).unwrap();
    assert_eq!((new.rel.as_str(), new.meta.width, new.meta.height, new.meta.orientation), ("Mare/IMG_1 ritoccata.jpg", 400, 400, 1));
    assert_eq!((new.meta.taken, new.meta.camera, new.meta.rating), (old.meta.taken, old.meta.camera, Some(4)));
    let px = image::open(root.join("Mare/IMG_1 ritoccata.jpg")).unwrap().into_rgb8()[(200, 200)];
    assert!(px[2] > 150 && px[1] < 50, "{px:?}");
    assert!(!draft.exists());
    ops::undo(&lib, r.batch.unwrap(), &task()).unwrap();
    assert!(a.exists() && lib.list(None).len() == 1);
}

#[test]
fn a_working_copy_starts_from_the_proposal_and_can_start_over() {
    let tmp = tempfile::tempdir().unwrap();
    phone_photo(&tmp.path().join("foto/IMG_1.jpg"));
    common::save(&common::scene(2, 0), &tmp.path().join("foto/IMG_2.bmp"));
    let (_, lib) = open(&tmp);
    let id = |n: &str| lib.list(None).iter().find(|f| f.name == n).unwrap().id;
    let half = Edit { w: 0.5, h: 0.5, ..Edit::NONE };
    let draft = drafts::prepare(&lib, id("IMG_1.jpg"), half, false).unwrap();
    assert_eq!(image::image_dimensions(&draft).unwrap(), (300, 400));
    save_like_photos(&draft, &RgbImage::new(50, 50));
    let draft = drafts::prepare(&lib, id("IMG_1.jpg"), Edit::NONE, true).unwrap();
    assert_eq!(image::image_dimensions(&draft).unwrap(), (800, 600));
    assert!(drafts::list(&lib, &[id("IMG_1.jpg")]).is_empty());
    let other = drafts::prepare(&lib, id("IMG_2.bmp"), Edit::NONE, false).unwrap();
    assert_eq!(other.file_name().unwrap(), "IMG_2 ritoccata.png");

    // Si tolgono solo quelle vecchie.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400);
    for f in fs::read_dir(other.parent().unwrap()).unwrap() {
        fs::File::options().write(true).open(f.unwrap().path()).unwrap().set_modified(old).unwrap();
    }
    drafts::purge(&lib);
    assert!(draft.exists() && !other.exists());
}
