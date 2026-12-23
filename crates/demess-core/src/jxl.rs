//! JPEG XL tramite libjxl. Un JPEG diventa JXL senza ricodificare i pixel, e torna identico byte per byte.

use anyhow::{bail, Context, Result};
use gamut_jxl_sys::decode::*;
use gamut_jxl_sys::encode::*;
use gamut_jxl_sys::types::*;
use std::ffi::{c_char, c_int, c_void};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

// Funzioni di libjxl 0.12 che gamut-jxl-sys non dichiara.
unsafe extern "C" {
    fn JxlDecoderSetCms(dec: *mut JxlDecoder, cms: Cms) -> JxlDecoderStatus;
    fn JxlGetDefaultCms() -> *const Cms;
    fn JxlDecoderSetOutputColorProfile(
        dec: *mut JxlDecoder,
        color: *const JxlColorEncoding,
        icc: *const u8,
        icc_size: usize,
    ) -> JxlDecoderStatus;
    fn JxlDecoderSetProgressiveDetail(dec: *mut JxlDecoder, detail: c_int) -> JxlDecoderStatus;
    fn JxlDecoderFlushImage(dec: *mut JxlDecoder) -> JxlDecoderStatus;
    fn BrotliDecoderDecompress(len: usize, data: *const u8, out_len: *mut usize, out: *mut u8) -> c_int;
}

/// `JxlCmsInterface`: otto puntatori, usati solo da libjxl.
#[repr(C)]
#[derive(Clone, Copy)]
struct Cms([*const c_void; 8]);

const FRAME_PROGRESSION: c_int = 0x8000;
const DETAIL_DC: c_int = 1;
const JPEG_COMPRESS_BOXES: JxlEncoderFrameSettingId = JxlEncoderFrameSettingId(33);

/// Un'immagine decodificata, già dritta, con quello che la accompagna.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// 1 grigio, 2 grigio e trasparenza, 3 RGB, 4 RGB e trasparenza.
    pub channels: u32,
    /// Vero se ogni valore occupa 16 bit, nell'ordine dei byte della macchina.
    pub deep: bool,
    pub data: Vec<u8>,
    pub icc: Option<Vec<u8>>,
    /// Blocco TIFF con i metadati EXIF.
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
}

struct Encoder(*mut JxlEncoder);

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: creato da JxlEncoderCreate e distrutto una volta sola.
        unsafe { JxlEncoderDestroy(self.0) }
    }
}

impl Encoder {
    fn new() -> Result<Encoder> {
        // SAFETY: il gestore di memoria nullo significa malloc.
        let e = unsafe { JxlEncoderCreate(std::ptr::null()) };
        if e.is_null() { bail!("memoria insufficiente") } else { Ok(Encoder(e)) }
    }

    fn check(&self, s: JxlEncoderStatus, what: &str) -> Result<()> {
        if s == JxlEncoderStatus::SUCCESS {
            return Ok(());
        }
        // SAFETY: l'encoder è valido.
        match unsafe { JxlEncoderGetError(self.0) } {
            JxlEncoderError::OOM => bail!("memoria insufficiente"),
            JxlEncoderError::JBRD => bail!("questo JPEG ha una struttura che JPEG XL non sa conservare"),
            JxlEncoderError::BAD_INPUT => bail!("il file è danneggiato, resta com'è"),
            e => bail!("JPEG XL, {what}: errore {}", e.0),
        }
    }

    fn finish(self) -> Result<Vec<u8>> {
        let mut out = vec![0u8; 1 << 20];
        let mut used = 0;
        loop {
            // SAFETY: il puntatore e lo spazio rimasto descrivono la parte libera di `out`.
            let status = unsafe {
                let mut next = out.as_mut_ptr().add(used);
                let mut left = out.len() - used;
                let s = JxlEncoderProcessOutput(self.0, &mut next, &mut left);
                used = out.len() - left;
                s
            };
            if status == JxlEncoderStatus::NEED_MORE_OUTPUT {
                out.resize(out.len() * 2, 0);
            } else {
                self.check(status, "scrittura")?;
                out.truncate(used);
                return Ok(out);
            }
        }
    }
}

/// Ricomprime un JPEG senza perdere nulla: vedi `to_jpeg`.
pub fn from_jpeg(jpeg: &[u8], effort: i64) -> Result<Vec<u8>> {
    let e = Encoder::new()?;
    // SAFETY: `jpeg` vive fino a `finish`, che consuma l'encoder.
    unsafe {
        e.check(JxlEncoderUseContainer(e.0, JxlBool::TRUE), "contenitore")?;
        e.check(JxlEncoderStoreJPEGMetadata(e.0, JxlBool::TRUE), "metadati")?;
        let s = JxlEncoderFrameSettingsCreate(e.0, std::ptr::null());
        e.check(JxlEncoderFrameSettingsSetOption(s, JxlEncoderFrameSettingId::EFFORT, effort), "impostazioni")?;
        // Metadati in chiaro: occupano poco e li leggono anche i programmi più semplici.
        e.check(JxlEncoderFrameSettingsSetOption(s, JPEG_COMPRESS_BOXES, 0), "impostazioni")?;
        e.check(JxlEncoderAddJPEGFrame(s, jpeg.as_ptr(), jpeg.len()), "lettura del JPEG")?;
        JxlEncoderCloseInput(e.0);
    }
    e.finish()
}

/// Comprime dei pixel: senza perdita, oppure con una perdita che a occhio non si vede.
pub fn encode(p: &Picture, lossless: bool) -> Result<Vec<u8>> {
    let e = Encoder::new()?;
    let alpha = p.channels.is_multiple_of(2);
    let bits = if p.deep { 16 } else { 8 };
    let format = pixel_format(p.channels, p.deep);
    // L'EXIF nel suo riquadro è preceduto dalla posizione del blocco TIFF, qui sempre zero.
    let exif = p.exif.as_ref().map(|x| [&[0; 4], &x[..]].concat());
    // SAFETY: le strutture sono inizializzate da libjxl; i dati vivono fino a `finish`.
    unsafe {
        let mut info = std::mem::zeroed();
        JxlEncoderInitBasicInfo(&mut info);
        (info.xsize, info.ysize) = (p.width, p.height);
        info.bits_per_sample = bits;
        info.num_color_channels = if p.channels < 3 { 1 } else { 3 };
        info.uses_original_profile = JxlBool(lossless as c_int);
        if alpha {
            (info.num_extra_channels, info.alpha_bits) = (1, bits);
        }
        e.check(JxlEncoderSetBasicInfo(e.0, &info), "dimensioni")?;
        match &p.icc {
            Some(icc) => e.check(JxlEncoderSetICCProfile(e.0, icc.as_ptr(), icc.len()), "profilo colore")?,
            None => {
                let mut c = std::mem::zeroed();
                JxlColorEncodingSetToSRGB(&mut c, JxlBool((p.channels < 3) as c_int));
                e.check(JxlEncoderSetColorEncoding(e.0, &c), "colori")?;
            }
        }
        e.check(JxlEncoderUseBoxes(e.0), "metadati")?;
        for (kind, data) in [(c"Exif", &exif), (c"xml ", &p.xmp)] {
            if let Some(d) = data {
                let kind: *const c_char = kind.as_ptr();
                e.check(JxlEncoderAddBox(e.0, kind, d.as_ptr(), d.len(), JxlBool::FALSE), "metadati")?;
            }
        }
        let s = JxlEncoderFrameSettingsCreate(e.0, std::ptr::null());
        e.check(JxlEncoderFrameSettingsSetOption(s, JxlEncoderFrameSettingId::EFFORT, if lossless { 4 } else { 7 }), "impostazioni")?;
        if lossless {
            e.check(JxlEncoderSetFrameLossless(s, JxlBool::TRUE), "impostazioni")?;
        } else {
            e.check(JxlEncoderSetFrameDistance(s, 1.0), "impostazioni")?;
        }
        e.check(JxlEncoderAddImageFrame(s, &format, p.data.as_ptr() as *const c_void, p.data.len()), "pixel")?;
        JxlEncoderCloseInput(e.0);
    }
    e.finish()
}

fn pixel_format(channels: u32, deep: bool) -> JxlPixelFormat {
    JxlPixelFormat {
        num_channels: channels,
        data_type: if deep { JxlDataType::UINT16 } else { JxlDataType::UINT8 },
        endianness: JxlEndianness::NATIVE,
        align: 0,
    }
}

struct Decoder<'a> {
    dec: *mut JxlDecoder,
    _data: &'a [u8],
}

impl Drop for Decoder<'_> {
    fn drop(&mut self) {
        // SAFETY: creato da JxlDecoderCreate e distrutto una volta sola.
        unsafe { JxlDecoderDestroy(self.dec) }
    }
}

impl<'a> Decoder<'a> {
    fn new(data: &'a [u8], events: c_int) -> Result<Decoder<'a>> {
        // SAFETY: `data` vive quanto il decoder.
        unsafe {
            let dec = JxlDecoderCreate(std::ptr::null());
            if dec.is_null() {
                bail!("memoria insufficiente");
            }
            let d = Decoder { dec, _data: data };
            ok(JxlDecoderSetCms(dec, *JxlGetDefaultCms()))?;
            ok(JxlDecoderSubscribeEvents(dec, events))?;
            ok(JxlDecoderSetInput(dec, data.as_ptr(), data.len()))?;
            JxlDecoderCloseInput(dec);
            Ok(d)
        }
    }
    fn next(&mut self) -> Result<JxlDecoderStatus> {
        // SAFETY: il decoder è valido.
        match unsafe { JxlDecoderProcessInput(self.dec) } {
            JxlDecoderStatus::ERROR => bail!("il file JXL è danneggiato"),
            JxlDecoderStatus::NEED_MORE_INPUT => bail!("il file JXL è incompleto"),
            s => Ok(s),
        }
    }
}

fn ok(s: JxlDecoderStatus) -> Result<()> {
    if s == JxlDecoderStatus::SUCCESS { Ok(()) } else { bail!("il file JXL non è leggibile") }
}

/// Il JPEG da cui il file è nato, identico byte per byte. `None` se il file non viene da un JPEG.
pub fn to_jpeg(jxl: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut d = Decoder::new(jxl, JxlDecoderStatus::JPEG_RECONSTRUCTION.0 | JxlDecoderStatus::FULL_IMAGE.0)?;
    let mut out: Vec<u8> = vec![];
    loop {
        // SAFETY: ogni volta il decoder riceve la parte libera di `out`, e la restituisce prima che cresca.
        unsafe {
            match d.next()? {
                JxlDecoderStatus::JPEG_RECONSTRUCTION => {
                    out.resize(jxl.len() * 3 / 2 + 65536, 0);
                    ok(JxlDecoderSetJPEGBuffer(d.dec, out.as_mut_ptr(), out.len()))?;
                }
                JxlDecoderStatus::JPEG_NEED_MORE_OUTPUT => {
                    let used = out.len() - JxlDecoderReleaseJPEGBuffer(d.dec);
                    out.resize(out.len() * 2, 0);
                    ok(JxlDecoderSetJPEGBuffer(d.dec, out.as_mut_ptr().add(used), out.len() - used))?;
                }
                JxlDecoderStatus::FULL_IMAGE => {
                    let left = JxlDecoderReleaseJPEGBuffer(d.dec);
                    out.truncate(out.len() - left);
                    return Ok(Some(out));
                }
                // Chiede dove mettere i pixel: non c'è un JPEG da ricostruire.
                JxlDecoderStatus::NEED_IMAGE_OUT_BUFFER | JxlDecoderStatus::SUCCESS => return Ok(None),
                _ => {}
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    /// A 8 bit e senza trasparenza: per mostrarli.
    Screen,
    /// Come nel file, con il suo profilo.
    Original,
}

/// Decodifica un'immagine ferma. Se bastano `side` pixel di lato si ferma, quando può, ai dettagli a 1/8
/// della risoluzione: tre volte più in fretta. Con zero la decodifica è sempre completa.
pub fn decode(jxl: &[u8], colors: Colors, side: u32) -> Result<Picture> {
    let events = JxlDecoderStatus::BASIC_INFO.0 | JxlDecoderStatus::COLOR_ENCODING.0 | JxlDecoderStatus::FULL_IMAGE.0;
    let mut d = Decoder::new(jxl, if side > 0 { events | FRAME_PROGRESSION } else { events })?;
    if side > 0 {
        // SAFETY: il decoder è valido.
        ok(unsafe { JxlDecoderSetProgressiveDetail(d.dec, DETAIL_DC) })?;
    }
    let screen = colors == Colors::Screen;
    let mut p = Picture { width: 0, height: 0, channels: 3, deep: false, data: vec![], icc: None, exif: None, xmp: None };
    let mut xyb = false;
    loop {
        // SAFETY: `p.data` ha la dimensione chiesta dal decoder e non cambia finché lui ci scrive.
        unsafe {
            match d.next()? {
                JxlDecoderStatus::BASIC_INFO => {
                    let mut i: JxlBasicInfo = std::mem::zeroed();
                    ok(JxlDecoderGetBasicInfo(d.dec, &mut i))?;
                    if i.have_animation != JxlBool::FALSE && !screen {
                        bail!("è un'animazione");
                    }
                    (p.width, p.height) = (i.xsize, i.ysize);
                    p.channels = i.num_color_channels + (i.alpha_bits > 0 && !screen) as u32;
                    p.deep = i.bits_per_sample > 8 && !screen;
                    xyb = i.uses_original_profile == JxlBool::FALSE;
                }
                JxlDecoderStatus::COLOR_ENCODING => {
                    let mut c = std::mem::zeroed();
                    if screen && xyb {
                        // I pixel sono in uno spazio interno: portarli in sRGB non costa nulla in più.
                        JxlColorEncodingSetToSRGB(&mut c, JxlBool((p.channels < 3) as c_int));
                        ok(JxlDecoderSetOutputColorProfile(d.dec, &c, std::ptr::null(), 0))?;
                        continue;
                    }
                    let mut from = JxlColorProfileTarget::ORIGINAL;
                    if xyb && JxlDecoderGetColorAsEncodedProfile(d.dec, from, &mut c) != JxlDecoderStatus::SUCCESS {
                        // Un profilo che libjxl non riduce a una formula: senza chiedere altro i pixel arriverebbero lineari.
                        JxlColorEncodingSetToSRGB(&mut c, JxlBool((p.channels < 3) as c_int));
                        ok(JxlDecoderSetOutputColorProfile(d.dec, &c, std::ptr::null(), 0))?;
                        from = JxlColorProfileTarget::DATA;
                    }
                    let mut n = 0;
                    ok(JxlDecoderGetICCProfileSize(d.dec, from, &mut n))?;
                    let mut icc = vec![0u8; n];
                    ok(JxlDecoderGetColorAsICCProfile(d.dec, from, icc.as_mut_ptr(), n))?;
                    p.icc = Some(icc);
                }
                JxlDecoderStatus::NEED_IMAGE_OUT_BUFFER => {
                    let format = pixel_format(p.channels, p.deep);
                    let mut n = 0;
                    ok(JxlDecoderImageOutBufferSize(d.dec, &format, &mut n))?;
                    p.data = vec![0; n];
                    ok(JxlDecoderSetImageOutBuffer(d.dec, &format, p.data.as_mut_ptr() as *mut c_void, n))?;
                }
                JxlDecoderStatus(FRAME_PROGRESSION)
                    if p.width.max(p.height) / 8 >= side && JxlDecoderFlushImage(d.dec) == JxlDecoderStatus::SUCCESS =>
                {
                    return Ok(p);
                }
                JxlDecoderStatus::FULL_IMAGE => return Ok(p),
                JxlDecoderStatus::SUCCESS => bail!("il file JXL non contiene immagini"),
                _ => {}
            }
        }
    }
}

type Block = Option<Vec<u8>>;

/// Blocco EXIF (TIFF) e XMP, senza leggere l'immagine.
pub fn metadata(path: &Path) -> Result<(Block, Block)> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let (mut exif, mut xmp) = (None, None);
    let mut head = [0u8; 16];
    f.read_exact(&mut head[..12])?;
    if &head[4..8] != b"JXL " {
        // Solo il flusso compresso, senza contenitore: non ci sono metadati.
        return Ok((None, None));
    }
    let mut pos = 0u64;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos))?;
        f.read_exact(&mut head[..8])?;
        let mut kind: [u8; 4] = head[4..8].try_into().unwrap();
        let (size, skip) = match u32::from_be_bytes(head[..4].try_into().unwrap()) {
            0 => (len - pos, 8),
            1 => {
                f.read_exact(&mut head[8..])?;
                (u64::from_be_bytes(head[8..].try_into().unwrap()), 16)
            }
            n => (n as u64, 8),
        };
        let end = pos.checked_add(size).filter(|e| size >= skip && *e <= len).context("file JXL danneggiato")?;
        let mut body = size - skip;
        let packed = &kind == b"brob" && body >= 4;
        if packed {
            f.read_exact(&mut kind)?;
            body -= 4;
        }
        if (&kind == b"Exif" || &kind == b"xml ") && body < 64 << 20 {
            let mut b = vec![0; body as usize];
            f.read_exact(&mut b)?;
            if packed {
                b = unbrotli(&b)?;
            }
            if &kind == b"Exif" {
                let offset = b.get(..4).map_or(0, |o| u32::from_be_bytes(o.try_into().unwrap()) as usize);
                exif = exif.or_else(|| b.get(4 + offset..).map(<[u8]>::to_vec));
            } else {
                xmp = xmp.or(Some(b));
            }
        }
        pos = end;
    }
    Ok((exif, xmp))
}

fn unbrotli(data: &[u8]) -> Result<Vec<u8>> {
    let mut n = data.len() * 4 + 4096;
    while n < 256 << 20 {
        let mut out = vec![0u8; n];
        let mut len = n;
        // SAFETY: `len` è la dimensione di `out`, che la funzione non supera.
        if unsafe { BrotliDecoderDecompress(data.len(), data.as_ptr(), &mut len, out.as_mut_ptr()) } == 1 {
            out.truncate(len);
            return Ok(out);
        }
        n *= 4;
    }
    bail!("metadati JXL danneggiati")
}
