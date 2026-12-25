//! Propone in quali album mettere un insieme di foto, spiegando perché.

use crate::geo::{self, km, Place};
use crate::library::{self, FileRec, Found, Library};
use crate::meta::{self, Kind, Meta, Origin};
use crate::names::{self, ymd};
use crate::{fsx, twins, Task};
use anyhow::Result;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// Una pausa più lunga di così separa due eventi: di solito è la notte.
const EVENT_GAP: i64 = 14 * HOUR;
/// Lontano da casa, giorni consecutivi fanno parte dello stesso viaggio.
const TRIP_GAP: i64 = 48 * HOUR;
const AWAY_KM: f64 = 50.0;
/// Sotto queste soglie un evento non merita un album e finisce in "Varie" del mese.
const MIN_EVENT: usize = 12;
const MIN_EVENT_AWAY: usize = 4;

pub const SCREENSHOTS: &str = "Screenshot";
pub const WHATSAPP: &str = "WhatsApp";
const MISC: &str = "Varie";
const UNDATED: &str = "Senza data";

pub enum Source {
    /// File e cartelle scelti dall'utente.
    Paths(Vec<PathBuf>),
    /// Foto già nella libreria, da riordinare.
    Library(Vec<i64>),
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanItem {
    pub path: PathBuf,
    pub name: String,
    /// Valorizzato se il file è già nella libreria: in quel caso si può solo spostare.
    pub lib_id: Option<i64>,
    /// Album attuale, per i file già nella libreria.
    pub album: Option<String>,
    pub size: u64,
    pub hash: String,
    pub meta: Meta,
    /// Dove si trova già una copia identica.
    pub duplicate_of: Option<String>,
    /// La foto della libreria che è già questa. Se `duplicate_of` è vuoto il file è diverso
    /// ma l'immagine è la stessa, per esempio ricompressa.
    pub existing: Option<FileRec>,
    /// Nome della cartella di origine, se dice qualcosa sul contenuto.
    pub folder: Option<String>,
    /// Album che riproduce la cartella di origine così com'è, per i file che arrivano da una cartella aggiunta.
    pub layout: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub album: String,
    pub is_new: bool,
    pub score: f32,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    Event,
    Trip,
    Folder,
    Misc,
    Undated,
    Whatsapp,
    Screenshots,
}

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub kind: GroupKind,
    pub items: Vec<usize>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub place: Option<String>,
    /// Le date vengono solo dal file, quindi potrebbero essere sbagliate.
    pub uncertain: bool,
    /// Dalla proposta migliore alla peggiore, mai vuoto.
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Default, Serialize)]
pub struct Plan {
    pub items: Vec<PlanItem>,
    /// Le foto divise per data e luogo, qualunque fosse la loro cartella.
    pub groups: Vec<Group>,
    /// Le stesse foto nelle cartelle da cui arrivano. Vuoto se non è stata aggiunta nessuna cartella.
    pub kept: Vec<Group>,
    pub errors: Vec<String>,
    /// Le foto stanno sullo stesso disco della libreria, quindi si possono anche spostare.
    pub can_move: bool,
    pub cancelled: bool,
}

pub fn analyze(lib: &Library, source: Source, task: &Task) -> Result<Plan> {
    let mut plan = Plan { can_move: true, ..Default::default() };
    match source {
        Source::Library(ids) => {
            plan.items = ids.into_iter().filter_map(|id| lib.get(id)).map(|f| from_library(lib, f)).collect();
        }
        Source::Paths(paths) => {
            plan.can_move = paths.iter().all(|p| fsx::same_volume(p, &lib.root));
            collect(lib, paths, &mut plan, task)?;
            if !task.cancelled() {
                find_duplicates(lib, &mut plan.items, task);
                find_twins(lib, &mut plan.items, task)?;
            }
        }
    }
    if task.cancelled() {
        return Ok(Plan { cancelled: true, ..Default::default() });
    }
    task.progress("group", 0, 0);
    forget_devices(&mut plan.items);
    let (files, albums) = (lib.list(None), lib.albums().into_iter().map(|a| a.path).collect::<Vec<_>>());
    plan.groups = group(&plan.items, &files, &albums, false);
    if plan.items.iter().any(|i| i.layout.is_some()) {
        plan.kept = group(&plan.items, &files, &albums, true);
    }
    Ok(plan)
}

fn from_library(lib: &Library, f: FileRec) -> PlanItem {
    PlanItem {
        path: lib.abs(&f.rel),
        lib_id: Some(f.id),
        size: f.size,
        hash: f.hash,
        meta: f.meta,
        duplicate_of: None,
        existing: None,
        folder: f.album.rsplit('/').find(|p| names::meaningful_folder(p)).map(Into::into),
        layout: None,
        album: Some(f.album),
        name: f.name,
    }
}

fn collect(lib: &Library, paths: Vec<PathBuf>, plan: &mut Plan, task: &Task) -> Result<()> {
    // Quello che è già dentro la libreria si riordina, non si aggiunge.
    let known: HashMap<PathBuf, FileRec> = lib.list(None).into_iter().map(|f| (lib.abs(&f.rel), f)).collect();
    let mut seen = HashSet::new();
    // Con più cartelle insieme serve anche il loro nome, per non mescolarne il contenuto.
    let single = paths.len() == 1;
    let mut files: Vec<(Found, PathBuf, bool)> = vec![];
    let mut sidecars: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for p in paths {
        let p = std::path::absolute(&p)?;
        if p.is_dir() {
            let w = library::walk(&p, task);
            plan.errors.extend(w.errors.into_iter().map(|e| e.1));
            sidecars.extend(w.sidecars);
            files.extend(w.files.into_iter().map(|f| (f, p.clone(), true)));
        } else if meta::kind_of(&p).is_some() {
            let dir = p.parent().unwrap_or(&p).to_path_buf();
            if !sidecars.contains_key(&dir) {
                sidecars.insert(dir.clone(), sidecar_names(&dir));
            }
            match std::fs::metadata(&p) {
                Ok(md) => files.push((Found { path: p, md }, dir, false)),
                Err(e) => plan.errors.push(format!("{}: {e}", p.display())),
            }
        }
    }
    files.retain(|(f, ..)| seen.insert(f.path.clone()));

    let (total, done) = (files.len() as u64, AtomicU64::new(0));
    let results: Vec<_> = files
        .par_iter()
        .filter(|_| !task.cancelled())
        .map(|(f, base, added)| {
            let item = match known.get(&f.path) {
                Some(rec) => Ok(from_library(lib, rec.clone())),
                None => library::examine(f, &sidecars)
                    .map(|(meta, hash)| PlanItem {
                        name: f.path.file_name().unwrap_or_default().to_string_lossy().into(),
                        path: f.path.clone(),
                        lib_id: None,
                        album: None,
                        size: f.md.len(),
                        hash,
                        meta,
                        duplicate_of: None,
                        existing: None,
                        folder: source_folder(&f.path, base),
                        layout: if *added { layout(&f.path, base, single) } else { None },
                    })
                    .map_err(|e| format!("{}: {e}", f.path.display())),
            };
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_multiple_of(25) || n == total {
                task.progress("read", n, total);
            }
            item
        })
        .collect();
    for r in results {
        match r {
            Ok(i) => plan.items.push(i),
            Err(e) => plan.errors.push(e),
        }
    }
    Ok(())
}

pub(crate) fn sidecar_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| matches!(meta::ext(Path::new(n)).as_str(), "xmp" | "aae" | "json"))
        .collect()
}

/// La cartella più vicina con un nome che significa qualcosa, senza risalire oltre `base`.
fn source_folder(file: &Path, base: &Path) -> Option<String> {
    file.ancestors()
        .skip(1)
        .take_while(|a| a.starts_with(base))
        .filter_map(|a| a.file_name()?.to_str())
        .find(|n| names::meaningful_folder(n))
        .map(Into::into)
}

/// L'album che riproduce la cartella di `file`: il percorso dentro `base`, o `base` stessa per i file sciolti.
fn layout(file: &Path, base: &Path, single: bool) -> Option<String> {
    let inner = file.parent()?.strip_prefix(base).ok()?;
    let base = base.file_name().filter(|_| !single || inner.as_os_str().is_empty());
    let parts: Vec<String> =
        base.into_iter().chain(inner.iter()).map(|p| fsx::sanitize(&p.to_string_lossy())).filter(|p| !p.is_empty()).collect();
    let album = parts.join("/");
    fsx::check_album_name(&album).is_ok().then_some(album)
}

/// Dimentica le cartelle che si chiamano come il telefono o la fotocamera che ha scattato le foto:
/// "POCO F2 Pro" dice da dove arrivano, non che cosa mostrano.
fn forget_devices(items: &mut [PlanItem]) {
    let mut cameras: HashMap<&str, (usize, usize)> = HashMap::new();
    for i in items.iter() {
        if let (Some(f), Some(c)) = (&i.folder, &i.meta.camera) {
            let n = cameras.entry(f).or_default();
            n.0 += usize::from(names::is_device(f, c));
            n.1 += 1;
        }
    }
    let devices: HashSet<String> =
        cameras.into_iter().filter(|(_, (same, all))| same * 2 >= *all).map(|(f, _)| f.to_string()).collect();
    for i in items.iter_mut() {
        i.folder.take_if(|f| devices.contains(f));
    }
}

/// Stessa immagine in un file diverso.
fn find_twins(lib: &Library, items: &mut [PlanItem], task: &Task) -> Result<()> {
    let (at, photos): (Vec<usize>, Vec<twins::Photo>) = items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.lib_id.is_none() && i.duplicate_of.is_none() && i.meta.kind == Kind::Photo && !i.meta.cloud_only)
        .map(|(k, i)| (k, twins::Photo { path: i.path.clone(), hash: i.hash.clone(), meta: i.meta.clone() }))
        .unzip();
    for (k, found) in at.into_iter().zip(twins::find(lib, &photos, task)?) {
        items[k].existing = found;
    }
    Ok(())
}

fn find_duplicates(lib: &Library, items: &mut [PlanItem], task: &Task) {
    let mut first: HashMap<&str, (PathBuf, String, Option<&FileRec>)> = HashMap::new();
    let files = lib.list(None);
    for f in files.iter().filter(|f| !f.hash.is_empty()) {
        first.entry(&f.hash).or_insert_with(|| (lib.abs(&f.rel), f.rel.clone(), Some(f)));
    }
    let hashes: Vec<String> = items.iter().map(|i| i.hash.clone()).collect();
    let mut suspects = vec![];
    for (i, item) in items.iter().enumerate() {
        if item.lib_id.is_some() || item.hash.is_empty() {
            continue;
        }
        match first.get(hashes[i].as_str()) {
            Some((p, label, rec)) => suspects.push((i, item.path.clone(), p.clone(), label.clone(), rec.cloned())),
            None => {
                first.insert(&hashes[i], (item.path.clone(), item.path.display().to_string(), None));
            }
        }
    }
    let (total, done) = (suspects.len() as u64, AtomicU64::new(0));
    // L'impronta veloce non basta per dire che due foto sono la stessa: si confronta tutto il contenuto.
    let confirmed: Vec<(usize, String, Option<FileRec>)> = suspects
        .into_par_iter()
        .filter(|_| !task.cancelled())
        .filter_map(|(i, a, b, label, rec)| {
            let same = matches!((fsx::full_hash(&a), fsx::full_hash(&b)), (Ok(x), Ok(y)) if x == y);
            task.progress("duplicates", done.fetch_add(1, Ordering::Relaxed) + 1, total);
            same.then_some((i, label, rec))
        })
        .collect();
    for (i, label, rec) in confirmed {
        items[i].duplicate_of = Some(label);
        items[i].existing = rec;
    }
}

struct Album<'a> {
    path: &'a str,
    title: String,
    times: Vec<i64>,
    gps: Option<(f64, f64)>,
}

struct Context<'a> {
    items: &'a [PlanItem],
    albums: Vec<Album<'a>>,
    /// Nomi esistenti in minuscolo, per non distinguere "camogli" da "Camogli".
    existing: HashMap<String, &'a str>,
    /// La libreria tiene gli album dentro una cartella per anno.
    by_year: bool,
}

struct Segment {
    items: Vec<usize>,
    from: i64,
    to: i64,
    gps: Option<(f64, f64)>,
    away: Option<bool>,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

fn center(points: impl Iterator<Item = (f64, f64)>) -> Option<(f64, f64)> {
    let (la, lo): (Vec<_>, Vec<_>) = points.unzip();
    Some((median(la)?, median(lo)?))
}

/// Casa è la zona (circa 20 km) con più giorni diversi di foto, se spicca abbastanza.
fn find_home<'a>(metas: impl Iterator<Item = &'a Meta>) -> Option<(f64, f64)> {
    type Cell = (HashSet<i64>, Vec<(f64, f64)>);
    let mut cells: HashMap<(i32, i32), Cell> = HashMap::new();
    let mut days = HashSet::new();
    for m in metas {
        if let (Some(g), Some(t)) = (m.gps(), m.trusted_time()) {
            let c = cells.entry(((g.0 / 0.2).floor() as i32, (g.1 / 0.2).floor() as i32)).or_default();
            c.0.insert(t.div_euclid(DAY));
            c.1.push(g);
            days.insert(t.div_euclid(DAY));
        }
    }
    let (_, (d, points)) = cells.into_iter().max_by_key(|(k, c)| (c.0.len(), *k))?;
    (d.len() >= 10 && d.len() * 4 >= days.len()).then(|| center(points.into_iter()))?
}

/// `keep`: le foto arrivate con una cartella restano nella disposizione che avevano.
fn group(items: &[PlanItem], library: &[FileRec], albums: &[String], keep: bool) -> Vec<Group> {
    // Le foto che si stanno riordinando non devono suggerire l'album da cui vengono.
    let moving: HashSet<i64> = items.iter().filter_map(|i| i.lib_id).collect();
    let mut by_album: BTreeMap<&str, Vec<&FileRec>> = BTreeMap::new();
    for f in library.iter().filter(|f| !f.album.is_empty() && !moving.contains(&f.id)) {
        by_album.entry(&f.album).or_default().push(f);
    }
    let is_year = |a: &str| {
        a.split_once('/').is_some_and(|(y, _)| y.len() == 4 && (y.starts_with("19") || y.starts_with("20")) && y.parse::<u32>().is_ok())
    };
    let with_photos: HashSet<&str> = library.iter().filter(|f| !f.album.is_empty()).map(|f| f.album.as_str()).collect();
    let ctx = Context {
        items,
        by_year: with_photos.len() >= 3
            && with_photos.iter().filter(|a| is_year(a)).count() * 2 >= with_photos.len(),
        albums: by_album
            .into_iter()
            // Un album con tutte le foto di un telefono ne ha di ogni giorno: non è l'evento di nessuna.
            .filter(|(path, files)| {
                let leaf = library::split_rel(path).1;
                let cameras = || files.iter().filter_map(|f| f.meta.camera.as_deref());
                let same = cameras().filter(|c| names::is_device(leaf, c)).count();
                same == 0 || same * 2 < cameras().count()
            })
            .map(|(path, files)| {
                let mut times: Vec<i64> = files.iter().filter_map(|f| f.meta.trusted_time()).collect();
                times.sort_unstable();
                Album {
                    path,
                    title: names::bare_title(library::split_rel(path).1),
                    times,
                    gps: center(files.iter().filter_map(|f| f.meta.gps())),
                }
            })
            .collect(),
        existing: albums.iter().map(|a| (a.to_lowercase(), a.as_str())).collect(),
    };

    let mut kept: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut folders: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let (mut shots, mut whatsapp, mut timed) = (vec![], vec![], vec![]);
    let mut months: BTreeMap<(i32, u32), Vec<usize>> = BTreeMap::new();
    let mut vague: BTreeMap<(i32, u32), Vec<usize>> = BTreeMap::new();
    let mut undated = vec![];
    for (i, it) in items.iter().enumerate() {
        if let Some(l) = it.layout.as_deref().filter(|_| keep) {
            kept.entry(l).or_default().push(i);
        } else if let Some(f) = it.folder.as_deref().filter(|_| it.lib_id.is_some()) {
            // Chi è già in un album con un nome proprio ci resta.
            folders.entry(f).or_default().push(i);
        } else if it.meta.origin == Origin::Screenshot {
            shots.push(i);
        } else if it.meta.origin == Origin::Whatsapp {
            whatsapp.push(i);
        } else if let Some(t) = it.meta.trusted_time() {
            timed.push((t, i));
        } else if let Some(t) = it.meta.taken {
            let (y, m, _) = ymd(t);
            vague.entry((y, m)).or_default().push(i);
        } else {
            undated.push(i);
        }
    }

    let mut groups: Vec<Group> = vec![];
    for (album, idx) in kept {
        groups.push(ctx.fixed(GroupKind::Folder, idx, album, None, "È la cartella da cui arrivano"));
    }
    for (name, idx) in folders {
        groups.push(ctx.folder_group(name, idx));
    }

    timed.sort_unstable();
    let home = find_home(items.iter().map(|i| &i.meta).chain(library.iter().map(|f| &f.meta)));
    let short_set = timed.first().zip(timed.last()).is_some_and(|(a, b)| b.0 - a.0 <= 21 * DAY);
    // Segmenti che finiscono nello stesso album esistente diventano un gruppo solo.
    let mut into_existing: BTreeMap<String, usize> = BTreeMap::new();
    for seg in merge_trips(segments(items, &timed, home), home.is_none() && short_set) {
        let candidates = ctx.existing_albums(&seg);
        let min = if seg.away == Some(true) { MIN_EVENT_AWAY } else { MIN_EVENT };
        if let Some(best) = candidates.first() {
            if let Some(&g) = into_existing.get(&best.album) {
                let g: &mut Group = &mut groups[g];
                g.items.extend(&seg.items);
                g.to = g.to.max(Some(seg.to));
                continue;
            }
            into_existing.insert(best.album.clone(), groups.len());
        } else if seg.items.len() < min {
            let (y, m, _) = ymd(seg.from);
            months.entry((y, m)).or_default().extend(&seg.items);
            continue;
        }
        groups.push(ctx.event_group(seg, candidates));
    }
    groups.sort_by_key(|g| g.from.unwrap_or(i64::MAX));

    for ((y, m), idx) in months {
        groups.push(ctx.fixed(GroupKind::Misc, idx, &format!("{y}-{m:02} {MISC}"), Some(y), "Poche foto sparse di questo mese"));
    }
    for ((y, m), idx) in vague {
        let mut g = ctx.fixed(
            GroupKind::Misc,
            idx,
            &format!("{y}-{m:02} {MISC}"),
            Some(y),
            "La data di scatto manca: questa è la data del file, che può essere sbagliata",
        );
        g.uncertain = true;
        g.candidates.push(ctx.candidate(UNDATED.into(), 0.2, vec!["Se la data del file non ti convince".into()]));
        groups.push(g);
    }
    if !whatsapp.is_empty() {
        groups.push(ctx.fixed(GroupKind::Whatsapp, whatsapp, WHATSAPP, None, "Foto e video ricevuti su WhatsApp"));
    }
    if !shots.is_empty() {
        groups.push(ctx.fixed(GroupKind::Screenshots, shots, SCREENSHOTS, None, "Catture dello schermo"));
    }
    if !undated.is_empty() {
        groups.push(ctx.fixed(GroupKind::Undated, undated, UNDATED, None, "Nessuna data nei metadati o nel nome"));
    }
    groups
}

fn segments(items: &[PlanItem], timed: &[(i64, usize)], home: Option<(f64, f64)>) -> Vec<Segment> {
    timed
        .chunk_by(|a, b| b.0 - a.0 <= EVENT_GAP)
        .map(|c| {
            let gps = center(c.iter().filter_map(|(_, i)| items[*i].meta.gps()));
            Segment {
                items: c.iter().map(|x| x.1).collect(),
                from: c[0].0,
                to: c[c.len() - 1].0,
                gps,
                away: home.zip(gps).map(|(h, g)| km(h, g) > AWAY_KM),
            }
        })
        .collect()
}

/// `assume_trip`: non si sa dove sia casa, ma le foto coprono pochi giorni in tutto.
fn merge_trips(segs: Vec<Segment>, assume_trip: bool) -> Vec<Segment> {
    let mut out: Vec<Segment> = vec![];
    for s in segs {
        if let Some(p) = out.last_mut() {
            let gap = s.from - p.to;
            let join = match (p.away, s.away) {
                (Some(true), Some(true)) => gap <= TRIP_GAP,
                // Senza posizione si unisce solo se la pausa è una notte lunga.
                (Some(true), None) => gap <= 18 * HOUR,
                (None, None) => assume_trip && gap <= TRIP_GAP,
                _ => false,
            };
            if join {
                p.items.extend(s.items);
                p.to = s.to;
                p.gps = p.gps.or(s.gps);
                continue;
            }
        }
        out.push(s);
    }
    out
}

/// Il testo che compare in almeno sei foto su dieci.
fn most_common<'a>(all: impl Iterator<Item = &'a String>, photos: usize) -> Option<&'a String> {
    let mut n: BTreeMap<&String, usize> = BTreeMap::new();
    all.for_each(|k| *n.entry(k).or_default() += 1);
    n.into_iter().max_by_key(|x| x.1).filter(|(_, c)| c * 10 >= photos * 6).map(|(k, _)| k)
}

impl Context<'_> {
    fn candidate(&self, album: String, score: f32, reasons: Vec<String>) -> Candidate {
        match self.existing.get(&album.to_lowercase()) {
            Some(real) => Candidate { album: real.to_string(), is_new: false, score, reasons },
            None => Candidate { album, is_new: true, score, reasons },
        }
    }

    fn in_year(&self, year: i32, name: String) -> String {
        if self.by_year { format!("{year}/{name}") } else { name }
    }

    fn span(&self, idx: &[usize]) -> (Option<i64>, Option<i64>) {
        let t = || idx.iter().filter_map(|i| self.items[*i].meta.taken);
        (t().min(), t().max())
    }

    fn place(&self, idx: &[usize]) -> Option<String> {
        let places: Vec<Place> =
            idx.iter().filter_map(|i| self.items[*i].meta.gps()).filter_map(geo::lookup).collect();
        geo::summarize(&places)
    }

    /// Album esistenti che sembrano parlare dello stesso evento.
    fn existing_albums(&self, seg: &Segment) -> Vec<Candidate> {
        let mut out: Vec<Candidate> = self
            .albums
            .iter()
            .filter(|a| {
                let leaf = library::split_rel(a.path).1;
                leaf != SCREENSHOTS && leaf != WHATSAPP && a.title != MISC.to_lowercase()
            })
            .filter_map(|a| {
                let (mut score, mut reasons) = (0.0f32, vec![]);
                let i = a.times.partition_point(|t| *t < seg.from);
                let after = a.times.get(i).map(|t| (t - seg.to).max(0));
                let before = i.checked_sub(1).map(|j| seg.from - a.times[j]);
                match [after, before].into_iter().flatten().min()? {
                    0 => {
                        score += 0.55;
                        reasons.push("Contiene già foto degli stessi giorni".into());
                    }
                    g if g <= EVENT_GAP => {
                        score += 0.5;
                        reasons.push("Contiene foto scattate poche ore prima o dopo".into());
                    }
                    g if g <= TRIP_GAP => {
                        score += 0.3;
                        reasons.push("Contiene foto del giorno prima o dopo".into());
                    }
                    _ => return None,
                }
                if let (Some(x), Some(y)) = (a.gps, seg.gps) {
                    let d = km(x, y);
                    if d < 15.0 {
                        score += 0.3;
                        reasons.push("Scattate nello stesso posto".into());
                    } else if d < 60.0 {
                        score += 0.2;
                        reasons.push(format!("Scattate a circa {d:.0} km di distanza"));
                    } else if d > 150.0 {
                        score -= 0.4;
                    }
                }
                (score >= 0.45).then(|| Candidate { album: a.path.into(), is_new: false, score, reasons })
            })
            .collect();
        out.sort_by(|a, b| b.score.total_cmp(&a.score));
        out.truncate(3);
        out
    }

    fn event_group(&self, seg: Segment, mut candidates: Vec<Candidate>) -> Group {
        let place = self.place(&seg.items);
        let (y, m, d) = ymd(seg.from);
        let mut fresh = vec![];
        match &place {
            Some(p) => {
                let p = fsx::sanitize(p);
                fresh.push((format!("{y}-{m:02} {p}"), format!("La maggior parte è stata scattata qui: {p}")));
                fresh.push((format!("{y}-{m:02}-{d:02} {p}"), "Con il giorno esatto".to_string()));
            }
            None => fresh.push((
                format!("{y}-{m:02}-{d:02}"),
                "Scattate a poca distanza di tempo, senza posizione: aggiungi un nome".to_string(),
            )),
        }
        if let Some(k) = self.common_keyword(&seg.items) {
            fresh.push((format!("{y}-{m:02} {}", fsx::sanitize(&k)), format!("Molte hanno la parola chiave «{k}»")));
        }
        if let Some(f) = self.common_folder(&seg.items) {
            let f = fsx::sanitize(f);
            let name = if names::has_leading_year(&f) { f.clone() } else { format!("{y}-{m:02} {f}") };
            fresh.push((name, format!("Molte vengono dalla cartella «{f}»")));
        }
        for (i, (name, why)) in fresh.into_iter().enumerate() {
            let c = self.candidate(self.in_year(y, name), 0.4 - i as f32 * 0.05, vec![why]);
            if !candidates.iter().any(|x| x.album == c.album) {
                candidates.push(c);
            }
        }
        let trip = seg.away == Some(true) && seg.to - seg.from > DAY;
        Group {
            kind: if trip { GroupKind::Trip } else { GroupKind::Event },
            items: seg.items,
            from: Some(seg.from),
            to: Some(seg.to),
            place,
            uncertain: false,
            candidates,
        }
    }

    fn common_keyword(&self, idx: &[usize]) -> Option<String> {
        most_common(idx.iter().flat_map(|i| &self.items[*i].meta.keywords), idx.len()).cloned()
    }

    fn common_folder(&self, idx: &[usize]) -> Option<&String> {
        most_common(idx.iter().filter_map(|i| self.items[*i].folder.as_ref()), idx.len())
    }

    /// Una cartella con un nome proprio è già un album: si tiene insieme così com'è.
    fn folder_group(&self, name: &str, idx: Vec<usize>) -> Group {
        let mut times: Vec<i64> = idx.iter().filter_map(|i| self.items[*i].meta.trusted_time()).collect();
        times.sort_unstable();
        let clean = fsx::sanitize(name);
        let title = names::bare_title(name);
        let mut candidates = vec![];
        // Il file è già nella libreria: la sua cartella attuale resta la prima scelta.
        let current: HashSet<_> = idx.iter().map(|i| &self.items[*i].album).collect();
        if let (1, Some(Some(a))) = (current.len(), current.iter().next()) {
            candidates.push(self.candidate(a.clone(), 1.0, vec!["Sono già in questo album".into()]));
        }
        for a in self.albums.iter().filter(|a| !title.is_empty() && a.title == title) {
            let near = times.first().zip(times.last()).is_none_or(|(f, l)| {
                a.times.is_empty() || a.times.iter().any(|t| (f - 60 * DAY..=l + 60 * DAY).contains(t))
            });
            if near && !candidates.iter().any(|c: &Candidate| c.album == a.path) {
                candidates.push(self.candidate(a.path.into(), 0.8, vec![format!("Si chiama come la cartella di origine, «{name}»")]));
            }
        }
        let compact = times.first().zip(times.last()).filter(|(a, b)| *b - *a <= 45 * DAY);
        let proposed = match compact {
            Some((f, _)) => {
                let (y, m, _) = ymd(*f);
                self.in_year(y, if names::has_leading_year(name) { clean.clone() } else { format!("{y}-{m:02} {clean}") })
            }
            None => clean.clone(),
        };
        for n in [proposed, clean] {
            if !candidates.iter().any(|c| c.album.eq_ignore_ascii_case(&n)) {
                candidates.push(self.candidate(n, 0.6, vec![format!("Vengono dalla cartella «{name}»")]));
            }
        }
        let (from, to) = self.span(&idx);
        Group { kind: GroupKind::Folder, place: self.place(&idx), items: idx, from, to, uncertain: false, candidates }
    }

    fn fixed(&self, kind: GroupKind, idx: Vec<usize>, album: &str, year: Option<i32>, why: &str) -> Group {
        let (from, to) = self.span(&idx);
        let album = year.map_or(album.to_string(), |y| self.in_year(y, album.into()));
        let candidates = vec![self.candidate(album, 0.3, vec![why.into()])];
        Group { kind, place: self.place(&idx), items: idx, from, to, uncertain: false, candidates }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::DateSource;

    const CAMOGLI: (f64, f64) = (44.3495, 9.1549);
    const MILANO: (f64, f64) = (45.464, 9.190);

    fn t(m: u32, d: u32, h: u32) -> i64 {
        names::naive_ts(chrono::NaiveDate::from_ymd_opt(2023, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap())
    }
    fn meta(at: Option<i64>, gps: Option<(f64, f64)>) -> Meta {
        Meta {
            taken: at,
            date_source: at.map(|_| DateSource::Exif),
            exact_time: true,
            lat: gps.map(|g| g.0),
            lon: gps.map(|g| g.1),
            ..Default::default()
        }
    }
    fn item(m: Meta) -> PlanItem {
        PlanItem { path: "x".into(), name: "x".into(), lib_id: None, album: None, size: 0, hash: String::new(), meta: m, duplicate_of: None,
        existing: None, folder: None, layout: None }
    }
    fn many(n: i64, start: i64, gps: Option<(f64, f64)>) -> Vec<PlanItem> {
        (0..n).map(|i| item(meta(Some(start + i * 60), gps))).collect()
    }
    fn rec(id: i64, album: &str, m: Meta) -> FileRec {
        FileRec { id, rel: format!("{album}/{id}.jpg"), album: album.into(), name: format!("{id}.jpg"), size: 0, mtime: 0, hash: String::new(), meta: m }
    }
    fn run(items: &[PlanItem], lib: &[FileRec]) -> Vec<Group> {
        let albums: Vec<String> = lib.iter().map(|f| f.album.clone()).collect::<HashSet<_>>().into_iter().collect();
        let g = group(items, lib, &albums, false);
        let mut all: Vec<usize> = g.iter().flat_map(|g| g.items.clone()).collect();
        all.sort_unstable();
        assert_eq!(all, (0..items.len()).collect::<Vec<_>>(), "ogni foto sta in un solo gruppo");
        assert!(g.iter().all(|g| !g.candidates.is_empty()));
        assert!(g.iter().flat_map(|g| &g.candidates).all(|c| fsx::check_album_name(&c.album).is_ok()));
        g
    }
    /// Dodici giorni diversi a Milano: basta per capire che casa è lì.
    fn at_home() -> Vec<FileRec> {
        (1..=12).map(|d| rec(d as i64, "Casa", meta(Some(t(1, d * 2, 10)), Some(MILANO)))).collect()
    }

    #[test]
    fn event_is_named_after_month_and_place() {
        let g = run(&many(20, t(5, 14, 10), Some(CAMOGLI)), &[]);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].candidates[0].album, "2023-05 Camogli");
        assert!(g[0].candidates[0].is_new);
    }

    #[test]
    fn nights_separate_events_at_home_but_not_on_a_trip() {
        let mut home = many(20, t(5, 10, 10), Some(MILANO));
        home.extend(many(20, t(5, 11, 10), Some(MILANO)));
        assert_eq!(run(&home, &at_home()).len(), 2);
        let mut trip = many(20, t(5, 10, 10), Some(CAMOGLI));
        trip.extend(many(20, t(5, 11, 10), Some((44.30, 9.21))));
        let g = run(&trip, &at_home());
        assert_eq!((g.len(), g[0].kind), (1, GroupKind::Trip));
    }

    #[test]
    fn scattered_photos_share_a_monthly_album() {
        let items: Vec<_> = (1..=9).flat_map(|d| many(2, t(5, d * 3, 10), Some(MILANO))).collect();
        let g = run(&items, &at_home());
        assert_eq!((g.len(), g[0].candidates[0].album.as_str()), (1, "2023-05 Varie"));
    }

    #[test]
    fn existing_album_of_the_same_days_wins_even_for_few_photos() {
        let lib: Vec<_> = (0..5).map(|i| rec(i, "Weekend al mare", meta(Some(t(5, 14, 9 + i as u32)), Some(CAMOGLI)))).collect();
        let g = run(&many(3, t(5, 14, 11), Some(CAMOGLI)), &lib);
        let c = &g[0].candidates[0];
        assert_eq!((c.album.as_str(), c.is_new, c.reasons.len()), ("Weekend al mare", false, 2));
        // Stessi giorni ma a 100 km e più: non è lo stesso evento.
        let g = run(&many(20, t(5, 14, 11), Some((41.89, 12.48))), &lib);
        assert_eq!(g[0].candidates[0].album, "2023-05 Roma");
    }

    #[test]
    fn library_albums_with_a_name_stay_together() {
        let mut items = many(3, t(6, 3, 10), None);
        items.extend(many(3, t(6, 20, 10), None));
        for (k, i) in items.iter_mut().enumerate() {
            i.folder = Some("Matrimonio Anna".into());
            i.lib_id = Some(k as i64);
            i.album = Some("Matrimonio Anna".into());
        }
        let g = run(&items, &[]);
        assert_eq!((g.len(), g[0].candidates[0].album.as_str()), (1, "Matrimonio Anna"));
        assert_eq!(g[0].candidates[1].album, "2023-06 Matrimonio Anna");
    }

    #[test]
    fn added_folders_are_divided_and_their_name_is_an_alternative() {
        let mut items = many(20, t(6, 3, 10), None);
        items.extend(many(20, t(8, 20, 10), Some(CAMOGLI)));
        items.iter_mut().for_each(|i| i.folder = Some("Matrimonio Anna".into()));
        let g = run(&items, &[]);
        let names: Vec<Vec<_>> = g.iter().map(|g| g.candidates.iter().map(|c| c.album.as_str()).collect()).collect();
        assert_eq!(names[0], ["2023-06-03", "2023-06 Matrimonio Anna"]);
        assert_eq!(names[1], ["2023-08 Camogli", "2023-08-20 Camogli", "2023-08 Matrimonio Anna"]);
    }

    #[test]
    fn phone_folders_are_forgotten() {
        let mut items = many(20, t(6, 3, 10), None);
        for (k, i) in items.iter_mut().enumerate() {
            i.folder = Some(if k < 10 { "Lenovo P2a42" } else { "Matrimonio Anna" }.into());
            i.meta.camera = Some("LENOVO Lenovo P2a42".into());
        }
        // Un video dello stesso telefono, senza il nome del modello.
        items[0].meta.camera = None;
        forget_devices(&mut items);
        assert!(items[..10].iter().all(|i| i.folder.is_none()));
        assert!(items[10..].iter().all(|i| i.folder.is_some()));
    }

    #[test]
    fn an_album_named_after_a_phone_does_not_attract_photos() {
        let camera = |m| Meta { camera: Some("Xiaomi POCO F2 Pro".into()), ..m };
        let lib: Vec<_> = (0..5).map(|i| rec(i, "POCO F2 Pro", camera(meta(Some(t(5, 14, 9 + i as u32)), Some(CAMOGLI))))).collect();
        let g = run(&many(20, t(5, 14, 11), Some(CAMOGLI)), &lib);
        assert_eq!(g[0].candidates[0].album, "2023-05 Camogli");
    }

    #[test]
    fn layout_follows_the_added_folder() {
        let l = |f: &str, single| layout(Path::new(f), Path::new("/x/Telefoni"), single);
        assert_eq!(l("/x/Telefoni/a.jpg", true).as_deref(), Some("Telefoni"));
        assert_eq!(l("/x/Telefoni/POCO F2 Pro/Mare/a.jpg", true).as_deref(), Some("POCO F2 Pro/Mare"));
        assert_eq!(l("/x/Telefoni/Web/a.jpg", false).as_deref(), Some("Telefoni/Web"));
        assert_eq!(layout(Path::new("/a.jpg"), Path::new("/"), true), None);
    }

    #[test]
    fn kept_folders_are_not_divided_or_renamed() {
        let mut items = many(3, t(5, 3, 10), Some(MILANO));
        items.extend(many(3, t(9, 20, 10), Some(CAMOGLI)));
        items.iter_mut().for_each(|i| i.layout = Some("Telefoni/Web".into()));
        items.push(item(meta(None, None)));
        let g = group(&items, &[], &["telefoni/web".into()], true);
        let got: Vec<_> = g.iter().map(|g| (g.kind, g.items.len(), g.candidates[0].album.as_str(), g.candidates[0].is_new)).collect();
        assert_eq!(got, [(GroupKind::Folder, 6, "telefoni/web", false), (GroupKind::Undated, 1, "Senza data", true)]);
    }

    #[test]
    fn year_folders_are_respected() {
        let lib: Vec<_> = (1..=4).map(|i| rec(i, &format!("202{i}/Album {i}"), meta(None, None))).collect();
        let g = run(&many(20, t(5, 14, 10), Some(CAMOGLI)), &lib);
        assert_eq!(g[0].candidates[0].album, "2023/2023-05 Camogli");
    }

    #[test]
    fn whatsapp_screenshots_vague_and_undated_are_kept_apart() {
        let mut items = many(1, t(5, 1, 1), None);
        items[0].meta.origin = Origin::Whatsapp;
        items.push(item(Meta { origin: Origin::Screenshot, ..meta(Some(t(5, 1, 1)), None) }));
        items.push(item(Meta { date_source: Some(DateSource::FileTime), ..meta(Some(t(5, 1, 1)), None) }));
        items.push(item(meta(None, None)));
        let g = run(&items, &[]);
        let names: Vec<_> = g.iter().map(|g| (g.candidates[0].album.as_str(), g.uncertain)).collect();
        assert_eq!(names, [("2023-05 Varie", true), ("WhatsApp", false), ("Screenshot", false), ("Senza data", false)]);
    }
}
