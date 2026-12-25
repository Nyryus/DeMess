//! Serve miniature e anteprime all'interfaccia: `/thumb/lib/12`, `/preview/plan/3`, `/full/lib/12`.

use crate::App;
use demess_core::{drafts, images};
use tauri::http::{Response, StatusCode};

pub fn respond(app: &App, path: &str) -> Response<Vec<u8>> {
    let (status, body) = match load(app, path) {
        Some(jpeg) => (StatusCode::OK, jpeg),
        None => (StatusCode::NOT_FOUND, vec![]),
    };
    // L'indirizzo contiene l'impronta del file, quindi il contenuto non cambia mai.
    let cache = if status == StatusCode::OK { "private, max-age=31536000, immutable" } else { "no-store" };
    Response::builder()
        .status(status)
        .header("Content-Type", "image/jpeg")
        .header("Cache-Control", cache)
        .body(body)
        .expect("risposta valida")
}

fn load(app: &App, path: &str) -> Option<Vec<u8>> {
    let mut parts = path.trim_start_matches('/').split('/');
    let (size, origin, id) = (parts.next()?, parts.next()?, parts.next()?);
    let lib = app.library.read().unwrap().clone()?;
    let (file, hash, meta) = match origin {
        "lib" => {
            let f = lib.get(id.parse().ok()?)?;
            (lib.abs(&f.rel), f.hash, f.meta)
        }
        // La versione ritoccata in Microsoft Foto, non ancora aggiunta alla libreria.
        "draft" => drafts::get(&lib, id.parse().ok()?)?,
        "plan" => {
            let plan = app.plan.read().unwrap().clone()?;
            let i = plan.items.get(id.parse::<usize>().ok()?)?;
            (i.path.clone(), i.hash.clone(), i.meta.clone())
        }
        _ => return None,
    };
    match size {
        "thumb" => lib.thumbnail(&file, &hash, &meta).ok(),
        "preview" => images::render(&file, meta.kind, meta.orientation, images::PREVIEW_SIDE, 88).ok(),
        // Per giudicare la nitidezza servono i pixel veri.
        "full" => images::render(&file, meta.kind, meta.orientation, images::FULL_SIDE, 92).ok(),
        _ => None,
    }
}
