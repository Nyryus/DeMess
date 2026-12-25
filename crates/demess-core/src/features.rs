//! Riconosce la stessa scena in due foto, anche se inquadrata un po' diversa.
//!
//! Il metodo è quello di ORB: angoli FAST su più scale, descrittori binari orientati, e infine
//! la ricerca di uno spostamento con rotazione e zoom che metta d'accordo molte coppie di punti.
//! A differenza di un'impronta globale non confonde due paesaggi diversi con lo stesso orizzonte.

use image::GrayImage;
use std::sync::LazyLock;

const MAX_POINTS: usize = 500;
const LEVELS: usize = 7;
const SCALE: f32 = 1.2;
/// Raggio attorno a ogni punto usato dal descrittore.
const PATCH: i32 = 15;
const BORDER: i32 = PATCH + 4;
const ROTATIONS: usize = 32;
/// Errore ammesso tra punti corrispondenti, in pixel della miniatura.
const TOLERANCE: f32 = 5.0;
const SHRINK: u32 = 4;
/// Lato delle zone confrontate una per una, nell'immagine ridotta.
const ZONE: i32 = 9;
/// Quanto si cerca attorno alla posizione attesa: una mano che si muove appena non conta.
const SEARCH: i32 = 2;

struct Point {
    x: f32,
    y: f32,
    desc: [u64; 4],
}

pub struct Features {
    points: Vec<Point>,
    /// Luminosità su una griglia 32×32, per le foto con pochi dettagli.
    luma: Vec<f32>,
    /// Colore medio su una griglia 4×4.
    chroma: Vec<f32>,
    /// La miniatura ridotta di [`SHRINK`] volte, per confrontare le foto zona per zona.
    small: GrayImage,
}

/// Generatore pseudocasuale fisso: gli stessi dati danno sempre lo stesso risultato.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 33) as usize % n
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

type Pair = [(i32, i32); 2];

/// Le 256 coppie di pixel da confrontare, già ruotate per ogni orientamento.
static PATTERN: LazyLock<Vec<Vec<Pair>>> = LazyLock::new(|| {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut gauss = || {
        let s: f32 = (0..6).map(|_| rng.unit()).sum::<f32>() / 6.0 - 0.5;
        s * 2.0 * 2.45 * 6.5
    };
    let mut spot = || loop {
        let p = (gauss(), gauss());
        if p.0.hypot(p.1) <= PATCH as f32 - 1.0 {
            return p;
        }
    };
    let base: Vec<[(f32, f32); 2]> = (0..256).map(|_| [spot(), spot()]).collect();
    (0..ROTATIONS)
        .map(|r| {
            let (s, c) = (r as f32 / ROTATIONS as f32 * std::f32::consts::TAU).sin_cos();
            let turn = |p: (f32, f32)| ((p.0 * c - p.1 * s).round() as i32, (p.0 * s + p.1 * c).round() as i32);
            base.iter().map(|b| [turn(b[0]), turn(b[1])]).collect()
        })
        .collect()
});

const CIRCLE: [(i32, i32); 16] = [
    (0, -3), (1, -3), (2, -2), (3, -1), (3, 0), (3, 1), (2, 2), (1, 3),
    (0, 3), (-1, 3), (-2, 2), (-3, 1), (-3, 0), (-3, -1), (-2, -2), (-1, -3),
];

/// Forza dell'angolo secondo FAST-9: zero se non è un angolo.
fn corner(px: &[u8], w: usize, i: usize, t: i32) -> i32 {
    let c = px[i] as i32;
    let at = |k: usize| px[(i as isize + CIRCLE[k].1 as isize * w as isize + CIRCLE[k].0 as isize) as usize] as i32 - c;
    // Nove punti consecutivi su sedici ne comprendono sempre almeno due tra i quattro cardinali.
    let card = [at(0), at(4), at(8), at(12)];
    if card.iter().filter(|d| **d > t).count() < 2 && card.iter().filter(|d| **d < -t).count() < 2 {
        return 0;
    }
    let d: [i32; 16] = std::array::from_fn(at);
    let mut best = 0;
    for sign in [1, -1] {
        let (mut run, mut sum) = (0, 0);
        for k in 0..25 {
            let v = d[k % 16] * sign;
            if v > t {
                run += 1;
                sum += v - t;
                if run >= 9 {
                    best = best.max(sum);
                }
            } else {
                (run, sum) = (0, 0);
            }
        }
    }
    best
}

pub fn extract(img: &GrayImage, rgb: &image::RgbImage) -> Features {
    let mut points = vec![];
    // Più punti alle scale fini, in proporzione all'area.
    let weights: Vec<f32> = (0..LEVELS).map(|l| SCALE.powi(-(l as i32))).collect();
    let total: f32 = weights.iter().sum();
    for (l, weight) in weights.iter().enumerate() {
        let f = SCALE.powi(l as i32);
        let (w, h) = ((img.width() as f32 / f) as u32, (img.height() as f32 / f) as u32);
        if (w.min(h) as i32) < 2 * BORDER + 8 {
            break;
        }
        let level = if l == 0 { img.clone() } else { shrink(img, w, h) };
        level_points(&level, f, (MAX_POINTS as f32 * weight / total) as usize, &mut points);
    }
    let small = image::imageops::thumbnail(img, 32, 32);
    let color = image::imageops::thumbnail(rgb, 4, 4);
    let chroma = color
        .pixels()
        .flat_map(|p| {
            let [r, g, b] = p.0.map(|v| v as f32);
            [0.5 * r - 0.4187 * g - 0.0813 * b, -0.1687 * r - 0.3313 * g + 0.5 * b]
        })
        .collect();
    let (w, h) = ((img.width() / SHRINK).max(1), (img.height() / SHRINK).max(1));
    Features { points, luma: small.pixels().map(|p| p[0] as f32).collect(), chroma, small: shrink(img, w, h) }
}

fn shrink(img: &GrayImage, w: u32, h: u32) -> GrayImage {
    use fast_image_resize as fir;
    let mut out = GrayImage::new(w, h);
    let (sw, sh) = img.dimensions();
    let src = fir::images::ImageRef::new(sw, sh, img.as_raw(), fir::PixelType::U8);
    let dst = fir::images::Image::from_slice_u8(w, h, out.as_mut(), fir::PixelType::U8);
    if let (Ok(src), Ok(mut dst)) = (src, dst) {
        let opts = fir::ResizeOptions::new().resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::Bilinear));
        let _ = fir::Resizer::new().resize(&src, &mut dst, &opts);
    }
    out
}

fn level_points(img: &GrayImage, f: f32, want: usize, out: &mut Vec<Point>) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let px = img.as_raw();
    let mut score = vec![0i32; w * h];
    let b = BORDER as usize;
    for y in b..h - b {
        for x in b..w - b {
            score[y * w + x] = corner(px, w, y * w + x, 10);
        }
    }
    // Un reticolo impedisce che tutti i punti finiscano su un solo cespuglio.
    const CELL: usize = 24;
    let cols = w.div_ceil(CELL);
    let mut cells: Vec<Vec<(i32, usize)>> = vec![vec![]; cols * h.div_ceil(CELL)];
    for y in b..h - b {
        for x in b..w - b {
            let i = y * w + x;
            let s = score[i];
            let near = [i - w - 1, i - w, i - w + 1, i - 1, i + 1, i + w - 1, i + w, i + w + 1];
            if s > 0 && near.iter().enumerate().all(|(k, n)| if k < 4 { s > score[*n] } else { s >= score[*n] }) {
                cells[y / CELL * cols + x / CELL].push((s, i));
            }
        }
    }
    cells.iter_mut().for_each(|c| c.sort_unstable_by(|a, b| b.cmp(a)));
    let mut picked: Vec<usize> = vec![];
    for rank in 0.. {
        let mut round: Vec<(i32, usize)> = cells.iter().filter_map(|c| c.get(rank).copied()).collect();
        if round.is_empty() || picked.len() >= want {
            break;
        }
        round.sort_unstable_by(|a, b| b.cmp(a));
        picked.extend(round.iter().take(want - picked.len()).map(|r| r.1));
    }
    let smooth = box_blur(px, w, h);
    for i in picked {
        // Orientamento: dal punto verso il baricentro della luminosità attorno.
        let (mut mx, mut my) = (0i64, 0i64);
        for dy in -PATCH..=PATCH {
            let half = ((PATCH * PATCH - dy * dy) as f32).sqrt() as i32;
            for dx in -half..=half {
                let v = px[(i as isize + dy as isize * w as isize + dx as isize) as usize] as i64;
                mx += dx as i64 * v;
                my += dy as i64 * v;
            }
        }
        let turn = (my as f32).atan2(mx as f32) / std::f32::consts::TAU * ROTATIONS as f32;
        let r = (turn.round() as i32).rem_euclid(ROTATIONS as i32) as usize;
        let mut desc = [0u64; 4];
        for (k, [p, q]) in PATTERN[r].iter().enumerate() {
            let at = |p: &(i32, i32)| smooth[(i as isize + p.1 as isize * w as isize + p.0 as isize) as usize];
            desc[k / 64] |= ((at(p) < at(q)) as u64) << (k % 64);
        }
        out.push(Point { x: (i % w) as f32 * f, y: (i / w) as f32 * f, desc });
    }
}

/// Media su 5×5 con un'immagine integrale.
fn box_blur(px: &[u8], w: usize, h: usize) -> Vec<u16> {
    let mut sum = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0;
        for x in 0..w {
            row += px[y * w + x] as u32;
            sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + row;
        }
    }
    let mut out = vec![0u16; w * h];
    for y in 2..h - 2 {
        for x in 2..w - 2 {
            let (a, b) = ((y - 2) * (w + 1), (y + 3) * (w + 1));
            out[y * w + x] = (sum[b + x + 3] + sum[a + x - 2] - sum[b + x - 2] - sum[a + x + 3]) as u16;
        }
    }
    out
}

/// Rotazione, zoom e spostamento che portano i punti di una foto su quelli dell'altra.
/// Lo zoom con rotazione è un numero complesso: q = m·p + t.
#[derive(Clone, Copy, Debug)]
struct Shift {
    m: (f32, f32),
    t: (f32, f32),
}

impl Shift {
    const NONE: Shift = Shift { m: (1.0, 0.0), t: (0.0, 0.0) };

    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.m.0 * x - self.m.1 * y + self.t.0, self.m.1 * x + self.m.0 * y + self.t.1)
    }
    fn zoom(&self) -> f32 {
        self.m.0.hypot(self.m.1)
    }
    fn inverse(&self) -> Shift {
        let n = self.zoom().powi(2);
        let back = Shift { m: (self.m.0 / n, -self.m.1 / n), t: (0.0, 0.0) };
        let (x, y) = back.apply(self.t.0, self.t.1);
        Shift { t: (-x, -y), ..back }
    }
}

/// Quanto due foto mostrano la stessa scena.
pub struct Likeness {
    /// Quanti punti si corrispondono con un unico spostamento, rotazione e zoom.
    /// Foto diverse restano di solito sotto 10, scatti quasi uguali superano 100.
    pub points: u32,
    shift: Shift,
}

pub fn compare(a: &Features, b: &Features) -> Likeness {
    let (n, shift) = consensus(&matches(&a.points, &b.points));
    // Cielo, nebbia, muri: pochi punti, ma se tutta l'immagine coincide è la stessa foto.
    if n < 100 && nearly_equal(a, b) {
        return Likeness { points: 100, shift: if n < 16 { Shift::NONE } else { shift } };
    }
    Likeness { points: n, shift }
}

impl Likeness {
    /// Parte dell'immagine, da 0 a 1, che resta uguale una volta sovrapposte le due foto.
    /// I punti in comune possono stare tutti sullo sfondo: qui contano anche le persone davanti
    /// e quello che è uscito dall'inquadratura.
    pub fn overlap(&self, a: &Features, b: &Features) -> f32 {
        if !(0.85..=1.18).contains(&self.shift.zoom()) {
            return 0.0;
        }
        // Se una delle due è un ritaglio dell'altra, basta che il ritaglio si ritrovi intero.
        agreement(&a.small, &b.small, self.shift).max(agreement(&b.small, &a.small, self.shift.inverse()))
    }

    /// Parte dell'inquadratura, da 0 a 1, che le due foto hanno in comune, qualunque cosa ci sia dentro.
    pub fn framing(&self, a: &Features, b: &Features) -> f32 {
        if !(0.67..=1.5).contains(&self.shift.zoom()) {
            return 0.0;
        }
        shared(&a.small, &b.small, self.shift).max(shared(&b.small, &a.small, self.shift.inverse()))
    }
}

/// Quanta parte di `a` cade dentro `b`.
fn shared(a: &GrayImage, b: &GrayImage, shift: Shift) -> f32 {
    let k = SHRINK as f32;
    let (w, h) = (b.width() as f32 * k, b.height() as f32 * k);
    let inside = |x: u32, y: u32| {
        let (x, y) = shift.apply(x as f32 * k, y as f32 * k);
        (0.0..w).contains(&x) && (0.0..h).contains(&y)
    };
    let n = (0..a.height()).flat_map(|y| (0..a.width()).map(move |x| (x, y))).filter(|(x, y)| inside(*x, *y)).count();
    n as f32 / (a.width() * a.height()) as f32
}

fn agreement(a: &GrayImage, b: &GrayImage, shift: Shift) -> f32 {
    let (w, h) = (a.width() as i32, a.height() as i32);
    let k = SHRINK as f32;
    // Il centro di un pixel ridotto, in pixel della miniatura.
    let up = |v: i32| (v as f32 + 0.5) * k - 0.5;
    let down = |v: f32| (v + 0.5) / k - 0.5;
    let sample = |x: f32, y: f32| -> Option<f32> {
        let (fx, fy) = (x.floor(), y.floor());
        if fx < 0.0 || fy < 0.0 || fx + 1.0 >= b.width() as f32 || fy + 1.0 >= b.height() as f32 {
            return None;
        }
        let at = |dx: u32, dy: u32| b.get_pixel(fx as u32 + dx, fy as u32 + dy)[0] as f32;
        let (u, v) = (x - fx, y - fy);
        Some((at(0, 0) * (1.0 - u) + at(1, 0) * u) * (1.0 - v) + (at(0, 1) * (1.0 - u) + at(1, 1) * u) * v)
    };
    let (mut same, mut total) = (0u32, 0u32);
    for zy in 0..h / ZONE {
        for zx in 0..w / ZONE {
            let (mut best, mut detail) = (None::<f32>, 0f32);
            for dy in -SEARCH..=SEARCH {
                for dx in -SEARCH..=SEARCH {
                    let mut pairs = Vec::with_capacity((ZONE * ZONE) as usize);
                    for y in zy * ZONE..(zy + 1) * ZONE {
                        for x in zx * ZONE..(zx + 1) * ZONE {
                            let (qx, qy) = shift.apply(up(x), up(y));
                            if let Some(v) = sample(down(qx) + dx as f32, down(qy) + dy as f32) {
                                pairs.push((a.get_pixel(x as u32, y as u32)[0] as f32, v));
                            }
                        }
                    }
                    if pairs.len() * 2 < (ZONE * ZONE) as usize {
                        continue;
                    }
                    let (r, contrast) = correlation(&pairs);
                    best = Some(best.map_or(r, |b| b.max(r)));
                    detail = detail.max(contrast);
                }
            }
            match best {
                // Una zona liscia in tutte e due, come il cielo, non dice nulla.
                Some(_) if detail < 5.0 => {}
                Some(r) => {
                    total += 1;
                    same += (r > 0.7) as u32;
                }
                None => total += 1,
            }
        }
    }
    if total == 0 { 1.0 } else { same as f32 / total as f32 }
}

/// Correlazione tra due zone, che non risente della luce diversa, e il contrasto della più dettagliata.
fn correlation(pairs: &[(f32, f32)]) -> (f32, f32) {
    let n = pairs.len() as f32;
    let (ma, mb) = (pairs.iter().map(|p| p.0).sum::<f32>() / n, pairs.iter().map(|p| p.1).sum::<f32>() / n);
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in pairs {
        let (x, y) = (x - ma, y - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    (ab / (aa * bb).sqrt().max(1e-3), (aa.max(bb) / n).sqrt())
}

fn matches<'a>(a: &'a [Point], b: &'a [Point]) -> Vec<(&'a Point, &'a Point)> {
    // Contare i bit è quasi tutto il lavoro: con l'istruzione dedicata è molte volte più rapido.
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("popcnt") {
        #[target_feature(enable = "popcnt")]
        fn fast<'a>(a: &'a [Point], b: &'a [Point]) -> Vec<(&'a Point, &'a Point)> {
            nearest(a, b)
        }
        // SAFETY: il processore ha appena confermato di conoscere l'istruzione.
        return unsafe { fast(a, b) };
    }
    nearest(a, b)
}

#[inline(always)]
fn nearest<'a>(a: &'a [Point], b: &'a [Point]) -> Vec<(&'a Point, &'a Point)> {
    let mut out = vec![];
    for p in a {
        let (mut best, mut second, mut at) = (u32::MAX, u32::MAX, 0);
        for (i, q) in b.iter().enumerate() {
            let d = (p.desc[0] ^ q.desc[0]).count_ones()
                + (p.desc[1] ^ q.desc[1]).count_ones()
                + (p.desc[2] ^ q.desc[2]).count_ones()
                + (p.desc[3] ^ q.desc[3]).count_ones();
            if d < best {
                (second, best, at) = (best, d, i);
            } else if d < second {
                second = d;
            }
        }
        // Un punto conta solo se la sua corrispondenza è nettamente migliore della seconda.
        if best <= 80 && best * 10 < second.saturating_mul(8) {
            out.push((p, &b[at]));
        }
    }
    out
}

fn consensus(pairs: &[(&Point, &Point)]) -> (u32, Shift) {
    if pairs.len() < 6 {
        return (0, Shift::NONE);
    }
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut best = (0, Shift::NONE);
    for _ in 0..400 {
        let (i, j) = (rng.below(pairs.len()), rng.below(pairs.len()));
        let ((p1, q1), (p2, q2)) = (pairs[i], pairs[j]);
        let (dx, dy) = (p2.x - p1.x, p2.y - p1.y);
        let len = dx * dx + dy * dy;
        if len < 400.0 {
            continue;
        }
        let (ex, ey) = (q2.x - q1.x, q2.y - q1.y);
        let (mr, mi) = ((ex * dx + ey * dy) / len, (ey * dx - ex * dy) / len);
        let zoom = mr.hypot(mi);
        if !(0.33..=3.0).contains(&zoom) {
            continue;
        }
        let (tx, ty) = (q1.x - (mr * p1.x - mi * p1.y), q1.y - (mi * p1.x + mr * p1.y));
        let shift = Shift { m: (mr, mi), t: (tx, ty) };
        let ok = |p: &Point, q: &Point| {
            let (x, y) = shift.apply(p.x, p.y);
            (x - q.x).powi(2) + (y - q.y).powi(2) <= TOLERANCE * TOLERANCE
        };
        // Molti punti di una foto finiti sullo stesso punto dell'altra contano una volta sola.
        let mut hit: Vec<(u32, u32)> =
            pairs.iter().filter(|(p, q)| ok(p, q)).map(|(_, q)| (q.x as u32 / 3, q.y as u32 / 3)).collect();
        if hit.len() as u32 > best.0 {
            hit.sort_unstable();
            hit.dedup();
            if hit.len() as u32 > best.0 {
                best = (hit.len() as u32, shift);
            }
        }
    }
    best
}

fn nearly_equal(a: &Features, b: &Features) -> bool {
    let color = a.chroma.iter().zip(&b.chroma).map(|(x, y)| (x - y).abs()).sum::<f32>() / 32.0;
    if color > 4.0 {
        return false;
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let (ma, mb) = (mean(&a.luma), mean(&b.luma));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.luma.iter().zip(&b.luma) {
        let (x, y) = (x - ma, y - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    // Un'immagine quasi uniforme non dice nulla: la correlazione sarebbe solo rumore.
    let contrast = (aa.min(bb) / 1024.0).sqrt();
    contrast > 4.0 && (ma - mb).abs() < 20.0 && ab / (aa * bb).sqrt() > 0.95
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{imageops, Rgb, RgbImage};

    /// Scena sintetica: rettangoli casuali, diversi per ogni seme.
    fn scene(seed: u64) -> RgbImage {
        let mut rng = Rng(seed * 7919 + 1);
        let mut img = RgbImage::from_pixel(720, 540, Rgb([120, 130, 140]));
        for _ in 0..150 {
            let (x, y, w, h) = (rng.below(700), rng.below(520), 8 + rng.below(70), 8 + rng.below(70));
            let c = Rgb([rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8]);
            for yy in y..(y + h).min(540) {
                for xx in x..(x + w).min(720) {
                    img.put_pixel(xx as u32, yy as u32, c);
                }
            }
        }
        img
    }
    fn feats(img: &RgbImage) -> Features {
        let t = imageops::resize(img, 360, img.height() * 360 / img.width(), imageops::FilterType::Triangle);
        extract(&imageops::grayscale(&t), &t)
    }

    #[test]
    fn same_scene_reframed() {
        let s = scene(1);
        let base = feats(&imageops::crop_imm(&s, 40, 30, 600, 450).to_image());
        let shifted = feats(&imageops::crop_imm(&s, 110, 70, 600, 450).to_image());
        let zoomed = feats(&imageops::crop_imm(&s, 140, 100, 400, 300).to_image());
        let darker = feats(&imageops::brighten(&imageops::crop_imm(&s, 40, 30, 600, 450).to_image(), -35));
        for (name, f) in [("spostata", shifted), ("ingrandita", zoomed), ("più scura", darker)] {
            let n = compare(&base, &f).points;
            assert!(n >= 40, "{name}: {n}");
        }
    }

    #[test]
    fn different_scenes() {
        let all: Vec<_> = (1..12).map(|i| feats(&scene(i))).collect();
        for i in 0..all.len() {
            for j in 0..i {
                let n = compare(&all[i], &all[j]).points;
                assert!(n < 12, "{i} e {j}: {n}");
            }
        }
    }

    #[test]
    fn uniform_images_do_not_match_by_chance() {
        let a = RgbImage::from_pixel(360, 270, Rgb([200, 200, 200]));
        let b = RgbImage::from_pixel(360, 270, Rgb([205, 205, 205]));
        assert_eq!(compare(&feats(&a), &feats(&b)).points, 0);
    }
}
