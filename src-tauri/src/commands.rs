use crate::App;
use anyhow::Context;
use demess_core::choices::{self, Choice};
use demess_core::convert::{self, ConvertReport};
use demess_core::drafts::{self, Draft};
use demess_core::library::{AlbumInfo, FileRec, Library, ScanReport};
use demess_core::ops::{self, ApplyReport, Assignment, CreatedAlbum, DiscardReport, HistoryEntry, Mode, MovedAlbum, UndoReport};
use demess_core::plan::{self, Plan, Source};
use demess_core::retouch::{self, RetouchReport};
use demess_core::reveal;
use demess_core::similar::{self, Unmess};
use demess_core::update;
use demess_core::viewer::{self, Viewer};
use demess_core::{Progress, Task};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

type Res<T> = Result<T, String>;

fn msg(e: anyhow::Error) -> String {
    format!("{e:#}")
}

fn library(app: &AppHandle) -> Res<Arc<Library>> {
    app.state::<App>().library.read().unwrap().clone().ok_or_else(|| "nessuna cartella aperta".into())
}

/// Esegue un'operazione lunga fuori dal thread dell'interfaccia, una alla volta.
async fn long<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&AppHandle, &Task) -> anyhow::Result<T> + Send + 'static,
) -> Res<T> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let _guard = state.busy.try_lock().map_err(|_| "c'è già un'operazione in corso".to_string())?;
        state.cancel.store(false, Ordering::Relaxed);
        let report = |p: Progress| {
            let _ = app.emit("progress", p);
        };
        f(&app, &Task { report: &report, cancel: &state.cancel }).map_err(msg)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    recent: Vec<PathBuf>,
    viewer: Viewer,
}

fn settings_path(app: &AppHandle) -> PathBuf {
    app.state::<App>().data_dir.join("settings.json")
}

fn load_settings(app: &AppHandle) -> Settings {
    std::fs::read(settings_path(app)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn update_settings(app: &AppHandle, f: impl FnOnce(&mut Settings)) -> anyhow::Result<()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap();
    let mut s = load_settings(app);
    f(&mut s);
    std::fs::write(settings_path(app), serde_json::to_vec_pretty(&s)?)?;
    Ok(())
}

#[derive(Serialize)]
pub struct Start {
    /// Cartella da aprire subito: quella richiesta all'avvio o l'ultima usata.
    open: Option<PathBuf>,
    recent: Vec<PathBuf>,
}

#[tauri::command]
pub fn start(app: AppHandle) -> Start {
    let recent = load_settings(&app).recent;
    let asked = app.state::<App>().initial.lock().unwrap().take();
    Start { open: asked.or_else(|| recent.first().filter(|p| p.is_dir()).cloned()), recent }
}

#[tauri::command]
pub async fn open_library(app: AppHandle, path: PathBuf) -> Res<PathBuf> {
    long(app, move |app, _| {
        let state = app.state::<App>();
        let lib = Library::open(&path, &state.data_dir)?;
        drafts::purge(&lib);
        let root = lib.root.clone();
        stop_warming(app);
        *state.plan.write().unwrap() = None;
        *state.library.write().unwrap() = Some(Arc::new(lib));
        update_settings(app, |s| {
            s.recent.retain(|p| p != &root);
            s.recent.insert(0, root.clone());
            s.recent.truncate(8);
        })?;
        Ok(root)
    })
    .await
}

/// Prepara in sottofondo le miniature dell'album aperto, al posto di quelle dell'album precedente.
fn warm(app: &AppHandle, lib: Arc<Library>, album: String) {
    let state = app.state::<App>();
    let stop = Arc::new(AtomicBool::new(false));
    std::mem::replace(&mut *state.warm.lock().unwrap(), stop.clone()).store(true, Ordering::Relaxed);
    let app = app.clone();
    std::thread::spawn(move || {
        let report = |p: Progress| {
            let _ = app.emit("thumbs", p);
        };
        let _ = lib.warm_thumbnails(&album, &Task { report: &report, cancel: &stop });
    });
}

/// Ferma le miniature in sottofondo. Serve anche prima di spostare cartelle: tengono aperti i file, e cercano
/// le foto dov'erano prima. Ripartono quando l'interfaccia rilegge l'album aperto.
fn stop_warming(app: &AppHandle) {
    app.state::<App>().warm.lock().unwrap().store(true, Ordering::Relaxed);
}

#[tauri::command]
pub async fn scan(app: AppHandle) -> Res<ScanReport> {
    let lib = library(&app)?;
    long(app, move |_, task| lib.scan(task)).await
}

#[tauri::command]
pub async fn albums(app: AppHandle) -> Res<Vec<AlbumInfo>> {
    Ok(library(&app)?.albums())
}

/// Le foto dell'album aperto, o tutte. Le miniature si preparano solo per un album: di tutte le foto si
/// creano man mano che si vedono.
#[tauri::command]
pub async fn photos(app: AppHandle, album: Option<String>) -> Res<Vec<FileRec>> {
    let lib = library(&app)?;
    lib.focus(album.as_deref());
    let list = lib.list(album.as_deref());
    match album {
        Some(album) => warm(&app, lib, album),
        None => stop_warming(&app),
    }
    Ok(list)
}

async fn analyze(app: AppHandle, source: Source) -> Res<Arc<Plan>> {
    let lib = library(&app)?;
    long(app, move |app, task| {
        let plan = Arc::new(plan::analyze(&lib, source, task)?);
        *app.state::<App>().plan.write().unwrap() = Some(plan.clone());
        Ok(plan)
    })
    .await
}

#[tauri::command]
pub async fn analyze_paths(app: AppHandle, paths: Vec<PathBuf>) -> Res<serde_json::Value> {
    let p = analyze(app, Source::Paths(paths)).await?;
    serde_json::to_value(&*p).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn analyze_library(app: AppHandle, ids: Vec<i64>) -> Res<serde_json::Value> {
    let p = analyze(app, Source::Library(ids)).await?;
    serde_json::to_value(&*p).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn apply_plan(app: AppHandle, chosen: Vec<Assignment>, mode: Mode) -> Res<ApplyReport> {
    let lib = library(&app)?;
    let plan = app.state::<App>().plan.read().unwrap().clone().ok_or("nessuna proposta da applicare")?;
    long(app, move |_, task| ops::apply(&lib, &plan, &chosen, mode, task)).await
}

#[tauri::command]
pub fn discard_plan(app: AppHandle) {
    *app.state::<App>().plan.write().unwrap() = None;
}

#[tauri::command]
pub async fn move_to_album(app: AppHandle, ids: Vec<i64>, album: String) -> Res<ApplyReport> {
    let lib = library(&app)?;
    long(app, move |_, task| ops::move_to_album(&lib, &ids, &album, task)).await
}

/// Ricorda le scelte fatte in Unmess, per le ricerche successive.
#[tauri::command]
pub fn remember_choices(app: AppHandle, choices: Vec<Choice>) -> Res<()> {
    choices::remember(&*library(&app)?, &choices).map_err(msg)
}

/// Cerca copie e foto simili tra quelle indicate. Non cambia nulla sul disco.
#[tauri::command]
pub async fn unmess(app: AppHandle, ids: Vec<i64>, options: similar::Options) -> Res<Unmess> {
    let lib = library(&app)?;
    long(app, move |_, task| similar::find(&lib, &ids, options, task)).await
}

#[tauri::command]
pub async fn discard(app: AppHandle, ids: Vec<i64>) -> Res<DiscardReport> {
    let lib = library(&app)?;
    long(app, move |_, task| ops::discard(&lib, &ids, task)).await
}

/// Salva versioni ritoccate come file nuovi, accanto agli originali.
#[tauri::command]
pub async fn retouch(app: AppHandle, requests: Vec<retouch::Request>) -> Res<RetouchReport> {
    let lib = library(&app)?;
    long(app, move |_, task| retouch::save(&lib, &requests, task)).await
}

/// C'è l'editor di Microsoft Foto?
#[tauri::command]
pub async fn can_edit() -> bool {
    tauri::async_runtime::spawn_blocking(viewer::can_edit).await.unwrap_or(false)
}

/// Apre nell'editor di Microsoft Foto una copia di lavoro della foto. L'originale non viene toccato.
#[tauri::command]
pub async fn open_editor(app: AppHandle, id: i64, edit: retouch::Edit, restart: bool) -> Res<()> {
    let lib = library(&app)?;
    long(app, move |_, _| {
        let file = drafts::prepare(&lib, id, edit, restart)?;
        viewer::edit(&file).map_err(anyhow::Error::msg)
    })
    .await
}

/// Le copie di lavoro già salvate da Microsoft Foto, tra quelle delle foto indicate.
#[tauri::command]
pub async fn drafts(app: AppHandle, ids: Vec<i64>) -> Res<Vec<Draft>> {
    let lib = library(&app)?;
    tauri::async_runtime::spawn_blocking(move || drafts::list(&lib, &ids)).await.map_err(|e| e.to_string())
}

/// Converte le foto indicate in un altro formato, dopo aver verificato ogni file nuovo.
#[tauri::command]
pub async fn convert(app: AppHandle, ids: Vec<i64>, options: convert::Options) -> Res<ConvertReport> {
    let lib = library(&app)?;
    long(app, move |_, task| convert::run(&lib, &ids, options, task)).await
}

#[tauri::command]
pub async fn create_album(app: AppHandle, name: String) -> Res<CreatedAlbum> {
    let lib = library(&app)?;
    long(app, move |_, _| ops::create_album(&lib, &name)).await
}

/// Cancella una cartella vuota. Restituisce la voce della cronologia, per annullare.
#[tauri::command]
pub async fn delete_album(app: AppHandle, album: String) -> Res<i64> {
    let lib = library(&app)?;
    long(app, move |_, _| ops::delete_album(&lib, &album)).await
}

#[tauri::command]
pub async fn rename_album(app: AppHandle, from: String, to: String) -> Res<()> {
    let lib = library(&app)?;
    long(app, move |app, _| {
        stop_warming(app);
        ops::rename_album(&lib, &from, &to)
    })
    .await
}

/// Sposta una cartella dentro un'altra, o in quella principale se `into` è vuoto.
#[tauri::command]
pub async fn move_album(app: AppHandle, album: String, into: String) -> Res<MovedAlbum> {
    let lib = library(&app)?;
    long(app, move |app, _| {
        stop_warming(app);
        ops::move_album(&lib, &album, &into)
    })
    .await
}

#[tauri::command]
pub async fn history(app: AppHandle) -> Res<Vec<HistoryEntry>> {
    ops::history(&*library(&app)?).map_err(msg)
}

#[tauri::command]
pub async fn undo(app: AppHandle, batch: i64) -> Res<UndoReport> {
    let lib = library(&app)?;
    long(app, move |app, task| {
        stop_warming(app);
        ops::undo(&lib, batch, task)
    })
    .await
}

#[tauri::command]
pub fn cancel(app: AppHandle) {
    app.state::<App>().cancel.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub async fn viewer(app: AppHandle) -> Viewer {
    load_settings(&app).viewer
}

#[tauri::command]
pub async fn set_viewer(app: AppHandle, viewer: Viewer) -> Res<()> {
    update_settings(&app, |s| s.viewer = viewer).map_err(msg)
}

/// Da dove viene una foto mostrata: dalla libreria o tra quelle da aggiungere.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Lib,
    Plan,
}

fn file_of(app: &AppHandle, origin: Origin, id: i64) -> Res<PathBuf> {
    match origin {
        Origin::Lib => {
            let lib = library(app)?;
            let file = lib.get(id).ok_or("la foto non è più nella libreria")?;
            Ok(lib.abs(&file.rel))
        }
        Origin::Plan => {
            let plan = app.state::<App>().plan.read().unwrap().clone().ok_or("nessuna foto da aggiungere")?;
            let item = usize::try_from(id).ok().and_then(|i| plan.items.get(i)).ok_or("la foto non è tra quelle da aggiungere")?;
            Ok(item.path.clone())
        }
    }
}

/// Apre una foto nel programma scelto nelle impostazioni, o in quello predefinito di Windows.
#[tauri::command]
pub async fn open_external(app: AppHandle, origin: Origin, id: i64, sort: viewer::Sort) -> Res<()> {
    // Le foto da aggiungere sono mostrate sempre dalla prima all'ultima.
    let (lib, sort) = match origin {
        Origin::Lib => (Some(library(&app)?), sort),
        Origin::Plan => (None, viewer::Sort { by: viewer::SortBy::Date, desc: false }),
    };
    let file = file_of(&app, origin, id)?;
    let chosen = load_settings(&app).viewer;
    let open = move || {
        let album = lib.and_then(|l| Some(l.list(Some(&l.get(id)?.album)))).unwrap_or_default();
        viewer::open(&chosen, &file, sort.for_windows(album))
    };
    tauri::async_runtime::spawn_blocking(open)
        .await
        .map_err(|e| e.to_string())?
}

/// Mostra una foto in Esplora file.
#[tauri::command]
pub async fn reveal_photo(app: AppHandle, origin: Origin, id: i64) -> Res<()> {
    show(file_of(&app, origin, id)?).await
}

/// Mostra un album in Esplora file.
#[tauri::command]
pub async fn reveal(app: AppHandle, rel: String) -> Res<()> {
    let lib = library(&app)?;
    // Solo elementi dentro la libreria.
    if rel.split('/').any(|p| p == "..") {
        return Err("percorso non valido".into());
    }
    show(lib.abs(&rel)).await
}

async fn show(path: PathBuf) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || reveal::show(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Il numero della versione più recente, se ce n'è una da installare.
#[tauri::command]
pub async fn check_update(app: AppHandle) -> Res<Option<String>> {
    // In sviluppo il numero di versione non è quello vero.
    if tauri::is_dev() {
        return Ok(None);
    }
    tauri::async_runtime::spawn_blocking(move || update::check(&version(app)))
        .await
        .map_err(|e| e.to_string())?
        .map(|u| u.map(|u| u.version))
        .map_err(msg)
}

/// Scarica la versione più recente, avvia l'installatore e chiude l'app, che poi si riapre da sola.
/// Restituisce `false` se non è partito nulla.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Res<bool> {
    long(app, |app, task| {
        let Some(found) = update::check(&version(app.clone()))? else { return Ok(false) };
        let dir = app.state::<App>().data_dir.join("aggiornamento");
        let Some(installer) = update::download(&found, &dir, task)? else { return Ok(false) };
        // /P mostra solo l'avanzamento, /UPDATE lascia stare i collegamenti, /R riapre DeMess alla fine.
        std::process::Command::new(&installer)
            .args(["/P", "/UPDATE", "/R"])
            .spawn()
            .context("l'installatore non parte")?;
        app.exit(0);
        Ok(true)
    })
    .await
}
