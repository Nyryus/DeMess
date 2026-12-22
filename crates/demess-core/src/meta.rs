//! Metadati di una foto o di un video: quando, dove, con che cosa.

use crate::names;
use exif::{In, Tag, Value};
use regex::bytes::Regex;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Photo,
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateSource {
    Exif,
    Video,
    Takeout,
    FileName,
    /// Data di modifica del file: spesso è solo il giorno in cui è stato copiato.
    FileTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    Other,
    Camera,
    Whatsapp,
    Screenshot,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Meta {
    pub kind: Kind,
    /// Secondi dal 1970 dell'ora locale di scatto (vedi `names::naive_ts`).
    pub taken: Option<i64>,
    pub date_source: Option<DateSource>,
    /// Falso se si conosce il giorno ma non l'ora.
    pub exact_time: bool,
    /// Data nel nome del file, quando contraddice quella nei metadati.
    pub conflicting_date: Option<i64>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub place: Option<String>,
    pub camera: Option<String>,
    pub width: u32,
    pub height: u32,
    /// Orientamento EXIF, da 1 a 8.
    pub orientation: u8,
    pub origin: Origin,
    pub keywords: Vec<String>,
    pub rating: Option<u8>,
    /// File presente solo nel cloud: non è stato letto.
    pub cloud_only: bool,
}

impl Meta {
    /// La data è abbastanza sicura da poterci ragionare sopra.
    pub fn trusted_time(&self) -> Option<i64> {
        self.taken.filter(|_| self.date_source != Some(DateSource::FileTime))
    }
    pub fn gps(&self) -> Option<(f64, f64)> {
        Some((self.lat?, self.lon?))
    }
}

const PHOTO: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "webp", "tif", "tiff", "heic", "heif", "hif", "avif", "jxl",
];
const RAW: &[&str] = &["dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf", "pef", "srw"];
const VIDEO: &[&str] =
    &["mp4", "mov", "m4v", "avi", "mkv", "3gp", "mts", "m2ts", "wmv", "webm", "mpg", "mpeg"];

pub fn ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_raw(path: &Path) -> bool {
    RAW.contains(&ext(path).as_str())
}

pub fn kind_of(path: &Path) -> Option<Kind> {
    let e = ext(path);
    if PHOTO.contains(&e.as_str()) || RAW.contains(&e.as_str()) {
        Some(Kind::Photo)
    } else if VIDEO.contains(&e.as_str()) {
        Some(Kind::Video)
    } else {
        None
    }
}

/// File che accompagnano una foto e devono seguirla: XMP, AAE e i JSON di Google Takeout.
pub fn companions(path: &Path, siblings: &[String]) -> Vec<PathBuf> {
    let (Some(dir), Some(name), Some(stem)) = (path.parent(), path.file_name(), path.file_stem()) else {
        return vec![];
    };
    let name = name.to_string_lossy().to_lowercase();
    let stem = stem.to_string_lossy().to_lowercase();
    siblings
        .iter()
        .filter(|s| {
            let s = s.to_lowercase();
            s == format!("{stem}.xmp")
                || s == format!("{name}.xmp")
                || s == format!("{stem}.aae")
                || is_takeout_json(&s, &name)
        })
        .map(|s| dir.join(s))
        .collect()
}

/// `foto.jpg.json`, `foto.jpg.supplemental-metadata.json` e le sue forme troncate.
fn is_takeout_json(candidate: &str, name: &str) -> bool {
    candidate
        .strip_prefix(name)
        .and_then(|r| r.strip_prefix('.'))
        .and_then(|r| r.strip_suffix("json"))
        .is_some_and(|mid| mid.is_empty() || "supplemental-metadata".starts_with(mid.trim_end_matches('.')))
}

/// Legge i metadati di `path`. Non fallisce: quello che manca resta vuoto.
/// `siblings` sono i nomi dei file accanto che possono accompagnare la foto.
pub fn read(path: &Path, md: &std::fs::Metadata, siblings: &[String]) -> Meta {
    let mut m = Meta { kind: kind_of(path).unwrap_or_default(), orientation: 1, ..Default::default() };
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let mut screenshot = names::is_screenshot(&name);

    m.cloud_only = crate::fsx::is_cloud_only(md);
    if !m.cloud_only {
        match m.kind {
            Kind::Photo => {
                read_photo(path, &mut m, &mut screenshot);
            }
            Kind::Video => {
                let _ = read_video(path, &mut m);
            }
        }
        for c in companions(path, siblings) {
            match ext(&c).as_str() {
                "json" => read_takeout(&c, &mut m),
                "xmp" => {
                    if let Ok(b) = std::fs::read(&c) {
                        read_xmp(&b, &mut m);
                    }
                }
                _ => {}
            }
        }
    }

    let from_name = names::date_from_name(&stem);
    match (m.taken, from_name) {
        (Some(t), Some(n)) if (t - n.when).abs() > 36 * 3600 => m.conflicting_date = Some(n.when),
        (None, Some(n)) => {
            m.taken = Some(n.when);
            m.exact_time = n.exact;
            m.date_source = Some(DateSource::FileName);
        }
        (None, None) => {
            let secs = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            m.taken =
                secs.and_then(|d| names::utc_to_local_ts(d.as_secs() as i64)).filter(|t| names::plausible(*t));
            m.date_source = m.taken.map(|_| DateSource::FileTime);
        }
        _ => {}
    }

    m.origin = if screenshot {
        Origin::Screenshot
    } else if names::is_whatsapp(&name) && m.camera.is_none() {
        Origin::Whatsapp
    } else if m.camera.is_some() {
        Origin::Camera
    } else {
        Origin::Other
    };
    m
}

fn read_photo(path: &Path, m: &mut Meta, screenshot: &mut bool) -> Option<()> {
    let mut f = File::open(path).ok()?;
    // Nei JPEG tutti i metadati stanno all'inizio: una sola lettura per file.
    let mut head = Vec::with_capacity(256 * 1024);
    (&mut f).take(256 * 1024).read_to_end(&mut head).ok()?;
    if let Ok(s) = imagesize::blob_size(&head).or_else(|_| imagesize::size(path)) {
        (m.width, m.height) = (s.width as u32, s.height as u32);
    }
    read_xmp(&head, m);

    let reader = exif::Reader::new();
    let exif = if head.starts_with(&[0xFF, 0xD8]) {
        reader.read_from_container(&mut Cursor::new(&head)).ok()
    } else if ext(path) == "jxl" {
        let raw = jxl_exif(path)?;
        reader.read_raw(raw).ok()
    } else {
        f.seek(SeekFrom::Start(0)).ok()?;
        reader.read_from_container(&mut BufReader::new(f)).ok()
    }?;

    let text = |tag| {
        exif.get_field(tag, In::PRIMARY).and_then(|f| match &f.value {
            Value::Ascii(v) => {
                let s = String::from_utf8_lossy(v.first()?).trim_matches(['\0', ' ']).to_string();
                (!s.is_empty()).then_some(s)
            }
            _ => None,
        })
    };
    m.taken = [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime]
        .into_iter()
        .filter_map(text)
        .filter_map(|s| parse_exif_date(&s))
        .find(|t| names::plausible(*t));
    if m.taken.is_some() {
        m.date_source = Some(DateSource::Exif);
        m.exact_time = true;
    }
    if let Some(o) = exif.get_field(Tag::Orientation, In::PRIMARY).and_then(|f| f.value.get_uint(0)) {
        if (1..=8).contains(&o) {
            m.orientation = o as u8;
        }
    }
    let make = text(Tag::Make);
    m.camera = text(Tag::Model).map(|model| match make {
        Some(mk) => {
            let brand = mk.split_whitespace().next().unwrap_or("").to_string();
            if model.to_lowercase().contains(&brand.to_lowercase()) { model } else { format!("{brand} {model}") }
        }
        None => model,
    });
    let coord = |tag, rf| -> Option<f64> {
        let Value::Rational(v) = &exif.get_field(tag, In::PRIMARY)?.value else { return None };
        let part = |i: usize| v.get(i).filter(|r| r.denom != 0).map(|r| r.to_f64());
        let deg = part(0)? + part(1).unwrap_or(0.0) / 60.0 + part(2).unwrap_or(0.0) / 3600.0;
        let neg = text(rf).is_some_and(|r| r.starts_with(['S', 'W', 's', 'w']));
        Some(if neg { -deg } else { deg })
    };
    if let (Some(la), Some(lo)) =
        (coord(Tag::GPSLatitude, Tag::GPSLatitudeRef), coord(Tag::GPSLongitude, Tag::GPSLongitudeRef))
    {
        set_gps(m, la, lo);
    }
    // iOS segna gli screenshot nel commento.
    if let Some(Value::Undefined(v, _)) = exif.get_field(Tag::UserComment, In::PRIMARY).map(|f| &f.value) {
        *screenshot |= v.windows(10).any(|w| w == b"Screenshot");
    }
    Some(())
}

fn set_gps(m: &mut Meta, lat: f64, lon: f64) {
    // 0,0 è il valore di chi non ha trovato il segnale.
    let valid = lat.abs() <= 90.0 && lon.abs() <= 180.0 && (lat.abs() > 0.001 || lon.abs() > 0.001);
    if valid {
        (m.lat, m.lon) = (Some(lat), Some(lon));
    }
}

fn parse_exif_date(s: &str) -> Option<i64> {
    let s = s.get(..19)?;
    ["%Y:%m:%d %H:%M:%S", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"]
        .iter()
        .find_map(|f| chrono::NaiveDateTime::parse_from_str(s, f).ok())
        .map(names::naive_ts)
}

fn jxl_exif(path: &Path) -> Option<Vec<u8>> {
    let img = jxl_oxide::JxlImage::builder().open(path).ok()?;
    let data = img.aux_boxes().first_exif().ok()?;
    let raw = match data {
        jxl_oxide::AuxBoxData::Data(d) => d,
        _ => return None,
    };
    raw.payload().get(raw.tiff_header_offset() as usize..).map(|b| b.to_vec())
}

static XMP_SUBJECT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<dc:subject>(.*?)</dc:subject>").unwrap());
static XMP_LI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<rdf:li[^>]*>([^<]+)</rdf:li>").unwrap());
static XMP_RATING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"xmp:Rating(?:="|>)([0-5])"#).unwrap());

fn read_xmp(bytes: &[u8], m: &mut Meta) {
    if let Some(s) = XMP_SUBJECT.captures(bytes) {
        for li in XMP_LI.captures_iter(&s[1]) {
            let k = String::from_utf8_lossy(&li[1]).trim().replace("&amp;", "&");
            if !k.is_empty() && !m.keywords.contains(&k) {
                m.keywords.push(k);
            }
        }
    }
    if let Some(r) = XMP_RATING.captures(bytes) {
        m.rating = Some(r[1][0] - b'0');
    }
}

fn read_takeout(path: &Path, m: &mut Meta) {
    let Some(v) = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else {
        return;
    };
    if m.taken.is_none() {
        let ts = v["photoTakenTime"]["timestamp"].as_str().and_then(|s| s.parse().ok());
        if let Some(t) = ts.and_then(names::utc_to_local_ts).filter(|t| names::plausible(*t)) {
            m.taken = Some(t);
            m.exact_time = true;
            m.date_source = Some(DateSource::Takeout);
        }
    }
    if m.lat.is_none() {
        let g = &v["geoData"];
        if let (Some(la), Some(lo)) = (g["latitude"].as_f64(), g["longitude"].as_f64()) {
            set_gps(m, la, lo);
        }
    }
}

static ISO6709: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([+-]\d{2}\.\d+)([+-]\d{3}\.\d+)").unwrap());

/// Data e posizione dei video MP4 e MOV, dal blocco `moov`.
fn read_video(path: &Path, m: &mut Meta) -> std::io::Result<()> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut pos = 0u64;
    let mut hdr = [0u8; 16];
    while pos + 16 <= len {
        f.seek(SeekFrom::Start(pos))?;
        f.read_exact(&mut hdr)?;
        let size = match u32::from_be_bytes(hdr[..4].try_into().unwrap()) {
            0 => len - pos,
            1 => u64::from_be_bytes(hdr[8..].try_into().unwrap()),
            n => n as u64,
        };
        if size < 8 {
            break;
        }
        if &hdr[4..8] == b"moov" {
            if size > 64 * 1024 * 1024 {
                break;
            }
            f.seek(SeekFrom::Start(pos))?;
            let mut moov = Vec::new();
            f.take(size).read_to_end(&mut moov)?;
            parse_moov(&moov, m);
            break;
        }
        pos = pos.saturating_add(size);
    }
    Ok(())
}

fn parse_moov(moov: &[u8], m: &mut Meta) {
    // Secondi tra il 1904 (epoca QuickTime) e il 1970.
    const QT: i64 = 2_082_844_800;
    if let Some(i) = moov.windows(4).position(|w| w == b"mvhd") {
        let b = &moov[i + 4..];
        let secs = match b.first() {
            Some(0) => b.get(4..8).map(|x| u32::from_be_bytes(x.try_into().unwrap()) as i64),
            Some(1) => b.get(4..12).map(|x| i64::from_be_bytes(x.try_into().unwrap())),
            _ => None,
        };
        let t = secs.and_then(|s| names::utc_to_local_ts(s.checked_sub(QT)?)).filter(|t| names::plausible(*t));
        if let Some(t) = t {
            m.taken = Some(t);
            m.exact_time = true;
            m.date_source = Some(DateSource::Video);
        }
    }
    if let Some(c) = ISO6709.captures(moov) {
        let n = |i: usize| std::str::from_utf8(&c[i]).ok().and_then(|s| s.parse::<f64>().ok());
        if let (Some(la), Some(lo)) = (n(1), n(2)) {
            set_gps(m, la, lo);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takeout_names() {
        let s: Vec<String> = ["a.jpg.json", "a.jpg.supplemental-metadata.json", "a.jpg.supplemental-me.json", "a.xmp", "A.AAE", "a.jpg.altro.json", "ab.jpg.json"]
            .map(String::from)
            .to_vec();
        let c = companions(Path::new("/x/a.jpg"), &s);
        assert_eq!(c.len(), 5, "{c:?}");
    }

    #[test]
    fn xmp() {
        let mut m = Meta::default();
        read_xmp(br#"<x xmp:Rating="4"><dc:subject><rdf:Bag><rdf:li>mare</rdf:li><rdf:li>Anna &amp; Luca</rdf:li></rdf:Bag></dc:subject>"#, &mut m);
        assert_eq!((m.rating, m.keywords), (Some(4), vec!["mare".to_string(), "Anna & Luca".into()]));
    }

    #[test]
    fn exif_dates() {
        assert!(parse_exif_date("2023:05:14 18:12:33").is_some());
        assert_eq!(parse_exif_date("0000:00:00 00:00:00"), None);
        assert_eq!(parse_exif_date("    "), None);
    }
}
