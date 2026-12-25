//! Copie di lavoro per ritoccare una foto in un altro programma. Stanno fuori dalla libreria:
//! chi salva sopra il file che ha aperto non tocca mai l'originale.

use crate::codec;
use crate::fsx::quick_hash;
use crate::library::{mtime_ms, FileRec, Library};
use crate::meta::{self, Meta};
use crate::retouch::{self, Edit};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Dopo questo tempo una copia mai aggiunta alla libreria viene tolta.
const KEEP: Duration = Duration::from_secs(30 * 86_400);
const NOTE: &str = "copia.json";

/// Come è nata una copia di lavoro, scritto accanto a lei.
#[derive(Serialize, Deserialize)]
struct Note {
    file: String,
    edit: Edit,
    /// Impronta della copia appena fatta: se è cambiata, qualcuno l'ha ritoccata.
    start: String,
}

/// Una copia di lavoro salvata dall'altro programma.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Draft {
    /// La foto da cui viene.
    pub id: i64,
    pub hash: String,
    pub width: u32,
    pub height: u32,
}

fn dir_of(lib: &Library, f: &FileRec) -> PathBuf {
    lib.drafts.join(&f.hash)
}

fn existing(dir: &Path) -> Option<(Note, PathBuf)> {
    let note: Note = serde_json::from_slice(&fs::read(dir.join(NOTE)).ok()?).ok()?;
    let file = dir.join(&note.file);
    file.is_file().then_some((note, file))
}

/// Percorso e impronta della copia di lavoro di una foto, se è stata ritoccata.
fn retouched(lib: &Library, f: &FileRec) -> Option<(PathBuf, String)> {
    let (note, file) = existing(&dir_of(lib, f))?;
    let hash = quick_hash(&file).ok()?;
    (hash != note.start).then_some((file, hash))
}

/// Prepara la copia da aprire, partendo da `edit`. Una già ritoccata si riprende com'è, a meno di `restart`.
pub fn prepare(lib: &Library, id: i64, edit: Edit, restart: bool) -> Result<PathBuf> {
    let f = lib.get(id).context("la foto non è più nella libreria")?;
    if !retouch::editable(&f) {
        bail!("questo formato non si può ritoccare");
    }
    let src = lib.abs(&f.rel);
    let md = fs::metadata(&src)?;
    if (md.len(), mtime_ms(&md)) != (f.size, f.mtime) {
        bail!("la foto è cambiata nel frattempo: aggiorna la cartella");
    }
    let dir = dir_of(lib, &f);
    if !restart {
        if let Some((note, file)) = existing(&dir) {
            if note.edit == edit || quick_hash(&file)? != note.start {
                return Ok(file);
            }
        }
    }
    let ext = meta::ext(&src);
    let (ext, data) = if edit == Edit::NONE && matches!(ext.as_str(), "jpg" | "jpeg" | "jpe" | "jfif" | "png") {
        (ext.as_str(), fs::read(&src)?)
    } else {
        // Gli altri formati non tutti i programmi li sanno riscrivere.
        let thumb = || Ok(image::load_from_memory(&lib.thumbnail(&src, &f.hash, &f.meta)?)?);
        let mut picture = retouch::apply(&codec::load(&src, f.meta.orientation, &thumb)?.picture, edit);
        codec::reframe_metadata(&mut picture, &f.meta);
        match ext.as_str() {
            "png" | "tif" | "tiff" | "bmp" | "gif" => ("png", codec::write_png(&picture)?),
            _ => ("jpg", codec::write_jpeg(&picture, 97)?),
        }
    };
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    let stem = src.file_stem().unwrap_or_default().to_string_lossy();
    let name = format!("{stem} ritoccata.{ext}");
    let file = dir.join(&name);
    fs::write(&file, data)?;
    let note = Note { file: name, edit, start: quick_hash(&file)? };
    fs::write(dir.join(NOTE), serde_json::to_vec(&note)?)?;
    Ok(file)
}

/// Le copie di lavoro già ritoccate, tra quelle delle foto indicate.
pub fn list(lib: &Library, ids: &[i64]) -> Vec<Draft> {
    let one = |id: &i64| {
        let (_, hash, m) = get(lib, *id)?;
        (m.width > 0).then_some(Draft { id: *id, hash, width: m.width, height: m.height })
    };
    ids.iter().filter_map(one).collect()
}

/// Percorso, impronta e metadati della copia ritoccata di una foto.
pub fn get(lib: &Library, id: i64) -> Option<(PathBuf, String, Meta)> {
    let (file, hash) = retouched(lib, &lib.get(id)?)?;
    let meta = meta::read(&file, &fs::metadata(&file).ok()?, &[]);
    Some((file, hash, meta))
}

pub(crate) fn remove(lib: &Library, f: &FileRec) {
    // Se l'altro programma la tiene aperta ci penserà `purge`.
    let _ = fs::remove_dir_all(dir_of(lib, f));
}

/// Toglie le copie di lavoro abbandonate da tempo.
pub fn purge(lib: &Library) {
    let old = |t: SystemTime| t.elapsed().is_ok_and(|e| e > KEEP);
    for d in fs::read_dir(&lib.drafts).into_iter().flatten().flatten() {
        let files = fs::read_dir(d.path()).into_iter().flatten().flatten();
        let last = files.filter_map(|f| f.metadata().ok()?.modified().ok()).max();
        if last.or_else(|| d.metadata().ok()?.modified().ok()).is_some_and(old) {
            let _ = fs::remove_dir_all(d.path());
        }
    }
}
