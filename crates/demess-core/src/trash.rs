//! Cestino di sistema. Un file che non può andare nel Cestino resta dov'è: non viene mai
//! eliminato in modo definitivo.

use std::path::{Path, PathBuf};

/// Esito per ogni file: dove si trova ora nel Cestino, se il sistema lo dice, oppure l'errore.
pub type Outcome = Result<Option<PathBuf>, String>;

#[cfg(windows)]
pub fn send(paths: &[PathBuf]) -> Vec<Outcome> {
    let paths = paths.to_vec();
    let n = paths.len();
    // Le operazioni della shell vogliono un thread tutto loro, inizializzato in modo STA.
    std::thread::spawn(move || shell::send(&paths))
        .join()
        .unwrap_or_else(|_| vec![Err("il Cestino di Windows non risponde".into()); n])
}

#[cfg(windows)]
mod shell {
    use super::{Outcome, PathBuf};
    use std::cell::RefCell;
    use std::os::windows::ffi::OsStrExt;
    use std::rc::Rc;
    use windows::core::{implement, Ref, HRESULT, PCWSTR};
    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;

    /// Riceve gli avvisi della shell per un solo file.
    #[implement(IFileOperationProgressSink)]
    struct Sink {
        result: Rc<RefCell<Option<Outcome>>>,
    }

    #[allow(non_snake_case)]
    impl IFileOperationProgressSink_Impl for Sink_Impl {
        fn StartOperations(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> windows::core::Result<()> {
            // Dischi di rete, chiavette, file troppo grandi: Windows eliminerebbe per sempre. Meglio fermarsi.
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                *self.result.borrow_mut() = Some(Err("su questo disco il Cestino non è disponibile, il file resta dov'è".into()));
                return Err(E_ABORT.into());
            }
            Ok(())
        }
        fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, hr: HRESULT, created: Ref<IShellItem>) -> windows::core::Result<()> {
            let mut r = self.result.borrow_mut();
            if r.is_none() {
                *r = Some(if hr.is_err() {
                    Err(hr.message())
                } else {
                    // SAFETY: la stringa restituita dalla shell viene letta e poi liberata.
                    Ok(created.as_ref().and_then(|c| unsafe {
                        let p = c.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                        let s = p.to_string().ok();
                        CoTaskMemFree(Some(p.0 as *const _));
                        s.map(PathBuf::from)
                    }))
                });
            }
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
    }

    pub fn send(paths: &[PathBuf]) -> Vec<Outcome> {
        // SAFETY: COM è inizializzato su questo thread e chiuso solo dopo aver rilasciato tutti gli oggetti.
        unsafe {
            if let Err(e) = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok() {
                return vec![Err(e.message()); paths.len()];
            }
            // Quando un file non può andare nel Cestino la shell abbandona anche quelli in coda
            // dopo di lui: si riprova con i rimasti finché qualcosa si muove.
            let mut out: Vec<Option<Outcome>> = vec![None; paths.len()];
            loop {
                let left: Vec<usize> = (0..paths.len()).filter(|i| out[*i].is_none()).collect();
                if left.is_empty() {
                    break;
                }
                let batch: Vec<PathBuf> = left.iter().map(|i| paths[*i].clone()).collect();
                match pass(&batch) {
                    Ok(r) if r.iter().any(Option::is_some) => left.iter().zip(r).for_each(|(i, r)| out[*i] = r),
                    Ok(_) => left.iter().for_each(|i| out[*i] = Some(Err("operazione interrotta da Windows".into()))),
                    Err(e) => left.iter().for_each(|i| out[*i] = Some(Err(e.message()))),
                }
            }
            CoUninitialize();
            out.into_iter().flatten().collect()
        }
    }

    /// Un giro della shell. `None` per i file a cui non è arrivata.
    unsafe fn pass(paths: &[PathBuf]) -> windows::core::Result<Vec<Option<Outcome>>> {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOFX_RECYCLEONDELETE)?;
        let mut results = vec![];
        for p in paths {
            let result = Rc::new(RefCell::new(None));
            let sink: IFileOperationProgressSink = Sink { result: result.clone() }.into();
            let wide: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
            let queued = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
                .and_then(|item| op.DeleteItem(&item, &sink));
            if let Err(e) = queued {
                *result.borrow_mut() = Some(Err(e.message()));
            }
            results.push(result);
        }
        // L'esito di ogni file arriva dagli avvisi; qui un errore dice solo che il giro si è interrotto.
        let _ = op.PerformOperations();
        Ok(results
            .into_iter()
            .zip(paths)
            .map(|(r, p)| r.borrow_mut().take().or_else(|| (!p.exists()).then_some(Ok(None))))
            .collect())
    }
}

/// Cestino secondo le specifiche freedesktop, usato per sviluppare e provare fuori da Windows.
#[cfg(not(windows))]
pub fn send(paths: &[PathBuf]) -> Vec<Outcome> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    paths
        .iter()
        .map(|p| {
            let trash = base.as_ref().ok_or("nessun Cestino")?.join("Trash");
            let (files, info) = (trash.join("files"), trash.join("info"));
            std::fs::create_dir_all(&files).and_then(|_| std::fs::create_dir_all(&info)).map_err(|e| e.to_string())?;
            let name = p.file_name().ok_or("nome non valido")?.to_string_lossy().to_string();
            for n in 0.. {
                let unique = if n == 0 { name.clone() } else { format!("{n}-{name}") };
                match crate::fsx::rename_new(p, &files.join(&unique)) {
                    Ok(()) => {
                        let text = format!("[Trash Info]\nPath={}\n", p.display());
                        let _ = std::fs::write(info.join(format!("{unique}.trashinfo")), text);
                        return Ok(Some(files.join(unique)));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e.to_string()),
                }
            }
            unreachable!()
        })
        .collect()
}

/// Riporta un file dal Cestino al suo posto, senza sovrascrivere nulla.
pub fn restore(trashed: &Path, original: &Path) -> std::io::Result<()> {
    if let Some(dir) = original.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::fsx::rename_new(trashed, original)?;
    // La scheda che descrive il file nel Cestino ora non serve più.
    let name = trashed.file_name().unwrap_or_default().to_string_lossy();
    let card = if cfg!(windows) {
        name.strip_prefix("$R").map(|r| trashed.with_file_name(format!("$I{r}")))
    } else {
        trashed.parent().and_then(Path::parent).map(|t| t.join("info").join(format!("{name}.trashinfo")))
    };
    if let Some(c) = card {
        let _ = std::fs::remove_file(c);
    }
    Ok(())
}
