//! Mostra una cartella, o un file già selezionato nella sua cartella, in Esplora file.

use std::path::Path;

pub fn show(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        return system::open_dir(path).map_err(|e| e.to_string());
    }
    if !path.is_file() {
        return Err("il file non c'è più: aggiorna la cartella".into());
    }
    system::select(path)
}

#[cfg(windows)]
mod system {
    use crate::folder_view::Pidl;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Duration;
    use windows::core::{Interface, Result};
    use windows::Win32::Foundation::{E_INVALIDARG, HWND};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IServiceProvider, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
        COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

    pub fn open_dir(dir: &Path) -> std::io::Result<()> {
        Command::new("explorer.exe").arg(dir).spawn().map(|_| ())
    }

    pub fn select(file: &Path) -> std::result::Result<(), String> {
        let path = PathBuf::from(file);
        // Un thread a parte, perché la chiamata vuole un apartment COM tutto suo.
        if std::thread::spawn(move || ask_shell(&path)).join().is_ok_and(|r| r.is_ok()) {
            return Ok(());
        }
        // Esplora file vuole le virgolette solo attorno al percorso.
        let arg = format!("/select,\"{}\"", file.display());
        Command::new("explorer.exe").raw_arg(arg).spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    fn ask_shell(file: &Path) -> Result<()> {
        // SAFETY: COM vale per tutto il thread; ogni oggetto è liberato prima di chiuderlo.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
            // La finestra è di un altro programma, che senza permesso resterebbe dietro a DeMess.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let shown = open_selected(file);
            CoUninitialize();
            shown
        }
    }

    /// La richiesta che Windows offre ai programmi. Risponde che è andata anche quando la finestra,
    /// appena aperta, perde la selezione perché sta ancora leggendo la cartella: va controllata.
    unsafe fn open_selected(file: &Path) -> Result<()> {
        let item = Pidl::of(file)?;
        let folder = Pidl::of(file.parent().ok_or(E_INVALIDARG)?)?;
        let folder: IShellItem = SHCreateItemFromIDList(folder.0)?;
        let before: Vec<HWND> = views(&folder).unwrap_or_default().into_iter().map(|(w, _)| w).collect();
        SHOpenFolderAndSelectItems(item.0, None, 0)?;
        // La cartella ormai è aperta: se il controllo non riesce non c'è altro da fare.
        let _ = keep_selected(&folder, &before, &item);
        Ok(())
    }

    /// Finché la selezione non regge per due controlli di fila la ripete nella finestra aperta.
    /// Non ripete l'apertura, che su Windows 11 aggiungerebbe un'altra finestra.
    unsafe fn keep_selected(folder: &IShellItem, before: &[HWND], item: &Pidl) -> Result<()> {
        let child = ILFindLastID(item.0);
        let mut held = 0;
        for _ in 0..30 {
            let mut open = views(folder)?;
            // Le altre finestre sulla stessa cartella non si toccano, se ne è nata una nuova.
            if open.iter().any(|(w, _)| !before.contains(w)) {
                open.retain(|(w, _)| !before.contains(w));
            }
            let selected = |v: &IFolderView2| v.GetSelectionState(child).is_ok_and(|s| s & SVSI_SELECT.0 as u32 != 0);
            if open.iter().any(|(_, v)| selected(v)) {
                held += 1;
                if held == 2 {
                    break;
                }
            } else if let Some((_, view)) = open.first() {
                held = 0;
                let flags = SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0 | SVSI_ENSUREVISIBLE.0 | SVSI_FOCUSED.0;
                let _ = view.cast::<IShellView>()?.SelectItem(child, flags as u32);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    /// Le viste di Esplora file aperte su quella cartella, ognuna con la sua finestra.
    unsafe fn views(folder: &IShellItem) -> Result<Vec<(HWND, IFolderView2)>> {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let view = |i: i32| -> Result<(HWND, IFolderView2)> {
            let services: IServiceProvider = windows.Item(&i.into())?.cast()?;
            let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
            let shell = browser.QueryActiveShellView()?;
            let view: IFolderView2 = shell.cast()?;
            let id = view.GetFolder::<IPersistFolder2>()?.GetCurFolder()?;
            let shown = SHCreateItemFromIDList::<IShellItem>(id);
            CoTaskMemFree(Some(id as *const _));
            let hint = SICHINT_CANONICAL.0 | SICHINT_TEST_FILESYSPATH_IF_NOT_EQUAL.0;
            if shown?.Compare(folder, hint as u32)? != 0 {
                return Err(E_INVALIDARG.into());
            }
            Ok((shell.GetWindow()?, view))
        };
        // Le finestre che non mostrano una cartella del disco non rispondono: si saltano.
        Ok((0..windows.Count()?).filter_map(|i| view(i).ok()).collect())
    }
}

#[cfg(not(windows))]
mod system {
    use std::path::Path;

    pub fn open_dir(dir: &Path) -> std::io::Result<()> {
        std::process::Command::new("xdg-open").arg(dir).spawn().map(|_| ())
    }

    pub fn select(file: &Path) -> Result<(), String> {
        open_dir(file.parent().unwrap_or(file)).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        assert!(show(&d.path().join("sparita.jpg")).is_err());
    }

    /// Apre davvero Esplora file, quindi gira solo sulle macchine di prova.
    #[cfg(windows)]
    #[test]
    fn explorer_selects_the_photo() {
        if std::env::var_os("CI").is_none() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        // In una cartella mai vista la finestra può perdere la selezione: si prova con più di una.
        for album in ["2023-05 Città, à mare", "Natale", "Compleanno"] {
            let dir = d.path().join(album);
            std::fs::create_dir(&dir).unwrap();
            for i in 1..=60 {
                std::fs::write(dir.join(format!("IMG_{i}.jpg")), "x").unwrap();
            }
            show(&dir.join("IMG_50.jpg")).unwrap();
            assert_eq!(selected(&dir, "IMG_50.jpg"), "IMG_50.jpg", "{album}");
        }
        // La cartella è già aperta, con un'altra foto selezionata.
        let dir = d.path().join("Natale");
        show(&dir.join("IMG_7.jpg")).unwrap();
        assert_eq!(selected(&dir, "IMG_7.jpg"), "IMG_7.jpg");
    }

    /// I file selezionati nelle finestre di Esplora file aperte sulla cartella, appena compare quello atteso.
    #[cfg(windows)]
    fn selected(dir: &Path, wanted: &str) -> String {
        let script = r#"
            [Console]::OutputEncoding = [Text.Encoding]::UTF8
            $leaf = Split-Path $env:DEMESS_DIR -Leaf
            foreach ($i in 1..40) {
                $names = @((New-Object -ComObject Shell.Application).Windows() |
                    Where-Object { $_.Document.Folder.Self.Path -and (Split-Path $_.Document.Folder.Self.Path -Leaf) -eq $leaf } |
                    ForEach-Object { $_.Document.SelectedItems() } | ForEach-Object { Split-Path $_.Path -Leaf })
                if (($names -join ',') -eq $env:DEMESS_WANTED) { break }
                Start-Sleep -Milliseconds 500
            }
            $names -join ','
        "#;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .env("DEMESS_DIR", dir)
            .env("DEMESS_WANTED", wanted)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}
