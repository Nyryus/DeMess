//! Prova Unmess su una cartella di foto vere, senza modificarla:
//! `cargo run --release --example groups -- <cartella> [minuti]`
use demess_core::library::Library;
use demess_core::similar::{self, Level, Options};
use demess_core::Task;
use std::sync::atomic::AtomicBool;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let root = args.next().expect("indica una cartella");
    let minutes = args.next().map_or(10, |m| m.parse().expect("i minuti sono un numero"));
    let data = std::env::temp_dir().join("demess-prova");
    let no = AtomicBool::new(false);
    let task = Task { report: &|_| {}, cancel: &no };
    let lib = Library::open(root.as_ref(), &data)?;
    lib.scan(&task)?;
    let ids: Vec<i64> = lib.list(None).iter().map(|f| f.id).collect();
    for level in [Level::Strict, Level::Normal, Level::Wide] {
        let t = std::time::Instant::now();
        let u = similar::find(&lib, &ids, Options { minutes, level, undated: false, remember: true, retouch: false }, &task)?;
        println!("{level:?}: {} foto, {} gruppi in {:.1} s", u.compared, u.sets.len(), t.elapsed().as_secs_f32());
        for s in &u.sets {
            println!("  {:?}", s.kind);
            for (i, x) in s.shots.iter().enumerate() {
                println!("  {} {} {}", if i == s.best { "*" } else { " " }, x.file.rel, x.notes.join(", "));
            }
        }
    }
    Ok(())
}
