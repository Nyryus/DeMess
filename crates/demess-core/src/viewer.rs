//! Apre le foto fuori da DeMess: nel visualizzatore predefinito di Windows o in un programma scelto.

use crate::library::FileRec;
use crate::meta::DateSource;
use crate::names;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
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

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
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

impl Sort {
    /// Windows ordina per la data dentro la foto e, se manca, per quella del file; DeMess usa anche
    /// quella nel nome. Dove l'ordine per nome somiglia di più a quello di DeMess, conviene quello.
    pub fn for_windows(self, mut album: Vec<FileRec>) -> Self {
        if self.by != SortBy::Date {
            return self;
        }
        album.retain(|f| f.meta.taken.is_some());
        album.sort_by_key(|f| f.meta.taken);
        // Quante volte, seguendo l'ordine di DeMess, l'altro ordine torna indietro.
        let backwards = |cmp: &dyn Fn(&FileRec, &FileRec) -> Ordering| {
            let different = album.windows(2).filter(|w| w[0].meta.taken != w[1].meta.taken);
            different.filter(|w| cmp(&w[0], &w[1]) == Ordering::Greater).count()
        };
        let date = |f: &FileRec| match f.meta.date_source {
            Some(DateSource::Exif | DateSource::Video) => f.meta.taken,
            _ => names::utc_to_local_ts(f.mtime / 1000),
        };
        let by_date = backwards(&|a, b| date(a).cmp(&date(b)));
        let by_name = backwards(&|a, b| natural(&a.name, &b.name));
        Self { by: if by_name < by_date { SortBy::Name } else { SortBy::Date }, ..self }
    }
}

/// Confronta i nomi come Esplora file: `IMG_2` viene prima di `IMG_10`.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let (Some(&x), Some(&y)) = (a.peek(), b.peek()) else {
            return a.peek().is_some().cmp(&b.peek().is_some());
        };
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let number = |it: &mut std::iter::Peekable<std::str::Chars>| {
                let mut n = String::new();
                while let Some(c) = it.next_if(char::is_ascii_digit) {
                    if c != '0' || !n.is_empty() {
                        n.push(c);
                    }
                }
                (n.len(), n)
            };
            number(&mut a).cmp(&number(&mut b))
        } else {
            a.next();
            b.next();
            x.to_lowercase().cmp(y.to_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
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

/// Si può aprire una foto direttamente nell'editor di Microsoft Foto?
pub fn can_edit() -> bool {
    system::can_edit()
}

/// Apre un file nell'editor di Microsoft Foto, che salvando lo sovrascrive: va passata una copia.
pub fn edit(file: &Path) -> Result<(), String> {
    system::edit(file)
}

/// Con questo indirizzo Microsoft Foto apre una foto e lascia scorrere le altre in ordine di nome.
#[cfg(any(windows, test))]
const PHOTOS_VIEW: &str = "ms-photos:viewer?fileName=";
/// Con questo la apre nell'editor. Non è documentato: lo usa Foto stessa per la voce di Esplora file.
#[cfg(any(windows, test))]
const PHOTOS_EDIT: &str = "ms-photos:imageedit?FilePaths=";

#[cfg(any(windows, test))]
fn photos_uri(action: &str, file: &str) -> String {
    use std::fmt::Write;
    let mut uri = String::from(action);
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
    use super::{photos_uri, Path, Sort, SortBy, PHOTOS_EDIT, PHOTOS_VIEW};
    use crate::folder_view;
    use windows::core::{h, w, Result, HSTRING, PCWSTR, PWSTR};
    use windows::Foundation::Uri;
    use windows::Storage::Search::{CommonFileQuery, QueryOptions, SortEntry, StorageFileQueryResult};
    use windows::Storage::{StorageFile, StorageFolder};
    use windows::System::{LaunchQuerySupportStatus, LaunchQuerySupportType, Launcher, LauncherOptions};
    use windows::Win32::UI::Shell::{AssocQueryStringW, ShellExecuteW, ASSOCF_NONE, ASSOCSTR_APPID};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    pub fn open(file: &Path, sort: Sort) -> std::result::Result<(), String> {
        // Microsoft Foto ignora l'elenco delle foto vicine, ma segue l'ordine della cartella da cui
        // viene aperta. Se non riesce c'è il suo indirizzo, che scorre per nome. L'indirizzo apre
        // sempre Foto: si usa solo se è il predefinito.
        let is_photos = default_app(file).is_some_and(|id| id.starts_with("Microsoft.Windows.Photos_"));
        if is_photos && folder_view::open(file, property(sort.by), sort.desc).is_ok() {
            return Ok(());
        }
        if is_photos && file.to_str().is_some_and(|f| execute(HSTRING::from(photos_uri(PHOTOS_VIEW, f)))) {
            return Ok(());
        }
        // Gli altri programmi del Microsoft Store possono invece usare l'elenco.
        if launch(file, sort).unwrap_or(false) || execute(HSTRING::from(file)) {
            return Ok(());
        }
        Err("Windows non ha un programma per aprire questo file".into())
    }

    pub fn can_edit() -> bool {
        let ask = || -> Result<bool> {
            let uri = Uri::CreateUri(&HSTRING::from(PHOTOS_EDIT))?;
            let photos = h!("Microsoft.Windows.Photos_8wekyb3d8bbwe");
            let answer = Launcher::QueryUriSupportWithPackageFamilyNameAsync(&uri, LaunchQuerySupportType::Uri, photos)?.join()?;
            Ok(answer == LaunchQuerySupportStatus::Available)
        };
        ask().unwrap_or(false)
    }

    pub fn edit(file: &Path) -> std::result::Result<(), String> {
        if file.to_str().is_some_and(|f| execute(HSTRING::from(photos_uri(PHOTOS_EDIT, f)))) {
            return Ok(());
        }
        Err("Microsoft Foto non si è aperta".into())
    }

    fn property(by: SortBy) -> PCWSTR {
        match by {
            SortBy::Date => w!("System.ItemDate"),
            SortBy::Name => w!("System.ItemNameDisplay"),
            SortBy::Size => w!("System.Size"),
        }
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
            // SAFETY: è una costante terminata da zero.
            PropertyName: unsafe { property(sort.by).to_hstring() },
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

    pub fn can_edit() -> bool {
        false
    }

    pub fn edit(_: &Path) -> Result<(), String> {
        Err("Microsoft Foto c'è solo su Windows".into())
    }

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
    fn names_compare_like_explorer() {
        let mut v = ["IMG_10.jpg", "img_2.jpg", "IMG_002b.jpg", "a.jpg", "IMG_1.jpg", "IMG_1.jpg.png"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["a.jpg", "IMG_1.jpg", "IMG_1.jpg.png", "img_2.jpg", "IMG_002b.jpg", "IMG_10.jpg"]);
    }

    #[test]
    fn date_order_uses_names_when_windows_would_get_dates_wrong() {
        let day = 86_400;
        let file = |name: &str, taken: i64, source, mtime: i64| FileRec {
            id: 0,
            rel: name.into(),
            album: String::new(),
            name: name.into(),
            size: 1,
            mtime: mtime * day * 1000,
            hash: String::new(),
            meta: crate::meta::Meta { taken: Some(taken * day), date_source: Some(source), ..Default::default() },
        };
        let date = Sort { by: SortBy::Date, desc: true };
        let pick = |v: Vec<FileRec>| date.for_windows(v).by;
        // WhatsApp copiate in un altro ordine: la data vera è solo nel nome.
        let chat = |n, taken, mtime| file(n, taken, DateSource::FileName, mtime);
        assert_eq!(pick(vec![chat("IMG-20240101-WA1.jpg", 1, 9), chat("IMG-20240102-WA0.jpg", 2, 8), chat("IMG-20240103-WA0.jpg", 3, 7)]), SortBy::Name);
        // Due fotocamere: i nomi non dicono l'ordine, i metadati sì.
        let exif = |n, taken| file(n, taken, DateSource::Exif, 0);
        assert_eq!(pick(vec![exif("Z1.jpg", 1), exif("A1.jpg", 2), exif("Z2.jpg", 3)]), SortBy::Date);
        assert_eq!(pick(vec![]), SortBy::Date);
        assert_eq!(Sort { by: SortBy::Size, desc: false }.for_windows(vec![]).by, SortBy::Size);
    }

    #[test]
    fn photos_address_is_fully_encoded() {
        assert_eq!(
            photos_uri(PHOTOS_VIEW, r"C:\Foto\Àlbum #1 & 100%\IMG_2.jpg"),
            "ms-photos:viewer?fileName=C%3A%5CFoto%5C%C3%80lbum%20%231%20%26%20100%25%5CIMG_2.jpg"
        );
        assert_eq!(photos_uri(PHOTOS_EDIT, r"C:\a b.jpg"), "ms-photos:imageedit?FilePaths=C%3A%5Ca%20b.jpg");
    }

    /// Sulle macchine di prova Foto può non esserci: conta che la domanda abbia risposta.
    #[cfg(windows)]
    #[test]
    fn asking_for_the_editor_never_fails() {
        println!("editor di Foto: {}", can_edit());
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
        let ordered = crate::folder_view::open(&file, windows::core::w!("System.Size"), true);
        std::thread::sleep(std::time::Duration::from_secs(2));
        let _ = std::process::Command::new("taskkill").args(["/f", "/im", "notepad.exe"]).output();
        assert!(opened.unwrap());
        ordered.unwrap();
    }
}
