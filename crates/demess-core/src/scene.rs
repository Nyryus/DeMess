//! Cosa si vede in una foto, quanto basta per proporre come inquadrarla meglio:
//! se è storta e dove sono i volti.

use image::GrayImage;
use std::sync::LazyLock;

/// Oltre questa pendenza la foto è storta di proposito, oppure non si è capito che cosa si guarda.
const MAX_TILT: f32 = 9.0;

/// Un rettangolo in frazioni dell'immagine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Area {
    pub fn width(&self) -> f64 {
        self.x1 - self.x0
    }
    pub fn height(&self) -> f64 {
        self.y1 - self.y0
    }
    pub fn union(self, o: Area) -> Area {
        Area { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
}

/// Un tratto dritto: centro, lunghezza e direzione in gradi, da -90 a 90, con y verso il basso.
#[derive(Debug, Clone, Copy)]
struct Segment {
    x: f32,
    y: f32,
    len: f32,
    angle: f32,
}

/// Di quanti gradi è girata la scena, in senso orario. `None` se non è chiaro.
pub fn tilt(img: &GrayImage) -> Option<f32> {
    let segments = segments(img);
    let (w, h) = (img.width() as f32, img.height() as f32);
    // Muri e pali dicono la verità anche quando un edificio è visto di sbieco; un orizzonte serve
    // solo quando mancano.
    match verticals(&segments, w, h) {
        Verticals::Tilt(t) => Some(t),
        Verticals::Unclear => None,
        Verticals::Few => horizon(img, &segments),
    }
}

fn segments(img: &GrayImage) -> Vec<Segment> {
    let img = image::imageops::blur(img, 0.8);
    let (w, h) = (img.width() as usize, img.height() as usize);
    let px = img.as_raw();
    let mut dir = vec![f32::NAN; w * h];
    let mut force = vec![0f32; w * h];
    let mut order = vec![];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            let p = |j: usize| px[j] as f32;
            let gx = p(i - w + 1) + 2.0 * p(i + 1) + p(i + w + 1) - p(i - w - 1) - 2.0 * p(i - 1) - p(i + w - 1);
            let gy = p(i + w - 1) + 2.0 * p(i + w) + p(i + w + 1) - p(i - w - 1) - 2.0 * p(i - w) - p(i - w + 1);
            let f = gx.hypot(gy);
            if f > 36.0 {
                dir[i] = gy.atan2(gx);
                force[i] = f;
                order.push(i);
            }
        }
    }
    order.sort_unstable_by(|a, b| force[*b].total_cmp(&force[*a]).then(a.cmp(b)));
    let shortest = 0.04 * w.max(h) as f32;
    let mut used = vec![false; w * h];
    let mut out = vec![];
    for seed in order {
        if used[seed] {
            continue;
        }
        used[seed] = true;
        let mut region = vec![seed];
        let (mut sx, mut sy) = (dir[seed].cos(), dir[seed].sin());
        let mut at = 0;
        while at < region.len() {
            let i = region[at];
            at += 1;
            for j in [i - w - 1, i - w, i - w + 1, i - 1, i + 1, i + w - 1, i + w, i + w + 1] {
                // Pixel che cambiano nella stessa direzione della media: fanno parte dello stesso bordo.
                if !used[j] && !dir[j].is_nan() {
                    let (c, s) = (dir[j].cos(), dir[j].sin());
                    if c * sx + s * sy > 0.94 * sx.hypot(sy) {
                        used[j] = true;
                        region.push(j);
                        (sx, sy) = (sx + c, sy + s);
                    }
                }
            }
        }
        if (region.len() as f32) < shortest {
            continue;
        }
        let total: f32 = region.iter().map(|i| force[*i]).sum();
        let mean = |f: &dyn Fn(usize) -> f32| region.iter().map(|i| f(*i) * force[*i]).sum::<f32>() / total;
        let (cx, cy) = (mean(&|i| (i % w) as f32), mean(&|i| (i / w) as f32));
        let xx = mean(&|i| ((i % w) as f32 - cx).powi(2));
        let yy = mean(&|i| ((i / w) as f32 - cy).powi(2));
        let xy = mean(&|i| ((i % w) as f32 - cx) * ((i / w) as f32 - cy));
        let axis = 0.5 * (2.0 * xy).atan2(xx - yy);
        let (s, c) = axis.sin_cos();
        let (mut lo, mut hi, mut side) = (f32::MAX, f32::MIN, 0f32);
        for i in &region {
            let (dx, dy) = ((i % w) as f32 - cx, (i / w) as f32 - cy);
            let along = dx * c + dy * s;
            (lo, hi) = (lo.min(along), hi.max(along));
            side += (dy * c - dx * s).powi(2);
        }
        let thick = (side / region.len() as f32).sqrt();
        let len = hi - lo;
        if len >= shortest && thick < 1.5 && region.len() as f32 > len {
            out.push(Segment { x: cx, y: cy, len, angle: axis.to_degrees() });
        }
    }
    out
}

enum Verticals {
    Tilt(f32),
    /// Ci sono molte linee quasi verticali, ma non vanno d'accordo.
    Unclear,
    Few,
}

/// Inclinando il telefono verso l'alto le linee verticali convergono, a sinistra in un verso e a destra
/// nell'altro. Si cerca quindi la pendenza al centro insieme a quanto cambia verso i lati.
fn verticals(all: &[Segment], w: f32, h: f32) -> Verticals {
    let near: Vec<(f32, f32, f32)> = all
        .iter()
        .map(|s| (s.x / w * 2.0 - 1.0, if s.angle > 0.0 { s.angle - 90.0 } else { s.angle + 90.0 }, s.len))
        .filter(|s| s.1.abs() < MAX_TILT + 12.0)
        .collect();
    let total: f32 = near.iter().map(|s| s.2).sum();
    if near.len() < 5 || total < h {
        return Verticals::Few;
    }
    const WIDTH: f32 = 1.0;
    let score = |r: f32, k: f32| {
        let fit: f32 = near.iter().map(|(u, a, l)| l * (1.0 - (a - r - k * u).abs() / WIDTH).max(0.0)).sum();
        fit * (1.0 - 0.012 * k.abs())
    };
    let mut best = (0.0, 0.0, 0.0);
    let mut level = 0f32;
    for r in -120..=120 {
        for k in -20..=20 {
            let (r, k) = (r as f32 / 10.0, k as f32);
            let s = score(r, k);
            if s > best.0 {
                best = (s, r, k);
            }
            if r.abs() <= 0.25 {
                level = level.max(s);
            }
        }
    }
    let (s, r, k) = best;
    let agree: Vec<_> = near.iter().filter(|(u, a, _)| (a - r - k * u).abs() < WIDTH).collect();
    let support: f32 = agree.iter().map(|x| x.2).sum();
    let edge = |f: fn(f32, f32) -> f32, from: f32| agree.iter().map(|x| x.0).fold(from, f);
    let spread = edge(f32::max, -1.0) - edge(f32::min, 1.0);
    if agree.len() < 5 || support < 0.9 * h || support < 0.5 * total || spread < 0.5 || r.abs() > MAX_TILT {
        return Verticals::Unclear;
    }
    // Se anche dritta andrebbe quasi altrettanto bene, è dritta.
    if level > 0.75 * s { Verticals::Tilt(0.0) } else { Verticals::Tilt(r) }
}

/// Una sola linea lunga quasi quanto la foto, con sopra qualcosa di liscio come il cielo.
fn horizon(img: &GrayImage, all: &[Segment]) -> Option<f32> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let flat: Vec<&Segment> = all.iter().filter(|s| s.angle.abs() < MAX_TILT).collect();
    let mut best = (0.0, 0.0, 0.0);
    for s in &flat {
        let slope = s.angle.to_radians().tan();
        let on = |o: &&&Segment| (o.angle - s.angle).abs() < 1.5 && (o.y - s.y - (o.x - s.x) * slope).abs() < 0.006 * h;
        let (mut len, mut angle) = (0.0, 0.0);
        for o in flat.iter().filter(on) {
            len += o.len;
            angle += o.angle * o.len;
        }
        if len > best.0 {
            best = (len, angle / len, s.y + (w / 2.0 - s.x) * slope);
        }
    }
    let (len, angle, y) = best;
    if len < 0.6 * w || !(0.12 * h..0.88 * h).contains(&y) {
        return None;
    }
    let slope = angle.to_radians().tan();
    let mut rough = 0u32;
    let mut n = 0u32;
    for row in 1..img.height() {
        for x in (1..img.width()).step_by(3) {
            if (row as f32) < y + (x as f32 - w / 2.0) * slope - 0.02 * h {
                let p = img.get_pixel(x, row)[0] as i32;
                let d = (p - img.get_pixel(x - 1, row)[0] as i32).abs().max((p - img.get_pixel(x, row - 1)[0] as i32).abs());
                rough += (d > 8) as u32;
                n += 1;
            }
        }
    }
    (n > 0 && (rough as f32) < 0.06 * n as f32).then_some(angle)
}

static MODEL: LazyLock<rustface::Model> =
    LazyLock::new(|| rustface::read_model(&include_bytes!("../data/volti.bin")[..]).expect("modello dei volti incluso nel programma"));

#[derive(Debug, Clone, Copy)]
pub struct Face {
    pub area: Area,
    /// Se no, forse è un volto: non basta per ritagliarci attorno, ma è meglio non tagliarlo via.
    pub sure: bool,
}

/// I volti visti di fronte o quasi.
pub fn faces(img: &GrayImage) -> Vec<Face> {
    let (w, h) = (img.width(), img.height());
    if w.min(h) < 100 {
        return vec![];
    }
    let mut d = rustface::create_detector_with_model(MODEL.clone());
    d.set_min_face_size((w.max(h) / 28).max(20));
    d.set_score_thresh(0.8);
    d.set_pyramid_scale_factor(0.8);
    d.set_slide_window_step(4, 4);
    let found = d.detect(&rustface::ImageData::new(img.as_raw(), w, h));
    let part = |v: i64, n: u32| (v as f64 / n as f64).clamp(0.0, 1.0);
    found
        .iter()
        .map(|f| {
            let b = f.bbox();
            let (x, y) = (b.x() as i64, b.y() as i64);
            let area = Area { x0: part(x, w), y0: part(y, h), x1: part(x + b.width() as i64, w), y1: part(y + b.height() as i64, h) };
            Face { area, sure: f.score() >= 3.5 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    /// Una facciata con finestre, girata di `degrees` in senso orario.
    fn building(degrees: f32) -> GrayImage {
        let (s, c) = (-degrees.to_radians()).sin_cos();
        GrayImage::from_fn(900, 675, |x, y| {
            let (dx, dy) = (x as f32 - 450.0, y as f32 - 337.0);
            let (u, v) = (dx * c - dy * s + 1000.0, dx * s + dy * c + 1000.0);
            Luma([if u % 90.0 < 40.0 && v % 130.0 < 80.0 { 60 } else { 190 }])
        })
    }

    #[test]
    fn tilt_of_a_building() {
        for t in [-6.0, -2.0, 0.0, 1.5, 5.0] {
            let found = tilt(&building(t)).unwrap();
            assert!((found - t).abs() < 0.4, "{t}: {found}");
        }
    }

    #[test]
    fn tilt_of_the_sea() {
        let sea = GrayImage::from_fn(900, 600, |x, y| Luma([if (y as f32) < 300.0 + (x as f32 - 450.0) * 0.05 { 210 } else { 90 }]));
        let found = tilt(&sea).unwrap();
        assert!((found - 2.86).abs() < 0.3, "{found}");
        assert_eq!(tilt(&GrayImage::from_pixel(900, 600, Luma([120]))), None);
    }
}
