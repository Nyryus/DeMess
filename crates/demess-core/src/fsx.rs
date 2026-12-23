//! Operazioni su file che non sovrascrivono mai nulla.

use anyhow::{bail, Context, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const SAMPLE: u64 = 64 * 1024;
/// Prefisso dei file ancora in copia: la scansione li ignora.
pub const TEMP_PREFIX: &str = ".demess-tmp-";

/// Impronta veloce: dimensione, inizio e fine del file. Riconosce una foto anche
/// dopo uno spostamento, ma non basta per dichiarare due file identici.
pub fn quick_hash(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let mut h = blake3::Hasher::new();
    h.update(&size.to_le_bytes());
    let mut buf = Vec::with_capacity(SAMPLE as usize);
    (&mut f).take(SAMPLE).read_to_end(&mut buf)?;
    h.update(&buf);
    if size > SAMPLE {
        f.seek(SeekFrom::Start((size - SAMPLE).max(SAMPLE)))?;
        buf.clear();
        f.read_to_end(&mut buf)?;
        h.update(&buf);
    }
    Ok(h.finalize().to_hex()[..32].to_string())
}

pub fn full_hash(path: &Path) -> io::Result<blake3::Hash> {
    let mut h = blake3::Hasher::new();
    h.update_reader(File::open(path)?)?;
    Ok(h.finalize())
}

/// Copia `src` in `dst` passando da un file temporaneo, poi rilegge la copia e la confronta.
/// Restituisce l'hash del contenuto.
pub fn copy_verified(src: &Path, dst: &Path) -> Result<String> {
    let dir = dst.parent().context("destinazione senza cartella")?;
    let name = dst.file_name().context("destinazione senza nome")?;
    let mut tmp_name = std::ffi::OsString::from(TEMP_PREFIX);
    tmp_name.push(name);
    let tmp = dir.join(tmp_name);
    let result = (|| {
        let mut input = File::open(src)?;
        let modified = input.metadata()?.modified()?;
        let mut out = OpenOptions::new().write(true).create(true).truncate(true).open(&tmp)?;
        let mut h = blake3::Hasher::new();
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            out.write_all(&buf[..n])?;
        }
        out.set_modified(modified)?;
        out.sync_all()?;
        drop(out);
        let hash = h.finalize();
        if full_hash(&tmp)? != hash {
            bail!("la copia non coincide con l'originale");
        }
        rename_new(&tmp, dst)?;
        Ok(hash.to_hex().to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Scrive un file nuovo passando da uno temporaneo, che viene riletto, confrontato e fatto controllare
/// da `check` prima di prendere il nome definitivo.
pub fn write_verified(dst: &Path, data: &[u8], modified: SystemTime, check: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let dir = dst.parent().context("destinazione senza cartella")?;
    // L'estensione resta quella vera: chi controlla il file riconosce il formato da lì.
    let mut tmp_name = std::ffi::OsString::from(TEMP_PREFIX);
    tmp_name.push(dst.file_name().context("destinazione senza nome")?);
    let tmp = dir.join(tmp_name);
    let result = (|| {
        let mut out = OpenOptions::new().write(true).create(true).truncate(true).open(&tmp)?;
        out.write_all(data)?;
        out.set_modified(modified)?;
        out.sync_all()?;
        drop(out);
        if full_hash(&tmp)? != blake3::hash(data) {
            bail!("il file scritto non coincide con quello preparato");
        }
        check(&tmp)?;
        rename_new(&tmp, dst)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Rinomina senza mai sostituire un file esistente. Fallisce tra dischi diversi.
#[cfg(windows)]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
    let wide = |p: &Path| -> io::Result<Vec<u16>> {
        Ok(verbatim(p)?.as_os_str().encode_wide().chain(Some(0)).collect())
    };
    let (a, b) = (wide(from)?, wide(to)?);
    // SAFETY: entrambe le stringhe terminano con zero e vivono per tutta la chiamata.
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVEFILE_WRITE_THROUGH) }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
}

/// Forma `\\?\` del percorso, che supera il limite dei 260 caratteri.
#[cfg(windows)]
fn verbatim(p: &Path) -> io::Result<PathBuf> {
    let abs = std::path::absolute(p)?;
    let s = abs.to_string_lossy();
    Ok(if s.starts_with(r"\\?\") {
        abs
    } else if let Some(unc) = s.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{unc}"))
    } else {
        PathBuf::from(format!(r"\\?\{s}"))
    })
}

#[cfg(target_os = "linux")]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (a, b) = (c(from)?, c(to)?);
    // SAFETY: entrambe le stringhe terminano con zero e vivono per tutta la chiamata.
    let r = unsafe {
        libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE)
    };
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// Vero se i due percorsi, entrambi esistenti, stanno sullo stesso disco.
#[cfg(windows)]
pub fn same_volume(a: &Path, b: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetVolumePathNameW;
    let vol = |p: &Path| -> Option<Vec<u16>> {
        let w: Vec<u16> = std::path::absolute(p).ok()?.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut buf = vec![0u16; w.len().max(260) + 1];
        // SAFETY: `w` termina con zero e `buf` porta con sé la propria lunghezza.
        unsafe { GetVolumePathNameW(PCWSTR(w.as_ptr()), &mut buf) }.ok()?;
        let end = buf.iter().position(|c| *c == 0)?;
        buf.truncate(end);
        Some(String::from_utf16_lossy(&buf).to_lowercase().encode_utf16().collect())
    };
    matches!((vol(a), vol(b)), (Some(x), Some(y)) if x == y)
}

#[cfg(unix)]
pub fn same_volume(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    matches!((fs::metadata(a), fs::metadata(b)), (Ok(x), Ok(y)) if x.dev() == y.dev())
}

/// File di OneDrive e simili non ancora scaricati: leggerli li scaricherebbe tutti.
#[cfg(windows)]
pub fn is_cloud_only(md: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    md.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

#[cfg(not(windows))]
pub fn is_cloud_only(_: &fs::Metadata) -> bool {
    false
}

/// Controlla un nome di album come `Viaggi/2023-05 Camogli` secondo le regole di Windows.
pub fn check_album_name(album: &str) -> Result<()> {
    if album.is_empty() {
        bail!("il nome dell'album è vuoto");
    }
    for part in album.split('/') {
        if part.trim().is_empty() {
            bail!("una parte del nome è vuota");
        }
        if part.starts_with('.') || part.starts_with('$') {
            bail!("il nome non può iniziare con «{}»", &part[..1]);
        }
        if part.ends_with('.') || part.ends_with(' ') || part.starts_with(' ') {
            bail!("il nome non può iniziare o finire con uno spazio, né finire con un punto");
        }
        if let Some(c) = part.chars().find(|c| r#"\:*?"<>|"#.contains(*c) || c.is_control()) {
            bail!("il carattere «{c}» non è ammesso nei nomi delle cartelle");
        }
        let stem = part.split('.').next().unwrap_or("").trim_end().to_uppercase();
        let numbered = |p: &str| {
            stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.chars().all(|c| ('1'..='9').contains(&c)))
        };
        if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
            bail!("«{part}» è un nome riservato di Windows");
        }
        if part.chars().count() > 120 {
            bail!("il nome è troppo lungo");
        }
    }
    Ok(())
}

/// Sostituisce i caratteri vietati, per usare un testo qualsiasi come nome di cartella.
pub fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { '-' } else { c })
        .take(100)
        .collect();
    s.trim_matches(|c: char| c == ' ' || c == '.').to_string()
}

pub fn album_dir(root: &Path, album: &str) -> PathBuf {
    album.split('/').filter(|p| !p.is_empty()).fold(root.to_path_buf(), |p, s| p.join(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        assert!(rename_new(&a, &b).is_err());
        assert_eq!(fs::read_to_string(&b).unwrap(), "b");
        assert_eq!(fs::read_to_string(&a).unwrap(), "a");
    }

    #[test]
    fn copy_keeps_content_and_date_and_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a.jpg"), d.path().join("b.jpg"));
        fs::write(&a, vec![7u8; 3_000_000]).unwrap();
        let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
        File::options().write(true).open(&a).unwrap().set_modified(t).unwrap();
        copy_verified(&a, &b).unwrap();
        assert_eq!(fs::read(&a).unwrap(), fs::read(&b).unwrap());
        assert_eq!(fs::metadata(&b).unwrap().modified().unwrap(), t);
        fs::write(&a, "altro").unwrap();
        assert!(copy_verified(&a, &b).is_err());
        assert_eq!(fs::metadata(&b).unwrap().len(), 3_000_000);
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 2, "nessun file temporaneo rimasto");
    }

    #[test]
    fn album_names() {
        for ok in ["2023-05 Camogli", "Viaggi/Perù", "Conero", "COM10", "Anna & Luca"] {
            assert!(check_album_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "a/", "../x", "a:b", "con", "NUL.txt", "LPT1", "x.", " x", "a\\b"] {
            assert!(check_album_name(bad).is_err(), "{bad}");
        }
        assert_eq!(sanitize("Roma: 1/2?"), "Roma- 1-2-");
    }

    #[test]
    fn quick_hash_sees_both_ends() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vec![1u8; 300_000];
        let p = |n: &str| d.path().join(n);
        fs::write(p("a"), &v).unwrap();
        fs::write(p("b"), &v).unwrap();
        v[299_999] = 2;
        fs::write(p("c"), &v).unwrap();
        assert_eq!(quick_hash(&p("a")).unwrap(), quick_hash(&p("b")).unwrap());
        assert_ne!(quick_hash(&p("a")).unwrap(), quick_hash(&p("c")).unwrap());
    }
}
