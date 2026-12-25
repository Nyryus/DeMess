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
    use windows::core::Result;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::SHOpenFolderAndSelectItems;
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

    /// La richiesta che Windows offre ai programmi: il risultato dice se è andata, `explorer.exe` no.
    fn ask_shell(file: &Path) -> Result<()> {
        // SAFETY: COM vale per tutto il thread; l'elenco è liberato prima di chiuderlo.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
            // La finestra è di un altro programma, che senza permesso resterebbe dietro a DeMess.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let shown = Pidl::of(file).and_then(|item| SHOpenFolderAndSelectItems(item.0, None, 0));
            CoUninitialize();
            shown
        }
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
        let dir = d.path().join("2023-05 Città, à mare");
        std::fs::create_dir(&dir).unwrap();
        for i in 1..=60 {
            std::fs::write(dir.join(format!("IMG_{i}.jpg")), "x").unwrap();
        }
        // La seconda volta la cartella è già aperta, con un'altra foto selezionata.
        for name in ["IMG_50.jpg", "IMG_7.jpg"] {
            show(&dir.join(name)).unwrap();
            assert_eq!(selected(&dir, name), name);
        }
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
