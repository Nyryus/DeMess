//! Ritocchi: rotazione, raddrizzamento e ritaglio, o quelli fatti in un altro programma.
//! Il risultato è sempre un file nuovo.

use crate::codec;
use crate::convert::{carry_sidecars, same_facts};
use crate::drafts;
use crate::fsx;
use crate::images;
use crate::jxl::{self, Picture};
use crate::library::{examine, mtime_ms, FileRec, Found, Library};
use crate::meta::{self, Kind};
use crate::ops::{lower_names, text};
use crate::plan::sidecar_names;
use crate::scene::{self, Area, Face};
use crate::Task;
use anyhow::{bail, Context, Result};
use image::GrayImage;
use rayon::prelude::*;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// Come inquadrare di nuovo una foto. Prima i quarti di giro, poi un riquadro inclinato dentro la foto.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    /// Quarti di giro in senso orario.
    pub turns: u8,
    /// Gradi di cui girare la foto in senso orario, dopo i quarti di giro.
    pub angle: f64,
    /// Centro del riquadro, in frazioni della foto già girata di `turns`.
    pub x: f64,
    pub y: f64,
    /// Larghezza e altezza del riquadro, in frazioni della stessa foto.
    pub w: f64,
    pub h: f64,
}

impl Edit {
    pub const NONE: Edit = Edit { turns: 0, angle: 0.0, x: 0.5, y: 0.5, w: 1.0, h: 1.0 };

    /// Riporta il riquadro dentro la foto: prima lo rimpicciolisce, se serve, poi lo sposta.
    /// `aspect` è larghezza diviso altezza della foto già girata.
    pub fn fitted(self, aspect: f64) -> Edit {
        let (s, c) = self.angle.to_radians().sin_cos();
        let (s, c) = (s.abs(), c.abs());
        // Ingombro del riquadro inclinato, in frazioni della foto.
        let (ex, ey) = (self.w * c + self.h / aspect * s, self.w * aspect * s + self.h * c);
        let k = (1.0 / ex.max(ey)).min(1.0);
        let (ex, ey) = (ex * k / 2.0, ey * k / 2.0);
        Edit { x: self.x.max(ex).min(1.0 - ex), y: self.y.max(ey).min(1.0 - ey), w: self.w * k, h: self.h * k, ..self }
    }
}

/// Una versione ritoccata che vale la pena guardare.
#[derive(Debug, Clone, Serialize)]
pub struct Proposal {
    /// Posizione nel gruppo della foto da cui parte.
    pub shot: usize,
    pub edit: Edit,
    pub notes: Vec<String>,
}

/// Lato lungo dell'immagine su cui si cercano i ritocchi.
const LOOK_SIDE: u32 = 1024;

/// Il formato si può rileggere per intero e riscrivere?
pub(crate) fn editable(f: &FileRec) -> bool {
    f.meta.kind == Kind::Photo && !f.meta.cloud_only && !meta::is_raw(Path::new(&f.name))
}

/// Cerca un'inquadratura migliore per una foto della libreria.
pub(crate) fn propose(lib: &Library, f: &FileRec) -> Option<(Edit, Vec<String>)> {
    if !editable(f) {
        return None;
    }
    let jpeg = images::render(&lib.abs(&f.rel), f.meta.kind, f.meta.orientation, LOOK_SIDE, 92).ok()?;
    suggest(&image::load_from_memory(&jpeg).ok()?.into_luma8())
}

/// Cerca un'inquadratura migliore. Nel dubbio non propone nulla.
pub fn suggest(img: &GrayImage) -> Option<(Edit, Vec<String>)> {
    let aspect = img.width() as f64 / img.height() as f64;
    let mut notes = vec![];
    let mut edit = Edit::NONE;
    if let Some(t) = scene::tilt(img).filter(|t| t.abs() >= 0.8) {
        edit.angle = -(t as f64 * 10.0).round() / 10.0;
        edit = edit.fitted(aspect);
        notes.push(format!("Raddrizzata di {:.1}°", t.abs()).replace('.', ","));
    }
    let faces = scene::faces(img);
    let (sure, maybe): (Vec<Face>, Vec<Face>) = faces.into_iter().partition(|f| f.sure);
    if let Some(a) = around_faces(&sure) {
        // Stesse proporzioni della foto. Sotto il 60% del lato si perderebbero troppi pixel.
        let size = a.width().max(a.height()).max(0.6);
        let close = Edit { x: (a.x0 + a.x1) / 2.0, y: (a.y0 + a.y1) / 2.0, w: size, h: size, ..edit }.fitted(aspect);
        let cuts = |f: &Face| {
            let (x, y) = ((f.area.x0 + f.area.x1) / 2.0, (f.area.y0 + f.area.y1) / 2.0);
            (x - close.x).abs() > close.w / 2.0 || (y - close.y).abs() > close.h / 2.0
        };
        if size < 0.85 * edit.w && !maybe.iter().any(cuts) {
            edit = close;
            notes.push("Ritagliata sulle persone".into());
        }
    }
    (!notes.is_empty()).then_some((edit, notes))
}

/// I volti con un po' d'aria sopra e il busto sotto. `None` se le persone sono solo un dettaglio del luogo.
fn around_faces(faces: &[Face]) -> Option<Area> {
    let tallest = faces.iter().map(|f| f.area.height()).fold(0.0, f64::max);
    if tallest < 0.07 {
        return None;
    }
    let all = faces.iter().map(|f| f.area).reduce(Area::union)?;
    let widest = faces.iter().map(|f| f.area.width()).fold(0.0, f64::max);
    Some(Area { x0: all.x0 - 1.5 * widest, x1: all.x1 + 1.5 * widest, y0: all.y0 - tallest, y1: all.y1 + 3.0 * tallest })
}

/// Applica i ritocchi ai pixel.
pub fn apply(p: &Picture, edit: Edit) -> Picture {
    let p = turned(p, edit.turns % 4);
    let edit = edit.fitted(p.width as f64 / p.height as f64);
    let (pw, ph) = (p.width as f64, p.height as f64);
    let size = |v: f64, max: u32| (v.round() as u32).clamp(1, max);
    let (w, h) = (size(edit.w * pw, p.width), size(edit.h * ph, p.height));
    let c = p.channels as usize;
    let px = if p.deep { 2 } else { 1 };
    let row = w as usize * c * px;
    let mut data = vec![0u8; row * h as usize];
    if edit.angle.abs() < 1e-6 {
        // Senza rotazione i pixel restano esattamente quelli.
        let x0 = ((edit.x * pw - w as f64 / 2.0).round().max(0.0) as u32).min(p.width - w) as usize;
        let y0 = ((edit.y * ph - h as f64 / 2.0).round().max(0.0) as u32).min(p.height - h) as usize;
        let from = p.width as usize * c * px;
        data.chunks_exact_mut(row).enumerate().for_each(|(y, out)| {
            let at = (y0 + y) * from + x0 * c * px;
            out.copy_from_slice(&p.data[at..at + row]);
        });
        return Picture { width: w, height: h, data, ..p };
    }
    let (s, k) = edit.angle.to_radians().sin_cos();
    let sample = |x: i64, y: i64, ch: usize| -> f32 {
        let (x, y) = (x.clamp(0, p.width as i64 - 1) as usize, y.clamp(0, p.height as i64 - 1) as usize);
        let i = (y * p.width as usize + x) * c + ch;
        if p.deep { u16::from_ne_bytes([p.data[i * 2], p.data[i * 2 + 1]]) as f32 } else { p.data[i] as f32 }
    };
    data.par_chunks_exact_mut(row).enumerate().for_each(|(y, out)| {
        for x in 0..w as usize {
            let (dx, dy) = (x as f64 + 0.5 - w as f64 / 2.0, y as f64 + 0.5 - h as f64 / 2.0);
            // Dal risultato alla foto di partenza si gira al contrario.
            let (sx, sy) = (edit.x * pw + dx * k + dy * s - 0.5, edit.y * ph - dx * s + dy * k - 0.5);
            let (fx, fy) = (sx.floor(), sy.floor());
            let (wx, wy) = (cubic((sx - fx) as f32), cubic((sy - fy) as f32));
            for ch in 0..c {
                let mut v = 0f32;
                for (j, b) in wy.iter().enumerate() {
                    for (i, a) in wx.iter().enumerate() {
                        v += a * b * sample(fx as i64 + i as i64 - 1, fy as i64 + j as i64 - 1, ch);
                    }
                }
                let at = (x * c + ch) * px;
                if p.deep {
                    out[at..at + 2].copy_from_slice(&(v.round().clamp(0.0, 65535.0) as u16).to_ne_bytes());
                } else {
                    out[at] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    });
    Picture { width: w, height: h, data, ..p }
}

/// Pesi di Catmull-Rom per i quattro pixel attorno a un punto.
fn cubic(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [(-t3 + 2.0 * t2 - t) / 2.0, (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0, (-3.0 * t3 + 4.0 * t2 + t) / 2.0, (t3 - t2) / 2.0]
}

fn turned(p: &Picture, turns: u8) -> Picture {
    if turns == 0 {
        return p.clone();
    }
    let (w, h) = (p.width as usize, p.height as usize);
    let n = p.channels as usize * if p.deep { 2 } else { 1 };
    let (nw, nh) = if turns == 2 { (w, h) } else { (h, w) };
    let mut data = Vec::with_capacity(p.data.len());
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match turns {
                1 => (y, h - 1 - x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (w - 1 - y, x),
            };
            let i = (sy * w + sx) * n;
            data.extend_from_slice(&p.data[i..i + n]);
        }
    }
    Picture { width: nw as u32, height: nh as u32, data, ..p.clone() }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Version {
    Edit(Edit),
    /// La copia di lavoro salvata da un altro programma, con l'impronta di quella che si è vista.
    Draft(String),
}

#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    pub id: i64,
    pub version: Version,
}

#[derive(Debug, Clone, Serialize)]
pub struct Saved {
    /// Posizione della richiesta.
    pub request: usize,
    /// La foto nuova.
    pub id: i64,
}

#[derive(Debug, Default, Serialize)]
pub struct RetouchReport {
    /// Voce della cronologia, per annullare. `None` se non è stato salvato nulla.
    pub batch: Option<i64>,
    pub saved: Vec<Saved>,
    pub errors: Vec<String>,
    pub cancelled: bool,
}

fn label(n: usize) -> String {
    if n == 1 { "Salvata 1 foto ritoccata".into() } else { format!("Salvate {n} foto ritoccate") }
}

/// Salva le versioni ritoccate accanto agli originali, che non vengono toccati.
pub fn save(lib: &Library, requests: &[Request], task: &Task) -> Result<RetouchReport> {
    let mut report = RetouchReport::default();
    let batch = {
        let db = lib.db.lock().unwrap();
        db.execute("INSERT INTO batches(at, label) VALUES(?1, ?2)", params![chrono::Utc::now().timestamp(), label(requests.len())])?;
        db.last_insert_rowid()
    };
    // Una alla volta: una foto intera occupa molta memoria e ogni passaggio usa già tutti i core.
    for (i, r) in requests.iter().enumerate() {
        if task.cancelled() {
            report.cancelled = true;
            break;
        }
        match lib.get(r.id) {
            Some(f) => match save_one(lib, batch, &f, &r.version, &mut report.errors) {
                Ok(id) => report.saved.push(Saved { request: i, id }),
                Err(e) => report.errors.push(format!("{}: {e:#}", f.rel)),
            },
            None => report.errors.push("una foto non è più nella libreria".into()),
        }
        task.progress("retouch", i as u64 + 1, requests.len() as u64);
    }
    let db = lib.db.lock().unwrap();
    db.execute("DELETE FROM ops WHERE batch=?1 AND done=0", [batch])?;
    if report.saved.is_empty() {
        db.execute("DELETE FROM batches WHERE id=?1", [batch])?;
    } else {
        db.execute("UPDATE batches SET label=?2 WHERE id=?1", params![batch, label(report.saved.len())])?;
        report.batch = Some(batch);
    }
    Ok(report)
}

fn save_one(lib: &Library, batch: i64, f: &FileRec, version: &Version, notes: &mut Vec<String>) -> Result<i64> {
    if let Version::Edit(e) = version {
        if ![e.angle, e.x, e.y, e.w, e.h].iter().all(|v| v.is_finite()) || e.w <= 0.0 || e.h <= 0.0 {
            bail!("ritaglio non valido");
        }
    }
    if !editable(f) {
        bail!("questo formato non si può ritoccare");
    }
    let src = lib.abs(&f.rel);
    let md = fs::metadata(&src)?;
    if (md.len(), mtime_ms(&md)) != (f.size, f.mtime) {
        bail!("è cambiata nel frattempo");
    }
    let thumb = || Ok(image::load_from_memory(&lib.thumbnail(&src, &f.hash, &f.meta)?)?);
    let loaded = codec::load(&src, f.meta.orientation, &thumb)?;
    let mut picture = match version {
        Version::Edit(edit) => apply(&loaded.picture, *edit),
        Version::Draft(seen) => {
            let (path, hash, m) = drafts::get(lib, f.id).context("la versione ritoccata non c'è più")?;
            if hash != *seen {
                bail!("la versione ritoccata è cambiata nel frattempo");
            }
            // L'altro programma può aver perso data e luogo: si riprendono dall'originale.
            let draft = codec::load(&path, m.orientation, &|| bail!("formato inatteso"))?.picture;
            Picture { exif: loaded.picture.exif.clone(), xmp: loaded.picture.xmp.clone(), ..draft }
        }
    };
    drop(loaded);
    codec::reframe_metadata(&mut picture, &f.meta);
    // Si resta nel formato di partenza quando si può, senza perdere nulla se lui non perdeva nulla.
    let (ext, data) = match meta::ext(&src).as_str() {
        "jxl" => ("jxl", jxl::encode(&picture, false)?),
        "png" | "tif" | "tiff" | "bmp" | "gif" => ("png", codec::write_png(&picture)?),
        _ => ("jpg", codec::write_jpeg(&picture, 95)?),
    };
    let free = fs4::available_space(&lib.root)?;
    if data.len() as u64 + 50_000_000 > free {
        bail!("spazio insufficiente sul disco: liberi solo {} MB", free / 1_000_000);
    }

    let dir = src.parent().context("file senza cartella")?;
    let stem = src.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let used = lower_names(dir);
    // Anche con un'altra estensione, un nome già usato farebbe credere che i due file vadano insieme.
    let busy = |s: &str| used.iter().any(|u| Path::new(u).file_stem().is_some_and(|x| x.to_string_lossy() == s.to_lowercase()));
    let name = |n: usize| if n < 2 { format!("{stem} ritoccata") } else { format!("{stem} ritoccata {n}") };
    let name = (1..).map(name).find(|s| !busy(s)).unwrap() + "." + ext;
    let dst = dir.join(&name);

    let op = {
        let db = lib.db.lock().unwrap();
        db.execute("INSERT INTO ops(batch, kind, src, dst) VALUES(?1, 'retouch', ?2, ?3)", params![batch, text(&src)?, text(&dst)?])?;
        db.last_insert_rowid()
    };
    let before = meta::read(&src, &md, &[]);
    fsx::write_verified(&dst, &data, md.modified()?, |tmp| {
        let back = codec::load(tmp, 1, &|| bail!("formato inatteso"))?.picture;
        if !codec::looks_like(&codec::to_image(&back)?, &codec::to_image(&picture)?) {
            bail!("il file salvato non corrisponde all'anteprima");
        }
        same_facts(&before, &meta::read(tmp, &fs::metadata(tmp)?, &[]))
    })?;
    let hash = blake3::hash(&data).to_hex().to_string();
    lib.db.lock().unwrap().execute("UPDATE ops SET done=1, hash=?2 WHERE id=?1", params![op, hash])?;
    carry_sidecars(lib, batch, &src, &dst, true, notes)?;

    let sidecars = HashMap::from([(dir.to_path_buf(), sidecar_names(dir))]);
    let found = Found { md: fs::metadata(&dst)?, path: dst };
    let (m, hash) = examine(&found, &sidecars)?;
    let rel = if f.album.is_empty() { name } else { format!("{}/{name}", f.album) };
    lib.store(vec![(rel.clone(), found.md.len(), mtime_ms(&found.md), hash, m)])?;
    if matches!(version, Version::Draft(_)) {
        drafts::remove(lib, f);
    }
    lib.list(Some(&f.album)).into_iter().find(|x| x.rel == rel).map(|x| x.id).context("la foto salvata non è nell'indice")
}

/// Toglie una versione ritoccata, purché sia ancora quella salvata e l'originale ci sia.
/// `false` se non c'era nulla da fare.
pub(crate) fn undo_one(original: &Path, saved: &Path, hash: Option<&str>) -> Result<bool> {
    if !saved.exists() {
        return Ok(false);
    }
    let name = saved.display();
    if hash != Some(fsx::full_hash(saved)?.to_hex().as_str()) {
        bail!("{name}: è cambiata dopo il salvataggio, quindi resta");
    }
    if !original.exists() {
        bail!("{name}: l'originale non è più al suo posto, quindi la foto ritoccata resta");
    }
    fs::remove_file(saved)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ogni pixel dice da dove viene.
    fn map(w: u32, h: u32) -> Picture {
        let data = (0..h).flat_map(|y| (0..w).flat_map(move |x| [x as u8, y as u8, 7])).collect();
        Picture { width: w, height: h, channels: 3, deep: false, data, icc: None, exif: None, xmp: None }
    }
    fn at(p: &Picture, x: u32, y: u32) -> [u8; 2] {
        let i = ((y * p.width + x) * 3) as usize;
        [p.data[i], p.data[i + 1]]
    }

    #[test]
    fn crops_keep_the_exact_pixels() {
        let p = map(200, 100);
        assert_eq!(apply(&p, Edit::NONE), p);
        let c = apply(&p, Edit { x: 0.5, y: 0.3, w: 0.5, h: 0.2, ..Edit::NONE });
        assert_eq!((c.width, c.height, at(&c, 0, 0), at(&c, 99, 19)), (100, 20, [50, 20], [149, 39]));
    }

    #[test]
    fn quarter_turns_are_clockwise() {
        let p = map(200, 100);
        let t = apply(&p, Edit { turns: 1, ..Edit::NONE });
        // L'angolo in alto a sinistra finisce in alto a destra.
        assert_eq!((t.width, t.height, at(&t, 99, 0), at(&t, 0, 0)), (100, 200, [0, 0], [0, 99]));
        assert_eq!(apply(&apply(&t, Edit { turns: 1, ..Edit::NONE }), Edit { turns: 2, ..Edit::NONE }), p);
        assert_eq!(apply(&t, Edit { turns: 3, ..Edit::NONE }), p);
    }

    #[test]
    fn straightening_turns_the_right_way_and_leaves_no_corners() {
        // Il centro del bordo destro, girando la foto in senso orario, scende: lì arriva ciò che stava più in alto.
        let p = map(200, 200);
        let t = apply(&p, Edit { angle: 10.0, w: 0.8, h: 0.8, ..Edit::NONE });
        let [x, y] = at(&t, 159, 80);
        assert!(x > 175 && (80..92).contains(&y), "{x} {y}");
        let white = Picture { data: vec![255; 200 * 100 * 3], ..map(200, 100) };
        for angle in [-45.0, -8.0, 3.0, 30.0] {
            let e = Edit { angle, x: 0.1, y: 0.95, ..Edit::NONE }.fitted(2.0);
            let (s, c) = f64::to_radians(angle).sin_cos();
            for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let (dx, dy) = (i * e.w * 200.0 / 2.0, j * e.h * 100.0 / 2.0);
                let (x, y) = (e.x * 200.0 + dx * c + dy * s, e.y * 100.0 - dx * s + dy * c);
                assert!((-1e-6..200.001).contains(&x) && (-1e-6..100.001).contains(&y), "{angle}: {x} {y}");
            }
            assert!(apply(&white, e).data.iter().all(|v| *v == 255));
        }
    }

    #[test]
    fn nothing_to_say_about_a_plain_photo() {
        assert!(suggest(&GrayImage::from_pixel(1024, 768, image::Luma([90]))).is_none());
    }
}
