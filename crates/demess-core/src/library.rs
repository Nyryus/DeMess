//! Una libreria è una cartella qualsiasi, letta così com'è: ogni sottocartella è un album.
//! Indice e miniature stanno altrove, dentro la cartella non viene scritto nulla.

use crate::fsx;
use crate::geo;
use crate::images;
use crate::meta::{self, Kind, Meta};
use crate::Task;
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::Duration;
use walkdir::WalkDir;

/// Da aumentare quando cambia il modo di leggere i metadati: l'indice viene ricostruito.
const INDEX_VERSION: i64 = 1;
/// Foto lette insieme durante la scansione.
const CHUNK: usize = 256;
/// Miniature preparate insieme: poche, per non rallentare quelle già sullo schermo.
const WARMERS: usize = 2;

#[derive(Debug, Clone, Serialize)]
pub struct FileRec {
    pub id: i64,
    /// Percorso dalla radice, sempre con `/`.
    pub rel: String,
    /// Cartella che contiene il file; vuota per le foto da ordinare, sciolte nella radice.
    pub album: String,
    pub name: String,
    pub size: u64,
    pub mtime: i64,
    pub hash: String,
    pub meta: Meta,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlbumInfo {
    pub path: String,
    pub photos: usize,
    pub videos: usize,
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// La foto più vecchia, da mostrare come copertina.
    pub cover: Option<FileRec>,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct ScanReport {
    pub added: usize,
    pub removed: usize,
    pub total: usize,
    /// Cartelle o file che non è stato possibile leggere.
    pub errors: Vec<String>,
    pub cancelled: bool,
}

pub struct Library {
    pub root: PathBuf,
    pub(crate) db: Mutex<Connection>,
    pub(crate) files: RwLock<BTreeMap<i64, FileRec>>,
    dirs: RwLock<BTreeSet<String>>,
    /// Album che si sta guardando: la scansione legge prima le sue foto.
    focus: Mutex<Option<String>>,
    thumbs: PathBuf,
    /// Miniature che l'interfaccia sta aspettando: finché ce ne sono, quelle in sottofondo si fermano.
    pub wanted: AtomicUsize,
    /// Copie di lavoro delle foto aperte in un altro programma.
    pub(crate) drafts: PathBuf,
}

/// Aggiunge una cartella insieme a quelle che la contengono.
fn insert_dir(dirs: &mut BTreeSet<String>, album: &str) {
    dirs.extend(album.match_indices('/').map(|(i, _)| album[..i].to_string()));
    dirs.insert(album.into());
}

pub fn split_rel(rel: &str) -> (&str, &str) {
    rel.rsplit_once('/').unwrap_or(("", rel))
}

pub(crate) fn mtime_ms(md: &std::fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

/// Un file trovato sul disco, con i nomi dei file che potrebbero accompagnarlo.
pub(crate) struct Found {
    pub path: PathBuf,
    pub md: std::fs::Metadata,
}

pub(crate) struct Walk {
    pub files: Vec<Found>,
    pub dirs: Vec<PathBuf>,
    /// Per cartella, i file che possono accompagnare una foto (XMP, AAE, JSON).
    pub sidecars: HashMap<PathBuf, Vec<String>>,
    pub errors: Vec<(Option<PathBuf>, String)>,
}

fn is_sidecar(p: &Path) -> bool {
    matches!(meta::ext(p).as_str(), "xmp" | "aae" | "json")
}

/// Visita `root` senza seguire i collegamenti e saltando le cartelle nascoste e di sistema.
pub(crate) fn walk(root: &Path, task: &Task) -> Walk {
    let mut w = Walk { files: vec![], dirs: vec![], sidecars: HashMap::new(), errors: vec![] };
    let visible = |e: &walkdir::DirEntry| {
        let n = e.file_name().to_string_lossy();
        e.depth() == 0 || !(n.starts_with('.') || n.starts_with('$') || n == "System Volume Information")
    };
    for e in WalkDir::new(root).into_iter().filter_entry(visible) {
        if task.cancelled() {
            break;
        }
        let e = match e {
            Ok(e) => e,
            Err(err) => {
                w.errors.push((err.path().map(Into::into), err.to_string()));
                continue;
            }
        };
        if e.file_type().is_dir() {
            if e.depth() > 0 {
                w.dirs.push(e.path().into());
            }
        } else if e.file_type().is_file() {
            if is_sidecar(e.path()) {
                let dir = e.path().parent().unwrap_or(root).to_path_buf();
                w.sidecars.entry(dir).or_default().push(e.file_name().to_string_lossy().into());
            } else if meta::kind_of(e.path()).is_some() {
                match e.metadata() {
                    Ok(md) => w.files.push(Found { path: e.into_path(), md }),
                    Err(err) => w.errors.push((Some(e.path().into()), err.to_string())),
                }
                if w.files.len().is_multiple_of(1000) {
                    task.progress("walk", w.files.len() as u64, 0);
                }
            }
        }
    }
    w
}

/// Legge metadati, luogo e impronta di un file.
pub(crate) fn examine(f: &Found, sidecars: &HashMap<PathBuf, Vec<String>>) -> std::io::Result<(Meta, String)> {
    let none = vec![];
    let siblings = f.path.parent().and_then(|d| sidecars.get(d)).unwrap_or(&none);
    let mut m = meta::read(&f.path, &f.md, siblings);
    m.place = m.gps().and_then(geo::lookup).map(|p| p.city);
    let hash = if m.cloud_only { String::new() } else { fsx::quick_hash(&f.path)? };
    Ok((m, hash))
}

impl Library {
    pub fn open(root: &Path, data_dir: &Path) -> Result<Library> {
        if !root.is_dir() {
            bail!("la cartella {} non esiste o non è raggiungibile", root.display());
        }
        let root = std::path::absolute(root)?;
        let id = blake3::hash(root.to_string_lossy().to_lowercase().as_bytes()).to_hex()[..16].to_string();
        let dir = data_dir.join("libraries").join(id);
        std::fs::create_dir_all(&dir)?;
        let db = Connection::open(dir.join("index.db")).context("apertura dell'indice")?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS batches(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, label TEXT NOT NULL,
                undone INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS ops(id INTEGER PRIMARY KEY, batch INTEGER NOT NULL, kind TEXT NOT NULL,
                src TEXT NOT NULL, dst TEXT NOT NULL, hash TEXT, done INTEGER NOT NULL DEFAULT 0);
             CREATE INDEX IF NOT EXISTS ops_batch ON ops(batch);
             CREATE TABLE IF NOT EXISTS prints(hash TEXT PRIMARY KEY, data BLOB NOT NULL) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS choices(review INTEGER NOT NULL, hash TEXT NOT NULL, copies INTEGER NOT NULL,
                PRIMARY KEY(review, hash)) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS choices_hash ON choices(hash);",
        )?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version != INDEX_VERSION {
            db.execute_batch(&format!("DROP TABLE IF EXISTS files; PRAGMA user_version={INDEX_VERSION};"))?;
        }
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS files(id INTEGER PRIMARY KEY, rel TEXT NOT NULL UNIQUE,
                size INTEGER NOT NULL, mtime INTEGER NOT NULL, hash TEXT NOT NULL, meta TEXT NOT NULL);",
        )?;
        let mut files = BTreeMap::new();
        {
            let mut q = db.prepare("SELECT id, rel, size, mtime, hash, meta FROM files")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let rel: String = r.get(1)?;
                let (album, name) = split_rel(&rel);
                let rec = FileRec {
                    id: r.get(0)?,
                    album: album.into(),
                    name: name.into(),
                    size: r.get::<_, i64>(2)? as u64,
                    mtime: r.get(3)?,
                    hash: r.get(4)?,
                    meta: serde_json::from_str(&r.get::<_, String>(5)?)?,
                    rel,
                };
                files.insert(rec.id, rec);
            }
        }
        let dirs = files.values().filter(|f| !f.album.is_empty()).map(|f| f.album.clone()).collect();
        Ok(Library {
            root,
            db: Mutex::new(db),
            files: RwLock::new(files),
            dirs: RwLock::new(dirs),
            focus: Mutex::new(None),
            wanted: AtomicUsize::new(0),
            thumbs: data_dir.join("thumbs"),
            drafts: data_dir.join("drafts"),
        })
    }

    fn rel_of(&self, p: &Path) -> Option<String> {
        let parts: Option<Vec<&str>> = p.strip_prefix(&self.root).ok()?.iter().map(|c| c.to_str()).collect();
        Some(parts?.join("/"))
    }

    pub fn abs(&self, rel: &str) -> PathBuf {
        fsx::album_dir(&self.root, rel)
    }

    /// Dice quale album si sta guardando, anche mentre la scansione è in corso.
    pub fn focus(&self, album: Option<&str>) {
        *self.focus.lock().unwrap() = album.map(Into::into);
    }

    /// Allinea l'indice al disco, leggendo solo i file nuovi o cambiati.
    pub fn scan(&self, task: &Task) -> Result<ScanReport> {
        if !self.root.is_dir() {
            bail!("la cartella {} non è raggiungibile", self.root.display());
        }
        let w = walk(&self.root, task);
        if task.cancelled() {
            return Ok(ScanReport { cancelled: true, ..Default::default() });
        }
        let mut report = ScanReport { errors: w.errors.iter().map(|e| e.1.clone()).collect(), ..Default::default() };

        let known: HashMap<String, (i64, u64, i64)> =
            self.files.read().unwrap().values().map(|f| (f.rel.clone(), (f.id, f.size, f.mtime))).collect();
        let mut seen = BTreeSet::new();
        let mut fresh: BTreeMap<String, Vec<(String, Found)>> = BTreeMap::new();
        for f in w.files {
            let Some(rel) = self.rel_of(&f.path) else {
                report.errors.push(format!("nome non leggibile: {}", f.path.display()));
                continue;
            };
            let same = known.get(&rel).is_some_and(|k| (k.1, k.2) == (f.md.len(), mtime_ms(&f.md)));
            seen.insert(rel.clone());
            if !same {
                fresh.entry(split_rel(&rel).0.into()).or_default().push((rel, f));
            }
        }

        // Una cartella illeggibile (disco scollegato, permessi) non significa che le foto siano sparite.
        let unreadable: Vec<Option<String>> =
            w.errors.iter().map(|(p, _)| p.as_deref().and_then(|p| self.rel_of(p))).collect();
        let protected = |rel: &str| {
            unreadable.iter().any(|u| match u {
                None => true,
                Some(u) => u.is_empty() || rel == u || rel.starts_with(&format!("{u}/")),
            })
        };
        let gone: Vec<i64> =
            known.iter().filter(|(r, _)| !seen.contains(*r) && !protected(r)).map(|(_, k)| k.0).collect();
        report.removed = gone.len();
        self.forget(&gone)?;

        let mut dirs: BTreeSet<String> = w.dirs.iter().filter_map(|d| self.rel_of(d)).collect();
        dirs.extend(self.files.read().unwrap().values().map(|f| f.album.clone()).filter(|a| !a.is_empty()));
        *self.dirs.write().unwrap() = dirs;

        let total = fresh.values().map(Vec::len).sum::<usize>() as u64;
        let done = AtomicU64::new(0);
        loop {
            // Gruppi piccoli: chi apre un album durante la prima lettura non aspetta quelle degli altri.
            let mut chunk = vec![];
            while chunk.len() < CHUNK {
                let focus = self.focus.lock().unwrap().clone().filter(|a| fresh.contains_key(a));
                let album = focus.or_else(|| fresh.keys().next().cloned());
                let Some(Entry::Occupied(mut next)) = album.map(|a| fresh.entry(a)) else { break };
                let files = next.get_mut();
                chunk.extend(files.drain(..files.len().min(CHUNK - chunk.len())));
                if files.is_empty() {
                    next.remove();
                }
            }
            if chunk.is_empty() {
                break;
            }
            let read: Vec<_> = chunk
                .par_iter()
                .filter(|_| !task.cancelled())
                .map(|(rel, f)| {
                    let r = examine(f, &w.sidecars);
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if n.is_multiple_of(25) || n == total {
                        task.progress("read", n, total);
                    }
                    (rel, f, r)
                })
                .collect();
            let mut recs = vec![];
            for (rel, f, r) in read {
                match r {
                    Ok((meta, hash)) => recs.push((rel.clone(), f.md.len(), mtime_ms(&f.md), hash, meta)),
                    Err(e) => report.errors.push(format!("{rel}: {e}")),
                }
            }
            report.added += recs.len();
            self.store(recs)?;
            if task.cancelled() {
                report.cancelled = true;
                break;
            }
        }
        report.total = self.files.read().unwrap().len();
        Ok(report)
    }

    /// Inserisce o aggiorna file nell'indice.
    pub(crate) fn store(&self, recs: Vec<(String, u64, i64, String, Meta)>) -> Result<()> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let mut out = vec![];
        {
            let mut q = tx.prepare_cached(
                "INSERT INTO files(rel, size, mtime, hash, meta) VALUES(?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(rel) DO UPDATE SET size=?2, mtime=?3, hash=?4, meta=?5 RETURNING id",
            )?;
            for (rel, size, mtime, hash, meta) in recs {
                let id = q.query_row(
                    params![rel, size as i64, mtime, hash, serde_json::to_string(&meta)?],
                    |r| r.get(0),
                )?;
                let (album, name) = split_rel(&rel);
                out.push(FileRec { id, album: album.into(), name: name.into(), size, mtime, hash, meta, rel });
            }
        }
        tx.commit()?;
        let mut files = self.files.write().unwrap();
        let mut dirs = self.dirs.write().unwrap();
        for r in out {
            if !r.album.is_empty() {
                insert_dir(&mut dirs, &r.album);
            }
            files.insert(r.id, r);
        }
        Ok(())
    }

    pub(crate) fn forget(&self, ids: &[i64]) -> Result<()> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        for id in ids {
            tx.prepare_cached("DELETE FROM files WHERE id=?1")?.execute([id])?;
        }
        tx.commit()?;
        let mut files = self.files.write().unwrap();
        ids.iter().for_each(|id| {
            files.remove(id);
        });
        Ok(())
    }

    /// Aggiorna l'indice dopo che un file ha cambiato posto, conservandone l'id.
    pub(crate) fn relocate(&self, moves: &[(String, String)]) -> Result<()> {
        let mut db = self.db.lock().unwrap();
        let mut files = self.files.write().unwrap();
        let by_rel: HashMap<String, i64> = files.values().map(|f| (f.rel.clone(), f.id)).collect();
        let tx = db.transaction()?;
        for (from, to) in moves {
            let Some(id) = by_rel.get(from) else { continue };
            tx.prepare_cached("DELETE FROM files WHERE rel=?1 AND id<>?2")?.execute(params![to, id])?;
            tx.prepare_cached("UPDATE files SET rel=?1 WHERE id=?2")?.execute(params![to, id])?;
        }
        tx.commit()?;
        let mut dirs = self.dirs.write().unwrap();
        for (from, to) in moves {
            if let Some(f) = by_rel.get(from).and_then(|id| files.get_mut(id)) {
                let (album, name) = split_rel(to);
                (f.album, f.name, f.rel) = (album.into(), name.into(), to.clone());
                if !album.is_empty() {
                    insert_dir(&mut dirs, album);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn add_dir(&self, album: &str) {
        insert_dir(&mut self.dirs.write().unwrap(), album);
    }
    pub(crate) fn drop_dir(&self, album: &str) {
        self.dirs.write().unwrap().remove(album);
    }

    pub fn albums(&self) -> Vec<AlbumInfo> {
        let files = self.files.read().unwrap();
        let empty = |p: &str| AlbumInfo { path: p.into(), photos: 0, videos: 0, from: None, to: None, cover: None };
        let mut out: BTreeMap<String, AlbumInfo> =
            self.dirs.read().unwrap().iter().map(|d| (d.clone(), empty(d))).collect();
        let mut covers: HashMap<&str, &FileRec> = HashMap::new();
        for f in files.values() {
            if f.meta.kind == Kind::Photo && !f.meta.cloud_only {
                // Chi non ha data viene dopo.
                let key = |f: &FileRec| (f.meta.taken.is_none(), f.meta.taken, f.id);
                let c = covers.entry(&f.album).or_insert(f);
                if key(f) < key(c) {
                    *c = f;
                }
            }
            let a = out.entry(f.album.clone()).or_insert_with(|| empty(&f.album));
            match f.meta.kind {
                Kind::Photo => a.photos += 1,
                Kind::Video => a.videos += 1,
            }
            if let Some(t) = f.meta.trusted_time() {
                a.from = Some(a.from.map_or(t, |x| x.min(t)));
                a.to = Some(a.to.map_or(t, |x| x.max(t)));
            }
        }
        for (album, f) in covers {
            if let Some(a) = out.get_mut(album) {
                a.cover = Some(f.clone());
            }
        }
        out.into_values().collect()
    }

    /// I file di un album in ordine di scatto; `None` per tutta la libreria.
    pub fn list(&self, album: Option<&str>) -> Vec<FileRec> {
        let files = self.files.read().unwrap();
        let mut v: Vec<_> = files.values().filter(|f| album.is_none_or(|a| f.album == a)).cloned().collect();
        v.sort_by(|a, b| (a.meta.taken, &a.rel).cmp(&(b.meta.taken, &b.rel)));
        v
    }

    pub fn get(&self, id: i64) -> Option<FileRec> {
        self.files.read().unwrap().get(&id).cloned()
    }

    fn thumb_path(&self, hash: &str) -> PathBuf {
        self.thumbs.join(&hash[..2]).join(format!("{hash}.jpg"))
    }

    /// Miniatura dalla cache, creata al momento se manca.
    pub fn thumbnail(&self, path: &Path, hash: &str, meta: &Meta) -> Result<Vec<u8>> {
        if meta.cloud_only || hash.len() < 2 {
            bail!("file presente solo nel cloud");
        }
        let cached = self.thumb_path(hash);
        if let Ok(b) = std::fs::read(&cached) {
            return Ok(b);
        }
        let jpeg = images::render(path, meta.kind, meta.orientation, images::THUMB_SIDE, 80)?;
        let dir = cached.parent().context("cache senza cartella")?;
        std::fs::create_dir_all(dir)?;
        // Due thread possono creare la stessa miniatura: il file compare solo quando è completo.
        let tmp = dir.join(format!("{hash}-{:?}.tmp", std::thread::current().id()));
        std::fs::write(&tmp, &jpeg)?;
        std::fs::rename(&tmp, &cached)?;
        Ok(jpeg)
    }

    /// Dopo una conversione la foto si vede uguale: miniatura, impronta e scelte di Unmess passano al file nuovo.
    pub(crate) fn inherit_thumbnail(&self, from: &str, to: &str) -> Result<()> {
        if from.len() < 2 || to.len() < 2 {
            return Ok(());
        }
        let (a, b) = (self.thumb_path(from), self.thumb_path(to));
        if a.exists() && !b.exists() {
            std::fs::create_dir_all(b.parent().context("cache senza cartella")?)?;
            std::fs::copy(a, b)?;
        }
        let db = self.db.lock().unwrap();
        db.execute("INSERT OR IGNORE INTO prints(hash, data) SELECT ?2, data FROM prints WHERE hash=?1", [from, to])?;
        db.execute("INSERT OR IGNORE INTO choices(review, hash, copies) SELECT review, ?2, copies FROM choices WHERE hash=?1", [from, to])?;
        Ok(())
    }

    /// Prepara in anticipo le miniature mancanti di un album, dalla prima all'ultima.
    pub fn warm_thumbnails(&self, album: &str, task: &Task) -> Result<()> {
        let todo: Vec<_> = self
            .list(Some(album))
            .into_iter()
            .filter(|f| f.hash.len() > 2 && !f.meta.cloud_only && !self.thumb_path(&f.hash).exists())
            .collect();
        let (total, done) = (todo.len() as u64, AtomicU64::new(0));
        let pool = rayon::ThreadPoolBuilder::new().num_threads(WARMERS).build()?;
        pool.install(|| {
            todo.iter().par_bridge().for_each(|f| {
                while self.wanted.load(Ordering::Relaxed) > 0 && !task.cancelled() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                if task.cancelled() {
                    return;
                }
                let _ = self.thumbnail(&self.abs(&f.rel), &f.hash, &f.meta);
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                if n.is_multiple_of(20) && !task.cancelled() {
                    task.progress("thumbs", n, total);
                }
            })
        });
        if !task.cancelled() {
            task.progress("thumbs", total, total);
        }
        Ok(())
    }
}
