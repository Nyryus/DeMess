//! Apre le foto fuori da DeMess: nel visualizzatore predefinito di Windows o in un programma scelto.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Viewer {
    /// La finestra interna di DeMess.
    #[default]
    Internal,
    /// Il programma che Windows associa a quel tipo di file.
    System,
    App { path: PathBuf },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    Date,
    Name,
    Size,
}

/// Ordine con cui il visualizzatore deve scorrere le foto vicine.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Sort {
    pub by: SortBy,
    pub desc: bool,
}

pub fn open(viewer: &Viewer, file: &Path, sort: Sort) -> Result<(), String> {
    if !file.is_file() {
        return Err("il file non c'è più: aggiorna la cartella".into());
    }
    match viewer {
        Viewer::App { path } => {
            std::process::Command::new(path).arg(file).spawn().map(|_| ()).map_err(|e| format!("{}: {e}", path.display()))
        }
        _ => system::open(file, sort),
    }
}

/// Indirizzo con cui Microsoft Foto apre una foto e lascia scorrere le altre della cartella.
#[cfg(any(windows, test))]
fn photos_uri(file: &str) -> String {
    use std::fmt::Write;
    let mut uri = String::from("ms-photos:viewer?fileName=");
    for b in file.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            uri.push(b as char);
        } else {
            let _ = write!(uri, "%{b:02X}");
        }
    }
    uri
}

#[cfg(windows)]
mod system {
    use super::{photos_uri, Path, Sort, SortBy};
    use windows::core::{h, w, Result, HSTRING, PCWSTR, PWSTR};
    use windows::Storage::Search::{CommonFileQuery, QueryOptions, SortEntry, StorageFileQueryResult};
    use windows::Storage::{StorageFile, StorageFolder};
    use windows::System::{Launcher, LauncherOptions};
    use windows::Win32::UI::Shell::{AssocQueryStringW, ShellExecuteW, ASSOCF_NONE, ASSOCSTR_APPID};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    pub fn open(file: &Path, sort: Sort) -> std::result::Result<(), String> {
        // Microsoft Foto ignora l'elenco delle foto vicine, ma aperta con il suo indirizzo le scorre
        // da sola, in ordine di nome. L'indirizzo apre sempre Foto: si usa solo se è il predefinito.
        let is_photos = default_app(file).is_some_and(|id| id.starts_with("Microsoft.Windows.Photos_"));
        if is_photos && file.to_str().is_some_and(|f| execute(HSTRING::from(photos_uri(f)))) {
            return Ok(());
        }
        // Gli altri programmi del Microsoft Store possono invece usare l'elenco.
        if launch(file, sort).unwrap_or(false) || execute(HSTRING::from(file)) {
            return Ok(());
        }
        Err("Windows non ha un programma per aprire questo file".into())
    }

    fn execute(what: HSTRING) -> bool {
        // SAFETY: la stringa è terminata da zero e vive fino al ritorno della chiamata.
        let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(what.as_ptr()), None, None, SW_SHOWNORMAL) };
        // Per convenzione i valori fino a 32 sono errori.
        r.0 as usize > 32
    }

    /// Identificativo dell'app predefinita per quel tipo di file, se è del Microsoft Store.
    pub fn default_app(file: &Path) -> Option<String> {
        let ext = HSTRING::from(format!(".{}", file.extension()?.to_str()?));
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        // SAFETY: `len` è la capienza di `buf`; Windows scrive al massimo quella e la aggiorna.
        unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_APPID, &ext, PCWSTR::null(), Some(PWSTR(buf.as_mut_ptr())), &mut len) }.ok().ok()?;
        String::from_utf16(buf.get(..(len as usize).checked_sub(1)?)?).ok()
    }

    pub fn launch(file: &Path, sort: Sort) -> Result<bool> {
        let item = StorageFile::GetFileFromPathAsync(&HSTRING::from(file))?.join()?;
        let options = LauncherOptions::new()?;
        if let Some(query) = file.parent().and_then(|d| neighbours(d, sort).ok()) {
            options.SetNeighboringFilesQuery(&query)?;
        }
        Launcher::LaunchFileWithOptionsAsync(&item, &options)?.join()
    }

    pub fn neighbours(dir: &Path, sort: Sort) -> Result<StorageFileQueryResult> {
        let folder = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(dir))?.join()?;
        let options = QueryOptions::new()?;
        let order = options.SortOrder()?;
        order.Clear()?;
        order.Append(&SortEntry {
            PropertyName: match sort.by {
                SortBy::Date => h!("System.ItemDate"),
                SortBy::Name => h!("System.ItemNameDisplay"),
                SortBy::Size => h!("System.Size"),
            }
            .clone(),
            AscendingOrder: !sort.desc,
        })?;
        if folder.AreQueryOptionsSupported(&options)? {
            folder.CreateFileQueryWithOptions(&options)
        } else {
            folder.CreateFileQuery(CommonFileQuery::DefaultQuery)
        }
    }
}

#[cfg(not(windows))]
mod system {
    use super::{Path, Sort, SortBy};

    pub fn open(file: &Path, sort: Sort) -> Result<(), String> {
        // Qui non c'è modo di passare le foto vicine: l'ordine serve solo su Windows.
        let _ = (matches!(sort.by, SortBy::Date | SortBy::Name | SortBy::Size), sort.desc);
        std::process::Command::new("xdg-open").arg(file).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_format_is_stable() {
        let app = Viewer::App { path: "C:/Programmi/iview.exe".into() };
        for (v, json) in [
            (Viewer::Internal, r#"{"mode":"internal"}"#),
            (Viewer::System, r#"{"mode":"system"}"#),
            (app, r#"{"mode":"app","path":"C:/Programmi/iview.exe"}"#),
        ] {
            assert_eq!(serde_json::to_string(&v).unwrap(), json);
            assert_eq!(serde_json::from_str::<Viewer>(json).unwrap(), v);
        }
    }

    #[test]
    fn missing_file_or_program_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.jpg");
        let sort = Sort { by: SortBy::Name, desc: false };
        assert!(open(&Viewer::System, &file, sort).is_err());
        std::fs::write(&file, "x").unwrap();
        assert!(open(&Viewer::App { path: d.path().join("manca.exe") }, &file, sort).is_err());
    }

    #[test]
    fn photos_address_is_fully_encoded() {
        assert_eq!(
            photos_uri(r"C:\Foto\Àlbum #1 & 100%\IMG_2.jpg"),
            "ms-photos:viewer?fileName=C%3A%5CFoto%5C%C3%80lbum%20%231%20%26%20100%25%5CIMG_2.jpg"
        );
    }

    #[cfg(windows)]
    #[test]
    fn default_app_of_unknown_types_is_none() {
        assert_eq!(system::default_app(Path::new("a.demess-sconosciuto")), None);
        assert_eq!(system::default_app(Path::new("senza-estensione")), None);
    }

    #[cfg(windows)]
    #[test]
    fn neighbours_follow_the_chosen_order() {
        let d = tempfile::tempdir().unwrap();
        for (name, size) in [("IMG_10.jpg", 5), ("IMG_2.jpg", 9), ("IMG_1.jpg", 7)] {
            std::fs::write(d.path().join(name), vec![0u8; size]).unwrap();
        }
        // Le foto delle sottocartelle sono di altri album.
        std::fs::create_dir(d.path().join("Altro")).unwrap();
        std::fs::write(d.path().join("Altro/IMG_3.jpg"), "x").unwrap();
        let list = |by, desc| -> Vec<String> {
            let files = system::neighbours(d.path(), Sort { by, desc }).unwrap();
            let files = files.GetFilesAsyncDefaultStartAndCount().unwrap().join().unwrap();
            files.into_iter().map(|f| f.Name().unwrap().to_string()).collect()
        };
        assert_eq!(list(SortBy::Name, false), ["IMG_1.jpg", "IMG_2.jpg", "IMG_10.jpg"]);
        assert_eq!(list(SortBy::Name, true), ["IMG_10.jpg", "IMG_2.jpg", "IMG_1.jpg"]);
        assert_eq!(list(SortBy::Size, false), ["IMG_10.jpg", "IMG_1.jpg", "IMG_2.jpg"]);
        assert_eq!(list(SortBy::Date, false).len(), 3);
    }

    /// Apre davvero un programma, quindi gira solo sulle macchine di prova.
    #[cfg(windows)]
    #[test]
    fn windows_accepts_the_file_with_its_neighbours() {
        if std::env::var_os("CI").is_none() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("nota.txt");
        std::fs::write(&file, "prova").unwrap();
        let opened = system::launch(&file, Sort { by: SortBy::Name, desc: false });
        std::thread::sleep(std::time::Duration::from_secs(2));
        let _ = std::process::Command::new("taskkill").args(["/f", "/im", "notepad.exe"]).output();
        assert!(opened.unwrap());
    }
}
