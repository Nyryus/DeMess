//! Legge un'immagine intera, con profilo colore e metadati, e la scrive in un altro formato.

use crate::jxl::{self, Colors, Picture};
use crate::meta::ext;
use anyhow::{bail, Context, Result};
use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat};
use std::fs::File;
use std::io::{BufReader, Cursor, Write};
use std::path::Path;
use std::sync::{Condvar, Mutex};

/// Un'immagine letta da un file, già dritta.
pub struct Loaded {
    pub picture: Picture,
    /// Il file di partenza aveva già perso qualcosa: tenerne ogni pixel lo ingrandirebbe e basta.
    pub lossy: bool,
}

/// Formati che si leggono con i codec di Windows.
pub fn needs_system(path: &Path) -> bool {
    matches!(ext(path).as_str(), "heic" | "heif" | "hif" | "avif")
}

/// Miniatura dritta della stessa foto, chiesta solo se serve.
pub type Reference<'a> = &'a dyn Fn() -> Result<DynamicImage>;

/// `orientation` è quello EXIF.
pub fn load(path: &Path, orientation: u8, reference: Reference) -> Result<Loaded> {
    let bytes = std::fs::read(path)?;
    if ext(path) == "jxl" {
        let mut picture = jxl::decode(&bytes, Colors::Original, 0)?;
        (picture.exif, picture.xmp) = jxl::metadata(path)?;
        picture.exif = picture.exif.map(upright);
        return Ok(Loaded { picture, lossy: true });
    }
    if needs_system(path) {
        return load_system(path, &bytes, orientation, &reference()?);
    }
    let format = image::guess_format(&bytes).context("formato non riconosciuto")?;
    let new = || Cursor::new(&bytes[..]);
    let animated = match format {
        ImageFormat::Png => PngDecoder::new(new())?.is_apng()?,
        ImageFormat::WebP => WebPDecoder::new(new())?.has_animation(),
        ImageFormat::Gif => GifDecoder::new(new())?.into_frames().take(2).count() > 1,
        _ => false,
    };
    if animated {
        bail!("è un'animazione, resta com'è");
    }
    if format == ImageFormat::Tiff && tiff_pages(&bytes) != Some(1) {
        bail!("contiene più di un'immagine, resta com'è");
    }
    let mut decoder = image::ImageReader::with_format(new(), format).into_decoder()?;
    let icc = decoder.icc_profile()?;
    let xmp = decoder.xmp_metadata()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    if let Some(o) = image::metadata::Orientation::from_exif(orientation) {
        img.apply_orientation(o);
    }
    let mut picture = picture(img)?;
    (picture.icc, picture.xmp, picture.exif) = (icc, xmp, exif_of(path));
    Ok(Loaded { picture, lossy: format == ImageFormat::WebP && lossy_webp(&bytes) })
}

/// Un WebP è compresso con perdita se contiene un blocco `VP8 `, senza perdita se ha `VP8L`.
fn lossy_webp(b: &[u8]) -> bool {
    let mut at = 12;
    while let Some(head) = b.get(at..at + 8) {
        if &head[..4] == b"VP8 " {
            return true;
        }
        let len = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
        at += 8 + len + len % 2;
    }
    false
}

fn picture(img: DynamicImage) -> Result<Picture> {
    let (width, height) = (img.width(), img.height());
    let channels = img.color().channel_count() as u32;
    let deep = match img.color().bytes_per_pixel() as u32 / channels {
        1 => false,
        2 => true,
        _ => bail!("ha colori in virgola mobile, resta com'è"),
    };
    Ok(Picture { width, height, channels, deep, data: img.into_bytes(), icc: None, exif: None, xmp: None })
}

/// Numero di immagini in un TIFF, contando al massimo fino a due.
fn tiff_pages(b: &[u8]) -> Option<usize> {
    let little = b.starts_with(b"II*\0");
    if !little && !b.starts_with(b"MM\0*") {
        return None;
    }
    let n = |at: usize, len: usize| -> Option<usize> {
        let s = b.get(at..at.checked_add(len)?)?;
        let join = |a: usize, x: &u8| a << 8 | *x as usize;
        Some(if little { s.iter().rev().fold(0, join) } else { s.iter().fold(0, join) })
    };
    let first = n(4, 4)?;
    let next = n(first + 2 + n(first, 2)? * 12, 4)?;
    Some(if next == 0 { 1 } else { 2 })
}

/// EXIF come blocco TIFF a sé, con l'orientamento azzerato perché i pixel sono già dritti.
fn exif_of(path: &Path) -> Option<Vec<u8>> {
    let e = exif::Reader::new().read_from_container(&mut BufReader::new(File::open(path).ok()?)).ok()?;
    if !matches!(ext(path).as_str(), "tif" | "tiff") {
        return Some(upright(e.buf().to_vec()));
    }
    // In un TIFF i metadati sono mescolati all'immagine: si riscrivono solo quelli che la descrivono.
    let keep = |f: &&exif::Field| {
        let exif::Tag(context, n) = f.tag;
        f.ifd_num == exif::In::PRIMARY
            && match context {
                exif::Context::Tiff => matches!(n, 0x10E..=0x110 | 0x131 | 0x132 | 0x13B | 0x8298),
                exif::Context::Exif => n != 0x927C,
                _ => true,
            }
    };
    let mut w = exif::experimental::Writer::new();
    let mut any = false;
    for f in e.fields().filter(keep) {
        w.push_field(f);
        any = true;
    }
    let mut out = Cursor::new(vec![]);
    w.write(&mut out, true).ok()?;
    any.then(|| out.into_inner())
}

/// Un blocco TIFF, da ritoccare senza spostare nulla: i dati dei produttori contengono posizioni assolute.
struct Tiff {
    b: Vec<u8>,
    big: bool,
}

impl Tiff {
    fn new(b: Vec<u8>) -> Tiff {
        Tiff { big: b.starts_with(b"MM"), b }
    }
    fn n16(&self, at: usize) -> Option<usize> {
        let s: [u8; 2] = self.b.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big { u16::from_be_bytes(s) } else { u16::from_le_bytes(s) } as usize)
    }
    fn n32(&self, at: usize) -> Option<usize> {
        let s: [u8; 4] = self.b.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.big { u32::from_be_bytes(s) } else { u32::from_le_bytes(s) } as usize)
    }
    /// Posizione di una voce in un elenco di voci.
    fn find(&self, ifd: usize, tag: usize) -> Option<usize> {
        (0..self.n16(ifd)?).map(|i| ifd + 2 + i * 12).find(|e| self.n16(*e) == Some(tag))
    }
    /// Cambia un numero singolo, se la voce c'è.
    fn set(&mut self, ifd: usize, tag: usize, value: u32) -> Option<()> {
        let e = self.find(ifd, tag)?;
        let short = self.n16(e + 2)? == 3;
        let v = match (short, self.big) {
            (true, true) => (value as u16).to_be_bytes().to_vec(),
            (true, false) => (value as u16).to_le_bytes().to_vec(),
            (false, true) => value.to_be_bytes().to_vec(),
            (false, false) => value.to_le_bytes().to_vec(),
        };
        self.b.get_mut(e + 8..e + 8 + v.len())?.copy_from_slice(&v);
        Some(())
    }
}

/// Azzera l'orientamento in un blocco TIFF.
fn upright(b: Vec<u8>) -> Vec<u8> {
    let mut t = Tiff::new(b);
    if let Some(ifd) = t.n32(4) {
        t.set(ifd, 0x112, 1);
    }
    t.b
}

/// Dopo un ritaglio i metadati non devono più descrivere l'immagine di prima.
pub fn reframe_metadata(p: &mut Picture, meta: &crate::meta::Meta) {
    if let Some(b) = p.exif.take() {
        let mut t = Tiff::new(b);
        if let Some(ifd) = t.n32(4) {
            t.set(ifd, 0x100, p.width);
            t.set(ifd, 0x101, p.height);
            if let Some(exif) = t.find(ifd, 0x8769).and_then(|e| t.n32(e + 8)) {
                t.set(exif, 0xA002, p.width);
                t.set(exif, 0xA003, p.height);
            }
            // La miniatura incorporata, che Esplora file mostrerebbe, è quella vecchia: si stacca.
            if let Some(next) = t.n16(ifd).map(|n| ifd + 2 + n * 12) {
                if let Some(link) = t.b.get_mut(next..next + 4) {
                    link.fill(0);
                }
            }
        }
        p.exif = Some(t.b);
    }
    // Gli XMP dei telefoni parlano anche di video e mappe HDR in coda al file, che qui non ci sono più.
    p.xmp = p.xmp.take().and_then(|_| {
        let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let words: String = meta.keywords.iter().map(|k| format!("<rdf:li>{}</rdf:li>", escape(k))).collect();
        let subject = if words.is_empty() { words } else { format!("<dc:subject><rdf:Bag>{words}</rdf:Bag></dc:subject>") };
        let rating = meta.rating.map(|r| format!(" xmp:Rating=\"{r}\"")).unwrap_or_default();
        (!subject.is_empty() || !rating.is_empty()).then(|| {
            format!(
                "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" \
                 xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"{rating}>{subject}</rdf:Description></rdf:RDF></x:xmpmeta>"
            )
            .into_bytes()
        })
    });
}

/// Vero se le due immagini mostrano la stessa cosa, nello stesso verso.
pub fn looks_like(a: &DynamicImage, b: &DynamicImage) -> bool {
    distance(a, b).is_some_and(|d| d < 10.0)
}

/// Differenza media tra le due immagini ridotte a 32×32. `None` se le proporzioni sono diverse.
fn distance(a: &DynamicImage, b: &DynamicImage) -> Option<f32> {
    let ratio = |i: &DynamicImage| i.width() as f32 / i.height() as f32;
    let slack = 0.02 + 2.0 / a.width().min(a.height()).min(b.width()).min(b.height()) as f32;
    if (ratio(a) / ratio(b) - 1.0).abs() > slack {
        return None;
    }
    let [a, b] = [a, b].map(|i| i.resize_exact(32, 32, image::imageops::FilterType::Triangle).into_rgb8().into_raw());
    Some(a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y) as f32).sum::<f32>() / a.len() as f32)
}

/// 8 bit senza trasparenza: quello che sta in un JPEG. Le parti trasparenti diventano bianche.
fn flat(p: &Picture) -> (Vec<u8>, usize) {
    let c = p.channels as usize;
    let bytes: Vec<u8> = if p.deep {
        p.data.chunks_exact(2).map(|b| ((u16::from_ne_bytes([b[0], b[1]]) as u32 * 255 + 32767) / 65535) as u8).collect()
    } else {
        p.data.clone()
    };
    if c % 2 == 1 {
        return (bytes, c);
    }
    let over = |px: &[u8]| {
        let a = px[c - 1] as u32;
        px[..c - 1].iter().map(|v| ((*v as u32 * a + 255 * (255 - a) + 127) / 255) as u8).collect::<Vec<_>>()
    };
    (bytes.chunks_exact(c).flat_map(over).collect(), c - 1)
}

pub fn to_image(p: &Picture) -> Result<DynamicImage> {
    let (data, c) = flat(p);
    let img = if c == 1 {
        image::GrayImage::from_raw(p.width, p.height, data).map(DynamicImage::from)
    } else {
        image::RgbImage::from_raw(p.width, p.height, data).map(DynamicImage::from)
    };
    img.context("dimensioni incoerenti")
}

pub fn write_jpeg(p: &Picture, quality: u8) -> Result<Vec<u8>> {
    use turbojpeg::{Image, PixelFormat, Subsamp};
    if p.width > 65500 || p.height > 65500 {
        bail!("è troppo grande per un JPG");
    }
    let (data, c) = flat(p);
    let (w, h) = (p.width as usize, p.height as usize);
    let (format, sub) = match c {
        1 => (PixelFormat::GRAY, Subsamp::Gray),
        // Sotto il 90 il colore a metà risoluzione non si nota e fa risparmiare.
        _ => (PixelFormat::RGB, if quality < 90 { Subsamp::Sub2x2 } else { Subsamp::None }),
    };
    let img = Image { pixels: &data[..], width: w, pitch: w * c, height: h, format };
    let jpeg = turbojpeg::compress(img, quality as i32, sub)?;
    let mut out = Vec::with_capacity(jpeg.len() + 65536);
    out.extend_from_slice(&[0xFF, 0xD8]);
    let mut segment = |marker: u8, parts: &[&[u8]]| {
        let len = 2 + parts.iter().map(|p| p.len()).sum::<usize>();
        if let Ok(n) = u16::try_from(len) {
            out.extend_from_slice(&[0xFF, marker]);
            out.extend_from_slice(&n.to_be_bytes());
            parts.iter().for_each(|p| out.extend_from_slice(p));
        }
        len <= u16::MAX as usize
    };
    if let Some(e) = &p.exif {
        if !segment(0xE1, &[b"Exif\0\0", e]) {
            bail!("ha troppi metadati per un JPG");
        }
    }
    if let Some(x) = &p.xmp {
        if !segment(0xE1, &[b"http://ns.adobe.com/xap/1.0/\0", x]) {
            bail!("ha troppi metadati per un JPG");
        }
    }
    if let Some(icc) = &p.icc {
        let chunks: Vec<&[u8]> = icc.chunks(65519).collect();
        for (i, chunk) in chunks.iter().enumerate() {
            segment(0xE2, &[b"ICC_PROFILE\0", &[i as u8 + 1, chunks.len() as u8], chunk]);
        }
    }
    out.extend_from_slice(&jpeg[2..]);
    Ok(out)
}

pub fn write_png(p: &Picture) -> Result<Vec<u8>> {
    let mut info = png::Info::with_size(p.width, p.height);
    info.color_type = match p.channels {
        1 => png::ColorType::Grayscale,
        2 => png::ColorType::GrayscaleAlpha,
        3 => png::ColorType::Rgb,
        _ => png::ColorType::Rgba,
    };
    info.bit_depth = if p.deep { png::BitDepth::Sixteen } else { png::BitDepth::Eight };
    info.icc_profile = p.icc.as_deref().map(Into::into);
    info.exif_metadata = p.exif.as_deref().map(Into::into);
    let mut out = vec![];
    let mut e = png::Encoder::with_info(&mut out, info)?;
    if let Some(x) = p.xmp.as_ref().and_then(|x| String::from_utf8(x.clone()).ok()) {
        e.add_itxt_chunk("XML:com.adobe.xmp".into(), x)?;
    }
    let mut w = e.write_header()?;
    if p.deep {
        // Nei PNG il byte più alto viene prima.
        let be: Vec<u8> = p.data.chunks_exact(2).flat_map(|b| u16::from_ne_bytes([b[0], b[1]]).to_be_bytes()).collect();
        w.write_image_data(&be)?;
    } else {
        w.write_image_data(&p.data)?;
    }
    w.finish()?;
    out.flush()?;
    Ok(out)
}

/// Immagine e profilo colore letti con i codec di Windows, a 8 bit e con il lato lungo di al massimo
/// `side` pixel. I pixel sono già dritti: Windows applica la rotazione scritta nel file e ignora
/// l'orientamento EXIF, che ne è solo una copia.
#[cfg(windows)]
pub fn decode_system(path: &Path, side: u32) -> Result<(DynamicImage, Option<Vec<u8>>)> {
    let _turn = Turn::wait(side > crate::images::THUMB_SIDE);
    wic::decode_small(path, side)
}

/// Turno per leggere un HEIC. Ogni lettura usa già più core: con troppe insieme rallentano tutte.
/// Le miniature lasciano il passo alle immagini grandi, che qualcuno sta aspettando.
#[cfg_attr(not(windows), allow(dead_code))]
struct Turn {
    large: bool,
}

/// Letture in corso: miniature e immagini grandi.
static RUNNING: Mutex<[usize; 2]> = Mutex::new([0; 2]);
static FREED: Condvar = Condvar::new();

#[cfg_attr(not(windows), allow(dead_code))]
impl Turn {
    fn wait(large: bool) -> Self {
        let full = |r: &mut [usize; 2]| if large { r[1] >= 4 } else { r[1] > 0 || r[0] >= 3 };
        let mut running = FREED.wait_while(RUNNING.lock().unwrap(), full).unwrap();
        running[large as usize] += 1;
        Turn { large }
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        RUNNING.lock().unwrap()[self.large as usize] -= 1;
        FREED.notify_all();
    }
}

#[cfg(not(windows))]
pub fn decode_system(_: &Path, _: u32) -> Result<(DynamicImage, Option<Vec<u8>>)> {
    bail!("questo formato si legge solo su Windows")
}

#[cfg(not(windows))]
fn load_system(_: &Path, _: &[u8], _: u8, _: &DynamicImage) -> Result<Loaded> {
    bail!("questo formato si legge solo su Windows")
}

#[cfg(windows)]
fn load_system(path: &Path, bytes: &[u8], orientation: u8, reference: &DynamicImage) -> Result<Loaded> {
    let img = wic::decode(path).context("per leggerlo servono le estensioni HEIF e HEVC del Microsoft Store")?;
    // Secondo il codec i pixel arrivano già girati oppure no: decide il confronto con la miniatura.
    let mut turned = img.0.clone();
    if let Some(o) = image::metadata::Orientation::from_exif(orientation) {
        turned.apply_orientation(o);
    }
    let far = |i: &DynamicImage| distance(i, reference).unwrap_or(f32::MAX);
    let best = if far(&turned) < far(&img.0) { turned } else { img.0 };
    if !looks_like(&best, reference) {
        bail!("Windows non la legge correttamente, resta com'è");
    }
    let mut p = picture(best)?;
    p.icc = img.1;
    p.exif = exif_of(path);
    let find = |s: &[u8]| bytes.windows(s.len()).position(|w| w == s);
    p.xmp = find(b"<x:xmpmeta").zip(find(b"</x:xmpmeta>")).and_then(|(a, b)| bytes.get(a..b + 12)).map(<[u8]>::to_vec);
    Ok(Loaded { picture: p, lossy: true })
}

/// Codec di Windows: leggono HEIC e AVIF quando le estensioni sono installate.
#[cfg(windows)]
mod wic {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;

    /// Codec e prima immagine di un file.
    ///
    /// # Safety
    /// L'oggetto restituito vale solo su questo thread.
    unsafe fn open(path: &Path) -> Result<(IWICImagingFactory, IWICBitmapFrameDecode)> {
        let wide: Vec<u16> = std::path::absolute(path)?.as_os_str().encode_wide().chain(Some(0)).collect();
        // Un errore qui significa che il thread era già inizializzato in altro modo: va bene.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(PCWSTR(wide.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        Ok((factory, frame))
    }

    /// Per mostrarla: 8 bit per colore bastano, e rimpicciolirla durante la lettura risparmia memoria.
    pub fn decode_small(path: &Path, side: u32) -> Result<(DynamicImage, Option<Vec<u8>>)> {
        // SAFETY: il buffer ha la dimensione dichiarata alla chiamata.
        unsafe {
            let (factory, frame) = open(path)?;
            let rgb = factory.CreateFormatConverter()?;
            rgb.Initialize(&frame, &GUID_WICPixelFormat24bppRGB, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let (mut w, mut h) = (0, 0);
            rgb.GetSize(&mut w, &mut h)?;
            let mut source: IWICBitmapSource = rgb.cast()?;
            if w.max(h) > side {
                let scale = |v: u32| ((v as f64 * side as f64 / w.max(h) as f64).round() as u32).max(1);
                (w, h) = (scale(w), scale(h));
                let small = factory.CreateBitmapScaler()?;
                small.Initialize(&source, w, h, WICBitmapInterpolationModeFant)?;
                source = small.cast()?;
            }
            let mut px = vec![0u8; w as usize * h as usize * 3];
            source.CopyPixels(std::ptr::null(), w * 3, &mut px)?;
            let img = image::RgbImage::from_raw(w, h, px).context("dimensioni incoerenti")?;
            Ok((img.into(), icc(&factory, &frame)))
        }
    }

    pub fn decode(path: &Path) -> Result<(DynamicImage, Option<Vec<u8>>)> {
        // SAFETY: ogni buffer ha la dimensione dichiarata alla chiamata.
        unsafe {
            let (factory, frame) = open(path)?;
            let info: IWICPixelFormatInfo = factory.CreateComponentInfo(&frame.GetPixelFormat()?)?.cast()?;
            if info.GetBitsPerPixel()? > 8 * info.GetChannelCount()?.max(1) && info.GetBitsPerPixel()? > 32 {
                bail!("ha più di 8 bit per colore, resta com'è");
            }
            let rgba = factory.CreateFormatConverter()?;
            rgba.Initialize(&frame, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let (mut w, mut h) = (0, 0);
            rgba.GetSize(&mut w, &mut h)?;
            let mut px = vec![0u8; w as usize * h as usize * 4];
            rgba.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            let img = image::RgbaImage::from_raw(w, h, px).context("dimensioni incoerenti")?;
            let opaque = img.pixels().all(|p| p[3] == 255);
            let img = DynamicImage::ImageRgba8(img);
            Ok((if opaque { img.into_rgb8().into() } else { img }, icc(&factory, &frame)))
        }
    }

    /// # Safety
    /// COM deve essere inizializzato su questo thread.
    unsafe fn icc(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<Vec<u8>> {
        let mut n = 0;
        frame.GetColorContexts(&mut [], &mut n).ok()?;
        let mut list: Vec<Option<IWICColorContext>> = (0..n).map(|_| factory.CreateColorContext().ok()).collect();
        frame.GetColorContexts(&mut list, &mut n).ok()?;
        for c in list.into_iter().flatten() {
            let mut len = 0;
            if c.GetType().ok() != Some(WICColorContextProfile) || c.GetProfileBytes(&mut [], &mut len).is_err() {
                continue;
            }
            let mut b = vec![0; len as usize];
            if c.GetProfileBytes(&mut b, &mut len).is_ok() {
                return Some(b);
            }
        }
        None
    }

    #[test]
    fn reads_the_same_pixels_as_our_decoder() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        let img = image::RgbImage::from_fn(64, 40, |x, y| image::Rgb([x as u8 * 3, y as u8 * 5, 90]));
        img.save(&p).unwrap();
        let (read, _) = decode(&p).unwrap();
        assert_eq!(read.into_rgb8(), img);
        assert_eq!(decode_small(&p, 100).unwrap().0.into_rgb8(), img);
        let (small, _) = decode_small(&p, 32).unwrap();
        assert_eq!((small.width(), small.height()), (32, 20));
        assert!(distance(&small, &img.into()).unwrap() < 3.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exif(orientation: u16) -> Vec<u8> {
        let ascii = |n: u16, s: &str| exif::Field {
            tag: exif::Tag(if n > 0x8000 { exif::Context::Exif } else { exif::Context::Tiff }, n),
            ifd_num: exif::In::PRIMARY,
            value: exif::Value::Ascii(vec![s.as_bytes().to_vec()]),
        };
        let o = exif::Field {
            tag: exif::Tag::Orientation,
            ifd_num: exif::In::PRIMARY,
            value: exif::Value::Short(vec![orientation]),
        };
        let fields = [ascii(0x110, "Prova 1"), ascii(0x9003, "2023:05:14 18:12:33"), o];
        let mut w = exif::experimental::Writer::new();
        fields.iter().for_each(|f| w.push_field(f));
        let mut out = Cursor::new(vec![]);
        w.write(&mut out, false).unwrap();
        out.into_inner()
    }

    fn sample(channels: u32, deep: bool) -> Picture {
        let (width, height) = (60, 40);
        let n = (width * height * channels * if deep { 2 } else { 1 }) as usize;
        let data = (0..n).map(|i| (i * 31 % 256) as u8).collect();
        let xmp = Some(br#"<x:xmpmeta><dc:subject><rdf:Bag><rdf:li>mare</rdf:li></rdf:Bag></dc:subject></x:xmpmeta>"#.to_vec());
        Picture { width, height, channels, deep, data, icc: None, exif: Some(exif(1)), xmp }
    }

    fn none() -> Result<DynamicImage> {
        bail!("non serve")
    }

    #[test]
    fn thumbnails_give_way_to_large_images() {
        let large = Turn::wait(true);
        let (tx, rx) = std::sync::mpsc::channel();
        let small = std::thread::spawn(move || {
            let _turn = Turn::wait(false);
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(100)).is_err());
        // Un'altra immagine grande invece passa subito.
        drop(Turn::wait(true));
        drop(large);
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        small.join().unwrap();
    }

    #[test]
    fn webp_kinds() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.webp");
        image::RgbImage::from_pixel(30, 20, image::Rgb([1, 2, 3])).save(&p).unwrap();
        assert!(!load(&p, 1, &none).unwrap().lossy);
        assert!(lossy_webp(b"RIFF\x20\0\0\0WEBPVP8X\x03\0\0\0abc\0VP8 \x02\0\0\0xx"));
    }

    #[test]
    fn png_and_jxl_keep_pixels_and_metadata() {
        let d = tempfile::tempdir().unwrap();
        for (channels, deep) in [(1, false), (2, false), (3, false), (4, false), (1, true), (3, true), (4, true)] {
            let p = sample(channels, deep);
            let png = d.path().join("a.png");
            std::fs::write(&png, write_png(&p).unwrap()).unwrap();
            let l = load(&png, 1, &none).unwrap();
            assert_eq!((l.picture, l.lossy), (p.clone(), false), "PNG {channels} {deep}");
            let jxl = d.path().join("a.jxl");
            std::fs::write(&jxl, jxl::encode(&p, true).unwrap()).unwrap();
            let q = load(&jxl, 1, &none).unwrap().picture;
            assert!(q.icc.is_some());
            assert_eq!(Picture { icc: None, ..q }, p, "JXL {channels} {deep}");
        }
    }

    #[test]
    fn sideways_photos_come_out_upright() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("a.png");
        let p = Picture { exif: Some(exif(6)), ..sample(3, false) };
        std::fs::write(&path, write_png(&p).unwrap()).unwrap();
        let q = load(&path, 6, &none).unwrap().picture;
        assert_eq!((q.width, q.height, q.exif), (40, 60, Some(exif(1))));
        // Girando in senso orario, il primo pixel della prima riga è l'ultimo della prima colonna.
        assert_eq!(q.data[..3], p.data[39 * 60 * 3..][..3]);
    }

    #[test]
    fn jpeg_has_readable_metadata_and_white_background() {
        let mut p = sample(4, false);
        p.data.chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&[10, 20, 30, 0]));
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("a.jpg");
        std::fs::write(&path, write_jpeg(&p, 92).unwrap()).unwrap();
        let m = crate::meta::read(&path, &std::fs::metadata(&path).unwrap(), &[]);
        assert_eq!((m.camera.as_deref(), m.keywords), (Some("Prova 1"), vec!["mare".to_string()]));
        assert_eq!(m.date_source, Some(crate::meta::DateSource::Exif));
        assert!(image::open(&path).unwrap().into_rgb8().pixels().all(|p| p.0.iter().all(|v| *v > 250)));
    }

    #[test]
    fn tiff_metadata_is_rewritten_without_the_image() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("a.tif");
        image::RgbImage::from_pixel(300, 200, image::Rgb([1, 2, 3])).save(&path).unwrap();
        assert_eq!(tiff_pages(&std::fs::read(&path).unwrap()), Some(1));
        let l = load(&path, 1, &none).unwrap();
        assert!(l.picture.exif.is_none_or(|e| e.len() < 1000));
    }
}
