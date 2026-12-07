//! Tauri command wrappers for local CLIP semantic gallery search and 2D image map.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};

use crate::error::AppError;
use crate::semantic_search::{self, SemanticImageMap, SemanticMatch, SemanticStatus};
use crate::state::AppState;

fn gallery_root_or_err() -> Result<std::path::PathBuf, AppError> {
    crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))
}

#[tauri::command]
pub async fn semantic_status(state: State<'_, Arc<AppState>>) -> Result<SemanticStatus, AppError> {
    let dir = gallery_root_or_err()?;
    Ok(state.semantic.status_for_dir(&dir))
}

#[tauri::command]
pub async fn semantic_download_model(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), AppError> {
    let app2 = app.clone();
    let state_arc = Arc::clone(state.inner());
    state
        .semantic
        .download_model(&state.http_client, move |progress| {
            let _ = app2.emit("semantic:download_progress", &progress);
            if let Ok(val) = serde_json::to_value(&progress) {
                semantic_search::broadcast_sse_event(
                    &state_arc,
                    "semantic:download_progress",
                    val,
                    None,
                );
            }
        })
        .await
}

#[tauri::command]
pub async fn semantic_start_index(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), AppError> {
    let dir = gallery_root_or_err()?;
    let app2 = app.clone();
    let state_arc = Arc::clone(state.inner());
    state.semantic.start_index_for_dir(dir, move |progress| {
        let _ = app2.emit("semantic:index_progress", &progress);
        if let Ok(val) = serde_json::to_value(&progress) {
            semantic_search::broadcast_sse_event(
                &state_arc,
                "semantic:index_progress",
                val,
                Some(None),
            );
        }
    })
}

#[tauri::command]
pub async fn semantic_cancel_index(state: State<'_, Arc<AppState>>) -> Result<(), AppError> {
    let dir = gallery_root_or_err()?;
    state.semantic.cancel_index_for_dir(&dir);
    Ok(())
}

#[tauri::command]
pub async fn semantic_search_text(
    state: State<'_, Arc<AppState>>,
    query: String,
    limit: Option<u32>,
) -> Result<Vec<SemanticMatch>, AppError> {
    let dir = gallery_root_or_err()?;
    state.semantic.search_text(&dir, &query, limit).await
}

#[tauri::command]
pub async fn semantic_search_image(
    state: State<'_, Arc<AppState>>,
    gallery_path: Option<String>,
    image_base64: Option<String>,
    limit: Option<u32>,
) -> Result<Vec<SemanticMatch>, AppError> {
    let dir = gallery_root_or_err()?;
    let (resolved_path, image_bytes) = match (gallery_path, image_base64) {
        (Some(p), None) => (
            Some(semantic_search::resolve_query_gallery_path(&dir, &p, true)?),
            None,
        ),
        (None, Some(b64)) => (None, Some(semantic_search::decode_base64_image(&b64)?)),
        _ => {
            return Err(AppError::Other(
                "Provide exactly one of galleryPath or imageBase64.".into(),
            ))
        }
    };
    state
        .semantic
        .search_image(&dir, resolved_path, image_bytes, limit)
        .await
}

#[tauri::command]
pub async fn semantic_image_map(
    state: State<'_, Arc<AppState>>,
) -> Result<SemanticImageMap, AppError> {
    let dir = gallery_root_or_err()?;
    state.semantic.image_map(&dir).await
}
