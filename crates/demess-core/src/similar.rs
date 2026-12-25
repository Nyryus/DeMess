//! Unmess: trova le foto quasi uguali e suggerisce quale tenere.

use crate::choices::{self, Memory, Prior};
use crate::features::{self, Features};
use crate::images;
use crate::library::{FileRec, Library};
use crate::meta::{is_raw, Kind};
use crate::retouch::{self, Proposal};
use crate::{fsx, Task};
use anyhow::Result;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Quanto devono assomigliarsi due foto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Solo scatti quasi identici.
    Strict,
    /// La stessa inquadratura, anche se qualcuno si è mosso.
    Normal,
    /// Anche la stessa scena da un'altra angolazione.
    Wide,
}

impl Level {
    /// Punti in comune richiesti. Tra scatti a pochi secondi ne bastano meno: è quasi certo
    /// che il soggetto sia lo stesso.
    fn needed(self, seconds: i64) -> u32 {
        let n = match self {
            Level::Strict => 40,
            Level::Normal => 16,
            Level::Wide => 8,
        };
        if seconds <= 10 { (n * 6 / 10).max(8) } else { n }
    }

    fn alike(self, a: &Features, b: &Features, needed: u32) -> bool {
        let l = features::compare(a, b);
        l.points >= needed
            && match self {
                // Lo stesso sfondo con le persone messe in un altro modo ha molti punti in comune, ma si
                // sovrappone per il 60% o meno; gli scatti di una raffica per più del 90%.
                Level::Strict => l.overlap(a, b) >= 0.85,
                // Girandosi di mezza inquadratura si fotografa un'altra cosa, anche se un edificio resta.
                Level::Normal => l.framing(a, b) >= 0.7,
                Level::Wide => true,
            }
    }

    /// Con quante foto del gruppo, su dieci, bisogna andare d'accordo per entrarci.
    fn quorum(self) -> usize {
        if self == Level::Strict { 8 } else { 5 }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Options {
    /// Distanza massima tra due scatti da confrontare.
    pub minutes: u32,
    pub level: Level,
    /// Confronta anche le foto senza data affidabile, con le altre dello stesso album.
    #[serde(default)]
    pub undated: bool,
    /// Tiene conto delle scelte già fatte. Se no, dimentica quelle sulle foto in cui si cerca.
    pub remember: bool,
    /// Per ogni gruppo prova a proporre anche una versione ritoccata della foto consigliata.
    #[serde(default)]
    pub retouch: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SetKind {
    /// Lo stesso file più volte.
    Copies,
    Similar,
}

#[derive(Debug, Clone, Serialize)]
pub struct Shot {
    pub file: FileRec,
    /// File dello stesso scatto (RAW, video di una Live Photo): seguono la stessa scelta.
    pub others: Vec<FileRec>,
    /// Perché è una buona scelta, o cosa la penalizza.
    pub notes: Vec<String>,
    /// Proposta di partenza: scartarla.
    pub drop: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Set {
    pub kind: SetKind,
    pub shots: Vec<Shot>,
    /// Posizione in `shots` della foto consigliata.
    pub best: usize,
    /// Una versione ritoccata, che esiste solo se la si salva.
    pub proposal: Option<Proposal>,
}

#[derive(Debug, Default, Serialize)]
pub struct Unmess {
    pub sets: Vec<Set>,
    /// Foto confrontate.
    pub compared: usize,
    /// Foto senza una data di scatto affidabile: se non richiesto, solo le loro copie esatte.
    pub undated: usize,
    pub unreadable: usize,
    /// Gruppi non mostrati perché si era già scelto di tenere tutte le loro foto.
    pub settled: usize,
    pub cancelled: bool,
}

struct Unit {
    main: FileRec,
    others: Vec<FileRec>,
}

/// Raccoglie gli scatti da confrontare. A una foto si uniscono il suo RAW e il video della
/// Live Photo, presi dalla libreria anche se non erano selezionati: vivono o muoiono insieme.
/// Se non è chiaro a quale foto appartengano, restano fuori e nessuno li tocca.
fn units(lib: &Library, ids: &[i64]) -> Vec<Unit> {
    let key = |f: &FileRec| (f.album.clone(), Path::new(&f.name).file_stem().unwrap_or_default().to_string_lossy().to_lowercase());
    let wanted: HashSet<i64> = ids.iter().copied().collect();
    let mut by_stem: BTreeMap<(String, String), Vec<FileRec>> = BTreeMap::new();
    for f in lib.list(None) {
        by_stem.entry(key(&f)).or_default().push(f);
    }
    let mut out = vec![];
    for files in by_stem.into_values() {
        if !files.iter().any(|f| wanted.contains(&f.id)) {
            continue;
        }
        let (videos, photos): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| f.meta.kind == Kind::Video);
        let (raws, plain): (Vec<_>, Vec<_>) = photos.into_iter().partition(|f| is_raw(Path::new(&f.name)));
        let (mut mains, extra) = if plain.is_empty() { (raws, vec![]) } else { (plain, raws) };
        if let [only] = &mut mains[..] {
            let others = extra.into_iter().chain(videos.into_iter().filter(|v| live(only, v))).collect();
            out.push(Unit { main: only.clone(), others });
        } else {
            out.extend(mains.into_iter().map(|main| Unit { main, others: vec![] }));
        }
    }
    out.retain(|u| wanted.contains(&u.main.id) && !u.main.meta.cloud_only);
    out
}

/// Il video è stato girato insieme alla foto? Alcuni telefoni ne scrivono l'ora in UTC,
/// quindi una differenza di ore intere non conta.
fn live(photo: &FileRec, video: &FileRec) -> bool {
    match (photo.meta.trusted_time(), video.meta.trusted_time()) {
        (Some(a), Some(b)) => {
            let gap = (a - b).abs();
            gap <= 14 * 3600 + 60 && (gap % 3600).min(3600 - gap % 3600) <= 60
        }
        _ => false,
    }
}

/// Cerca copie e foto simili. Sul disco non cambia nulla.
pub fn find(lib: &Library, ids: &[i64], options: Options, task: &Task) -> Result<Unmess> {
    let memory = if options.remember { Memory::load(lib)? } else { Memory::default() };
    let units = units(lib, ids);
    let mut out = Unmess { compared: units.len(), ..Default::default() };

    let copies = copies(lib, &units, task);
    // Tra le copie si consiglia quella con più file al seguito, poi quella già in un album,
    // poi quella senza segni di duplicazione nel nome. Solo lei partecipa al confronto visivo.
    let bests: Vec<usize> = copies
        .iter()
        .map(|c| {
            let badness = |k: &usize| {
                let u = &units[c[*k]];
                (usize::MAX - u.others.len(), u.main.album.is_empty(), looks_copied(&u.main.name), u.main.id)
            };
            (0..c.len()).min_by_key(badness).unwrap_or(0)
        })
        .collect();
    let repeated: HashSet<usize> =
        copies.iter().zip(&bests).flat_map(|(c, b)| c.iter().copied().filter(|i| *i != c[*b])).collect();
    let (mut timed, mut undated) = (vec![], vec![]);
    for (i, u) in units.iter().enumerate().filter(|(i, _)| !repeated.contains(i)) {
        match u.main.meta.trusted_time() {
            Some(t) => timed.push((t, i)),
            None => undated.push(i),
        }
    }
    out.undated = undated.len();
    let mut chains = chains(&units, timed, options.minutes as i64 * 60);
    if options.undated {
        let mut by_album: BTreeMap<&str, Vec<(Option<i64>, usize)>> = BTreeMap::new();
        for i in undated {
            by_album.entry(&units[i].main.album).or_default().push((None, i));
        }
        chains.extend(by_album.into_values());
    }
    let mut similar = similar(lib, &units, chains, options, &mut out.unreadable, task);
    let found = copies.len() + similar.len();
    similar.retain(|s| !memory.settled(&s.iter().map(|i| units[*i].main.hash.as_str()).collect::<Vec<_>>()));

    let total: u64 = similar.iter().map(|s| s.len() as u64).sum();
    let done = AtomicU64::new(0);
    let shot = |i: usize| Shot { file: units[i].main.clone(), others: units[i].others.clone(), notes: vec![], drop: false };
    out.sets = copies
        .iter()
        .zip(&bests)
        .filter(|(c, _)| !memory.settled_copies(&units[c[0]].main.hash, c.len()))
        .map(|(c, best)| {
            let shots = c.iter().enumerate().map(|(k, i)| Shot { drop: k != *best, ..shot(*i) }).collect();
            Set { kind: SetKind::Copies, shots, best: *best, proposal: None }
        })
        .collect();
    out.sets.sort_by(|a, b| a.shots[0].file.rel.cmp(&b.shots[0].file.rel));
    let mut ranked: Vec<Set> = similar
        .into_par_iter()
        .filter(|_| !task.cancelled())
        .map(|s| {
            let quality: Vec<Option<Quality>> = s
                .iter()
                .map(|i| {
                    let f = &units[*i].main;
                    let q = Quality::measure(&lib.abs(&f.rel), f).ok();
                    task.progress("quality", done.fetch_add(1, Ordering::Relaxed) + 1, total);
                    q
                })
                .collect();
            let mut shots: Vec<Shot> = s.iter().map(|i| shot(*i)).collect();
            let prior: Vec<_> = s.iter().map(|i| memory.prior(&units[*i].main.hash)).collect();
            let best = rank(&mut shots, &quality, &prior);
            let proposal = (options.retouch && !task.cancelled())
                .then(|| retouch::propose(lib, &shots[best].file))
                .flatten()
                .map(|(edit, notes)| Proposal { shot: best, edit, notes });
            Set { kind: SetKind::Similar, shots, best, proposal }
        })
        .collect();
    ranked.sort_by_key(|s| s.shots[0].file.meta.taken);
    out.sets.extend(ranked);
    if task.cancelled() {
        return Ok(Unmess { cancelled: true, ..Default::default() });
    }
    out.settled = found - out.sets.len();
    // Solo a ricerca finita: chi la interrompe non perde nulla.
    if !options.remember {
        choices::forget(lib, ids)?;
    }
    Ok(out)
}

/// "IMG_1 (2).jpg", "IMG_1 - Copia.jpg", "Copy of IMG_1.jpg".
fn looks_copied(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("copia") || n.contains("copy") || (n.contains(" (") && n.contains(")."))
}

/// Gruppi di file con lo stesso identico contenuto.
fn copies(lib: &Library, units: &[Unit], task: &Task) -> Vec<Vec<usize>> {
    let mut by_hash: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, u) in units.iter().enumerate().filter(|(_, u)| !u.main.hash.is_empty()) {
        by_hash.entry(&u.main.hash).or_default().push(i);
    }
    let suspects: Vec<Vec<usize>> = by_hash.into_values().filter(|v| v.len() > 1).collect();
    let (total, done) = (suspects.len() as u64, AtomicU64::new(0));
    suspects
        .into_par_iter()
        .filter(|_| !task.cancelled())
        .flat_map_iter(|v| {
            // L'impronta veloce indica i sospetti, il contenuto completo decide.
            let mut same: HashMap<[u8; 32], Vec<usize>> = HashMap::new();
            for i in v {
                if let Ok(h) = fsx::full_hash(&lib.abs(&units[i].main.rel)) {
                    same.entry(*h.as_bytes()).or_default().push(i);
                }
            }
            task.progress("duplicates", done.fetch_add(1, Ordering::Relaxed) + 1, total);
            same.into_values().filter(|v| v.len() > 1).collect::<Vec<_>>()
        })
        .collect()
}

/// Una foto con la sua ora di scatto, se affidabile.
type Timed = (Option<i64>, usize);

/// Due foto vanno confrontate? Chi ha solo il giorno (le foto di WhatsApp) si confronta con
/// tutta la giornata, chi non ha data con tutto il suo gruppo.
fn reach(units: &[Unit], a: &Timed, b: &Timed, window: i64) -> bool {
    let (Some(ta), Some(tb)) = (a.0, b.0) else { return true };
    if units[a.1].main.meta.exact_time && units[b.1].main.meta.exact_time {
        (tb - ta).abs() <= window
    } else {
        ta.div_euclid(86_400) == tb.div_euclid(86_400)
    }
}

/// Una pausa più lunga della finestra spezza la sequenza: i pezzi si elaborano da soli,
/// così in memoria restano solo le foto che servono.
fn chains(units: &[Unit], mut timed: Vec<(i64, usize)>, window: i64) -> Vec<Vec<Timed>> {
    timed.sort_unstable();
    let mut out: Vec<Vec<Timed>> = vec![];
    for (t, i) in timed {
        let t = (Some(t), i);
        match out.last_mut() {
            Some(c) if c.iter().rev().any(|p| reach(units, p, &t, window)) => c.push(t),
            _ => out.push(vec![t]),
        }
    }
    out
}

fn similar(
    lib: &Library,
    units: &[Unit],
    mut chains: Vec<Vec<Timed>>,
    options: Options,
    unreadable: &mut usize,
    task: &Task,
) -> Vec<Vec<usize>> {
    let window = options.minutes as i64 * 60;
    let exact = |t: &Timed| t.0.filter(|_| units[t.1].main.meta.exact_time);
    chains.retain(|c| c.len() > 1);
    let total: u64 = chains.iter().map(|c| c.len() as u64).sum();
    let (done, bad) = (AtomicU64::new(0), AtomicU64::new(0));
    let groups = chains
        .into_par_iter()
        .filter(|_| !task.cancelled())
        .flat_map_iter(|chain| {
            let feats: Vec<Option<Features>> = chain
                .par_iter()
                .map(|(_, i)| {
                    let f = &units[*i].main;
                    let r = (!task.cancelled())
                        .then(|| lib.thumbnail(&lib.abs(&f.rel), &f.hash, &f.meta).ok())
                        .flatten()
                        .and_then(|jpeg| image::load_from_memory(&jpeg).ok())
                        .map(|img| features::extract(&img.to_luma8(), &img.to_rgb8()));
                    if r.is_none() {
                        bad.fetch_add(1, Ordering::Relaxed);
                    }
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if n.is_multiple_of(10) || n == total {
                        task.progress("compare", n, total);
                    }
                    r
                })
                .collect();
            let links: Vec<Vec<(usize, bool)>> = (0..chain.len())
                .into_par_iter()
                .map(|j| {
                    (0..j)
                        .filter(|i| reach(units, &chain[*i], &chain[j], window))
                        .filter_map(|i| {
                            let (a, b) = (feats[i].as_ref()?, feats[j].as_ref()?);
                            // Senza l'ora la vicinanza non è un indizio: serve una somiglianza forte.
                            let needed = match (exact(&chain[i]), exact(&chain[j])) {
                                (Some(x), Some(y)) => options.level.needed(y - x),
                                _ => 40,
                            };
                            Some((i, !task.cancelled() && options.level.alike(a, b, needed)))
                        })
                        .collect()
                })
                .collect();
            cluster(&links, options.level.quorum()).into_iter().map(|g| g.into_iter().map(|k| chain[k].1).collect::<Vec<_>>()).collect::<Vec<_>>()
        })
        .collect();
    *unreadable = bad.into_inner() as usize;
    groups
}

/// `links[j]` dice, per ogni foto precedente confrontata con `j`, se si somigliano.
/// Una foto entra in un gruppo se somiglia ad almeno `quorum` su dieci di quelle con cui è stata confrontata:
/// altrimenti una panoramica fatta girando su sé stessi diventerebbe un gruppo unico.
fn cluster(links: &[Vec<(usize, bool)>], quorum: usize) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = vec![];
    let mut of: Vec<usize> = vec![];
    for (j, l) in links.iter().enumerate() {
        let mut votes: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        for (i, yes) in l {
            let v = votes.entry(of[*i]).or_default();
            v.0 += *yes as usize;
            v.1 += 1;
        }
        let best = votes
            .into_iter()
            .filter(|(_, (y, n))| *y > 0 && y * 10 >= *n * quorum)
            .max_by(|(ga, (ya, na)), (gb, (yb, nb))| (ya * nb).cmp(&(yb * na)).then(ya.cmp(yb)).then(ga.cmp(gb)));
        let g = best.map_or(groups.len(), |b| b.0);
        if g == groups.len() {
            groups.push(vec![]);
        }
        groups[g].push(j);
        of.push(g);
    }
    groups.retain(|g| g.len() > 1);
    groups
}

struct Quality {
    sharpness: f64,
    /// Parte dell'immagine bruciata o completamente nera.
    clipped: f64,
    pixels: f64,
    rating: Option<u8>,
}

impl Quality {
    fn measure(path: &Path, f: &FileRec) -> Result<Quality> {
        // A 1600 pixel il mosso si vede ancora e la decodifica resta veloce.
        let img = image::load_from_memory(&images::render(path, f.meta.kind, f.meta.orientation, 1600, 95)?)?.into_luma8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        let px = img.as_raw();
        let tile = (w.max(h) / 16).max(16);
        let mut tiles = vec![];
        for ty in (1..h.saturating_sub(tile)).step_by(tile) {
            for tx in (1..w.saturating_sub(tile)).step_by(tile) {
                let (mut sum, mut sq) = (0f64, 0f64);
                for y in ty..ty + tile {
                    for x in tx..tx + tile {
                        let i = y * w + x;
                        let l = 4 * px[i] as i32 - px[i - 1] as i32 - px[i + 1] as i32 - px[i - w] as i32 - px[i + w] as i32;
                        sum += l as f64;
                        sq += (l * l) as f64;
                    }
                }
                let n = (tile * tile) as f64;
                tiles.push(sq / n - (sum / n).powi(2));
            }
        }
        // Le zone più nitide: lo sfondo sfocato di un ritratto non deve penalizzarlo.
        tiles.sort_by(|a, b| b.total_cmp(a));
        let top = &tiles[..tiles.len().div_ceil(8)];
        let clipped = px.iter().filter(|v| **v < 4 || **v > 251).count() as f64 / px.len().max(1) as f64;
        Ok(Quality {
            sharpness: (top.iter().sum::<f64>() / top.len().max(1) as f64).sqrt(),
            clipped,
            pixels: f.meta.width as f64 * f.meta.height as f64,
            rating: f.meta.rating,
        })
    }
}

/// Sceglie la migliore, annota le differenze che si notano davvero e propone cosa scartare.
/// Le scelte già fatte valgono più della qualità.
fn rank(shots: &mut [Shot], quality: &[Option<Quality>], prior: &[Option<Prior>]) -> usize {
    let known = || quality.iter().flatten();
    let max = |f: fn(&Quality) -> f64| known().map(f).fold(0.0, f64::max);
    let min = |f: fn(&Quality) -> f64| known().map(f).fold(f64::MAX, f64::min);
    let (sharp, dull) = (max(|q| q.sharpness), min(|q| q.sharpness));
    let (large, small) = (max(|q| q.pixels), min(|q| q.pixels));
    let (burnt, clean) = (max(|q| q.clipped), min(|q| q.clipped));
    let rated = known().filter_map(|q| q.rating).max().filter(|r| *r > 0);
    let score = |q: &Quality| {
        let part = |v: f64, m: f64| if m > 0.0 { v / m } else { 1.0 };
        part(q.sharpness, sharp) + 0.5 * part(q.pixels, large).sqrt() - 2.0 * (q.clipped - clean)
            + if rated.is_some() && q.rating == rated { 1.0 } else { 0.0 }
    };
    // Se erano state scartate tutte e sono ancora qui, sono tornate dal Cestino: si ricomincia.
    let restored = prior.iter().all(|p| *p == Some(Prior::Dropped));
    let refused = |i: usize| !restored && prior[i] == Some(Prior::Dropped);
    for ((s, q), p) in shots.iter_mut().zip(quality).zip(prior) {
        match p {
            Some(Prior::Kept) => s.notes.push("Già tenuta".into()),
            Some(Prior::Dropped) if !restored => s.notes.push("Già scartata".into()),
            _ => {}
        }
        let Some(q) = q else {
            s.notes.push("Qualità non misurabile".into());
            continue;
        };
        if rated.is_some() && q.rating == rated {
            s.notes.push(format!("Voto {} su 5", q.rating.unwrap_or(0)));
        }
        if sharp > dull * 1.15 {
            if q.sharpness == sharp {
                s.notes.push("La più nitida".into());
            } else if q.sharpness < sharp * 0.6 {
                s.notes.push("Meno nitida".into());
            }
        }
        if large > small * 1.2 {
            if q.pixels == large {
                s.notes.push("Risoluzione più alta".into());
            } else if q.pixels < large * 0.6 {
                s.notes.push("Risoluzione più bassa".into());
            }
        }
        if burnt - clean > 0.03 && q.clipped - clean > 0.03 {
            s.notes.push("Zone bruciate o troppo scure".into());
        }
    }
    let scores = quality.iter().map(|q| q.as_ref().map_or(f64::MIN, score));
    // A parità vince la prima scattata.
    let open = scores.enumerate().filter(|(i, _)| !refused(*i));
    let best = open.fold(None, |b: Option<(usize, f64)>, x| if b.is_none_or(|b| x.1 > b.1) { Some(x) } else { b }).map_or(0, |b| b.0);
    for (i, s) in shots.iter_mut().enumerate() {
        s.drop = i != best && prior[i] != Some(Prior::Kept);
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_pan_is_not_one_group() {
        // Ogni foto somiglia solo alla precedente.
        let links: Vec<Vec<(usize, bool)>> = (0..6).map(|j| (0..j).map(|i| (i, j - i == 1)).collect()).collect();
        assert_eq!(cluster(&links, 5).iter().map(Vec::len).max(), Some(3));
    }

    #[test]
    fn alternating_subjects_are_separated() {
        let links: Vec<Vec<(usize, bool)>> = (0..6).map(|j| (0..j).map(|i| (i, (j - i) % 2 == 0)).collect()).collect();
        assert_eq!(cluster(&links, 5), [vec![0, 2, 4], vec![1, 3, 5]]);
    }
}
