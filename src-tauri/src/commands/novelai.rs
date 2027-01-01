//! Tauri commands for the NovelAI generation backend.
//!
//! Desktop-only by module gate (`commands/mod.rs`), so `tauri::*` is free to
//! use here. The browser-mode equivalents live in `webserver.rs` and call the
//! same `crate::novelai` entry points.

use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::comfyui::types::GenerationParams;
use crate::error::AppError;
use crate::novelai::{self, response::Subscription};
use crate::state::AppState;

/// Mirrors `commands::workflow::GenerateResponse`: the resolved seed is a
/// string because 63-bit values exceed JavaScript's safe-integer range.
#[derive(serde::Serialize)]
pub struct NovelAiGenerateResponse {
    pub prompt_id: String,
    #[serde(serialize_with = "crate::comfyui::types::seed_string::serialize")]
    pub seed: i64,
}

/// Director Tools have no seed to report, so the response carries only the id
/// the events will arrive under.
#[derive(serde::Serialize)]
pub struct NovelAiAugmentResponse {
    pub prompt_id: String,
}

/// Start a NovelAI generation and return its synthetic prompt id immediately.
///
/// The request itself runs in a spawned task so the caller's
/// `progress.pendingPrompts` is populated before the first `comfyui:progress`
/// event lands, exactly like the ComfyUI `generate` command.
#[tauri::command]
pub async fn novelai_generate(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    params: GenerationParams,
) -> Result<NovelAiGenerateResponse, AppError> {
    // Same 5-minute sweep the ComfyUI path does: NovelAI previews land in the
    // same temp dir and would otherwise accumulate across a long session.
    crate::temp_images::cleanup(300);

    let mut params = params;
    params.seed = novelai::resolve_seed(params.seed);

    // Checked before spawning so a bad request (no key, unknown model, missing
    // NovelAI block, an image too large to upscale) surfaces as a command error
    // the caller can show inline, rather than as an async execution_error
    // against a prompt id that the frontend has already committed to.
    novelai::preflight(&params)?;

    // Desktop is always the instance owner, so this is the config key. It is
    // resolved here rather than inside the spawned task so a missing key is a
    // command error the caller shows inline.
    let credential = novelai::resolve_credential_for_params(state.inner(), None, &params).await?;
    // The desktop app is the owner, whose runs become MCP setups.
    crate::mcp::setups::remember(&params);

    let prompt_id = novelai::new_prompt_id();
    let seed = params.seed;

    // NovelAI runs off-box, so it takes no local GPU slot, but it is still
    // inserted into the queue so cancellation and the queue readout see it.
    state.prompt_queue.insert(&prompt_id, None);
    state.broadcast_queue_positions();

    let bg_state = Arc::clone(state.inner());
    let bg_prompt_id = prompt_id.clone();
    tokio::spawn(async move {
        let sink = novelai::EventSink::new(Arc::clone(&bg_state), Some(app));
        let result = novelai::run(
            Arc::clone(&bg_state),
            sink,
            bg_prompt_id.clone(),
            params,
            credential,
        )
        .await;
        if let Err(err) = &result {
            log::error!("NovelAI generation {bg_prompt_id} failed: {err}");
        }
        // A handed-off generation is still running as a local ComfyUI prompt
        // under this same id; the websocket finishes and removes it.
        if !matches!(result, Ok(novelai::RunOutcome::HandedOff)) {
            bg_state.prompt_queue.cancel_and_remove(&bg_prompt_id);
            bg_state.broadcast_queue_positions();
        }
    });

    Ok(NovelAiGenerateResponse { prompt_id, seed })
}

/// Run a Director Tool over an image and return its synthetic prompt id.
///
/// Structured exactly like `novelai_generate`: validate up front so a bad tool
/// name or an unreadable image is a command error, then spawn so the caller has
/// a prompt id before the first event arrives. The results come back as
/// `comfyui:output_image` events, which is why nothing is returned here.
#[tauri::command]
pub async fn novelai_augment(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    params: novelai::augment::AugmentParams,
) -> Result<NovelAiAugmentResponse, AppError> {
    crate::temp_images::cleanup(300);

    let prepared = novelai::augment::PreparedAugment::prepare(params)?;
    let credential = novelai::resolve_credential(state.inner(), None).await?;
    let prompt_id = novelai::new_prompt_id();

    state.prompt_queue.insert(&prompt_id, None);
    state.broadcast_queue_positions();

    let bg_state = Arc::clone(state.inner());
    let bg_prompt_id = prompt_id.clone();
    tokio::spawn(async move {
        let sink = novelai::EventSink::new(Arc::clone(&bg_state), Some(app));
        let result = novelai::augment::run(
            Arc::clone(&bg_state),
            sink,
            bg_prompt_id.clone(),
            prepared,
            credential,
        )
        .await;
        if let Err(err) = &result {
            log::error!("NovelAI Director Tools {bg_prompt_id} failed: {err}");
        }
        bg_state.prompt_queue.cancel_and_remove(&bg_prompt_id);
        bg_state.broadcast_queue_positions();
    });

    Ok(NovelAiAugmentResponse { prompt_id })
}

/// Anlas balance and Opus status for the configured key.
#[tauri::command]
pub async fn novelai_subscription(
    state: State<'_, Arc<AppState>>,
) -> Result<Subscription, AppError> {
    let credential = novelai::resolve_credential(state.inner(), None).await?;
    novelai::fetch_subscription(state.inner(), &credential).await
}

/// Store the NovelAI API key. An empty string is an explicit clear.
///
/// A dedicated command rather than a field on `update_config`, because
/// `preserve_secrets` treats a blank incoming key as a stale echo from a client
/// that only ever saw the redacted config.
#[tauri::command]
pub async fn set_novelai_api_key(
    state: State<'_, Arc<AppState>>,
    api_key: String,
) -> Result<bool, AppError> {
    let trimmed = api_key.trim().to_string();
    crate::key_source::check(&trimmed).map_err(AppError::Other)?;
    let configured = !trimmed.is_empty();

    // Saved while the write lock is still held: saving a snapshot after
    // dropping it lets a concurrent `update_config` land in between and then
    // be overwritten on disk by this older copy.
    let mut config = state.config.write().await;
    config.novelai_api_key = if configured { Some(trimmed) } else { None };
    crate::config::save_config(&config).map_err(AppError::Other)?;

    Ok(configured)
}

/// The owner's saved NovelAI keys, without the keys themselves.
#[tauri::command]
pub async fn list_novelai_keys(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<crate::novelai_keys::KeySummary>, AppError> {
    let current = state.config.read().await.novelai_api_key.clone();
    crate::novelai_keys::list(current.as_deref()).map_err(AppError::Other)
}

/// Save a named NovelAI key for switching. Does not change the key in use.
#[tauri::command]
pub async fn save_novelai_key(
    state: State<'_, Arc<AppState>>,
    label: String,
    api_key: String,
) -> Result<Vec<crate::novelai_keys::KeySummary>, AppError> {
    let current = state.config.read().await.novelai_api_key.clone();
    crate::novelai_keys::save(&label, &api_key, current.as_deref()).map_err(AppError::Other)
}

/// Forget a saved key. The key in use stays as it is.
#[tauri::command]
pub async fn delete_novelai_key(
    state: State<'_, Arc<AppState>>,
    label: String,
) -> Result<Vec<crate::novelai_keys::KeySummary>, AppError> {
    let current = state.config.read().await.novelai_api_key.clone();
    crate::novelai_keys::delete(&label, current.as_deref()).map_err(AppError::Other)
}

/// Remove opaque background from a Precise Reference image using local YOLO segmentation.
#[tauri::command]
pub async fn novelai_cutout_reference(
    state: State<'_, Arc<AppState>>,
    image: String,
    detector_model: Option<String>,
) -> Result<novelai::char_pr::CutoutResult, AppError> {
    let detector = detector_model.as_deref().unwrap_or("");
    novelai::char_pr::cutout_reference_bg(state.inner(), &image, detector).await
}

/// Generate sequential neutral full-body shots and stitch them into a single
/// temporary white-background Character Precise Reference image.
#[tauri::command]
pub async fn novelai_stitch_character_prs(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    request: novelai::stitch_pr::StitchCharacterPrRequest,
) -> Result<novelai::stitch_pr::StitchPrStartResponse, AppError> {
    let model = novelai::stitch_pr::validate_request(&request)?;
    let credential = if novelai::stitch_pr::needs_generation(&request) {
        Some(novelai::resolve_credential(state.inner(), None).await?)
    } else {
        None
    };
    let stitch_id = request.stitch_id.trim().to_string();

    let bg_state = Arc::clone(state.inner());
    tokio::spawn(async move {
        let sink = novelai::EventSink::new(Arc::clone(&bg_state), Some(app));
        novelai::stitch_pr::run_stitch(bg_state, sink, request, model, credential).await;
    });

    Ok(novelai::stitch_pr::StitchPrStartResponse { stitch_id })
}

/// Cancel an active Stitch PR background job by `stitch_id`.
#[tauri::command]
pub async fn novelai_cancel_stitch_pr(stitch_id: String) -> Result<(), AppError> {
    novelai::stitch_pr::cancel(&stitch_id);
    Ok(())
}

/// Retrieve and consume a completed temporary stitched Precise Reference image.
#[tauri::command]
pub async fn novelai_take_stitch_pr_result(
    stitch_id: String,
) -> Result<novelai::stitch_pr::StitchPrResult, AppError> {
    novelai::stitch_pr::take_result(stitch_id.trim())
        .ok_or_else(|| AppError::Other("Stitched Precise Reference result was not found.".into()))
}

/// Switch to a saved key.
#[tauri::command]
pub async fn use_novelai_key(
    state: State<'_, Arc<AppState>>,
    label: String,
) -> Result<Vec<crate::novelai_keys::KeySummary>, AppError> {
    crate::novelai_keys::switch(state.inner(), &label)
        .await
        .map_err(AppError::Other)
}
