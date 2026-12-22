//! Aggiungere foto che nella libreria ci sono già.

mod common;

use demess_core::library::Library;
use demess_core::plan::{analyze, Plan, Source};
use demess_core::Task;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

static NO: AtomicBool = AtomicBool::new(false);
fn task() -> Task<'static> {
    Task { report: &|_| {}, cancel: &NO }
}

/// Come fa WhatsApp: più piccola, più compressa, senza metadati.
fn whatsapp(seed: u32, shift: u32, path: &Path) {
    let small = imageops::resize(&common::scene(seed, shift), 640, 480, FilterType::CatmullRom);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    JpegEncoder::new_with_quality(fs::File::create(path).unwrap(), 60).encode_image(&small).unwrap();
}

fn run(prepare: impl Fn(&Path, &Path)) -> Plan {
    let tmp = tempfile::tempdir().unwrap();
    let [root, source, data] = ["foto", "telefono", "dati"].map(|n| tmp.path().join(n));
    prepare(&root, &source);
    let lib = Library::open(&root, &data).unwrap();
    lib.scan(&task()).unwrap();
    analyze(&lib, Source::Paths(vec![source]), &task()).unwrap()
}

/// Nome, album in cui c'è già, file identico.
fn found(p: &Plan) -> Vec<(String, Option<String>, bool)> {
    let mut v: Vec<_> = p
        .items
        .iter()
        .map(|i| (i.name.clone(), i.existing.as_ref().map(|f| f.album.clone()), i.duplicate_of.is_some()))
        .collect();
    v.sort();
    v
}

#[test]
fn copies_and_recompressed_versions_are_recognised_in_any_album() {
    let p = run(|root, source| {
        common::save(&common::scene(1, 0), &root.join("Mare/IMG_20230514_100000.jpg"));
        common::save(&common::scene(2, 0), &root.join("Viaggi/Roma/IMG_20230602_090000.jpg"));
        fs::create_dir_all(source).unwrap();
        fs::copy(root.join("Mare/IMG_20230514_100000.jpg"), source.join("a.jpg")).unwrap();
        fs::copy(root.join("Mare/IMG_20230514_100000.jpg"), source.join("b.jpg")).unwrap();
        whatsapp(2, 0, &source.join("IMG-20230610-WA0001.jpg"));
        // Stessi pixel in un altro formato, come dopo una conversione.
        common::save(&common::scene(2, 0), &source.join("c.png"));
        whatsapp(3, 0, &source.join("nuova.jpg"));
    });
    let mare = || Some("Mare".to_string());
    let roma = || Some("Viaggi/Roma".to_string());
    let expect = [
        ("IMG-20230610-WA0001.jpg", roma(), false),
        ("a.jpg", mare(), true),
        ("b.jpg", mare(), true),
        ("c.png", roma(), false),
        ("nuova.jpg", None, false),
    ];
    assert_eq!(found(&p), expect.map(|(n, a, d)| (n.to_string(), a, d)));
}

#[test]
fn a_different_shot_of_the_same_scene_is_a_new_photo() {
    let p = run(|root, source| {
        common::save(&common::scene(1, 0), &root.join("A/IMG_20230514_100000.jpg"));
        // Un istante dopo, identica: la data dice che è un altro scatto.
        whatsapp(1, 0, &source.join("IMG_20230514_100003.jpg"));
        // Senza data, ma con l'inquadratura appena spostata.
        whatsapp(1, 12, &source.join("x.jpg"));
    });
    assert!(found(&p).iter().all(|f| f.1.is_none()), "{:?}", found(&p));
}

#[test]
fn copies_among_the_new_photos_are_added_once() {
    let p = run(|root, source| {
        fs::create_dir_all(root).unwrap();
        common::save(&common::scene(1, 0), &source.join("a.jpg"));
        fs::copy(source.join("a.jpg"), source.join("b.jpg")).unwrap();
    });
    let copies: Vec<PathBuf> = p.items.iter().filter_map(|i| i.duplicate_of.as_ref().map(PathBuf::from)).collect();
    assert_eq!(copies.len(), 1);
    assert!(p.items.iter().all(|i| i.existing.is_none()));
}
