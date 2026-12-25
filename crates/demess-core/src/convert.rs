//! Conversione tra formati. Il file nuovo viene riletto e controllato, e solo dopo l'originale
//! va nel Cestino. Un JPG passato a JPEG XL torna identico byte per byte.

use crate::codec;
use crate::fsx;
use crate::images;
use crate::jxl;
use crate::library::{examine, mtime_ms, split_rel, FileRec, Found, Library};
use crate::meta::{self, Kind};
use crate::ops::{lower_names, text};
use crate::plan::sidecar_names;
use crate::{trash, Task};
use anyhow::{bail, Context, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Jxl,
    Jpg,
    Png,
}

impl Target {
    fn ext(self) -> &'static str {
        match self {
            Target::Jxl => "jxl",
            Target::Jpg => "jpg",
            Target::Png => "png",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Options {
    pub target: Target,
    /// Qualità dei JPG che non si possono ricostruire identici.
    pub quality: u8,
    /// Lascia l'originale accanto al file convertito.
    pub keep: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct ConvertReport {
    pub batch: Option<i64>,
    pub converted: usize,
    /// Quante, tra quelle convertite, si possono riportare identiche.
    pub exact: usize,
    pub before: u64,
    pub after: u64,
    /// Foto lasciate com'erano perché convertite sarebbero più grandi.
    pub larger: usize,
    /// File lasciati dove sono, con il motivo.
    pub skipped: Vec<String>,
    pub cancelled: bool,
}

/// Il file può essere convertito in quel formato? RAW e video restano sempre come sono.
pub fn convertible(f: &FileRec, target: Target) -> bool {
    let e = meta::ext(Path::new(&f.name));
    let jpeg = matches!(e.as_str(), "jpg" | "jpeg" | "jpe" | "jfif");
    f.meta.kind == Kind::Photo
        && !f.meta.cloud_only
        && !meta::is_raw(Path::new(&f.name))
        && e != target.ext()
        // Un JPG in PNG diventerebbe solo più grande.
        && !(jpeg && target != Target::Jxl)
}

/// Limita i megapixel in lavorazione tutti insieme: la compressione usa circa 40 byte per pixel.
struct Budget {
    free: Mutex<i64>,
    changed: Condvar,
}

const BUDGET: i64 = 100_000_000;

impl Budget {
    fn with<T>(&self, cost: i64, f: impl FnOnce() -> T) -> T {
        let cost = cost.clamp(1_000_000, BUDGET);
        *self.changed.wait_while(self.free.lock().unwrap(), |free| *free < cost).unwrap() -= cost;
        let r = f();
        *self.free.lock().unwrap() += cost;
        self.changed.notify_all();
        r
    }
}

struct Job {
    file: FileRec,
    src: PathBuf,
    dst: PathBuf,
    op: i64,
}

enum Outcome {
    Done { size: u64, exact: bool, record: String },
    Larger,
    Failed(String),
}

pub fn run(lib: &Library, ids: &[i64], options: Options, task: &Task) -> Result<ConvertReport> {
    let mut report = ConvertReport::default();
    let mut files: Vec<FileRec> =
        ids.iter().collect::<HashSet<_>>().into_iter().filter_map(|id| lib.get(*id)).filter(|f| convertible(f, options.target)).collect();
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    if files.is_empty() {
        return Ok(report);
    }

    let mut taken: HashMap<String, HashSet<String>> = HashMap::new();
    let mut jobs: Vec<Job> = files
        .into_iter()
        .map(|file| {
            let used = taken.entry(file.album.clone()).or_insert_with(|| lower_names(&lib.abs(&file.album)));
            let stem = Path::new(&file.name).file_stem().unwrap_or_default().to_string_lossy().to_string();
            let name = |n: usize| if n == 0 { stem.clone() } else { format!("{stem} ({n})") } + "." + options.target.ext();
            let free = (0..).map(name).find(|n| !used.contains(&n.to_lowercase())).unwrap();
            used.insert(free.to_lowercase());
            Job { src: lib.abs(&file.rel), dst: lib.abs(&file.album).join(free), file, op: 0 }
        })
        .collect();

    let batch = {
        let mut db = lib.db.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute("INSERT INTO batches(at, label) VALUES(?1, ?2)", params![chrono::Utc::now().timestamp(), label(jobs.len(), options.target)])?;
        let batch = tx.last_insert_rowid();
        for j in &mut jobs {
            tx.prepare_cached("INSERT INTO ops(batch, kind, src, dst) VALUES(?1, 'convert', ?2, ?3)")?
                .execute(params![batch, text(&j.src)?, text(&j.dst)?])?;
            j.op = tx.last_insert_rowid();
        }
        tx.commit()?;
        batch
    };

    let total = jobs.len() as u64;
    let done = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let budget = Budget { free: Mutex::new(BUDGET), changed: Condvar::new() };
    // A gruppi: gli originali finiscono nel Cestino man mano, e un'interruzione lascia tutto in ordine.
    for chunk in jobs.chunks(48) {
        if task.cancelled() {
            break;
        }
        let bytes: u64 = chunk.iter().map(|j| j.file.size).sum();
        let free = fs4::available_space(&lib.root)?;
        if bytes * 2 + 200_000_000 > free {
            report.skipped.push(format!("spazio insufficiente sul disco: liberi solo {} MB. Le altre foto restano com'erano", free / 1_000_000));
            break;
        }
        let next = AtomicUsize::new(0);
        let results: Vec<Mutex<Option<Outcome>>> = chunk.iter().map(|_| Mutex::new(None)).collect();
        std::thread::scope(|s| {
            for _ in 0..threads.min(chunk.len()) {
                s.spawn(|| {
                    while let Some((j, slot)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| chunk.get(i).zip(results.get(i))) {
                        if task.cancelled() {
                            break;
                        }
                        let pixels = match j.file.meta.width as i64 * j.file.meta.height as i64 {
                            0 => 12_000_000,
                            n => n,
                        };
                        let r = budget.with(pixels, || convert_one(lib, j, options));
                        *slot.lock().unwrap() = Some(r.unwrap_or_else(|e| Outcome::Failed(format!("{e:#}"))));
                        task.progress("convert", done.fetch_add(1, Ordering::Relaxed) as u64 + 1, total);
                    }
                });
            }
        });
        let mut ready = vec![];
        for (j, r) in chunk.iter().zip(results) {
            match r.into_inner().unwrap() {
                Some(Outcome::Done { size, exact, record }) => ready.push((j, size, exact, record)),
                Some(Outcome::Larger) => report.larger += 1,
                Some(Outcome::Failed(e)) => report.skipped.push(format!("{}: {e}", j.file.rel)),
                None => {}
            }
        }
        settle(lib, batch, ready, options, &mut report)?;
    }
    report.cancelled = task.cancelled();

    let db = lib.db.lock().unwrap();
    // Restano solo le operazioni avvenute davvero.
    db.execute("DELETE FROM ops WHERE batch=?1 AND kind='convert' AND done=0", [batch])?;
    if report.converted > 0 {
        report.batch = Some(batch);
        db.execute("UPDATE batches SET label=?2 WHERE id=?1", params![batch, label(report.converted, options.target)])?;
    } else {
        db.execute("DELETE FROM ops WHERE batch=?1", [batch])?;
        db.execute("DELETE FROM batches WHERE id=?1", [batch])?;
    }
    Ok(report)
}

fn label(n: usize, target: Target) -> String {
    let to = match target {
        Target::Jxl => "JPEG XL",
        Target::Jpg => "JPG",
        Target::Png => "PNG",
    };
    if n == 1 { format!("Convertita 1 foto in {to}") } else { format!("Convertite {n} foto in {to}") }
}

fn convert_one(lib: &Library, j: &Job, options: Options) -> Result<Outcome> {
    let md = fs::metadata(&j.src)?;
    if (md.len(), mtime_ms(&md)) != (j.file.size, j.file.mtime) {
        bail!("è cambiata nel frattempo, resta dov'è");
    }
    let source = fs::read(&j.src)?;
    let source_hash = blake3::hash(&source);
    let jpeg = source.starts_with(&[0xFF, 0xD8]);
    let target = options.target;

    let thumb = || Ok(image::load_from_memory(&lib.thumbnail(&j.src, &j.file.hash, &j.file.meta)?)?);
    let (data, exact, pixels) = if target == Target::Jxl && jpeg {
        (jxl::from_jpeg(&source, 7)?, true, None)
    } else if let Some(original) = if target == Target::Jpg && !jpeg && meta::ext(&j.src) == "jxl" { jxl::to_jpeg(&source)? } else { None } {
        // Era nata da un JPG: torna esattamente quello.
        (original, true, None)
    } else {
        let l = codec::load(&j.src, j.file.meta.orientation, &thumb)?;
        let lossless = target == Target::Png || (target == Target::Jxl && !l.lossy);
        let data = match target {
            Target::Jxl => jxl::encode(&l.picture, lossless)?,
            Target::Jpg => codec::write_jpeg(&l.picture, options.quality.clamp(50, 100))?,
            Target::Png => codec::write_png(&l.picture)?,
        };
        (data, false, Some((l.picture, lossless)))
    };
    if target == Target::Jxl && data.len() >= source.len() {
        return Ok(Outcome::Larger);
    }

    let before = meta::read(&j.src, &md, &[]);
    fsx::write_verified(&j.dst, &data, md.modified()?, |tmp| {
        match &pixels {
            None if target == Target::Jxl => {
                if jxl::to_jpeg(&fs::read(tmp)?)?.as_deref() != Some(&source[..]) {
                    bail!("non tornerebbe identica, resta com'è");
                }
            }
            None => {
                images::render(tmp, Kind::Photo, 1, images::THUMB_SIDE, 80)?;
            }
            Some((p, lossless)) => {
                let back = codec::load(tmp, 1, &|| bail!("formato inatteso"))?.picture;
                let same = (back.width, back.height, back.channels, back.deep) == (p.width, p.height, p.channels, p.deep);
                if *lossless && !(same && back.data == p.data) {
                    bail!("la copia non ha gli stessi pixel, resta com'è");
                }
                if !codec::looks_like(&codec::to_image(&back)?, &codec::to_image(p)?) {
                    bail!("la copia non somiglia all'originale, resta com'è");
                }
            }
        }
        same_facts(&before, &meta::read(tmp, &fs::metadata(tmp)?, &[]))
    })?;
    let record = format!("{} {} {}", source_hash.to_hex(), blake3::hash(&data).to_hex(), if exact && target == Target::Jxl { "jpeg" } else { "-" });
    Ok(Outcome::Done { size: data.len() as u64, exact, record })
}

/// Il file nuovo racconta lo stesso scatto?
pub(crate) fn same_facts(before: &meta::Meta, after: &meta::Meta) -> Result<()> {
    // La data ricavata dal nome non conta: il nome del file nuovo è provvisorio.
    let shot = |m: &meta::Meta| m.taken.filter(|_| m.date_source == Some(meta::DateSource::Exif));
    if shot(before) != shot(after) || before.gps() != after.gps() || before.camera != after.camera {
        bail!("data, luogo o fotocamera andrebbero persi, resta com'è");
    }
    Ok(())
}

/// Sistema un gruppo di foto convertite: originali nel Cestino, file che le accompagnano, indice.
fn settle(lib: &Library, batch: i64, ready: Vec<(&Job, u64, bool, String)>, options: Options, report: &mut ConvertReport) -> Result<()> {
    let sources: Vec<PathBuf> = ready.iter().map(|r| r.0.src.clone()).collect();
    let mut binned: Vec<i64> = vec![];
    {
        let mut db = lib.db.lock().unwrap();
        let tx = db.transaction()?;
        for (j, _, _, record) in &ready {
            tx.prepare_cached("UPDATE ops SET done=1, hash=?2 WHERE id=?1")?.execute(params![j.op, record])?;
            if !options.keep {
                tx.prepare_cached("INSERT INTO ops(batch, kind, src, dst) VALUES(?1, 'trash', ?2, '')")?.execute(params![batch, text(&j.src)?])?;
                binned.push(tx.last_insert_rowid());
            }
        }
        tx.commit()?;
    }
    let results = if options.keep { sources.iter().map(|_| Ok(None)).collect() } else { trash::send(&sources) };
    let (mut moved, mut new) = (vec![], vec![]);
    for (i, ((j, size, exact, _), r)) in ready.into_iter().zip(results).enumerate() {
        match r {
            Ok(place) => {
                if let Some(op) = binned.get(i) {
                    let place = place.map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                    lib.db.lock().unwrap().execute("UPDATE ops SET done=1, dst=?2 WHERE id=?1", params![op, place])?;
                }
                report.converted += 1;
                report.exact += exact as usize;
                report.before += j.file.size;
                report.after += size;
                carry_sidecars(lib, batch, &j.src, &j.dst, options.keep, &mut report.skipped)?;
                let name = j.dst.file_name().unwrap_or_default().to_string_lossy();
                let rel = if j.file.album.is_empty() { name.to_string() } else { format!("{}/{name}", j.file.album) };
                if !options.keep {
                    moved.push((j.file.rel.clone(), rel.clone()));
                }
                new.push((j, rel));
            }
            Err(e) => {
                // L'originale non si può mettere al sicuro: si torna indietro, il file nuovo non serve.
                fs::remove_file(&j.dst)?;
                let db = lib.db.lock().unwrap();
                db.execute("DELETE FROM ops WHERE id=?1 OR id=?2", params![j.op, binned[i]])?;
                report.skipped.push(format!("{}: {e}", j.file.rel));
            }
        }
    }
    lib.relocate(&moved)?;
    let mut sidecars: HashMap<PathBuf, Vec<String>> = HashMap::new();
    let mut recs = vec![];
    for (j, rel) in new {
        let dir = j.dst.parent().unwrap_or(&lib.root).to_path_buf();
        sidecars.entry(dir.clone()).or_insert_with(|| sidecar_names(&dir));
        let f = Found { md: fs::metadata(&j.dst)?, path: j.dst.clone() };
        let (m, hash) = examine(&f, &sidecars)?;
        let _ = lib.inherit_thumbnail(&j.file.hash, &hash);
        debug_assert_eq!(split_rel(&rel).0, j.file.album);
        recs.push((rel, f.md.len(), mtime_ms(&f.md), hash, m));
    }
    lib.store(recs)
}

/// I file legati al nome completo, come `foto.jpg.json`, seguono la foto nel suo nuovo nome.
pub(crate) fn carry_sidecars(lib: &Library, batch: i64, src: &Path, new_file: &Path, keep: bool, skipped: &mut Vec<String>) -> Result<()> {
    let dir = src.parent().context("file senza cartella")?;
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_string();
    let stem = |p: &Path| p.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let (old, new) = (name(src), name(new_file));
    for c in meta::companions(src, &sidecar_names(dir)) {
        // I ritocchi di iOS riguardano il file da cui sono nati, non una sua copia.
        if keep && meta::ext(&c) == "aae" {
            continue;
        }
        let n = name(&c);
        let own = n.to_lowercase().starts_with(&format!("{}.", old.to_lowercase()));
        let to = if own {
            format!("{new}{}", &n[old.len()..])
        } else if stem(src) != stem(new_file) {
            format!("{}{}", stem(new_file), &n[stem(src).len()..])
        } else {
            continue;
        };
        let dst = dir.join(to);
        // Un XMP legato solo al nome senza estensione può servire anche a un RAW: si copia.
        let kind = if own && !keep { "move" } else { "copy" };
        let op = {
            let db = lib.db.lock().unwrap();
            db.execute("INSERT INTO ops(batch, kind, src, dst) VALUES(?1, ?2, ?3, ?4)", params![batch, kind, text(&c)?, text(&dst)?])?;
            db.last_insert_rowid()
        };
        let r = if kind == "move" { fsx::rename_new(&c, &dst).map(|_| None).map_err(Into::into) } else { fsx::copy_verified(&c, &dst).map(Some) };
        let db = lib.db.lock().unwrap();
        match r {
            Ok(hash) => db.execute("UPDATE ops SET done=1, hash=?2 WHERE id=?1", params![op, hash])?,
            Err(e) => {
                skipped.push(format!("{}: {e}", c.display()));
                db.execute("DELETE FROM ops WHERE id=?1", [op])?
            }
        };
    }
    Ok(())
}

/// Da `kind`, file convertito e registro: l'originale si può rifare identico?
pub(crate) fn can_rebuild(kind: &str, converted: &Path, record: Option<&str>) -> bool {
    kind == "convert" && record.is_some_and(|r| r.ends_with(" jpeg")) && converted.exists()
}

/// Toglie il file convertito, purché l'originale ci sia o si possa rifare identico.
/// `false` se non c'era nulla da fare.
pub(crate) fn undo_one(original: &Path, converted: &Path, record: Option<&str>) -> Result<bool> {
    let (o, c) = (original.display(), converted.display());
    if !converted.exists() {
        if record.is_some() {
            bail!("{c}: non è più dove era stata messa");
        }
        return Ok(false);
    }
    // Senza registro la conversione si era interrotta: non si sa che cosa ci sia in quel file.
    let Some(record) = record else { bail!("{c}: conversione interrotta a metà, controlla e scegli quale tenere") };
    let mut parts = record.split(' ');
    let (source, result) = (parts.next(), parts.next());
    let data = fs::read(converted)?;
    if Some(blake3::hash(&data).to_hex().as_str()) != result {
        bail!("{c}: è cambiata dopo la conversione, quindi resta");
    }
    if !original.exists() {
        if !can_rebuild("convert", converted, Some(record)) {
            bail!("{c}: l'originale non c'è più, quindi la foto convertita resta");
        }
        let jpeg = jxl::to_jpeg(&data)?.context("il file non contiene il JPG di partenza")?;
        if Some(blake3::hash(&jpeg).to_hex().as_str()) != source {
            bail!("{o}: non si ricostruisce identica, quindi la foto convertita resta");
        }
        fsx::write_verified(original, &jpeg, fs::metadata(converted)?.modified()?, |_| Ok(()))?;
    }
    fs::remove_file(converted)?;
    Ok(true)
}
