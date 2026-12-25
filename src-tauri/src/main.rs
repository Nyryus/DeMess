#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod photos;

use demess_core::library::Library;
use demess_core::plan::Plan;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};
use tauri::{Emitter, Manager};

pub struct App {
    data_dir: PathBuf,
    library: RwLock<Option<Arc<Library>>>,
    plan: RwLock<Option<Arc<Plan>>>,
    /// Una sola operazione lunga alla volta.
    busy: Mutex<()>,
    cancel: AtomicBool,
    /// Ferma la preparazione delle miniature quando si cambia libreria.
    warm: Mutex<Arc<AtomicBool>>,
    /// Cartella passata sulla riga di comando.
    initial: Mutex<Option<PathBuf>>,
    pool: rayon::ThreadPool,
    /// Le foto in grande non fanno la fila con le miniature.
    large: rayon::ThreadPool,
}

fn folder_arg(args: impl Iterator<Item = String>) -> Option<PathBuf> {
    args.skip(1).filter(|a| !a.starts_with('-')).map(PathBuf::from).find(|p| p.is_dir())
}

fn main() {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).max(2);
    tauri::Builder::default()
        // Due finestre sulla stessa libreria si pesterebbero i piedi.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
            if let Some(p) = folder_arg(args.into_iter()) {
                let _ = app.emit("open-folder", p);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            app.manage(App {
                data_dir: app.path().app_local_data_dir()?,
                library: RwLock::new(None),
                plan: RwLock::new(None),
                busy: Mutex::new(()),
                cancel: AtomicBool::new(false),
                warm: Mutex::new(Arc::new(AtomicBool::new(false))),
                initial: Mutex::new(folder_arg(std::env::args())),
                pool: rayon::ThreadPoolBuilder::new().num_threads(threads).build()?,
                large: rayon::ThreadPoolBuilder::new().num_threads(4).build()?,
            });
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("photo", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            let state = app.state::<App>();
            let path = req.uri().path().to_string();
            let handle = app.clone();
            let pool = if path.starts_with("/thumb/") { &state.pool } else { &state.large };
            pool.spawn(move || responder.respond(photos::respond(&handle.state::<App>(), &path)));
        })
        .invoke_handler(tauri::generate_handler![
            commands::start,
            commands::open_library,
            commands::scan,
            commands::albums,
            commands::photos,
            commands::analyze_paths,
            commands::analyze_library,
            commands::apply_plan,
            commands::discard_plan,
            commands::move_to_album,
            commands::unmess,
            commands::remember_choices,
            commands::discard,
            commands::retouch,
            commands::can_edit,
            commands::open_editor,
            commands::drafts,
            commands::convert,
            commands::create_album,
            commands::delete_album,
            commands::rename_album,
            commands::move_album,
            commands::history,
            commands::undo,
            commands::cancel,
            commands::reveal,
            commands::reveal_photo,
            commands::viewer,
            commands::set_viewer,
            commands::open_external,
        ])
        .run(tauri::generate_context!())
        .expect("avvio di DeMess non riuscito");
}
