//! Miniature e anteprime.

use crate::meta::{ext, Kind};
use anyhow::{anyhow, bail, Context, Result};
use fast_image_resize as fir;
use image::{DynamicImage, RgbImage};
use std::path::Path;
use turbojpeg::{Decompressor, Image, PixelFormat, ScalingFactor};

pub const THUMB_SIDE: u32 = 360;
/// Praticamente la foto intera, con un tetto per le panoramiche enormi.
pub const FULL_SIDE: u32 = 8000;
/// Riempie uno schermo grande.
pub const PREVIEW_SIDE: u32 = 2048;

struct Decoded {
    img: DynamicImage,
    /// Falso se il decodificatore ha già raddrizzato la foto.
    needs_rotation: bool,
    icc: Option<Vec<u8>>,
}

/// JPEG con il lato lungo di al massimo `side` pixel, già raddrizzato.
pub fn render(path: &Path, kind: Kind, orientation: u8, side: u32, quality: i32) -> Result<Vec<u8>> {
    let d = match kind {
        Kind::Photo => decode(path, side).or_else(|e| system_thumbnail(path, side).map_err(|_| e))?,
        Kind::Video => system_thumbnail(path, side)?,
    };
    let (w, h) = (d.img.width(), d.img.height());
    let scale = (side as f64 / w.max(h) as f64).min(1.0);
    let (nw, nh) = (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1));
    let mut out = DynamicImage::ImageRgb8(d.img.into_rgb8());
    if (nw, nh) != (w, h) {
        let mut small = DynamicImage::ImageRgb8(RgbImage::new(nw, nh));
        let opts = fir::ResizeOptions::new().resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::CatmullRom));
        fir::Resizer::new().resize(&out, &mut small, &opts)?;
        out = small;
    }
    if d.needs_rotation {
        if let Some(o) = image::metadata::Orientation::from_exif(orientation) {
            out.apply_orientation(o);
        }
    }
    let rgb = out.into_rgb8();
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    let jpeg = turbojpeg::compress(
        Image { pixels: rgb.as_raw().as_slice(), width: w, pitch: w * 3, height: h, format: PixelFormat::RGB },
        quality,
        turbojpeg::Subsamp::Sub2x2,
    )?;
    Ok(match d.icc {
        Some(icc) => insert_icc(&jpeg, &icc),
        None => jpeg.to_vec(),
    })
}

fn decode(path: &Path, side: u32) -> Result<Decoded> {
    if ext(path) == "jxl" {
        return decode_jxl(path);
    }
    let bytes = std::fs::read(path)?;
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return decode_jpeg(&bytes, side);
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
    // Solo PNG, WebP e TIFF possono contenere un orientamento EXIF, letto insieme ai metadati.
    Ok(Decoded { img: reader.decode()?, needs_rotation: true, icc: None })
}

fn decode_jpeg(bytes: &[u8], side: u32) -> Result<Decoded> {
    let mut d = Decompressor::new()?;
    // Un JPEG con la coda rovinata si vede lo stesso, meglio che niente.
    d.set_accept_warnings(true);
    let header = d.read_header(bytes)?;
    // La DCT può rimpicciolire mentre decodifica: molto più veloce che farlo dopo.
    let long = header.width.max(header.height);
    let factor = [ScalingFactor::ONE_EIGHTH, ScalingFactor::ONE_QUARTER, ScalingFactor::ONE_HALF]
        .into_iter()
        .find(|f| f.scale(long) >= side as usize)
        .unwrap_or(ScalingFactor::ONE);
    d.set_scaling_factor(factor)?;
    let s = header.scaled(factor);
    let cmyk = matches!(header.colorspace, turbojpeg::Colorspace::CMYK | turbojpeg::Colorspace::YCCK);
    let (format, n) = if cmyk { (PixelFormat::CMYK, 4) } else { (PixelFormat::RGB, 3) };
    let mut px = vec![0u8; s.width * s.height * n];
    d.decompress(bytes, Image { pixels: &mut px[..], width: s.width, pitch: s.width * n, height: s.height, format })?;
    if cmyk {
        // I JPEG CMYK di Adobe hanno i valori invertiti.
        px = px.chunks_exact(4).flat_map(|p| [0, 1, 2].map(|i| (p[i] as u16 * p[3] as u16 / 255) as u8)).collect();
    }
    let img = RgbImage::from_raw(s.width as u32, s.height as u32, px).context("dimensioni incoerenti")?;
    let icc = if cmyk { None } else { extract_icc(bytes) };
    Ok(Decoded { img: img.into(), needs_rotation: true, icc })
}

fn decode_jxl(path: &Path) -> Result<Decoded> {
    use jxl_oxide::{EnumColourEncoding, JxlImage, RenderingIntent};
    let mut img = JxlImage::builder().open(path).map_err(|e| anyhow!("{e}"))?;
    img.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    let frame = img.render_frame(0).map_err(|e| anyhow!("{e}"))?;
    let mut s = frame.stream_no_alpha();
    let (w, h, c) = (s.width(), s.height(), s.channels() as usize);
    let mut px = vec![0u8; w as usize * h as usize * c];
    s.write_to_buffer(&mut px);
    let img: DynamicImage = match c {
        1 => image::GrayImage::from_raw(w, h, px).context("dimensioni incoerenti")?.into(),
        3 => RgbImage::from_raw(w, h, px).context("dimensioni incoerenti")?.into(),
        n => bail!("JXL con {n} canali"),
    };
    Ok(Decoded { img, needs_rotation: false, icc: None })
}

const ICC_TAG: &[u8] = b"ICC_PROFILE\0";

/// Profilo colore in un solo segmento, come quello Display P3 degli iPhone.
fn extract_icc(jpeg: &[u8]) -> Option<Vec<u8>> {
    let mut i = 2;
    while jpeg.get(i) == Some(&0xFF) {
        let marker = *jpeg.get(i + 1)?;
        if marker == 0xDA {
            return None;
        }
        let len = u16::from_be_bytes([*jpeg.get(i + 2)?, *jpeg.get(i + 3)?]) as usize;
        let body = jpeg.get(i + 4..i + 2 + len)?;
        if marker == 0xE2 && body.starts_with(ICC_TAG) {
            return (body.get(13) == Some(&1) && len < 8192).then(|| body[14..].to_vec());
        }
        i += 2 + len;
    }
    None
}

fn insert_icc(jpeg: &[u8], icc: &[u8]) -> Vec<u8> {
    let len = (2 + ICC_TAG.len() + 2 + icc.len()) as u16;
    let mut out = Vec::with_capacity(jpeg.len() + len as usize + 2);
    out.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE2]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(ICC_TAG);
    out.extend_from_slice(&[1, 1]);
    out.extend_from_slice(icc);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// Miniatura prodotta da Windows: copre HEIC, RAW e video quando i loro codec sono installati.
#[cfg(windows)]
fn system_thumbnail(path: &Path, side: u32) -> Result<Decoded> {
    use std::cell::Cell;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    use windows::Win32::UI::Shell::*;

    thread_local!(static COM: Cell<bool> = const { Cell::new(false) });
    let wide: Vec<u16> = std::path::absolute(path)?.as_os_str().encode_wide().chain(Some(0)).collect();
    let side = side as i32;
    // SAFETY: `wide` termina con zero; bitmap e contesto grafico sono liberati prima di uscire;
    // il buffer passato a GetDIBits ha esattamente le dimensioni lette dal bitmap.
    unsafe {
        if !COM.get() {
            // Un errore qui significa che il thread era già inizializzato in altro modo: va bene.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            COM.set(true);
        }
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)?;
        let hbmp = item.GetImage(SIZE { cx: side, cy: side }, SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY)?;
        let mut bm = BITMAP::default();
        GetObjectW(hbmp.into(), size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        let mut px = vec![0u8; w.max(0) as usize * h as usize * 4];
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let dc = CreateCompatibleDC(None);
        let lines =
            GetDIBits(dc, hbmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(hbmp.into());
        if lines != h || h == 0 {
            bail!("miniatura di Windows non leggibile");
        }
        let rgb = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        let img = RgbImage::from_raw(w as u32, h as u32, rgb).context("dimensioni incoerenti")?;
        Ok(Decoded { img: img.into(), needs_rotation: false, icc: None })
    }
}

#[cfg(not(windows))]
fn system_thumbnail(_: &Path, _: u32) -> Result<Decoded> {
    bail!("formato non supportato su questo sistema")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 40]))
    }

    #[test]
    fn thumbnails_are_scaled_and_rotated() {
        let d = tempfile::tempdir().unwrap();
        for name in ["a.jpg", "a.png", "a.webp", "a.tif", "a.bmp"] {
            let p = d.path().join(name);
            gradient(1600, 1200).save(&p).unwrap();
            let out = image::load_from_memory(&render(&p, Kind::Photo, 6, 360, 80).unwrap()).unwrap().into_rgb8();
            assert_eq!((out.width(), out.height()), (270, 360), "{name}");
            // Ruotata di 90° in senso orario, l'origine finisce in alto a destra.
            let c = out.get_pixel(262, 8);
            assert!(c[0] < 30 && c[1] < 30, "{name}: {c:?}");
        }
    }

    #[test]
    fn small_images_are_not_enlarged_and_broken_ones_fail() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.png");
        gradient(50, 20).save(&p).unwrap();
        let out = image::load_from_memory(&render(&p, Kind::Photo, 1, 360, 80).unwrap()).unwrap();
        assert_eq!((out.width(), out.height()), (50, 20));
        std::fs::write(&p, b"non sono una foto").unwrap();
        assert!(render(&p, Kind::Photo, 1, 360, 80).is_err());
    }

    #[test]
    fn icc_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.jpg");
        gradient(64, 64).save(&p).unwrap();
        let with = insert_icc(&std::fs::read(&p).unwrap(), b"profilo");
        assert_eq!(extract_icc(&with).as_deref(), Some(&b"profilo"[..]));
        assert!(image::load_from_memory(&with).is_ok());
    }
}
