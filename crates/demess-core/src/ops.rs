//! Copia, sposta, rinomina e annulla. Ogni operazione è scritta nel registro prima di toccare i file.

use crate::fsx;
use crate::library::{examine, mtime_ms, split_rel, Found, Library};
use crate::meta::{self, Meta};
use crate::plan::{sidecar_names, Plan};
use crate::{convert, retouch, trash, Task};
use anyhow::{bail, Context, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Copy,
    Move,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Assignment {
    pub item: usize,
    pub album: String,
}

#[derive(Debug, Default, Serialize)]
pub struct ApplyReport {
    /// Voce della cronologia, per annullare. `None` se non è cambiato nulla.
    pub batch: Option<i64>,
    pub copied: usize,
    pub moved: usize,
    pub errors: Vec<String>,
    pub cancelled: bool,
}

#[derive(Debug, Serialize)]
pub struct HistoryEntry {
    pub id: i64,
    /// Secondi dal 1970, UTC.
    pub at: i64,
    pub label: String,
    pub files: i64,
    pub undone: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct UndoReport {
    pub restored: usize,
    /// File lasciati dove sono, con il motivo.
    pub skipped: Vec<String>,
}

struct Transfer {
    src: PathBuf,
    /// Percorso nella libreria, se il file è già dentro.
    rel: Option<String>,
    album: String,
    size: u64,
    hash: String,
    meta: Meta,
}

struct Op {
    id: i64,
    src: PathBuf,
    dst: PathBuf,
    /// Presente per le foto, assente per i file che le accompagnano.
    item: Option<usize>,
}

/// Mette in pratica le scelte fatte su un piano.
pub fn apply(lib: &Library, plan: &Plan, chosen: &[Assignment], mode: Mode, task: &Task) -> Result<ApplyReport> {
    let mut list = vec![];
    for a in chosen {
        let it = plan.items.get(a.item).context("foto non presente nel piano")?;
        list.push(Transfer {
            src: it.path.clone(),
            rel: it.lib_id.and_then(|id| lib.get(id)).map(|f| f.rel),
            album: a.album.clone(),
            size: it.size,
            hash: it.hash.clone(),
            meta: it.meta.clone(),
        });
    }
    transfer(lib, list, mode, task)
}

/// Sposta foto della libreria in un album.
pub fn move_to_album(lib: &Library, ids: &[i64], album: &str, task: &Task) -> Result<ApplyReport> {
    let list = ids
        .iter()
        .filter_map(|id| lib.get(*id))
        .map(|f| Transfer {
            src: lib.abs(&f.rel),
            rel: Some(f.rel),
            album: album.into(),
            size: f.size,
            hash: f.hash,
            meta: f.meta,
        })
        .collect();
    transfer(lib, list, Mode::Move, task)
}

pub(crate) fn lower_names(dir: &Path) -> HashSet<String> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.file_name().to_string_lossy().to_lowercase()).collect()
}

/// Usa le maiuscole delle cartelle che esistono già: per Windows "roma" e "Roma" sono la stessa.
fn existing_case(lib: &Library, album: &str) -> String {
    let known: HashMap<String, String> = lib
        .albums()
        .into_iter()
        .flat_map(|a| {
            let parts: Vec<&str> = a.path.split('/').collect();
            (1..=parts.len()).map(|n| parts[..n].join("/")).collect::<Vec<_>>()
        })
        .map(|p| (p.to_lowercase(), p))
        .collect();
    let mut out = String::new();
    for part in album.split('/') {
        let next = if out.is_empty() { part.to_string() } else { format!("{out}/{part}") };
        out = known.get(&next.to_lowercase()).cloned().unwrap_or(next);
    }
    out
}

fn transfer(lib: &Library, mut list: Vec<Transfer>, mode: Mode, task: &Task) -> Result<ApplyReport> {
    let mut resolved: HashMap<String, String> = HashMap::new();
    for t in &mut list {
        if !resolved.contains_key(&t.album) {
            fsx::check_album_name(&t.album)?;
            resolved.insert(t.album.clone(), existing_case(lib, &t.album));
        }
        t.album = resolved[&t.album].clone();
    }
    let dir_of = |t: &Transfer| lib.abs(&t.album);
    list.retain(|t| t.src.parent() != Some(&dir_of(t)));
    if list.is_empty() {
        return Ok(ApplyReport::default());
    }
    let copying = |t: &Transfer| mode == Mode::Copy && t.rel.is_none();
    if mode == Mode::Move && list.iter().any(|t| t.rel.is_none() && !fsx::same_volume(&t.src, &lib.root)) {
        bail!("le foto sono su un altro disco: si possono solo copiare");
    }
    let bytes: u64 = list.iter().filter(|t| copying(t)).map(|t| t.size).sum();
    let free = fs4::available_space(&lib.root)?;
    if bytes > 0 && bytes + 200_000_000 > free {
        bail!("spazio insufficiente: servono {} MB, liberi {} MB", bytes / 1_000_000, free / 1_000_000);
    }

    // RAW, JPG, video e XMP con lo stesso nome vanno insieme, e se serve cambiano nome insieme.
    let mut units: BTreeMap<(PathBuf, String, String), Vec<usize>> = BTreeMap::new();
    for (i, t) in list.iter().enumerate() {
        let stem = t.src.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        units.entry((t.src.parent().unwrap_or(&t.src).into(), stem, t.album.clone())).or_default().push(i);
    }
    let mut sidecars: HashMap<PathBuf, Vec<String>> = HashMap::new();
    let mut taken: HashMap<PathBuf, HashSet<String>> = HashMap::new();
    let mut planned: Vec<(PathBuf, PathBuf, Option<usize>)> = vec![];
    let mut claimed: HashSet<PathBuf> = HashSet::new();
    for ((src_dir, stem, album), idx) in units {
        let near = sidecars.entry(src_dir.clone()).or_insert_with(|| sidecar_names(&src_dir));
        let mut files: Vec<(PathBuf, Option<usize>)> = idx.iter().map(|i| (list[*i].src.clone(), Some(*i))).collect();
        for i in &idx {
            for c in meta::companions(&list[*i].src, near) {
                if claimed.insert(c.clone()) {
                    files.push((c, None));
                }
            }
        }
        let dst_dir = lib.abs(&album);
        let used = taken.entry(dst_dir.clone()).or_insert_with(|| lower_names(&dst_dir));
        let chars = stem.chars().count();
        let renamed = |p: &Path, n: usize| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            if n == 0 {
                return name;
            }
            let cut = name.char_indices().nth(chars).map_or(name.len(), |x| x.0);
            format!("{} ({n}){}", &name[..cut], &name[cut..])
        };
        let n = (0..).find(|n| files.iter().all(|(p, _)| !used.contains(&renamed(p, *n).to_lowercase()))).unwrap();
        for (p, item) in files {
            let name = renamed(&p, n);
            used.insert(name.to_lowercase());
            planned.push((p, dst_dir.join(name), item));
        }
    }

    // Registro: cartelle nuove e file, tutto prima di cominciare.
    let mut new_dirs: Vec<PathBuf> = vec![];
    for d in taken.keys() {
        for a in d.ancestors().take_while(|a| *a != lib.root && !a.exists()) {
            if !new_dirs.contains(&a.to_path_buf()) {
                new_dirs.push(a.into());
            }
        }
    }
    new_dirs.sort();
    let albums: HashSet<&String> = list.iter().map(|t| &t.album).collect();
    let verb = if list.iter().any(copying) { "Aggiunte" } else { "Spostate" };
    let n = list.len();
    let count = if n == 1 { "1 foto".to_string() } else { format!("{n} foto") };
    let label = match albums.iter().next() {
        Some(a) if albums.len() == 1 => format!("{verb} {count} in «{a}»"),
        _ => format!("{verb} {count} in {} album", albums.len()),
    };
    let kind = |item: &Option<usize>, src: &Path| {
        // I file che accompagnano una foto seguono la sua stessa sorte.
        let copy = match item {
            Some(i) => copying(&list[*i]),
            None => mode == Mode::Copy && !src.starts_with(&lib.root),
        };
        if copy { "copy" } else { "move" }
    };
    let (batch, ops) = {
        let mut db = lib.db.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute("INSERT INTO batches(at, label) VALUES(?1, ?2)", params![chrono::Utc::now().timestamp(), label])?;
        let batch = tx.last_insert_rowid();
        let mut ops = vec![];
        {
            let mut q = tx.prepare("INSERT INTO ops(batch, kind, src, dst) VALUES(?1, ?2, ?3, ?4)")?;
            for d in &new_dirs {
                q.execute(params![batch, "mkdir", "", text(d)?])?;
            }
            for (src, dst, item) in planned {
                q.execute(params![batch, kind(&item, &src), text(&src)?, text(&dst)?])?;
                ops.push(Op { id: tx.last_insert_rowid(), src, dst, item });
            }
        }
        tx.commit()?;
        (batch, ops)
    };

    let mut report = ApplyReport { batch: Some(batch), ..Default::default() };
    let total = ops.len() as u64;
    for (c, chunk) in ops.chunks(100).enumerate() {
        let (mut done, mut added, mut moved) = (vec![], vec![], vec![]);
        for (i, op) in chunk.iter().enumerate() {
            if task.cancelled() {
                report.cancelled = true;
                break;
            }
            let copy = kind(&op.item, &op.src) == "copy";
            let result = (|| -> Result<Option<String>> {
                fs::create_dir_all(op.dst.parent().context("destinazione senza cartella")?)?;
                if copy {
                    fsx::copy_verified(&op.src, &op.dst).map(Some)
                } else {
                    fsx::rename_new(&op.src, &op.dst)?;
                    Ok(None)
                }
            })();
            match result {
                Ok(hash) => {
                    done.push((op.id, hash));
                    if let Some(t) = op.item.map(|i| &list[i]) {
                        if copy { report.copied += 1 } else { report.moved += 1 }
                        let name = op.dst.file_name().unwrap_or_default().to_string_lossy();
                        let rel = format!("{}/{name}", t.album);
                        match &t.rel {
                            Some(from) => moved.push((from.clone(), rel)),
                            None => {
                                let mtime = fs::metadata(&op.dst).map_or(0, |m| mtime_ms(&m));
                                added.push((rel, t.size, mtime, t.hash.clone(), t.meta.clone()));
                            }
                        }
                    }
                }
                Err(e) => report.errors.push(format!("{}: {e}", op.src.display())),
            }
            task.progress(if copy { "copy" } else { "move" }, (c * 100 + i + 1) as u64, total);
        }
        mark_done(lib, &done)?;
        lib.store(added)?;
        lib.relocate(&moved)?;
        if report.cancelled {
            break;
        }
    }
    if report.copied + report.moved == 0 {
        // Non è successo nulla: niente cartelle vuote e niente voce in cronologia.
        for d in new_dirs.iter().rev() {
            let _ = fs::remove_dir(d);
        }
        lib.db.lock().unwrap().execute("DELETE FROM batches WHERE id=?1", [batch])?;
        report.batch = None;
    }
    Ok(report)
}

pub(crate) fn text(p: &Path) -> Result<&str> {
    p.to_str().with_context(|| format!("nome non leggibile: {}", p.display()))
}

fn mark_done(lib: &Library, done: &[(i64, Option<String>)]) -> Result<()> {
    let mut db = lib.db.lock().unwrap();
    let tx = db.transaction()?;
    for (id, hash) in done {
        tx.prepare_cached("UPDATE ops SET done=1, hash=?2 WHERE id=?1")?.execute(params![id, hash])?;
    }
    tx.commit()?;
    Ok(())
}

#[derive(Debug, Default, Serialize)]
pub struct DiscardReport {
    pub batch: Option<i64>,
    /// Foto e video finiti nel Cestino, senza contare i file che li accompagnano.
    pub discarded: usize,
    pub bytes: u64,
    pub errors: Vec<String>,
    pub cancelled: bool,
}

/// Mette foto della libreria nel Cestino di sistema, con i file che le accompagnano.
pub fn discard(lib: &Library, ids: &[i64], task: &Task) -> Result<DiscardReport> {
    let mut report = DiscardReport::default();
    let ids: HashSet<i64> = ids.iter().copied().collect();
    let stem = |p: &Path| (p.parent().map(Path::to_path_buf), p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase());
    // Un XMP condiviso da JPG e RAW resta finché resta uno dei due.
    let staying: HashSet<_> =
        lib.list(None).iter().filter(|f| !ids.contains(&f.id)).map(|f| stem(&lib.abs(&f.rel))).collect();
    let mut sidecars: HashMap<PathBuf, Vec<String>> = HashMap::new();
    let mut claimed: HashSet<PathBuf> = HashSet::new();
    let mut files: Vec<(PathBuf, Option<(i64, u64)>)> = vec![];
    for f in ids.iter().filter_map(|id| lib.get(*id)) {
        let path = lib.abs(&f.rel);
        // La scelta vale per la foto che si è vista, non per quello che c'è adesso con lo stesso nome.
        match fs::metadata(&path) {
            Ok(m) if (m.len(), mtime_ms(&m)) == (f.size, f.mtime) => {}
            Ok(_) => {
                report.errors.push(format!("{}: è cambiata nel frattempo, resta dov'è", f.rel));
                continue;
            }
            Err(e) => {
                report.errors.push(format!("{}: {e}", f.rel));
                continue;
            }
        }
        let dir = path.parent().unwrap_or(&lib.root).to_path_buf();
        let near = sidecars.entry(dir.clone()).or_insert_with(|| sidecar_names(&dir));
        let shared = staying.contains(&stem(&path));
        let own = format!("{}.", f.name.to_lowercase());
        for c in meta::companions(&path, near) {
            let exclusive = c.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with(&own));
            if (exclusive || !shared) && claimed.insert(c.clone()) {
                files.push((c, None));
            }
        }
        files.push((path, Some((f.id, f.size))));
    }
    if files.is_empty() {
        return Ok(report);
    }
    files.sort();
    let n = files.iter().filter(|f| f.1.is_some()).count();
    let label = if n == 1 { "Spostata 1 foto nel Cestino".to_string() } else { format!("Spostate {n} foto nel Cestino") };
    let (batch, ops) = {
        let mut db = lib.db.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute("INSERT INTO batches(at, label) VALUES(?1, ?2)", params![chrono::Utc::now().timestamp(), label])?;
        let batch = tx.last_insert_rowid();
        let mut ops = vec![];
        for (path, _) in &files {
            tx.prepare_cached("INSERT INTO ops(batch, kind, src, dst) VALUES(?1, 'trash', ?2, '')")?
                .execute(params![batch, text(path)?])?;
            ops.push(tx.last_insert_rowid());
        }
        tx.commit()?;
        (batch, ops)
    };
    let total = files.len() as u64;
    let mut any = false;
    for (c, chunk) in files.chunks(40).enumerate() {
        if task.cancelled() {
            report.cancelled = true;
            break;
        }
        let paths: Vec<PathBuf> = chunk.iter().map(|f| f.0.clone()).collect();
        let mut gone = vec![];
        let results = trash::send(&paths);
        {
            let mut db = lib.db.lock().unwrap();
            let tx = db.transaction()?;
            for (i, ((path, photo), r)) in chunk.iter().zip(results).enumerate() {
                match r {
                    Ok(place) => {
                        any = true;
                        let place = place.map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                        tx.prepare_cached("UPDATE ops SET done=1, dst=?2 WHERE id=?1")?.execute(params![ops[c * 40 + i], place])?;
                        if let Some((id, size)) = photo {
                            report.discarded += 1;
                            report.bytes += size;
                            gone.push(*id);
                        }
                    }
                    Err(e) => report.errors.push(format!("{}: {e}", path.display())),
                }
            }
            tx.commit()?;
        }
        lib.forget(&gone)?;
        task.progress("trash", ((c + 1) * 40).min(files.len()) as u64, total);
    }
    let db = lib.db.lock().unwrap();
    if any {
        report.batch = Some(batch);
        if report.discarded != n {
            let label = match report.discarded {
                1 => "Spostata 1 foto nel Cestino".to_string(),
                d => format!("Spostate {d} foto nel Cestino"),
            };
            db.execute("UPDATE batches SET label=?2 WHERE id=?1", params![batch, label])?;
        }
    } else {
        db.execute("DELETE FROM ops WHERE batch=?1", [batch])?;
        db.execute("DELETE FROM batches WHERE id=?1", [batch])?;
    }
    Ok(report)
}

/// Scrive nel registro un'operazione su cartelle, poi la esegue. Se non riesce non ne resta traccia.
fn logged(lib: &Library, label: &str, ops: &[(&str, &str, &str)], act: impl FnOnce() -> Result<()>) -> Result<i64> {
    let batch = {
        let mut db = lib.db.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute("INSERT INTO batches(at, label) VALUES(?1, ?2)", params![chrono::Utc::now().timestamp(), label])?;
        let batch = tx.last_insert_rowid();
        for (kind, src, dst) in ops {
            tx.execute("INSERT INTO ops(batch, kind, src, dst) VALUES(?1, ?2, ?3, ?4)", params![batch, kind, src, dst])?;
        }
        tx.commit()?;
        batch
    };
    let r = act();
    let db = lib.db.lock().unwrap();
    if let Err(e) = r {
        db.execute("DELETE FROM batches WHERE id=?1", [batch])?;
        db.execute("DELETE FROM ops WHERE batch=?1", [batch])?;
        return Err(e);
    }
    db.execute("UPDATE ops SET done=1 WHERE batch=?1", [batch])?;
    Ok(batch)
}

#[derive(Debug, Serialize)]
pub struct CreatedAlbum {
    /// Nome effettivo, con le maiuscole delle cartelle che c'erano già.
    pub album: String,
    pub batch: i64,
}

/// Crea una cartella vuota, con quelle che la contengono se mancano.
pub fn create_album(lib: &Library, album: &str) -> Result<CreatedAlbum> {
    fsx::check_album_name(album)?;
    let album = existing_case(lib, album);
    let dir = lib.abs(&album);
    if dir.exists() {
        bail!("«{album}» esiste già");
    }
    let mut new_dirs: Vec<&Path> = dir.ancestors().take_while(|a| *a != lib.root && !a.exists()).collect();
    new_dirs.reverse();
    let ops = new_dirs.iter().map(|d| Ok(("mkdir", "", text(d)?))).collect::<Result<Vec<_>>>()?;
    let batch = logged(lib, &format!("Creata la cartella «{album}»"), &ops, || Ok(fs::create_dir_all(&dir)?))?;
    lib.add_dir(&album);
    Ok(CreatedAlbum { album, batch })
}

/// Cancella una cartella solo se sul disco è davvero vuota: conta qualunque file, anche nascosto.
pub fn delete_album(lib: &Library, album: &str) -> Result<i64> {
    if album.is_empty() || !lib.albums().iter().any(|a| a.path == album) {
        bail!("«{album}» non è una cartella di questa libreria");
    }
    let dir = lib.abs(album);
    if !dir.exists() && lib.root.is_dir() {
        lib.drop_dir(album);
        bail!("«{album}» non c'è più sul disco");
    }
    let names: Vec<String> =
        fs::read_dir(&dir)?.map(|e| Ok(e?.file_name().to_string_lossy().into())).collect::<Result<_>>()?;
    if let Some(first) = names.first() {
        let more = if names.len() > 1 { format!(" e altri {}", names.len() - 1) } else { String::new() };
        bail!("«{album}» non è vuota: contiene «{first}»{more}");
    }
    // `remove_dir` rifiuta comunque una cartella in cui nel frattempo è arrivato qualcosa.
    let batch = logged(lib, &format!("Cancellata la cartella «{album}»"), &[("rmdir", text(&dir)?, "")], || {
        fs::remove_dir(&dir).context("la cartella è aperta in un altro programma, oppure non è modificabile")
    })?;
    lib.drop_dir(album);
    Ok(batch)
}

pub fn rename_album(lib: &Library, from: &str, to: &str) -> Result<()> {
    fsx::check_album_name(from)?;
    fsx::check_album_name(to)?;
    if from == to {
        return Ok(());
    }
    if to.to_lowercase().starts_with(&format!("{}/", from.to_lowercase())) {
        bail!("un album non può finire dentro sé stesso");
    }
    let (src, dst) = (lib.abs(from), lib.abs(to));
    // Cambiare solo le maiuscole è permesso, anche se per Windows il nome esiste già.
    if dst.exists() && from.to_lowercase() != to.to_lowercase() {
        bail!("«{to}» esiste già");
    }
    let label = format!("Album «{from}» rinominato in «{to}»");
    logged(lib, &label, &[("rename_dir", from, to)], || rename_dir(lib, from, to, &src, &dst))?;
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct MovedAlbum {
    /// Percorso nuovo della cartella.
    pub album: String,
    pub batch: i64,
}

/// Sposta una cartella, con tutto quello che contiene, dentro un'altra; `into` vuoto è la cartella principale.
pub fn move_album(lib: &Library, album: &str, into: &str) -> Result<MovedAlbum> {
    let known = lib.albums();
    let is_known = |p: &str| !p.is_empty() && known.iter().any(|a| a.path == p);
    for p in [album, into] {
        if !is_known(p) && (p == album || !into.is_empty()) {
            bail!("«{p}» non è una cartella di questa libreria");
        }
        if !lib.abs(p).is_dir() {
            bail!("«{p}» non c'è più sul disco");
        }
    }
    if into == album || into.starts_with(&format!("{album}/")) {
        bail!("una cartella non può finire dentro sé stessa");
    }
    let (parent, name) = split_rel(album);
    if parent == into {
        bail!("«{name}» è già lì");
    }
    let to = if into.is_empty() { name.to_string() } else { format!("{into}/{name}") };
    let (src, dst) = (lib.abs(album), lib.abs(&to));
    if dst.exists() {
        bail!("«{to}» esiste già");
    }
    let place = if into.is_empty() { "nella cartella principale".to_string() } else { format!("in «{into}»") };
    let label = format!("Spostata la cartella «{album}» {place}");
    let batch = logged(lib, &label, &[("rename_dir", album, &to)], || rename_dir(lib, album, &to, &src, &dst))?;
    Ok(MovedAlbum { album: to, batch })
}

/// Windows non sposta una cartella finché è aperto un file che contiene, ad esempio per farne la miniatura:
/// se è occupata si riprova per un paio di secondi.
fn rename_busy(src: &Path, dst: &Path) -> std::io::Result<()> {
    const SHARING_VIOLATION: i32 = 32;
    let mut tries = 20;
    loop {
        match fsx::rename_new(src, dst) {
            Err(e) if cfg!(windows)
                && tries > 0
                && (e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(SHARING_VIOLATION)) =>
            {
                tries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

fn rename_dir(lib: &Library, from: &str, to: &str, src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst.parent().context("destinazione senza cartella")?)?;
    rename_busy(src, dst).context("la cartella è aperta in un altro programma, oppure non è modificabile")?;
    let prefix = format!("{from}/");
    let moves: Vec<_> = lib
        .list(None)
        .into_iter()
        .filter_map(|f| f.rel.strip_prefix(&prefix).map(|r| (f.rel.clone(), format!("{to}/{r}"))))
        .collect();
    let dirs: Vec<String> = lib.albums().into_iter().map(|a| a.path).collect();
    lib.relocate(&moves)?;
    for d in dirs {
        if d == from {
            lib.drop_dir(&d);
            lib.add_dir(to);
        } else if let Some(r) = d.strip_prefix(&prefix) {
            lib.drop_dir(&d);
            lib.add_dir(&format!("{to}/{r}"));
        }
    }
    Ok(())
}

pub fn history(lib: &Library) -> Result<Vec<HistoryEntry>> {
    let db = lib.db.lock().unwrap();
    let mut q = db.prepare(
        "SELECT b.id, b.at, b.label, b.undone,
            (SELECT CASE WHEN SUM(o.kind='convert')>0 THEN SUM(o.kind='convert') ELSE COUNT(*) END
             FROM ops o WHERE o.batch=b.id AND o.done=1 AND o.kind<>'mkdir')
         FROM batches b ORDER BY b.id DESC LIMIT 200",
    )?;
    let rows = q.query_map([], |r| {
        Ok(HistoryEntry { id: r.get(0)?, at: r.get(1)?, label: r.get(2)?, undone: r.get(3)?, files: r.get(4)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Riporta i file dov'erano. Guarda sempre lo stato reale del disco: quello che nel frattempo
/// è cambiato viene lasciato stare e segnalato.
pub fn undo(lib: &Library, batch: i64, task: &Task) -> Result<UndoReport> {
    let ops: Vec<(String, String, String, Option<String>)> = {
        let db = lib.db.lock().unwrap();
        let undone: bool = db.query_row("SELECT undone FROM batches WHERE id=?1", [batch], |r| r.get(0))?;
        if undone {
            bail!("questa operazione è già stata annullata");
        }
        let mut q = db.prepare("SELECT kind, src, dst, hash FROM ops WHERE batch=?1 ORDER BY id DESC")?;
        let rows = q.query_map([batch], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    // Foto convertite senza perdere nulla: si rifanno dal file nuovo anche se il Cestino è stato svuotato.
    let converting = ops.iter().any(|o| o.0 == "convert");
    let rebuildable: HashSet<String> =
        ops.iter().filter(|o| convert::can_rebuild(&o.0, Path::new(&o.2), o.3.as_deref())).map(|o| o.1.clone()).collect();
    // Creare una cartella è tutta l'operazione: se non si può togliere va detto.
    let only_dirs = ops.iter().all(|o| o.0 == "mkdir");
    let mut report = UndoReport::default();
    let rel = |p: &Path| -> Option<String> {
        Some(p.strip_prefix(&lib.root).ok()?.iter().map(|c| c.to_string_lossy()).collect::<Vec<_>>().join("/"))
    };
    let by_rel: HashMap<String, i64> = lib.list(None).into_iter().map(|f| (f.rel, f.id)).collect();
    let (mut moved, mut gone, mut back) = (vec![], vec![], vec![]);
    let total = ops.len() as u64;
    for (i, (kind, src, dst, hash)) in ops.into_iter().enumerate() {
        let (s, d) = (PathBuf::from(&src), PathBuf::from(&dst));
        match kind.as_str() {
            "move" => {
                if !d.exists() {
                    // Mai spostato, oppure spostato altrove dopo.
                    if !s.exists() {
                        report.skipped.push(format!("{}: non è più dove era stato messo", d.display()));
                    }
                    continue;
                }
                let r = fs::create_dir_all(s.parent().unwrap_or(&s)).and_then(|_| fsx::rename_new(&d, &s));
                match r {
                    Ok(()) => {
                        report.restored += 1;
                        let from = rel(&d).unwrap_or_default();
                        match rel(&s) {
                            Some(to) => moved.push((from, to)),
                            None => gone.extend(by_rel.get(&from)),
                        }
                    }
                    Err(e) => report.skipped.push(format!("{}: {e}", d.display())),
                }
            }
            "copy" => {
                if !d.exists() {
                    continue;
                }
                // La copia si toglie solo se l'originale c'è ancora ed è identico.
                let copy = fsx::full_hash(&d).map(|h| h.to_hex().to_string());
                let original = fsx::full_hash(&s).map(|h| h.to_hex().to_string());
                let same = matches!((&copy, &original), (Ok(a), Ok(b)) if a == b && hash.as_ref().is_none_or(|h| h == a));
                if !same {
                    report.skipped.push(format!("{}: l'originale non c'è più o è cambiato, quindi la copia resta", d.display()));
                } else if let Err(e) = fs::remove_file(&d) {
                    report.skipped.push(format!("{}: {e}", d.display()));
                } else {
                    report.restored += 1;
                    gone.extend(rel(&d).and_then(|r| by_rel.get(&r)));
                }
            }
            "convert" => match convert::undo_one(&s, &d, hash.as_deref()) {
                Ok(true) => {
                    report.restored += 1;
                    let (Some(from), Some(to)) = (rel(&d), rel(&s)) else { continue };
                    // Se si erano tenuti entrambi, l'originale è già nell'indice.
                    if by_rel.contains_key(&to) { gone.extend(by_rel.get(&from)) } else { moved.push((from, to)) }
                    back.push(s);
                }
                Ok(false) => {}
                Err(e) => report.skipped.push(e.to_string()),
            },
            "retouch" => match retouch::undo_one(&s, &d, hash.as_deref()) {
                Ok(true) => {
                    report.restored += 1;
                    gone.extend(rel(&d).and_then(|r| by_rel.get(&r)));
                }
                Ok(false) => {}
                Err(e) => report.skipped.push(e.to_string()),
            },
            "trash" => {
                if !s.exists() && !d.exists() && rebuildable.contains(&src) {
                    continue;
                }
                if s.exists() {
                    // Mai arrivato nel Cestino, oppure già ripristinato a mano.
                    if !dst.is_empty() && d.exists() {
                        report.skipped.push(format!("{}: c'è già un file con questo nome, l'altro resta nel Cestino", s.display()));
                    }
                } else if dst.is_empty() {
                    report.skipped.push(format!("{}: ripristinalo dal Cestino di Windows", s.display()));
                } else if !d.exists() {
                    report.skipped.push(format!("{}: non è più nel Cestino", s.display()));
                } else if let Err(e) = trash::restore(&d, &s) {
                    report.skipped.push(format!("{}: {e}", s.display()));
                } else if !converting {
                    report.restored += 1;
                    if meta::kind_of(&s).is_some() {
                        back.push(s);
                    }
                }
            }
            "mkdir" => {
                // Fallisce, giustamente, se la cartella contiene ancora qualcosa.
                if fs::remove_dir(&d).is_ok() || !d.exists() {
                    if let Some(r) = rel(&d) {
                        lib.drop_dir(&r);
                    }
                } else if only_dirs {
                    report.skipped.push(format!("{}: la cartella non è vuota, quindi resta", d.display()));
                }
            }
            "rmdir" => match fs::create_dir_all(&s) {
                Ok(()) => {
                    report.restored += 1;
                    if let Some(r) = rel(&s) {
                        lib.add_dir(&r);
                    }
                }
                Err(e) => report.skipped.push(format!("{}: {e}", s.display())),
            },
            "rename_dir" => {
                let (a, b) = (lib.abs(&src), lib.abs(&dst));
                if a.exists() && src.to_lowercase() != dst.to_lowercase() {
                    bail!("«{src}» esiste di nuovo: rinomina a mano uno dei due album");
                }
                rename_dir(lib, &dst, &src, &b, &a)?;
                report.restored += 1;
            }
            _ => {}
        }
        task.progress("undo", i as u64 + 1, total);
    }
    lib.relocate(&moved)?;
    lib.forget(&gone)?;
    // I metadati si rileggono alla fine, quando sono tornati anche XMP e JSON.
    let mut sidecars: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for d in back.iter().filter_map(|p| p.parent()) {
        sidecars.entry(d.into()).or_insert_with(|| sidecar_names(d));
    }
    let mut recs = vec![];
    for path in back {
        let Some(r) = rel(&path) else { continue };
        let read = fs::metadata(&path).and_then(|md| {
            let f = Found { path, md };
            examine(&f, &sidecars).map(|(m, hash)| (f, m, hash))
        });
        if let Ok((f, m, hash)) = read {
            recs.push((r, f.md.len(), mtime_ms(&f.md), hash, m));
        }
    }
    lib.store(recs)?;
    lib.db.lock().unwrap().execute("UPDATE batches SET undone=1 WHERE id=?1", [batch])?;
    Ok(report)
}
