//! Riconosce la stessa foto anche quando il file è diverso: ricompressa da WhatsApp,
//! rimpicciolita, con i metadati cambiati o convertita in un altro formato.
//!
//! Un'impronta minuscola trova in fretta i candidati in tutta la libreria, poi le due miniature
//! si confrontano pixel per pixel. Due scatti della stessa scena, anche a un istante di distanza,
//! non coincidono mai così bene.

use crate::library::{FileRec, Library};
use crate::meta::{Kind, Meta};
use crate::Task;
use anyhow::Result;
use image::imageops::{self, FilterType};
use image::RgbImage;
use rayon::prelude::*;
use rusqlite::params;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const GRID: u32 = 16;
const BYTES: usize = 4 + (GRID * GRID) as usize + 48;
/// Lato lungo a cui si confrontano le miniature.
const SIDE: u32 = 180;

/// Impronta di una foto: proporzioni, luminosità 16×16 normalizzata, colore 4×4.
pub(crate) struct Print {
    aspect: f32,
    luma: [f32; (GRID * GRID) as usize],
    color: [u8; 48],
}

fn encode(img: &RgbImage) -> [u8; BYTES] {
    let mut out = [0; BYTES];
    out[..2].copy_from_slice(&(img.width() as u16).to_le_bytes());
    out[2..4].copy_from_slice(&(img.height() as u16).to_le_bytes());
    let small = imageops::resize(img, GRID, GRID, FilterType::Triangle);
    let split = BYTES - 48;
    out[4..split].copy_from_slice(imageops::grayscale(&small).as_raw());
    out[split..].copy_from_slice(imageops::resize(img, 4, 4, FilterType::Triangle).as_raw());
    out
}

fn decode(b: &[u8]) -> Option<Print> {
    if b.len() != BYTES {
        return None;
    }
    let (w, h) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
    let mut luma: [f32; 256] = std::array::from_fn(|i| b[4 + i] as f32);
    let mean = luma.iter().sum::<f32>() / 256.0;
    luma.iter_mut().for_each(|v| *v -= mean);
    let norm = luma.iter().map(|v| v * v).sum::<f32>().sqrt();
    // Un'immagine quasi uniforme somiglia a tutte le altre: meglio non dire nulla.
    if norm < 16.0 * 4.0 || h == 0 {
        return None;
    }
    luma.iter_mut().for_each(|v| *v /= norm);
    Some(Print { aspect: w as f32 / h as f32, luma, color: b[BYTES - 48..].try_into().ok()? })
}

/// Le due foto possono essere la stessa, a giudicare dall'impronta? Più alto è più simile.
fn likeness(a: &Print, b: &Print) -> Option<f32> {
    if (a.aspect / b.aspect - 1.0).abs() > 0.02 {
        return None;
    }
    let dot: f32 = a.luma.iter().zip(&b.luma).map(|(x, y)| x * y).sum();
    if dot < 0.97 {
        return None;
    }
    let color: u32 = a.color.iter().zip(&b.color).map(|(x, y)| x.abs_diff(*y) as u32).sum();
    (color < 48 * 12).then_some(dot)
}

/// Le date escludono che sia la stessa foto? Una differenza di ore esatte è solo il fuso orario.
fn dates_agree(a: &Meta, b: &Meta) -> bool {
    match (a.trusted_time(), b.trusted_time()) {
        (Some(x), Some(y)) if a.exact_time && b.exact_time => {
            let gap = (x - y).abs();
            gap <= 1 || (gap <= 14 * 3600 && gap % 3600 == 0)
        }
        _ => true,
    }
}

/// Confronto pixel per pixel. Soglie misurate su 162 foto vere: ricomprimere e rimpicciolire
/// porta la differenza media fino a 3,1 e quella del riquadro peggiore fino a 10; due scatti
/// diversi a mano libera, anche a due secondi l'uno dall'altro, partono da 18 e 41.
fn same_picture(a: &RgbImage, b: &RgbImage) -> bool {
    let fit = |i: &RgbImage| {
        let k = SIDE as f32 / i.width().max(i.height()) as f32;
        ((i.width() as f32 * k).round().max(1.0) as u32, (i.height() as f32 * k).round().max(1.0) as u32)
    };
    let (w, h) = fit(a);
    let [a, b] = [a, b].map(|i| imageops::resize(i, w, h, FilterType::Triangle));
    let n = (w * h) as f32;
    let mean = |i: &RgbImage| {
        let mut m = [0f32; 3];
        i.pixels().for_each(|p| (0..3).for_each(|c| m[c] += p[c] as f32));
        m.map(|v| v / n)
    };
    let (ma, mb) = (mean(&a), mean(&b));
    if (0..3).any(|c| (ma[c] - mb[c]).abs() > 10.0) {
        return false;
    }
    const BLOCK: u32 = 6;
    let cols = w.div_ceil(BLOCK);
    let mut blocks = vec![(0f32, 0u32); (cols * h.div_ceil(BLOCK)) as usize];
    let (mut total, mut spread) = (0f32, 0f32);
    for (x, y, p) in a.enumerate_pixels() {
        let q = b.get_pixel(x, y);
        let diff = |c: usize| ((p[c] as f32 - ma[c]) - (q[c] as f32 - mb[c])).abs();
        let e = (diff(0) + diff(1) + diff(2)) / 3.0;
        total += e;
        spread += (p[1] as f32 - ma[1]).abs();
        let k = &mut blocks[(y / BLOCK * cols + x / BLOCK) as usize];
        *k = (k.0 + e, k.1 + 1);
    }
    // I riquadri tagliati dal bordo hanno pochi pixel e farebbero testo da soli.
    let worst = blocks.iter().filter(|b| b.1 == BLOCK * BLOCK).map(|b| b.0 / b.1 as f32).fold(0.0, f32::max);
    // In una foto poco contrastata anche due scene diverse distano poco.
    total / n <= (0.15 * spread / n).min(3.3) && worst <= 10.5
}

fn load(lib: &Library, path: &std::path::Path, hash: &str, meta: &Meta) -> Option<RgbImage> {
    let jpeg = lib.thumbnail(path, hash, meta).ok()?;
    Some(image::load_from_memory(&jpeg).ok()?.into_rgb8())
}

pub(crate) struct Photo {
    pub path: PathBuf,
    pub hash: String,
    pub meta: Meta,
}

/// Impronte delle foto indicate, calcolando e conservando quelle che mancano.
pub(crate) fn prints(lib: &Library, photos: &[Photo], phase: &'static str, task: &Task) -> Result<HashMap<String, Print>> {
    let mut known: HashMap<String, Vec<u8>> = {
        let db = lib.db.lock().unwrap();
        let mut q = db.prepare("SELECT hash, data FROM prints")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut seen = HashSet::new();
    let todo: Vec<&Photo> =
        photos.iter().filter(|p| p.hash.len() > 2 && !known.contains_key(&p.hash) && seen.insert(&p.hash)).collect();
    let (total, done) = (todo.len() as u64, AtomicU64::new(0));
    for chunk in todo.chunks(256) {
        if task.cancelled() {
            break;
        }
        let fresh: Vec<(String, Vec<u8>)> = chunk
            .par_iter()
            .filter(|_| !task.cancelled())
            .filter_map(|p| {
                let r = load(lib, &p.path, &p.hash, &p.meta).map(|i| (p.hash.clone(), encode(&i).to_vec()));
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                if n.is_multiple_of(20) || n == total {
                    task.progress(phase, n, total);
                }
                r
            })
            .collect();
        let mut db = lib.db.lock().unwrap();
        let tx = db.transaction()?;
        for (hash, data) in &fresh {
            tx.prepare_cached("INSERT OR REPLACE INTO prints(hash, data) VALUES(?1, ?2)")?.execute(params![hash, data])?;
        }
        tx.commit()?;
        known.extend(fresh);
    }
    Ok(photos.iter().filter_map(|p| Some((p.hash.clone(), decode(known.get(&p.hash)?)?))).collect())
}

/// Per ogni foto, quella della libreria che mostra la stessa immagine in un altro file.
pub(crate) fn find(lib: &Library, new: &[Photo], task: &Task) -> Result<Vec<Option<FileRec>>> {
    let none = || Ok(vec![None; new.len()]);
    // Un'impronta costa quanto una miniatura: si preparano solo quelle delle foto che la data non esclude già.
    let mut shelf = lib.list(None);
    shelf.retain(|f| {
        f.meta.kind == Kind::Photo
            && !f.meta.cloud_only
            && !f.hash.is_empty()
            && new.iter().any(|p| dates_agree(&p.meta, &f.meta))
    });
    if new.is_empty() || shelf.is_empty() {
        return none();
    }
    let of = |f: &FileRec| Photo { path: lib.abs(&f.rel), hash: f.hash.clone(), meta: f.meta.clone() };
    let mine = prints(lib, &shelf.iter().map(of).collect::<Vec<_>>(), "prints", task)?;
    let theirs = prints(lib, new, "prints", task)?;
    if task.cancelled() {
        return none();
    }
    let shelf: Vec<(&FileRec, &Print)> = shelf.iter().filter_map(|f| Some((f, mine.get(&f.hash)?))).collect();
    let (total, done) = (new.len() as u64, AtomicU64::new(0));
    Ok(new
        .par_iter()
        .map(|p| {
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_multiple_of(20) || n == total {
                task.progress("twins", n, total);
            }
            let print = theirs.get(&p.hash).filter(|_| !task.cancelled())?;
            let mut near: Vec<(f32, &FileRec)> = shelf
                .iter()
                .filter_map(|(f, q)| Some((likeness(print, q)?, *f)))
                .filter(|(_, f)| dates_agree(&p.meta, &f.meta))
                .collect();
            if near.is_empty() {
                return None;
            }
            near.sort_by(|a, b| b.0.total_cmp(&a.0));
            let img = load(lib, &p.path, &p.hash, &p.meta)?;
            near.iter()
                .take(8)
                .find(|(_, f)| load(lib, &lib.abs(&f.rel), &f.hash, &f.meta).is_some_and(|i| same_picture(&img, &i)))
                .map(|(_, f)| (*f).clone())
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_zones_do_not_separate_a_photo_from_itself() {
        let at = |t| Meta { taken: Some(t), exact_time: true, date_source: Some(crate::meta::DateSource::Exif), ..Default::default() };
        assert!(dates_agree(&at(1000), &at(1000 + 7200)));
        assert!(!dates_agree(&at(1000), &at(1003)));
        assert!(dates_agree(&at(1000), &Meta::default()));
    }
}
