//! Apre un file come farebbe Esplora file da una cartella ordinata in un certo modo.
//!
//! Windows chiede alla finestra che apre il file quale cartella mostra e con quale ordine, e li passa
//! al programma: è così che Microsoft Foto scorre le foto nell'ordine giusto. DeMess non è Esplora
//! file, quindi risponde con una vista minima: una cartella, un file selezionato e una colonna di
//! ordinamento. I metodi che Windows non usa per aprire un file rispondono E_NOTIMPL.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, OnceLock};
use windows::core::{implement, w, Error, IUnknown, IUnknownImpl, Interface, Result, BOOL, GUID, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_NOTIMPL, HINSTANCE, LPARAM, POINT, PROPERTYKEY, S_FALSE, WPARAM};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CoInitializeEx, IPersist_Impl, IServiceProvider, IServiceProvider_Impl, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, TranslateMessage, MSG, PM_NOREMOVE, SW_SHOWNORMAL, WM_APP,
};

struct Job {
    file: PathBuf,
    property: PCWSTR,
    desc: bool,
    done: mpsc::Sender<Result<()>>,
}
// SAFETY: `property` è sempre una costante del programma.
unsafe impl Send for Job {}

/// Apre `file` con il programma predefinito, dicendogli che la cartella è ordinata per `property`.
pub fn open(file: &Path, property: PCWSTR, desc: bool) -> Result<()> {
    static SHELL: OnceLock<(mpsc::Sender<Job>, u32)> = OnceLock::new();
    let (jobs, thread) = SHELL.get_or_init(|| {
        let (jobs, queue) = mpsc::channel();
        let (ready, id) = mpsc::channel();
        std::thread::spawn(move || serve(queue, ready));
        (jobs, id.recv().unwrap_or_default())
    });
    let (done, result) = mpsc::channel();
    jobs.send(Job { file: file.into(), property, desc, done }).map_err(|_| E_FAIL)?;
    // SAFETY: messaggio senza puntatori, a un thread di questo programma.
    unsafe { PostThreadMessageW(*thread, WM_APP, WPARAM(0), LPARAM(0))? };
    result.recv().map_err(|_| E_FAIL)?
}

/// Il thread delle aperture non finisce mai: se il programma che ha aperto la foto sparisce,
/// Microsoft Foto a volte si blocca mentre scorre.
fn serve(queue: mpsc::Receiver<Job>, ready: mpsc::Sender<u32>) {
    let mut msg = MSG::default();
    // SAFETY: COM vale per tutta la vita del thread; `msg` è di questo thread. PeekMessage crea la
    // coda dei messaggi prima che qualcuno possa scrivere.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let _ = ready.send(GetCurrentThreadId());
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            // Un avviso arrivato mentre Windows apriva un altro file può andare perso: si svuota tutto.
            while let Ok(job) = queue.try_recv() {
                let _ = job.done.send(invoke(&job));
            }
        }
    }
}

fn invoke(job: &Job) -> Result<()> {
    let folder = job.file.parent().ok_or(E_INVALIDARG)?;
    let file = Pidl::of(&job.file)?;
    let site: IServiceProvider = View::new(folder, &job.file, job.property, job.desc)?.into();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Con HINST_IS_SITE `hInstApp` è la vista a cui Windows chiede cartella e ordine.
        fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_HINST_IS_SITE | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpIDList: file.0 as *mut c_void,
        hInstApp: HINSTANCE(site.as_raw()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `file` e `site` vivono per tutta la chiamata, che con NOASYNC finisce prima di tornare.
    unsafe { ShellExecuteExW(&mut info) }
}

pub(crate) struct Pidl(pub(crate) *mut ITEMIDLIST);

impl Pidl {
    pub(crate) fn of(path: &Path) -> Result<Self> {
        let mut p = std::ptr::null_mut();
        // SAFETY: `p` riceve un elenco che `Drop` libera.
        unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut p, 0, None)? };
        Ok(Self(p))
    }
}
impl Drop for Pidl {
    fn drop(&mut self) {
        // SAFETY: creato da SHParseDisplayName e mai ceduto.
        unsafe { ILFree(Some(self.0)) }
    }
}

/// La finestra di Esplora file che Windows crede di interrogare. Come quella vera risponde solo dal
/// thread che l'ha creata.
#[implement(IServiceProvider, IFolderView2, IPersistIDList, IColumnManager, Agile = false)]
struct View {
    folder: Pidl,
    file: Pidl,
    sort: SORTCOLUMN,
    columns: [PROPERTYKEY; 2],
}

impl View {
    fn new(folder: &Path, file: &Path, property: PCWSTR, desc: bool) -> Result<Self> {
        let (mut key, mut name) = (PROPERTYKEY::default(), PROPERTYKEY::default());
        // SAFETY: le stringhe sono costanti terminate da zero.
        unsafe {
            PSGetPropertyKeyFromName(property, &mut key)?;
            PSGetPropertyKeyFromName(w!("System.ItemNameDisplay"), &mut name)?;
        }
        let direction = if desc { SORT_DESCENDING } else { SORT_ASCENDING };
        let sort = SORTCOLUMN { propkey: key, direction };
        Ok(Self { folder: Pidl::of(folder)?, file: Pidl::of(file)?, sort, columns: [name, key] })
    }
}

fn todo<T>() -> Result<T> {
    Err(E_NOTIMPL.into())
}

#[allow(non_snake_case)]
impl IServiceProvider_Impl for View_Impl {
    fn QueryService(&self, _: *const GUID, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        // SAFETY: puntatori forniti dal chiamante COM; `query` scrive `out` anche quando fallisce.
        unsafe {
            let me: IUnknown = self.to_object().to_interface();
            me.query(riid, out).ok()
        }
    }
}

#[allow(non_snake_case)]
impl IPersist_Impl for View_Impl {
    fn GetClassID(&self) -> Result<GUID> {
        // La cartella normale di Windows, CLSID_ShellFSFolder.
        Ok(GUID::from_u128(0xf3364ba0_65b9_11ce_a9ba_00aa004ae837))
    }
}

#[allow(non_snake_case)]
impl IPersistIDList_Impl for View_Impl {
    fn SetIDList(&self, _: *const ITEMIDLIST) -> Result<()> {
        todo()
    }
    fn GetIDList(&self) -> Result<*mut ITEMIDLIST> {
        // SAFETY: la copia passa al chiamante, che la libera.
        Ok(unsafe { ILClone(self.folder.0) })
    }
}

#[allow(non_snake_case)]
impl IColumnManager_Impl for View_Impl {
    fn SetColumnInfo(&self, _: *const PROPERTYKEY, _: *const CM_COLUMNINFO) -> Result<()> {
        todo()
    }
    fn GetColumnInfo(&self, _: *const PROPERTYKEY, info: *mut CM_COLUMNINFO) -> Result<()> {
        // SAFETY: `info` è del chiamante.
        let info = unsafe { info.as_mut() }.ok_or(E_INVALIDARG)?;
        info.dwState = CM_STATE_VISIBLE.0 as u32;
        info.uWidth = 100;
        info.uDefaultWidth = 100;
        info.uIdealWidth = 100;
        info.wszName[0] = 0;
        Ok(())
    }
    fn GetColumnCount(&self, _: CM_ENUM_FLAGS) -> Result<u32> {
        Ok(self.columns.len() as u32)
    }
    fn GetColumns(&self, _: CM_ENUM_FLAGS, out: *mut PROPERTYKEY, count: u32) -> Result<()> {
        if out.is_null() || count as usize > self.columns.len() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: il chiamante garantisce `count` posti.
        unsafe { std::ptr::copy_nonoverlapping(self.columns.as_ptr(), out, count as usize) };
        Ok(())
    }
    fn SetColumns(&self, _: *const PROPERTYKEY, _: u32) -> Result<()> {
        todo()
    }
}

impl View_Impl {
    fn selection(&self) -> Result<IShellItemArray> {
        // SAFETY: l'elenco del file vive quanto la vista.
        unsafe { SHCreateShellItemArrayFromIDLists(&[self.file.0 as *const _]) }
    }
}

#[allow(non_snake_case)]
impl IFolderView_Impl for View_Impl {
    fn GetCurrentViewMode(&self) -> Result<u32> {
        Ok(FVM_DETAILS.0 as u32)
    }
    fn SetCurrentViewMode(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn GetFolder(&self, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        // SAFETY: puntatori del chiamante COM; l'elenco della cartella vive quanto la vista.
        unsafe {
            let item: IShellItem = SHCreateItemFromIDList(self.folder.0)?;
            if item.query(riid, out).is_ok() {
                return Ok(());
            }
            let folder: IShellFolder = item.BindToHandler(None, &BHID_SFObject)?;
            folder.query(riid, out).ok()
        }
    }
    fn Item(&self, index: i32) -> Result<*mut ITEMIDLIST> {
        if index != 0 {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: la copia passa al chiamante, che la libera.
        Ok(unsafe { ILClone(ILFindLastID(self.file.0)) })
    }
    fn ItemCount(&self, _: &_SVGIO) -> Result<i32> {
        Ok(1)
    }
    fn Items(&self, _: &_SVGIO, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        // SAFETY: puntatori del chiamante COM.
        unsafe { self.selection()?.query(riid, out).ok() }
    }
    fn GetSelectionMarkedItem(&self) -> Result<i32> {
        Ok(0)
    }
    fn GetFocusedItem(&self) -> Result<i32> {
        Ok(0)
    }
    fn GetItemPosition(&self, _: *const ITEMIDLIST) -> Result<POINT> {
        todo()
    }
    fn GetSpacing(&self, _: *mut POINT) -> Result<()> {
        todo()
    }
    fn GetDefaultSpacing(&self) -> Result<POINT> {
        todo()
    }
    fn GetAutoArrange(&self) -> Result<()> {
        Ok(())
    }
    fn SelectItem(&self, _: i32, _: u32) -> Result<()> {
        Ok(())
    }
    fn SelectAndPositionItems(&self, _: u32, _: *const *const ITEMIDLIST, _: *const POINT, _: u32) -> Result<()> {
        Ok(())
    }
}

#[allow(non_snake_case)]
impl IFolderView2_Impl for View_Impl {
    fn SetGroupBy(&self, _: *const PROPERTYKEY, _: BOOL) -> Result<()> {
        todo()
    }
    fn GetGroupBy(&self, key: *mut PROPERTYKEY, ascending: *mut BOOL) -> Result<()> {
        // Nessun raggruppamento. Windows può passare `ascending` nullo.
        // SAFETY: puntatori del chiamante COM, controllati.
        unsafe {
            if let Some(k) = key.as_mut() {
                *k = PROPERTYKEY::default();
            }
            if let Some(a) = ascending.as_mut() {
                *a = true.into();
            }
        }
        Ok(())
    }
    fn SetViewProperty(&self, _: *const ITEMIDLIST, _: *const PROPERTYKEY, _: *const PROPVARIANT) -> Result<()> {
        todo()
    }
    fn GetViewProperty(&self, _: *const ITEMIDLIST, _: *const PROPERTYKEY) -> Result<PROPVARIANT> {
        todo()
    }
    fn SetTileViewProperties(&self, _: *const ITEMIDLIST, _: &PCWSTR) -> Result<()> {
        todo()
    }
    fn SetExtendedTileViewProperties(&self, _: *const ITEMIDLIST, _: &PCWSTR) -> Result<()> {
        todo()
    }
    fn SetText(&self, _: FVTEXTTYPE, _: &PCWSTR) -> Result<()> {
        todo()
    }
    fn SetCurrentFolderFlags(&self, _: u32, _: u32) -> Result<()> {
        todo()
    }
    fn GetCurrentFolderFlags(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetSortColumnCount(&self) -> Result<i32> {
        Ok(1)
    }
    fn SetSortColumns(&self, _: *const SORTCOLUMN, _: i32) -> Result<()> {
        todo()
    }
    fn GetSortColumns(&self, out: *mut SORTCOLUMN, count: i32) -> Result<()> {
        if out.is_null() || count < 1 {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: il chiamante garantisce almeno un posto.
        unsafe { *out = self.sort };
        Ok(())
    }
    fn GetItem(&self, index: i32, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if index != 0 {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: puntatori del chiamante COM.
        unsafe {
            let item: IShellItem = SHCreateItemFromIDList(self.file.0)?;
            item.query(riid, out).ok()
        }
    }
    fn GetVisibleItem(&self, _: i32, _: BOOL) -> Result<i32> {
        Ok(0)
    }
    fn GetSelectedItem(&self, start: i32) -> Result<i32> {
        // Dopo l'unico file selezionato non ce ne sono altri.
        if start < 0 { Ok(0) } else { Err(Error::from_hresult(S_FALSE)) }
    }
    fn GetSelection(&self, _: BOOL) -> Result<IShellItemArray> {
        self.selection()
    }
    fn GetSelectionState(&self, _: *const ITEMIDLIST) -> Result<u32> {
        todo()
    }
    fn InvokeVerbOnSelection(&self, _: &PCSTR) -> Result<()> {
        todo()
    }
    fn SetViewModeAndIconSize(&self, _: FOLDERVIEWMODE, _: i32) -> Result<()> {
        Ok(())
    }
    fn GetViewModeAndIconSize(&self, mode: *mut FOLDERVIEWMODE, size: *mut i32) -> Result<()> {
        // SAFETY: puntatori del chiamante COM, controllati.
        unsafe {
            if let Some(m) = mode.as_mut() {
                *m = FVM_DETAILS;
            }
            if let Some(s) = size.as_mut() {
                *s = 16;
            }
        }
        Ok(())
    }
    fn SetGroupSubsetCount(&self, _: u32) -> Result<()> {
        todo()
    }
    fn GetGroupSubsetCount(&self) -> Result<u32> {
        todo()
    }
    fn SetRedraw(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
    fn IsMoveInSameFolder(&self) -> Result<()> {
        Err(Error::from_hresult(S_FALSE))
    }
    fn DoRename(&self) -> Result<()> {
        todo()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetNameFromPropertyKey;

    /// Le domande che Windows fa davvero quando apre un file, nello stesso ordine.
    #[test]
    fn answers_like_a_sorted_folder() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("à b.jpg");
        std::fs::write(&file, "x").unwrap();
        // SAFETY: apartment di questo thread; i puntatori restituiti sono liberati o copiati.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
            let site: IServiceProvider = View::new(d.path(), &file, w!("System.Size"), true).unwrap().into();
            let view: IFolderView2 = site.QueryService(&IFolderView::IID).unwrap();
            assert_eq!(view.GetSelectedItem(-1).unwrap(), 0);
            // Un solo file selezionato: S_FALSE, che il metodo sicuro non distingue da S_OK.
            assert_eq!((view.vtable().GetSelectedItem)(view.as_raw(), 0, &mut 0), S_FALSE);
            let path = |id: *mut ITEMIDLIST| {
                let mut buf = [0u16; 260];
                assert!(SHGetPathFromIDListW(id, &mut buf).as_bool());
                ILFree(Some(id));
                PathBuf::from(String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap()]))
            };
            let folder = path(view.cast::<IPersistIDList>().unwrap().GetIDList().unwrap());
            assert_eq!(folder.canonicalize().unwrap(), d.path().canonicalize().unwrap());
            view.GetGroupBy(&mut PROPERTYKEY::default(), None).unwrap();
            let mut sort = [SORTCOLUMN::default()];
            assert_eq!(view.GetSortColumnCount().unwrap(), 1);
            view.GetSortColumns(&mut sort).unwrap();
            assert_eq!(sort[0].direction, SORT_DESCENDING);
            assert_eq!(PSGetNameFromPropertyKey(&sort[0].propkey).unwrap().to_string().unwrap(), "System.Size");
            let columns: IColumnManager = view.cast().unwrap();
            assert_eq!(columns.GetColumnCount(CM_ENUM_VISIBLE).unwrap(), 2);
            let mut keys = [PROPERTYKEY::default(); 2];
            columns.GetColumns(CM_ENUM_VISIBLE, &mut keys).unwrap();
            assert_eq!(keys[1], sort[0].propkey);
        }
    }
}
