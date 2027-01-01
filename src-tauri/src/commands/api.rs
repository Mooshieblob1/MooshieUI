use std::collections::BTreeSet;
use std::io::Read;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
#[cfg(feature = "desktop")]
use tauri::{AppHandle, Emitter, State};

use crate::comfyui::process::tokio_command_no_window;
use crate::comfyui::types::*;
use crate::error::AppError;
use crate::state::AppState;

/// Compute the full SHA256 hash of a file (uppercase hex).
/// Compatible with CivitAI's hash database.
/// For large model files (2-10 GB) this can take a few seconds.
///
/// Reuses the remembered hash while the file's size and modification time are
/// unchanged (see `model_hash_cache`).
pub(crate) fn full_sha256(path: &std::path::Path) -> Result<String, AppError> {
    crate::model_hash_cache::sha256(path)
}

/// Read the whole file and hash it, ignoring the cache.
pub(crate) fn sha256_uncached(path: &std::path::Path) -> Result<String, AppError> {
    const BUF_SIZE: usize = 8 * 1024 * 1024; // 8 MB read buffer
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUF_SIZE];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let result = hasher.finalize();
    Ok(format!("{:X}", result))
}

/// Return the AutoV2 hash (first 10 chars of SHA256, uppercase).
/// This is the standard format used by CivitAI, A1111, Forge, etc.
pub(crate) fn autov2_hash(full_hash: &str) -> String {
    full_hash[..10].to_string()
}

#[derive(Debug, Serialize)]
pub struct ModelHashResult {
    pub sha256: String,
    pub autov2: String,
}

#[derive(Debug, Serialize)]
pub struct GalleryImageEntry {
    pub filename: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    /// Playback length for `.mp4` entries, read from the gallery index.
    /// `None` for images and for videos the index does not know about.
    pub duration_seconds: Option<f64>,
    /// Frame rate for `.mp4` entries. `None` for images and for rows that
    /// predate the `fps` column; the player falls back to 24.
    pub fps: Option<f64>,
    /// Linked-folder entries only: the folder as configured. `filename` is
    /// then a `linked_folders` token, not a file in the gallery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linked_folder: Option<String>,
    /// Linked-folder entries only: the file's path inside that folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct CivitaiSearchParams {
    pub query: Option<String>,
    #[serde(rename = "type")]
    pub model_type: Option<String>,
    #[serde(rename = "baseModel")]
    pub base_model: Option<String>,
    #[serde(rename = "fileFormat")]
    pub file_format: Option<String>,
    pub status: Option<String>,
    pub sort: Option<String>,
    pub period: Option<String>,
    pub nsfw: Option<bool>,
    pub page: Option<u32>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_models(
    state: State<'_, Arc<AppState>>,
    category: String,
    worker_id: Option<u32>,
) -> Result<Vec<String>, AppError> {
    state.get_models_list_for_worker(&category, worker_id).await
}

/// The registered model architectures (`crate::architectures`) for the
/// frontend: labels, detection-free metadata, sampling defaults, Model Hub
/// entries, encoder / VAE / slot downloads and supported modes.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn list_model_architectures(
) -> Result<Vec<&'static crate::architectures::ArchitectureSpec>, AppError> {
    Ok(crate::architectures::list())
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_samplers(
    state: State<'_, Arc<AppState>>,
    worker_id: Option<u32>,
) -> Result<SamplerInfo, AppError> {
    state
        .get_samplers_and_schedulers_for_worker(worker_id)
        .await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_embeddings(
    state: State<'_, Arc<AppState>>,
    worker_id: Option<u32>,
) -> Result<Vec<String>, AppError> {
    state.get_embeddings_list_for_worker(worker_id).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_queue(state: State<'_, Arc<AppState>>) -> Result<QueueInfo, AppError> {
    let mut info = state.get_queue_info().await?;
    let tracked: Vec<String> = {
        let queue = state.prompt_queue.queue.read().unwrap();
        queue.iter().map(|(id, _owner)| id.clone()).collect()
    };

    // Augment with internal fair-queue positions so the Settings Queue section
    // works in Tauri desktop mode (raw ComfyUI /queue has no queue_positions).
    let total = tracked.len();
    info.queue_positions = tracked
        .iter()
        .enumerate()
        .map(|(pos, id)| {
            serde_json::json!({
                "prompt_id": id,
                "position": pos,
                "total": total,
            })
        })
        .collect();

    // Prompts the internal queue is still tracking that ComfyUI has never heard
    // of: a NovelAI generation, which runs off-box and never enters ComfyUI's
    // queue at all, or a local prompt whose submission is still in flight. The
    // frontend reconciler reads "absent from ComfyUI's queue" as "finished and
    // the event was lost", so without these a NovelAI run is declared a lost
    // generation as soon as it goes 30s without a progress event, which the
    // handoff to the local post-process does every time while ComfyUI loads the
    // model. Browser mode already injects them in `webserver.rs`.
    let missing: Vec<String> = {
        let known: std::collections::HashSet<&str> = info
            .queue_running
            .iter()
            .chain(info.queue_pending.iter())
            .filter_map(|entry| entry.as_array()?.get(1)?.as_str())
            .collect();
        tracked
            .into_iter()
            .filter(|id| !known.contains(id.as_str()))
            .collect()
    };
    const SUBMISSION_SHIELD_SECS: u64 = 120;
    for id in missing {
        // A `gen-` placeholder whose submission has hung past the shield is left
        // out, so a genuinely stuck submit still surfaces as a lost generation
        // rather than sitting on "Preparing" forever.
        if id.starts_with("gen-")
            && !state.prompt_queue.is_placeholder_bound(&id)
            && state
                .prompt_queue
                .insert_age_secs(&id)
                .is_some_and(|age| age > SUBMISSION_SHIELD_SECS)
        {
            continue;
        }
        info.queue_pending
            .push(serde_json::json!([0, id, {}, {}, []]));
    }
    Ok(info)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_history(
    state: State<'_, Arc<AppState>>,
    prompt_id: String,
) -> Result<Value, AppError> {
    state.get_history_for(&prompt_id).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn recover_prompt_outputs(
    state: State<'_, Arc<AppState>>,
    prompt_id: String,
) -> Result<Value, AppError> {
    let ids = state.prompt_queue.related_ids(&prompt_id);
    let mut cached = Vec::new();
    {
        let mut outputs = state.output_image_cache.write().unwrap();
        for id in &ids {
            if let Some(files) = outputs.remove(id) {
                cached.extend(files);
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    cached.retain(|f| seen.insert(f.clone()));
    let mut images: Vec<serde_json::Value> = cached
        .into_iter()
        .map(|f| serde_json::json!({ "temp_filename": f }))
        .collect();
    // Regional inpaint chains may cache multiple outputs per prompt; use the latest.
    if images.len() > 1 {
        let last = images.pop().unwrap();
        images = vec![last];
    }
    Ok(serde_json::json!({ "images": images }))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn interrupt_generation(
    state: State<'_, Arc<AppState>>,
    prompt_id: Option<String>,
) -> Result<(), AppError> {
    if let Some(prompt_id) = prompt_id {
        state.interrupt_prompt(Some(prompt_id.as_str())).await
    } else {
        state.interrupt_user_prompts(None).await
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn clear_all_queues(state: State<'_, Arc<AppState>>) -> Result<(), AppError> {
    state.interrupt_user_prompts(None).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn delete_queue_item(
    state: State<'_, Arc<AppState>>,
    prompt_id: String,
) -> Result<(), AppError> {
    state.delete_queue_items(vec![prompt_id]).await
}

/// Reorder a pending queue item to a new position within the caller's own
/// pending items (0 = next to run, increasing = later).
///
/// Two cases:
/// 1. The prompt is still in the local held list (not yet submitted to ComfyUI).
///    Handled by reordering in memory — no new prompt_id issued.
/// 2. The prompt was already submitted to ComfyUI but is still pending (not
///    running). The workflow is fetched from ComfyUI's queue, the item is
///    deleted, and a fresh HeldPrompt is created at the target position so the
///    drain reactor resubmits it in the new order. The placeholder_id stays the
///    same so the frontend's progress tracking is unaffected.
///
/// Returns `AppError` if the item has already started running, or if the
/// workflow cannot be retrieved from ComfyUI's queue.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn reorder_queue_item(
    state: State<'_, Arc<AppState>>,
    prompt_id: String,
    new_position: usize,
) -> Result<(), AppError> {
    let username = state.prompt_queue.owner_of(&prompt_id);

    // Case 1: prompt is still held locally — simple in-memory reorder.
    if state
        .prompt_queue
        .reorder_held_prompt(&prompt_id, new_position, &username)
    {
        state.broadcast_queue_positions();
        return Ok(());
    }

    // Case 2: already submitted to ComfyUI.
    // Find the ComfyUI real_id bound to this placeholder.
    let real_id = state
        .prompt_queue
        .real_id_for_placeholder(&prompt_id)
        .unwrap_or_else(|| prompt_id.clone());

    // Fetch the current ComfyUI queue to locate the workflow.
    let queue_info = state.get_queue_info().await?;

    // Check that the item is pending (not running).
    let is_running = queue_info.queue_running.iter().any(|entry| {
        entry
            .as_array()
            .and_then(|a| a.get(1))
            .and_then(|v| v.as_str())
            .map(|id| id == real_id)
            .unwrap_or(false)
    });
    if is_running {
        return Err(AppError::Other("queue_item_already_running".to_string()));
    }

    // Extract the workflow JSON from ComfyUI's pending list.
    // Pending entries are arrays: [number, prompt_id, workflow, extra_data, outputs].
    let workflow = queue_info
        .queue_pending
        .iter()
        .find(|entry| {
            entry
                .as_array()
                .and_then(|a| a.get(1))
                .and_then(|v| v.as_str())
                .map(|id| id == real_id)
                .unwrap_or(false)
        })
        .and_then(|entry| entry.as_array())
        .and_then(|a| a.get(2))
        .cloned();

    let workflow = match workflow {
        Some(w) => w,
        None => {
            // Not in ComfyUI pending — may have just started; let the frontend retry.
            return Err(AppError::Other(
                "queue_item_not_found_in_comfyui".to_string(),
            ));
        }
    };

    // Delete the old submission from ComfyUI's queue.
    let target_wid = state.prompt_queue.recent_worker_of(&prompt_id);
    for worker in state.gpu_manager.workers_snapshot() {
        let is_running =
            *worker.status.read().await == crate::comfyui::gpu_manager::WorkerStatus::Running;
        if worker.is_on_demand() && target_wid != Some(worker.id) && !is_running {
            continue;
        }
        let _ = worker
            .apply_auth(
                state
                    .http_client
                    .post(format!("{}/queue", worker.base_url()))
                    .json(&serde_json::json!({ "delete": [real_id] })),
            )
            .send()
            .await;
    }

    // Re-hold the prompt: insert a fresh HeldPrompt at the target position.
    // The drain reactor will resubmit it and bind a new ComfyUI alias.
    state
        .prompt_queue
        .re_hold_for_reorder(&prompt_id, &real_id, workflow, new_position, username);
    state.prompt_queue.drain_notify.notify_one();
    state.broadcast_queue_positions();
    Ok(())
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn upload_image(
    state: State<'_, Arc<AppState>>,
    image_path: String,
    allow_local_fallback: Option<bool>,
    worker_id: Option<u32>,
) -> Result<UploadResponse, AppError> {
    state
        .upload_image_file_with_fallback_for_worker(
            &image_path,
            allow_local_fallback.unwrap_or(false),
            worker_id,
        )
        .await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn upload_image_bytes(
    state: State<'_, Arc<AppState>>,
    image_bytes: Vec<u8>,
    filename: String,
    allow_local_fallback: Option<bool>,
    worker_id: Option<u32>,
) -> Result<UploadResponse, AppError> {
    state
        .upload_image_from_bytes_with_fallback_for_worker(
            image_bytes,
            filename,
            allow_local_fallback.unwrap_or(false),
            worker_id,
        )
        .await
}

const MAX_AUDIO_UPLOAD_BYTES: usize = 64 * 1024 * 1024;
const ALLOWED_AUDIO_EXTENSIONS: &[&str] =
    &["wav", "mp3", "ogg", "flac", "m4a", "aac", "opus", "webm"];

fn sanitize_audio_upload_name(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.contains("..") || trimmed.contains('/') || trimmed.contains('\\') {
        let leaf = std::path::Path::new(trimmed)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if leaf.is_empty() || trimmed.contains("..") {
            return Err(AppError::Other("Invalid audio filename".into()));
        }
        return sanitize_audio_upload_name(leaf);
    }
    let ext = std::path::Path::new(trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .ok_or_else(|| AppError::Other("Audio file must have an extension".into()))?;
    if !ALLOWED_AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        return Err(AppError::Other(format!(
            "Unsupported audio format '.{}'. Supported formats: {}",
            ext,
            ALLOWED_AUDIO_EXTENSIONS.join(", ")
        )));
    }
    let stem = std::path::Path::new(trimmed)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("audio");
    let clean_stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let final_stem = if clean_stem.trim_matches('_').is_empty() {
        "audio"
    } else {
        clean_stem.as_str()
    };
    Ok(format!("{}.{}", final_stem, ext))
}

pub(crate) async fn upload_audio_bytes_for_worker(
    state: &AppState,
    audio_bytes: Vec<u8>,
    filename: String,
    worker_id: Option<u32>,
) -> Result<UploadResponse, AppError> {
    if audio_bytes.is_empty() {
        return Err(AppError::Other("Audio file is empty".into()));
    }
    if audio_bytes.len() > MAX_AUDIO_UPLOAD_BYTES {
        return Err(AppError::Other(format!(
            "Audio file exceeds maximum size of {} MiB",
            MAX_AUDIO_UPLOAD_BYTES / (1024 * 1024)
        )));
    }
    let safe_name = sanitize_audio_upload_name(&filename)?;
    state
        .upload_image_from_bytes_for_worker(audio_bytes, safe_name, worker_id)
        .await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn upload_audio_bytes(
    state: State<'_, Arc<AppState>>,
    audio_bytes: Vec<u8>,
    filename: String,
    worker_id: Option<u32>,
) -> Result<UploadResponse, AppError> {
    upload_audio_bytes_for_worker(&state, audio_bytes, filename, worker_id).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_output_image(
    state: State<'_, Arc<AppState>>,
    filename: String,
    subfolder: String,
    prompt_id: Option<String>,
) -> Result<Vec<u8>, AppError> {
    state
        .get_output_image_bytes_for_prompt(&filename, &subfolder, prompt_id.as_deref())
        .await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_client_id(state: State<'_, Arc<AppState>>) -> Result<String, AppError> {
    Ok(state.client_id.clone())
}

#[derive(Clone, serde::Serialize)]
pub struct ModelInstallDir {
    pub path: String,
    pub label: String,
}

#[derive(serde::Serialize)]
pub struct ManagedModelFile {
    pub category: String,
    pub filename: String,
    pub directory: String,
    pub directory_label: String,
    pub path: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
}

#[derive(serde::Serialize)]
pub struct ManagedModelFolder {
    pub category: String,
    pub path: String,
    pub directory: String,
    pub directory_label: String,
}

const MANAGED_MODEL_EXTENSIONS: &[&str] = &[
    "safetensors",
    "ckpt",
    "pt",
    "pth",
    "bin",
    "gguf",
    "onnx",
    "sft",
];

pub(crate) fn is_safe_path_component(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed != value {
        return false;
    }

    let path = std::path::Path::new(trimmed);
    let mut components = path.components();
    matches!(components.next(), Some(std::path::Component::Normal(_)))
        && components.next().is_none()
}

pub(crate) fn is_safe_relative_model_path(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed != value {
        return false;
    }

    let path = std::path::Path::new(trimmed);
    !path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
}

/// Whether a sidecar thumbnail may be written for `path`: an existing regular
/// file with a model extension.
fn is_model_sidecar_target(path: &std::path::Path) -> bool {
    path.is_file() && is_managed_model_file(path)
}

fn is_managed_model_file(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            let ext = ext.to_ascii_lowercase();
            MANAGED_MODEL_EXTENSIONS.contains(&ext.as_str())
        })
        .unwrap_or(false)
}

fn known_model_subdirs() -> Vec<&'static str> {
    [
        "checkpoints",
        "loras",
        "vae",
        "upscale_models",
        "latent_upscale_models",
        "audio_encoders",
        "embeddings",
        "controlnet",
        "clip",
        "unet",
        "diffusion_models",
        "text_encoders",
        "ultralytics",
        "model_patches",
        "optical_flow",
        "style_models",
        "ipadapter",
        "clip_vision",
    ]
    .iter()
    .flat_map(|category| category_subdirs(category).iter().copied())
    .collect()
}

fn is_structured_model_dir(path: &std::path::Path) -> bool {
    known_model_subdirs()
        .iter()
        .any(|subdir| path.join(subdir).is_dir())
}

/// When the user points at a ComfyUI install root (with `models/checkpoints`
/// etc. nested one level down), normalize to the `models` folder so structured
/// category subdirs resolve correctly.
pub(crate) fn resolve_extra_model_root(path: &std::path::Path) -> std::path::PathBuf {
    if is_structured_model_dir(path) {
        return path.to_path_buf();
    }
    let nested = path.join("models");
    if nested.is_dir() && is_structured_model_dir(&nested) {
        return nested;
    }
    path.to_path_buf()
}

fn classify_flat_model_dir(path: &std::path::Path) -> &'static str {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();

    if name.contains("lora") || name.contains("lycoris") {
        "loras"
    } else if name.contains("checkpoint")
        || name.contains("ckpt")
        || name.contains("stable-diffusion")
        || name.contains("stablediffusion")
    {
        "checkpoints"
    } else if name.contains("vae") {
        "vae"
    } else if name.contains("latent_upscale") || name.contains("latentupscale") {
        "latent_upscale_models"
    } else if name.contains("upscale") || name.contains("esrgan") {
        "upscale_models"
    } else if name.contains("controlnet") || name.contains("control_net") {
        "controlnet"
    } else if name.contains("embed") || name.contains("textual") {
        "embeddings"
    } else if name.contains("ultralytic") || name.contains("face") {
        "ultralytics"
    } else if name.contains("clip")
        || name.contains("text_encoder")
        || name.contains("text-encoder")
        || name.contains("textencoder")
    // StabilityMatrix
    {
        "text_encoders"
    } else if name.contains("unet") || name.contains("diffusion") {
        "diffusion_models"
    } else if name.contains("optical_flow") || name.contains("opticalflow") {
        "optical_flow"
    } else if name.contains("audio_encoder") || name.contains("audioencoder") {
        "audio_encoders"
    } else {
        "loras"
    }
}

fn push_model_install_dir(
    dirs: &mut Vec<ModelInstallDir>,
    seen: &mut BTreeSet<String>,
    path: std::path::PathBuf,
    label: String,
) {
    let display_path = path.to_string_lossy().to_string();
    let key = display_path.to_lowercase();
    if seen.insert(key) {
        dirs.push(ModelInstallDir {
            path: display_path,
            label,
        });
    }
}

/// Reject a model download destination that could land outside the model
/// folders: `category` must be a single path component, `filename` a relative
/// path of plain components, and an explicit `install_dir` one of the
/// category's configured model folders. Model requests filed by LAN users
/// carry all three, so an unchecked `../custom_nodes` category would write a
/// file that ComfyUI later executes.
pub(crate) fn validate_model_download_target(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
    filename: &str,
    install_dir: Option<&str>,
) -> Result<(), AppError> {
    if !is_safe_path_component(category) {
        return Err(AppError::Other("Invalid model category".into()));
    }
    if !is_safe_relative_model_path(filename) {
        return Err(AppError::Other("Invalid model filename".into()));
    }
    if let Some(dir) = install_dir {
        let allowed = model_install_dirs_for_config(comfyui_path, extra_model_paths, category)?;
        if !allowed
            .iter()
            .any(|d| std::path::Path::new(&d.path) == std::path::Path::new(dir))
        {
            return Err(AppError::Other(
                "Install folder is not one of this category's model folders".into(),
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadModelResult {
    /// "downloaded" | "deduplicated" | "reused"
    pub status: String,
    pub deduplicated: bool,
    pub filename: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeduplicatedModelMatch {
    pub relative_filename: String,
    pub full_path: std::path::PathBuf,
    pub size_bytes: u64,
}

pub(crate) fn normalize_sha256_hex(raw: &str) -> Option<String> {
    let normalized = raw.trim().to_ascii_uppercase();
    if normalized.len() == 64 && normalized.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(normalized)
    } else {
        None
    }
}

pub(crate) fn find_existing_model_by_sha256_in_dirs(
    dirs: &[ModelInstallDir],
    category: &str,
    expected_sha256: &str,
) -> Result<Option<DeduplicatedModelMatch>, AppError> {
    let Some(needle) = normalize_sha256_hex(expected_sha256) else {
        return Ok(None);
    };

    let mut files = Vec::new();
    for dir in dirs {
        let root = std::path::Path::new(&dir.path);
        if root.is_dir() {
            let _ = collect_model_files_from_dir(category, dir, root, root, &mut files);
        }
    }

    let mut uncached = Vec::new();
    // Pass 1: fast lookup via model_hash_cache without reading model bytes.
    for file in files {
        if file.size_bytes == 0 {
            continue;
        }
        let path = std::path::PathBuf::from(&file.path);
        if let Some(cached) = crate::model_hash_cache::cached_sha256_if_fresh(&path) {
            if cached.eq_ignore_ascii_case(&needle)
                && crate::comfyui::client::validate_downloaded_model_file(&path, &file.filename)
                    .is_ok()
            {
                return Ok(Some(DeduplicatedModelMatch {
                    relative_filename: file.filename,
                    full_path: path,
                    size_bytes: file.size_bytes,
                }));
            }
        } else {
            uncached.push(file);
        }
    }

    // Pass 2: hash remaining uncached files in this category (populating cache).
    for file in uncached {
        let path = std::path::PathBuf::from(&file.path);
        let Ok(computed) = crate::model_hash_cache::sha256(&path) else {
            continue;
        };
        if computed.eq_ignore_ascii_case(&needle)
            && crate::comfyui::client::validate_downloaded_model_file(&path, &file.filename).is_ok()
        {
            return Ok(Some(DeduplicatedModelMatch {
                relative_filename: file.filename,
                full_path: path,
                size_bytes: file.size_bytes,
            }));
        }
    }

    Ok(None)
}

pub(crate) async fn find_existing_model_by_sha256_for_category(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
    install_dir: Option<&str>,
    expected_sha256: &str,
) -> Result<Option<DeduplicatedModelMatch>, AppError> {
    if normalize_sha256_hex(expected_sha256).is_none() {
        return Ok(None);
    }
    let mut dirs = model_install_dirs_for_config(comfyui_path, extra_model_paths, category)?;
    if let Some(dir) = install_dir {
        let target = std::path::Path::new(dir);
        if !dirs.iter().any(|d| std::path::Path::new(&d.path) == target) {
            dirs.insert(
                0,
                ModelInstallDir {
                    path: dir.to_string(),
                    label: "Target".to_string(),
                },
            );
        }
    }
    let category = category.to_string();
    let expected = expected_sha256.to_string();
    tokio::task::spawn_blocking(move || {
        find_existing_model_by_sha256_in_dirs(&dirs, &category, &expected)
    })
    .await
    .map_err(|e| AppError::Other(format!("Model deduplication task failed: {e}")))?
}

#[cfg(test)]
mod model_download_target_tests {
    use super::{
        find_existing_model_by_sha256_in_dirs, normalize_sha256_hex, sha256_uncached,
        validate_model_download_target, ModelInstallDir,
    };

    #[test]
    fn download_targets_stay_inside_model_folders() {
        let ok = |cat: &str, file: &str| {
            validate_model_download_target("/comfy", None, cat, file, None).is_ok()
        };
        assert!(ok("loras", "style.safetensors"));
        assert!(ok("checkpoints", "sub/model.safetensors"));
        assert!(!ok("../custom_nodes", "x.py"));
        assert!(!ok("loras/../../custom_nodes", "x.py"));
        assert!(!ok("/etc", "x"));
        assert!(!ok("loras", "../../custom_nodes/x.py"));
        assert!(!ok("loras", "/tmp/x.safetensors"));
        assert!(!ok("", "x.safetensors"));
    }

    #[test]
    fn install_dir_must_be_a_configured_model_folder() {
        let check = |dir: &str| {
            validate_model_download_target("/comfy", None, "loras", "a.safetensors", Some(dir))
        };
        assert!(check("/comfy/models/loras").is_ok());
        assert!(check("/comfy/custom_nodes").is_err());
        assert!(check("/tmp").is_err());
    }

    #[test]
    fn sha256_dedup_finds_renamed_and_nested_files_case_insensitively() {
        let base = std::env::temp_dir().join(format!(
            "mooshieui-dedup-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let loras_dir = base.join("models").join("loras");
        let sub_dir = loras_dir.join("anime");
        std::fs::create_dir_all(&sub_dir).unwrap();

        let existing = sub_dir.join("renamed_style.ckpt");
        std::fs::write(&existing, b"not-a-zip-legacy-ckpt-bytes").unwrap();
        let expected_upper = sha256_uncached(&existing).unwrap();
        let expected_lower = expected_upper.to_lowercase();

        // Corrupt 0-byte file in same directory must not match.
        std::fs::write(loras_dir.join("empty.ckpt"), b"").unwrap();

        let dirs = vec![ModelInstallDir {
            path: loras_dir.to_string_lossy().into_owned(),
            label: "App".into(),
        }];

        let matched = find_existing_model_by_sha256_in_dirs(&dirs, "loras", &expected_lower)
            .unwrap()
            .expect("expected hash dedup match");
        assert_eq!(matched.relative_filename, "anime/renamed_style.ckpt");
        assert_eq!(matched.size_bytes, 27);

        // Second lookup hits the cached hash path directly.
        let matched_again = find_existing_model_by_sha256_in_dirs(&dirs, "loras", &expected_upper)
            .unwrap()
            .expect("expected cached hash dedup match");
        assert_eq!(matched_again.relative_filename, "anime/renamed_style.ckpt");

        // Mismatched or invalid hashes do not match.
        let other = "f".repeat(64);
        assert!(
            find_existing_model_by_sha256_in_dirs(&dirs, "loras", &other)
                .unwrap()
                .is_none()
        );
        assert!(normalize_sha256_hex("short").is_none());
        assert!(
            find_existing_model_by_sha256_in_dirs(&dirs, "loras", "not-a-sha")
                .unwrap()
                .is_none()
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}

pub(crate) fn model_install_dirs_for_config(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
) -> Result<Vec<ModelInstallDir>, AppError> {
    if !is_safe_path_component(category) || category_subdirs(category).is_empty() {
        return Err(AppError::Other("Invalid model category".into()));
    }

    let mut dirs: Vec<ModelInstallDir> = Vec::new();
    let mut seen = BTreeSet::new();

    if !comfyui_path.is_empty() {
        let primary = std::path::Path::new(comfyui_path)
            .join("models")
            .join(category);
        let label = std::path::Path::new(comfyui_path)
            .file_name()
            .map(|n| format!("App ({})", n.to_string_lossy()))
            .unwrap_or_else(|| "App".to_string());
        push_model_install_dir(&mut dirs, &mut seen, primary, label);
    }

    if let Some(extra) = extra_model_paths {
        for line in extra.lines().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let base = resolve_extra_model_root(std::path::Path::new(line));
            let base_label = base
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| line.to_string());

            if is_structured_model_dir(&base) {
                for subdir in category_subdirs(category) {
                    let candidate = base.join(subdir);
                    if candidate.is_dir() {
                        let label = if category_subdirs(category).len() > 1 {
                            format!("{} / {}", base_label, subdir)
                        } else {
                            base_label.clone()
                        };
                        push_model_install_dir(&mut dirs, &mut seen, candidate, label);
                    }
                }
            } else if classify_flat_model_dir(&base) == category {
                push_model_install_dir(&mut dirs, &mut seen, base.to_path_buf(), base_label);
            }
        }
    }

    Ok(dirs)
}

fn relative_model_filename(root: &std::path::Path, path: &std::path::Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn modified_ms(metadata: &std::fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// How many folder levels below an install dir the model scan descends.
const MODEL_SCAN_MAX_DEPTH: usize = 16;

/// Collect the managed model files under `root`, following symlinked files and
/// folders (shared model libraries are commonly linked in, and ComfyUI follows
/// the links too). A linked folder whose real path was already walked (a link
/// back to an ancestor, or a second link to the same library) is skipped, so
/// link loops end; the walk also stops [`MODEL_SCAN_MAX_DEPTH`] levels down.
fn collect_model_files_from_dir(
    category: &str,
    dir: &ModelInstallDir,
    root: &std::path::Path,
    current: &std::path::Path,
    files: &mut Vec<ManagedModelFile>,
) -> Result<(), AppError> {
    let mut visited = std::collections::HashSet::new();
    if let Ok(canonical) = std::fs::canonicalize(current) {
        visited.insert(canonical);
    }
    collect_model_files_walk(category, dir, root, current, 0, &mut visited, files)
}

fn collect_model_files_walk(
    category: &str,
    dir: &ModelInstallDir,
    root: &std::path::Path,
    current: &std::path::Path,
    depth: usize,
    visited: &mut std::collections::HashSet<std::path::PathBuf>,
    files: &mut Vec<ManagedModelFile>,
) -> Result<(), AppError> {
    for entry in std::fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        let metadata = if file_type.is_symlink() {
            // Follow the link; a dangling one is skipped rather than failing the scan.
            match std::fs::metadata(&path) {
                Ok(target) => target,
                Err(_) => continue,
            }
        } else {
            entry.metadata()?
        };
        if metadata.is_dir() {
            if depth + 1 >= MODEL_SCAN_MAX_DEPTH {
                continue;
            }
            let canonical = std::fs::canonicalize(&path).ok();
            if file_type.is_symlink() {
                // Only links need the guard: real folders cannot form a cycle.
                let Some(real) = canonical else {
                    continue;
                };
                if !visited.insert(real) {
                    continue;
                }
                // An unreadable linked library should not hide the rest.
                let _ =
                    collect_model_files_walk(category, dir, root, &path, depth + 1, visited, files);
            } else {
                if let Some(real) = canonical {
                    visited.insert(real);
                }
                collect_model_files_walk(category, dir, root, &path, depth + 1, visited, files)?;
            }
        } else if metadata.is_file() && is_managed_model_file(&path) {
            let filename = relative_model_filename(root, &path);
            if !is_safe_relative_model_path(&filename) {
                continue;
            }
            files.push(ManagedModelFile {
                category: category.to_string(),
                filename,
                directory: dir.path.clone(),
                directory_label: dir.label.clone(),
                path: path.to_string_lossy().to_string(),
                size_bytes: metadata.len(),
                modified_ms: modified_ms(&metadata),
            });
        }
    }
    Ok(())
}

pub(crate) fn list_model_files_for_config(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
) -> Result<Vec<ManagedModelFile>, AppError> {
    let dirs = model_install_dirs_for_config(comfyui_path, extra_model_paths, category)?;
    let mut files = Vec::new();
    for dir in &dirs {
        let root = std::path::Path::new(&dir.path);
        if root.is_dir() {
            collect_model_files_from_dir(category, dir, root, root, &mut files)?;
        }
    }
    files.sort_by(|a, b| {
        a.filename
            .to_lowercase()
            .cmp(&b.filename.to_lowercase())
            .then_with(|| a.directory_label.cmp(&b.directory_label))
    });
    Ok(files)
}

#[cfg(all(test, unix))]
mod symlinked_model_scan_tests {
    use super::{collect_model_files_from_dir, ModelInstallDir};
    use std::os::unix::fs::symlink;

    #[test]
    fn symlinked_models_are_listed_and_link_loops_end() {
        let base =
            std::env::temp_dir().join(format!("mooshieui-symlinked-models-{}", std::process::id()));
        std::fs::remove_dir_all(&base).ok();
        let root = base.join("loras");
        let library = base.join("library");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(library.join("styles")).unwrap();
        std::fs::write(root.join("local.safetensors"), b"x").unwrap();
        std::fs::write(library.join("top.safetensors"), b"x").unwrap();
        std::fs::write(library.join("styles").join("ink.safetensors"), b"x").unwrap();
        // A linked library folder, a linked file, a dangling link, and a link
        // inside the library pointing back up at the install dir (a loop).
        symlink(&library, root.join("shared")).unwrap();
        symlink(
            library.join("top.safetensors"),
            root.join("linked.safetensors"),
        )
        .unwrap();
        symlink(base.join("gone"), root.join("dangling.safetensors")).unwrap();
        symlink(&root, library.join("styles").join("back_to_root")).unwrap();

        let dir = ModelInstallDir {
            path: root.to_string_lossy().to_string(),
            label: "ComfyUI".into(),
        };
        let mut files = Vec::new();
        collect_model_files_from_dir("loras", &dir, &root, &root, &mut files).unwrap();
        let mut names: Vec<_> = files.iter().map(|f| f.filename.clone()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "linked.safetensors",
                "local.safetensors",
                "shared/styles/ink.safetensors",
                "shared/top.safetensors",
            ]
        );
        std::fs::remove_dir_all(&base).ok();
    }
}

fn collect_model_folders_from_dir(
    category: &str,
    dir: &ModelInstallDir,
    root: &std::path::Path,
    current: &std::path::Path,
    folders: &mut Vec<ManagedModelFolder>,
) -> Result<(), AppError> {
    for entry in std::fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            let relative = relative_model_filename(root, &path);
            if is_safe_relative_model_path(&relative) {
                folders.push(ManagedModelFolder {
                    category: category.to_string(),
                    path: relative,
                    directory: dir.path.clone(),
                    directory_label: dir.label.clone(),
                });
            }
            collect_model_folders_from_dir(category, dir, root, &path, folders)?;
        }
    }
    Ok(())
}

/// Lists every subfolder (at any depth) under each known install directory for
/// a category, including empty ones — used to populate the folder tree and
/// move-destination picker in the Model Manager UI.
pub(crate) fn list_model_folders_for_config(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
) -> Result<Vec<ManagedModelFolder>, AppError> {
    let dirs = model_install_dirs_for_config(comfyui_path, extra_model_paths, category)?;
    let mut folders = Vec::new();
    for dir in &dirs {
        let root = std::path::Path::new(&dir.path);
        if root.is_dir() {
            collect_model_folders_from_dir(category, dir, root, root, &mut folders)?;
        }
    }
    folders.sort_by(|a, b| {
        a.directory_label
            .cmp(&b.directory_label)
            .then_with(|| a.path.to_lowercase().cmp(&b.path.to_lowercase()))
    });
    Ok(folders)
}

/// Creates a (possibly nested) subfolder under a known install directory so
/// users can organize model files before moving anything into it.
pub(crate) fn create_model_folder_for_config(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
    directory: &str,
    folder_path: &str,
) -> Result<(), AppError> {
    let dir = find_known_model_dir(comfyui_path, extra_model_paths, category, directory)?;
    if !is_safe_relative_model_path(folder_path) {
        return Err(AppError::Other("Invalid folder name".into()));
    }
    let target = std::path::Path::new(&dir.path).join(folder_path);
    if target.is_file() {
        return Err(AppError::Other(
            "A file already exists with that name".into(),
        ));
    }
    std::fs::create_dir_all(target)?;
    Ok(())
}

fn find_known_model_dir(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
    directory: &str,
) -> Result<ModelInstallDir, AppError> {
    model_install_dirs_for_config(comfyui_path, extra_model_paths, category)?
        .into_iter()
        .find(|dir| dir.path == directory)
        .ok_or_else(|| AppError::Other("Unknown model directory".into()))
}

fn model_file_path_in_dir(directory: &str, filename: &str) -> Result<std::path::PathBuf, AppError> {
    if !is_safe_relative_model_path(filename) {
        return Err(AppError::Other("Invalid model filename".into()));
    }
    Ok(std::path::Path::new(directory).join(std::path::Path::new(filename)))
}

pub(crate) fn delete_model_file_for_config(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
    filename: &str,
    directory: &str,
) -> Result<(), AppError> {
    let dir = find_known_model_dir(comfyui_path, extra_model_paths, category, directory)?;
    let path = model_file_path_in_dir(&dir.path, filename)?;
    if !is_managed_model_file(&path) {
        return Err(AppError::Other("Unsupported model file type".into()));
    }
    if !path.is_file() {
        return Err(AppError::Other("Model file not found".into()));
    }
    std::fs::remove_file(path)?;
    Ok(())
}

pub(crate) fn move_model_file_for_config(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
    target_category: &str,
    filename: &str,
    source_directory: &str,
    target_directory: &str,
    target_filename: &str,
) -> Result<(), AppError> {
    let source_dir =
        find_known_model_dir(comfyui_path, extra_model_paths, category, source_directory)?;
    let target_dir = find_known_model_dir(
        comfyui_path,
        extra_model_paths,
        target_category,
        target_directory,
    )?;
    let source = model_file_path_in_dir(&source_dir.path, filename)?;
    let target = model_file_path_in_dir(&target_dir.path, target_filename)?;

    if source == target {
        return Err(AppError::Other(
            "Choose a different destination directory".into(),
        ));
    }
    if !is_managed_model_file(&source) {
        return Err(AppError::Other("Unsupported model file type".into()));
    }
    if !source.is_file() {
        return Err(AppError::Other("Model file not found".into()));
    }
    if target.exists() {
        return Err(AppError::Other(
            "A model with that name already exists in the destination".into(),
        ));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }

    match std::fs::rename(&source, &target) {
        Ok(()) => Ok(()),
        Err(rename_error) => {
            std::fs::copy(&source, &target).map_err(|copy_error| {
                AppError::Other(format!(
                    "Failed to move model: {}; copy fallback failed: {}",
                    rename_error, copy_error
                ))
            })?;
            std::fs::remove_file(&source)?;
            Ok(())
        }
    }
}

/// Returns all directories where a model of the given category can be installed.
/// Always includes the primary app directory; also includes any extra_model_paths
/// subdirectories for the category that already exist on disk.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_model_install_dirs(
    state: State<'_, Arc<AppState>>,
    category: String,
) -> Result<Vec<ModelInstallDir>, AppError> {
    let config = state.config.read().await;
    let comfyui_path = config.comfyui_path.clone();
    let extra_model_paths = config.extra_model_paths.clone();
    drop(config);

    model_install_dirs_for_config(&comfyui_path, extra_model_paths.as_deref(), &category)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn list_model_files(
    state: State<'_, Arc<AppState>>,
    category: String,
) -> Result<Vec<ManagedModelFile>, AppError> {
    let config = state.config.read().await;
    let comfyui_path = config.comfyui_path.clone();
    let extra_model_paths = config.extra_model_paths.clone();
    drop(config);

    tokio::task::spawn_blocking(move || {
        list_model_files_for_config(&comfyui_path, extra_model_paths.as_deref(), &category)
    })
    .await
    .map_err(|e| AppError::Other(format!("Model list task failed: {}", e)))?
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn list_model_folders(
    state: State<'_, Arc<AppState>>,
    category: String,
) -> Result<Vec<ManagedModelFolder>, AppError> {
    let config = state.config.read().await;
    let comfyui_path = config.comfyui_path.clone();
    let extra_model_paths = config.extra_model_paths.clone();
    drop(config);

    tokio::task::spawn_blocking(move || {
        list_model_folders_for_config(&comfyui_path, extra_model_paths.as_deref(), &category)
    })
    .await
    .map_err(|e| AppError::Other(format!("Model folder list task failed: {}", e)))?
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn create_model_folder(
    state: State<'_, Arc<AppState>>,
    category: String,
    directory: String,
    folder_path: String,
) -> Result<(), AppError> {
    let config = state.config.read().await;
    let comfyui_path = config.comfyui_path.clone();
    let extra_model_paths = config.extra_model_paths.clone();
    drop(config);

    tokio::task::spawn_blocking(move || {
        create_model_folder_for_config(
            &comfyui_path,
            extra_model_paths.as_deref(),
            &category,
            &directory,
            &folder_path,
        )
    })
    .await
    .map_err(|e| AppError::Other(format!("Model folder create task failed: {}", e)))?
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn delete_model_file(
    state: State<'_, Arc<AppState>>,
    category: String,
    filename: String,
    directory: String,
) -> Result<(), AppError> {
    let config = state.config.read().await;
    let comfyui_path = config.comfyui_path.clone();
    let extra_model_paths = config.extra_model_paths.clone();
    drop(config);

    tokio::task::spawn_blocking(move || {
        delete_model_file_for_config(
            &comfyui_path,
            extra_model_paths.as_deref(),
            &category,
            &filename,
            &directory,
        )
    })
    .await
    .map_err(|e| AppError::Other(format!("Model delete task failed: {}", e)))?
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn move_model_file(
    state: State<'_, Arc<AppState>>,
    category: String,
    filename: String,
    source_directory: String,
    target_directory: String,
    target_filename: Option<String>,
    target_category: Option<String>,
) -> Result<(), AppError> {
    let config = state.config.read().await;
    let comfyui_path = config.comfyui_path.clone();
    let extra_model_paths = config.extra_model_paths.clone();
    drop(config);

    let target_filename = target_filename.unwrap_or_else(|| filename.clone());
    // Cross-category moves (e.g. a diffusion-only checkpoint mistakenly placed in
    // `checkpoints/` relocated to `diffusion_models/`) pass a distinct target
    // category; omitting it keeps the move within the source category.
    let target_category = target_category.unwrap_or_else(|| category.clone());
    tokio::task::spawn_blocking(move || {
        move_model_file_for_config(
            &comfyui_path,
            extra_model_paths.as_deref(),
            &category,
            &target_category,
            &filename,
            &source_directory,
            &target_directory,
            &target_filename,
        )
    })
    .await
    .map_err(|e| AppError::Other(format!("Model move task failed: {}", e)))?
}

/// Opens a directory in the OS file explorer.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn open_directory(path: String) -> Result<(), AppError> {
    let dir = std::path::Path::new(&path);
    if !dir.exists() {
        std::fs::create_dir_all(dir)?;
    }
    let path_str = dir
        .canonicalize()
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .to_string();

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&path_str)
            .spawn()
            .map_err(|e| AppError::Other(format!("Failed to open directory: {}", e)))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&path_str)
            .spawn()
            .map_err(|e| AppError::Other(format!("Failed to open directory: {}", e)))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&path_str)
            .spawn()
            .map_err(|e| AppError::Other(format!("Failed to open directory: {}", e)))?;
    }
    Ok(())
}

/// Proxy a GET request to the Mooshieblob CDN and return the response body as
/// text. Used by the Tauri desktop app for JSON fetches (artist gallery
/// manifest, shards, search index) that would otherwise be blocked by the
/// webview's CORS enforcement. Only the hardcoded CDN origin is reachable —
/// this is NOT an open proxy.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn cdn_proxy_fetch(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<String, AppError> {
    // Strip any leading slashes to keep the joined URL well-formed.
    let clean = path.trim_start_matches('/');
    let url = format!("https://cdn.mooshieblob.com/{}", clean);
    let resp = state
        .http_client
        .get(&url)
        .send()
        .await
        .map_err(|e| AppError::Other(format!("CDN fetch failed: {}", e)))?;
    if !resp.status().is_success() {
        return Err(AppError::ApiError {
            status: resp.status().as_u16(),
            message: format!("CDN returned {} for {}", resp.status(), clean),
        });
    }
    let body = resp
        .text()
        .await
        .map_err(|e| AppError::Other(format!("CDN body read failed: {}", e)))?;
    Ok(body)
}

/// Proxy a GET request to the Mooshieblob CDN and return the response body as
/// base64. Same hardcoded-origin restriction as [`cdn_proxy_fetch`]; this
/// variant exists for binary payloads (artist gallery AVIF images), which
/// `resp.text()` would corrupt. Base64 rather than a byte array because the IPC
/// transport is JSON on both desktop and browser mode.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn cdn_proxy_fetch_bytes(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<String, AppError> {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let clean = path.trim_start_matches('/');
    let url = format!("https://cdn.mooshieblob.com/{}", clean);
    let resp = state
        .http_client
        .get(&url)
        .send()
        .await
        .map_err(|e| AppError::Other(format!("CDN fetch failed: {}", e)))?;
    if !resp.status().is_success() {
        return Err(AppError::ApiError {
            status: resp.status().as_u16(),
            message: format!("CDN returned {} for {}", resp.status(), clean),
        });
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::Other(format!("CDN body read failed: {}", e)))?;
    Ok(STANDARD.encode(&bytes))
}

/// The animadex.net URL for a proxied characters-API request, or `None` when
/// the request would reach anything outside `/api/characters/`.
///
/// `path` may carry its own `?query` (the desktop command gets the whole
/// remainder of the URL); `query` is appended after it. A prefix check on the
/// raw string is not enough: the URL parser resolves `..`/`.` segments (also
/// percent-encoded, and `\` counts as `/`), so `api/characters/../../x` would
/// become `/x`. Such paths are refused outright, and the parsed URL's path is
/// checked again as the final word.
pub(crate) fn animadex_proxy_url(path: &str, query: Option<&str>) -> Option<reqwest::Url> {
    let clean = path.trim_start_matches('/');
    let (path_part, inline_query) = match clean.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (clean, None),
    };
    let lower = path_part.to_ascii_lowercase();
    if !path_part.starts_with("api/characters/")
        || path_part.contains(['\\', '#'])
        || ["%2e", "%2f", "%5c"].iter().any(|enc| lower.contains(enc))
        || path_part.split('/').any(|seg| seg == "." || seg == "..")
    {
        return None;
    }
    let mut url = reqwest::Url::parse(&format!("https://animadex.net/{path_part}")).ok()?;
    let combined: Vec<&str> = [inline_query, query]
        .into_iter()
        .flatten()
        .filter(|q| !q.is_empty())
        .collect();
    if !combined.is_empty() {
        url.set_query(Some(&combined.join("&")));
    }
    (url.scheme() == "https"
        && url.host_str() == Some("animadex.net")
        && url.path().starts_with("/api/characters/"))
    .then_some(url)
}

/// Proxy a GET request to animadex.net (characters API only). Used by the Tauri
/// desktop app for JSON fetches that would otherwise be blocked by CORS.
/// Only paths under `api/characters/` are allowed — not an open proxy.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn animadex_proxy_fetch(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<String, AppError> {
    let clean = path.trim_start_matches('/');
    let url = animadex_proxy_url(clean, None).ok_or_else(|| {
        AppError::Other("animadex proxy: path must stay under api/characters/".into())
    })?;
    let resp = state
        .http_client
        .get(url)
        .send()
        .await
        .map_err(|e| AppError::Other(format!("Animadex fetch failed: {}", e)))?;
    if !resp.status().is_success() {
        return Err(AppError::ApiError {
            status: resp.status().as_u16(),
            message: format!("Animadex returned {} for {}", resp.status(), clean),
        });
    }
    let body = resp
        .text()
        .await
        .map_err(|e| AppError::Other(format!("Animadex body read failed: {}", e)))?;
    Ok(body)
}

#[cfg(feature = "desktop")]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn download_model(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url: String,
    category: String,
    filename: String,
    install_dir: Option<String>,
    expected_sha256: Option<String>,
    worker_id: Option<u32>,
) -> Result<DownloadModelResult, AppError> {
    if let Some(wid) = worker_id {
        if state.gpu_manager.is_remote_worker(wid) {
            use tauri::Emitter;
            let app_handle = app.clone();
            let event_tx = state.event_tx.clone();
            crate::commands::colab::download_model_to_remote_worker(
                &state,
                wid,
                &url,
                &category,
                &filename,
                expected_sha256.as_deref(),
                move |p| {
                    let progress = crate::setup::DownloadProgress {
                        filename: p.filename.clone(),
                        downloaded: p.downloaded,
                        total: p.total,
                        done: p.done,
                    };
                    let _ = app_handle.emit("download:progress", progress);
                    let _ = event_tx.send(crate::state::BroadcastEvent {
                        event: "download:progress".to_string(),
                        payload: serde_json::json!({
                            "filename": p.filename,
                            "downloaded": p.downloaded,
                            "total": p.total,
                            "done": p.done,
                        }),
                    });
                },
            )
            .await?;
            return Ok(DownloadModelResult {
                status: "downloaded".to_string(),
                deduplicated: false,
                filename,
                existing_path: None,
            });
        }
        if state.gpu_manager.worker(wid).is_none() {
            return Err(AppError::Other(format!("GPU worker {wid} not found")));
        }
    }
    let (comfyui_path, extra_model_paths) = {
        let cfg = state.config.read().await;
        validate_model_download_target(
            &cfg.comfyui_path,
            cfg.extra_model_paths.as_deref(),
            &category,
            &filename,
            install_dir.as_deref(),
        )?;
        (cfg.comfyui_path.clone(), cfg.extra_model_paths.clone())
    };

    if let Some(ref expected_sha) = expected_sha256 {
        if let Some(matched) = find_existing_model_by_sha256_for_category(
            &comfyui_path,
            extra_model_paths.as_deref(),
            &category,
            install_dir.as_deref(),
            expected_sha,
        )
        .await?
        {
            use tauri::Emitter;
            log::info!(
                "Skipping download of '{}' ({}): SHA-256 already matched '{}'",
                filename,
                category,
                matched.relative_filename
            );
            let _ = app.emit(
                "download:progress",
                crate::setup::DownloadProgress {
                    filename: filename.clone(),
                    downloaded: matched.size_bytes,
                    total: matched.size_bytes,
                    done: true,
                },
            );
            let _ = state.event_tx.send(crate::state::BroadcastEvent {
                event: "download:progress".to_string(),
                payload: serde_json::json!({
                    "filename": filename,
                    "downloaded": matched.size_bytes,
                    "total": matched.size_bytes,
                    "done": true,
                }),
            });
            return Ok(DownloadModelResult {
                status: "deduplicated".to_string(),
                deduplicated: true,
                filename: matched.relative_filename.clone(),
                existing_path: Some(format!("{}/{}", category, matched.relative_filename)),
            });
        }
    }

    let reused = state
        .download_model_file(
            &app,
            &url,
            &category,
            &filename,
            install_dir.as_deref(),
            expected_sha256.as_deref(),
        )
        .await?;

    if reused {
        use tauri::Emitter;
        let _ = app.emit(
            "download:progress",
            crate::setup::DownloadProgress {
                filename: filename.clone(),
                downloaded: 1,
                total: 1,
                done: true,
            },
        );
        return Ok(DownloadModelResult {
            status: "reused".to_string(),
            deduplicated: true,
            filename: filename.clone(),
            existing_path: Some(format!("{category}/{filename}")),
        });
    }

    Ok(DownloadModelResult {
        status: "downloaded".to_string(),
        deduplicated: false,
        filename,
        existing_path: None,
    })
}

/// Resolve the real filename a download URL points to (read from the server's
/// `Content-Disposition` header) without downloading the file. Returns `None`
/// when the server reports no usable name, so the Model Hub can fall back to
/// URL-based inference. Used to autopopulate the direct-download filename field,
/// including for CivitAI links whose filename is not present in the URL.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn resolve_download_filename(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> Result<Option<String>, AppError> {
    state.resolve_download_filename(&url).await
}

/// Request cancellation of an in-progress model download by filename. The running
/// download loop checks this flag each chunk, deletes the partial file and stops (#399).
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn cancel_download(
    state: State<'_, Arc<AppState>>,
    filename: String,
    worker_id: Option<u32>,
) -> Result<(), AppError> {
    state.request_download_cancel(&filename);
    if let Some(wid) = worker_id {
        if state.gpu_manager.is_remote_worker(wid) {
            crate::commands::colab::cancel_remote_worker_download(&state, wid, &filename).await?;
        }
    }
    Ok(())
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn save_image_file(image_bytes: Vec<u8>, path: String) -> Result<(), AppError> {
    std::fs::write(&path, &image_bytes)?;
    Ok(())
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn save_text_file(content: String, path: String) -> Result<(), AppError> {
    tokio::fs::write(&path, content).await?;
    Ok(())
}

/// Embed metadata into raw image bytes and return the result — no disk save.
/// Used when copying or exporting a freshly-generated image before it has been
/// persisted to gallery. The output keeps the input's container format (PNG or
/// WebP), so callers must not assume PNG.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn embed_image_metadata_bytes(
    image_bytes: Vec<u8>,
    metadata: std::collections::HashMap<String, String>,
    metadata_mode: Option<String>,
) -> Result<Vec<u8>, AppError> {
    let _ = metadata_mode;
    crate::metadata::embed_image_metadata(
        &image_bytes,
        &metadata,
        crate::metadata::MetadataMode::Both,
    )
    .map_err(AppError::Other)
}

/// Tags related to one prompt tag, from Danbooru and from the gallery.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn related_tags(
    state: State<'_, Arc<AppState>>,
    tag: String,
) -> Result<crate::related_tags::RelatedTags, AppError> {
    let dir = crate::config::gallery_dir();
    crate::related_tags::lookup(&state.http_client, &tag, dir.as_deref())
        .await
        .map_err(AppError::Other)
}

/// Eagle's version when it is running and reachable on this machine.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn eagle_status(state: State<'_, Arc<AppState>>) -> Result<String, AppError> {
    crate::eagle::status(&state.http_client).await
}

/// Send gallery images to Eagle by file name. Returns how many Eagle added.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn send_to_eagle(
    state: State<'_, Arc<AppState>>,
    filenames: Vec<String>,
) -> Result<usize, AppError> {
    let folder = state.config.read().await.eagle_folder_id.clone();
    crate::eagle::send_gallery_files(&state.http_client, &filenames, folder.as_deref()).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn save_to_gallery(
    state: State<'_, Arc<AppState>>,
    filename: String,
    subfolder: String,
    prompt_id: String,
    mode: Option<String>,
    metadata: Option<std::collections::HashMap<String, String>>,
    metadata_mode: Option<String>,
    watermark: Option<bool>,
) -> Result<String, AppError> {
    let bytes = state
        .get_output_image_bytes_for_prompt(&filename, &subfolder, Some(&prompt_id))
        .await?;
    crate::watermark::remember_owner_choice(watermark.unwrap_or(false));
    let saved = save_to_gallery_inner(
        &bytes,
        &filename,
        &prompt_id,
        mode.as_deref(),
        metadata.as_ref(),
        metadata_mode.as_deref(),
        watermark.unwrap_or(false),
    )?;
    let payload = serde_json::json!({
        "filename": saved,
        "prompt_id": prompt_id,
        "mode": mode,
        "source_filename": filename,
        "metadata": metadata,
    });
    state.broadcast("mooshie:image_saved", payload.clone());
    if let Err(e) = state.dispatch_webhook_event("image_saved", payload).await {
        log::warn!("Webhook dispatch failed (image_saved): {}", e);
    }
    Ok(saved)
}

/// Save raw image bytes (from WebSocket) directly to the gallery with optional embedded metadata.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn save_to_gallery_bytes(
    state: State<'_, Arc<AppState>>,
    image_bytes: Vec<u8>,
    filename: String,
    prompt_id: String,
    mode: Option<String>,
    metadata: Option<std::collections::HashMap<String, String>>,
    metadata_mode: Option<String>,
    watermark: Option<bool>,
) -> Result<String, AppError> {
    crate::watermark::remember_owner_choice(watermark.unwrap_or(false));
    let saved = save_to_gallery_inner(
        &image_bytes,
        &filename,
        &prompt_id,
        mode.as_deref(),
        metadata.as_ref(),
        metadata_mode.as_deref(),
        watermark.unwrap_or(false),
    )?;
    let payload = serde_json::json!({
        "filename": saved,
        "prompt_id": prompt_id,
        "mode": mode,
        "source_filename": filename,
        "metadata": metadata,
    });
    state.broadcast("mooshie:image_saved", payload.clone());
    if let Err(e) = state.dispatch_webhook_event("image_saved", payload).await {
        log::warn!("Webhook dispatch failed (image_saved): {}", e);
    }
    Ok(saved)
}

/// Save a temp image to the gallery (avoids re-serialising large byte arrays
/// through the IPC bridge — the temp file is already on disk).
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn save_to_gallery_temp(
    state: State<'_, Arc<AppState>>,
    temp_filename: String,
    filename: String,
    prompt_id: String,
    mode: Option<String>,
    metadata: Option<std::collections::HashMap<String, String>>,
    metadata_mode: Option<String>,
    watermark: Option<bool>,
) -> Result<String, AppError> {
    let bytes = crate::temp_images::load(&temp_filename)
        .ok_or_else(|| AppError::Other(format!("Temp image not found: {}", temp_filename)))?;
    crate::watermark::remember_owner_choice(watermark.unwrap_or(false));
    let saved = save_to_gallery_inner(
        &bytes,
        &filename,
        &prompt_id,
        mode.as_deref(),
        metadata.as_ref(),
        metadata_mode.as_deref(),
        watermark.unwrap_or(false),
    )?;
    let payload = serde_json::json!({
        "filename": saved,
        "prompt_id": prompt_id,
        "mode": mode,
        "source_filename": filename,
        "metadata": metadata,
    });
    state.broadcast("mooshie:image_saved", payload.clone());
    if let Err(e) = state.dispatch_webhook_event("image_saved", payload).await {
        log::warn!("Webhook dispatch failed (image_saved): {}", e);
    }
    Ok(saved)
}

fn sanitize_filename_component(value: &str) -> String {
    value
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .replace("..", "_")
        .trim_matches('_')
        .to_string()
}

fn parse_index_from_base(base: &str) -> String {
    let mut digits = String::new();
    for ch in base.chars().rev() {
        if ch.is_ascii_digit() {
            digits.insert(0, ch);
        } else {
            break;
        }
    }
    if digits.is_empty() {
        "0".to_string()
    } else {
        digits
    }
}

fn template_value(
    key: &str,
    prompt_id: &str,
    mode: &str,
    base: &str,
    metadata: Option<&std::collections::HashMap<String, String>>,
) -> String {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    match key {
        "prompt_id" => prompt_id.to_string(),
        "mode" => mode.to_string(),
        "index" => parse_index_from_base(base),
        // Kept simple and dependency-free; Unix timestamp is stable and sortable.
        "date" => now_secs.to_string(),
        "time" => now_secs.to_string(),
        "model" => metadata
            .and_then(|m| {
                m.get("checkpoint")
                    .or_else(|| m.get("model"))
                    .or_else(|| m.get("model_name"))
            })
            .cloned()
            .unwrap_or_else(|| "unknown-model".to_string()),
        "seed" => metadata
            .and_then(|m| m.get("seed"))
            .cloned()
            .unwrap_or_else(|| "0".to_string()),
        _ => String::new(),
    }
}

fn render_output_filename_base(
    template: Option<&str>,
    prompt_id: &str,
    mode: &str,
    base: &str,
    metadata: Option<&std::collections::HashMap<String, String>>,
) -> String {
    if let Some(tpl) = template.map(str::trim).filter(|s| !s.is_empty()) {
        let mut out = tpl.to_string();
        for key in [
            "prompt_id",
            "mode",
            "index",
            "date",
            "time",
            "model",
            "seed",
        ] {
            let token = format!("{{{}}}", key);
            let value =
                sanitize_filename_component(&template_value(key, prompt_id, mode, base, metadata));
            out = out.replace(&token, &value);
        }
        let cleaned = sanitize_filename_component(&out);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    sanitize_filename_component(&format!("{}__{}__{}", prompt_id, mode, base))
}

/// Write a new gallery file named `{stem}.{ext}`, or the first free
/// `{stem}_{n}.{ext}` when that is taken, and return its name and path.
///
/// The output template can render one name for distinct images:
/// `{model}_{seed}` repeats across a batch, and `{date}`/`{time}` are whole
/// seconds. Never overwrite, with the same `_N` suffix the video path uses.
/// Each name is claimed with `create_new`, so two saves racing for the same
/// one cannot both get it.
pub(crate) fn write_new_gallery_file(
    dir: &std::path::Path,
    stem: &str,
    ext: &str,
    bytes: &[u8],
) -> std::io::Result<(String, std::path::PathBuf)> {
    use std::io::Write as _;
    let mut n: u64 = 0;
    loop {
        let filename = if n == 0 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}_{n}.{ext}")
        };
        let path = dir.join(&filename);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(err);
                }
                return Ok((filename, path));
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod gallery_name_tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time should be after epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-gallery-name-{name}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp gallery dir");
        dir
    }

    #[test]
    fn a_repeated_name_gets_a_suffix_instead_of_overwriting() {
        let dir = temp_dir("repeat");
        let mut names = Vec::new();
        for bytes in [b"one".as_slice(), b"two", b"three"] {
            let (name, path) =
                write_new_gallery_file(&dir, "model_42", "png", bytes).expect("write");
            assert_eq!(fs::read(&path).expect("read back"), bytes);
            names.push(name);
        }
        assert_eq!(names, ["model_42.png", "model_42_1.png", "model_42_2.png"]);
        // Every earlier image is still there, untouched.
        assert_eq!(fs::read(dir.join("model_42.png")).unwrap(), b"one");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_free_name_is_used_as_rendered() {
        let dir = temp_dir("free");
        fs::write(dir.join("shot.png"), b"old").unwrap();
        // Another extension is another file, so no suffix is needed.
        let (name, _) = write_new_gallery_file(&dir, "shot", "jxl", b"new").unwrap();
        assert_eq!(name, "shot.jxl");
        assert_eq!(fs::read(dir.join("shot.png")).unwrap(), b"old");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_missing_directory_is_an_error_not_a_loop() {
        let parent = temp_dir("missing");
        assert!(write_new_gallery_file(&parent.join("gone"), "x", "png", b"x").is_err());
        fs::remove_dir_all(&parent).ok();
    }
}

pub fn save_to_gallery_inner(
    bytes: &[u8],
    filename: &str,
    prompt_id: &str,
    mode: Option<&str>,
    metadata: Option<&std::collections::HashMap<String, String>>,
    metadata_mode: Option<&str>,
    watermark: bool,
) -> Result<String, AppError> {
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    std::fs::create_dir_all(&dir)?;

    let normalized_mode = match mode {
        Some("txt2img") => "txt2img",
        Some("img2img") => "img2img",
        Some("inpainting") => "inpainting",
        Some("outpainting") => "outpainting",
        Some("image_edit") => "image_edit",
        _ => "unknown",
    };

    // Gallery filename uses the detected container extension, not whatever
    // the frontend guessed. This keeps PNG / JXL gallery files honest even if
    // the caller passed a stale filename.
    let detected_format = crate::metadata::detect_format(bytes);
    let base = match filename.rsplit_once('.') {
        Some((stem, _)) => stem,
        None => filename,
    };
    let ext = match detected_format {
        crate::metadata::ImageFormat::Jxl => "jxl",
        crate::metadata::ImageFormat::WebP => "webp",
        _ => "png",
    };
    let cfg = crate::config::load_persisted_config();
    let rendered_base = render_output_filename_base(
        cfg.output_filename_template.as_deref(),
        prompt_id,
        normalized_mode,
        base,
        metadata,
    );

    let _ = metadata_mode;
    let embed_mode = crate::metadata::MetadataMode::Both;

    log::info!(
        "save_to_gallery_inner: format={:?}, effective_embed_mode={:?}, has_metadata={}",
        detected_format,
        embed_mode,
        metadata.is_some()
    );

    // Watermark first (it rewrites the pixels), then embed the metadata.
    let protected = crate::watermark::protect_for_save(bytes, watermark);
    let bytes = protected.bytes.as_slice();

    // If metadata provided, embed it using the format-appropriate mechanism.
    let final_bytes = if let Some(meta) = metadata {
        match detected_format {
            // A PNG that still carries NovelAI's own metadata is never
            // re-encoded. NovelAI signs what it returns, and re-encoding to
            // embed our copy of the parameters would strip its chunks and
            // overwrite the alpha bits its stealth payload lives in, leaving a
            // file its own site no longer recognises. It only gains the
            // MooshieUI marker chunk, spliced in before IEND. SQLite still
            // gets the full map below, so the in-app settings restore is
            // unaffected, and the reader picks NovelAI's chunks up on the way
            // back in.
            crate::metadata::ImageFormat::Png
                if crate::metadata::png_carries_novelai_metadata(bytes) =>
            {
                log::info!(
                    "save_to_gallery_inner: keeping NovelAI PNG bytes, adding only the MooshieUI marker"
                );
                crate::metadata::mark_novelai_png(bytes, meta)
            }
            crate::metadata::ImageFormat::Png => {
                match crate::metadata::embed_png_metadata(bytes, meta, embed_mode) {
                    Ok(embedded) => embedded,
                    Err(e) => {
                        log::warn!("Failed to embed PNG metadata: {}, saving without", e);
                        bytes.to_vec()
                    }
                }
            }
            crate::metadata::ImageFormat::Jxl => {
                match crate::metadata::embed_jxl_metadata(bytes, meta) {
                    Ok(embedded) => embedded,
                    Err(e) => {
                        log::warn!("Failed to embed JXL metadata: {}, saving without", e);
                        bytes.to_vec()
                    }
                }
            }
            crate::metadata::ImageFormat::WebP => {
                match crate::metadata::embed_webp_metadata(bytes, meta, embed_mode) {
                    Ok(embedded) => embedded,
                    Err(e) => {
                        log::warn!("Failed to embed WebP metadata: {}, saving without", e);
                        bytes.to_vec()
                    }
                }
            }
            crate::metadata::ImageFormat::Mp4 => bytes.to_vec(),
            crate::metadata::ImageFormat::Avif => bytes.to_vec(),
            crate::metadata::ImageFormat::Gif => bytes.to_vec(),
            crate::metadata::ImageFormat::Unknown => bytes.to_vec(),
        }
    } else {
        crate::metadata::ensure_iptc_ai_disclosure(bytes)
    };

    let (gallery_filename, path) = write_new_gallery_file(&dir, &rendered_base, ext, &final_bytes)?;
    crate::gallery_index::upsert(&path, final_bytes.len() as u64, detected_format, metadata);
    crate::watermark::index_saved(&path, &final_bytes, &protected);
    Ok(gallery_filename)
}

/// Result of moving a finished video (and its poster sidecar) into the gallery.
pub struct SavedVideo {
    pub video_filename: String,
    pub poster_filename: Option<String>,
}

/// Rename where possible; fall back to copy+delete when ComfyUI's output dir
/// and the gallery live on different filesystems.
fn move_gallery_file(src: &std::path::Path, dst: &std::path::Path) -> Result<(), AppError> {
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst)?;
    let _ = std::fs::remove_file(src);
    Ok(())
}

/// Move a fresh mp4 (and optional poster) out of ComfyUI's output directory
/// into `gallery_dir`, applying the user's output-filename template, then
/// index it. Rust-side counterpart of the frontend-initiated image save path:
/// the video is already encoded on disk, so files are moved instead of
/// shuttling bytes through the WebSocket.
#[allow(clippy::too_many_arguments)]
pub fn save_video_to_gallery(
    video_path: &std::path::Path,
    poster_path: Option<&std::path::Path>,
    gallery_dir: &std::path::Path,
    prompt_id: &str,
    fps: f64,
    frame_count: u64,
    width: u32,
    height: u32,
) -> Result<SavedVideo, AppError> {
    if !video_path.is_file() {
        return Err(AppError::from(format!(
            "Video not found at {}",
            video_path.display()
        )));
    }
    std::fs::create_dir_all(gallery_dir)?;

    let cfg = crate::config::load_persisted_config();
    let stem = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let rendered = render_output_filename_base(
        cfg.output_filename_template.as_deref(),
        prompt_id,
        "video",
        stem,
        None,
    );

    // The template can collapse distinct outputs onto one name; never
    // overwrite an existing gallery file.
    let mut video_filename = format!("{rendered}.mp4");
    let mut n = 1;
    while gallery_dir.join(&video_filename).exists() {
        video_filename = format!("{rendered}_{n}.mp4");
        n += 1;
    }
    let dest_video = gallery_dir.join(&video_filename);
    move_gallery_file(video_path, &dest_video)?;
    if let Err(error) = super::video_drafts::move_record(video_path, &dest_video) {
        log::warn!("Video saved, but its retained draft record could not be moved: {error}");
    }
    // Mirror the mp4's own metadata into a top-level uuid box. Best-effort: the
    // node writes the container-native copy and this only adds the sidecar that
    // survives a chat-client upload, so a failure is worth a log line and
    // nothing more.
    if crate::metadata::mirror_uuid_sidecar(&dest_video) {
        log::debug!("[video] mirrored metadata into a uuid box for {video_filename}");
    }

    let video_stem = video_filename.trim_end_matches(".mp4").to_string();
    let mut poster_filename = None;
    let mut poster_dest_str = None;
    if let Some(src_poster) = poster_path {
        if src_poster.is_file() {
            let name = format!("{video_stem}_poster.webp");
            let dest_poster = gallery_dir.join(&name);
            match move_gallery_file(src_poster, &dest_poster) {
                Ok(()) => {
                    poster_dest_str = Some(dest_poster.to_string_lossy().to_string());
                    poster_filename = Some(name);
                }
                Err(e) => log::warn!("[video] poster move failed: {e}"),
            }
        }
    }

    let file_size = std::fs::metadata(&dest_video).map(|m| m.len()).unwrap_or(0);
    let duration_seconds = if fps > 0.0 {
        frame_count as f64 / fps
    } else {
        0.0
    };
    crate::gallery_index::upsert_video(
        &dest_video,
        file_size,
        &crate::gallery_index::VideoIndexMeta {
            duration_seconds,
            fps,
            width,
            height,
            poster_path: poster_dest_str,
        },
    );
    Ok(SavedVideo {
        video_filename,
        poster_filename,
    })
}

/// Move a video that was held back by `manual_save_mode` into the gallery.
///
/// Accepts the absolute path that `comfyui:output_video` emitted as
/// `video_path` (when `persisted: false`), re-uses the standard
/// `save_video_to_gallery` logic, and returns the resulting gallery filename.
/// Available in both the desktop and server builds; the desktop command is
/// gated with `#[cfg(feature = "desktop")]`.
#[allow(clippy::too_many_arguments)]
pub async fn save_video_to_gallery_manual_inner(
    username: Option<&str>,
    allowed_roots: &[std::path::PathBuf],
    video_path: String,
    prompt_id: String,
    fps: f64,
    frame_count: u64,
    width: u32,
    height: u32,
) -> Result<String, AppError> {
    let path = std::path::PathBuf::from(&video_path);
    // The path comes from the client, so it must be one `handle_video_output`
    // could have announced; otherwise any caller could move an arbitrary .mp4
    // on the host (another user's gallery, the owner's files) into their own.
    if !is_path_under_any(&path, allowed_roots) {
        return Err(AppError::Other(
            "Only held-back ComfyUI video outputs can be saved to the gallery".into(),
        ));
    }
    if !path.is_file() {
        return Err(AppError::Other(format!(
            "Video not found at {}",
            path.display()
        )));
    }
    if path
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("mp4"))
    {
        return Err(AppError::Other(
            "Only .mp4 files can be saved to the gallery via this command".into(),
        ));
    }
    let gallery_dir = crate::webserver::user_gallery_dir(username)
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    let saved = tokio::task::spawn_blocking(move || {
        save_video_to_gallery(
            &path,
            None,
            &gallery_dir,
            &prompt_id,
            fps,
            frame_count,
            width,
            height,
        )
    })
    .await
    .map_err(|e| AppError::Other(e.to_string()))??;
    Ok(saved.video_filename)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn save_video_to_gallery_manual(
    state: State<'_, Arc<AppState>>,
    video_path: String,
    prompt_id: String,
    fps: f64,
    frame_count: u64,
    width: u32,
    height: u32,
) -> Result<String, AppError> {
    let roots = manual_save_video_roots(&*state.config.read().await);
    // Desktop: no owner — videos go to the root gallery directory.
    save_video_to_gallery_manual_inner(
        None,
        &roots,
        video_path,
        prompt_id,
        fps,
        frame_count,
        width,
        height,
    )
    .await
}

/// Folders a clip held back by `manual_save_mode` can live in: ComfyUI's
/// output directory, where `MooshieSaveVideo` writes, and the cache remote
/// outputs are downloaded into (`video_drafts::fetch_output`).
pub(crate) fn manual_save_video_roots(cfg: &crate::config::AppConfig) -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    if !cfg.comfyui_path.is_empty() {
        roots.push(std::path::Path::new(&cfg.comfyui_path).join("output"));
    }
    let mut args = cfg.extra_args.iter();
    while let Some(arg) = args.next() {
        if let Some(dir) = arg.strip_prefix("--output-directory=") {
            roots.push(std::path::PathBuf::from(dir));
        } else if arg == "--output-directory" {
            if let Some(dir) = args.next() {
                roots.push(std::path::PathBuf::from(dir));
            }
        }
    }
    if let Some(data_dir) = crate::config::app_data_dir() {
        roots.push(data_dir.join("video-output-cache"));
    }
    roots
}

/// Whether `path` resolves (symlinks and `..` included) to somewhere inside
/// one of `roots`. Paths or roots that do not exist never match.
fn is_path_under_any(path: &std::path::Path, roots: &[std::path::PathBuf]) -> bool {
    let Ok(path) = path.canonicalize() else {
        return false;
    };
    roots
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .any(|root| path.starts_with(root))
}

#[cfg(test)]
mod manual_save_video_tests {
    use super::is_path_under_any;

    #[test]
    fn only_paths_inside_the_roots_match() {
        let base =
            std::env::temp_dir().join(format!("mooshie-manual-save-{}", uuid::Uuid::new_v4()));
        let output = base.join("output");
        let outside = base.join("elsewhere");
        std::fs::create_dir_all(&output).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(output.join("clip.mp4"), b"x").unwrap();
        std::fs::write(outside.join("clip.mp4"), b"x").unwrap();
        let roots = vec![output.clone()];

        assert!(is_path_under_any(&output.join("clip.mp4"), &roots));
        assert!(!is_path_under_any(&outside.join("clip.mp4"), &roots));
        assert!(!is_path_under_any(
            &output.join("../elsewhere/clip.mp4"),
            &roots
        ));
        assert!(!is_path_under_any(&output.join("missing.mp4"), &roots));

        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn read_image_metadata(
    filename: String,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    let path = resolve_desktop_gallery_path(&dir, &filename)
        .map_err(|e| AppError::Other(format!("{}: {}", e, filename)))?;
    let bytes = std::fs::read(&path)?;
    crate::metadata::read_image_metadata(&bytes).map_err(AppError::Other)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn read_image_metadata_bytes(
    image_bytes: Vec<u8>,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    read_or_recover_blocking(image_bytes).await
}

/// Read an imported image's metadata, falling back to the watermark and
/// fingerprint lookup in the gallery when the file carries none.
#[cfg(feature = "desktop")]
async fn read_or_recover_blocking(
    bytes: Vec<u8>,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    tokio::task::spawn_blocking(move || {
        let dir = crate::config::gallery_dir();
        crate::watermark::read_or_recover(&bytes, dir.as_deref())
    })
    .await
    .map_err(|e| AppError::Other(format!("metadata read task: {e}")))?
    .map_err(AppError::Other)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn read_image_metadata_path(
    path: String,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    let bytes = std::fs::read(&path)?;
    read_or_recover_blocking(bytes).await
}

/// Whether a gallery directory entry should appear in gallery listings and
/// count toward storage quotas/expiry. Poster sidecars (`{stem}_poster.webp`)
/// are internal to their video and never listed. Must stay in sync with the
/// formats the save pipeline can write (images + mp4 video).
pub(crate) fn is_listable_gallery_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with("_poster.webp") {
        return false;
    }
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".jxl")
        || lower.ends_with(".mp4")
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn list_gallery_images() -> Result<Vec<String>, AppError> {
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut files: Vec<_> = std::fs::read_dir(&dir)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_listable_gallery_file(&name) {
                Some((entry.metadata().ok()?.modified().ok()?, name))
            } else {
                None
            }
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(files.into_iter().map(|(_, name)| name).collect())
}

pub(crate) async fn list_gallery_image_entries_core() -> Result<Vec<GalleryImageEntry>, AppError> {
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    if !dir.exists() {
        return Ok(vec![]);
    }

    // One query for the whole video table, not one per directory entry.
    let meta = crate::gallery_index::video_meta(&dir);

    let mut files: Vec<_> = std::fs::read_dir(&dir)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !is_listable_gallery_file(&name) {
                return None;
            }

            let metadata = entry.metadata().ok()?;
            let modified = metadata.modified().ok()?;
            let modified_ms = modified
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_millis() as u64;

            let entry_meta = meta.get(&name);

            Some(GalleryImageEntry {
                filename: name,
                size_bytes: metadata.len(),
                modified_ms,
                duration_seconds: entry_meta.map(|m| m.duration_seconds),
                fps: entry_meta.and_then(|m| m.fps),
                linked_folder: None,
                display_name: None,
            })
        })
        .collect();

    #[cfg(feature = "desktop")]
    {
        // Linked folders can be large; walk them off the async runtime.
        let linked = tokio::task::spawn_blocking(crate::linked_folders::list)
            .await
            .map_err(|e| AppError::Other(format!("Task panicked: {}", e)))?;
        files.extend(linked.into_iter().map(|entry| GalleryImageEntry {
            filename: entry.token,
            size_bytes: entry.size_bytes,
            modified_ms: entry.modified_ms,
            duration_seconds: None,
            fps: None,
            linked_folder: Some(entry.folder),
            display_name: Some(entry.display_name),
        }));
    }

    files.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms));
    Ok(files)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn list_gallery_image_entries() -> Result<Vec<GalleryImageEntry>, AppError> {
    list_gallery_image_entries_core().await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn find_gallery_visual_duplicates(
    max_distance: Option<u32>,
) -> Result<Vec<crate::gallery_index::VisualDuplicateGroup>, AppError> {
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    let threshold = max_distance.unwrap_or(crate::watermark::fingerprint::MATCH_DISTANCE);
    tokio::task::spawn_blocking(move || {
        crate::gallery_index::find_visual_duplicates(&dir, threshold)
    })
    .await
    .map_err(|e| AppError::Other(format!("Task panicked: {}", e)))
}

/// Copy a gallery file to a caller-chosen destination path.
///
/// Used by save-video-as. Videos are far too large to marshal through IPC as a
/// byte array: Tauri v2 serializes `Vec<u8>` as a JSON number array, so a few
/// hundred MB of mp4 would balloon into gigabytes of JSON. The copy happens in
/// Rust instead. Browser mode never calls this (it downloads straight from the
/// `/internal-api/_gallery/` URL), so there is no webserver dispatch arm.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn copy_gallery_file_to(filename: String, dest_path: String) -> Result<(), AppError> {
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err(AppError::Other("Invalid filename".into()));
    }
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    let src = resolve_desktop_gallery_path(&dir, &filename)
        .map_err(|e| AppError::Other(format!("Read failed: {}", e)))?;
    tokio::fs::copy(&src, &dest_path).await?;
    Ok(())
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn load_gallery_image(filename: String) -> Result<Vec<u8>, AppError> {
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err(AppError::Other("Invalid filename".into()));
    }
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    let path = resolve_desktop_gallery_path(&dir, &filename)
        .map_err(|e| AppError::Other(format!("{}: {}", e, filename)))?;
    let bytes = std::fs::read(&path)?;
    Ok(bytes)
}

/// Load a gallery image and encode as PNG. JXL files are decoded via `jxl`
/// (`libjxl/jxl-rs`) and re-encoded as PNG. Used when copying/saving/downloading — PNG is the
/// portable export format that supports metadata embedding.
pub(crate) async fn load_gallery_image_png_inner(filename: String) -> Result<Vec<u8>, AppError> {
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    load_gallery_image_png_from_dir(&dir, &filename).await
}

pub(crate) async fn load_gallery_image_png_from_dir(
    gallery_dir: &std::path::Path,
    filename: &str,
) -> Result<Vec<u8>, AppError> {
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err(AppError::Other("Invalid filename".into()));
    }
    let path = resolve_gallery_image_path(gallery_dir, filename)
        .map_err(|e| AppError::Other(format!("{}: {}", e, filename)))?;
    load_gallery_png_at(&path, filename).await
}

/// The file at `path` as PNG bytes; `filename` picks the decoder.
async fn load_gallery_png_at(path: &std::path::Path, filename: &str) -> Result<Vec<u8>, AppError> {
    let bytes = std::fs::read(path)?;
    if filename.ends_with(".jxl") || filename.ends_with(".webp") {
        let png = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
            let img = decode_gallery_image(&bytes)?;
            let mut buf = std::io::Cursor::new(Vec::new());
            img.write_to(&mut buf, image::ImageFormat::Png)
                .map_err(|e| format!("PNG encode failed: {}", e))?;
            let png = buf.into_inner();
            // The source may carry embedded generation metadata (JXL box or WebP
            // EXIF chunk); the freshly encoded PNG does not. Re-embed it as a
            // standard PNG text chunk so the exported file stays portable and
            // metadata-complete.
            match crate::metadata::read_image_metadata(&bytes) {
                Ok(Some(meta)) => Ok(crate::metadata::embed_png_metadata(
                    &png,
                    &meta,
                    crate::metadata::MetadataMode::Both,
                )
                .unwrap_or_else(|_| crate::metadata::ensure_iptc_ai_disclosure(&png))),
                _ => Ok(crate::metadata::ensure_iptc_ai_disclosure(&png)),
            }
        })
        .await
        .map_err(|e| AppError::Other(format!("Task panicked: {}", e)))?
        .map_err(AppError::Other)?;
        Ok(png)
    } else {
        Ok(bytes)
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn load_gallery_image_png(filename: String) -> Result<Vec<u8>, AppError> {
    if crate::linked_folders::is_token(&filename) {
        let dir = crate::config::gallery_dir()
            .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
        let path = resolve_desktop_gallery_path(&dir, &filename)
            .map_err(|e| AppError::Other(format!("{}: {}", e, filename)))?;
        return load_gallery_png_at(&path, &filename).await;
    }
    load_gallery_image_png_inner(filename).await
}

/// Load a gallery image for display in the UI. JXL files are transcoded to WebP
/// so WebView2 (which cannot decode JXL natively) can render them.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn load_gallery_image_display(filename: String) -> Result<Vec<u8>, AppError> {
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err(AppError::Other("Invalid filename".into()));
    }
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    let path = resolve_desktop_gallery_path(&dir, &filename)
        .map_err(|e| AppError::Other(format!("{}: {}", e, filename)))?;
    let bytes = std::fs::read(&path)?;
    if filename.ends_with(".jxl") {
        let webp = tokio::task::spawn_blocking(move || transcode_jxl_to_webp(&bytes))
            .await
            .map_err(|e| AppError::Other(format!("Task panicked: {}", e)))?
            .map_err(AppError::Other)?;
        Ok(webp)
    } else {
        Ok(bytes)
    }
}

/// Read a file from the temp_images directory.  Used by Tauri desktop mode to
/// fetch JXL and display-copy (WebP/PNG) bytes after generation — avoids
/// embedding multi-MB base64 blobs in Tauri events, which silently drops large
/// payloads.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn read_temp_image(filename: String) -> Result<Vec<u8>, AppError> {
    // Reuse the same path-traversal guard from temp_images::load.
    crate::temp_images::load(&filename)
        .ok_or_else(|| AppError::Other(format!("Temp image not found: {}", filename)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalleryPathResolveError {
    InvalidFilename,
    NotFound,
    Ambiguous,
}

impl std::fmt::Display for GalleryPathResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidFilename => write!(f, "Invalid filename"),
            Self::NotFound => write!(f, "Gallery image not found"),
            Self::Ambiguous => write!(f, "Ambiguous gallery filename"),
        }
    }
}

/// Whether `name` is exactly one plain path component that `Path::join` can
/// never walk out of its base directory with, on any platform.
///
/// Rejects separators of either platform, `:` (a Windows drive-relative name
/// like `D:x` replaces the whole base in `PathBuf::join`, and `name:stream`
/// addresses an NTFS alternate data stream), NUL, and the `.` / `..` entries.
/// The component check backs the character checks up, so a name only passes
/// when the platform's own parser also sees one `Normal` component.
pub(crate) fn is_single_safe_filename(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', ':', '\0']) {
        return false;
    }
    let mut components = std::path::Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(std::path::Component::Normal(_)), None)
    )
}

pub fn validate_gallery_filename(filename: &str) -> Result<(), GalleryPathResolveError> {
    if !is_single_safe_filename(filename) {
        return Err(GalleryPathResolveError::InvalidFilename);
    }
    Ok(())
}

/// Desktop gallery commands also take linked-folder tokens (see
/// `linked_folders`). The browser server keeps to `resolve_gallery_image_path`,
/// so LAN accounts never reach the host's linked folders.
#[cfg(feature = "desktop")]
pub fn resolve_desktop_gallery_path(
    base_dir: &std::path::Path,
    filename: &str,
) -> Result<std::path::PathBuf, GalleryPathResolveError> {
    if crate::linked_folders::is_token(filename) {
        validate_gallery_filename(filename)?;
        return crate::linked_folders::resolve(filename).ok_or(GalleryPathResolveError::NotFound);
    }
    resolve_gallery_image_path(base_dir, filename)
}

/// Locate a gallery file under the root gallery dir or `users/{username}/` subdirs.
///
/// Desktop IPC does not carry a username, so a basename that appears in more
/// than one gallery location is unsafe to resolve. Fail closed instead of
/// picking a filesystem-dependent match that could load or delete another
/// user's image.
pub fn resolve_gallery_image_path(
    base_dir: &std::path::Path,
    filename: &str,
) -> Result<std::path::PathBuf, GalleryPathResolveError> {
    validate_gallery_filename(filename)?;

    let mut matches = Vec::new();
    let direct = base_dir.join(filename);
    if direct.is_file() {
        matches.push(direct);
    }

    let users_dir = base_dir.join("users");
    if users_dir.is_dir() {
        let mut user_dirs: Vec<_> = std::fs::read_dir(&users_dir)
            .map_err(|_| GalleryPathResolveError::NotFound)?
            .flatten()
            .filter_map(|entry| {
                if entry.file_type().ok().is_some_and(|ft| ft.is_dir()) {
                    Some(entry.path())
                } else {
                    None
                }
            })
            .collect();
        user_dirs.sort();

        for user_dir in user_dirs {
            let candidate = user_dir.join(filename);
            if candidate.is_file() {
                matches.push(candidate);
            }
        }
    }

    match matches.len() {
        0 => Err(GalleryPathResolveError::NotFound),
        1 => Ok(matches.remove(0)),
        _ => Err(GalleryPathResolveError::Ambiguous),
    }
}

#[cfg(test)]
mod gallery_path_tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn temp_gallery_dir(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time should be after epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-gallery-path-{}-{}-{}",
            name,
            std::process::id(),
            unique
        ));
        fs::create_dir_all(&dir).expect("create temp gallery dir");
        dir
    }

    #[test]
    fn resolves_unique_user_gallery_file() {
        let dir = temp_gallery_dir("unique-user");
        let user_dir = dir.join("users").join("alice");
        fs::create_dir_all(&user_dir).expect("create user dir");
        let image = user_dir.join("image.png");
        fs::write(&image, b"png").expect("write image");

        let resolved = resolve_gallery_image_path(&dir, "image.png").expect("resolve image");

        assert_eq!(resolved, image);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_duplicate_user_gallery_basenames() {
        let dir = temp_gallery_dir("duplicate-users");
        let alice = dir.join("users").join("alice");
        let bob = dir.join("users").join("bob");
        fs::create_dir_all(&alice).expect("create alice dir");
        fs::create_dir_all(&bob).expect("create bob dir");
        fs::write(alice.join("image.png"), b"alice").expect("write alice image");
        fs::write(bob.join("image.png"), b"bob").expect("write bob image");

        let err = resolve_gallery_image_path(&dir, "image.png").expect_err("should be ambiguous");

        assert_eq!(err, GalleryPathResolveError::Ambiguous);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_root_and_user_gallery_basename_collision() {
        let dir = temp_gallery_dir("root-user-collision");
        let user_dir = dir.join("users").join("alice");
        fs::create_dir_all(&user_dir).expect("create user dir");
        fs::write(dir.join("image.png"), b"root").expect("write root image");
        fs::write(user_dir.join("image.png"), b"alice").expect("write user image");

        let err = resolve_gallery_image_path(&dir, "image.png").expect_err("should be ambiguous");

        assert_eq!(err, GalleryPathResolveError::Ambiguous);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_gallery_filenames_with_path_segments() {
        assert_eq!(
            validate_gallery_filename("../image.png"),
            Err(GalleryPathResolveError::InvalidFilename)
        );
        assert_eq!(
            validate_gallery_filename("alice/image.png"),
            Err(GalleryPathResolveError::InvalidFilename)
        );
        assert_eq!(
            validate_gallery_filename("alice\\image.png"),
            Err(GalleryPathResolveError::InvalidFilename)
        );
    }
}

#[cfg(test)]
mod safe_filename_tests {
    use super::{is_single_safe_filename, validate_gallery_filename};

    #[test]
    fn accepts_plain_basenames() {
        for name in [
            "image.png",
            "MooshieUI_00001_.jxl",
            "clip_poster.webp",
            "a..b.png",
            ".hidden",
            "name with spaces.png",
        ] {
            assert!(is_single_safe_filename(name), "{name} should pass");
            assert!(
                validate_gallery_filename(name).is_ok(),
                "{name} should pass"
            );
        }
    }

    #[test]
    fn rejects_traversal_and_drive_relative_names() {
        for name in [
            "",
            ".",
            "..",
            "../x.png",
            "a/b.png",
            "a\\b.png",
            "/abs.png",
            "\\abs.png",
            "D:x.png",
            "C:",
            "C:\\Windows\\win.ini",
            "file.png:stream",
            "nul\0.png",
        ] {
            assert!(
                !is_single_safe_filename(name),
                "{name:?} should be rejected"
            );
            assert!(
                validate_gallery_filename(name).is_err(),
                "{name:?} should be rejected"
            );
        }
    }
}

/// Generate a WebP thumbnail for a gallery image. Used by the `thumbnail://` protocol.
pub fn generate_thumbnail(
    gallery_dir: &std::path::Path,
    filename: &str,
    max_size: u32,
) -> Result<Vec<u8>, String> {
    // Videos can't be decoded by the image crate; their thumbnail is the
    // poster sidecar written at save time.
    let filename: String = if filename.to_ascii_lowercase().ends_with(".mp4") {
        format!("{}_poster.webp", &filename[..filename.len() - 4])
    } else {
        filename.to_string()
    };
    let filename = filename.as_str();
    let path = resolve_gallery_image_path(gallery_dir, filename)
        .map_err(|e| format!("Read failed: {}", e))?;
    generate_thumbnail_at(&path, max_size)
}

/// A WebP thumbnail of the image at `path`, at most `max_size` on its long side.
///
/// Served from the on-disk thumbnail cache when the file was thumbnailed at this
/// size before, so only the first view of an image pays for the decode.
pub fn generate_thumbnail_at(path: &std::path::Path, max_size: u32) -> Result<Vec<u8>, String> {
    // `size` comes from the request URL, and `thumbnail` scales up as well
    // as down: `size=100000` asked for a ~40 GB buffer. The UI uses 256-1024.
    let max_size = max_size.clamp(16, 2048);
    let cache_dir = crate::thumbnail_cache::default_dir();
    crate::thumbnail_cache::get_or_generate(cache_dir.as_deref(), path, max_size, || {
        render_thumbnail(path, max_size)
    })
}

/// Decode the image at `path` and encode a WebP thumbnail of it.
fn render_thumbnail(path: &std::path::Path, max_size: u32) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Read failed: {}", e))?;

    let img = decode_gallery_image(&bytes)?;
    let thumb = img.thumbnail(max_size, max_size);

    let mut buf = std::io::Cursor::new(Vec::new());
    thumb
        .write_to(&mut buf, image::ImageFormat::WebP)
        .map_err(|e| format!("Encode failed: {}", e))?;

    Ok(buf.into_inner())
}

/// Decode a gallery image (PNG or JXL) into an in-memory `DynamicImage`.
/// PNGs go through the `image` crate; JXL is decoded by `jxl` (`libjxl/jxl-rs`) and
/// promoted to RGBA8 before being wrapped as a `DynamicImage`.
pub fn decode_gallery_image(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    match crate::metadata::detect_format(bytes) {
        crate::metadata::ImageFormat::Jxl => {
            let decoded =
                crate::jxl::decode_to_rgba8(bytes).map_err(|e| format!("JXL decode: {}", e))?;
            let buf = image::RgbaImage::from_raw(decoded.width, decoded.height, decoded.rgba)
                .ok_or_else(|| "JXL decode produced mismatched buffer size".to_string())?;
            Ok(image::DynamicImage::ImageRgba8(buf))
        }
        _ => image::load_from_memory(bytes).map_err(|e| format!("Decode failed: {}", e)),
    }
}

/// Transcode JXL bytes to a lossless WebP suitable for serving to non-JXL
/// browsers. Returns the WebP bytes.
pub fn transcode_jxl_to_webp(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let img = decode_gallery_image(bytes)?;
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::WebP)
        .map_err(|e| format!("WebP encode failed: {}", e))?;
    Ok(buf.into_inner())
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_gallery_image_path(filename: String) -> Result<String, AppError> {
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    let path = resolve_desktop_gallery_path(&dir, &filename)
        .map_err(|e| AppError::Other(format!("{}: {}", e, filename)))?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn delete_gallery_image(
    state: State<'_, Arc<AppState>>,
    filename: String,
) -> Result<(), AppError> {
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    match resolve_desktop_gallery_path(&dir, &filename) {
        Ok(path) => delete_gallery_file(state.inner(), &dir, &filename, &path).await?,
        Err(GalleryPathResolveError::NotFound) => {}
        Err(e) => return Err(AppError::Other(format!("{}: {}", e, filename))),
    }
    Ok(())
}

/// Delete one gallery file, for both the desktop command and the browser-mode
/// route: release a video's retained draft, send the file to the OS recycle
/// bin, and drop it from the gallery index. Videos own a poster sidecar that
/// listings never surface; it goes to the bin with its mp4 so restoring both
/// brings the thumbnail back. A file already gone only loses its index rows.
pub(crate) async fn delete_gallery_file(
    state: &AppState,
    dir: &std::path::Path,
    filename: &str,
    path: &std::path::Path,
) -> Result<(), AppError> {
    if path.exists() {
        if filename.ends_with(".mp4") {
            super::video_drafts::delete_draft(state, dir, filename).await?;
        }
        trash_or_remove(path).await?;
    }
    crate::gallery_index::remove(path);
    if let Some(stem) = filename.strip_suffix(".mp4") {
        let poster = path.with_file_name(format!("{stem}_poster.webp"));
        if poster.is_file() {
            let _ = trash_or_remove(&poster).await;
            crate::gallery_index::remove(&poster);
        }
    }
    Ok(())
}

/// Move `path` to the OS recycle bin (Windows Recycle Bin, macOS Trash,
/// freedesktop trash on Linux) so a gallery delete can be undone from the
/// file manager. When the platform has no usable bin for the path (a network
/// share, a headless server without a home trash) the file is deleted for
/// good instead: a delete that silently fails brings the image back on the
/// next launch.
pub(crate) async fn trash_or_remove(path: &std::path::Path) -> std::io::Result<()> {
    let target = path.to_path_buf();
    let (tx, rx) = tokio::sync::oneshot::channel();
    // A fresh thread per call: on Windows `trash` initialises COM on the
    // calling thread and panics if that thread already joined another
    // apartment, which a reused tokio worker may have. A panic drops `tx`
    // and lands in the fallback below.
    std::thread::Builder::new()
        .name("gallery-trash".into())
        .spawn(move || {
            let _ = tx.send(move_to_trash(&target));
        })?;
    let reason = match rx.await {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(e)) => e.to_string(),
        Err(_) => "trash worker panicked".to_string(),
    };
    log::warn!(
        "[gallery] Recycle bin unavailable for {} ({reason}); deleting permanently",
        path.display()
    );
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn move_to_trash(path: &std::path::Path) -> Result<(), trash::Error> {
    #[allow(unused_mut)]
    let mut ctx = trash::TrashContext::default();
    // The default Finder method needs Automation permission and fails without
    // it; NSFileManager needs none, and the file is still restorable by
    // dragging it out of the Trash.
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        ctx.set_delete_method(DeleteMethod::NsFileManager);
    }
    ctx.delete(path)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn rename_gallery_image(
    old_filename: String,
    new_filename: String,
) -> Result<String, AppError> {
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;

    let old_path = resolve_gallery_image_path(&dir, &old_filename)
        .map_err(|e| AppError::Other(format!("{}: {}", e, old_filename)))?;
    validate_gallery_filename(&new_filename)
        .map_err(|e| AppError::Other(format!("{}: {}", e, new_filename)))?;

    // Disallow path traversal / directory injection in rename target.
    let new_name_path = std::path::Path::new(&new_filename);
    let is_single_component = new_name_path.components().count() == 1;
    let exact_file_name =
        new_name_path.file_name().and_then(|n| n.to_str()) == Some(new_filename.as_str());
    if new_filename.trim().is_empty() || !is_single_component || !exact_file_name {
        return Err(AppError::Other(format!(
            "Invalid gallery filename for rename: {}",
            new_filename
        )));
    }

    let old_is_video = old_filename.to_ascii_lowercase().ends_with(".mp4");
    if old_is_video && !new_filename.to_ascii_lowercase().ends_with(".mp4") {
        return Err(AppError::from(
            "Videos must keep the .mp4 extension".to_string(),
        ));
    }

    let new_path = old_path
        .parent()
        .ok_or_else(|| AppError::Other("Invalid gallery path".into()))?
        .join(&new_filename);
    if new_path.exists() {
        return Err(AppError::Other(format!(
            "Target gallery filename already exists: {}",
            new_filename
        )));
    }

    std::fs::rename(&old_path, &new_path)?;
    super::video_drafts::move_record(&old_path, &new_path)?;
    crate::gallery_index::rename(&old_path, &new_path);

    if old_is_video {
        let old_stem = old_filename.strip_suffix(".mp4").unwrap_or(&old_filename);
        let new_stem = new_filename.strip_suffix(".mp4").unwrap_or(&new_filename);
        let old_poster = old_path.with_file_name(format!("{old_stem}_poster.webp"));
        if old_poster.is_file() {
            let new_poster = old_path.with_file_name(format!("{new_stem}_poster.webp"));
            match std::fs::rename(&old_poster, &new_poster) {
                Ok(()) => {
                    crate::gallery_index::rename(&old_poster, &new_poster);
                    crate::gallery_index::update_poster_path(&new_path, &new_poster);
                }
                Err(e) => {
                    log::warn!(
                        "[gallery] poster rename failed ({} -> ...): {e}",
                        old_poster.display()
                    );
                }
            }
        }
    }

    Ok(new_filename)
}

/// Infer MIME type from image bytes (magic bytes) or file extension.
fn infer_image_mime(bytes: &[u8], ext_hint: Option<&str>) -> &'static str {
    if bytes.len() >= 4 {
        if bytes[0..4] == [0xFF, 0xD8, 0xFF, 0xE0] || bytes[0..4] == [0xFF, 0xD8, 0xFF, 0xE1] {
            return "image/jpeg";
        }
        if bytes.len() >= 4 && bytes[0..4] == [0x52, 0x49, 0x46, 0x46] {
            // RIFF header — likely WebP
            return "image/webp";
        }
    }
    match ext_hint {
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "image/png",
    }
}

/// Put a file on the Windows clipboard as a file-drop (like right-click → Copy in Explorer).
/// Much faster than decoding PNGs and preserves all metadata.
#[cfg(target_os = "windows")]
pub(crate) fn clipboard_set_file_drop_win(path: &std::path::Path) -> Result<(), AppError> {
    let path_str = path.to_string_lossy().into_owned();
    // Guard must stay alive for the write; DoClear empties the clipboard first
    // (the crate's default FileList setter leaves stale formats behind).
    let _clip = clipboard_win::Clipboard::new_attempts(10)
        .map_err(|e| AppError::Other(format!("Failed to open clipboard: {}", e)))?;
    clipboard_win::raw::set_file_list_with(&[path_str.as_str()], clipboard_win::options::DoClear)
        .map_err(|e| AppError::Other(format!("Failed to set clipboard file list: {}", e)))?;
    Ok(())
}

/// Pass raw PNG bytes through unchanged (preserving all embedded chunks/metadata)
/// or decode another supported image format and re-encode it as PNG.
#[cfg(any(target_os = "windows", test))]
fn normalize_clipboard_image_to_png(raw: Vec<u8>) -> Result<Vec<u8>, AppError> {
    if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(raw);
    }
    let decoded = decode_gallery_image(&raw)
        .map_err(AppError::Other)?
        .into_rgba8();
    let (width, height) = (decoded.width(), decoded.height());
    let rgba = decoded.into_raw();
    let params = crate::metadata::read_image_metadata(&raw)
        .ok()
        .flatten()
        .filter(|m| !m.is_empty());
    match params {
        Some(p) => crate::metadata::encode_png_with_metadata_rgba8(
            &rgba,
            width,
            height,
            &p,
            crate::metadata::MetadataMode::Both,
        )
        .map_err(AppError::Other),
        None => crate::jxl::encode_rgba8_png(&rgba, width, height)
            .map_err(|e| AppError::Other(format!("Failed to encode clipboard PNG: {}", e))),
    }
}

/// Read an image file referenced by a Windows clipboard file drop (`CF_HDROP`)
/// and return PNG bytes.
#[cfg(any(target_os = "windows", test))]
fn read_clipboard_image_file(path: &std::path::Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 100 * 1024 * 1024 {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "jxl" | "gif" | "bmp"
    ) {
        return None;
    }
    let raw = std::fs::read(path).ok()?;
    normalize_clipboard_image_to_png(raw).ok()
}

/// Read an image from the Windows clipboard when it holds a file drop (`CF_HDROP`,
/// such as files copied from MooshieUI or Explorer) or a registered `PNG` format.
#[cfg(target_os = "windows")]
fn clipboard_read_image_win() -> Option<Vec<u8>> {
    let mut files: Option<Vec<String>> = None;
    let mut png_bytes: Option<Vec<u8>> = None;
    {
        let _clip = clipboard_win::Clipboard::new_attempts(10).ok()?;
        let mut paths = Vec::new();
        if clipboard_win::raw::get_file_list(&mut paths).is_ok() && !paths.is_empty() {
            files = Some(paths);
        }
        for fmt_name in ["PNG", "image/png"] {
            if let Some(fmt) = clipboard_win::raw::register_format(fmt_name) {
                if clipboard_win::raw::is_format_avail(fmt.get()) {
                    let mut buf = Vec::new();
                    if clipboard_win::raw::get_vec(fmt.get(), &mut buf).is_ok() && !buf.is_empty() {
                        png_bytes = Some(buf);
                        break;
                    }
                }
            }
        }
    }
    if let Some(paths) = files {
        if let Some(bytes) = paths
            .iter()
            .find_map(|p| read_clipboard_image_file(std::path::Path::new(p)))
        {
            return Some(bytes);
        }
    }
    if let Some(buf) = png_bytes {
        if let Ok(bytes) = normalize_clipboard_image_to_png(buf) {
            return Some(bytes);
        }
    }
    None
}

/// Copy image bytes to the system clipboard using native platform tools.
fn native_clipboard_write(image_bytes: &[u8], mime_type: &str) -> Result<(), AppError> {
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let run_clipboard_command = |program: &str, args: &[&str]| -> Result<(), String> {
            let mut child = Command::new(program)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                // stderr must be null — xclip/wl-copy fork a background daemon
                // that inherits piped fds, causing wait_with_output to hang forever.
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("{} spawn failed: {}", program, e))?;

            if let Some(ref mut stdin) = child.stdin {
                stdin
                    .write_all(image_bytes)
                    .map_err(|e| format!("{} stdin write failed: {}", program, e))?;
            }
            // Close stdin so the clipboard tool knows we're done writing.
            drop(child.stdin.take());

            let status = child
                .wait()
                .map_err(|e| format!("{} wait failed: {}", program, e))?;

            if status.success() {
                Ok(())
            } else {
                Err(format!("{} exited with {}", program, status))
            }
        };

        // Detect Wayland vs X11 and try the appropriate tool first.
        let on_wayland = std::env::var("WAYLAND_DISPLAY").is_ok()
            || std::env::var("XDG_SESSION_TYPE")
                .map(|v| v == "wayland")
                .unwrap_or(false);

        let (primary, primary_args, fallback, fallback_args): (&str, Vec<&str>, &str, Vec<&str>) =
            if on_wayland {
                (
                    "wl-copy",
                    vec!["--type", mime_type],
                    "xclip",
                    vec!["-selection", "clipboard", "-t", mime_type, "-i"],
                )
            } else {
                (
                    "xclip",
                    vec!["-selection", "clipboard", "-t", mime_type, "-i"],
                    "wl-copy",
                    vec!["--type", mime_type],
                )
            };

        if let Err(primary_err) = run_clipboard_command(primary, &primary_args) {
            run_clipboard_command(fallback, &fallback_args).map_err(|fallback_err| {
                AppError::Other(format!(
                    "Clipboard copy failed ({} and {}). {}: {} | {}: {}",
                    primary, fallback, primary, primary_err, fallback, fallback_err
                ))
            })?;
        }
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;

        // Write bytes to pasteboard using osascript + temp approach,
        // or pipe PNG data via pbcopy alternative. For reliability,
        // write to a temp file and use osascript.
        let tmp_dir = std::env::temp_dir();
        let ext = match mime_type {
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            _ => "png",
        };
        // A unique name, so two copies at once cannot clobber each other's file.
        let tmp_path = tmp_dir.join(format!(
            "mooshie_clipboard-{}.{}",
            uuid::Uuid::new_v4().simple(),
            ext
        ));
        std::fs::write(&tmp_path, image_bytes)
            .map_err(|e| AppError::Other(format!("Failed to write temp file: {}", e)))?;

        // The path goes in as an argument to the run handler, never spliced
        // into the script source, so a `"` in it cannot end the string literal.
        let status = Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "set the clipboard to (read (POSIX file (item 1 of argv)) as «class PNGf»)",
                "-e",
                "end run",
            ])
            .arg(&tmp_path)
            .status()
            .map_err(|e| AppError::Other(format!("osascript failed: {}", e)))?;
        let _ = std::fs::remove_file(&tmp_path);
        if !status.success() {
            return Err(AppError::Other(
                "Failed to copy image to clipboard via osascript".into(),
            ));
        }
    }

    #[cfg(target_os = "windows")]
    {
        // Write to temp file, then put file reference on clipboard.
        // Using SetFileDropList instead of SetImage avoids decoding the
        // image (much faster for large PNGs) and preserves metadata.
        let tmp_dir = std::env::temp_dir();
        let ext = match mime_type {
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            _ => "png",
        };
        let tmp_path = tmp_dir.join(format!("mooshie_clipboard.{}", ext));
        std::fs::write(&tmp_path, image_bytes)
            .map_err(|e| AppError::Other(format!("Failed to write temp file: {}", e)))?;
        clipboard_set_file_drop_win(&tmp_path)?;
        // Don't delete temp file — it must exist when the user pastes.
    }

    Ok(())
}

/// Public wrapper for `native_clipboard_write` — used by the web server.
pub fn native_clipboard_write_pub(image_bytes: &[u8], mime_type: &str) -> Result<(), AppError> {
    native_clipboard_write(image_bytes, mime_type)
}

/// Read image data from the native OS clipboard as PNG bytes.
/// Uses wl-paste/xclip on Linux, pbpaste on macOS, PowerShell on Windows.
pub fn native_clipboard_read_pub() -> Result<Vec<u8>, AppError> {
    native_clipboard_read()
}

fn native_clipboard_read() -> Result<Vec<u8>, AppError> {
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};

        let on_wayland = std::env::var("WAYLAND_DISPLAY").is_ok()
            || std::env::var("XDG_SESSION_TYPE")
                .map(|v| v == "wayland")
                .unwrap_or(false);

        let try_read = |program: &str, args: &[&str]| -> Result<Vec<u8>, String> {
            let output = Command::new(program)
                .args(args)
                .stdin(Stdio::null())
                .stderr(Stdio::piped())
                .output()
                .map_err(|e| format!("{} spawn failed: {}", program, e))?;

            if output.status.success() && !output.stdout.is_empty() {
                Ok(output.stdout)
            } else {
                Err(format!("{} failed or returned no data", program))
            }
        };

        let (primary, primary_args, fallback, fallback_args): (&str, Vec<&str>, &str, Vec<&str>) =
            if on_wayland {
                (
                    "wl-paste",
                    vec!["--type", "image/png"],
                    "xclip",
                    vec!["-selection", "clipboard", "-t", "image/png", "-o"],
                )
            } else {
                (
                    "xclip",
                    vec!["-selection", "clipboard", "-t", "image/png", "-o"],
                    "wl-paste",
                    vec!["--type", "image/png"],
                )
            };

        match try_read(primary, &primary_args) {
            Ok(bytes) => return Ok(bytes),
            Err(primary_err) => match try_read(fallback, &fallback_args) {
                Ok(bytes) => return Ok(bytes),
                Err(fallback_err) => {
                    return Err(AppError::Other(format!(
                        "No image in clipboard ({}: {} | {}: {})",
                        primary, primary_err, fallback, fallback_err
                    )));
                }
            },
        }
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::{Command, Stdio};

        // Use osascript to check if clipboard has an image and write it to temp
        let tmp_path = std::env::temp_dir().join(format!(
            "mooshie_clipboard_read-{}.png",
            uuid::Uuid::new_v4().simple()
        ));
        // Path passed as a run-handler argument, not spliced into the source.
        let status = Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "set imgData to the clipboard as «class PNGf»",
                "-e",
                "set f to open for access POSIX file (item 1 of argv) with write permission",
                "-e",
                "write imgData to f",
                "-e",
                "close access f",
                "-e",
                "end run",
            ])
            .arg(&tmp_path)
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .status()
            .map_err(|e| AppError::Other(format!("osascript failed: {}", e)))?;

        if status.success() {
            let bytes = std::fs::read(&tmp_path).map_err(|e| {
                AppError::Other(format!("Failed to read temp clipboard file: {}", e))
            })?;
            let _ = std::fs::remove_file(&tmp_path);
            if !bytes.is_empty() {
                return Ok(bytes);
            }
        }
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::Other("No image in clipboard".into()));
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        if let Some(bytes) = clipboard_read_image_win() {
            return Ok(bytes);
        }

        let tmp_path = std::env::temp_dir().join(format!(
            "mooshie_clipboard_read-{}.png",
            uuid::Uuid::new_v4().simple()
        ));
        // The path reaches PowerShell through the environment rather than
        // the command text, so an apostrophe in the profile path (O'Brien)
        // cannot end the quoted string.
        let script = "$img = Get-Clipboard -Format Image; if ($img) { $img.Save($env:MOOSHIE_CLIPBOARD_PATH, [System.Drawing.Imaging.ImageFormat]::Png) } else { exit 1 }";
        let status = Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .env("MOOSHIE_CLIPBOARD_PATH", &tmp_path)
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .status()
            .map_err(|e| AppError::Other(format!("PowerShell clipboard read failed: {}", e)))?;

        if status.success() {
            let bytes = std::fs::read(&tmp_path).map_err(|e| {
                AppError::Other(format!("Failed to read temp clipboard file: {}", e))
            })?;
            let _ = std::fs::remove_file(&tmp_path);
            if !bytes.is_empty() {
                return Ok(bytes);
            }
        }
        let _ = std::fs::remove_file(&tmp_path);
        Err(AppError::Other("No image in clipboard".into()))
    }
}

/// Public wrapper for `infer_image_mime` — used by the web server.
pub fn infer_image_mime_pub(bytes: &[u8], ext_hint: Option<&str>) -> &'static str {
    infer_image_mime(bytes, ext_hint)
}

/// Copy raw image bytes (PNG/JPEG/WebP) to the system clipboard.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn copy_bytes_to_clipboard(bytes: Vec<u8>, ext: String) -> Result<(), AppError> {
    let mime = infer_image_mime(&bytes, Some(&ext));
    native_clipboard_write(&bytes, mime)
}

/// Copy an image file to the system clipboard.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn copy_image_to_clipboard(file_path: String) -> Result<(), AppError> {
    let path = std::path::Path::new(&file_path);
    if !path.exists() {
        return Err(AppError::Other(format!("File not found: {}", file_path)));
    }

    let canonical = path
        .canonicalize()
        .map_err(|e| AppError::Other(e.to_string()))?;

    // On Windows, put the actual file on the clipboard as a file drop.
    // This is instant (no image decoding) and preserves PNG metadata.
    #[cfg(target_os = "windows")]
    {
        clipboard_set_file_drop_win(&canonical)
    }

    #[cfg(not(target_os = "windows"))]
    {
        let image_bytes = std::fs::read(&canonical)
            .map_err(|e| AppError::Other(format!("Failed to read image file: {}", e)))?;

        let ext_str = canonical
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase());
        let mime = infer_image_mime(&image_bytes, ext_str.as_deref());

        native_clipboard_write(&image_bytes, mime)
    }
}

/// Copy a gallery image to the system clipboard entirely on the Rust side.
/// JXL and WebP images are decoded once and encoded to a single
/// metadata-bearing PNG — no image bytes ever cross the IPC boundary (the old
/// flow shipped a multi-megabyte PNG over IPC four times), and PNG is the only
/// bitmap format every paste target understands. PNGs are put on the clipboard
/// straight from disk.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn copy_gallery_image_to_clipboard(
    filename: String,
    metadata: Option<std::collections::HashMap<String, String>>,
    metadata_mode: Option<String>,
) -> Result<(), AppError> {
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err(AppError::Other("Invalid filename".into()));
    }
    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    let path = resolve_desktop_gallery_path(&dir, &filename)
        .map_err(|e| AppError::Other(format!("{}: {}", e, filename)))?;

    if filename.ends_with(".jxl") || filename.ends_with(".webp") {
        let src_bytes = std::fs::read(&path)?;
        let _ = metadata_mode;
        let mode = crate::metadata::MetadataMode::Both;
        let params = metadata.filter(|m| !m.is_empty());
        let png_bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
            let decoded = decode_gallery_image(&src_bytes)?.into_rgba8();
            let (width, height) = (decoded.width(), decoded.height());
            let rgba = decoded.into_raw();
            // Prefer the metadata the frontend already holds; fall back to
            // whatever is embedded in the source file itself.
            let params = params.or_else(|| {
                crate::metadata::read_image_metadata(&src_bytes)
                    .ok()
                    .flatten()
            });
            match params {
                Some(p) => {
                    crate::metadata::encode_png_with_metadata_rgba8(&rgba, width, height, &p, mode)
                }
                None => {
                    let png = crate::jxl::encode_rgba8_png(&rgba, width, height)
                        .map_err(|e| e.to_string())?;
                    Ok(crate::metadata::ensure_iptc_ai_disclosure(&png))
                }
            }
        })
        .await
        .map_err(|e| AppError::Other(format!("Task panicked: {}", e)))?
        .map_err(AppError::Other)?;

        native_clipboard_write(&png_bytes, "image/png")
    } else {
        let canonical = path
            .canonicalize()
            .map_err(|e| AppError::Other(e.to_string()))?;

        #[cfg(target_os = "windows")]
        {
            clipboard_set_file_drop_win(&canonical)
        }

        #[cfg(not(target_os = "windows"))]
        {
            let image_bytes = std::fs::read(&canonical)
                .map_err(|e| AppError::Other(format!("Failed to read image file: {}", e)))?;

            let ext_str = canonical
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.to_ascii_lowercase());
            let mime = infer_image_mime(&image_bytes, ext_str.as_deref());

            native_clipboard_write(&image_bytes, mime)
        }
    }
}

/// Does an `/object_info/{class}` payload describe `node_class` with every name
/// in `required_inputs` present in its input spec?
///
/// A class name alone is not proof the node is the one we emit for: ComfyUI lets
/// two packages claim the same name (core wins), so `AnimaLLLiteApply` may exist
/// while taking a completely different input shape (#522). Checking the inputs
/// distinguishes them.
pub(crate) fn node_info_matches(
    info: &Value,
    node_class: &str,
    required_inputs: Option<&[String]>,
) -> bool {
    let Some(node) = info.get(node_class) else {
        return false;
    };
    let Some(required_inputs) = required_inputs else {
        return true;
    };
    let input = node.get("input");
    required_inputs.iter().all(|name| {
        ["required", "optional"].iter().any(|group| {
            input
                .and_then(|input| input.get(group))
                .and_then(|group| group.get(name))
                .is_some()
        })
    })
}

/// Check if a ComfyUI node class is available (used to detect custom node packages).
/// Pass `required_inputs` to also assert the node's input signature.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn check_node_available(
    state: State<'_, Arc<AppState>>,
    node_class: String,
    required_inputs: Option<Vec<String>>,
    worker_id: Option<u32>,
) -> Result<bool, AppError> {
    match state
        .api_get_for_worker(worker_id, &format!("/object_info/{}", node_class))
        .await
    {
        Ok(val) => Ok(node_info_matches(
            &val,
            &node_class,
            required_inputs.as_deref(),
        )),
        Err(_) => Ok(false),
    }
}

/// Resolve the uv binary path from the venv path.
/// Layout: {base}/bin/uv.exe and {base}/venv/ — so base = parent of venv_path.
fn resolve_uv_bin(venv_path: &str) -> std::path::PathBuf {
    let base = std::path::Path::new(venv_path)
        .parent()
        .unwrap_or(std::path::Path::new(venv_path));
    #[cfg(target_os = "windows")]
    {
        base.join("bin").join("uv.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        base.join("bin").join("uv")
    }
}

/// Public accessor for `resolve_uv_bin` — used by the browser-mode web server.
pub fn resolve_uv_bin_pub(venv_path: &str) -> std::path::PathBuf {
    resolve_uv_bin(venv_path)
}

/// Resolve the Python executable path from the venv path.
pub fn resolve_venv_python_bin(venv_path: &str) -> std::path::PathBuf {
    #[cfg(target_os = "windows")]
    {
        std::path::Path::new(venv_path)
            .join("Scripts")
            .join("python.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::path::Path::new(venv_path).join("bin").join("python")
    }
}

/// Validate a Python module name for `python -c "import <module>"`.
pub fn is_valid_python_module_name(module: &str) -> bool {
    let module = module.trim();
    !module.is_empty()
        && !module.starts_with('.')
        && !module.ends_with('.')
        && !module.contains("..")
        && module
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// Check if a custom node package is installed on disk (directory exists in custom_nodes/).
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn is_custom_node_installed(
    state: State<'_, Arc<AppState>>,
    node_name: String,
) -> Result<bool, AppError> {
    // One plain directory name, so this cannot probe paths outside custom_nodes.
    if !is_safe_path_component(&node_name) {
        return Err(AppError::Other("Invalid custom node name".into()));
    }
    let config = state.config.read().await;
    let target_dir = std::path::Path::new(&config.comfyui_path)
        .join("custom_nodes")
        .join(&node_name);
    Ok(target_dir.exists())
}

/// Whether the RIFE frame-interpolation pack and its `rife49.pth` checkpoint
/// are both present on disk.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn is_rife_installed(state: State<'_, Arc<AppState>>) -> Result<bool, AppError> {
    let comfyui_path = state.config.read().await.comfyui_path.clone();
    Ok(crate::comfyui::nodes::is_rife_installed(&comfyui_path))
}

/// Install the RIFE frame-interpolation pack and its checkpoint, driven by the
/// video settings panel the first time the user enables 2x interpolation.
/// Emits `install:progress` events with the same shape as `install_custom_node`.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn install_rife(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), AppError> {
    let (comfyui_path, venv_path, network_proxy, pip_index_url) = {
        let config = state.config.read().await;
        (
            config.comfyui_path.clone(),
            config.venv_path.clone(),
            config.network_proxy.clone(),
            config.pip_index_url.clone(),
        )
    };

    let emit_progress = |step: &str, message: &str, done: bool| {
        let _ = app.emit(
            "install:progress",
            serde_json::json!({
                "node_name": "ComfyUI-Frame-Interpolation",
                "step": step,
                "message": message,
                "done": done,
            }),
        );
    };

    let result = crate::comfyui::nodes::install_rife(
        &state.http_client,
        &comfyui_path,
        &venv_path,
        network_proxy.as_deref(),
        pip_index_url.as_deref(),
        &emit_progress,
    )
    .await;

    if let Err(e) = &result {
        emit_progress("error", e, true);
    }
    result.map_err(AppError::Other)
}

/// Whether the MiniMax-H3 Turbo node pack is present. The adapter file itself
/// is a regular LoRA download, so the panel checks the model list for it.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn is_h3_turbo_installed(state: State<'_, Arc<AppState>>) -> Result<bool, AppError> {
    let comfyui_path = state.config.read().await.comfyui_path.clone();
    Ok(crate::comfyui::nodes::is_h3_turbo_installed(&comfyui_path))
}

/// Install the MiniMax-H3 Turbo node pack, driven by the video settings panel
/// the first time the user ticks the Turbo LoRA. Emits `install:progress`
/// events with the same shape as `install_custom_node`.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn install_h3_turbo(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), AppError> {
    let (comfyui_path, venv_path, network_proxy, pip_index_url) = {
        let config = state.config.read().await;
        (
            config.comfyui_path.clone(),
            config.venv_path.clone(),
            config.network_proxy.clone(),
            config.pip_index_url.clone(),
        )
    };

    let emit_progress = |step: &str, message: &str, done: bool| {
        let _ = app.emit(
            "install:progress",
            serde_json::json!({
                "node_name": "ComfyUI-MiniMax-H3-Turbo",
                "step": step,
                "message": message,
                "done": done,
            }),
        );
    };

    let result = crate::comfyui::nodes::install_h3_turbo(
        &comfyui_path,
        &venv_path,
        network_proxy.as_deref(),
        pip_index_url.as_deref(),
        &emit_progress,
    )
    .await;

    if let Err(e) = &result {
        emit_progress("error", e, true);
    }
    result.map_err(AppError::Other)
}

/// VDN availability in the connected ComfyUI, including checkpoint discovery.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_h3_vdn_status(
    precision: Option<crate::comfyui::h3_vdn::VdnPrecision>,
    state: State<'_, Arc<AppState>>,
) -> Result<crate::comfyui::h3_vdn::VdnStatus, AppError> {
    Ok(state.h3_vdn_status(precision.unwrap_or_default()).await)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn install_h3_vdn(
    precision: Option<crate::comfyui::h3_vdn::VdnPrecision>,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), AppError> {
    let emit = |step: &str, message: &str, done: bool| {
        let _ = app.emit("install:progress", serde_json::json!({
            "node_name": crate::comfyui::h3_vdn::PACKAGE, "step": step, "message": message, "done": done
        }));
    };
    let result = state
        .install_h3_vdn(precision.unwrap_or_default(), &emit)
        .await;
    if let Err(error) = &result {
        emit("error", error, true);
    }
    result.map_err(AppError::Other)
}

/// Whether the MiniMax-H3 TeaCache node pack is present.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn is_h3_teacache_installed(state: State<'_, Arc<AppState>>) -> Result<bool, AppError> {
    let comfyui_path = state.config.read().await.comfyui_path.clone();
    Ok(crate::comfyui::nodes::is_h3_teacache_installed(
        &comfyui_path,
    ))
}

/// Install the MiniMax-H3 TeaCache node pack, driven by the video settings
/// panel the first time the user enables the toggle. Emits `install:progress`
/// events with the same shape as `install_custom_node`.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn install_h3_teacache(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), AppError> {
    let (comfyui_path, venv_path, network_proxy, pip_index_url) = {
        let config = state.config.read().await;
        (
            config.comfyui_path.clone(),
            config.venv_path.clone(),
            config.network_proxy.clone(),
            config.pip_index_url.clone(),
        )
    };

    let emit_progress = |step: &str, message: &str, done: bool| {
        let _ = app.emit(
            "install:progress",
            serde_json::json!({
                "node_name": "ComfyUI-MiniMaxH3-TeaCache",
                "step": step,
                "message": message,
                "done": done,
            }),
        );
    };

    let result = crate::comfyui::nodes::install_h3_teacache(
        &comfyui_path,
        &venv_path,
        network_proxy.as_deref(),
        pip_index_url.as_deref(),
        &emit_progress,
    )
    .await;

    if let Err(e) = &result {
        emit_progress("error", e, true);
    }
    result.map_err(AppError::Other)
}

/// Install a custom node from a git repository into ComfyUI's custom_nodes directory.
/// Emits `install:progress` events with { node_name, step, message, done } for live progress.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn install_custom_node(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    git_url: String,
    node_name: String,
) -> Result<(), AppError> {
    let (comfyui_path, venv_path, network_proxy, pip_index_url) = {
        let config = state.config.read().await;
        (
            config.comfyui_path.clone(),
            config.venv_path.clone(),
            config.network_proxy.clone(),
            config.pip_index_url.clone(),
        )
    };
    let network_proxy = network_proxy.as_deref();
    let pip_index_url = pip_index_url.as_deref();
    let custom_nodes_dir = std::path::Path::new(&comfyui_path).join("custom_nodes");
    let target_dir = custom_nodes_dir.join(&node_name);

    let emit_progress = |step: &str, message: &str, done: bool| {
        let _ = app.emit(
            "install:progress",
            serde_json::json!({
                "node_name": node_name,
                "step": step,
                "message": message,
                "done": done,
            }),
        );
    };

    if target_dir.exists() {
        emit_progress("done", "Already installed", true);
        return Ok(());
    }

    // git clone — stream stderr for progress (git writes progress to stderr)
    emit_progress("clone", &format!("Cloning {}...", node_name), false);

    let mut git_cmd = tokio_command_no_window("git");
    git_cmd
        .args([
            "clone",
            "--progress",
            &git_url,
            target_dir.to_string_lossy().as_ref(),
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    crate::comfyui::nodes::apply_network_proxy(&mut git_cmd, network_proxy);
    let mut child = git_cmd
        .spawn()
        .map_err(|e| AppError::Other(format!("git clone failed to start: {}", e)))?;

    // Read stderr in background for progress lines
    if let Some(stderr) = child.stderr.take() {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let app_clone = app.clone();
        let node_name_clone = node_name.clone();
        tokio::spawn(async move {
            let reader = BufReader::new(stderr);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let trimmed = line.trim().to_string();
                if !trimmed.is_empty() {
                    let _ = app_clone.emit(
                        "install:progress",
                        serde_json::json!({
                            "node_name": node_name_clone,
                            "step": "clone",
                            "message": trimmed,
                            "done": false,
                        }),
                    );
                }
            }
        });
    }

    let status = child
        .wait()
        .await
        .map_err(|e| AppError::Other(format!("git clone failed: {}", e)))?;

    if !status.success() {
        emit_progress("error", "git clone failed", true);
        return Err(AppError::Other("git clone failed".to_string()));
    }

    // pip install -r requirements.txt if it exists
    let req_file = target_dir.join("requirements.txt");
    if req_file.exists() {
        emit_progress("pip", "Installing Python dependencies...", false);

        let uv_path = resolve_uv_bin(&venv_path);

        let mut pip_child = if uv_path.exists() {
            let mut cmd = tokio_command_no_window(&uv_path);
            cmd.args(["pip", "install", "-r", &req_file.to_string_lossy()])
                .env("VIRTUAL_ENV", &venv_path)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            crate::comfyui::nodes::apply_pip_install_options(
                &mut cmd,
                true,
                network_proxy,
                pip_index_url,
            )?;
            cmd.spawn()
                .map_err(|e| AppError::Other(format!("uv pip install failed to start: {}", e)))?
        } else {
            let venv_base = std::path::Path::new(&venv_path);
            #[cfg(target_os = "windows")]
            let pip_path = venv_base.join("Scripts").join("pip.exe");
            #[cfg(not(target_os = "windows"))]
            let pip_path = venv_base.join("bin").join("pip");

            let mut cmd = tokio_command_no_window(&pip_path);
            cmd.args(["install", "-r", &req_file.to_string_lossy()])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            crate::comfyui::nodes::apply_pip_install_options(
                &mut cmd,
                false,
                network_proxy,
                pip_index_url,
            )?;
            cmd.spawn()
                .map_err(|e| AppError::Other(format!("pip install failed to start: {}", e)))?
        };

        // Stream pip stdout for progress
        if let Some(stdout) = pip_child.stdout.take() {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let app_clone = app.clone();
            let node_name_clone = node_name.clone();
            tokio::spawn(async move {
                let reader = BufReader::new(stdout);
                let mut lines = reader.lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim().to_string();
                    if !trimmed.is_empty() {
                        let _ = app_clone.emit(
                            "install:progress",
                            serde_json::json!({
                                "node_name": node_name_clone,
                                "step": "pip",
                                "message": trimmed,
                                "done": false,
                            }),
                        );
                    }
                }
            });
        }

        let pip_status = pip_child
            .wait()
            .await
            .map_err(|e| AppError::Other(format!("pip install failed: {}", e)))?;

        if !pip_status.success() {
            emit_progress(
                "error",
                "pip install failed (some features may not work)",
                false,
            );
            log::warn!("pip install requirements failed for {}", node_name);
        }
    }

    emit_progress(
        "done",
        &format!("{} installed successfully", node_name),
        true,
    );

    // Emit event so frontend knows to restart ComfyUI
    let _ = app.emit("custom_node:installed", &node_name);
    Ok(())
}

/// Install a pip package into the ComfyUI virtual environment.
/// Used to lazily install dependencies that are only needed for optional features
/// (e.g. `ultralytics` for face fix).
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn install_pip_package(
    state: State<'_, Arc<AppState>>,
    package: String,
) -> Result<(), AppError> {
    let (venv_path, network_proxy, pip_index_url) = {
        let config = state.config.read().await;
        (
            config.venv_path.clone(),
            config.network_proxy.clone(),
            config.pip_index_url.clone(),
        )
    };
    let network_proxy = network_proxy.as_deref();
    let pip_index_url = pip_index_url.as_deref();

    let uv_path = resolve_uv_bin(&venv_path);

    let output = if uv_path.exists() {
        let mut cmd = tokio_command_no_window(&uv_path);
        cmd.args(["pip", "install", &package])
            .env("VIRTUAL_ENV", &venv_path);
        crate::comfyui::nodes::apply_pip_install_options(
            &mut cmd,
            true,
            network_proxy,
            pip_index_url,
        )?;
        cmd.output()
            .await
            .map_err(|e| AppError::Other(format!("uv pip install failed to start: {}", e)))?
    } else {
        // Fallback to venv pip
        let venv_base = std::path::Path::new(&venv_path);
        #[cfg(target_os = "windows")]
        let pip_path = venv_base.join("Scripts").join("pip.exe");
        #[cfg(not(target_os = "windows"))]
        let pip_path = venv_base.join("bin").join("pip");

        let mut cmd = tokio_command_no_window(&pip_path);
        cmd.args(["install", &package]);
        crate::comfyui::nodes::apply_pip_install_options(
            &mut cmd,
            false,
            network_proxy,
            pip_index_url,
        )?;
        cmd.output()
            .await
            .map_err(|e| AppError::Other(format!("pip install failed to start: {}", e)))?
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Other(format!(
            "pip install {} failed: {}",
            package, stderr
        )));
    }

    log::info!("Installed pip package: {}", package);
    Ok(())
}

/// Verify that a Python module can be imported inside the ComfyUI virtual environment.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn check_python_import(
    state: State<'_, Arc<AppState>>,
    module: String,
) -> Result<bool, AppError> {
    let module = module.trim().to_string();
    if !is_valid_python_module_name(&module) {
        return Err(AppError::Other("Invalid module name".into()));
    }

    let venv_path = {
        let config = state.config.read().await;
        config.venv_path.clone()
    };

    let python_path = resolve_venv_python_bin(&venv_path);
    let output = tokio_command_no_window(&python_path)
        .args(["-c", &format!("import {}", module)])
        .output()
        .await
        .map_err(|e| AppError::Other(format!("python import check failed to start: {}", e)))?;

    Ok(output.status.success())
}

/// Search for a model file by SHA256 hash (full or AutoV2) within a model category directory.
/// Returns the filename if found, or null if no match.
/// Note: this hashes each file in the directory, so it may take a while for large collections.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn find_model_by_hash(
    state: State<'_, Arc<AppState>>,
    category: String,
    hash: String,
) -> Result<Option<String>, AppError> {
    if !is_safe_path_component(&category) {
        return Err(AppError::Other("Invalid model category".into()));
    }

    let comfyui_path = {
        let config = state.config.read().await;
        config.comfyui_path.clone()
    };
    if comfyui_path.is_empty() {
        return Ok(None);
    }
    let models_dir = std::path::Path::new(&comfyui_path)
        .join("models")
        .join(&category);

    if !models_dir.exists() {
        return Ok(None);
    }

    let needle = hash.to_uppercase();
    let is_autov2 = needle.len() == 10;

    // Hashing multi-GB checkpoints is blocking I/O; keep it off the async runtime.
    tokio::task::spawn_blocking(move || {
        let entries = std::fs::read_dir(&models_dir)?;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if !(name.ends_with(".safetensors") || name.ends_with(".ckpt")) {
                continue;
            }
            if let Ok(h) = full_sha256(&path) {
                let matches = if is_autov2 {
                    autov2_hash(&h) == needle
                } else {
                    h == needle
                };
                if matches {
                    return Ok(Some(name));
                }
            }
        }
        Ok::<_, AppError>(None)
    })
    .await
    .map_err(|e| AppError::Other(format!("Hash task failed: {}", e)))?
}

/// Compute the full SHA256 hash of a model file (uppercase hex, CivitAI-compatible).
/// Also returns the AutoV2 hash (first 10 chars).
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn hash_model_file(
    state: State<'_, Arc<AppState>>,
    category: String,
    filename: String,
) -> Result<ModelHashResult, AppError> {
    if !is_safe_path_component(&category) {
        return Err(AppError::Other("Invalid model category".into()));
    }
    if !is_safe_relative_model_path(&filename) {
        return Err(AppError::Other("Invalid model filename".into()));
    }

    let comfyui_path = {
        let config = state.config.read().await;
        config.comfyui_path.clone()
    };
    if comfyui_path.is_empty() {
        return Err(AppError::Other("ComfyUI path not configured".into()));
    }
    let path = std::path::Path::new(&comfyui_path)
        .join("models")
        .join(&category)
        .join(&filename);

    if !path.is_file() {
        return Err(AppError::Other(format!("File not found: {}", filename)));
    }
    let sha256 = tokio::task::spawn_blocking(move || full_sha256(&path))
        .await
        .map_err(|e| AppError::Other(format!("Hash task failed: {}", e)))??;
    let autov2 = autov2_hash(&sha256);
    Ok(ModelHashResult { sha256, autov2 })
}

/// A CivitAI model-version hash: AutoV1/AutoV2/CRC32/Blake3/SHA256 are all hex,
/// 8 to 64 characters. It is placed in the URL path, so nothing else passes.
pub(crate) fn is_valid_civitai_hash(hash: &str) -> bool {
    (8..=64).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

async fn civitai_lookup_hash_value(state: &Arc<AppState>, hash: &str) -> Result<Value, AppError> {
    if !is_valid_civitai_hash(hash) {
        return Err(AppError::Other("Invalid model hash".into()));
    }
    let api_key = state.config.read().await.civitai_key();
    let url = format!("https://civitai.com/api/v1/model-versions/by-hash/{}", hash);
    let client = state.civitai_http_client().await?;
    let mut req = client.get(&url).header("User-Agent", "MooshieUI/0.3.9");
    if let Some(key) = api_key.filter(|v| !v.trim().is_empty()) {
        req = req.bearer_auth(key);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| AppError::Other(format!("CivitAI request failed: {}", e.without_url())))?;

    if resp.status() == 404 {
        return Err(AppError::Other("Model not found on CivitAI".into()));
    }
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "CivitAI returned status {}",
            resp.status()
        )));
    }

    let data: Value = resp
        .json()
        .await
        .map_err(|e| AppError::Other(format!("Failed to parse CivitAI response: {}", e)))?;
    Ok(data)
}

/// CivitAI `nsfwLevel` bits for R, X and XXX (1 is PG, 2 is PG-13).
const CIVITAI_MATURE_LEVEL_BITS: u64 = 4 | 8 | 16;

/// Whether a CivitAI model-version payload (from `/model-versions/by-hash`)
/// belongs to a mature model. Mature model pages only open on civitai.red,
/// so the frontend uses this to pick the "Open on CivitAI" host.
pub(crate) fn civitai_version_is_mature(data: &Value) -> bool {
    let model = data.get("model");
    if model
        .and_then(|m| m.get("nsfw"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return true;
    }
    model
        .and_then(|m| m.get("nsfwLevel"))
        .or_else(|| data.get("nsfwLevel"))
        .and_then(|v| v.as_u64())
        .is_some_and(|level| level & CIVITAI_MATURE_LEVEL_BITS != 0)
}

#[cfg(test)]
mod civitai_mature_tests {
    use super::civitai_version_is_mature;
    use serde_json::json;

    #[test]
    fn nsfw_flag_on_model_is_mature() {
        assert!(civitai_version_is_mature(
            &json!({ "model": { "name": "x", "nsfw": true } })
        ));
    }

    #[test]
    fn sfw_model_is_not_mature() {
        assert!(!civitai_version_is_mature(
            &json!({ "model": { "nsfw": false }, "nsfwLevel": 1 })
        ));
        assert!(!civitai_version_is_mature(&json!({ "nsfwLevel": 2 })));
        assert!(!civitai_version_is_mature(&json!({})));
    }

    #[test]
    fn r_or_higher_level_is_mature() {
        assert!(civitai_version_is_mature(&json!({ "nsfwLevel": 4 })));
        assert!(civitai_version_is_mature(
            &json!({ "model": { "nsfwLevel": 1 | 16 } })
        ));
        assert!(civitai_version_is_mature(
            &json!({ "model": { "nsfw": false }, "nsfwLevel": 8 })
        ));
    }
}

/// Parse a CivitAI image id from a numeric string or `https://civitai.com/images/{id}` URL.
pub(crate) fn parse_civitai_image_id_pub(image_ref: &str) -> Result<u64, AppError> {
    parse_civitai_image_id(image_ref)
}

fn parse_civitai_image_id(image_ref: &str) -> Result<u64, AppError> {
    let trimmed = image_ref.trim();
    if let Ok(id) = trimmed.parse::<u64>() {
        return Ok(id);
    }
    const MARKER: &str = "/images/";
    if let Some(pos) = trimmed.find(MARKER) {
        let rest = &trimmed[pos + MARKER.len()..];
        let id_str = rest.split(&['/', '?', '#'][..]).next().unwrap_or("").trim();
        if let Ok(id) = id_str.parse::<u64>() {
            return Ok(id);
        }
    }
    Err(AppError::Other(format!(
        "Could not parse CivitAI image id from {:?}",
        image_ref
    )))
}

fn is_allowed_civitai_image_host(host: &str) -> bool {
    // Accept civitai.com and any of its subdomains (image.civitai.com,
    // cdn.civitai.com, and any future image host CivitAI introduces). The
    // trailing-dot match keeps look-alikes like "civitai.com.evil.test" out.
    let host = host.to_ascii_lowercase();
    host == "civitai.com" || host.ends_with(".civitai.com")
}

pub(crate) fn parse_civitai_image_url(url: &str) -> Result<reqwest::Url, AppError> {
    let parsed = reqwest::Url::parse(url.trim())
        .map_err(|e| AppError::Other(format!("Invalid CivitAI image URL: {}", e)))?;
    if parsed.scheme() != "https" {
        return Err(AppError::Other("CivitAI image URL must use HTTPS".into()));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::Other("CivitAI image URL is missing a host".into()))?;
    if !is_allowed_civitai_image_host(host) {
        return Err(AppError::Other(
            "Only CivitAI image URLs can be used as sidecar thumbnails".into(),
        ));
    }
    Ok(parsed)
}

pub(crate) async fn fetch_civitai_image_bytes(
    state: &AppState,
    url: &str,
) -> Result<Vec<u8>, AppError> {
    // Reuse the shared no-redirect client (or CivitAI proxy twin) so redirects
    // stay manual (the token is gated per-host below) while still benefiting
    // from connection pooling.
    let client = state.civitai_http_client_no_redirect().await?;
    // The initial URL must be a CivitAI host so this command can't be turned into
    // a generic server-side fetch primitive (it is reachable through browser-mode
    // LAN auth and carries the user's CivitAI token).
    let mut current = parse_civitai_image_url(url)?;
    let civitai_api_key = state.config.read().await.civitai_key();

    for _ in 0..5 {
        // CivitAI redirects image requests to its CDN, which is not on a
        // civitai.com host. Only attach the user's token while we are still on a
        // CivitAI host so it can never leak to the CDN or any other origin.
        let on_civitai_host = current
            .host_str()
            .map(is_allowed_civitai_image_host)
            .unwrap_or(false);
        let mut req = client
            .get(current.clone())
            .header("User-Agent", "MooshieUI/0.5.7");
        if on_civitai_host {
            if let Some(key) = civitai_api_key.as_ref().filter(|v| !v.trim().is_empty()) {
                req = req.bearer_auth(key);
            }
        }

        let resp = req
            .send()
            .await
            .map_err(|e| AppError::Other(format!("Image fetch failed: {}", e.without_url())))?;
        if resp.status().is_redirection() {
            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .ok_or_else(|| AppError::Other("Image fetch redirect missing Location".into()))?
                .to_str()
                .map_err(|_| AppError::Other("Image fetch redirect Location is invalid".into()))?;
            current = current
                .join(location)
                .map_err(|e| AppError::Other(format!("Image fetch redirect invalid: {}", e)))?;
            // Follow the redirect to CivitAI's CDN, but keep it HTTPS-only so a
            // redirect can never reach an internal http service. The token is
            // gated on the host check above, not on the target being CivitAI.
            if current.scheme() != "https" {
                return Err(AppError::Other(
                    "CivitAI image redirect must use HTTPS".into(),
                ));
            }
            continue;
        }
        if !resp.status().is_success() {
            return Err(AppError::Other(format!(
                "Image fetch returned HTTP {}",
                resp.status()
            )));
        }
        return resp
            .bytes()
            .await
            .map(|bytes| bytes.to_vec())
            .map_err(|e| AppError::Other(format!("Failed to read image bytes: {}", e)));
    }

    Err(AppError::Other("Image fetch had too many redirects".into()))
}

#[cfg(test)]
mod sidecar_thumbnail_tests {
    use super::*;

    #[test]
    fn sidecar_image_url_allows_civitai_image_hosts() {
        assert!(parse_civitai_image_url("https://image.civitai.com/example.jpeg").is_ok());
        assert!(parse_civitai_image_url("https://cdn.civitai.com/example.png").is_ok());
        assert!(parse_civitai_image_url("https://civitai.com/images/123").is_ok());
        // Any civitai.com subdomain is accepted so new image hosts keep working.
        assert!(parse_civitai_image_url("https://imagecache.civitai.com/example.jpeg").is_ok());
    }

    #[test]
    fn sidecar_image_url_rejects_non_civitai_and_non_https_targets() {
        assert!(parse_civitai_image_url("http://image.civitai.com/example.jpeg").is_err());
        assert!(parse_civitai_image_url("http://127.0.0.1:8188/view").is_err());
        assert!(parse_civitai_image_url("https://169.254.169.254/latest/meta-data").is_err());
        assert!(parse_civitai_image_url("https://civitai.com.evil.test/example.png").is_err());
    }

    #[test]
    fn cached_image_fetch_uses_same_civitai_only_url_policy() {
        // `fetch_cached_image` is exposed through browser-mode LAN auth; this
        // policy must keep it from becoming a server-side request primitive.
        assert!(parse_civitai_image_url("https://www.civitai.com/images/123").is_ok());
        assert!(parse_civitai_image_url("https://localhost/admin").is_err());
        assert!(parse_civitai_image_url("file:///etc/passwd").is_err());
    }
}

/// Look up a CivitAI image by id (or image page URL) and return generation metadata when available.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn civitai_lookup_image(
    state: State<'_, Arc<AppState>>,
    image_ref: String,
) -> Result<Value, AppError> {
    let image_id = parse_civitai_image_id(&image_ref)?;
    let api_key = state.config.read().await.civitai_key();
    let url = format!(
        "https://civitai.com/api/v1/images?imageId={}&withMeta=true",
        image_id
    );
    let client = state.civitai_http_client().await?;
    let mut req = client.get(&url).header("User-Agent", "MooshieUI/0.5.7");
    if let Some(key) = api_key.filter(|v| !v.trim().is_empty()) {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await.map_err(|e| {
        AppError::Other(format!("CivitAI image lookup failed: {}", e.without_url()))
    })?;

    if resp.status() == 404 {
        return Err(AppError::Other("Image not found on CivitAI".into()));
    }
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "CivitAI returned status {}",
            resp.status()
        )));
    }

    let data: Value = resp
        .json()
        .await
        .map_err(|e| AppError::Other(format!("Failed to parse CivitAI response: {}", e)))?;
    Ok(data)
}

/// Write a PNG sidecar preview next to a checkpoint or LoRA file (`{stem}.png`).
pub(crate) async fn save_model_sidecar_thumbnail_inner(
    state: &AppState,
    category: &str,
    filename: &str,
    image_url: Option<&str>,
    gallery_filename: Option<&str>,
    gallery_dir: Option<&std::path::Path>,
) -> Result<(), AppError> {
    let (comfyui_path, extra_model_paths) = {
        let config = state.config.read().await;
        if config.comfyui_path.is_empty() {
            return Err(AppError::Other("ComfyUI path not configured".into()));
        }
        (
            config.comfyui_path.clone(),
            config.extra_model_paths.clone(),
        )
    };

    let path = resolve_model_path(
        &comfyui_path,
        extra_model_paths.as_deref(),
        category,
        filename,
    )
    .ok_or_else(|| AppError::Other(format!("Model file not found: {}", filename)))?;
    // The sidecar is `{stem}.png` beside the target, so the target has to be a
    // real model file: otherwise `filename=foo.png` would overwrite foo.png
    // itself, and any other file in the model folders could get a sibling.
    if !is_model_sidecar_target(&path) {
        return Err(AppError::Other(format!("Not a model file: {}", filename)));
    }

    let bytes = if let Some(gf) = gallery_filename.filter(|s| !s.is_empty()) {
        if let Some(dir) = gallery_dir {
            load_gallery_image_png_from_dir(dir, gf).await?
        } else {
            load_gallery_image_png_inner(gf.to_string()).await?
        }
    } else if let Some(url) = image_url.filter(|s| !s.is_empty()) {
        fetch_civitai_image_bytes(state, url).await?
    } else {
        return Err(AppError::Other(
            "Provide image_url or gallery_filename".into(),
        ));
    };

    let model_dir = path
        .parent()
        .ok_or_else(|| AppError::Other("Model path has no parent directory".into()))?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| AppError::Other("Invalid model filename".into()))?;

    let out_path = model_dir.join(format!("{}.png", stem));
    let img = image::load_from_memory(&bytes)
        .map_err(|e| AppError::Other(format!("Failed to decode image: {}", e)))?;
    img.save(&out_path)
        .map_err(|e| AppError::Other(format!("Failed to write sidecar thumbnail: {}", e)))?;

    Ok(())
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn save_model_sidecar_thumbnail(
    state: State<'_, Arc<AppState>>,
    category: String,
    filename: String,
    image_url: Option<String>,
    gallery_filename: Option<String>,
) -> Result<(), AppError> {
    save_model_sidecar_thumbnail_inner(
        state.inner(),
        &category,
        &filename,
        image_url.as_deref(),
        gallery_filename.as_deref(),
        None,
    )
    .await
}

/// Look up a model on CivitAI by its hash (SHA256 or AutoV2).
/// Returns the CivitAI model version info if found.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn civitai_lookup_hash(
    state: State<'_, Arc<AppState>>,
    hash: String,
) -> Result<Value, AppError> {
    civitai_lookup_hash_value(state.inner(), &hash).await
}

pub(crate) fn sidecar_metadata_path(
    path: &std::path::Path,
    suffix: &str,
) -> Option<std::path::PathBuf> {
    let parent = path.parent()?;
    let stem = path.file_stem()?.to_str()?;
    Some(parent.join(format!("{}{}", stem, suffix)))
}

fn is_sdxl_like_family(family: &str) -> bool {
    matches!(family, "sdxl" | "illustrious" | "pony")
}

/// Anima / Wan2.1 fine-tunes (e.g. animayume) generally ship without ModelSpec
/// or sidecar metadata — keep the legacy filename heuristics for them so they
/// never depend on sidecar or hash lookups.
fn text_has_marker_token(text: &str, marker: &str) -> bool {
    text.match_indices(marker).any(|(idx, _)| {
        let before_is_boundary = text[..idx]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        let after_idx = idx + marker.len();
        let after_is_boundary = text[after_idx..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        before_is_boundary && after_is_boundary
    })
}

fn text_indicates_anima(text: &str) -> bool {
    let name = text.trim().to_lowercase();
    if name.contains("nanosaur") || name.contains("mugen") {
        return false;
    }
    name.contains("animayume")
        || text_has_marker_token(&name, "anima")
        || text_has_marker_token(&name, "yume")
}

fn filename_indicates_anima(filename: &str) -> bool {
    text_indicates_anima(filename)
}

fn filename_indicates_illustrious(filename: &str) -> bool {
    let lower = filename.trim().to_lowercase();
    if lower.contains("noobai") || lower.contains("illustrious") {
        return true;
    }
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .any(|token| {
            matches!(token, "ilxl" | "illu" | "noob" | "noobxl")
                || (token.len() >= 4 && token.ends_with("illu"))
        })
}

/// FLUX 3 Image Klein, from a lowercase filename or CivitAI base-model name.
///
/// Black Forest Labs ships `flux3-image-klein[-base]-*` and
/// `flux3_image_klein_{sd,base}_*`; community GGUF repos use `FLUX.3-Image-Klein`.
/// The distilled checkpoint is the default: only a `base` marker selects the
/// undistilled one. A file whose name says neither is still corrected by its
/// tensor keys (`ref_time_in` exists only in the distilled flow-map model).
fn flux3_klein_family_from_text(lower: &str) -> Option<&'static str> {
    let is_flux3 = ["flux3", "flux-3", "flux.3", "flux_3", "flux 3"]
        .iter()
        .any(|marker| lower.contains(marker));
    if !is_flux3 || !lower.contains("klein") {
        return None;
    }
    Some(if lower.contains("base") {
        "flux3kleinbase"
    } else {
        "flux3klein"
    })
}

/// MiniMax H3, the audio-video model (FL2VA / Ref2VA), from lowercased text:
/// a CivitAI base model ("MiniMax H3"), a trainer's base-model tag
/// ("minimax_h3_ref2va") or a filename ("camera_motion_h3_lora_v1",
/// "H3_StereoDepth_FL2VA"). MiniMax-H3-Image shares the DiT but not the task,
/// so anything naming "image" is left alone.
pub(crate) fn minimax_h3_video_from_text(lower: &str) -> bool {
    if lower.contains("image") {
        return false;
    }
    if lower.contains("minimax") && lower.contains("h3") {
        return true;
    }
    let mut tokens = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty());
    tokens.any(|t| matches!(t, "h3" | "minimaxh3" | "fl2va" | "ref2va"))
}

fn model_family_from_base_model(base_model: &str) -> &'static str {
    let bm = base_model.trim().to_lowercase();
    if bm.is_empty() {
        return "unknown";
    }
    // Registered architectures first: they are the specific ones.
    if let Some(family) = crate::architectures::family_from_text(&bm) {
        return family;
    }

    if bm.contains("nanosaur") {
        return "nanosaur";
    }
    if minimax_h3_video_from_text(&bm) {
        return "minimaxh3";
    }
    if let Some(family) = flux3_klein_family_from_text(&bm) {
        return family;
    }
    if bm == "flux.2 d" {
        return "flux2d";
    }
    if bm == "flux.1 krea" {
        return "flux1krea";
    }
    if bm == "flux.1 s" {
        return "flux1s";
    }
    if bm == "flux.1 d" {
        return "flux1d";
    }
    if bm == "zimageturbo" {
        return "zit";
    }
    if bm == "zimagebase" {
        return "zib";
    }
    // Qwen Image Edit variants must be checked before the generic "qwen" bucket.
    // Plus (2509/2511, multi-image) is the more specific match.
    if bm.contains("qwen")
        && (bm.contains("edit plus")
            || bm.contains("edit-plus")
            || bm.contains("edit_plus")
            || bm.contains("editplus")
            || bm.contains("2509")
            || bm.contains("2511"))
    {
        return "qwen_edit_plus";
    }
    if bm.contains("qwen") && bm.contains("edit") {
        return "qwen_edit";
    }
    if bm.contains("qwen") {
        return "qwen";
    }
    if bm == "ideogram 4.0" {
        return "ideogram4";
    }
    if bm == "krea 2" {
        return "krea2";
    }
    // Wan Video bases are Anima fine-tunes in practice (animayume etc.) — keep
    // the legacy CivitAI baseModel → anima mapping.
    if bm.contains("wan video") || bm.contains("wan 2") || bm.contains("wan2") || bm == "wan" {
        return "anima";
    }
    if text_indicates_anima(&bm) {
        return "anima";
    }
    if bm.contains("illustrious") || bm.contains("noobai") {
        return "illustrious";
    }
    if bm.contains("pony") {
        return "pony";
    }
    if bm.contains("chroma") {
        return "chroma";
    }
    if bm.contains("kontext") {
        return "flux1kontext";
    }
    if bm.contains("flux") {
        return "flux";
    }
    if bm.contains("auraflow") || bm.contains("aura flow") {
        return "auraflow";
    }
    if bm.contains("hunyuan") {
        return "hunyuandit";
    }
    if bm.contains("mugen") {
        return "mugen";
    }
    if bm.contains("stable diffusion xl") || bm.contains("sdxl") || bm.contains("xl 1.0") {
        return "sdxl";
    }
    if bm.contains("stable diffusion 1.5")
        || bm.contains("sd 1.5")
        || bm.contains("sd15")
        || bm.contains("sd_15")
        || bm.contains("1.5")
    {
        return "sd15";
    }

    "unknown"
}

fn model_family_from_filename(filename: &str) -> Option<&'static str> {
    let name = filename.trim().to_lowercase();
    if name.is_empty() {
        return None;
    }
    // Registered architectures first: they are the specific ones.
    if let Some(family) = crate::architectures::family_from_text(&name) {
        return Some(family);
    }

    if name.contains("nanosaur") {
        return Some("nanosaur");
    }
    if minimax_h3_video_from_text(&name) {
        return Some("minimaxh3");
    }
    // FLUX 3 Image Klein before every Flux 2 matcher: its filenames carry
    // "flux" and "klein", which the 9b/4b token tests below would otherwise
    // misread once a quantisation suffix adds a stray digit.
    if let Some(family) = flux3_klein_family_from_text(&name) {
        return Some(family);
    }
    // Flux.2 Klein is registered (architectures/flux2_klein.rs) and matched
    // above, so a remaining Flux 2 name is Dev.
    if name.contains("flux.2 d")
        || name.contains("flux2d")
        || (name.contains("flux") && name.contains("2") && name.contains("d"))
    {
        return Some("flux2d");
    }
    // Flux.1 Kontext (image edit). Must precede the generic flux1d matcher, which
    // would otherwise claim "flux1-kontext-dev" via the flux+1+d token test.
    if name.contains("kontext") {
        return Some("flux1kontext");
    }
    if name.contains("flux.1 krea")
        || name.contains("flux1krea")
        || (name.contains("flux") && name.contains("krea"))
    {
        return Some("flux1krea");
    }
    if name.contains("flux.1 s")
        || name.contains("flux1s")
        || name.contains("schnell")
        || (name.contains("flux") && name.contains("1") && name.contains("s"))
    {
        return Some("flux1s");
    }
    if name.contains("flux.1 d")
        || name.contains("flux1d")
        || (name.contains("flux") && name.contains("1") && name.contains("d"))
    {
        return Some("flux1d");
    }
    // Comfy-Org ships Z-Image as `z_image_turbo_bf16.safetensors` /
    // `z_image_bf16.safetensors`, so the underscore and hyphen spellings are
    // matched alongside the CivitAI-style `zimage` ones.
    if name.contains("zimageturbo")
        || name.contains("zimage_turbo")
        || name.contains("z_image_turbo")
        || name.contains("z-image-turbo")
        || name.contains("/zit/")
        || name.contains("\\zit\\")
        || name.contains("_zit")
        || name.contains("-zit")
        || name.contains(" zit")
        || name.starts_with("zit")
    {
        return Some("zit");
    }
    if name.contains("zimagebase")
        || name.contains("zimage_base")
        || name.contains("/zib/")
        || name.contains("\\zib\\")
        || name.contains("_zib")
        || name.contains("-zib")
        || name.contains(" zib")
        || name.starts_with("zib")
        || (name.contains("zimage") && name.contains("base"))
        || name.contains("z_image")
        || name.contains("z-image")
    {
        return Some("zib");
    }
    // Qwen Image Edit variants precede the generic "qwen" bucket; Plus (multi-image,
    // 2509/2511) is the more specific match and is tested first.
    if name.contains("qwen")
        && (name.contains("edit_plus")
            || name.contains("edit-plus")
            || name.contains("editplus")
            || name.contains("2509")
            || name.contains("2511"))
    {
        return Some("qwen_edit_plus");
    }
    if name.contains("qwen") && name.contains("edit") {
        return Some("qwen_edit");
    }
    if name.contains("qwen") {
        return Some("qwen");
    }
    if name.contains("ideogram4") {
        return Some("ideogram4");
    }
    // Wulver (Vaelico/Wulver) is a Krea 2 Raw fine-tune whose filenames carry no
    // Krea marker (e.g. "Wulver_v0.5_fp8_e4m3fn.safetensors").
    if name.contains("krea2")
        || name.contains("krea-2")
        || name.contains("krea_2")
        || name.contains("krea 2")
        || name.contains("wulver")
    {
        return Some("krea2");
    }
    if name == "wan"
        || name.contains("wan video")
        || name.contains("wan 2")
        || name.contains("wan2")
    {
        return Some("wan");
    }
    // Fine-tunes such as animayume_v05.safetensors; use token matching so
    // unrelated names like Animagine or AnimationMix do not become Anima.
    if filename_indicates_anima(&name) {
        return Some("anima");
    }
    if filename_indicates_illustrious(&name) {
        return Some("illustrious");
    }
    if name.contains("pony") {
        return Some("pony");
    }
    if name.contains("chroma") {
        return Some("chroma");
    }
    if name.contains("flux") {
        return Some("flux");
    }
    if name.contains("auraflow") || name.contains("aura flow") {
        return Some("auraflow");
    }
    if name.contains("hunyuan") {
        return Some("hunyuandit");
    }
    if name.contains("mugen") {
        return Some("mugen");
    }
    if name.contains("stable diffusion xl") || name.contains("sdxl") || name.contains("xl 1.0") {
        return Some("sdxl");
    }
    if name.contains("stable diffusion 1.5")
        || name.contains("sd 1.5")
        || name.contains("sd15")
        || name.contains("sd_15")
        || name.contains("1.5")
    {
        return Some("sd15");
    }

    None
}

fn turbo_model_variant_from_filename(filename: &str) -> &'static str {
    let name = filename.trim().to_lowercase();
    if name.is_empty() {
        return "none";
    }
    if name.contains("zimageturbo")
        || name.contains("z-image-turbo")
        || name.contains("z_image_turbo")
        || name.contains("/zit/")
        || name.contains("\\zit\\")
        || name.contains("_zit")
        || name.contains("-zit")
        || name.contains(" zit")
        || name.starts_with("zit")
    {
        return "turbo";
    }
    // "non_turbo" names the undistilled weights, not a Turbo variant.
    if name.contains("non_turbo") || name.contains("non-turbo") || name.contains("nonturbo") {
        return "none";
    }
    // Wulver ships its Turbo-merged files without "turbo" in the name; only the
    // non_turbo files (caught above) are undistilled.
    if name.contains("wulver") {
        return "turbo";
    }
    if name.contains("dmd2") {
        return "dmd2";
    }
    if name.contains("dmd") {
        return "dmd";
    }
    if name.contains("turbo") {
        return "turbo";
    }
    if name.contains("lightning") {
        return "lightning";
    }
    if name.contains("lcm") {
        return "lcm";
    }
    if name.contains("hyper") {
        return "hyper";
    }
    "none"
}

fn find_first_vae_matching(vaes: &[String], markers: &[&str]) -> Option<String> {
    vaes.iter().find_map(|vae| {
        let lower = vae.to_lowercase();
        if markers.iter().any(|marker| lower.contains(marker)) {
            Some(vae.clone())
        } else {
            None
        }
    })
}

/// Comfy-Org's stock Qwen Image VAE, shared by Anima, Qwen Image and Krea 2.
const QWEN_IMAGE_VAE_FILE: &str = "qwen_image_vae.safetensors";

/// The VAE whose file name (ignoring any subfolder and case) is `basename`.
fn find_vae_by_basename(vaes: &[String], basename: &str) -> Option<String> {
    vaes.iter()
        .find(|vae| {
            vae.rsplit(['/', '\\'])
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case(basename))
        })
        .cloned()
}

fn find_first_text_encoder_matching(encoders: &[String], markers: &[&str]) -> Option<String> {
    encoders.iter().find_map(|encoder| {
        let lower = encoder.to_lowercase();
        if !lower.ends_with(".safetensors") {
            return None;
        }
        if markers.iter().any(|marker| lower.contains(marker)) {
            Some(encoder.clone())
        } else {
            None
        }
    })
}

/// A text encoder shipped alongside a fine-tune and named after it, such as
/// `pieModelsAnima_cottage_txt.safetensors` for `pieModelsAnima_cottage.safetensors`.
/// Compares basenames, so either file may sit in a subfolder.
fn companion_text_encoder(model_filename: &str, encoders: &[String]) -> Option<String> {
    fn stem(path: &str) -> String {
        let name = path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(path)
            .to_lowercase();
        name.strip_suffix(".safetensors")
            .unwrap_or(&name)
            .to_string()
    }
    let model = stem(model_filename);
    if model.is_empty() {
        return None;
    }
    encoders
        .iter()
        .filter(|encoder| encoder.to_lowercase().ends_with(".safetensors"))
        .find(|encoder| {
            stem(encoder)
                .strip_prefix(&model)
                .and_then(|rest| rest.chars().next())
                .is_some_and(|separator| matches!(separator, '_' | '-' | '.'))
        })
        .cloned()
}

/// Families that are never distributed as a full single-file checkpoint: their
/// text encoder always ships separately. Loading one through
/// `CheckpointLoaderSimple` yields a `None` CLIP and fails at conditioning, so
/// the family alone is enough to conclude the file is a bare diffusion model.
///
/// Rust mirror of `SPLIT_ONLY_FAMILIES` in
/// [`src/lib/utils/modelFamily.ts`](../../../src/lib/utils/modelFamily.ts) — keep
/// the two in sync.
pub(crate) fn family_requires_separate_clip(family: &str) -> bool {
    if let Some(split_only) = crate::architectures::requires_separate_clip(family) {
        return split_only;
    }
    matches!(
        family,
        "anima"
            | "qwen"
            | "qwen_edit"
            | "qwen_edit_plus"
            | "flux2d"
            | "flux3klein"
            | "flux3kleinbase"
            | "chroma"
            | "ideogram4"
            | "krea2"
    )
}

/// Families with hand-written arms in this file and the templates, mirrored
/// by `MODEL_FAMILIES` in `src/lib/utils/modelFamily.ts`. A registered
/// architecture (`crate::architectures`) must not reuse one of these ids.
#[cfg(test)]
pub(crate) fn is_legacy_family(family: &str) -> bool {
    LEGACY_FAMILIES.contains(&family)
}

#[cfg(test)]
pub(crate) const LEGACY_FAMILIES: [&str; 21] = [
    "anima",
    "sdxl",
    "illustrious",
    "pony",
    "sd15",
    "flux2d",
    "flux3klein",
    "flux3kleinbase",
    "chroma",
    "zib",
    "zit",
    "qwen",
    "qwen_edit",
    "qwen_edit_plus",
    "ideogram4",
    "krea2",
    "auraflow",
    "hunyuandit",
    "mugen",
    "nanosaur",
    "unknown",
];

/// The Flux 1 VAE, as Black Forest Labs and Comfy-Org name it (`ae.safetensors`)
/// or under any `flux` name that is not the incompatible 32-channel Flux 2 VAE.
fn find_flux1_vae(vaes: &[String]) -> Option<String> {
    vaes.iter()
        .find(|vae| {
            let lower = vae.to_lowercase();
            let basename = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
            basename == "ae.safetensors"
                || (lower.contains("flux") && !lower.contains("flux2") && !lower.contains("flux.2"))
        })
        .cloned()
}

fn recommended_vae_from_available(category: &str, family: &str, vaes: &[String]) -> Option<String> {
    if category != "diffusion_models" || vaes.is_empty() {
        return None;
    }
    if let Some(recommended) = crate::architectures::recommended_vae(family, vaes) {
        return recommended;
    }

    if matches!(
        family,
        "anima" | "qwen" | "qwen_edit" | "qwen_edit_plus" | "krea2"
    ) {
        // The stock file first: decoder fine-tunes such as
        // `qwen_image_sharp_vae_bf16` sort ahead of it but are an opt-in look,
        // which the user picks in the VAE list (and the frontend then keeps).
        return find_vae_by_basename(vaes, QWEN_IMAGE_VAE_FILE)
            .or_else(|| find_first_vae_matching(vaes, &["qwen"]))
            .or_else(|| vaes.first().cloned());
    }

    if family == "ideogram4" {
        return find_first_vae_matching(vaes, &["flux2-vae", "flux2_vae"])
            .or_else(|| vaes.first().cloned());
    }

    if matches!(family, "flux2d" | "flux3klein" | "flux3kleinbase") {
        return find_first_vae_matching(vaes, &["flux2-vae", "flux2_vae"])
            .or_else(|| vaes.first().cloned());
    }

    if matches!(family, "zib" | "zit") {
        // Strict: Z-Image decodes with the 16-channel Flux 1 VAE. Omit the VAE
        // instead of falling back to an unrelated one (usually the SDXL VAE) and
        // let the frontend offer the download.
        return find_flux1_vae(vaes);
    }

    if family == "chroma" {
        return find_flux1_vae(vaes).or_else(|| vaes.first().cloned());
    }

    find_first_vae_matching(vaes, &["sdxl"]).or_else(|| vaes.first().cloned())
}

/// Text-encoder filename markers accepted for Qwen3-4B (Z-Image).
/// Comfy-Org names it `qwen_3_4b*.safetensors`. Mirrored by
/// `ZIMAGE_ENCODER_MARKERS` in ModelSelector.svelte.
const QWEN3_4B_TEXT_ENCODER_MARKERS: [&str; 5] =
    ["zimage", "qwen3-4b", "qwen34b", "qwen_3_4b", "qwen3_4b"];

/// Text-encoder filename markers accepted for Krea 2 (Qwen3-VL 4B, 30720-dim
/// conditioning). Shared with the generate-time guard in templates/mod.rs.
pub const KREA2_TEXT_ENCODER_MARKERS: [&str; 5] = [
    "qwen3vl-4b",
    "qwen3vl_4b",
    "qwen3-vl-4b",
    "qwen3_vl_4b",
    "qwen3vl4b",
];

/// Text-encoder filename markers accepted for FLUX 3 Image Klein. BFL and
/// Comfy-Org (for Krea 2) ship the same stock Qwen3-VL-4B-Instruct weights, so
/// the markers are Krea 2's. Shared with the generate-time guard in templates/mod.rs.
pub const FLUX3_TEXT_ENCODER_MARKERS: [&str; 5] = KREA2_TEXT_ENCODER_MARKERS;

/// Returns (recommended encoder filename if a compatible one exists, CLIP type).
/// A `None` filename with `Some` type means: the family's CLIP type is known but
/// no installed encoder is compatible — callers must NOT silently substitute an
/// arbitrary encoder (a mismatched encoder fails deep inside ComfyUI sampling).
fn recommended_clip_from_available(
    category: &str,
    family: &str,
    encoders: &[String],
) -> Option<(Option<String>, &'static str)> {
    if category != "diffusion_models" || encoders.is_empty() {
        return None;
    }
    if let Some(recommended) = crate::architectures::recommended_clip(family, encoders) {
        return Some(recommended);
    }

    if family == "anima" {
        // Strict: Anima's llm_adapter is trained against Qwen3-0.6B, so any other
        // encoder produces garbage rather than an error. Omit the model instead of
        // substituting one and let the frontend offer the download.
        // Matches the curated Anima recommended-model entries (CLIPLoader type "wan").
        let preferred =
            find_first_text_encoder_matching(encoders, &["qwen_3_06b_base", "qwen_3_06b"]);
        return Some((preferred, "wan"));
    }

    if matches!(family, "qwen" | "qwen_edit" | "qwen_edit_plus") {
        let preferred = find_first_text_encoder_matching(encoders, &["qwen2.5-vl", "qwen_2.5_vl"])
            .or_else(|| encoders.first().cloned());
        return Some((preferred, "qwen_image"));
    }

    if family == "flux2d" {
        let preferred = encoders
            .iter()
            .find_map(|encoder| {
                let lower = encoder.to_lowercase();
                if lower.contains("cow-mistral3-small") {
                    Some(encoder.clone())
                } else {
                    None
                }
            })
            .or_else(|| encoders.first().cloned());
        return Some((preferred, "flux2"));
    }

    if matches!(family, "zib" | "zit") {
        // Strict: Z-Image is conditioned on Qwen3-4B; any other encoder fails
        // with a shape mismatch. Omit the model instead of substituting one and
        // let the frontend offer the download.
        let preferred = find_first_text_encoder_matching(encoders, &QWEN3_4B_TEXT_ENCODER_MARKERS);
        return Some((preferred, "lumina2"));
    }

    if family == "chroma" {
        // Chroma is T5-only by design. Flux.1 (T5 + CLIP-L) is registered in
        // `crate::architectures::flux1`.
        let preferred = find_first_text_encoder_matching(encoders, &["flan_t5_xxl", "t5_xxl"])
            .or_else(|| encoders.first().cloned());
        return Some((preferred, "chroma"));
    }

    if family == "ideogram4" {
        // Strict: Ideogram 4 only works with a Qwen3-VL 8B encoder. Never fall
        // back to an unrelated encoder — that fails deep inside sampling.
        let preferred = find_first_text_encoder_matching(
            encoders,
            &[
                "qwen3vl-8b",
                "qwen3vl_8b",
                "qwen3-vl-8b",
                "qwen3_vl_8b",
                "qwen3vl8b",
            ],
        );
        return Some((preferred, "ideogram4"));
    }

    if matches!(family, "flux3klein" | "flux3kleinbase") {
        // Strict: FLUX 3 taps eight Qwen3-VL 4B layers (20480-dim conditioning).
        // It is the same stock encoder Krea 2 loads, so either release's file works.
        let preferred = find_first_text_encoder_matching(encoders, &FLUX3_TEXT_ENCODER_MARKERS);
        return Some((preferred, "flux3"));
    }

    if family == "krea2" {
        // Strict: Krea 2 expects 12x2560=30720-dim conditioning from Qwen3-VL 4B.
        // Recommending any other encoder produces a confusing ComfyUI error.
        let preferred = find_first_text_encoder_matching(encoders, &KREA2_TEXT_ENCODER_MARKERS);
        return Some((preferred, "krea2"));
    }

    Some((Some(encoders.first()?.clone()), "wan"))
}

#[cfg(test)]
mod split_model_pairing_tests {
    use super::*;

    fn list(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn moss_image_filenames_and_base_models_resolve() {
        for (name, family) in [
            ("moss_image_sft_int8_convrot.safetensors", "mossimage"),
            ("moss_image_sft_bf16.safetensors", "mossimage"),
            ("MOSS-Image-SFT-8-steps-dmd.safetensors", "mossimage"),
            ("moss_image_base_int8_convrot.safetensors", "mossimagebase"),
            ("MOSS-Image-Base-Q8_0.gguf", "mossimagebase"),
            (
                "Moody-Moss-Mix-V4.1_00001__clean-fp8.safetensors",
                "mossimage",
            ),
            (
                "Moody-Moss-Mix-V2-25STEPS-CFG3_00001__clean-int8_convrot.safetensors",
                "mossimage",
            ),
        ] {
            assert_eq!(model_family_from_filename(name), Some(family), "{name}");
        }
        assert_eq!(model_family_from_base_model("MOSS-Image"), "mossimage");
        // CivitAI's own base-model name, as Moody Moss Mix lists it.
        assert_eq!(model_family_from_base_model("MOSS Image"), "mossimage");
        assert_eq!(
            model_family_from_base_model("MOSS-Image Base"),
            "mossimagebase"
        );
        assert!(family_requires_separate_clip("mossimage"));
        assert_eq!(family_from_architecture("moss_image"), Some("mossimage"));
        assert_eq!(
            architecture_class("mossimage"),
            architecture_class("mossimagebase")
        );
    }

    #[test]
    fn sd3_files_resolve_to_the_registered_families() {
        for (name, family) in [
            ("sd3.5_large.safetensors", "sd3"),
            ("sd3.5_medium-Q8_0.gguf", "sd3"),
            ("sd3_medium.safetensors", "sd3"),
            ("sd3.5_large_turbo-Q8_0.gguf", "sd3turbo"),
            ("sd3.5_large_turbo.safetensors", "sd3turbo"),
        ] {
            assert_eq!(model_family_from_filename(name), Some(family), "{name}");
        }
        assert_eq!(model_family_from_base_model("SD 3.5 Large"), "sd3");
        assert_eq!(model_family_from_base_model("SD 3.5 Medium"), "sd3");
        assert_eq!(
            model_family_from_base_model("SD 3.5 Large Turbo"),
            "sd3turbo"
        );
        assert_eq!(
            family_from_architecture("stable-diffusion-3-medium"),
            Some("sd3")
        );
        // Tensor keys cannot tell Turbo from Large: one class, no override.
        assert_eq!(architecture_class("sd3"), architecture_class("sd3turbo"));
        assert!(!family_requires_separate_clip("sd3"));
    }

    #[test]
    fn sd3_pairs_clip_l_and_only_an_sd3_vae() {
        let encoders = list(&[
            "clip_g.safetensors",
            "clip_l.safetensors",
            "t5xxl_fp8_e4m3fn_scaled.safetensors",
        ]);
        assert_eq!(
            recommended_clip_from_available("diffusion_models", "sd3", &encoders),
            Some((Some("clip_l.safetensors".to_string()), "sd3"))
        );
        // No CLIP-L installed: the type still applies, the file is offered for download.
        assert_eq!(
            recommended_clip_from_available("diffusion_models", "sd3", &encoders[..1]),
            Some((None, "sd3"))
        );
        let vaes = list(&[
            "ae.safetensors",
            "sdxl_vae.safetensors",
            "sd3.5_vae.safetensors",
        ]);
        assert_eq!(
            recommended_vae_from_available("diffusion_models", "sd3", &vaes),
            Some("sd3.5_vae.safetensors".to_string())
        );
        // Strict: the Flux 1 VAE is 16-channel too but decodes SD3 latents wrong.
        assert_eq!(
            recommended_vae_from_available("diffusion_models", "sd3", &vaes[..2]),
            None
        );
    }

    #[test]
    fn kolors_pairs_with_chatglm3_and_its_vae() {
        // Kolors is a registered architecture (architectures/kolors.rs); the
        // pairing functions consult it before their hand-written arms.
        assert!(family_requires_separate_clip("kolors"));
        let encoders = list(&[
            "kolors_chatglm3.fp16-00001-of-00003.safetensors",
            "kolors_chatglm3.fp16-00002-of-00003.safetensors",
            "kolors_chatglm3.fp16-00003-of-00003.safetensors",
            "qwen_3_4b.safetensors",
        ]);
        assert_eq!(
            recommended_clip_from_available("diffusion_models", "kolors", &encoders),
            Some((
                Some("kolors_chatglm3.fp16-00001-of-00003.safetensors".to_string()),
                "kolors"
            ))
        );
        // Strict: no ChatGLM3 on disk means no encoder, not a wrong one.
        assert_eq!(
            recommended_clip_from_available(
                "diffusion_models",
                "kolors",
                &list(&["qwen_3_4b.safetensors"])
            ),
            Some((None, "kolors"))
        );
        assert_eq!(
            recommended_vae_from_available(
                "diffusion_models",
                "kolors",
                &list(&[
                    "ae.safetensors",
                    "sdxl_vae.safetensors",
                    "kolors_vae_fp16.safetensors"
                ])
            ),
            Some("kolors_vae_fp16.safetensors".to_string())
        );
        assert_eq!(
            model_family_from_filename("Kolors-Realistic_v2.safetensors"),
            Some("kolors")
        );
    }

    #[test]
    fn kolors_unets_are_recognised_by_their_text_projection() {
        let mut diffusers: Vec<String> = (0..12)
            .map(|i| format!("down_blocks.{}.resnets.0.conv1.weight", i % 3))
            .chain((0..12).map(|i| format!("up_blocks.{}.resnets.0.conv1.weight", i % 3)))
            .collect();
        diffusers.push("encoder_hid_proj.weight".into());
        diffusers.push("encoder_hid_proj.bias".into());
        diffusers.push("conv_in.weight".into());
        let names: Vec<&str> = diffusers.iter().map(String::as_str).collect();
        assert_eq!(
            infer_architecture_from_key_names(&names).as_deref(),
            Some("kolors")
        );
        assert_eq!(
            infer_model_kind_from_key_names(&names),
            Some("diffusion_model")
        );

        let ldm: Vec<String> = (0..12)
            .map(|i| format!("model.diffusion_model.input_blocks.{i}.0.weight"))
            .chain(["model.diffusion_model.label_emb.0.0.weight".to_string()])
            .chain(["model.diffusion_model.encoder_hid_proj.weight".to_string()])
            .collect();
        let names: Vec<&str> = ldm.iter().map(String::as_str).collect();
        assert_eq!(
            infer_architecture_from_key_names(&names).as_deref(),
            Some("kolors")
        );
        assert_eq!(family_from_architecture("kolors"), Some("kolors"));
    }

    #[test]
    fn moss_image_pairs_with_qwen35_9b_and_the_flux2_vae() {
        let encoders = vec![
            "qwen3vl_4b_fp8_scaled.safetensors".to_string(),
            "qwen3.5_9b_w4a8_gptq.safetensors".to_string(),
        ];
        let vaes = vec![
            "sdxl_vae.safetensors".to_string(),
            "flux2-vae_small.safetensors".to_string(),
        ];
        for family in ["mossimage", "mossimagebase"] {
            assert_eq!(
                recommended_clip_from_available("diffusion_models", family, &encoders),
                Some((
                    Some("qwen3.5_9b_w4a8_gptq.safetensors".to_string()),
                    "moss_image"
                ))
            );
            assert_eq!(
                recommended_vae_from_available("diffusion_models", family, &vaes),
                Some("flux2-vae_small.safetensors".to_string())
            );
        }
        // Strict: no Qwen3.5 9B on disk means no encoder, not a wrong one.
        assert_eq!(
            recommended_clip_from_available("diffusion_models", "mossimage", &encoders[..1]),
            Some((None, "moss_image"))
        );
    }

    #[test]
    fn flux3_klein_filenames_resolve_before_flux2_klein() {
        for (name, family) in [
            ("flux3-image-klein-int8-convrot.safetensors", "flux3klein"),
            ("flux3-image-klein-nvfp4.safetensors", "flux3klein"),
            ("flux3_image_klein_sd_bf16.safetensors", "flux3klein"),
            ("FLUX.3-Image-Klein-Q4_K_M.gguf", "flux3klein"),
            (
                "flux3-image-klein-base-int8-convrot.safetensors",
                "flux3kleinbase",
            ),
            ("flux3_image_klein_base_nvfp4.safetensors", "flux3kleinbase"),
        ] {
            assert_eq!(model_family_from_filename(name), Some(family), "{name}");
        }
        // Flux 2 Klein keeps its own families.
        assert_eq!(
            model_family_from_filename("flux-2-klein-4b.safetensors"),
            Some("flux2klein4b")
        );
        assert_eq!(model_family_from_base_model("Flux.3 Klein"), "flux3klein");
        assert_eq!(
            model_family_from_base_model("Flux.3 Klein Base"),
            "flux3kleinbase"
        );
    }

    #[test]
    fn flux2_tensor_keys_tell_klein_4b_9b_and_dev_apart() {
        fn keys(singles: usize) -> Vec<String> {
            let mut k = vec![
                "double_stream_modulation_img.lin.weight".to_string(),
                "double_stream_modulation_txt.lin.weight".to_string(),
                "single_stream_modulation.lin.weight".to_string(),
                "double_blocks.0.img_attn.qkv.weight".to_string(),
            ];
            for i in 0..singles {
                k.push(format!("single_blocks.{i}.linear1.weight"));
                k.push(format!("single_blocks.{i}.linear2.weight"));
            }
            k
        }
        for (singles, arch, family) in [
            (20, "flux2_klein_4b", "flux2klein4b"),
            (24, "flux2_klein_9b", "flux2klein9b"),
            (48, "flux2_dev", "flux2d"),
        ] {
            let owned = keys(singles);
            let names: Vec<&str> = owned.iter().map(String::as_str).collect();
            assert_eq!(
                infer_architecture_from_key_names(&names).as_deref(),
                Some(arch)
            );
            assert_eq!(family_from_architecture(arch), Some(family));
        }
        // A Klein 4B file named 9B is corrected by its weights; base vs
        // distilled is left to the filename.
        assert_ne!(
            architecture_class("flux2klein9b"),
            architecture_class("flux2klein4b")
        );
        assert_eq!(
            architecture_class("flux2klein4bbase"),
            architecture_class("flux2klein4b")
        );
        // Flux 1 keeps its own class.
        assert_ne!(
            architecture_class("flux1d"),
            architecture_class("flux2klein4b")
        );
    }

    #[test]
    fn flux3_klein_pairs_with_qwen3vl_4b_and_the_flux2_vae() {
        let encoders = list(&["qwen_3_4b.safetensors", "qwen3vl_4b_fp8_scaled.safetensors"]);
        for family in ["flux3klein", "flux3kleinbase"] {
            assert_eq!(
                recommended_clip_from_available("diffusion_models", family, &encoders),
                Some((
                    Some("qwen3vl_4b_fp8_scaled.safetensors".to_string()),
                    "flux3"
                ))
            );
            // Strict: no Qwen3-VL 4B installed means no substitute.
            assert_eq!(
                recommended_clip_from_available(
                    "diffusion_models",
                    family,
                    &list(&["qwen_3_4b.safetensors"])
                ),
                Some((None, "flux3"))
            );
            assert_eq!(
                recommended_vae_from_available(
                    "diffusion_models",
                    family,
                    &list(&["sdxl_vae.safetensors", "flux2-vae.safetensors"])
                ),
                Some("flux2-vae.safetensors".to_string())
            );
            assert!(family_requires_separate_clip(family));
        }
    }

    #[test]
    fn moss_image_tensor_keys_are_recognised() {
        let keys = [
            "shared_block_modulation.weight",
            "layers.0.proj.ffn_up_gate.weight",
            "layers.0.proj.qkv.weight",
        ];
        assert_eq!(
            infer_architecture_from_key_names(&keys).as_deref(),
            Some("moss_image")
        );
    }

    #[test]
    fn ming_image_repacks_resolve_by_config_and_marker() {
        let header = |keys: &[&str]| -> serde_json::Map<String, Value> {
            keys.iter().map(|k| (k.to_string(), json!({}))).collect()
        };
        let design = header(&[
            "cap_embedder.1.weight",
            "context_refiner.0.attention.out.weight",
            "x_embedder.weight",
        ]);
        let layer = header(&[
            "cap_embedder.1.weight",
            "cap_pad_token",
            "x_embedder.weight",
        ]);
        let config = json!(r#"{"transformer": {"image_model": "ming_image"}}"#);
        assert_eq!(
            architecture_from_repack_config(&config, &design),
            Some("ming_image")
        );
        assert_eq!(
            architecture_from_repack_config(&config, &layer),
            Some("ming_image_layer")
        );
        let other = json!(r#"{"transformer": {"image_model": "z_image"}}"#);
        assert_eq!(architecture_from_repack_config(&other, &design), None);
        assert_eq!(
            architecture_from_repack_config(&json!("not json"), &design),
            None
        );

        assert_eq!(
            infer_architecture_from_key_names(&["__ming_image__", "x_embedder.weight"]).as_deref(),
            Some("ming_image")
        );
        assert_eq!(
            infer_architecture_from_key_names(&[
                "model.diffusion_model.__ming_image__",
                "model.diffusion_model.cap_pad_token",
                "model.diffusion_model.x_embedder.weight",
                "model.diffusion_model.x_embedder.bias",
                "model.diffusion_model.cap_embedder.1.weight",
                "model.diffusion_model.final_layer.linear.weight",
            ])
            .as_deref(),
            Some("ming_image_layer")
        );
        assert_eq!(family_from_architecture("ming_image"), Some("mingimage"));
        assert_eq!(
            family_from_architecture("ming_image_layer"),
            Some("mingimagelayer")
        );
        assert!(family_requires_separate_clip("mingimagelayer"));
    }

    #[test]
    fn sensenova_u16_tensor_keys_are_detected() {
        let int8 = [
            "model.diffusion_model.fm_modules.fm_head.conv1.weight",
            "model.diffusion_model.fm_modules.vision_model_mot_gen.embeddings.patch_embedding.weight",
            "model.diffusion_model.language_model.model.layers.0.self_attn.q_proj_mot_gen.weight",
        ];
        assert_eq!(
            infer_architecture_from_key_names(&int8).as_deref(),
            Some("sensenova_u16")
        );
        let bare = [
            "head.conv1.weight",
            "patch_embed.patch_embedding.weight",
            "layers.0.self_attn.q_proj.weight",
        ];
        assert_eq!(
            infer_architecture_from_key_names(&bare).as_deref(),
            Some("sensenova_u16")
        );
        assert_eq!(
            family_from_architecture("sensenova_u16"),
            Some("sensenova_u16")
        );
    }

    #[test]
    fn pixart_tensor_keys_tell_sigma_from_alpha_in_both_layouts() {
        // Diffusers `transformer/` safetensors (what the Model Hub downloads).
        let sigma = [
            "adaln_single.emb.timestep_embedder.linear_1.bias",
            "pos_embed.proj.bias",
            "transformer_blocks.0.attn1.to_q.weight",
        ];
        let mut alpha = sigma.to_vec();
        alpha.push("adaln_single.emb.resolution_embedder.linear_1.weight");
        // Original PixArt layout, as the `.pth` releases and ComfyUI save it.
        let original_sigma = [
            "t_block.1.weight",
            "y_embedder.y_embedding",
            "blocks.0.attn.qkv.weight",
        ];
        let mut original_alpha = original_sigma.to_vec();
        original_alpha.push("ar_embedder.mlp.0.weight");
        for (keys, arch, family) in [
            (sigma.to_vec(), "pixart", "pixart"),
            (alpha, "pixart_alpha", "pixartalpha"),
            (original_sigma.to_vec(), "pixart", "pixart"),
            (original_alpha, "pixart_alpha", "pixartalpha"),
        ] {
            assert_eq!(
                infer_architecture_from_key_names(&keys).as_deref(),
                Some(arch),
                "{keys:?}"
            );
            assert_eq!(family_from_architecture(arch), Some(family));
        }
        assert!(family_requires_separate_clip("pixart"));
        assert!(family_requires_separate_clip("pixartalpha"));
    }

    #[test]
    fn minimax_h3_image_tensor_keys_are_not_the_video_model() {
        let image = [
            "video_patch_proj.weight",
            "condition_proj.weight",
            "blocks.0.attn.qkv_proj.weight",
            "final_layer.video_out.weight",
        ];
        assert_eq!(
            infer_architecture_from_key_names(&image).as_deref(),
            Some("minimax_h3_image")
        );
        assert_eq!(
            family_from_architecture("minimax_h3_image"),
            Some("minimaxh3image")
        );
        let video = [
            "video_patch_proj.weight",
            "audio_patch_proj.weight",
            "condition_proj.weight",
            "blocks.0.attn.qkv_proj.weight",
        ];
        assert_ne!(
            infer_architecture_from_key_names(&video).as_deref(),
            Some("minimax_h3_image")
        );
        assert_eq!(
            model_family_from_filename("minimax_h3_image_pruned_int8_convrot.safetensors"),
            Some("minimaxh3image")
        );
        assert!(family_requires_separate_clip("minimaxh3image"));
    }

    #[test]
    fn qwen_image_21_tensor_keys_are_not_qwen_image_1() {
        let v21 = [
            "txt_in.text_norm.weight",
            "modulation.1.weight",
            "img_in.weight",
            "proj_out.weight",
            "transformer_blocks.0.attn.norm_q.weight",
            "transformer_blocks.0.img_mlp.gate_up.weight",
        ];
        assert_eq!(
            infer_architecture_from_key_names(&v21).as_deref(),
            Some("qwen_image21")
        );
        assert_eq!(
            family_from_architecture("qwen_image21"),
            Some("qwenimage21")
        );
        assert_eq!(
            architecture_class("qwenimage21turbo"),
            architecture_class("qwenimage21")
        );
        let v1 = [
            "txt_norm.weight",
            "img_in.weight",
            "transformer_blocks.0.attn.norm_q.weight",
        ];
        assert_eq!(
            infer_architecture_from_key_names(&v1).as_deref(),
            Some("qwen_image")
        );
        // The filename no longer lands in the Qwen-Image 1 bucket.
        assert_eq!(
            model_family_from_filename("qwen_image_2.1_int8_convrot.safetensors"),
            Some("qwenimage21")
        );
        assert_eq!(
            model_family_from_filename("qwen_image_fp8_e4m3fn.safetensors"),
            Some("qwen")
        );
        assert!(family_requires_separate_clip("qwenimage21"));
    }

    #[test]
    fn flux3_tensor_keys_tell_distilled_from_base() {
        let base = [
            "content_mode_blocks.image.0.attn_out.weight",
            "single_stream_modulations.txt.lin.weight",
            "single_blocks.0.qkv.weight",
        ];
        assert_eq!(
            infer_architecture_from_key_names(&base).as_deref(),
            Some("flux3")
        );
        let mut distilled = base.to_vec();
        distilled.push("ref_time_in.in_layer.weight");
        assert_eq!(
            infer_architecture_from_key_names(&distilled).as_deref(),
            Some("flux3_flowmap")
        );
        assert_eq!(
            family_from_architecture("flux3_flowmap"),
            Some("flux3klein")
        );
        assert_eq!(family_from_architecture("flux3"), Some("flux3kleinbase"));
        assert_ne!(
            architecture_class("flux3klein"),
            architecture_class("flux3kleinbase")
        );
    }

    #[test]
    fn comfy_org_z_image_filenames_resolve_to_their_family() {
        assert_eq!(
            model_family_from_filename("z_image_turbo_bf16.safetensors"),
            Some("zit")
        );
        assert_eq!(
            model_family_from_filename("z_image_turbo_nvfp4.safetensors"),
            Some("zit")
        );
        assert_eq!(
            model_family_from_filename("Z-Image-Turbo-fp8.safetensors"),
            Some("zit")
        );
        assert_eq!(
            model_family_from_filename("z_image_bf16.safetensors"),
            Some("zib")
        );
        assert_eq!(
            model_family_from_filename("z_image_int8_convrot.safetensors"),
            Some("zib")
        );
        assert_eq!(
            model_family_from_filename("zimage_base.safetensors"),
            Some("zib")
        );
        assert_eq!(
            turbo_model_variant_from_filename("z_image_turbo_bf16.safetensors"),
            "turbo"
        );
        assert_eq!(
            turbo_model_variant_from_filename("z_image_bf16.safetensors"),
            "none"
        );
    }

    #[test]
    fn anima_turbo_and_aesthetic_stay_anima() {
        for name in [
            "anima-turbo-v1.1.safetensors",
            "anima-aesthetic-v1.1.safetensors",
            "anima-light-lavender.safetensors",
            "anima-light-lavender_mxfp8.safetensors",
        ] {
            assert!(filename_indicates_anima(name), "{name}");
        }
        // "light" must not read as a Lightning distill.
        assert_eq!(
            turbo_model_variant_from_filename("anima-light-lavender.safetensors"),
            "none"
        );
        assert_eq!(
            turbo_model_variant_from_filename("anima-turbo-v1.1.safetensors"),
            "turbo"
        );
        assert_eq!(
            turbo_model_variant_from_filename("anima-aesthetic-v1.1.safetensors"),
            "none"
        );
    }

    #[test]
    fn wulver_files_resolve_to_krea2_with_turbo_variant() {
        for name in [
            "Wulver_v0.5_fp8_e4m3fn.safetensors",
            "Wulver_v0.5_w4a8-convrot.safetensors",
            "Wulver_v0.5_non_turbo_bf16.safetensors",
            "Wulver_v0.5_non_turbo_int8-convrot.safetensors",
        ] {
            assert_eq!(model_family_from_filename(name), Some("krea2"), "{name}");
        }
        assert_eq!(
            turbo_model_variant_from_filename("Wulver_v0.5_fp8_e4m3fn.safetensors"),
            "turbo"
        );
        assert_eq!(
            turbo_model_variant_from_filename("Wulver_v0.5_bf16.safetensors"),
            "turbo"
        );
        assert_eq!(
            turbo_model_variant_from_filename("Wulver_v0.5_non_turbo_bf16.safetensors"),
            "none"
        );
        assert_eq!(
            turbo_model_variant_from_filename("Wulver_v0.5_non_turbo_int8-convrot.safetensors"),
            "none"
        );
        assert_eq!(
            turbo_model_variant_from_filename("Krea-2-Turbo-Q5_K_S.gguf"),
            "turbo"
        );
    }

    #[test]
    fn z_image_pairs_comfy_org_qwen3_4b_encoder() {
        let encoders = list(&["qwen_3_06b_base.safetensors", "qwen_3_4b.safetensors"]);
        assert_eq!(
            recommended_clip_from_available("diffusion_models", "zit", &encoders),
            Some((Some("qwen_3_4b.safetensors".to_string()), "lumina2"))
        );
    }

    #[test]
    fn z_image_never_substitutes_an_unrelated_encoder() {
        let encoders = list(&["qwen_3_06b_base.safetensors", "t5xxl_fp16.safetensors"]);
        assert_eq!(
            recommended_clip_from_available("diffusion_models", "zib", &encoders),
            Some((None, "lumina2"))
        );
    }

    #[test]
    fn anima_fine_tune_without_a_qwen_named_encoder_still_reports_its_type() {
        let encoders = list(&["pieModelsAnima_cottage_txt.safetensors"]);
        assert_eq!(
            recommended_clip_from_available("diffusion_models", "anima", &encoders),
            Some((None, "wan"))
        );
    }

    #[test]
    fn companion_encoder_is_named_after_the_model() {
        let encoders = list(&[
            "qwen_3_06b_base.safetensors",
            "anima/pieModelsAnima_cottage_txt.safetensors",
        ]);
        assert_eq!(
            companion_text_encoder("pieModelsAnima_cottage.safetensors", &encoders),
            Some("anima/pieModelsAnima_cottage_txt.safetensors".to_string())
        );
        assert_eq!(
            companion_text_encoder("sub\\PIEMODELSANIMA_COTTAGE.safetensors", &encoders),
            Some("anima/pieModelsAnima_cottage_txt.safetensors".to_string())
        );
    }

    #[test]
    fn companion_encoder_needs_a_separator_after_the_model_name() {
        let encoders = list(&[
            "animagine_te.safetensors",
            "anima.safetensors",
            "anima_te.gguf",
        ]);
        assert_eq!(companion_text_encoder("anima.safetensors", &encoders), None);
    }

    #[test]
    fn z_image_pairs_flux1_vae_but_never_an_unrelated_one() {
        let vaes = list(&[
            "sdxl_vae.safetensors",
            "flux2-vae.safetensors",
            "ae.safetensors",
        ]);
        assert_eq!(
            recommended_vae_from_available("diffusion_models", "zit", &vaes),
            Some("ae.safetensors".to_string())
        );
        let vaes = list(&["sdxl_vae.safetensors", "flux2-vae.safetensors"]);
        assert_eq!(
            recommended_vae_from_available("diffusion_models", "zit", &vaes),
            None
        );
        let vaes = list(&["sdxl_vae.safetensors", "FLUX1/flux_vae.safetensors"]);
        assert_eq!(
            recommended_vae_from_available("diffusion_models", "zib", &vaes),
            Some("FLUX1/flux_vae.safetensors".to_string())
        );
    }

    #[test]
    fn qwen_latent_families_default_to_the_stock_vae_over_a_sharpened_one() {
        // ComfyUI lists VAEs sorted, so the sharpened decoder comes first.
        let vaes = list(&[
            "qwen_image_sharp_vae_bf16.safetensors",
            "qwen_image_sharp_vae_x1.5_bf16.safetensors",
            "qwen_image_vae.safetensors",
            "sdxl_vae.safetensors",
        ]);
        for family in ["anima", "krea2", "qwen"] {
            assert_eq!(
                recommended_vae_from_available("diffusion_models", family, &vaes),
                Some("qwen_image_vae.safetensors".to_string()),
                "{family}"
            );
        }
        let vaes = list(&[
            "Anima\\QWEN_IMAGE_VAE.safetensors",
            "qwen_image_sharp_vae_bf16.safetensors",
        ]);
        assert_eq!(
            recommended_vae_from_available("diffusion_models", "anima", &vaes),
            Some("Anima\\QWEN_IMAGE_VAE.safetensors".to_string())
        );
        // With only the sharpened file installed it is still a Qwen Image VAE.
        let vaes = list(&[
            "qwen_image_sharp_vae_bf16.safetensors",
            "sdxl_vae.safetensors",
        ]);
        assert_eq!(
            recommended_vae_from_available("diffusion_models", "krea2", &vaes),
            Some("qwen_image_sharp_vae_bf16.safetensors".to_string())
        );
    }
}

pub(crate) fn read_json_sidecar(path: &std::path::Path) -> Result<Option<Value>, AppError> {
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    let value: Value = serde_json::from_str(&text)?;
    Ok(Some(value))
}

/// https://github.com/willmiao/ComfyUI-Lora-Manager
fn read_comfyui_lora_manager_metadata(
    model_path: &std::path::Path,
) -> Result<Option<Value>, AppError> {
    let Some(path) = sidecar_metadata_path(model_path, ".metadata.json") else {
        return Ok(None);
    };
    let Some(json) = read_json_sidecar(&path)? else {
        return Ok(None);
    };
    Ok(Some(json!({
        "baseModel": json
            .get("base_model")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("unknown"))
            .or_else(|| {
                json.get("civitai")
                    .and_then(|v| v.get("baseModel"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("unknown"))
            }),
        "name": json
            .get("model_name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .or_else(|| {
                json.get("civitai")
                    .and_then(|v| v.get("model"))
                    .and_then(|v| v.get("name"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
            }),
        "versionName": json
            .get("civitai")
            .and_then(|v| v.get("name"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty()),
        "modelId": json
            .get("civitai")
            .and_then(|v| v.get("modelId"))
            .and_then(|v| v.as_u64()),
        "createdAt": json
            .get("civitai")
            .and_then(|v| v.get("createdAt"))
            .and_then(|v| v.as_str()),
        "updatedAt": json
            .get("civitai")
            .and_then(|v| v.get("updatedAt"))
            .and_then(|v| v.as_str()),
        "publishedAt": json
            .get("civitai")
            .and_then(|v| v.get("publishedAt"))
            .and_then(|v| v.as_str()),
        "creatorUsername": json
            .get("civitai")
            .and_then(|v| v.get("creator"))
            .and_then(|v| v.get("username"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty()),
        "trainedWords": json
            .get("civitai")
            .and_then(|v| v.get("trainedWords"))
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
        "images": json
            .get("civitai")
            .and_then(|v| v.get("images"))
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
        "tags": json
            .get("tags")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
        "modelDescription": json
            .get("modelDescription")
            .cloned()
            .unwrap_or(Value::Null),
    })))
}

/// - https://github.com/AUTOMATIC1111/st/able-diffusion-webui
/// - https://github.com/lllyasviel/st/able-diffusion-webui-forge
/// - https://github.com/Haoming02/sd/-webui-forge-classic/tree/neo
/// via https://github.com/butaixianran/Stable-Diffusion-Webui-Civitai-Helper
fn read_forge_metadata(model_path: &std::path::Path) -> Result<Option<Value>, AppError> {
    let Some(path) = sidecar_metadata_path(model_path, ".civitai.info") else {
        return Ok(None);
    };
    let Some(json) = read_json_sidecar(&path)? else {
        return Ok(None);
    };
    Ok(Some(json!({
        "baseModel": json
            .get("baseModel")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty()),
        "name": json
            .get("model")
            .and_then(|v| v.get("name"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty()),
        "versionName": json
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty()),
        "modelId": json.get("modelId").and_then(|v| v.as_u64()),
        "createdAt": json.get("createdAt").and_then(|v| v.as_str()),
        "updatedAt": json.get("updatedAt").and_then(|v| v.as_str()),
        "publishedAt": json.get("publishedAt").and_then(|v| v.as_str()),
        "creatorUsername": json
            .get("creator")
            .and_then(|v| v.get("username"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty()),
        "trainedWords": json
            .get("trainedWords")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
        "images": json
            .get("images")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
        "tags": json
            .get("model")
            .and_then(|v| v.get("tags"))
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
        "modelDescription": json
            .get("model")
            .and_then(|v| v.get("description"))
            .cloned()
            .unwrap_or(Value::Null),
    })))
}

/// https://github.com/LykosAI/StabilityMatrix
fn read_stability_matrix_metadata(model_path: &std::path::Path) -> Result<Option<Value>, AppError> {
    let Some(path) = sidecar_metadata_path(model_path, ".cm-info.json") else {
        return Ok(None);
    };
    let Some(json) = read_json_sidecar(&path)? else {
        return Ok(None);
    };
    Ok(Some(json!({
        "baseModel": json
            .get("BaseModel")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("other")),
        "name": json
            .get("ModelName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty()),
        "versionName": json
            .get("VersionName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty()),
        "modelId": json.get("ModelId").and_then(|v| v.as_u64()),
        "createdAt": Value::Null,
        "updatedAt": Value::Null,
        "publishedAt": Value::Null,
        "trainedWords": json
            .get("TrainedWords")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
        "images": Value::Array(Vec::new()),
        "tags": json
            .get("Tags")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
        "modelDescription": json
            .get("ModelDescription")
            .cloned()
            .unwrap_or(Value::Null),
    })))
}

async fn lookup_civitai_base_model_by_hash(
    state: &Arc<AppState>,
    hash: &str,
) -> Result<Option<String>, AppError> {
    // A malformed hash (e.g. from foreign metadata) cannot match anything.
    if !is_valid_civitai_hash(hash) {
        return Ok(None);
    }
    let data = match civitai_lookup_hash_value(state, hash).await {
        Ok(data) => data,
        Err(AppError::Other(message)) if message == "Model not found on CivitAI" => {
            return Ok(None)
        }
        Err(err) => return Err(err),
    };
    Ok(data
        .get("baseModel")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string))
}

/// The CivitAI key for a server-side CivitAI call: the one the client sent,
/// else the instance's configured key. Browser clients below admin never get
/// the configured key from `get_config`, so without this fallback their Model
/// Hub calls would run unauthenticated. The key itself never goes back to them.
///
/// A client key naming an environment variable is ignored rather than
/// resolved: only the owner's stored key may read the host's environment, and
/// `configured` arrives here already resolved.
pub(crate) fn effective_civitai_key(
    client_key: Option<String>,
    configured: Option<String>,
) -> Option<String> {
    let usable = |key: &String| !key.trim().is_empty();
    client_key
        .filter(|key| usable(key) && !crate::key_source::is_env_ref(key))
        .or(configured.filter(usable))
}

/// [`effective_civitai_key`] against the current config.
pub(crate) async fn civitai_key_with_fallback(
    state: &AppState,
    client_key: Option<String>,
) -> Option<String> {
    let configured = state.config.read().await.civitai_key();
    effective_civitai_key(client_key, configured)
}

/// Query string for a CivitAI model search.
///
/// Built by hand rather than with reqwest's `query()`, so array filters go
/// out as repeated plain keys (`types=LORA`). CivitAI silently ignores the
/// bracketed `types[]=` form, and rejects a lone `fileFormats=X` because that
/// field must parse as an array, so the file format is sent twice.
fn civitai_search_query(params: &CivitaiSearchParams) -> String {
    let encode_val =
        |v: &str| -> String { url::form_urlencoded::byte_serialize(v.as_bytes()).collect() };
    let non_empty = |v: &Option<String>| -> Option<String> {
        v.as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };

    let mut parts: Vec<String> = vec![
        format!(
            "sort={}",
            encode_val(params.sort.as_deref().unwrap_or("Most Downloaded"))
        ),
        format!(
            "period={}",
            encode_val(params.period.as_deref().unwrap_or("AllTime"))
        ),
        format!("nsfw={}", params.nsfw.unwrap_or(false)),
        format!("limit={}", params.limit.unwrap_or(20)),
    ];

    let query = non_empty(&params.query);

    // CivitAI refuses `page` on a text search; it pages by cursor only.
    if query.is_none() {
        parts.push(format!("page={}", params.page.unwrap_or(1)));
    }

    if let Some(cursor) = non_empty(&params.cursor) {
        parts.push(format!("cursor={}", encode_val(&cursor)));
    }

    if let Some(q) = query {
        parts.push(format!("query={}", encode_val(&q)));
    }
    if let Some(t) = non_empty(&params.model_type) {
        parts.push(format!("types={}", encode_val(&t)));
    }
    if let Some(base_model) = non_empty(&params.base_model) {
        parts.push(format!("baseModels={}", encode_val(&base_model)));
    }
    if let Some(file_format) = non_empty(&params.file_format) {
        let encoded = encode_val(&file_format);
        parts.push(format!("fileFormats={encoded}&fileFormats={encoded}"));
    }
    // Note: CivitAI public API does not support a "status" query parameter.

    parts.join("&")
}

/// Search CivitAI models. Shared by the Tauri command and the LAN web server route.
pub async fn civitai_search_models_internal(
    state: &Arc<AppState>,
    params: CivitaiSearchParams,
) -> Result<Value, AppError> {
    let url = format!(
        "https://civitai.com/api/v1/models?{}",
        civitai_search_query(&params)
    );
    log::debug!("CivitAI search URL: {}", url);

    let client = state.civitai_http_client().await?;
    let mut req = client
        .get(&url)
        .header("Accept", "application/json")
        .header("User-Agent", "MooshieUI/0.3.9");

    if let Some(key) = civitai_key_with_fallback(state, params.api_key).await {
        req = req.bearer_auth(key);
    }

    let resp = req.send().await.map_err(reqwest::Error::without_url)?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();

    if !status.is_success() {
        return Err(AppError::ApiError {
            status: status.as_u16(),
            message: if body.is_empty() {
                status.to_string()
            } else {
                crate::http_error::readable_body("CivitAI", status.as_u16(), &body)
            },
        });
    }

    let data: Value = serde_json::from_str(&body)?;
    Ok(data)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn civitai_search_models(
    state: State<'_, Arc<AppState>>,
    params: CivitaiSearchParams,
) -> Result<Value, AppError> {
    civitai_search_models_internal(&state, params).await
}

#[cfg(test)]
mod civitai_search_query_tests {
    use super::*;

    #[test]
    fn filters_use_plain_repeated_keys() {
        let qs = civitai_search_query(&CivitaiSearchParams {
            model_type: Some("LORA".into()),
            base_model: Some("Flux.1 D".into()),
            file_format: Some("GGUF".into()),
            ..Default::default()
        });
        assert!(qs.contains("&types=LORA"));
        assert!(qs.contains("&baseModels=Flux.1+D"));
        assert!(qs.contains("&fileFormats=GGUF&fileFormats=GGUF"));
        assert!(!qs.contains("[]"));
    }

    #[test]
    fn sort_and_period_default_and_encode() {
        let qs = civitai_search_query(&CivitaiSearchParams::default());
        assert!(qs.starts_with("sort=Most+Downloaded&period=AllTime&nsfw=false&limit=20&page=1"));

        let qs = civitai_search_query(&CivitaiSearchParams {
            sort: Some("Highest Rated".into()),
            period: Some("Week".into()),
            ..Default::default()
        });
        assert!(qs.starts_with("sort=Highest+Rated&period=Week&"));
    }

    #[test]
    fn text_search_pages_by_cursor_only() {
        let qs = civitai_search_query(&CivitaiSearchParams {
            query: Some("  anime  ".into()),
            page: Some(3),
            cursor: Some("30".into()),
            ..Default::default()
        });
        assert!(!qs.contains("page="));
        assert!(qs.contains("&cursor=30"));
        assert!(qs.contains("&query=anime"));
    }

    #[test]
    fn blank_filters_are_dropped() {
        let qs = civitai_search_query(&CivitaiSearchParams {
            query: Some("   ".into()),
            model_type: Some("".into()),
            base_model: Some(" ".into()),
            file_format: Some("".into()),
            ..Default::default()
        });
        assert!(qs.contains("page=1"));
        for key in ["query=", "types=", "baseModels=", "fileFormats="] {
            assert!(!qs.contains(key), "{key} in {qs}");
        }
    }
}

/// Fetch a single CivitAI model (all versions and files) by numeric ID.
/// Shared by the Tauri command and the LAN web server route.
pub async fn civitai_get_model_internal(
    state: &Arc<AppState>,
    model_id: u64,
    api_key: Option<String>,
) -> Result<Value, AppError> {
    let url = format!("https://civitai.com/api/v1/models/{}", model_id);

    let client = state.civitai_http_client().await?;
    let mut req = client
        .get(&url)
        .header("Accept", "application/json")
        .header("User-Agent", "MooshieUI/0.3.9");

    if let Some(key) = civitai_key_with_fallback(state, api_key).await {
        req = req.bearer_auth(key);
    }

    let resp = req.send().await.map_err(reqwest::Error::without_url)?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();

    if !status.is_success() {
        return Err(AppError::ApiError {
            status: status.as_u16(),
            message: if body.is_empty() {
                status.to_string()
            } else {
                crate::http_error::readable_body("CivitAI", status.as_u16(), &body)
            },
        });
    }

    let data: Value = serde_json::from_str(&body)?;
    Ok(data)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn civitai_get_model(
    state: State<'_, Arc<AppState>>,
    model_id: u64,
    api_key: Option<String>,
) -> Result<Value, AppError> {
    civitai_get_model_internal(&state, model_id, api_key).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn civitai_list_architectures(
    state: State<'_, Arc<AppState>>,
    api_key: Option<String>,
) -> Result<Vec<String>, AppError> {
    let api_key = civitai_key_with_fallback(&state, api_key).await;
    let mut architectures = BTreeSet::<String>::new();

    // Add common architectures first to guarantee they're present
    let common = vec![
        // Stable Diffusion 1.x
        "SD 1.4",
        "SD 1.5",
        "SD 1.5 LCM",
        "SD 1.5 Hyper",
        // Stable Diffusion 2.x
        "SD 2.0",
        "SD 2.0 768",
        "SD 2.1",
        "SD 2.1 768",
        "SD 2.1 Unclip",
        // Stable Diffusion 3.x
        "SD 3",
        "SD 3.5",
        "SD 3.5 Large",
        "SD 3.5 Large Turbo",
        "SD 3.5 Medium",
        // SDXL
        "SDXL 0.9",
        "SDXL 1.0",
        "SDXL 1.0 LCM",
        "SDXL Distilled",
        "SDXL Turbo",
        "SDXL Lightning",
        "SDXL Hyper",
        // Anime / Illustrious / NoobAI / Pony
        "Illustrious",
        "NoobAI",
        "Pony",
        // Flux
        "Flux.1 S",
        "Flux.1 D",
        "Flux.1 S Turbo",
        // Other popular architectures
        "AuraFlow",
        "Hunyuan 1",
        "HunyuanDiT",
        "Hunyuan Video",
        "Lumina",
        "Kolors",
        "PixArt-a",
        "PixArt-E",
        "Stable Cascade",
        "SVD",
        "SVD XT",
        "PlaygroundV2.5",
        "CogVideoX",
        // Misc
        "Illusion",
        "MoDi",
        "ODOR",
        "Other",
    ];
    for &arch in &common {
        architectures.insert(arch.to_string());
    }

    let client = state.civitai_http_client().await?;
    let mut cursor: Option<String> = None;

    for _ in 0..8 {
        let mut req = client
            .get("https://civitai.com/api/v1/models")
            .header("Accept", "application/json")
            .header("User-Agent", "MooshieUI/0.3.9")
            .query(&[("limit", "100")]);

        if let Some(ref c) = cursor {
            req = req.query(&[("cursor", c)]);
        }

        req = req.timeout(std::time::Duration::from_secs(3));

        if let Some(key) = api_key.as_ref().filter(|v| !v.trim().is_empty()) {
            req = req.bearer_auth(key);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(_) => break,
        };

        if !resp.status().is_success() {
            break;
        }

        let body = match resp.text().await {
            Ok(b) => b,
            Err(_) => break,
        };

        let data = match serde_json::from_str::<serde_json::Value>(&body) {
            Ok(v) => v,
            Err(_) => break,
        };

        if let Some(items) = data.get("items").and_then(|v| v.as_array()) {
            for item in items {
                if let Some(versions) = item.get("modelVersions").and_then(|v| v.as_array()) {
                    for version in versions {
                        if let Some(base_model) = version.get("baseModel").and_then(|v| v.as_str())
                        {
                            let normalized = base_model.trim();
                            if !normalized.is_empty() {
                                architectures.insert(normalized.to_string());
                            }
                        }
                    }
                }
            }
        }

        cursor = data
            .get("metadata")
            .and_then(|m| m.get("nextCursor"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| v.to_string());

        if cursor.is_none() {
            break;
        }
    }

    Ok(architectures.into_iter().collect())
}

/// Read the small subset of metadata needed at runtime.
/// `base_model` is resolved from local sidecars first:
/// 1. `{filename}.metadata.json` (ComfyUI LoRA Manager)
/// 2. `{filename}.civitai.info` (Forge / A1111 Civitai Helper)
/// 3. `{filename}.cm-info.json` (Stability Matrix)
/// 4. fallback to filename-based family detection
/// 5. fallback to `hash + CivitAI baseModel`
/// Prediction-related header fields are read only for SDXL-like families
/// (`sdxl`, `illustrious`/`noobai`, `pony`).
/// Shared by the desktop `read_modelspec` command and the browser-mode
/// webserver dispatch — must compile in both build flavors (no desktop cfg).
pub(crate) async fn read_modelspec_internal(
    state: &Arc<AppState>,
    category: &str,
    filename: &str,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    if !is_safe_path_component(category) {
        return Err(AppError::Other("Invalid model category".into()));
    }
    if !is_safe_relative_model_path(filename) {
        return Err(AppError::Other("Invalid model filename".into()));
    }

    let config = state.config.read().await;
    if config.comfyui_path.is_empty() {
        return Err(AppError::Other("ComfyUI path not configured".into()));
    }
    let comfyui_path = config.comfyui_path.clone();
    let extra_model_paths = config.extra_model_paths.clone();
    drop(config);

    let path = resolve_model_path(
        &comfyui_path,
        extra_model_paths.as_deref(),
        category,
        filename,
    )
    .ok_or_else(|| AppError::Other(format!("File not found: {}", filename)))?;

    // GGUF files have no safetensors header, but filename heuristics, sidecar
    // metadata, and hash lookups still apply. Without them a GGUF diffusion
    // model (e.g. Krea-2-Turbo-Q5_K_S.gguf) stays family "unknown" and the
    // split-model text-encoder type is never resolved.
    let is_safetensors = filename.ends_with(".safetensors");
    let is_gguf = filename.to_ascii_lowercase().ends_with(".gguf");
    if !is_safetensors && !is_gguf {
        return Ok(None);
    }

    let mut result = std::collections::HashMap::new();
    result.insert(
        "turbo_model_variant".to_string(),
        turbo_model_variant_from_filename(filename).to_string(),
    );
    if filename_indicates_anima(filename) {
        // Anima models lack ModelSpec/sidecar metadata — resolve from the
        // filename first (legacy detection) instead of sidecar/hash lookups.
        result.insert("family".to_string(), "anima".to_string());
        result.insert("is_sdxl_like".to_string(), "false".to_string());
    } else if let Some(base_model) = read_comfyui_lora_manager_metadata(&path)?
        .as_ref()
        .and_then(|v| v.get("baseModel"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
    {
        result.insert("base_model".to_string(), base_model);
    } else if let Some(base_model) = read_forge_metadata(&path)
        .ok()
        .flatten()
        .as_ref()
        .and_then(|v| v.get("baseModel"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
    {
        result.insert("base_model".to_string(), base_model);
    } else if let Some(base_model) = read_stability_matrix_metadata(&path)
        .ok()
        .flatten()
        .as_ref()
        .and_then(|v| v.get("baseModel"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
    {
        result.insert("base_model".to_string(), base_model);
    } else if let Some(family) = model_family_from_filename(filename) {
        result.insert("family".to_string(), family.to_string());
        result.insert(
            "is_sdxl_like".to_string(),
            if is_sdxl_like_family(family) {
                "true".to_string()
            } else {
                "false".to_string()
            },
        );
    } else {
        let hash_path = path.clone();
        let hash = tokio::task::spawn_blocking(move || full_sha256(&hash_path))
            .await
            .map_err(|e| AppError::Other(format!("Hash task failed: {}", e)))??;
        let autov2 = autov2_hash(&hash);
        result.insert("hash".to_string(), autov2.clone());
        if let Some(base_model) = lookup_civitai_base_model_by_hash(state, &autov2)
            .await
            .ok()
            .flatten()
        {
            result.insert("base_model".to_string(), base_model);
        }
    }

    if is_safetensors
        && (result
            .get("is_sdxl_like")
            .is_some_and(|value| value == "true")
            || result.get("base_model").is_some_and(|base_model| {
                is_sdxl_like_family(model_family_from_base_model(base_model))
            }))
    {
        if let Some(runtime_meta) = read_safetensors_runtime_metadata(&path)? {
            result.extend(runtime_meta);
        }
    }

    if !result.contains_key("family") {
        let family = result
            .get("base_model")
            .map(|base_model| model_family_from_base_model(base_model))
            .unwrap_or("unknown");
        result.insert("family".to_string(), family.to_string());
        result.insert(
            "is_sdxl_like".to_string(),
            if is_sdxl_like_family(family) {
                "true".to_string()
            } else {
                "false".to_string()
            },
        );
    }

    // Merge the full ModelSpec display fields (title, author, description,
    // trigger phrase, ...) for the model info panel. Header-only read — no
    // hashing. Runtime keys resolved above take precedence. This also populates
    // an inferred `architecture` (from tensor-key patterns) when the file has no
    // declared modelspec.architecture. GGUF has no safetensors header, but its
    // binary header still carries `general.architecture` plus the tensor-name
    // table, so it feeds the same structural detection below.
    let display_meta = if is_safetensors {
        read_safetensors_modelspec(&path).ok().flatten()
    } else if is_gguf {
        read_gguf_architecture_meta(&path).ok().flatten()
    } else {
        None
    };
    if let Some(display_meta) = display_meta {
        for (key, value) in display_meta {
            result.entry(key).or_insert(value);
        }
    }

    // Tensor keys are structural ground truth: they describe the weights that are
    // actually in the file, unlike a filename or a sidecar, which can be renamed
    // or missing. Anima ships with an empty metadata block, so a renamed Anima
    // checkpoint has nothing else to identify it and its text encoder would
    // otherwise degrade to whatever encoder happens to be installed first.
    //
    // Resolution rule (structural vs. the softer filename/sidecar/CivitAI family):
    //   - Anima always wins: it is a DiT, not a classic UNet, so standard
    //     ControlNet cannot apply and only the Anima LLLite path works. A wrong
    //     guess is unrunnable, not merely suboptimal.
    //   - An unknown soft family is filled in from the structural result.
    //   - Otherwise the two are compared by architecture *class*. When both
    //     classes are known and differ, the filename named a structurally
    //     incompatible family (e.g. a flux-named file that is really SDXL) and
    //     the weights win, correcting the family and recording the mismatch.
    //   - Same class, or either side without a structural signature, keeps the
    //     softer, more specific family (`illustrious` over `sdxl`, `flux1krea`
    //     over `flux`, `krea2` untouched) — a structural result never downgrades
    //     a compatible sub-family, and never overrides a family it cannot classify.
    if let Some(structural) = result
        .get("architecture")
        .map(String::as_str)
        .and_then(family_from_architecture)
    {
        let current = result.get("family").map(String::as_str);
        let (should_override, is_mismatch) = if structural == "anima" {
            let mismatch = current.is_some_and(|f| f != "unknown" && f != structural);
            (true, mismatch)
        } else {
            match current {
                None | Some("unknown") => (true, false),
                Some(soft) => match (architecture_class(soft), architecture_class(structural)) {
                    (Some(sc), Some(tc)) if sc != tc => (true, true),
                    _ => (false, false),
                },
            }
        };
        if is_mismatch {
            if let Some(soft) = result.get("family").cloned() {
                result.insert("filename_family_mismatch".to_string(), soft);
            }
        }
        if should_override {
            result.insert("family".to_string(), structural.to_string());
            result.insert(
                "is_sdxl_like".to_string(),
                is_sdxl_like_family(structural).to_string(),
            );
        }
    }

    // Last-resort kind detection: a file whose weights were unreadable or whose
    // tensor names matched nothing still declares a family, and some families are
    // never shipped as a full checkpoint at all.
    if !result.contains_key("model_kind") {
        if let Some(family) = result.get("family") {
            if family_requires_separate_clip(family) {
                result.insert("model_kind".to_string(), "diffusion_model".to_string());
                result.insert("model_kind_source".to_string(), "family".to_string());
            }
        }
    }

    // Recommendations are a split-model concern: a full checkpoint bakes its own
    // CLIP and VAE. Keyed on what the file *is* rather than the folder it sits in,
    // so a diffusion model in `checkpoints/` still gets its encoder and VAE picked
    // out. Restricted to the two model categories a generation can load from —
    // other categories (loras, ...) have no loader to recommend for.
    let effective_is_split = matches!(category, "checkpoints" | "diffusion_models")
        && (category == "diffusion_models"
            || result.get("model_kind").map(String::as_str) == Some("diffusion_model"));
    if effective_is_split {
        // A file in `checkpoints/` that carries its own VAE (Stability's SD3
        // release files) decodes with it unless the user picks another, so no
        // VAE is recommended over it. The SD3 loader reads the VAE from the file.
        let vae_from_file = category == "checkpoints"
            && result.get("baked_vae").map(String::as_str) == Some("true")
            && result
                .get("family")
                .is_some_and(|f| crate::architectures::sd3::is_sd3(f));
        // The helpers gate on this category internally; a reclassified checkpoint
        // must take the same path as a correctly-placed diffusion model.
        let category = "diffusion_models";
        let family = result
            .get("family")
            .cloned()
            .unwrap_or_else(|| "unknown".to_string());
        if vae_from_file {
            // Nothing to recommend.
        } else if let Ok(vaes) = state.get_models_list("vae").await {
            if let Some(recommended_vae) = recommended_vae_from_available(category, &family, &vaes)
            {
                result.insert("recommended_vae".to_string(), recommended_vae);
            }
        }
        // ComfyUI's CLIPLoader offers `text_encoders/` and the legacy `clip/`
        // folder as one list, so a recommendation drawn from `text_encoders/`
        // alone reports "no compatible encoder" for a model whose encoder is
        // merely filed under `clip/`. Mirror the merge the frontend picker
        // already does in `src/lib/stores/models.svelte.ts`.
        let mut encoders = state
            .get_models_list("text_encoders")
            .await
            .unwrap_or_default();
        // `.gguf` encoders are only listed under ComfyUI-GGUF's `clip_gguf`.
        for extra in ["clip", "clip_gguf"] {
            if let Ok(more) = state.get_models_list(extra).await {
                for encoder in more {
                    if !encoders.contains(&encoder) {
                        encoders.push(encoder);
                    }
                }
            }
        }
        if let Some((recommended_clip_model, recommended_clip_type)) =
            recommended_clip_from_available(category, &family, &encoders)
        {
            // The model key is omitted (not defaulted) when no installed
            // encoder is compatible, so the frontend can offer a download
            // instead of silently loading a mismatched encoder. An encoder
            // named after this model is the one it shipped with, so it wins
            // over the family default and fills that gap (#725).
            let recommended_clip_model =
                companion_text_encoder(filename, &encoders).or(recommended_clip_model);
            if let Some(recommended_clip_model) = recommended_clip_model {
                result.insert("recommended_clip_model".to_string(), recommended_clip_model);
            }
            result.insert(
                "recommended_clip_type".to_string(),
                recommended_clip_type.to_string(),
            );
        }
    }

    if result.is_empty() {
        Ok(None)
    } else {
        Ok(Some(result))
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn read_modelspec(
    state: State<'_, Arc<AppState>>,
    category: String,
    filename: String,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    read_modelspec_internal(state.inner(), &category, &filename).await
}

/// What a model file structurally is (`checkpoint`, `diffusion_model`,
/// `text_encoder`, `vae`), from its header alone.
///
/// Used to warn when a picker holds the wrong kind of file, e.g. a text encoder
/// chosen as the VAE. Unlike [`read_modelspec_internal`] this never hashes the
/// file or asks CivitAI, so it is cheap enough to run on every pick of a
/// multi-gigabyte encoder. `text_encoders` also searches `clip/`, since the
/// text encoder picker lists both folders. `None` when the file is missing,
/// unreadable or carries no recognised signature: the caller must then stay
/// silent rather than guess.
pub(crate) async fn detect_model_kind_internal(
    state: &Arc<AppState>,
    category: &str,
    filename: &str,
) -> Result<Option<String>, AppError> {
    if !is_safe_path_component(category) || !is_safe_relative_model_path(filename) {
        return Err(AppError::Other("Invalid model path".into()));
    }
    let lower = filename.to_ascii_lowercase();
    let is_gguf = lower.ends_with(".gguf");
    if !is_gguf && !lower.ends_with(".safetensors") {
        return Ok(None);
    }

    let config = state.config.read().await;
    let comfyui_path = config.comfyui_path.clone();
    let extra_model_paths = config.extra_model_paths.clone();
    drop(config);
    if comfyui_path.is_empty() {
        return Ok(None);
    }

    let categories: &[&str] = if category == "text_encoders" {
        &["text_encoders", "clip"]
    } else {
        std::slice::from_ref(&category)
    };
    let Some(path) = categories
        .iter()
        .find_map(|c| resolve_model_path(&comfyui_path, extra_model_paths.as_deref(), c, filename))
    else {
        return Ok(None);
    };

    let meta = tokio::task::spawn_blocking(move || {
        if is_gguf {
            read_gguf_architecture_meta(&path)
        } else {
            read_safetensors_modelspec(&path)
        }
    })
    .await
    .map_err(|e| AppError::Other(format!("Model inspection failed: {e}")))?;
    // A file that cannot be parsed is not evidence of a wrong pick.
    Ok(meta
        .ok()
        .flatten()
        .and_then(|m| m.get("model_kind").cloned()))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn detect_model_kind(
    state: State<'_, Arc<AppState>>,
    category: String,
    filename: String,
) -> Result<Option<String>, AppError> {
    detect_model_kind_internal(state.inner(), &category, &filename).await
}

/// What a LoRA's own header says about MiniMax H3: `Some(true)` for an H3
/// video LoRA, `Some(false)` for a LoRA of another model (or of
/// MiniMax-H3-Image), `None` when the header cannot tell.
///
/// Tensor keys decide first, then the trainer's base-model tags: ai-toolkit
/// writes `ss_base_model_version` ("minimax_h3", "minimax_h3_ref2va"), other
/// trainers `base_model` ("minimax-h3-fl2va") or `modelspec.architecture`.
fn safetensors_lora_is_h3_video(path: &std::path::Path) -> Option<bool> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut size_buf = [0u8; 8];
    file.read_exact(&mut size_buf).ok()?;
    let header_size = u64::from_le_bytes(size_buf) as usize;
    if header_size > 100 * 1024 * 1024 {
        return None;
    }
    let mut header_buf = vec![0u8; header_size];
    file.read_exact(&mut header_buf).ok()?;
    let header: Value = serde_json::from_slice(&header_buf).ok()?;
    let top = header.as_object()?;

    let tags: Vec<String> = top
        .get("__metadata__")
        .and_then(Value::as_object)
        .map(|meta| {
            [
                "ss_base_model_version",
                "base_model",
                "modelspec.architecture",
            ]
            .iter()
            .filter_map(|k| meta.get(*k).and_then(Value::as_str))
            .map(str::to_ascii_lowercase)
            .collect()
        })
        .unwrap_or_default();
    let names: Vec<&str> = top
        .keys()
        .map(String::as_str)
        .filter(|k| *k != "__metadata__")
        .collect();
    match infer_architecture_from_key_names(&names).as_deref() {
        Some("minimax_h3") => Some(!tags.iter().any(|t| t.contains("image"))),
        Some(_) => Some(false),
        None if tags.iter().any(|t| minimax_h3_video_from_text(t)) => Some(true),
        None => None,
    }
}

/// Whether one file in `models/loras` is a MiniMax H3 video LoRA: its header
/// when it can be read (see [`safetensors_lora_is_h3_video`]), else its name.
/// Header verdicts are cached by path, size and modification time, since the
/// LoRA list is classified again on every model refresh.
fn lora_is_h3_video(comfyui_path: &str, extra_model_paths: Option<&str>, filename: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Key = (std::path::PathBuf, u64, Option<std::time::SystemTime>);
    static CACHE: OnceLock<Mutex<HashMap<Key, Option<bool>>>> = OnceLock::new();

    if !is_safe_relative_model_path(filename) {
        return false;
    }
    let by_name = minimax_h3_video_from_text(&filename.to_ascii_lowercase());
    if comfyui_path.is_empty() || !filename.to_ascii_lowercase().ends_with(".safetensors") {
        return by_name;
    }
    let Some(path) = resolve_model_path(comfyui_path, extra_model_paths, "loras", filename) else {
        return by_name;
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return by_name;
    };
    let key: Key = (path.clone(), meta.len(), meta.modified().ok());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let cached = cache.lock().ok().and_then(|c| c.get(&key).copied());
    let verdict = match cached {
        Some(v) => v,
        None => {
            let v = safetensors_lora_is_h3_video(&path);
            if let Ok(mut c) = cache.lock() {
                c.insert(key, v);
            }
            v
        }
    };
    verdict.unwrap_or(by_name)
}

/// The subset of `filenames` (LoRA names as ComfyUI lists them) that are
/// MiniMax H3 video LoRAs. Header-only, never hashes or asks CivitAI, so the
/// frontend can sort the whole LoRA list into image and video pickers on each
/// model refresh. With a remote ComfyUI the files are not local and names alone
/// decide.
pub(crate) async fn h3_video_loras_internal(
    state: &Arc<AppState>,
    filenames: Vec<String>,
    worker_id: Option<u32>,
) -> Result<Vec<String>, AppError> {
    let (comfyui_path, extra_model_paths) = {
        let config = state.config.read().await;
        let local = generation_models_are_local_for_worker(&config, &state.gpu_manager, worker_id);
        (
            if local {
                config.comfyui_path.clone()
            } else {
                String::new()
            },
            config.extra_model_paths.clone(),
        )
    };
    tokio::task::spawn_blocking(move || {
        filenames
            .into_iter()
            .filter(|name| lora_is_h3_video(&comfyui_path, extra_model_paths.as_deref(), name))
            .collect()
    })
    .await
    .map_err(|e| AppError::Other(format!("LoRA inspection failed: {e}")))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn detect_h3_video_loras(
    state: State<'_, Arc<AppState>>,
    filenames: Vec<String>,
    worker_id: Option<u32>,
) -> Result<Vec<String>, AppError> {
    h3_video_loras_internal(state.inner(), filenames, worker_id).await
}

/// Parse the safetensors JSON header and extract only the prediction-related
/// fields used by the frontend runtime path.
pub(crate) fn read_safetensors_runtime_metadata(
    path: &std::path::Path,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    let mut file = std::fs::File::open(path)?;

    let mut size_buf = [0u8; 8];
    file.read_exact(&mut size_buf)?;
    let header_size = u64::from_le_bytes(size_buf) as usize;

    if header_size > 100 * 1024 * 1024 {
        return Err(AppError::Other("Safetensors header too large".into()));
    }

    let mut header_buf = vec![0u8; header_size];
    file.read_exact(&mut header_buf)?;

    let header: Value = serde_json::from_slice(&header_buf)?;

    let metadata = match header.get("__metadata__") {
        Some(Value::Object(m)) => m,
        _ => &serde_json::Map::new(),
    };

    let mut result = std::collections::HashMap::new();
    for (field, output_key) in [
        ("modelspec.prediction_type", "prediction_type"),
        ("modelspec.predict_key", "predict_key"),
    ] {
        if let Some(value) = metadata.get(field).and_then(|v| v.as_str()) {
            result.insert(output_key.to_string(), value.to_string());
        }
    }

    if header.get("v_pred").is_some() {
        result.insert("header_v_pred".to_string(), "true".to_string());
    }

    if result.is_empty() {
        Ok(None)
    } else {
        Ok(Some(result))
    }
}

/// Ceiling on a single `__metadata__` value shipped to the frontend. A ModelSpec
/// thumbnail is a base64 data URI and is normally well under a megabyte; without
/// a cap a pathological blob would cross IPC on every model selection.
const MAX_METADATA_VALUE_BYTES: usize = 4 * 1024 * 1024;

/// Parse the safetensors JSON header and extract every `modelspec.*` field.
///
/// All fields are returned with the `modelspec.` prefix stripped, plus:
/// - `modelspec_keys`: comma-joined list of the field names that were actually
///   declared in the file, so the frontend can render unrecognised ModelSpec
///   fields without also surfacing the derived keys added by
///   [`read_modelspec_internal`].
/// - `architecture_inferred`: `"true"` when `architecture` came from tensor-key
///   inference rather than a declared `modelspec.architecture`.
pub(crate) fn read_safetensors_modelspec(
    path: &std::path::Path,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    let mut file = std::fs::File::open(path)?;

    // First 8 bytes: little-endian u64 header size
    let mut size_buf = [0u8; 8];
    file.read_exact(&mut size_buf)?;
    let header_size = u64::from_le_bytes(size_buf) as usize;

    // Sanity check: headers shouldn't be larger than 100 MB
    if header_size > 100 * 1024 * 1024 {
        return Err(AppError::Other("Safetensors header too large".into()));
    }

    // Read the JSON header
    let mut header_buf = vec![0u8; header_size];
    file.read_exact(&mut header_buf)?;

    let header: Value = serde_json::from_slice(&header_buf)?;

    let metadata = match header.get("__metadata__") {
        Some(Value::Object(m)) => m,
        _ => &serde_json::Map::new(),
    };

    let mut result = std::collections::HashMap::new();
    let mut declared_fields: Vec<String> = Vec::new();
    for (key, value) in metadata {
        // `__metadata__` is specified as string→string, but some trainers write
        // raw numbers and bools. Stringify those instead of dropping the field.
        let text = match value {
            Value::Null => continue,
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if let Some(field) = key.strip_prefix("modelspec.") {
            if text.len() > MAX_METADATA_VALUE_BYTES {
                log::warn!(
                    "Skipping oversized ModelSpec field '{}' ({} bytes) in {}",
                    field,
                    text.len(),
                    path.display()
                );
                continue;
            }
            declared_fields.push(field.to_string());
            result.insert(field.to_string(), text);
        } else if key == "prediction_type" && !result.contains_key("prediction_type") {
            result.insert("prediction_type".to_string(), text);
        }
    }

    if !declared_fields.is_empty() {
        declared_fields.sort();
        result.insert("modelspec_keys".to_string(), declared_fields.join(","));
    }

    if header.get("v_pred").is_some() {
        result.insert("header_v_pred".to_string(), "true".to_string());
    }

    // Comfy-Org's repacks declare the model in a `config` metadata entry. Ming
    // shares Z-Image's tensor layout, so this is what tells a renamed file
    // apart (and the Layer checkpoint from the Design one).
    if !result.contains_key("architecture") {
        if let (Some(config), Some(Value::Object(top))) = (metadata.get("config"), Some(&header)) {
            if let Some(arch) = architecture_from_repack_config(config, top) {
                result.insert("architecture".to_string(), arch.to_string());
                result.insert("architecture_inferred".to_string(), "true".to_string());
            }
        }
    }

    // If no modelspec.architecture, infer from tensor key patterns in the header
    if let Some(Value::Object(top)) = Some(&header) {
        if !result.contains_key("architecture") {
            if let Some(arch) = infer_architecture_from_keys(top) {
                result.insert("architecture".to_string(), arch);
                result.insert("architecture_inferred".to_string(), "true".to_string());
            }
        }
        // Which loader the weights actually need, independent of the folder the
        // file sits in. `__metadata__` is not a tensor and cannot match any of
        // the structural prefixes, so it is left in place.
        let names: Vec<&str> = top.keys().map(String::as_str).collect();
        if let Some(kind) = infer_model_kind_from_key_names(&names) {
            result.insert("model_kind".to_string(), kind.to_string());
            result.insert("model_kind_source".to_string(), "tensor_keys".to_string());
        }
        if has_vae_but_no_text_encoders(&names) {
            result.insert("baked_vae".to_string(), "true".to_string());
        }
    }

    if result.is_empty() {
        Ok(None)
    } else {
        Ok(Some(result))
    }
}

// --- GGUF header parsing ---------------------------------------------------
//
// GGUF files have no safetensors JSON header, but their binary header still
// carries a `general.architecture` string and the full tensor-name table, so
// the same structural detection used for safetensors applies. Only the header
// (metadata KV block + tensor-info block) is read, never the tensor data. The
// layout and value-type tags follow the GGUF v2/v3 spec as implemented by
// city96/ComfyUI-GGUF, which is what actually loads these files in the app.

const GGUF_MAGIC: u32 = 0x4655_4747; // "GGUF" little-endian
const GGUF_TYPE_UINT8: u32 = 0;
const GGUF_TYPE_INT8: u32 = 1;
const GGUF_TYPE_UINT16: u32 = 2;
const GGUF_TYPE_INT16: u32 = 3;
const GGUF_TYPE_UINT32: u32 = 4;
const GGUF_TYPE_INT32: u32 = 5;
const GGUF_TYPE_FLOAT32: u32 = 6;
const GGUF_TYPE_BOOL: u32 = 7;
const GGUF_TYPE_STRING: u32 = 8;
const GGUF_TYPE_ARRAY: u32 = 9;
const GGUF_TYPE_UINT64: u32 = 10;
const GGUF_TYPE_INT64: u32 = 11;
const GGUF_TYPE_FLOAT64: u32 = 12;

const GGUF_MAX_STRING_LEN: u64 = 1024 * 1024; // 1 MB
const GGUF_MAX_KV_COUNT: u64 = 10_000;
const GGUF_MAX_TENSOR_COUNT: u64 = 200_000;
const GGUF_MAX_ARRAY_COUNT: u64 = 1_000_000_000;
const GGUF_MAX_NDIMS: u32 = 8;

fn read_u32_le<R: Read>(reader: &mut R) -> Result<u32, AppError> {
    let mut buf = [0u8; 4];
    reader.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_u64_le<R: Read>(reader: &mut R) -> Result<u64, AppError> {
    let mut buf = [0u8; 8];
    reader.read_exact(&mut buf)?;
    Ok(u64::from_le_bytes(buf))
}

/// Skip `n` bytes without allocating a buffer for them.
fn skip_bytes<R: Read>(reader: &mut R, mut n: u64) -> Result<(), AppError> {
    let mut chunk = [0u8; 4096];
    while n > 0 {
        let take = n.min(chunk.len() as u64) as usize;
        reader.read_exact(&mut chunk[..take])?;
        n -= take as u64;
    }
    Ok(())
}

/// Byte size of a fixed-width GGUF scalar value type, or `None` for
/// variable-length types (string, array).
fn gguf_scalar_size(vtype: u32) -> Option<u64> {
    match vtype {
        GGUF_TYPE_UINT8 | GGUF_TYPE_INT8 | GGUF_TYPE_BOOL => Some(1),
        GGUF_TYPE_UINT16 | GGUF_TYPE_INT16 => Some(2),
        GGUF_TYPE_UINT32 | GGUF_TYPE_INT32 | GGUF_TYPE_FLOAT32 => Some(4),
        GGUF_TYPE_UINT64 | GGUF_TYPE_INT64 | GGUF_TYPE_FLOAT64 => Some(8),
        _ => None,
    }
}

fn read_gguf_string<R: Read>(reader: &mut R) -> Result<String, AppError> {
    let len = read_u64_le(reader)?;
    if len > GGUF_MAX_STRING_LEN {
        return Err(AppError::Other("GGUF string too long".into()));
    }
    let mut buf = vec![0u8; len as usize];
    reader.read_exact(&mut buf)?;
    String::from_utf8(buf).map_err(|_| AppError::Other("Invalid UTF-8 in GGUF string".into()))
}

fn skip_gguf_string<R: Read>(reader: &mut R) -> Result<(), AppError> {
    let len = read_u64_le(reader)?;
    if len > GGUF_MAX_STRING_LEN {
        return Err(AppError::Other("GGUF string too long".into()));
    }
    skip_bytes(reader, len)
}

/// Skip a single GGUF metadata value of the given type (only the value body —
/// the type tag has already been read). Nested arrays are rejected; unknown
/// types are an error so a malformed header fails cleanly rather than desyncing.
fn skip_gguf_value<R: Read>(reader: &mut R, vtype: u32) -> Result<(), AppError> {
    if let Some(size) = gguf_scalar_size(vtype) {
        return skip_bytes(reader, size);
    }
    match vtype {
        GGUF_TYPE_STRING => skip_gguf_string(reader),
        GGUF_TYPE_ARRAY => {
            let elem_type = read_u32_le(reader)?;
            if elem_type == GGUF_TYPE_ARRAY {
                return Err(AppError::Other("Nested GGUF arrays unsupported".into()));
            }
            let count = read_u64_le(reader)?;
            if count > GGUF_MAX_ARRAY_COUNT {
                return Err(AppError::Other("GGUF array too long".into()));
            }
            if let Some(size) = gguf_scalar_size(elem_type) {
                skip_bytes(reader, size.saturating_mul(count))
            } else if elem_type == GGUF_TYPE_STRING {
                for _ in 0..count {
                    skip_gguf_string(reader)?;
                }
                Ok(())
            } else {
                Err(AppError::Other("Unknown GGUF array element type".into()))
            }
        }
        _ => Err(AppError::Other("Unknown GGUF value type".into())),
    }
}

/// Map a city96/ComfyUI-GGUF `general.architecture` value onto the app's
/// internal architecture string (the same space `infer_architecture_from_keys`
/// produces, so `family_from_architecture` consumes it unchanged).
fn gguf_arch_to_app_arch(gguf_arch: &str) -> Option<&'static str> {
    match gguf_arch.to_ascii_lowercase().as_str() {
        "flux" => Some("flux"),
        "sd1" => Some("stable-diffusion-v1-5"),
        "sdxl" => Some("stable-diffusion-xl-v1-base"),
        "sd3" => Some("stable-diffusion-3-medium"),
        "aura" | "auraflow" => Some("auraflow"),
        "wan" | "wan21" | "wan2.1" => Some("wan2.1"),
        "cosmos" => Some("cosmos_predict2"),
        "anima" => Some("anima"),
        "qwen_image" | "qwenimage" | "qwen-image" => Some("qwen_image"),
        "pixart" => Some("pixart"),
        "hunyuan_dit" | "hunyuandit" => Some("hunyuandit"),
        "kolors" => Some("kolors"),
        _ => None,
    }
}

/// Parse a GGUF header for structural architecture detection.
///
/// Returns `{"architecture": ..., "gguf_architecture": <raw>}` when the file's
/// architecture resolves from its tensor names or `general.architecture` key.
/// Any parse failure (truncated, non-GGUF, unexpected type) logs a warning and
/// returns `Ok(None)`: a malformed GGUF must degrade to filename detection,
/// never fail the whole modelspec read.
fn read_gguf_architecture_meta(
    path: &std::path::Path,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    match read_gguf_architecture_meta_inner(path) {
        Ok(meta) => Ok(meta),
        Err(e) => {
            log::warn!("GGUF header parse failed for {}: {}", path.display(), e);
            Ok(None)
        }
    }
}

fn read_gguf_architecture_meta_inner(
    path: &std::path::Path,
) -> Result<Option<std::collections::HashMap<String, String>>, AppError> {
    // BufReader is essential: the header is walked with many tiny read_exact
    // calls (one per string length, per tensor name, per dim), so an unbuffered
    // File would issue thousands of syscalls.
    let file = std::fs::File::open(path)?;
    let mut reader = std::io::BufReader::new(file);

    let magic = read_u32_le(&mut reader)?;
    if magic != GGUF_MAGIC {
        // Not a GGUF container; nothing to detect.
        return Ok(None);
    }
    let version = read_u32_le(&mut reader)?;
    if !(2..=3).contains(&version) {
        // v1 used 32-bit counts; attempting the 64-bit layout below on it would
        // misparse, but the caps catch the garbage and fall back to Ok(None).
        log::warn!("Unexpected GGUF version {} for {}", version, path.display());
    }

    let tensor_count = read_u64_le(&mut reader)?;
    if tensor_count > GGUF_MAX_TENSOR_COUNT {
        return Err(AppError::Other("GGUF tensor count too large".into()));
    }
    let kv_count = read_u64_le(&mut reader)?;
    if kv_count > GGUF_MAX_KV_COUNT {
        return Err(AppError::Other("GGUF KV count too large".into()));
    }

    // Metadata KV block: capture general.architecture, skip everything else.
    let mut general_arch: Option<String> = None;
    for _ in 0..kv_count {
        let key = read_gguf_string(&mut reader)?;
        let vtype = read_u32_le(&mut reader)?;
        if key == "general.architecture" && vtype == GGUF_TYPE_STRING {
            general_arch = Some(read_gguf_string(&mut reader)?);
        } else {
            skip_gguf_value(&mut reader, vtype)?;
        }
    }

    // Tensor-info block: name, dims, ggml type, offset. Collect names only.
    let mut names: Vec<String> = Vec::new();
    for _ in 0..tensor_count {
        let name = read_gguf_string(&mut reader)?;
        let n_dims = read_u32_le(&mut reader)?;
        if n_dims > GGUF_MAX_NDIMS {
            return Err(AppError::Other(
                "GGUF tensor has too many dimensions".into(),
            ));
        }
        skip_bytes(&mut reader, (n_dims as u64) * 8)?; // dims: n_dims * u64
        let _ggml_type = read_u32_le(&mut reader)?;
        let _offset = read_u64_le(&mut reader)?;
        names.push(name);
    }

    // Tensor names are ground truth and are checked first: they catch Anima's
    // `llm_adapter`, which a `general.architecture` of "cosmos" cannot tell from
    // plain Cosmos. Fall back to the declared architecture key otherwise.
    let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let architecture = infer_architecture_from_key_names(&name_refs).or_else(|| {
        general_arch
            .as_deref()
            .and_then(gguf_arch_to_app_arch)
            .map(str::to_string)
    });

    let mut result = std::collections::HashMap::new();
    // GGUF quantisation is only ever applied to a single component, so there is
    // no such thing as a GGUF full checkpoint with baked CLIP and VAE: a GGUF is
    // either a text encoder or a bare diffusion model. Recorded even when the
    // architecture is unknown, since the kind is certain either way.
    let kind = if gguf_is_text_model(general_arch.as_deref(), &name_refs) {
        "text_encoder"
    } else {
        "diffusion_model"
    };
    result.insert("model_kind".to_string(), kind.to_string());
    result.insert("model_kind_source".to_string(), "gguf".to_string());
    if let Some(architecture) = architecture {
        result.insert("architecture".to_string(), architecture);
    }
    if let Some(raw) = general_arch {
        result.insert("gguf_architecture".to_string(), raw);
    }
    Ok(Some(result))
}

/// Container prefix that the bulk of a checkpoint's tensors sit under.
///
/// Diffusion weights are rarely stored under bare names: ldm/sgm checkpoints
/// wrap them in `model.diffusion_model.`, the Cosmos family (including Anima)
/// uses `net.`, and audio models use `model.model.`. Architecture patterns only
/// match once the wrapper is stripped. Mirrors ComfyUI's
/// `unet_prefix_from_state_dict`, which is what actually has to load the file.
fn dominant_tensor_key_prefix(names: &[&str]) -> &'static str {
    const CANDIDATES: [&str; 4] = [
        "model.diffusion_model.",
        "diffusion_model.",
        "model.model.",
        "net.",
    ];
    let mut best = "";
    let mut best_count = 0usize;
    for candidate in CANDIDATES {
        let count = names.iter().filter(|k| k.starts_with(candidate)).count();
        if count > best_count {
            best_count = count;
            best = candidate;
        }
    }
    // A few stray matches are noise; a real container prefix covers most of the file.
    if best_count > 5 {
        best
    } else if names.iter().filter(|k| k.starts_with("model.")).count() > 5 {
        // Mirror ComfyUI's `unet_prefix_from_state_dict` fallback without
        // letting `"model."` shadow `model.diffusion_model.` / `model.model.`.
        "model."
    } else {
        ""
    }
}

/// `ming_image_layer` for the Layer checkpoint (learned pad tokens), else
/// `ming_image`.
fn ming_image_architecture(has_pad_token: bool) -> &'static str {
    if has_pad_token {
        "ming_image_layer"
    } else {
        "ming_image"
    }
}

/// Architecture named by a Comfy-Org repack's `config` metadata entry
/// (`{"transformer": {"image_model": "ming_image"}}`), with the tensor keys
/// to tell variants apart. `None` for anything not mapped here.
fn architecture_from_repack_config(
    config: &Value,
    header: &serde_json::Map<String, Value>,
) -> Option<&'static str> {
    let parsed: Value = match config {
        Value::String(text) => serde_json::from_str(text).ok()?,
        other => other.clone(),
    };
    match parsed.pointer("/transformer/image_model")?.as_str()? {
        "ming_image" => {
            let names: Vec<&str> = header.keys().map(String::as_str).collect();
            let prefix = dominant_tensor_key_prefix(&names);
            let pad = names
                .iter()
                .any(|k| k.strip_prefix(prefix).unwrap_or(k) == "cap_pad_token");
            Some(ming_image_architecture(pad))
        }
        _ => None,
    }
}

/// Infer model architecture from safetensors header keys.
///
/// Thin wrapper over [`infer_architecture_from_key_names`] that projects the
/// JSON header's object keys into `&str`s. GGUF detection calls the key-names
/// form directly with its tensor-name table.
fn infer_architecture_from_keys(header: &serde_json::Map<String, Value>) -> Option<String> {
    let names: Vec<&str> = header.keys().map(String::as_str).collect();
    infer_architecture_from_key_names(&names)
}

/// Infer model architecture by examining tensor key name patterns.
///
/// Patterns are matched against names with the container prefix stripped, so a
/// checkpoint saved as `model.diffusion_model.double_blocks.0…` is recognised
/// the same as a bare `double_blocks.0…` dump. The markers themselves follow
/// ComfyUI's `detect_unet_config`. Shared by the safetensors header reader and
/// the GGUF header reader — both hand it their tensor-name list.
fn infer_architecture_from_key_names(names: &[&str]) -> Option<String> {
    let prefix = dominant_tensor_key_prefix(names);
    let bare: Vec<&str> = if prefix.is_empty() {
        names.to_vec()
    } else {
        names
            .iter()
            .filter_map(|k| k.strip_prefix(prefix))
            .collect()
    };

    let starts_with = |p: &str| bare.iter().any(|k| k.starts_with(p));
    let contains = |s: &str| bare.iter().any(|k| k.contains(s));
    let has_key = |name: &str| bare.contains(&name);

    // Ming-Image: ComfyUI saves its Lumina-family DiT with a `__ming_image__`
    // marker buffer (Z-Image has none). The Layer checkpoint learned its pad
    // tokens; Design has none.
    if has_key("__ming_image__") {
        return Some(ming_image_architecture(has_key("cap_pad_token")).to_string());
    }

    // SenseNova U1.6: unified multimodal transformer with `fm_modules.fm_head`
    // and `_mot_gen` attention/vision projections (or compact unprefixed names).
    if contains("fm_modules.fm_head.conv1.weight")
        || (contains("vision_model_mot_gen.embeddings.patch_embedding.weight")
            && contains("q_proj_mot_gen"))
        || (has_key("head.conv1.weight")
            && has_key("patch_embed.patch_embedding.weight")
            && starts_with("layers.0.self_attn.q_proj."))
    {
        return Some("sensenova_u16".to_string());
    }

    // MiniMax-H3-Image: the H3 DiT (video patch embed plus the conditioning
    // projection) without the audio stream, as in ComfyUI's
    // `model_detection` (`minimax_h3_image` when `audio_patch_proj` is absent).
    // The audio-video H3 model is a video-mode model and keeps falling through.
    if has_key("video_patch_proj.weight")
        && has_key("condition_proj.weight")
        && !has_key("audio_patch_proj.weight")
    {
        return Some("minimax_h3_image".to_string());
    }

    // Anima: a Cosmos-Predict2 backbone plus a Qwen3 LLM adapter. Checked before
    // plain Cosmos because it shares that backbone — the adapter is what makes
    // it Anima, and what makes it require the Qwen3-0.6B text encoder. Check
    // both stripped (`bare`) and raw (`names`) keys with substring matching for
    // `.llm_adapter.` so nested wrappers (`model.diffusion_model.net.*`) and
    // mixed-prefix repacks are caught reliably.
    let has_anima_adapter = bare
        .iter()
        .any(|k| k.starts_with("llm_adapter.") || k.contains(".llm_adapter."))
        || names
            .iter()
            .any(|k| k.starts_with("llm_adapter.") || k.contains(".llm_adapter."));
    if has_anima_adapter && contains("blocks.0.mlp.layer1.") {
        return Some("anima".to_string());
    }
    if starts_with("blocks.0.mlp.layer1.") {
        return Some("cosmos_predict2".to_string());
    }

    // MiniMax H3, as in ComfyUI's detect_unet_config: the DiT has a video patch
    // projection, and only the audio-video model an audio one (MiniMax-H3-Image
    // is the same DiT without audio). A LoRA has neither, only block and token
    // refiner layers; it is read as the video model, the one MooshieUI runs.
    // Checked before the classic-UNet fallback below, which would otherwise call
    // any `diffusion_model.`-prefixed H3 LoRA an SD 1.5 one.
    if has_key("video_patch_proj.weight") {
        return Some(if has_key("audio_patch_proj.weight") {
            "minimax_h3".to_string()
        } else {
            "minimax_h3_image".to_string()
        });
    }
    if starts_with("token_refiner.blocks.") && starts_with("blocks.0.attn.qkv_proj.") {
        return Some("minimax_h3".to_string());
    }

    // Wan 2.1 (DiT video model)
    if has_key("head.modulation") {
        return Some("wan2.1".to_string());
    }

    // FLUX 3: per-mode early blocks plus single-stream modulations, as in
    // ComfyUI's detect_unet_config. Only the distilled flow-map checkpoint
    // carries `ref_time_in`. Checked before Flux, which shares `single_blocks.`.
    if has_key("content_mode_blocks.image.0.attn_out.weight")
        && has_key("single_stream_modulations.txt.lin.weight")
    {
        return Some(if has_key("ref_time_in.in_layer.weight") {
            "flux3_flowmap".to_string()
        } else {
            "flux3".to_string()
        });
    }

    // MOSS-Image: one shared block modulation plus fused FFN up/gate layers, as
    // in ComfyUI's detect_unet_config. SFT and Base share the same keys.
    if has_key("shared_block_modulation.weight") && has_key("layers.0.proj.ffn_up_gate.weight") {
        return Some("moss_image".to_string());
    }

    // Ideogram 4 / 4.6: 4.6 adds `ref_latent_proj.weight` for 2x2 reference tokens.
    if has_key("embed_image_indicator.weight") && has_key("final_layer.linear.weight") {
        if has_key("ref_latent_proj.weight") {
            return Some("ideogram46".to_string());
        }
        return Some("ideogram4".to_string());
    }

    // Flux 2: Flux-style blocks plus shared stream modulations, as in ComfyUI's
    // detect_unet_config. The single-block count tells the sizes apart
    // (Klein 4B 20, Klein 9B 24, Dev 48); base and distilled share their keys.
    if has_key("double_stream_modulation_img.lin.weight") {
        let singles = bare
            .iter()
            .filter_map(|k| k.strip_prefix("single_blocks."))
            .filter_map(|rest| rest.split('.').next())
            .collect::<std::collections::HashSet<_>>()
            .len();
        return Some(
            match singles {
                20 => "flux2_klein_4b",
                24 => "flux2_klein_9b",
                48 => "flux2_dev",
                _ => "flux2",
            }
            .to_string(),
        );
    }

    // Flux: uses double_blocks / single_blocks (DiT architecture)
    if starts_with("double_blocks.") && starts_with("single_blocks.") {
        return Some("flux".to_string());
    }

    // Qwen-Image 2.1: a text projection with its own norm and one shared
    // modulation (ComfyUI's model_detection `qwen_image21_keys`). Checked
    // before Qwen-Image 1, whose encoder and VAE it cannot use.
    if has_key("txt_in.text_norm.weight")
        && has_key("modulation.1.weight")
        && has_key("img_in.weight")
        && starts_with("transformer_blocks.")
    {
        return Some("qwen_image21".to_string());
    }

    // Qwen-Image: MMDiT with a dedicated text-stream norm
    if has_key("txt_norm.weight") && starts_with("transformer_blocks.") {
        return Some("qwen_image".to_string());
    }

    // SD3 / SD3.5: uses joint_blocks (MMDiT architecture)
    if starts_with("joint_blocks.") || starts_with("transformer_blocks.0.attn.add_q_proj.") {
        return Some("stable-diffusion-3-medium".to_string());
    }

    // AuraFlow: has single_transformer_blocks + double_transformer_blocks
    if starts_with("double_transformer_blocks.") && starts_with("single_transformer_blocks.") {
        return Some("auraflow".to_string());
    }

    // HunyuanDiT: mlp_t5 + pooler patterns
    if contains("mlp_t5") {
        return Some("hunyuandit".to_string());
    }

    // Stable Cascade: has "down_blocks" + "up_blocks" with "clip_txt_mapper"
    if contains("clip_txt_mapper") {
        return Some("stable_cascade".to_string());
    }

    // PixArt: diffusers files carry the `adaln_single.` conditioning stack,
    // original and ComfyUI-saved ones `t_block.1.weight` (ComfyUI's own marker).
    // Alpha adds a resolution / aspect micro-condition that Sigma lacks, and
    // decodes with the SD 1.5 VAE instead of the SDXL one.
    if starts_with("adaln_single.") || has_key("t_block.1.weight") {
        let alpha =
            starts_with("adaln_single.emb.resolution_embedder.") || starts_with("ar_embedder.");
        return Some(if alpha { "pixart_alpha" } else { "pixart" }.to_string());
    }

    // Kolors: an SDXL UNet plus the ChatGLM3 text projection (encoder_hid_proj),
    // in diffusers or ldm layout. Checked before the SDXL UNet test below,
    // which it would otherwise pass.
    if starts_with("encoder_hid_proj.") {
        return Some("kolors".to_string());
    }
    if contains("chatglm") {
        return Some("kolors".to_string());
    }

    // Classic UNet architectures (SD 1.5 / SDXL)
    let is_unet_prefix = prefix == "model.diffusion_model." || prefix == "diffusion_model.";
    if is_unet_prefix || starts_with("input_blocks.") {
        // SDXL check: has label_emb (y-embedding for SDXL's 2816-dim vector) or
        // conditioner.embedders.1 (dual text encoder in a full checkpoint, which
        // sits outside the diffusion-model prefix so it is matched unstripped).
        let is_sdxl = contains("label_emb")
            || names
                .iter()
                .any(|k| k.starts_with("conditioner.embedders.1."));
        if is_sdxl {
            return Some("stable-diffusion-xl-v1-base".to_string());
        }
        return Some("stable-diffusion-v1-5".to_string());
    }

    None
}

/// Tensor trees that only a full single-file checkpoint carries. `first_stage_model.`
/// is the ldm/sgm VAE, the others are baked text encoders (`text_encoders.` is
/// ComfyUI's all-in-one packing used by the fp8 Flux/SD3 releases). Presence of
/// any of these is what makes `CheckpointLoaderSimple` able to return a CLIP and
/// a VAE instead of `None`.
const FULL_CHECKPOINT_KEY_PREFIXES: [&str; 4] = [
    "cond_stage_model.",
    "conditioner.embedders.",
    "first_stage_model.",
    "text_encoders.",
];

/// Containers that hold diffusion weights. A full checkpoint carries these too,
/// so they are only conclusive once the prefixes above are known to be absent.
const DIFFUSION_KEY_PREFIXES: [&str; 7] = [
    "model.diffusion_model.",
    "diffusion_model.",
    "double_blocks.",
    "single_blocks.",
    "joint_blocks.",
    "transformer_blocks.",
    "net.",
];

/// A handful of matches is noise (a stray buffer, a merge artefact); a real
/// tensor tree covers dozens of keys. Same reasoning as
/// [`dominant_tensor_key_prefix`].
const MIN_TENSOR_TREE_KEYS: usize = 5;

/// Standalone text encoders, after ComfyUI's `detect_te_model`: CLIP
/// (`text_model.encoder.`), T5 (`encoder.block.`), T5Gemma/Jina
/// (`model.encoder.layers.`) and multimodal LLMs that nest their decoder
/// (`model.language_model.` for Qwen3.5, `language_model.model.` for Gemma 3).
const TEXT_ENCODER_KEY_PREFIXES: [&str; 5] = [
    "text_model.encoder.",
    "encoder.block.",
    "model.encoder.layers.",
    "model.language_model.layers.",
    "language_model.model.layers.",
];

/// Plain LLM encoders (Qwen, Llama, Gemma, Mistral) keep their layers under
/// `model.layers.`. That prefix alone is too generic to trust, so it only
/// counts beside the LLM's token-embedding table. (Z-Image's DiT uses a bare
/// `layers.`, so it never matches.)
const LLM_LAYER_PREFIX: &str = "model.layers.";
const LLM_EMBEDDING_KEYS: [&str; 2] = [
    "model.embed_tokens.weight",
    "model.language_model.embed_tokens.weight",
];

/// Every image VAE ComfyUI loads has a `decoder.` tree (LDM `decoder.up.`,
/// Wan/Qwen-Image `decoder.upsamples.`, diffusers `decoder.up_blocks.`). Only
/// consulted once checkpoint, diffusion and text-encoder signatures are absent:
/// inside a full checkpoint the VAE sits under `first_stage_model.` instead.
const VAE_KEY_PREFIX: &str = "decoder.";

/// Infer whether a file is a full checkpoint or a bare diffusion model from its
/// tensor names.
///
/// This is the structural answer to "which loader does this file need", which is
/// otherwise guessed from whichever folder the file happens to sit in. A Flux
/// unet dropped into `checkpoints/` and an SDXL checkpoint dropped into
/// `diffusion_models/` both load wrong (or not at all) on the folder-based guess,
/// and the weights themselves are the only signal that cannot be renamed away.
///
/// It also recognises the two components people most often load as a model by
/// mistake, `text_encoder` and `vae`, so the UI can say what the file is
/// instead of ComfyUI failing on it. Those are checked last: a file that
/// carries checkpoint or diffusion signatures is never reclassified.
///
/// Returns `None` when no signature is present (a LoRA, an embedding, an
/// unrecognised container) so callers keep their folder-based default rather than
/// acting on a coin flip.
fn infer_model_kind_from_key_names(names: &[&str]) -> Option<&'static str> {
    let has_tree = |prefix: &str| {
        names.iter().filter(|k| k.starts_with(prefix)).count() > MIN_TENSOR_TREE_KEYS
    };
    if has_vae_but_no_text_encoders(names) {
        // `CheckpointLoaderSimple` returns a `None` CLIP for it, so it has to
        // load as a diffusion model with its encoders picked separately.
        return Some("diffusion_model");
    }
    if FULL_CHECKPOINT_KEY_PREFIXES.iter().copied().any(has_tree) {
        return Some("checkpoint");
    }
    if DIFFUSION_KEY_PREFIXES.iter().copied().any(has_tree) {
        return Some("diffusion_model");
    }
    // A diffusers-layout Kolors UNet (Kwai-Kolors' `unet/` weights) has no
    // container prefix; its ChatGLM3 projection is what marks it.
    if has_tree("down_blocks.") && names.contains(&"encoder_hid_proj.weight") {
        return Some("diffusion_model");
    }
    let is_llm = has_tree(LLM_LAYER_PREFIX) && names.iter().any(|k| LLM_EMBEDDING_KEYS.contains(k));
    if is_llm || TEXT_ENCODER_KEY_PREFIXES.iter().copied().any(has_tree) {
        return Some("text_encoder");
    }
    if has_tree(VAE_KEY_PREFIX) {
        return Some("vae");
    }
    None
}

/// Prefixes under which a full checkpoint bakes its text encoders.
const BAKED_TEXT_ENCODER_KEY_PREFIXES: [&str; 3] = [
    "cond_stage_model.",
    "conditioner.embedders.",
    "text_encoders.",
];

/// A file with diffusion weights and a baked VAE (`first_stage_model.`) but no
/// text encoders. Stability's own SD3 / SD3.5 release files
/// (`sd3.5_large.safetensors`, `sd3.5_medium.safetensors`, ...) are built this
/// way: ComfyUI loads their MODEL and VAE with `CheckpointLoaderSimple` and the
/// encoders with `TripleCLIPLoader`. Reported as `baked_vae` so the loader can
/// still take the VAE from the file.
fn has_vae_but_no_text_encoders(names: &[&str]) -> bool {
    let has_tree = |prefix: &str| {
        names.iter().filter(|k| k.starts_with(prefix)).count() > MIN_TENSOR_TREE_KEYS
    };
    has_tree("first_stage_model.")
        && !BAKED_TEXT_ENCODER_KEY_PREFIXES
            .iter()
            .copied()
            .any(has_tree)
        && ["model.diffusion_model.", "diffusion_model."]
            .iter()
            .copied()
            .any(has_tree)
}

/// llama.cpp text-model architectures that ship as GGUF text encoders, after
/// ComfyUI-GGUF's `TXT_ARCH_LIST` plus the plain LLM families encoders are cut
/// from. An unlisted architecture keeps the diffusion-model default, so a new
/// image architecture can never be mistaken for an encoder.
const GGUF_TEXT_ARCHITECTURES: [&str; 13] = [
    "t5",
    "t5encoder",
    "umt5",
    "llama",
    "mistral",
    "qwen2",
    "qwen2vl",
    "qwen3",
    "qwen3vl",
    "qwen3moe",
    "gemma",
    "gemma2",
    "gemma3",
];

/// Whether a GGUF holds a text model rather than diffusion weights: a known
/// text architecture, or llama.cpp's `token_embd.weight` token table, which
/// every llama.cpp-converted text model has and no image GGUF does.
fn gguf_is_text_model(general_arch: Option<&str>, names: &[&str]) -> bool {
    names.contains(&"token_embd.weight")
        || general_arch.is_some_and(|arch| {
            GGUF_TEXT_ARCHITECTURES.contains(&arch.to_ascii_lowercase().as_str())
        })
}

/// Map a structurally inferred architecture onto the app's model family.
///
/// Only architectures that map unambiguously onto a single family are listed:
/// tensor keys cannot tell a Flux dev from a schnell, or an Illustrious from a
/// stock SDXL, so those resolve to the generic family and are only ever used to
/// fill in a family that other detection left unknown.
fn family_from_architecture(architecture: &str) -> Option<&'static str> {
    if let Some(family) = crate::architectures::family_from_tensor_architecture(architecture) {
        return Some(family);
    }
    match architecture {
        "anima" => Some("anima"),
        "flux" => Some("flux"),
        "flux3_flowmap" => Some("flux3klein"),
        "flux3" => Some("flux3kleinbase"),
        // Flux.2 Klein's flux2_klein_4b / flux2_klein_9b are registered
        // (architectures/flux2_klein.rs).
        "flux2_dev" => Some("flux2d"),
        "minimax_h3" => Some("minimaxh3"),
        "ideogram4" => Some("ideogram4"),
        "qwen_image" => Some("qwen"),
        "auraflow" => Some("auraflow"),
        "hunyuandit" => Some("hunyuandit"),
        "kolors" => Some("kolors"),
        "stable-diffusion-xl-v1-base" => Some("sdxl"),
        "stable-diffusion-v1-5" => Some("sd15"),
        _ => None,
    }
}

/// Structural class of a model family. Families that share tensor-key topology
/// share a class, because structural detection can prove which class a file
/// belongs to but not which sub-family within it (tensor keys cannot tell an
/// Illustrious from a stock SDXL, or a Flux dev from a schnell).
///
/// `None` means the family has no implemented structural signature, so a
/// structural guess must never override it (e.g. Krea 2, Z-Image, Flux 2
/// variants). This keeps the veto conservative: it only fires when the file's
/// weights prove a *different, known* class than the filename claimed.
fn architecture_class(family: &str) -> Option<&'static str> {
    if let Some(class) = crate::architectures::architecture_class(family) {
        return Some(class);
    }
    match family {
        // Classic SDXL-shaped UNets. Mugen is SDXL-shaped too (it is driven with
        // SDXL-style sampling in templates/mod.rs), so a mugen-by-filename tag is
        // a compatible refinement of a structural SDXL result, not a conflict.
        "sdxl" | "illustrious" | "pony" | "mugen" => Some("sdxl"),
        "sd15" => Some("sd15"),
        "flux" | "flux1d" | "flux1s" | "flux1krea" | "chroma" => Some("flux"),
        // Separate classes on purpose: the tensor keys prove distilled vs base,
        // so they correct a filename that names the other checkpoint.
        "flux3klein" => Some("flux3_flowmap"),
        "flux3kleinbase" => Some("flux3"),
        // Flux 2 sizes are told apart by their keys (Klein's classes come from
        // the registry), so a Klein file named Dev is corrected and vice versa.
        "flux2d" => Some("flux2_dev"),
        "minimaxh3" => Some("minimax_h3"),
        "ideogram4" => Some("ideogram4"),
        "anima" => Some("anima"),
        "qwen" => Some("qwen_image"),
        "auraflow" => Some("auraflow"),
        "hunyuandit" => Some("hunyuandit"),
        _ => None,
    }
}

/// Read `{stem}.png` / `.jpg` sidecar preview next to a model file, if present.
pub(crate) fn read_model_sidecar_thumbnail_pub(path: &std::path::Path) -> Option<String> {
    read_model_sidecar_thumbnail(path)
}

fn read_model_sidecar_thumbnail(path: &std::path::Path) -> Option<String> {
    let model_dir = path.parent()?;
    let stem = path.file_stem()?.to_str()?;
    let candidates = [
        model_dir.join(format!("{}.png", stem)),
        model_dir.join(format!("{}.jpg", stem)),
        model_dir.join(format!("{}.jpeg", stem)),
        model_dir.join(format!("{}.preview.png", stem)),
        model_dir.join(format!("{}.preview.jpg", stem)),
    ];
    for candidate in &candidates {
        if candidate.exists() {
            if let Ok(bytes) = std::fs::read(candidate) {
                use base64::Engine as _;
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                let mime = match candidate.extension().and_then(|e| e.to_str()).unwrap_or("") {
                    "jpg" | "jpeg" => "image/jpeg",
                    _ => "image/png",
                };
                return Some(format!("data:{};base64,{}", mime, b64));
            }
            break;
        }
    }
    None
}

/// Combined LoRA information from ModelSpec + CivitAI.
#[derive(Debug, Serialize)]
pub struct LoraCivitaiInfo {
    pub filename: String,
    pub hash: Option<String>,
    pub family: Option<String>,
    /// "data:<mime>;base64,..." for local sidecar, "https://..." for CivitAI, or None.
    pub thumbnail_url: Option<String>,
    pub civitai_name: Option<String>,
    pub civitai_description: Option<String>,
    pub civitai_model_id: Option<u64>,
    /// CivitAI rates the model as mature, so its page lives on civitai.red.
    pub civitai_nsfw: Option<bool>,
    pub civitai_version_id: Option<u64>,
    pub civitai_base_model: Option<String>,
    pub civitai_images: Vec<LoraCivitaiImage>,
    pub civitai_trigger_words: Vec<String>,
    pub civitai_download_count: Option<u64>,
    pub civitai_thumbs_up_count: Option<u64>,
    pub civitai_creator: Option<String>,
    pub modelspec_title: Option<String>,
    pub modelspec_author: Option<String>,
    pub modelspec_architecture: Option<String>,
    pub modelspec_trigger_phrase: Option<String>,
    pub modelspec_description: Option<String>,
    pub modelspec_tags: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LoraCivitaiImage {
    pub url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub nsfw: Option<String>,
}

/// Combined checkpoint information from ModelSpec + local sidecar thumbnail + CivitAI hash lookup.
#[derive(Debug, Serialize)]
pub struct CheckpointCivitaiInfo {
    pub filename: String,
    pub hash: Option<String>,
    pub display_name: Option<String>,
    pub base_model: Option<String>,
    pub family: Option<String>,
    /// "data:<mime>;base64,..." for local sidecar, "https://..." for CivitAI, or None.
    pub thumbnail_url: Option<String>,
    pub civitai_model_id: Option<u64>,
    /// CivitAI rates the model as mature, so its page lives on civitai.red.
    pub civitai_nsfw: Option<bool>,
    pub civitai_version_id: Option<u64>,
    pub civitai_description: Option<String>,
    /// All sample images returned by CivitAI (independent of whether a sidecar exists).
    pub civitai_images: Vec<LoraCivitaiImage>,
    pub civitai_download_count: Option<u64>,
    pub civitai_thumbs_up_count: Option<u64>,
    pub civitai_creator: Option<String>,
    pub modelspec_title: Option<String>,
    pub modelspec_author: Option<String>,
    pub modelspec_architecture: Option<String>,
    pub modelspec_description: Option<String>,
    pub modelspec_tags: Option<String>,
}

/// All known subdirectory names that map to a given ComfyUI model category.
/// Must stay in sync with the YAML generated in `process.rs`.
pub(crate) fn category_subdirs(category: &str) -> &'static [&'static str] {
    match category {
        "checkpoints" => &[
            "checkpoints",
            "Stable-diffusion",
            "Stable-Diffusion",
            "StableDiffusion",
            "models/Stable-diffusion",
            "Models/Stable-Diffusion",
            "Models/StableDiffusion",
        ],
        "loras" => &[
            "loras",
            "lora",
            "Lora",
            "LoRA",
            "LoRAs",
            "LORA",
            "Loras",
            "LyCORIS",
            "lycoris",
            "models/Lora",
            "models/loras",
            "models/LyCORIS",
            "Models/Lora",
            "Models/loras",
            "Models/LyCORIS",
        ],
        "vae" => &["vae", "VAE", "models/VAE", "Models/VAE"],
        "upscale_models" => &[
            "upscale_models",
            "ESRGAN",
            "models/ESRGAN",
            "models/RealESRGAN",
            "Models/ESRGAN",
            "Models/RealESRGAN",
        ],
        "latent_upscale_models" => &[
            "latent_upscale_models",
            "LatentUpscaleModels",
            "models/latent_upscale_models",
            "Models/latent_upscale_models",
        ],
        "embeddings" => &[
            "embeddings",
            "models/TextualInversion",
            "Models/TextualInversion",
        ],
        "controlnet" => &[
            "controlnet",
            "ControlNet",
            "models/ControlNet",
            "Models/ControlNet",
        ],
        "clip" => &["clip", "models/clip", "Models/clip"],
        "unet" => &["unet", "models/unet", "Models/unet"],
        "diffusion_models" => &[
            "diffusion_models",
            "DiffusionModels",
            "models/diffusion_models",
            "models/DiffusionModels",
            "Models/diffusion_models",
            "Models/DiffusionModels",
        ],
        "text_encoders" => &[
            "text_encoders",
            "TextEncoders",
            "models/text_encoders",
            "models/TextEncoders",
            "Models/text_encoders",
            "Models/TextEncoders",
        ],
        "ultralytics" => &["ultralytics", "models/ultralytics", "Models/ultralytics"],
        "model_patches" => &[
            "model_patches",
            "ModelPatches",
            "models/model_patches",
            "Models/model_patches",
        ],
        "optical_flow" => &[
            "optical_flow",
            "OpticalFlow",
            "models/optical_flow",
            "Models/optical_flow",
        ],
        "style_models" => &[
            "style_models",
            "StyleModels",
            "models/style_models",
            "Models/style_models",
        ],
        "ipadapter" => &[
            "ipadapter",
            "IPAdapter",
            "ip_adapter",
            "models/ipadapter",
            "Models/ipadapter",
        ],
        "background_removal" => &[
            "background_removal",
            "models/background_removal",
            "Models/background_removal",
        ],
        "geometry_estimation" => &[
            "geometry_estimation",
            "models/geometry_estimation",
            "Models/geometry_estimation",
        ],
        "clip_vision" => &[
            "clip_vision",
            "CLIPVision",
            "models/clip_vision",
            "Models/clip_vision",
        ],
        "audio_encoders" => &[
            "audio_encoders",
            "AudioEncoders",
            "models/audio_encoders",
            "Models/audio_encoders",
        ],
        _ => &[],
    }
}

/// Resolve a model file path by searching the primary ComfyUI models directory
/// and then any extra_model_paths directories (newline-separated).
/// For extra paths, tries all known subdirectory variants for the category
/// (matching the YAML config given to ComfyUI) and also tries the file
/// directly in the root (flat directory case).
pub(crate) fn resolve_model_path(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    category: &str,
    filename: &str,
) -> Option<std::path::PathBuf> {
    if !is_safe_path_component(category) || !is_safe_relative_model_path(filename) {
        return None;
    }

    // Primary ComfyUI directory always uses the canonical category name
    let primary = std::path::Path::new(comfyui_path)
        .join("models")
        .join(category)
        .join(filename);
    if primary.exists() {
        return Some(primary);
    }

    if let Some(extra) = extra_model_paths {
        let subdirs = category_subdirs(category);
        for dir in extra
            .split('\n')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            let base = resolve_extra_model_root(std::path::Path::new(dir));
            // Try all known subdirectory variants for this category
            for subdir in subdirs {
                let candidate = base.join(subdir).join(filename);
                if candidate.exists() {
                    return Some(candidate);
                }
            }
            // Flat directory: file directly in the root
            let flat = base.join(filename);
            if flat.exists() {
                return Some(flat);
            }
        }
    }
    None
}

pub(crate) fn validate_lora_files_for_generation(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    loras: &[crate::comfyui::types::LoraParam],
) -> Result<(), AppError> {
    for lora in loras {
        let name = lora.name.trim();
        if name.is_empty() {
            continue;
        }
        let path = resolve_model_path(comfyui_path, extra_model_paths, "loras", name)
            .ok_or_else(|| AppError::InvalidWorkflow(format!("LoRA file not found: '{}'", name)))?;
        crate::comfyui::client::validate_downloaded_model_file(&path, name).map_err(|e| {
            AppError::InvalidWorkflow(format!(
                "LoRA file '{}' is invalid and needs to be re-downloaded: {}",
                name, e
            ))
        })?;
    }
    Ok(())
}

/// Whether generation-time checks can look for model files on this machine.
///
/// Only the app-launched ComfyUI loads its models from the local
/// `comfyui_path` / `extra_model_paths`. A remote server lists and loads its
/// own files, which need not exist here at all, so a local lookup would reject
/// every LoRA or model the server offers.
pub(crate) fn generation_models_are_local(config: &crate::config::AppConfig) -> bool {
    matches!(config.server_mode, crate::config::ServerMode::AutoLaunch)
}

/// Whether generation-time checks can look for model files on local disk for a
/// specific target worker. Returns `false` whenever the target worker is a
/// remote ComfyUI instance (even when global `server_mode` is `AutoLaunch`), or
/// when automatic dispatch is used and no enabled local non-on-demand worker exists.
pub(crate) fn generation_models_are_local_for_worker(
    config: &crate::config::AppConfig,
    gpu_manager: &crate::comfyui::gpu_manager::GpuManager,
    target_worker: Option<u32>,
) -> bool {
    if !generation_models_are_local(config) {
        return false;
    }
    if let Some(wid) = target_worker {
        return !gpu_manager.is_remote_worker(wid);
    }
    config.gpu_workers.is_empty()
        || config
            .gpu_workers
            .iter()
            .any(|w| w.enabled && !w.is_remote())
}

/// [`validate_lora_files_for_generation`] against the configured install,
/// skipped when the LoRAs live on a remote ComfyUI server.
pub(crate) fn validate_generation_loras(
    config: &crate::config::AppConfig,
    loras: &[crate::comfyui::types::LoraParam],
) -> Result<(), AppError> {
    if !generation_models_are_local(config) {
        return Ok(());
    }
    validate_lora_files_for_generation(
        &config.comfyui_path,
        config.extra_model_paths.as_deref(),
        loras,
    )
}

/// Worker-aware variant of [`validate_generation_loras`]: skips local-disk
/// LoRA existence checks when `target_worker` points to a remote ComfyUI worker.
pub(crate) fn validate_generation_loras_for_worker(
    config: &crate::config::AppConfig,
    gpu_manager: &crate::comfyui::gpu_manager::GpuManager,
    target_worker: Option<u32>,
    loras: &[crate::comfyui::types::LoraParam],
) -> Result<(), AppError> {
    if !generation_models_are_local_for_worker(config, gpu_manager, target_worker) {
        return Ok(());
    }
    validate_lora_files_for_generation(
        &config.comfyui_path,
        config.extra_model_paths.as_deref(),
        loras,
    )
}

#[cfg(test)]
mod generation_lora_validation_tests {
    use super::*;
    use crate::comfyui::gpu_manager::GpuManager;
    use crate::config::{AppConfig, GpuWorkerConfig, ServerMode};

    fn missing_lora() -> Vec<crate::comfyui::types::LoraParam> {
        vec![crate::comfyui::types::LoraParam {
            name: "only-on-the-server.safetensors".to_string(),
            strength_model: 1.0,
            strength_clip: 1.0,
        }]
    }

    fn config(mode: ServerMode) -> AppConfig {
        let dir = std::env::temp_dir().join("mooshie-lora-validation-test-empty");
        AppConfig {
            server_mode: mode,
            comfyui_path: dir.to_string_lossy().to_string(),
            extra_model_paths: None,
            ..AppConfig::default()
        }
    }

    #[test]
    fn remote_server_loras_are_not_looked_up_locally() {
        assert!(!generation_models_are_local(&config(ServerMode::Remote)));
        assert!(validate_generation_loras(&config(ServerMode::Remote), &missing_lora()).is_ok());
    }

    #[test]
    fn local_server_still_rejects_a_missing_lora() {
        assert!(generation_models_are_local(&config(ServerMode::AutoLaunch)));
        let err = validate_generation_loras(&config(ServerMode::AutoLaunch), &missing_lora())
            .expect_err("a LoRA missing from the local install must be rejected");
        assert!(err.to_string().contains("LoRA file not found"));
    }

    #[test]
    fn remote_worker_in_autolaunch_skips_local_lora_and_model_validation() {
        let mut cfg = config(ServerMode::AutoLaunch);
        cfg.gpu_workers = vec![
            GpuWorkerConfig {
                gpu_index: 0,
                port: Some(8188),
                enabled: true,
                label: Some("Local".to_string()),
                vram_mode: None,
                remote_url: None,
                on_demand: false,
                ..Default::default()
            },
            GpuWorkerConfig {
                gpu_index: 0,
                port: None,
                enabled: true,
                label: Some("Colab G4".to_string()),
                vram_mode: None,
                remote_url: Some("http://127.0.0.1:18188".to_string()),
                on_demand: true,
                ..Default::default()
            },
        ];
        let gm = GpuManager::new(&cfg, reqwest::Client::new());

        // Targeting the remote worker skips local-disk checks even in AutoLaunch mode.
        assert!(!generation_models_are_local_for_worker(&cfg, &gm, Some(1)));
        assert!(validate_generation_loras_for_worker(&cfg, &gm, Some(1), &missing_lora()).is_ok());

        // Local auto-dispatch and explicit local worker 0 still validate against disk.
        assert!(generation_models_are_local_for_worker(&cfg, &gm, None));
        assert!(generation_models_are_local_for_worker(&cfg, &gm, Some(0)));
        assert!(validate_generation_loras_for_worker(&cfg, &gm, Some(0), &missing_lora()).is_err());
    }
}

/// Fetch combined LoRA info: hash the file, look up on CivitAI, read ModelSpec.
/// Returns structured info for the LoRA gallery panel.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_lora_civitai_info(
    state: State<'_, Arc<AppState>>,
    filename: String,
) -> Result<LoraCivitaiInfo, AppError> {
    let (comfyui_path, extra_model_paths, civitai_api_key) = {
        let config = state.config.read().await;
        if config.comfyui_path.is_empty() {
            return Err(AppError::Other("ComfyUI path not configured".into()));
        }
        (
            config.comfyui_path.clone(),
            config.extra_model_paths.clone(),
            config.civitai_key(),
        )
    };

    let path = resolve_model_path(
        &comfyui_path,
        extra_model_paths.as_deref(),
        "loras",
        &filename,
    )
    .ok_or_else(|| {
        log::warn!(
            "LoRA file not found: '{}' (comfyui_path='{}', extra_model_paths={:?})",
            filename,
            comfyui_path,
            extra_model_paths
        );
        AppError::Other(format!("LoRA file not found: {}", filename))
    })?;

    log::debug!("Resolved LoRA '{}' → {:?}", filename, path);

    let sidecar_thumbnail = read_model_sidecar_thumbnail(&path);
    let resolved_modelspec = read_modelspec_internal(state.inner(), "loras", &filename).await?;

    // Read modelspec in parallel-friendly manner (sync I/O in blocking task)
    let modelspec = if filename.ends_with(".safetensors") {
        read_safetensors_modelspec(&path).ok().flatten()
    } else {
        None
    };

    // Hash the file in a blocking task (can take seconds for large files)
    let path_clone = path.clone();
    let sha256 = tokio::task::spawn_blocking(move || full_sha256(&path_clone))
        .await
        .map_err(|e| AppError::Other(format!("Hash task failed: {}", e)))??;
    let autov2 = autov2_hash(&sha256);

    // Look up on CivitAI by hash
    let civitai_url = format!(
        "https://civitai.com/api/v1/model-versions/by-hash/{}",
        autov2
    );
    let client = state.civitai_http_client().await?;
    let mut civitai_req = client
        .get(&civitai_url)
        .header("User-Agent", "MooshieUI/0.3.9");
    if let Some(key) = civitai_api_key.filter(|v| !v.trim().is_empty()) {
        civitai_req = civitai_req.bearer_auth(key);
    }
    let civitai_resp = civitai_req.send().await;

    let mut info = LoraCivitaiInfo {
        filename: filename.clone(),
        hash: Some(autov2),
        family: resolved_modelspec
            .as_ref()
            .and_then(|m| m.get("family").cloned()),
        thumbnail_url: sidecar_thumbnail,
        civitai_name: None,
        civitai_description: None,
        civitai_model_id: None,
        civitai_nsfw: None,
        civitai_version_id: None,
        civitai_base_model: None,
        civitai_images: Vec::new(),
        civitai_trigger_words: Vec::new(),
        civitai_download_count: None,
        civitai_thumbs_up_count: None,
        civitai_creator: None,
        modelspec_title: modelspec.as_ref().and_then(|m| m.get("title").cloned()),
        modelspec_author: modelspec.as_ref().and_then(|m| m.get("author").cloned()),
        modelspec_architecture: modelspec
            .as_ref()
            .and_then(|m| m.get("architecture").cloned()),
        modelspec_trigger_phrase: modelspec
            .as_ref()
            .and_then(|m| m.get("trigger_phrase").cloned()),
        modelspec_description: modelspec
            .as_ref()
            .and_then(|m| m.get("description").cloned()),
        modelspec_tags: modelspec.as_ref().and_then(|m| m.get("tags").cloned()),
    };

    // Parse CivitAI response if successful
    match &civitai_resp {
        Ok(resp) if !resp.status().is_success() => {
            log::warn!(
                "CivitAI hash lookup for lora '{}' returned status {}",
                filename,
                resp.status()
            );
        }
        Err(e) => {
            log::warn!("CivitAI hash lookup for lora '{}' failed: {}", filename, e);
        }
        _ => {}
    }
    if let Ok(resp) = civitai_resp {
        if resp.status().is_success() {
            if let Ok(data) = resp.json::<Value>().await {
                // Version-level fields
                info.civitai_version_id = data.get("id").and_then(|v| v.as_u64());
                info.civitai_base_model = data
                    .get("baseModel")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                info.civitai_name = data
                    .get("model")
                    .and_then(|m| m.get("name"))
                    .and_then(|v| v.as_str())
                    .map(String::from);
                info.civitai_model_id = data.get("modelId").and_then(|v| v.as_u64());
                info.civitai_nsfw = Some(civitai_version_is_mature(&data));

                // Trigger words
                if let Some(words) = data.get("trainedWords").and_then(|v| v.as_array()) {
                    info.civitai_trigger_words = words
                        .iter()
                        .filter_map(|w| w.as_str().map(String::from))
                        .collect();
                }

                // Images
                if let Some(images) = data.get("images").and_then(|v| v.as_array()) {
                    info.civitai_images = images
                        .iter()
                        .filter_map(|img| {
                            img.get("url")
                                .and_then(|u| u.as_str())
                                .map(|url| LoraCivitaiImage {
                                    url: url.to_string(),
                                    width: img
                                        .get("width")
                                        .and_then(|w| w.as_u64())
                                        .map(|w| w as u32),
                                    height: img
                                        .get("height")
                                        .and_then(|h| h.as_u64())
                                        .map(|h| h as u32),
                                    nsfw: img.get("nsfwLevel").and_then(|n| n.as_u64()).map(|n| {
                                        if n <= 1 {
                                            "None".to_string()
                                        } else {
                                            format!("Level{}", n)
                                        }
                                    }),
                                })
                        })
                        .collect();

                    if info.thumbnail_url.is_none() {
                        info.thumbnail_url = info.civitai_images.first().map(|i| i.url.clone());
                    }
                }

                // Stats from parent model
                if let Some(stats) = data.get("stats") {
                    info.civitai_download_count =
                        stats.get("downloadCount").and_then(|v| v.as_u64());
                    info.civitai_thumbs_up_count =
                        stats.get("thumbsUpCount").and_then(|v| v.as_u64());
                }

                // Creator
                if let Some(model) = data.get("model") {
                    if let Some(desc) = model.get("description").and_then(|v| v.as_str()) {
                        // CivitAI returns HTML descriptions; store raw for now
                        info.civitai_description = Some(desc.to_string());
                    }
                }
            }
        }
    }

    Ok(info)
}

/// Fetch combined checkpoint info: ModelSpec metadata + local sidecar thumbnail + CivitAI hash lookup.
/// Always hashes the file and queries CivitAI so name, base architecture, stats, and sample images
/// are populated even when a local sidecar preview exists.
/// Sidecar search order: `{stem}.png`, `{stem}.jpg`, `{stem}.jpeg`,
/// `{stem}.preview.png`, `{stem}.preview.jpg` (same directory as the model file).
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_checkpoint_civitai_info(
    state: State<'_, Arc<AppState>>,
    filename: String,
) -> Result<CheckpointCivitaiInfo, AppError> {
    let (comfyui_path, extra_model_paths, civitai_api_key) = {
        let config = state.config.read().await;
        if config.comfyui_path.is_empty() {
            return Err(AppError::Other("ComfyUI path not configured".into()));
        }
        (
            config.comfyui_path.clone(),
            config.extra_model_paths.clone(),
            config.civitai_key(),
        )
    };

    let path = resolve_model_path(
        &comfyui_path,
        extra_model_paths.as_deref(),
        "checkpoints",
        &filename,
    )
    .ok_or_else(|| AppError::Other(format!("Checkpoint file not found: {}", filename)))?;

    // Read all modelspec fields (safetensors only, fast)
    let modelspec = if filename.ends_with(".safetensors") {
        read_safetensors_modelspec(&path).ok().flatten()
    } else {
        None
    };

    let sidecar_thumbnail = read_model_sidecar_thumbnail(&path);
    let resolved_modelspec =
        read_modelspec_internal(state.inner(), "checkpoints", &filename).await?;

    let mut info = CheckpointCivitaiInfo {
        filename: filename.clone(),
        hash: None,
        display_name: modelspec.as_ref().and_then(|m| m.get("title").cloned()),
        base_model: resolved_modelspec
            .as_ref()
            .and_then(|m| m.get("base_model").cloned())
            .or_else(|| {
                modelspec
                    .as_ref()
                    .and_then(|m| m.get("architecture").cloned())
            }),
        family: resolved_modelspec
            .as_ref()
            .and_then(|m| m.get("family").cloned()),
        thumbnail_url: sidecar_thumbnail,
        civitai_model_id: None,
        civitai_nsfw: None,
        civitai_version_id: None,
        civitai_description: None,
        civitai_images: Vec::new(),
        civitai_download_count: None,
        civitai_thumbs_up_count: None,
        civitai_creator: None,
        modelspec_title: modelspec.as_ref().and_then(|m| m.get("title").cloned()),
        modelspec_author: modelspec.as_ref().and_then(|m| m.get("author").cloned()),
        modelspec_architecture: modelspec
            .as_ref()
            .and_then(|m| m.get("architecture").cloned()),
        modelspec_description: modelspec
            .as_ref()
            .and_then(|m| m.get("description").cloned()),
        modelspec_tags: modelspec.as_ref().and_then(|m| m.get("tags").cloned()),
    };

    // Hash via spawn_blocking — checkpoints can be 5–20 GB so this runs on a thread pool.
    let path_clone = path.clone();
    let sha256_result = tokio::task::spawn_blocking(move || full_sha256(&path_clone))
        .await
        .map_err(|e| AppError::Other(e.to_string()))?;

    let sha256 = match sha256_result {
        Ok(h) => h,
        Err(e) => {
            log::warn!("Failed to hash checkpoint {}: {}", filename, e);
            return Ok(info); // return partial info (modelspec + sidecar if any)
        }
    };
    let autov2 = autov2_hash(&sha256);
    info.hash = Some(autov2.clone());

    // CivitAI lookup by AutoV2 hash
    let civitai_url = format!(
        "https://civitai.com/api/v1/model-versions/by-hash/{}",
        autov2
    );
    let client = state.civitai_http_client().await?;
    let mut civitai_req = client
        .get(&civitai_url)
        .header("User-Agent", "MooshieUI/0.3.9");
    if let Some(key) = civitai_api_key.filter(|v| !v.trim().is_empty()) {
        civitai_req = civitai_req.bearer_auth(key);
    }
    let civitai_resp = civitai_req
        .send()
        .await
        .map_err(reqwest::Error::without_url);

    match &civitai_resp {
        Ok(resp) if !resp.status().is_success() => {
            log::warn!(
                "CivitAI hash lookup for checkpoint '{}' returned status {}",
                filename,
                resp.status()
            );
        }
        Err(e) => {
            log::warn!(
                "CivitAI hash lookup for checkpoint '{}' failed: {}",
                filename,
                e
            );
        }
        _ => {}
    }
    if let Ok(resp) = civitai_resp {
        if resp.status().is_success() {
            if let Ok(data) = resp.json::<Value>().await {
                info.civitai_version_id = data.get("id").and_then(|v| v.as_u64());
                info.civitai_model_id = data.get("modelId").and_then(|v| v.as_u64());
                info.civitai_nsfw = Some(civitai_version_is_mature(&data));

                // Prefer CivitAI base model over modelspec architecture
                if let Some(bm) = data.get("baseModel").and_then(|v| v.as_str()) {
                    info.base_model = Some(bm.to_string());
                }

                if info.display_name.is_none() {
                    info.display_name = data
                        .get("model")
                        .and_then(|m| m.get("name"))
                        .and_then(|v| v.as_str())
                        .map(String::from);
                }

                // Description + creator from parent model object
                if let Some(model) = data.get("model") {
                    info.civitai_description = model
                        .get("description")
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    info.civitai_creator = model
                        .get("creator")
                        .and_then(|c| c.get("username"))
                        .or_else(|| model.get("user").and_then(|u| u.get("username")))
                        .and_then(|v| v.as_str())
                        .map(String::from);
                }

                // Stats
                if let Some(stats) = data.get("stats") {
                    info.civitai_download_count =
                        stats.get("downloadCount").and_then(|v| v.as_u64());
                    info.civitai_thumbs_up_count =
                        stats.get("thumbsUpCount").and_then(|v| v.as_u64());
                }

                // All sample images
                if let Some(images) = data.get("images").and_then(|v| v.as_array()) {
                    info.civitai_images = images
                        .iter()
                        .filter_map(|img| {
                            img.get("url")
                                .and_then(|u| u.as_str())
                                .map(|url| LoraCivitaiImage {
                                    url: url.to_string(),
                                    width: img
                                        .get("width")
                                        .and_then(|w| w.as_u64())
                                        .map(|w| w as u32),
                                    height: img
                                        .get("height")
                                        .and_then(|h| h.as_u64())
                                        .map(|h| h as u32),
                                    nsfw: img.get("nsfwLevel").and_then(|n| n.as_u64()).map(|n| {
                                        if n <= 1 {
                                            "None".to_string()
                                        } else {
                                            format!("Level{}", n)
                                        }
                                    }),
                                })
                        })
                        .collect();

                    // Use first CivitAI image as thumbnail only if no local sidecar
                    if info.thumbnail_url.is_none() {
                        info.thumbnail_url = info.civitai_images.first().map(|i| i.url.clone());
                    }
                }
            }
        }
    }

    Ok(info)
}

#[derive(Serialize)]
pub struct ReleaseNote {
    pub version: String,
    pub body: String,
    pub published_at: String,
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn fetch_release_notes(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<ReleaseNote>, AppError> {
    let resp = state
        .http_client
        .get("https://api.github.com/repos/Mooshieblob1/MooshieUI/releases")
        .query(&[("per_page", "20")])
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "MooshieUI")
        .send()
        .await?;

    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "GitHub API returned {}",
            resp.status()
        )));
    }

    let releases: Vec<Value> = resp.json().await?;
    let notes: Vec<ReleaseNote> = releases
        .into_iter()
        .filter_map(|r| {
            let tag = r.get("tag_name")?.as_str()?.to_string();
            let body = r
                .get("body")
                .and_then(|b| b.as_str())
                .unwrap_or("")
                .to_string();
            let published = r
                .get("published_at")
                .and_then(|p| p.as_str())
                .unwrap_or("")
                .to_string();
            Some(ReleaseNote {
                version: tag,
                body,
                published_at: published,
            })
        })
        .collect();

    Ok(notes)
}

#[derive(Debug, Serialize)]
pub struct ImportResult {
    pub imported: u32,
    pub skipped: u32,
    pub failed: u32,
}

/// Import images from an external directory into the gallery.
/// Copies each image file (PNG/JPG/WebP) into the gallery directory,
/// preserving file modification time in the gallery filename for sorting.
/// Skips files that already exist in the gallery (by original filename).
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn import_image_directory(
    directory: String,
    app: AppHandle,
) -> Result<ImportResult, AppError> {
    let src_dir = std::path::Path::new(&directory);
    if !src_dir.is_dir() {
        return Err(AppError::Other(format!("Not a directory: {}", directory)));
    }

    let gallery_dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    std::fs::create_dir_all(&gallery_dir)?;

    // Collect existing gallery filenames to avoid duplicates
    let existing: std::collections::HashSet<String> = if gallery_dir.exists() {
        std::fs::read_dir(&gallery_dir)?
            .filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()))
            .collect()
    } else {
        std::collections::HashSet::new()
    };

    let mut imported = 0u32;
    let mut skipped = 0u32;
    let mut failed = 0u32;

    // Walk the directory recursively
    let entries = collect_image_files(src_dir)?;

    let total = entries.len() as u32;
    for (i, path) in entries.iter().enumerate() {
        let original_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => {
                failed += 1;
                continue;
            }
        };

        // Gallery filename: imported__{original_name}
        let gallery_name = format!("imported__imported__{}", original_name);

        if existing.contains(&gallery_name) {
            skipped += 1;
            continue;
        }

        // Check if there's already a file with the same original name (any prefix)
        let already_imported = existing
            .iter()
            .any(|e| e.ends_with(&format!("__{}", original_name)));
        if already_imported {
            skipped += 1;
            continue;
        }

        match std::fs::copy(path, gallery_dir.join(&gallery_name)) {
            Ok(_) => imported += 1,
            Err(e) => {
                log::warn!("Failed to import {}: {}", path.display(), e);
                failed += 1;
            }
        }

        // Emit progress every 50 files or on last file
        if imported.is_multiple_of(50) || i as u32 + 1 == total {
            let _ = app.emit(
                "import_progress",
                serde_json::json!({
                    "current": i + 1,
                    "total": total,
                    "imported": imported,
                }),
            );
        }
    }

    Ok(ImportResult {
        imported,
        skipped,
        failed,
    })
}

/// Recursively collect all image files (PNG, JPG, WebP) from a directory.
#[cfg(feature = "desktop")]
fn collect_image_files(dir: &std::path::Path) -> Result<Vec<std::path::PathBuf>, AppError> {
    let mut files = Vec::new();
    collect_image_files_recursive(dir, &mut files)?;
    // Sort by modification time (newest first) for consistent import order
    files.sort_by(|a, b| {
        let ma = a.metadata().and_then(|m| m.modified()).ok();
        let mb = b.metadata().and_then(|m| m.modified()).ok();
        mb.cmp(&ma)
    });
    Ok(files)
}

/// How many directory levels below the chosen folder an import descends.
/// Real photo libraries nest a handful of levels; this only has to stop a
/// pathological tree.
#[cfg(any(feature = "desktop", test))]
const IMPORT_MAX_DEPTH: usize = 32;

#[cfg(any(feature = "desktop", test))]
fn collect_image_files_recursive(
    dir: &std::path::Path,
    files: &mut Vec<std::path::PathBuf>,
) -> Result<(), AppError> {
    collect_image_files_at_depth(dir, files, 0)
}

/// Directory symlinks are never followed: `entry.file_type()` reports the link
/// itself, so a loop (Wine's `dosdevices/z: -> /`, say) can neither recurse
/// forever nor pull the whole filesystem into the gallery. A symlink to a
/// single image file is still imported.
#[cfg(any(feature = "desktop", test))]
fn collect_image_files_at_depth(
    dir: &std::path::Path,
    files: &mut Vec<std::path::PathBuf>,
    depth: usize,
) -> Result<(), AppError> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            if depth < IMPORT_MAX_DEPTH {
                collect_image_files_at_depth(&path, files, depth + 1)?;
            } else {
                log::warn!(
                    "Import: not descending past {} levels into {}",
                    IMPORT_MAX_DEPTH,
                    path.display()
                );
            }
            continue;
        }
        let is_file = file_type.is_file() || (file_type.is_symlink() && path.is_file());
        if !is_file {
            continue;
        }
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            match ext.to_ascii_lowercase().as_str() {
                "png" | "jpg" | "jpeg" | "webp" => files.push(path),
                _ => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod import_walk_tests {
    use super::{collect_image_files_recursive, IMPORT_MAX_DEPTH};
    use std::path::PathBuf;

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mooshie-import-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(files: &[PathBuf]) -> Vec<String> {
        let mut names: Vec<String> = files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn collects_nested_images_only() {
        let root = scratch();
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("top.PNG"), b"x").unwrap();
        std::fs::write(root.join("a/mid.jpg"), b"x").unwrap();
        std::fs::write(root.join("a/b/deep.webp"), b"x").unwrap();
        std::fs::write(root.join("a/notes.txt"), b"x").unwrap();
        // A directory named like an image is still a directory.
        std::fs::create_dir(root.join("a/folder.png")).unwrap();

        let mut files = Vec::new();
        collect_image_files_recursive(&root, &mut files).unwrap();
        assert_eq!(names(&files), ["deep.webp", "mid.jpg", "top.PNG"]);
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn directory_symlinks_are_not_followed() {
        let root = scratch();
        let outside = scratch();
        std::fs::write(outside.join("elsewhere.png"), b"x").unwrap();
        std::fs::write(root.join("here.png"), b"x").unwrap();
        // A loop back to the root (Wine's `dosdevices/z: -> /` shape) and a
        // link out to another tree: neither is walked.
        std::os::unix::fs::symlink(&root, root.join("loop")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("out")).unwrap();
        // A link to a single image file is still an image.
        std::os::unix::fs::symlink(outside.join("elsewhere.png"), root.join("linked.png")).unwrap();
        // A dangling link is skipped rather than failing the import.
        std::os::unix::fs::symlink(root.join("missing.png"), root.join("dangling.png")).unwrap();

        let mut files = Vec::new();
        collect_image_files_recursive(&root, &mut files).unwrap();
        assert_eq!(names(&files), ["here.png", "linked.png"]);
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&outside).ok();
    }

    #[test]
    fn descent_stops_at_the_depth_cap() {
        let root = scratch();
        let mut dir = root.clone();
        for level in 0..=IMPORT_MAX_DEPTH + 1 {
            dir = dir.join(format!("d{level}"));
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join(format!("img{level}.png")), b"x").unwrap();
        }
        let mut files = Vec::new();
        collect_image_files_recursive(&root, &mut files).unwrap();
        // d0 sits at depth 1; the deepest walked directory is at the cap.
        assert_eq!(files.len(), IMPORT_MAX_DEPTH);
        std::fs::remove_dir_all(&root).ok();
    }
}

/// Export application logs and system information for troubleshooting. Collects:
/// - ComfyUI subprocess stderr log
/// - App config (sanitized)
/// - Basic system/platform info
/// - Rust-side log path references
///
/// With `destination`, writes the report to that path and returns an empty
/// object. Without it, returns `{ content }` so callers that only want the text
/// (diagnostics copy, error reports) get the Rust-side logs too. The browser
/// branch in `webserver.rs` has the same contract.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn export_logs(
    state: State<'_, Arc<AppState>>,
    destination: Option<String>,
    frontend_logs: Option<Vec<String>>,
) -> Result<Value, AppError> {
    let output = build_diagnostic_log(&state, frontend_logs).await;
    match destination {
        Some(path) => {
            std::fs::write(&path, &output)?;
            Ok(json!({}))
        }
        None => Ok(json!({ "content": output })),
    }
}

/// Shallow-recursive walk collecting managed model files (`.safetensors`,
/// `.gguf`, ...) under `base`, recording each file's path relative to `base` and
/// its size in bytes. Deduped by absolute path so a file surfaced through more
/// than one category subdir is counted once. Depth-capped to avoid pathological
/// trees or symlink loops (Docker symlinks `models` to `/data/models`).
#[cfg(any(feature = "desktop", feature = "server"))]
fn collect_managed_models(
    base: &std::path::Path,
    dir: &std::path::Path,
    depth: usize,
    out: &mut Vec<(String, u64)>,
    seen: &mut BTreeSet<String>,
) {
    if depth > 6 {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_managed_models(base, &path, depth + 1, out, seen);
        } else if is_managed_model_file(&path) {
            let key = path.to_string_lossy().to_lowercase();
            if !seen.insert(key) {
                continue;
            }
            let rel = path.strip_prefix(base).unwrap_or(&path);
            let name = rel.to_string_lossy().replace('\\', "/");
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push((name, size));
        }
    }
}

/// Append an inventory of installed models per category to the diagnostic log,
/// so a bug report shows which checkpoints/LoRAs/etc. the user was running.
/// Records file names and sizes only (never contents) and caps the list per
/// category to keep the log bounded for large libraries.
#[cfg(any(feature = "desktop", feature = "server"))]
fn append_models_section(output: &mut String, comfyui_path: &str, extra_model_paths: Option<&str>) {
    use std::fmt::Write;

    const CATEGORIES: &[&str] = &[
        "checkpoints",
        "loras",
        "vae",
        "upscale_models",
        "latent_upscale_models",
        "audio_encoders",
        "embeddings",
        "controlnet",
        "clip",
        "unet",
        "diffusion_models",
        "text_encoders",
        "ultralytics",
        "model_patches",
        "optical_flow",
        "audio_encoders",
    ];
    const MAX_FILES_PER_CATEGORY: usize = 200;

    let _ = writeln!(output, "=== Installed Models ===");
    let mut any = false;

    for category in CATEGORIES {
        let dirs = match model_install_dirs_for_config(comfyui_path, extra_model_paths, category) {
            Ok(d) => d,
            Err(_) => continue,
        };

        let mut files: Vec<(String, u64)> = Vec::new();
        let mut seen = BTreeSet::new();
        for dir in &dirs {
            let base = std::path::Path::new(&dir.path);
            collect_managed_models(base, base, 0, &mut files, &mut seen);
        }

        if files.is_empty() {
            continue;
        }
        any = true;

        files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        let total = files.len();
        let total_mb: u64 = files.iter().map(|(_, s)| *s).sum::<u64>() / 1024 / 1024;
        let _ = writeln!(
            output,
            "{} ({} file{}, {} MB):",
            category,
            total,
            if total == 1 { "" } else { "s" },
            total_mb
        );
        for (name, size) in files.iter().take(MAX_FILES_PER_CATEGORY) {
            let _ = writeln!(output, "  {} ({} MB)", name, size / 1024 / 1024);
        }
        if total > MAX_FILES_PER_CATEGORY {
            let _ = writeln!(output, "  ... and {} more", total - MAX_FILES_PER_CATEGORY);
        }
    }

    if !any {
        let _ = writeln!(output, "(no models found)");
    }
    let _ = writeln!(output);
}

/// Append mounted-disk capacity (total/available) to the diagnostic log so a
/// "failed to save / out of space" report shows the actual free space on the
/// volumes holding ComfyUI, models, and the gallery. Non-invasive: mount points
/// and free space only, no file listings.
#[cfg(any(feature = "desktop", feature = "server"))]
fn append_disks_section(output: &mut String) {
    use std::fmt::Write;
    use sysinfo::Disks;

    let _ = writeln!(output, "=== Disks ===");
    match Disks::new_with_refreshed_list() {
        Ok(disks) if disks.is_empty() => {
            let _ = writeln!(output, "(no disks reported)");
        }
        Ok(disks) => {
            let gb = |bytes: u64| bytes as f64 / 1024.0 / 1024.0 / 1024.0;
            for disk in &disks {
                let _ = writeln!(
                    output,
                    "{} [{}]: {:.1} GB free of {:.1} GB",
                    disk.mount_point().display(),
                    disk.file_system().to_string_lossy(),
                    gb(disk.available_space()),
                    gb(disk.total_space()),
                );
            }
        }
        Err(e) => {
            let _ = writeln!(output, "(could not list disks: {})", e);
        }
    }
    let _ = writeln!(output);
}

/// Resolve a git checkout's short commit hash by reading `.git` directly (no
/// subprocess), so custom-node versions can be reported without spawning one
/// `git` per node. Returns `None` for non-git folders or unreadable refs.
#[cfg(any(feature = "desktop", feature = "server"))]
fn read_git_short_rev(repo: &std::path::Path) -> Option<String> {
    let git_dir = repo.join(".git");
    if !git_dir.is_dir() {
        return None;
    }
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    let short = |sha: &str| sha.trim().chars().take(9).collect::<String>();
    match head.strip_prefix("ref: ") {
        Some(ref_path) => {
            if let Ok(sha) = std::fs::read_to_string(git_dir.join(ref_path)) {
                return Some(short(&sha));
            }
            // Packed-refs fallback for repos that have gc'd loose refs.
            let packed = std::fs::read_to_string(git_dir.join("packed-refs")).ok()?;
            packed.lines().find_map(|line| {
                line.split_once(' ')
                    .filter(|(_, name)| name.trim() == ref_path)
                    .map(|(sha, _)| short(sha))
            })
        }
        // Detached HEAD stores the sha directly.
        None => Some(short(head)),
    }
}

/// Append the installed ComfyUI custom nodes (the single biggest source of
/// ComfyUI breakage) — folder name, git short-rev when available, and disabled
/// state. Names only, no contents; capped for large installs.
#[cfg(any(feature = "desktop", feature = "server"))]
fn append_custom_nodes_section(output: &mut String, comfyui_path: &str) {
    use std::fmt::Write;

    let _ = writeln!(output, "=== Custom Nodes ===");
    if comfyui_path.is_empty() {
        let _ = writeln!(output, "(ComfyUI path not configured)");
        let _ = writeln!(output);
        return;
    }

    let dir = std::path::Path::new(comfyui_path).join("custom_nodes");
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) => {
            let _ = writeln!(output, "(could not read {}: {})", dir.display(), e);
            let _ = writeln!(output);
            return;
        }
    };

    let mut nodes: Vec<(String, Option<String>)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => continue,
        };
        // Skip Python bytecode cache; keep .disabled so we can flag it.
        if name == "__pycache__" {
            continue;
        }
        nodes.push((name, read_git_short_rev(&path)));
    }

    if nodes.is_empty() {
        let _ = writeln!(output, "(none installed)");
    } else {
        nodes.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        let total = nodes.len();
        let _ = writeln!(output, "{} installed:", total);
        const MAX_NODES: usize = 300;
        for (name, rev) in nodes.iter().take(MAX_NODES) {
            let disabled = name.ends_with(".disabled");
            let _ = writeln!(
                output,
                "  {}{}{}",
                name,
                rev.as_deref()
                    .map(|r| format!(" @ {}", r))
                    .unwrap_or_default(),
                if disabled { " (disabled)" } else { "" }
            );
        }
        if total > MAX_NODES {
            let _ = writeln!(output, "  ... and {} more", total - MAX_NODES);
        }
    }
    let _ = writeln!(output);
}

/// Append an allowlisted set of GPU/ML-relevant environment variables. Only
/// variables known to affect ComfyUI/PyTorch behaviour are read, so no secrets
/// or unrelated environment leak into the log.
#[cfg(any(feature = "desktop", feature = "server"))]
fn append_env_section(output: &mut String) {
    use std::fmt::Write;

    // Allowlist: device selection, allocator tuning, ROCm overrides, HF cache,
    // proxies (host only), and ComfyUI arg passthrough. No API keys or tokens.
    const VARS: &[&str] = &[
        "CUDA_VISIBLE_DEVICES",
        "HIP_VISIBLE_DEVICES",
        "ROCR_VISIBLE_DEVICES",
        "HSA_OVERRIDE_GFX_VERSION",
        "PYTORCH_CUDA_ALLOC_CONF",
        "PYTORCH_HIP_ALLOC_CONF",
        "PYTORCH_ENABLE_MPS_FALLBACK",
        "HF_HOME",
        "HF_HUB_OFFLINE",
        "HF_HUB_ENABLE_HF_TRANSFER",
        "COMMANDLINE_ARGS",
        "MOOSHIEUI_LLAMA_BIN_DIR",
        "HTTP_PROXY",
        "HTTPS_PROXY",
    ];

    let mut found = false;
    let mut section = String::new();
    for var in VARS {
        if let Ok(val) = std::env::var(var) {
            if val.is_empty() {
                continue;
            }
            found = true;
            // Proxy vars can embed credentials (user:pass@host); redact them.
            let shown = if var.ends_with("PROXY") {
                redact_url_secrets(&val)
            } else {
                val
            };
            let _ = writeln!(section, "{}={}", var, shown);
        }
    }

    let _ = writeln!(output, "=== Environment (relevant) ===");
    if found {
        let _ = write!(output, "{}", section);
    } else {
        let _ = writeln!(output, "(none of the tracked variables are set)");
    }
    let _ = writeln!(output);
}

/// Strip secret-shaped parts of a URL before it goes into the diagnostic log
/// (which in-app error reports post publicly): `user:pass@` credentials and
/// the query string, where API keys often ride. The host stays visible.
/// Works without a scheme (`user:pass@proxy:3128`), and everything up to the
/// last `@` counts as credentials, so a password containing `@` or `/` is
/// never partly shown.
pub(crate) fn redact_url_secrets(url: &str) -> String {
    let (scheme, rest) = match url.find("://") {
        Some(i) => url.split_at(i + 3),
        None => ("", url),
    };
    let query_start = rest.find(['?', '#']).unwrap_or(rest.len());
    let (before_query, query) = rest.split_at(query_start);
    let before_query = match before_query.rfind('@') {
        Some(at) => format!("***@{}", &before_query[at + 1..]),
        None => before_query.to_string(),
    };
    let query = if query.is_empty() { "" } else { "?***" };
    format!("{scheme}{before_query}{query}")
}

#[cfg(test)]
mod redact_url_secrets_tests {
    use super::redact_url_secrets;

    #[test]
    fn credentials_and_queries_never_reach_the_log() {
        let cases = [
            ("http://127.0.0.1:8188", "http://127.0.0.1:8188"),
            ("http://user:secret@proxy:3128", "http://***@proxy:3128"),
            ("user:secret@proxy:3128", "***@proxy:3128"),
            ("http://u:p@ss@host/v1", "http://***@host/v1"),
            ("http://u:pa/ss@host/v1", "http://***@host/v1"),
            (
                "https://api.example.com/v1?key=sk-123",
                "https://api.example.com/v1?***",
            ),
            ("https://host/v1#token=abc", "https://host/v1?***"),
        ];
        for (input, expected) in cases {
            assert_eq!(redact_url_secrets(input), expected, "{input}");
        }
    }
}

#[cfg(any(feature = "desktop", feature = "server"))]
fn append_log_file_section(output: &mut String, heading: &str, log_path: &std::path::Path) {
    use std::fmt::Write;
    let _ = writeln!(output, "{}", heading);
    let _ = writeln!(output, "(Source: {})", log_path.display());
    // This file is truncated only when MooshieUI spawns ComfyUI itself. When it
    // attached to an already-running server instead, the contents can be from a
    // much earlier launch with a different ComfyUI/PyTorch version, so stamp the
    // age rather than let a stale log be read as the current session's.
    if let Ok(age) = std::fs::metadata(log_path)
        .and_then(|m| m.modified())
        .and_then(|t| {
            std::time::SystemTime::now()
                .duration_since(t)
                .map_err(|e| std::io::Error::other(e.to_string()))
        })
    {
        let secs = age.as_secs();
        let _ = writeln!(
            output,
            "(Last written {}h {}m ago)",
            secs / 3600,
            (secs % 3600) / 60
        );
    }
    match std::fs::read_to_string(log_path) {
        Ok(content) => {
            if content.is_empty() {
                let _ = writeln!(output, "(log file is empty)");
            } else {
                let _ = write!(output, "{}", content);
                if !content.ends_with('\n') {
                    let _ = writeln!(output);
                }
            }
        }
        Err(e) => {
            let _ = writeln!(output, "(Could not read log: {})", e);
        }
    }
}

/// Build the full diagnostic log text (versions, system, disks, config, models,
/// GPU, custom nodes, Python/ComfyUI, prompt-assistant, runtime, and the
/// ComfyUI/llama-server/Rust/frontend logs). Shared by the desktop `export_logs`
/// command (which writes it to a file) and the browser/server-mode handler
/// (which returns it for a client-side download).
#[cfg(any(feature = "desktop", feature = "server"))]
pub async fn build_diagnostic_log(state: &AppState, frontend_logs: Option<Vec<String>>) -> String {
    use std::fmt::Write;

    // Fold any newly-submitted frontend logs into the ring buffer so repeat
    // exports include previous captures too.
    if let Some(lines) = frontend_logs {
        crate::log_buffer::push_frontend_lines(lines);
    }

    let mut output = String::with_capacity(16 * 1024);

    // Header
    let _ = writeln!(output, "=== MooshieUI Diagnostic Log ===");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let _ = writeln!(output, "Exported: {} (unix timestamp)", now);
    let _ = writeln!(output, "MooshieUI: {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(
        output,
        "Build: {} / {}",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        if cfg!(feature = "server") {
            "server"
        } else {
            "desktop"
        }
    );
    let _ = writeln!(output);

    // System specs (OS, CPU, memory) — collected via `sysinfo` so bug reports
    // carry the hardware/OS context needed to reproduce driver- or VRAM-related
    // issues without a back-and-forth.
    {
        use sysinfo::System;

        let _ = writeln!(output, "=== System ===");
        let _ = writeln!(
            output,
            "OS: {} {} (kernel {})",
            System::name().unwrap_or_else(|_| std::env::consts::OS.to_string()),
            System::os_version().unwrap_or_else(|_| "unknown".into()),
            System::kernel_version().unwrap_or_else(|_| "unknown".into()),
        );
        if let Ok(long) = System::long_os_version() {
            let _ = writeln!(output, "OS (full): {}", long);
        }
        let _ = writeln!(output, "Arch: {}", std::env::consts::ARCH);
        if let Ok(host) = System::host_name() {
            let _ = writeln!(output, "Host: {}", host);
        }

        match System::new() {
            Ok(mut sys) => {
                sys.refresh_cpu_all();
                sys.refresh_memory();

                if let Some(cpu) = sys.cpus().first() {
                    let brand = cpu.brand().trim();
                    let _ = writeln!(
                        output,
                        "CPU: {} ({} logical cores{})",
                        if brand.is_empty() { "unknown" } else { brand },
                        sys.cpus().len(),
                        match System::physical_core_count() {
                            Ok(n) => format!(", {} physical", n),
                            Err(_) => String::new(),
                        }
                    );
                }

                let mb = |bytes: u64| bytes / 1024 / 1024;
                let _ = writeln!(
                    output,
                    "Memory: {} MB total, {} MB available",
                    mb(sys.total_memory()),
                    mb(sys.available_memory())
                );
                if sys.total_swap() > 0 {
                    let _ = writeln!(output, "Swap: {} MB total", mb(sys.total_swap()));
                }
            }
            Err(e) => {
                let _ = writeln!(output, "(system info unavailable: {})", e);
            }
        }
        let _ = writeln!(output);
    }

    // Disk capacity (out-of-space is a common save/generation failure)
    append_disks_section(&mut output);

    // Presence flag for secret-bearing fields — never log the value itself.
    let cfgd = |s: &str| if s.is_empty() { "no" } else { "yes" };

    // One snapshot of the config for the whole report: the read lock is not
    // held across the model-folder walk or the Python subprocesses below.
    let config = state.config.read().await.clone();

    // App config (sanitized — no secrets, just relevant settings)
    {
        let _ = writeln!(output, "=== App Configuration ===");
        let _ = writeln!(
            output,
            "UI mode: {}",
            if config.browser_mode {
                "Browser"
            } else {
                "App"
            }
        );
        let _ = writeln!(output, "Server mode: {:?}", config.server_mode);
        let _ = writeln!(
            output,
            "Server URL: {}",
            redact_url_secrets(&config.server_url)
        );
        let _ = writeln!(output, "Server port: {}", config.server_port);
        let _ = writeln!(output, "VRAM mode: {}", config.vram_mode);
        let _ = writeln!(output, "Attention backend: {}", config.attention_backend);
        let _ = writeln!(
            output,
            "Comfy Kitchen Triton backend: {}",
            config.comfy_kitchen_triton
        );
        let _ = writeln!(output, "Keep alive: {}", config.keep_alive);
        let _ = writeln!(output, "Auto start: {}", config.auto_start);
        let _ = writeln!(output, "Extra args: {:?}", config.extra_args);
        let _ = writeln!(output, "ComfyUI path: {}", config.comfyui_path);
        let cv = crate::comfyui_version::comfyui_version_info(std::path::Path::new(
            &config.comfyui_path,
        ));
        let _ = writeln!(
            output,
            "ComfyUI version: {} (target {}{})",
            cv.installed.as_deref().unwrap_or("unknown"),
            cv.target,
            if cv.update_available {
                ", update available"
            } else {
                ""
            }
        );
        let _ = writeln!(output, "Venv path: {}", config.venv_path);
        let _ = writeln!(
            output,
            "Extra model paths: {}",
            config.extra_model_paths.as_deref().unwrap_or("(none)")
        );
        let _ = writeln!(
            output,
            "Gallery path: {}",
            config.gallery_path.as_deref().unwrap_or("(default)")
        );
        let _ = writeln!(
            output,
            "App data dir: {}",
            crate::config::app_data_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(unknown)".into())
        );

        // Multi-GPU workers
        if config.gpu_workers.is_empty() {
            let _ = writeln!(output, "GPU workers: single-worker (default)");
        } else {
            let _ = writeln!(output, "GPU workers: {}", config.gpu_workers.len());
            for w in &config.gpu_workers {
                if let Some(ref url) = w.remote_url {
                    let redacted = reqwest::Url::parse(url)
                        .ok()
                        .map(|u| match u.port() {
                            Some(port) => {
                                format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or("?"), port)
                            }
                            None => format!("{}://{}", u.scheme(), u.host_str().unwrap_or("?")),
                        })
                        .unwrap_or_else(|| "(invalid url)".to_string());
                    let _ = writeln!(
                        output,
                        "  Remote '{}' -> {} (on_demand={}, enabled={})",
                        w.label.as_deref().unwrap_or("Remote"),
                        redacted,
                        w.on_demand,
                        w.enabled,
                    );
                } else {
                    let _ = writeln!(
                        output,
                        "  GPU {} -> port {} (vram {}, enabled={})",
                        w.gpu_index,
                        w.port
                            .map(|p| p.to_string())
                            .unwrap_or_else(|| "auto".into()),
                        w.vram_mode.as_deref().unwrap_or("default"),
                        w.enabled,
                    );
                }
            }
        }

        // Default generation parameters
        let _ = writeln!(
            output,
            "Defaults: checkpoint={}, sampler={}, scheduler={}, steps={}, cfg={}, {}x{}",
            config.default_checkpoint.as_deref().unwrap_or("(none)"),
            config.default_sampler,
            config.default_scheduler,
            config.default_steps,
            config.default_cfg,
            config.default_width,
            config.default_height,
        );
        let _ = writeln!(
            output,
            "Interrogator thresholds: general={}, character={}",
            config.interrogator_general_threshold, config.interrogator_character_threshold
        );

        // UI
        let _ = writeln!(
            output,
            "UI: theme={}, palette={}, font_scale={}, custom_profile={}",
            config.theme,
            config.theme_palette,
            config.font_scale,
            config.theme_profile_id.as_deref().unwrap_or("(none)")
        );

        // Networking / browser mode
        let _ = writeln!(
            output,
            "Browser mode: enabled={}, ui_port={}, lan={}, tls_cert={}, tls_key={}",
            config.browser_mode,
            config.ui_server_port,
            config.lan_enabled,
            cfgd(config.tls_cert_path.as_deref().unwrap_or("")),
            cfgd(config.tls_key_path.as_deref().unwrap_or("")),
        );
        let _ = writeln!(
            output,
            "Network proxy: {}, pip index: {}",
            cfgd(config.network_proxy.as_deref().unwrap_or("")),
            cfgd(config.pip_index_url.as_deref().unwrap_or("")),
        );

        // Integrations (presence only for anything secret-bearing)
        let _ = writeln!(
            output,
            "CivitAI API key: {}",
            cfgd(config.civitai_api_key.as_deref().unwrap_or(""))
        );
        let _ = writeln!(
            output,
            "Webhook: url={}, events={:?}, include_sensitive={}, allow_private={}",
            cfgd(config.webhook_url.as_deref().unwrap_or("")),
            config.webhook_events,
            config.webhook_include_sensitive,
            config.webhook_allow_private_targets,
        );
        let _ = writeln!(
            output,
            "Output filename template: {}",
            config
                .output_filename_template
                .as_deref()
                .unwrap_or("(default)")
        );

        let _ = writeln!(output, "Setup complete: {}", config.setup_complete);

        // Prompt assistant (LLM) — local llama-server vs external endpoint.
        if config.llm_external_enabled {
            let _ = writeln!(
                output,
                "Prompt assistant: external endpoint, base_url={}, model={}, api_key={}",
                if config.llm_external_base_url.is_empty() {
                    "(unset)".to_string()
                } else {
                    redact_url_secrets(&config.llm_external_base_url)
                },
                if config.llm_external_model.is_empty() {
                    "(unset)"
                } else {
                    &config.llm_external_model
                },
                cfgd(&config.llm_external_api_key),
            );
        } else {
            let _ =
                writeln!(
                output,
                "Prompt assistant: local llama-server, model={}, idle_timeout={}s, setup_done={}",
                config.prompt_assistant_model_id.as_deref().unwrap_or("(none)"),
                config.prompt_assistant_idle_timeout_secs,
                config.prompt_assistant_setup_done,
            );
        }
        let _ = writeln!(output);

        // Installed models inventory (names + sizes) from the same snapshot, so
        // it reflects the exact ComfyUI + extra-model paths reported above, and
        // custom nodes (top cause of ComfyUI breakage) — names + git rev. Both
        // walk the disk, so they run on the blocking pool.
        let comfyui_path = config.comfyui_path.clone();
        let extra_model_paths = config.extra_model_paths.clone();
        let walked = tokio::task::spawn_blocking(move || {
            let mut section = String::new();
            append_models_section(&mut section, &comfyui_path, extra_model_paths.as_deref());
            append_custom_nodes_section(&mut section, &comfyui_path);
            section
        })
        .await
        .unwrap_or_else(|e| format!("(model and custom node scan failed: {})\n\n", e));
        output.push_str(&walked);
    }

    // Relevant environment variables (GPU/ML tuning; allowlisted, no secrets)
    append_env_section(&mut output);

    // Runtime status — is the managed ComfyUI child alive, is the web server up,
    // is the prompt-assistant llama-server loaded right now?
    {
        let _ = writeln!(output, "=== Runtime Status ===");
        // `Child::id()` keeps returning the pid of a process that has exited
        // until it is reaped, so ask whether it has actually exited.
        let comfyui_status = {
            let mut guard = state.comfyui_process.lock().await;
            guard
                .as_mut()
                .and_then(|c| c.id().map(|pid| (pid, c.try_wait())))
        };
        match comfyui_status {
            Some((pid, Ok(None))) => {
                let _ = writeln!(output, "Managed ComfyUI process: running (pid {})", pid);
            }
            Some((pid, Ok(Some(status)))) => {
                let _ = writeln!(
                    output,
                    "Managed ComfyUI process: exited (pid {}, {})",
                    pid, status
                );
            }
            Some((pid, Err(e))) => {
                let _ = writeln!(
                    output,
                    "Managed ComfyUI process: unknown (pid {}, {})",
                    pid, e
                );
            }
            None => {
                let _ = writeln!(
                    output,
                    "Managed ComfyUI process: not running (remote or stopped)"
                );
            }
        }
        for w in state.gpu_manager.workers_snapshot() {
            let status = *w.status.read().await;
            if w.is_remote() {
                let _ = writeln!(
                    output,
                    "Worker {} ({}, remote, on_demand={}, status={:?}): url={}",
                    w.id,
                    w.label(),
                    w.is_on_demand(),
                    status,
                    redact_url_secrets(&w.base_url()),
                );
            } else {
                let proc_state = {
                    let mut guard = w.process.lock().await;
                    guard
                        .as_mut()
                        .and_then(|c| c.id().map(|pid| (pid, c.try_wait())))
                };
                let proc_desc = match proc_state {
                    Some((pid, Ok(None))) => format!("running (pid {})", pid),
                    Some((pid, Ok(Some(exit)))) => format!("exited (pid {}, {})", pid, exit),
                    Some((pid, Err(e))) => format!("unknown (pid {}, {})", pid, e),
                    None => "no managed process".to_string(),
                };
                let _ = writeln!(
                    output,
                    "Worker {} ({}, local, status={:?}): {}",
                    w.id,
                    w.label(),
                    status,
                    proc_desc,
                );
            }
        }
        let _ = writeln!(
            output,
            "Web server running: {}",
            state
                .web_server_running
                .load(std::sync::atomic::Ordering::Relaxed)
        );
        let _ = writeln!(
            output,
            "Prompt assistant loaded: {} (active model: {})",
            state.prompt_assistant.server.is_running(),
            state
                .prompt_assistant
                .server
                .active_model()
                .unwrap_or_else(|| "(none)".into())
        );
        let installed_pa = state.prompt_assistant.installed_models();
        let _ = writeln!(
            output,
            "Prompt assistant installed models: {}",
            if installed_pa.is_empty() {
                "(none)".to_string()
            } else {
                installed_pa.join(", ")
            }
        );
        let _ = writeln!(output);
    }

    // GPU info (NVIDIA) — static specs plus current utilization/VRAM/temperature
    // so out-of-memory and thermal-throttle reports carry live state.
    let _ = writeln!(output, "=== GPU Info ===");
    let nvidia_smi_out = {
        let mut cmd = tokio_command_no_window("nvidia-smi");
        cmd.args([
            "--query-gpu=name,driver_version,memory.total,memory.used,memory.free,utilization.gpu,temperature.gpu,compute_cap",
            "--format=csv,noheader",
        ]);
        // Force English / POSIX locale so diagnostics read the same regardless
        // of the user's system language.
        cmd.env("LC_ALL", "C").env("LANG", "C");
        cmd.output().await
    };
    match nvidia_smi_out {
        Ok(o) if o.status.success() => {
            let _ = write!(output, "{}", String::from_utf8_lossy(&o.stdout));
        }
        _ => {
            let _ = writeln!(output, "(nvidia-smi not available or no NVIDIA GPU)");
        }
    }
    let _ = writeln!(output);

    // Python / ComfyUI version info (tokio processes: a cold `import torch`
    // takes seconds)
    {
        if !config.venv_path.is_empty() {
            let _ = writeln!(output, "=== Python Environment ===");
            let python_path = {
                let venv = std::path::Path::new(&config.venv_path);
                if cfg!(target_os = "windows") {
                    venv.join("Scripts").join("python.exe")
                } else {
                    venv.join("bin").join("python")
                }
            };
            if python_path.exists() {
                let mut py_ver_cmd = tokio_command_no_window(&python_path);
                py_ver_cmd.args(["--version"]);
                py_ver_cmd.env("LC_ALL", "C").env("LANG", "C");
                if let Ok(o) = py_ver_cmd.output().await {
                    let _ = write!(output, "Python: {}", String::from_utf8_lossy(&o.stdout));
                    if !o.stderr.is_empty() {
                        let _ = write!(output, "{}", String::from_utf8_lossy(&o.stderr));
                    }
                }
                // Get torch version
                let mut torch_cmd = tokio_command_no_window(&python_path);
                torch_cmd.args(["-c", "import torch; print(f'PyTorch: {torch.__version__}'); print(f'CUDA available: {torch.cuda.is_available()}'); print(f'CUDA version: {torch.version.cuda}') if torch.cuda.is_available() else None"]);
                torch_cmd.env("LC_ALL", "C").env("LANG", "C");
                if let Ok(o) = torch_cmd.output().await {
                    if o.status.success() {
                        let _ = write!(output, "{}", String::from_utf8_lossy(&o.stdout));
                    }
                }
            } else {
                let _ = writeln!(output, "Python not found at: {}", python_path.display());
            }
            let _ = writeln!(output);
        }
    }

    // ComfyUI stderr log (prefer per-worker logs when present; fall back to legacy path)
    let worker_logs: Vec<(u32, String, std::path::PathBuf)> = state
        .gpu_manager
        .workers_snapshot()
        .into_iter()
        .filter(|w| !w.is_remote())
        .filter_map(|w| {
            let path = crate::comfyui::process::comfyui_stderr_log_path(Some(w.id))?;
            if path.is_file() {
                Some((w.id, w.label(), path))
            } else {
                None
            }
        })
        .collect();
    if worker_logs.is_empty() {
        let log_path = crate::comfyui::process::comfyui_stderr_log_path(None).unwrap_or_default();
        append_log_file_section(&mut output, "=== ComfyUI Log ===", &log_path);
    } else {
        for (idx, (wid, label, path)) in worker_logs.iter().enumerate() {
            if idx > 0 {
                let _ = writeln!(output);
            }
            append_log_file_section(
                &mut output,
                &format!("=== ComfyUI Log (Worker {}: {}) ===", wid, label),
                path,
            );
        }
    }

    // Prompt-assistant llama-server stderr log (model-load diagnostics such as
    // missing shared libraries, unsupported architectures, health timeouts).
    let _ = writeln!(output);
    let _ = writeln!(output, "=== Prompt Assistant (llama-server) Log ===");
    match state.prompt_assistant.server.read_server_log() {
        Some(content) if !content.trim().is_empty() => {
            let _ = write!(output, "{}", content);
        }
        Some(_) => {
            let _ = writeln!(output, "(log file is empty)");
        }
        None => {
            let _ = writeln!(output, "(no llama-server log yet)");
        }
    }

    // Rust-side log ring buffer (captured by log_buffer::RingLogger)
    let rust_lines = crate::log_buffer::snapshot_rust();
    if !rust_lines.is_empty() {
        let _ = writeln!(output);
        let _ = writeln!(output, "=== Rust Log (last {} lines) ===", rust_lines.len());
        for line in &rust_lines {
            let _ = writeln!(output, "{}", line);
        }
    }

    // Frontend console ring buffer (captured by src/lib/utils/log-buffer.ts)
    let frontend_lines = crate::log_buffer::snapshot_frontend();
    if !frontend_lines.is_empty() {
        let _ = writeln!(output);
        let _ = writeln!(
            output,
            "=== Frontend Console (last {} lines) ===",
            frontend_lines.len()
        );
        for line in &frontend_lines {
            let _ = writeln!(output, "{}", line);
        }
    }

    output
}

#[cfg(all(test, any(feature = "desktop", feature = "server")))]
mod diagnostic_log_tests {
    #[tokio::test]
    async fn report_lists_models_and_nodes_from_the_config_snapshot() {
        let base =
            std::env::temp_dir().join(format!("mooshieui-diagnostic-log-{}", std::process::id()));
        std::fs::remove_dir_all(&base).ok();
        std::fs::create_dir_all(base.join("models").join("loras")).unwrap();
        std::fs::write(
            base.join("models")
                .join("loras")
                .join("ink_style.safetensors"),
            b"x",
        )
        .unwrap();
        std::fs::create_dir_all(base.join("custom_nodes").join("some-node-pack")).unwrap();

        let state = crate::state::AppState::new(crate::config::AppConfig {
            comfyui_path: base.to_string_lossy().to_string(),
            ..Default::default()
        });
        let report = super::build_diagnostic_log(&state, None).await;
        assert!(report.contains("ink_style.safetensors"), "{report}");
        assert!(report.contains("some-node-pack"), "{report}");
        std::fs::remove_dir_all(&base).ok();
    }

    #[tokio::test]
    async fn report_includes_worker_runtime_and_redacts_remote_url() {
        let state = crate::state::AppState::new(crate::config::AppConfig {
            gpu_workers: vec![
                crate::config::GpuWorkerConfig {
                    label: Some("Local RTX".into()),
                    ..Default::default()
                },
                crate::config::GpuWorkerConfig {
                    label: Some("Colab Remote".into()),
                    remote_url: Some("http://user:secretpass@127.0.0.1:18188/?token=tok123".into()),
                    on_demand: true,
                    auth_token: Some("bearer-top-secret".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let report = super::build_diagnostic_log(&state, None).await;
        assert!(report.contains("Worker 0 (Local RTX, local"), "{report}");
        assert!(
            report.contains("Worker 1 (Colab Remote, remote, on_demand=true"),
            "{report}"
        );
        assert!(
            report.contains("url=http://***@127.0.0.1:18188/?***"),
            "{report}"
        );
        assert!(!report.contains("secretpass"), "{report}");
        assert!(!report.contains("tok123"), "{report}");
        assert!(!report.contains("bearer-top-secret"), "{report}");
    }
}

/// Detect the MIME type of image bytes from magic bytes.
pub(crate) fn detect_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8") {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF") {
        "image/gif"
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

/// Fetch a remote image URL through the Rust backend (with CivitAI auth headers if
/// configured), caching the raw bytes to `{app_data_dir}/image_cache/{url_sha256}`.
///
/// Returns the image as a `"data:<mime>;base64,..."` string so the WebView can
/// display it without making its own unauthenticated request to CivitAI.
/// Cache TTL is 7 days; stale or missing entries are refreshed transparently.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn fetch_cached_image(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> Result<String, AppError> {
    use base64::{engine::general_purpose::STANDARD, Engine};

    // This backend fetch carries the user's CivitAI token, so keep it scoped to
    // CivitAI image hosts and validate redirects before touching the cache.
    parse_civitai_image_url(&url)?;

    // Build a stable cache filename from the URL hash.
    let mut hasher = sha2::Sha256::new();
    sha2::Digest::update(&mut hasher, url.as_bytes());
    let hash = format!("{:x}", hasher.finalize());

    let cache_dir = crate::config::app_data_dir()
        .ok_or_else(|| AppError::Other("Cannot determine app data directory".into()))?
        .join("image_cache");
    std::fs::create_dir_all(&cache_dir)?;

    let cache_path = cache_dir.join(&hash);
    const CACHE_TTL_SECS: u64 = 7 * 24 * 60 * 60; // 7 days

    // Return cached bytes if they exist and are fresh.
    if let Ok(meta) = std::fs::metadata(&cache_path) {
        if meta
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map(|e| e.as_secs() < CACHE_TTL_SECS)
            .unwrap_or(false)
        {
            if let Ok(bytes) = std::fs::read(&cache_path) {
                if !bytes.is_empty() {
                    let mime = detect_image_mime(&bytes);
                    return Ok(format!("data:{};base64,{}", mime, STANDARD.encode(&bytes)));
                }
            }
        }
    }

    // Cache miss — fetch through the backend so auth headers are applied.
    let bytes = fetch_civitai_image_bytes(state.inner().as_ref(), &url).await?;

    // Persist to disk cache (best-effort; ignore write errors), then trim the
    // cache off the request path so it cannot grow without bound.
    if std::fs::write(&cache_path, &bytes).is_ok() {
        tauri::async_runtime::spawn_blocking(move || {
            prune_image_cache(&cache_dir, CACHE_TTL_SECS);
        });
    }

    let mime = detect_image_mime(&bytes);
    Ok(format!("data:{};base64,{}", mime, STANDARD.encode(&bytes)))
}

/// Most files the desktop CivitAI image cache (`image_cache/`) keeps.
#[cfg(feature = "desktop")]
const IMAGE_CACHE_MAX_ENTRIES: usize = 2000;
/// Most bytes the desktop CivitAI image cache keeps.
#[cfg(feature = "desktop")]
const IMAGE_CACHE_MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Which cache entries to delete, given `(key, size_bytes, age_secs)` for each:
/// every entry at or past the TTL, then the oldest remaining ones until both
/// the entry-count and total-size limits hold.
#[cfg(any(feature = "desktop", test))]
fn image_cache_evictions<K>(
    mut entries: Vec<(K, u64, u64)>,
    max_entries: usize,
    max_bytes: u64,
    ttl_secs: u64,
) -> Vec<K> {
    // Oldest first.
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.2));
    let mut total: u64 = entries.iter().map(|entry| entry.1).sum();
    let mut remaining = entries.len();
    let mut evict = Vec::new();
    for (key, size, age) in entries {
        if age >= ttl_secs || remaining > max_entries || total > max_bytes {
            total = total.saturating_sub(size);
            remaining -= 1;
            evict.push(key);
        }
    }
    evict
}

/// Delete expired and excess files from the image cache directory.
#[cfg(feature = "desktop")]
fn prune_image_cache(cache_dir: &std::path::Path, ttl_secs: u64) {
    let Ok(read_dir) = std::fs::read_dir(cache_dir) else {
        return;
    };
    let entries: Vec<(std::path::PathBuf, u64, u64)> = read_dir
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let age = meta
                .modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map_or(0, |e| e.as_secs());
            Some((entry.path(), meta.len(), age))
        })
        .collect();
    for path in image_cache_evictions(
        entries,
        IMAGE_CACHE_MAX_ENTRIES,
        IMAGE_CACHE_MAX_BYTES,
        ttl_secs,
    ) {
        let _ = std::fs::remove_file(path);
    }
}

/// Read an image from the native clipboard and return PNG bytes.
/// Bypasses WebView clipboard restrictions that prevent `navigator.clipboard.read()` from working.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn read_clipboard_image(app: AppHandle) -> Result<Vec<u8>, AppError> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(Some(bytes)) = tokio::task::spawn_blocking(clipboard_read_image_win).await {
            return Ok(bytes);
        }
    }

    use tauri_plugin_clipboard_manager::ClipboardExt;

    let clipboard_image = app
        .clipboard()
        .read_image()
        .map_err(|e| AppError::Other(format!("No image in clipboard: {}", e)))?;

    let rgba = clipboard_image.rgba().to_vec();
    let w = clipboard_image.width();
    let h = clipboard_image.height();

    let rgba_img = image::RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| AppError::Other("Invalid clipboard image data".into()))?;

    let dynamic = image::DynamicImage::from(rgba_img);
    let mut png_bytes: Vec<u8> = Vec::new();
    dynamic
        .write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .map_err(|e| AppError::Other(format!("Failed to encode clipboard image: {}", e)))?;

    Ok(png_bytes)
}

// ---------------------------------------------------------------------------
// GPU stats — live nvidia-smi data + worker status
// ---------------------------------------------------------------------------

/// Per-GPU stats returned to the frontend.
#[derive(Debug, Clone, Serialize)]
pub struct GpuStats {
    /// GPU index (matches CUDA device order)
    pub index: u32,
    /// GPU name (e.g. "NVIDIA RTX 3090 Ti")
    pub name: String,
    /// VRAM used in MiB
    pub vram_used_mb: u64,
    /// VRAM total in MiB
    pub vram_total_mb: u64,
    /// GPU utilization percentage (0–100)
    pub gpu_util: u32,
    /// GPU temperature in Celsius
    pub temperature: u32,
    /// Power draw in watts
    pub power_draw_w: u32,
    /// Worker status (if a MooshieUI worker is assigned to this GPU)
    pub worker: Option<GpuWorkerInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuWorkerInfo {
    pub worker_id: u32,
    pub port: u16,
    pub status: String,
    pub reserved: bool,
    pub label: String,
    pub is_remote: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_url: Option<String>,
    pub on_demand: bool,
    pub has_auth_token: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle_shutdown_minutes: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RemoteWorkerProbeResult {
    pub ok: bool,
    pub normalized_url: String,
    pub device_name: Option<String>,
    pub vram_total_mb: Option<u64>,
    pub vram_free_mb: Option<u64>,
    pub comfyui_version: Option<String>,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colab_status: Option<crate::commands::colab::ColabWorkerStatus>,
}

/// Query live GPU stats from nvidia-smi (a tokio process: the GPU panel polls
/// this, and a slow or wedged driver must not stall an async worker).
async fn query_nvidia_smi_stats() -> Result<Vec<GpuStats>, AppError> {
    let mut cmd = tokio_command_no_window("nvidia-smi");
    cmd.args([
        "--query-gpu=index,name,memory.used,memory.total,utilization.gpu,temperature.gpu,power.draw",
        "--format=csv,noheader,nounits",
    ]);
    let output = cmd
        .output()
        .await
        .map_err(|e| AppError::Other(format!("nvidia-smi not found: {}", e)))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Other(format!("nvidia-smi failed: {}", stderr)));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut gpus = Vec::new();

    for line in stdout.lines() {
        let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
        if parts.len() < 7 {
            continue;
        }
        let index = parts[0].parse::<u32>().unwrap_or(0);
        let name = parts[1].to_string();
        let vram_used = parts[2].parse::<f64>().unwrap_or(0.0) as u64;
        let vram_total = parts[3].parse::<f64>().unwrap_or(0.0) as u64;
        let gpu_util = parts[4].parse::<u32>().unwrap_or(0);
        let temperature = parts[5].parse::<u32>().unwrap_or(0);
        let power_draw = parts[6].parse::<f64>().unwrap_or(0.0) as u32;

        gpus.push(GpuStats {
            index,
            name,
            vram_used_mb: vram_used,
            vram_total_mb: vram_total,
            gpu_util,
            temperature,
            power_draw_w: power_draw,
            worker: None,
        });
    }

    Ok(gpus)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_gpu_stats(state: State<'_, Arc<AppState>>) -> Result<Vec<GpuStats>, AppError> {
    get_gpu_stats_inner(&state).await
}

/// Shared implementation used by both Tauri command and REST handler.
pub async fn get_gpu_stats_inner(state: &AppState) -> Result<Vec<GpuStats>, AppError> {
    use crate::comfyui::gpu_manager::WorkerStatus;

    let statuses = state.gpu_manager.worker_statuses().await;
    let has_enabled_remote = statuses
        .iter()
        .any(|w| w.is_remote && w.status != WorkerStatus::Disabled);

    let mut gpus = match query_nvidia_smi_stats().await {
        Ok(list) => list,
        Err(_) if has_enabled_remote => Vec::new(),
        Err(e) => return Err(e),
    };

    // Merge local worker status info onto nvidia-smi entries.
    for ws in &statuses {
        if ws.is_remote {
            continue;
        }
        if let Some(gpu) = gpus.iter_mut().find(|g| g.index == ws.gpu_index) {
            gpu.worker = Some(GpuWorkerInfo {
                worker_id: ws.id,
                port: ws.port,
                status: format!("{:?}", ws.status).to_lowercase(),
                reserved: ws.reserved,
                label: ws.label.clone(),
                is_remote: false,
                remote_url: None,
                on_demand: ws.on_demand,
                has_auth_token: ws.has_auth_token,
                provider: ws.provider.clone(),
                idle_shutdown_minutes: ws.idle_shutdown_minutes,
            });
        }
    }

    // Probe enabled remote workers via read-only GET /system_stats in parallel.
    let remote_probes = statuses
        .into_iter()
        .filter(|ws| ws.is_remote && ws.status != WorkerStatus::Disabled)
        .map(|ws| async move {
            let worker_opt = state.gpu_manager.worker(ws.id);
            let base_url = worker_opt
                .as_ref()
                .map(|w| w.base_url())
                .or_else(|| ws.remote_url.clone())
                .unwrap_or_default();
            let stats_url = format!("{}/system_stats", base_url.trim_end_matches('/'));
            let worker_auth = worker_opt.as_ref().and_then(|w| w.auth_token());
            let probe = crate::comfyui::gpu_manager::apply_bearer_auth(
                state
                    .http_client
                    .get(&stats_url)
                    .timeout(std::time::Duration::from_secs(3)),
                worker_auth.as_deref(),
            )
            .send()
            .await;

            let parsed_stats = match probe {
                Ok(resp) if resp.status().is_success() => {
                    resp.json::<crate::comfyui::types::SystemStats>().await.ok()
                }
                _ => None,
            };

            let status_str = if parsed_stats.is_some() {
                if let Some(ref w) = worker_opt {
                    let mut st = w.status.write().await;
                    if matches!(*st, WorkerStatus::Stopped | WorkerStatus::Error) {
                        *st = WorkerStatus::Idle;
                        state.gpu_manager.worker_available.notify_one();
                    }
                    format!("{:?}", *st).to_lowercase()
                } else {
                    "idle".to_string()
                }
            } else {
                if let Some(ref w) = worker_opt {
                    let mut st = w.status.write().await;
                    if *st != WorkerStatus::Disabled && *st != WorkerStatus::Running {
                        *st = WorkerStatus::Error;
                    }
                    format!("{:?}", *st).to_lowercase()
                } else {
                    "error".to_string()
                }
            };

            let dev = parsed_stats.as_ref().and_then(|s| s.devices.first());
            let name = dev
                .map(|d| d.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| ws.label.clone());
            let vram_total_mb = dev.map(|d| d.vram_total / (1024 * 1024)).unwrap_or(0);
            let vram_used_mb = dev
                .map(|d| d.vram_total.saturating_sub(d.vram_free) / (1024 * 1024))
                .unwrap_or(0);

            GpuStats {
                index: 1000 + ws.id,
                name,
                vram_used_mb,
                vram_total_mb,
                gpu_util: 0,
                temperature: 0,
                power_draw_w: 0,
                worker: Some(GpuWorkerInfo {
                    worker_id: ws.id,
                    port: ws.port,
                    status: status_str,
                    reserved: ws.reserved,
                    label: ws.label,
                    is_remote: true,
                    remote_url: ws.remote_url,
                    on_demand: ws.on_demand,
                    has_auth_token: ws.has_auth_token,
                    provider: ws.provider,
                    idle_shutdown_minutes: ws.idle_shutdown_minutes,
                }),
            }
        });

    let remote_gpus = futures_util::future::join_all(remote_probes).await;
    gpus.extend(remote_gpus);

    Ok(gpus)
}

/// Probe an external remote ComfyUI worker URL with read-only GET /system_stats.
pub async fn test_remote_worker_inner(
    state: &AppState,
    url: &str,
    auth_token: Option<&str>,
) -> Result<RemoteWorkerProbeResult, AppError> {
    let normalized = match crate::config::normalize_remote_worker_url(url) {
        Ok(u) => u,
        Err(msg) => {
            return Ok(RemoteWorkerProbeResult {
                ok: false,
                normalized_url: url.trim().to_string(),
                device_name: None,
                vram_total_mb: None,
                vram_free_mb: None,
                comfyui_version: None,
                error: Some(msg),
                colab_status: None,
            });
        }
    };

    let stats_url = format!("{}/system_stats", normalized);
    let resp = match crate::comfyui::gpu_manager::apply_bearer_auth(
        state
            .http_client
            .get(&stats_url)
            .timeout(std::time::Duration::from_secs(5)),
        auth_token,
    )
    .send()
    .await
    {
        Ok(r) => r,
        Err(e) => {
            return Ok(RemoteWorkerProbeResult {
                ok: false,
                normalized_url: normalized,
                device_name: None,
                vram_total_mb: None,
                vram_free_mb: None,
                comfyui_version: None,
                error: Some(e.to_string()),
                colab_status: None,
            });
        }
    };

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        let err_msg = if status == 401 || status == 403 {
            format!("Authentication rejected (HTTP {status}). Check the worker Bearer token.")
        } else {
            crate::http_error::readable_body("ComfyUI", status, &body)
        };
        return Ok(RemoteWorkerProbeResult {
            ok: false,
            normalized_url: normalized,
            device_name: None,
            vram_total_mb: None,
            vram_free_mb: None,
            comfyui_version: None,
            error: Some(err_msg),
            colab_status: None,
        });
    }

    match resp.json::<crate::comfyui::types::SystemStats>().await {
        Ok(stats) => {
            let dev = stats.devices.first();
            let colab_status = crate::commands::colab::probe_colab_status_at(
                &state.http_client,
                &normalized,
                auth_token,
            )
            .await;
            Ok(RemoteWorkerProbeResult {
                ok: true,
                normalized_url: normalized,
                device_name: dev.map(|d| d.name.clone()),
                vram_total_mb: dev.map(|d| d.vram_total / (1024 * 1024)),
                vram_free_mb: dev.map(|d| d.vram_free / (1024 * 1024)),
                comfyui_version: stats.system.comfyui_version,
                error: None,
                colab_status,
            })
        }
        Err(e) => Ok(RemoteWorkerProbeResult {
            ok: false,
            normalized_url: normalized,
            device_name: None,
            vram_total_mb: None,
            vram_free_mb: None,
            comfyui_version: None,
            error: Some(format!("Invalid /system_stats response: {e}")),
            colab_status: None,
        }),
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn test_remote_worker(
    state: State<'_, Arc<AppState>>,
    url: String,
    auth_token: Option<String>,
) -> Result<RemoteWorkerProbeResult, AppError> {
    test_remote_worker_inner(&state, &url, auth_token.as_deref()).await
}

/// Return status info for all configured/live GPU workers.
pub async fn get_gpu_workers_inner(
    state: &AppState,
    include_remote_url: bool,
) -> Vec<crate::comfyui::gpu_manager::WorkerStatusInfo> {
    let mut workers = state.gpu_manager.worker_statuses().await;
    if !include_remote_url {
        for w in &mut workers {
            w.remote_url = None;
        }
    }
    workers
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_gpu_workers(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<crate::comfyui::gpu_manager::WorkerStatusInfo>, AppError> {
    Ok(get_gpu_workers_inner(&state, true).await)
}

/// Probe and (re-)attach WebSocket for a remote GPU worker.
pub async fn reconnect_gpu_worker_inner(
    state: &Arc<AppState>,
    worker_id: u32,
) -> Result<crate::comfyui::gpu_manager::WorkerStatusInfo, AppError> {
    let worker = state
        .gpu_manager
        .worker(worker_id)
        .ok_or_else(|| AppError::Other(format!("GPU worker {worker_id} not found")))?;
    if worker.is_remote() {
        let _ = crate::comfyui::process::probe_and_attach_remote_worker(state, &worker).await;
    }
    state
        .gpu_manager
        .worker_statuses()
        .await
        .into_iter()
        .find(|w| w.id == worker_id)
        .ok_or_else(|| AppError::Other(format!("GPU worker {worker_id} not found")))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn reconnect_gpu_worker(
    state: State<'_, Arc<AppState>>,
    worker_id: u32,
) -> Result<crate::comfyui::gpu_manager::WorkerStatusInfo, AppError> {
    reconnect_gpu_worker_inner(state.inner(), worker_id).await
}

// ─── Attention Backend Commands ─────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct AttentionBackendStatus {
    pub current: String,
    pub venv_packages: Vec<String>,
    pub compute_capability: Option<f32>,
    /// OS family ("windows" | "linux" | "macos").
    pub os: String,
    /// Whether the CUDA toolkit (`nvcc`) is on PATH — required for backends
    /// that compile from source on this platform (flash_v1 / flash_v2 on
    /// Windows, sage_v2 on Linux).
    pub nvcc_available: bool,
    /// Per-backend support, so the UI can disable options the machine can't use.
    pub support: Vec<BackendSupport>,
}

/// Whether a given attention backend can be installed on this machine, and why not.
#[derive(Debug, Serialize)]
pub struct BackendSupport {
    pub backend: String,
    pub supported: bool,
    /// Machine-readable reason code when unsupported:
    /// `"no_nvidia_gpu" | "compute_capability" | "nvcc_missing" | "comfy_kitchen_unavailable"`.
    pub reason: Option<String>,
    pub min_cc: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ComfyKitchenProbe {
    Available,
    Unavailable,
    NoVenv,
}

async fn probe_comfy_kitchen_attention(venv_python: &std::path::Path) -> ComfyKitchenProbe {
    if !venv_python.exists() {
        ComfyKitchenProbe::NoVenv
    } else if crate::attention::comfy_kitchen_int8_attention_available(venv_python).await {
        ComfyKitchenProbe::Available
    } else {
        ComfyKitchenProbe::Unavailable
    }
}

/// Resolve the venv's Python interpreter path (platform-specific layout).
fn venv_python_bin(venv_path: &str) -> std::path::PathBuf {
    #[cfg(target_os = "windows")]
    {
        std::path::Path::new(venv_path)
            .join("Scripts")
            .join("python.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::path::Path::new(venv_path).join("bin").join("python")
    }
}

/// Probe whether the CUDA compiler (`nvcc`) is available on PATH.
async fn nvcc_available() -> bool {
    let mut cmd = tokio_command_no_window("nvcc");
    cmd.arg("--version");
    cmd.output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Compute per-backend support from detected capabilities. Hard-block rules:
/// no NVIDIA GPU → all non-default blocked; compute cap below the backend's
/// minimum → blocked; backends that compile from source on this platform need
/// `nvcc` → blocked when missing. Everything else is attempt-install-and-verify.
fn compute_backend_support(
    compute_capability: Option<f32>,
    nvcc: bool,
    is_windows: bool,
    comfy_kitchen: ComfyKitchenProbe,
) -> Vec<BackendSupport> {
    let (ck_supported, ck_reason, ck_min_cc) = match comfy_kitchen {
        ComfyKitchenProbe::Available => (true, None, compute_capability.map(|_| 7.5)),
        ComfyKitchenProbe::NoVenv => match compute_capability {
            Some(cc) if cc >= 7.5 => (true, None, Some(7.5)),
            Some(_) => (false, Some("compute_capability".to_string()), Some(7.5)),
            None => (
                false,
                Some("comfy_kitchen_unavailable".to_string()),
                Some(7.5),
            ),
        },
        ComfyKitchenProbe::Unavailable => match compute_capability {
            Some(cc) if cc < 7.5 => (false, Some("compute_capability".to_string()), Some(7.5)),
            _ => (
                false,
                Some("comfy_kitchen_unavailable".to_string()),
                Some(7.5),
            ),
        },
    };
    let mut support = vec![BackendSupport {
        backend: "comfy_kitchen".to_string(),
        supported: ck_supported,
        reason: ck_reason,
        min_cc: ck_min_cc,
    }];

    // (backend, min compute capability, needs nvcc on Windows, needs nvcc elsewhere)
    const MATRIX: [(&str, f32, bool, bool); 4] = [
        ("sage_v1", 8.0, false, false), // wheel; triton at runtime (triton-windows on Windows)
        ("sage_v2", 8.0, false, true),  // prebuilt wheel on Windows; CUDA source build on Linux
        ("flash_v1", 7.5, true, false), // source build on Windows
        ("flash_v2", 8.0, true, false), // source build on Windows; Linux sdist may fetch a wheel
    ];
    support.extend(
        MATRIX
            .iter()
            .map(|(backend, min_cc, nvcc_windows, nvcc_other)| {
                let needs_nvcc = if is_windows {
                    *nvcc_windows
                } else {
                    *nvcc_other
                };
                let (supported, reason) = match compute_capability {
                    None => (false, Some("no_nvidia_gpu".to_string())),
                    Some(cc) if cc < *min_cc => (false, Some("compute_capability".to_string())),
                    Some(_) if needs_nvcc && !nvcc => (false, Some("nvcc_missing".to_string())),
                    Some(_) => (true, None),
                };
                BackendSupport {
                    backend: backend.to_string(),
                    supported,
                    reason,
                    min_cc: Some(*min_cc),
                }
            }),
    );
    support
}

/// Keep only the last ~20 lines of a stderr blob, so surfaced install errors are
/// informative without dumping an entire build log into the UI.
fn stderr_tail(s: &str) -> String {
    let lines: Vec<&str> = s.lines().collect();
    let tail = if lines.len() > 20 {
        &lines[lines.len() - 20..]
    } else {
        &lines[..]
    };
    tail.join("\n").trim().to_string()
}

/// Check which attention backend packages are installed in the venv and detect GPU compute capability.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn check_attention_backend(
    state: State<'_, Arc<AppState>>,
) -> Result<AttentionBackendStatus, AppError> {
    check_attention_backend_core(&state).await
}

/// Lightweight probe for just the GPU compute capability (single `nvidia-smi` shell-out).
/// The gen page calls this on mount and after every generation, so it must stay cheap —
/// unlike `check_attention_backend`, it does not shell out to `uv`/`nvcc`.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_compute_capability() -> Result<Option<f32>, AppError> {
    Ok(detect_compute_capability().await)
}

/// Core of `check_attention_backend`, shared by the desktop Tauri command and the
/// browser-mode dispatch arm. Lists the attention packages present in the venv and
/// computes per-backend support from GPU compute capability, OS, and `nvcc`.
pub async fn check_attention_backend_core(
    state: &Arc<AppState>,
) -> Result<AttentionBackendStatus, AppError> {
    let (venv_path, current) = {
        let config = state.config.read().await;
        (config.venv_path.clone(), config.attention_backend.clone())
    };

    let uv = resolve_uv_bin(&venv_path);
    let venv_python = venv_python_bin(&venv_path);

    // List installed attention packages in the venv
    let mut venv_packages = Vec::new();
    if uv.exists() {
        let mut cmd = tokio_command_no_window(&uv);
        cmd.args(["pip", "list", "--python", &venv_python.to_string_lossy()]);
        let output = cmd.output().await.ok();

        if let Some(o) = output {
            if o.status.success() {
                let stdout = String::from_utf8_lossy(&o.stdout);
                let known = [
                    "comfy-kitchen",
                    "sageattention",
                    "flash-attn",
                    "triton",
                    "triton-windows",
                ];
                for line in stdout.lines() {
                    let mut cols = line.split_whitespace();
                    let pkg = cols.next().unwrap_or("").to_lowercase();
                    if known.iter().any(|k| pkg == *k) {
                        // Keep `uv pip list`'s version column. SageAttention v1 and v2
                        // both install under the package name `sageattention`, so the
                        // bare name cannot tell a user which one is active — and the
                        // v2 wheel's local version (e.g. "2.2.0+cu128torch2.9.1.post6")
                        // also shows whether it matches the venv's torch build.
                        match cols.next() {
                            Some(version) => venv_packages.push(format!("{} {}", pkg, version)),
                            None => venv_packages.push(pkg),
                        }
                    }
                }
            }
        }
    }

    let compute_capability = detect_compute_capability().await;
    let nvcc = nvcc_available().await;
    let ck_probe = probe_comfy_kitchen_attention(&venv_python).await;
    let support = compute_backend_support(
        compute_capability,
        nvcc,
        cfg!(target_os = "windows"),
        ck_probe,
    );

    Ok(AttentionBackendStatus {
        current,
        venv_packages,
        compute_capability,
        os: std::env::consts::OS.to_string(),
        nvcc_available: nvcc,
        support,
    })
}

/// Detect the highest NVIDIA GPU compute capability (e.g. 8.6 for RTX 3080).
/// A tokio process: the gen page calls this on mount and after every generation.
async fn detect_compute_capability() -> Option<f32> {
    let mut cmd = tokio_command_no_window("nvidia-smi");
    cmd.args(["--query-gpu=compute_cap", "--format=csv,noheader,nounits"]);
    let output = cmd.output().await.ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .filter_map(|line| line.trim().parse::<f32>().ok())
        .reduce(f32::max)
}

/// Public accessor for browser-mode command dispatch.
pub async fn detect_compute_capability_pub() -> Option<f32> {
    detect_compute_capability().await
}

/// Install (or uninstall) an attention backend package in the venv.
/// Accepts: "default", "comfy_kitchen", "sage_v1", "sage_v2", "flash_v1", "flash_v2".
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn install_attention_backend(
    state: State<'_, Arc<AppState>>,
    app_handle: AppHandle,
    backend: String,
) -> Result<(), AppError> {
    install_attention_backend_core(&state, backend, |msg| {
        app_handle.emit("attention:install_progress", msg).ok();
    })
    .await
}

/// Core of `install_attention_backend`, shared by the desktop Tauri command and
/// the browser-mode dispatch arm. `emit` reports progress: desktop forwards it to
/// `attention:install_progress` via the WebView, browser mode via the SSE broadcast.
pub async fn install_attention_backend_core(
    state: &Arc<AppState>,
    backend: String,
    emit: impl Fn(&str),
) -> Result<(), AppError> {
    let valid = [
        "default",
        "comfy_kitchen",
        "sage_v1",
        "sage_v2",
        "flash_v1",
        "flash_v2",
    ];
    if !valid.contains(&backend.as_str()) {
        return Err(AppError::Other(format!(
            "Invalid attention backend: '{}'. Valid: {:?}",
            backend, valid
        )));
    }

    let (venv_path, network_proxy, pip_index_url) = {
        let config = state.config.read().await;
        (
            config.venv_path.clone(),
            config.network_proxy.clone(),
            config.pip_index_url.clone(),
        )
    };

    let uv = resolve_uv_bin(&venv_path);
    if !uv.exists() {
        return Err(AppError::Other("uv not found. Run setup first.".into()));
    }

    let venv_python = venv_python_bin(&venv_path);
    let python_str = venv_python.to_string_lossy().to_string();
    let is_windows = cfg!(target_os = "windows");

    // Preflight: reject hard-blocked backends before touching any packages, so a
    // doomed source build never even starts.
    if backend != "default" {
        let ck_probe = if backend == "comfy_kitchen" {
            let probe = probe_comfy_kitchen_attention(&venv_python).await;
            if probe == ComfyKitchenProbe::NoVenv {
                return Err(AppError::Other(
                    "Python venv not found. Run setup first before selecting Comfy Kitchen attention.".into(),
                ));
            }
            probe
        } else {
            ComfyKitchenProbe::Unavailable
        };
        let support = compute_backend_support(
            detect_compute_capability().await,
            nvcc_available().await,
            is_windows,
            ck_probe,
        );
        if let Some(s) = support.iter().find(|s| s.backend == backend) {
            if !s.supported {
                let reason = match s.reason.as_deref() {
                    Some("no_nvidia_gpu") => "no NVIDIA GPU was detected".to_string(),
                    Some("compute_capability") => format!(
                        "the GPU's compute capability is below the required {} for this backend",
                        s.min_cc
                            .map(|c| format!("{:.1}", c))
                            .unwrap_or_else(|| "minimum".into())
                    ),
                    Some("nvcc_missing") => "the CUDA toolkit (nvcc) is required to build this backend from source but was not found on PATH".to_string(),
                    Some("comfy_kitchen_unavailable") => "Comfy Kitchen INT8 attention is not available in this environment (requires NVIDIA SM 7.5+ with CUDA 13.0+ PyTorch, or AMD ROCm RDNA3+)".to_string(),
                    _ => "it is not supported on this system".to_string(),
                };
                return Err(AppError::Other(format!(
                    "Cannot install the {} attention backend: {}.",
                    backend, reason
                )));
            }
        }
    }

    // SageAttention 2.x is not on PyPI: on Windows resolve a prebuilt wheel
    // matched to the venv's torch/CUDA/Python build. Resolution runs before the
    // uninstall step so a failed lookup leaves the venv untouched.
    let sage2_wheel: Option<crate::attention::ResolvedWheel> = if backend == "sage_v2" && is_windows
    {
        emit("Detecting the venv's PyTorch build...");
        let build = crate::attention::probe_torch_build(&venv_python)
            .await
            .map_err(|e| AppError::Other(format!("Cannot install sage_v2: {}", e)))?;
        emit(&format!(
            "Looking up a prebuilt SageAttention v2 wheel for {}...",
            build.describe()
        ));
        let wheel = crate::attention::resolve_sage2_windows_wheel(&state.http_client, &build)
            .await
            .map_err(|e| AppError::Other(format!("Cannot install sage_v2: {}", e)))?;
        emit(&format!("Found wheel: {}", wheel.file_name));
        Some(wheel)
    } else {
        None
    };

    // Package names (no version specifier) backing each backend, for uninstall/rollback.
    // triton-windows is deliberately absent: it is also the fast-kernel path for
    // comfy-kitchen (int4/int8 convrot quantized models), so rolling back a failed
    // SageAttention install must not strip it and silently halve quant throughput.
    let base_names: Vec<&str> = match backend.as_str() {
        "sage_v1" | "sage_v2" => vec!["sageattention"],
        "flash_v1" | "flash_v2" => vec!["flash-attn"],
        _ => vec![],
    };

    // Step 1: Uninstall any existing attention packages (ignore errors).
    // triton-windows is intentionally left installed: comfy-kitchen needs it for
    // fast convrot quant kernels and falls back to slow eager PyTorch without it,
    // so switching attention backend must not regress quantized-model speed.
    emit("Removing old attention packages...");
    let uninstall_old: Vec<&str> = vec![
        "pip",
        "uninstall",
        "--python",
        &python_str,
        "sageattention",
        "flash-attn",
    ];
    if let Err(e) = tokio_command_no_window(&uv)
        .args(&uninstall_old)
        .output()
        .await
    {
        log::warn!(
            "Failed to remove old attention packages (continuing): {}",
            e
        );
    }

    // Step 2: Install the requested backend (comfy_kitchen is already bundled by ComfyUI)
    if backend != "default" && backend != "comfy_kitchen" {
        // Packages plus extra pip flags for the requested backend.
        let (packages, extra_flags): (Vec<String>, Vec<String>) = match backend.as_str() {
            "sage_v1" => {
                emit("Installing SageAttention v1...");
                if is_windows {
                    (
                        vec!["sageattention==1.0.6".into(), "triton-windows".into()],
                        vec![],
                    )
                } else {
                    (vec!["sageattention==1.0.6".into()], vec![])
                }
            }
            "sage_v2" => match &sage2_wheel {
                Some(wheel) => {
                    emit("Installing the prebuilt SageAttention v2 wheel...");
                    (vec![wheel.url.clone(), "triton-windows".into()], vec![])
                }
                None => {
                    emit("Building SageAttention v2 from source (CUDA kernels — this can take 10+ minutes)...");
                    (
                        vec![crate::attention::SAGE2_LINUX_GIT_SPEC.into()],
                        vec!["--no-build-isolation".into()],
                    )
                }
            },
            "flash_v1" => {
                emit("Installing FlashAttention v1...");
                (
                    vec!["flash-attn<2.0".into()],
                    vec!["--no-build-isolation".into()],
                )
            }
            "flash_v2" => {
                emit("Installing FlashAttention v2 (may compile from source — this can take 10+ minutes)...");
                (
                    vec!["flash-attn".into()],
                    vec!["--no-build-isolation".into()],
                )
            }
            _ => unreachable!(),
        };

        let mut cmd = tokio_command_no_window(&uv);
        cmd.arg("pip")
            .arg("install")
            .arg("--python")
            .arg(&python_str)
            .args(&packages)
            .args(&extra_flags);
        // Mirror/proxy parity with setup.rs::uv_pip (fixes silent mirror bypass).
        crate::comfyui::nodes::apply_pip_install_options(
            &mut cmd,
            true,
            network_proxy.as_deref(),
            pip_index_url.as_deref(),
        )?;

        let output = cmd
            .output()
            .await
            .map_err(|e| AppError::Other(format!("Failed to run uv: {}", e)))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(AppError::Other(format!(
                "Failed to install {} attention backend: {}",
                backend,
                stderr_tail(&stderr)
            )));
        }

        // Import verification: a pip "success" that can't actually import (missing
        // triton, CUDA mismatch) is not acceptance. On failure, roll back what we
        // just installed and leave config on the previous backend.
        emit("Verifying installation...");
        let import_name = if backend.starts_with("sage") {
            "sageattention"
        } else {
            "flash_attn"
        };
        let verify = tokio_command_no_window(&venv_python)
            .args(["-c", &format!("import {}", import_name)])
            .output()
            .await
            .map_err(|e| AppError::Other(format!("Failed to run python: {}", e)))?;

        if !verify.status.success() {
            let stderr = String::from_utf8_lossy(&verify.stderr);
            emit("Verification failed — rolling back...");
            let mut rollback: Vec<&str> = vec!["pip", "uninstall", "--python", &python_str];
            rollback.extend(base_names.iter().copied());
            if let Err(e) = tokio_command_no_window(&uv).args(&rollback).output().await {
                log::warn!("Attention backend rollback command failed: {}", e);
            }
            return Err(AppError::Other(format!(
                "Installed {} but could not import it: {}. Rolled back; keeping the previous backend.",
                backend,
                stderr_tail(&stderr)
            )));
        }
    }

    // Step 3: Update config (only after a verified install)
    {
        let mut config = state.config.write().await;
        config.attention_backend = backend.clone();
        crate::config::save_config(&config)
            .map_err(|e| AppError::Other(format!("Failed to save config: {}", e)))?;
    }

    emit("Attention backend updated. Restart ComfyUI to apply.");
    log::info!("Attention backend set to: {}", backend);
    Ok(())
}

// ---------------------------------------------------------------------------
// Bulk CivitAI scan
// ---------------------------------------------------------------------------

/// Categories walked by the bulk CivitAI scan.
const BULK_SCAN_CATEGORIES: &[&str] = &["loras", "checkpoints", "diffusion_models", "embeddings"];

/// Final summary returned (and broadcast) when the bulk scan completes.
#[derive(Debug, Serialize, Clone)]
pub struct CivitaiBulkScanSummary {
    pub total: usize,
    pub found: usize,
    pub not_found: usize,
    pub skipped: usize,
    pub errors: usize,
    pub cancelled: bool,
}

/// Internal core for `civitai_bulk_scan` -- compiles in both desktop and server
/// builds.  `emit` is called with each progress payload; the caller is
/// responsible for routing it to the Tauri AppHandle or the SSE broadcast
/// channel.
pub(crate) async fn civitai_bulk_scan_core<F>(
    state: &Arc<AppState>,
    force: bool,
    emit: F,
) -> CivitaiBulkScanSummary
where
    F: Fn(serde_json::Value) + Send + Sync,
{
    // Reset any leftover cancel flag from a previous run.
    state
        .civitai_scan_cancel
        .store(false, std::sync::atomic::Ordering::Relaxed);

    let (comfyui_path, extra_model_paths, civitai_api_key) = {
        let config = state.config.read().await;
        (
            config.comfyui_path.clone(),
            config.extra_model_paths.clone(),
            config.civitai_key(),
        )
    };

    if comfyui_path.is_empty() {
        emit(serde_json::json!({
            "current": 0,
            "total": 0,
            "name": "",
            "status": "done",
            "done": true,
            "found": 0,
            "not_found": 0,
            "skipped": 0,
            "errors": 0,
            "cancelled": false,
        }));
        return CivitaiBulkScanSummary {
            total: 0,
            found: 0,
            not_found: 0,
            skipped: 0,
            errors: 0,
            cancelled: false,
        };
    }

    // Collect all model files across the supported categories.
    let mut all_models: Vec<(String, std::path::PathBuf)> = Vec::new();
    for &category in BULK_SCAN_CATEGORIES {
        let files = match list_model_files_for_config(
            &comfyui_path,
            extra_model_paths.as_deref(),
            category,
        ) {
            Ok(f) => f,
            Err(e) => {
                log::warn!(
                    "civitai_bulk_scan: could not list {} files: {}",
                    category,
                    e
                );
                continue;
            }
        };
        for f in files {
            // CivitAI hash lookup is only meaningful for file types that carry
            // a recoverable SHA-256 (safetensors, gguf, ckpt).
            let lower = f.filename.to_ascii_lowercase();
            if !lower.ends_with(".safetensors")
                && !lower.ends_with(".gguf")
                && !lower.ends_with(".ckpt")
            {
                continue;
            }
            let Some(path) = resolve_model_path(
                &comfyui_path,
                extra_model_paths.as_deref(),
                category,
                &f.filename,
            ) else {
                continue;
            };
            all_models.push((f.filename, path));
        }
    }

    let total = all_models.len();
    let mut found = 0usize;
    let mut not_found = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut cancelled = false;

    for (idx, (filename, path)) in all_models.iter().enumerate() {
        if state
            .civitai_scan_cancel
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            cancelled = true;
            break;
        }

        let current = idx + 1;

        // Skip models that already have a cached .civitai.info sidecar,
        // unless `force` was requested.
        if !force {
            let has_cache = sidecar_metadata_path(&path, ".civitai.info")
                .map(|p| p.is_file())
                .unwrap_or(false);
            if has_cache {
                skipped += 1;
                // Emit a batched progress update every 20 files so the UI
                // shows movement without flooding the event channel.
                if current % 20 == 0 || current == total {
                    emit(serde_json::json!({
                        "current": current,
                        "total": total,
                        "name": filename,
                        "status": "skipped",
                        "done": false,
                    }));
                }
                continue;
            }
        }

        emit(serde_json::json!({
            "current": current,
            "total": total,
            "name": filename,
            "status": "hashing",
            "done": false,
        }));

        // Hash the file on a blocking thread -- checkpoints can be 10+ GB.
        let path_clone = path.clone();
        let sha256 = match tokio::task::spawn_blocking(move || full_sha256(&path_clone)).await {
            Ok(Ok(h)) => h,
            Ok(Err(e)) => {
                log::warn!("civitai_bulk_scan: hash failed for {}: {}", filename, e);
                errors += 1;
                emit(serde_json::json!({
                    "current": current,
                    "total": total,
                    "name": filename,
                    "status": "error",
                    "done": false,
                }));
                continue;
            }
            Err(e) => {
                log::warn!(
                    "civitai_bulk_scan: hash task panicked for {}: {}",
                    filename,
                    e
                );
                errors += 1;
                emit(serde_json::json!({
                    "current": current,
                    "total": total,
                    "name": filename,
                    "status": "error",
                    "done": false,
                }));
                continue;
            }
        };
        let autov2 = autov2_hash(&sha256);

        // CivitAI API lookup with exponential back-off on 429.
        let api_url = format!(
            "https://civitai.com/api/v1/model-versions/by-hash/{}",
            autov2
        );
        let mut civitai_data: Option<serde_json::Value> = None;
        let mut backoff_secs = 1u64;

        'retry: for _attempt in 0..5u32 {
            if state
                .civitai_scan_cancel
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                cancelled = true;
                break 'retry;
            }

            let client = match state.civitai_http_client().await {
                Ok(c) => c,
                Err(e) => {
                    log::warn!("civitai_bulk_scan: proxy error for {}: {}", filename, e);
                    break 'retry;
                }
            };
            let mut req = client.get(&api_url).header("User-Agent", "MooshieUI/2.0");
            if let Some(key) = civitai_api_key.as_ref().filter(|v| !v.trim().is_empty()) {
                req = req.bearer_auth(key);
            }

            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    log::warn!(
                        "civitai_bulk_scan: request error for {}: {}",
                        filename,
                        e.without_url()
                    );
                    break 'retry;
                }
            };

            let status = resp.status();
            if status.as_u16() == 429 {
                log::info!(
                    "civitai_bulk_scan: 429 rate-limit for {}, backing off {}s",
                    filename,
                    backoff_secs
                );
                tokio::time::sleep(tokio::time::Duration::from_secs(backoff_secs)).await;
                backoff_secs = (backoff_secs * 2).min(30);
                continue 'retry;
            }
            if status.as_u16() == 404 {
                // Not indexed on CivitAI -- normal, not an error.
                break 'retry;
            }
            if !status.is_success() {
                log::warn!(
                    "civitai_bulk_scan: CivitAI returned {} for {}",
                    status,
                    filename
                );
                break 'retry;
            }

            match resp.json::<serde_json::Value>().await {
                Ok(data) => civitai_data = Some(data),
                Err(e) => {
                    log::warn!(
                        "civitai_bulk_scan: JSON parse error for {}: {}",
                        filename,
                        e
                    );
                }
            }
            break 'retry;
        }

        if cancelled {
            break;
        }

        if let Some(data) = civitai_data {
            found += 1;
            // Write the raw CivitAI API response to a .civitai.info sidecar so
            // `read_forge_metadata` (the Forge/A1111 CivitAI Helper reader
            // already in the codebase) picks it up automatically.
            if let Some(sidecar_path) = sidecar_metadata_path(&path, ".civitai.info") {
                match serde_json::to_string_pretty(&data) {
                    Ok(json_str) => {
                        if let Err(e) = std::fs::write(&sidecar_path, json_str) {
                            log::warn!(
                                "civitai_bulk_scan: failed to write sidecar for {}: {}",
                                filename,
                                e
                            );
                        }
                    }
                    Err(e) => {
                        log::warn!("civitai_bulk_scan: serialize error for {}: {}", filename, e);
                    }
                }
            }
            emit(serde_json::json!({
                "current": current,
                "total": total,
                "name": filename,
                "status": "found",
                "done": false,
            }));
        } else {
            not_found += 1;
            emit(serde_json::json!({
                "current": current,
                "total": total,
                "name": filename,
                "status": "not_found",
                "done": false,
            }));
        }

        // Brief pause between requests -- avoids hammering the CivitAI API.
        tokio::time::sleep(tokio::time::Duration::from_millis(350)).await;
    }

    // Final summary event.
    emit(serde_json::json!({
        "current": total,
        "total": total,
        "name": "",
        "status": if cancelled { "cancelled" } else { "done" },
        "done": true,
        "found": found,
        "not_found": not_found,
        "skipped": skipped,
        "errors": errors,
        "cancelled": cancelled,
    }));

    state
        .civitai_scan_cancel
        .store(false, std::sync::atomic::Ordering::Relaxed);

    CivitaiBulkScanSummary {
        total,
        found,
        not_found,
        skipped,
        errors,
        cancelled,
    }
}

/// Hash-scan every local model file in the supported categories against the
/// CivitAI API and cache the result in a `.civitai.info` sidecar file.
/// Emits `comfyui:civitai_scan` events with shape
/// `{ current, total, name, status, done }`.
/// `status` is one of `"hashing"`, `"found"`, `"not_found"`, `"skipped"`,
/// `"error"`, `"done"`, or `"cancelled"`.  The final event also carries
/// `found`, `not_found`, `skipped`, `errors`, and `cancelled` summary counts.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn civitai_bulk_scan(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    force: bool,
) -> Result<CivitaiBulkScanSummary, AppError> {
    let emit = move |payload: serde_json::Value| {
        let _ = app.emit("comfyui:civitai_scan", payload);
    };
    Ok(civitai_bulk_scan_core(&state, force, emit).await)
}

/// Cancel an in-progress `civitai_bulk_scan`.  Safe to call at any time.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn civitai_bulk_scan_cancel(state: State<'_, Arc<AppState>>) -> Result<(), AppError> {
    state
        .civitai_scan_cancel
        .store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}
// --------------------------------------------------------------------------
// Tests for queue reorder computation (pure logic, no async)
// --------------------------------------------------------------------------
#[cfg(test)]
mod queue_reorder_tests {
    use crate::state::{HeldPrompt, PromptQueue};
    use std::sync::Arc;
    use tokio::sync::{Mutex, Notify};

    /// Push a HeldPrompt into both the `held` Vec and `queue` Vec so that
    /// `reorder_held_prompt` can find it in both places.
    fn push_held(pq: &PromptQueue, id: &str, username: Option<String>) {
        let hp = HeldPrompt {
            workflow: serde_json::Value::Null,
            username: username.clone(),
            placeholder_id: id.to_string(),
            target_worker: None,
            submitted: Arc::new(Notify::new()),
            result: Arc::new(Mutex::new(None)),
        };
        pq.held.lock().unwrap().push(hp);
        pq.queue.write().unwrap().push((id.to_string(), username));
    }

    /// Build a PromptQueue pre-populated with the given IDs for a single user
    /// ("alice"). Returns the queue and the username Option.
    fn build_queue(ids: &[&str]) -> (PromptQueue, Option<String>) {
        let pq = PromptQueue::new();
        let user = Some("alice".to_string());
        for id in ids {
            push_held(&pq, id, user.clone());
        }
        (pq, user)
    }

    /// Extract the current order of all user prompts from the display queue Vec.
    fn user_queue_order(pq: &PromptQueue, username: &Option<String>) -> Vec<String> {
        let queue = pq.queue.read().unwrap();
        queue
            .iter()
            .filter(|(_, owner)| owner == username)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Extract the current order of all user prompts from the held Vec.
    fn user_held_order(pq: &PromptQueue, username: &Option<String>) -> Vec<String> {
        let held = pq.held.lock().unwrap();
        held.iter()
            .filter(|hp| hp.username == *username)
            .map(|hp| hp.placeholder_id.clone())
            .collect()
    }

    #[test]
    fn reorder_held_move_to_front() {
        let (pq, user) = build_queue(&["p1", "p2", "p3"]);
        let moved = pq.reorder_held_prompt("p3", 0, &user);
        assert!(moved, "should find p3 in held");
        assert_eq!(user_held_order(&pq, &user), vec!["p3", "p1", "p2"]);
        assert_eq!(user_queue_order(&pq, &user), vec!["p3", "p1", "p2"]);
    }

    #[test]
    fn reorder_held_move_up() {
        let (pq, user) = build_queue(&["p1", "p2", "p3"]);
        let moved = pq.reorder_held_prompt("p3", 1, &user);
        assert!(moved);
        assert_eq!(user_held_order(&pq, &user), vec!["p1", "p3", "p2"]);
        assert_eq!(user_queue_order(&pq, &user), vec!["p1", "p3", "p2"]);
    }

    #[test]
    fn reorder_held_move_down() {
        let (pq, user) = build_queue(&["p1", "p2", "p3"]);
        let moved = pq.reorder_held_prompt("p1", 1, &user);
        assert!(moved);
        assert_eq!(user_held_order(&pq, &user), vec!["p2", "p1", "p3"]);
        assert_eq!(user_queue_order(&pq, &user), vec!["p2", "p1", "p3"]);
    }

    #[test]
    fn reorder_held_move_to_back() {
        let (pq, user) = build_queue(&["p1", "p2", "p3"]);
        let moved = pq.reorder_held_prompt("p1", 99, &user);
        assert!(moved);
        assert_eq!(user_held_order(&pq, &user), vec!["p2", "p3", "p1"]);
        assert_eq!(user_queue_order(&pq, &user), vec!["p2", "p3", "p1"]);
    }

    #[test]
    fn reorder_held_no_op_same_position() {
        let (pq, user) = build_queue(&["p1", "p2", "p3"]);
        let moved = pq.reorder_held_prompt("p2", 1, &user);
        assert!(moved);
        assert_eq!(
            user_held_order(&pq, &user),
            vec!["p1", "p2", "p3"],
            "no-op should leave order unchanged"
        );
    }

    #[test]
    fn reorder_held_unknown_id_returns_false() {
        let (pq, user) = build_queue(&["p1", "p2"]);
        let moved = pq.reorder_held_prompt("p99", 0, &user);
        assert!(!moved, "unknown id must return false");
    }

    #[test]
    fn reorder_held_multi_user_only_moves_own_items() {
        let pq = PromptQueue::new();
        let alice = Some("alice".to_string());
        let bob = Some("bob".to_string());
        push_held(&pq, "a1", alice.clone());
        push_held(&pq, "b1", bob.clone());
        push_held(&pq, "a2", alice.clone());
        push_held(&pq, "b2", bob.clone());
        push_held(&pq, "a3", alice.clone());

        // Move alice's a3 to front — must not disturb bob's items.
        let moved = pq.reorder_held_prompt("a3", 0, &alice);
        assert!(moved);

        assert_eq!(user_held_order(&pq, &alice), vec!["a3", "a1", "a2"]);
        assert_eq!(user_queue_order(&pq, &alice), vec!["a3", "a1", "a2"]);
        assert_eq!(user_held_order(&pq, &bob), vec!["b1", "b2"]);
        assert_eq!(user_queue_order(&pq, &bob), vec!["b1", "b2"]);
    }

    #[test]
    fn real_id_for_placeholder_returns_correct_real_id() {
        let pq = PromptQueue::new();
        push_held(&pq, "placeholder-1", Some("alice".to_string()));
        pq.bind_alias("placeholder-1", "comfy-real-123");
        let found = pq.real_id_for_placeholder("placeholder-1");
        assert_eq!(found, Some("comfy-real-123".to_string()));
    }

    #[test]
    fn real_id_for_placeholder_returns_none_when_unbound() {
        let pq = PromptQueue::new();
        push_held(&pq, "placeholder-1", Some("alice".to_string()));
        let found = pq.real_id_for_placeholder("placeholder-1");
        assert_eq!(found, None);
    }
}

/// Recent log lines for the live terminal log panel.
///
/// `source` selects the buffer: `"comfyui"` tails the ComfyUI stdout/stderr log
/// file(s) the child process writes to, `"app"` returns the Rust ring buffer
/// that `log_buffer` fills (the same lines the diagnostics export embeds).
/// Unknown sources yield an empty list rather than an error so a stale
/// frontend cannot break the poll loop.
#[cfg(any(feature = "desktop", feature = "server"))]
pub async fn get_logs_internal(
    state: &AppState,
    source: &str,
    lines: Option<usize>,
) -> Vec<String> {
    const DEFAULT_LINES: usize = 500;
    let want = lines.unwrap_or(DEFAULT_LINES).clamp(1, 2000);
    match source {
        "comfyui" => {
            let legacy_running = state.comfyui_process.lock().await.is_some();
            let worker_logs: Vec<(u32, String, std::path::PathBuf)> = state
                .gpu_manager
                .workers_snapshot()
                .into_iter()
                .filter(|w| !w.is_remote())
                .filter_map(|w| {
                    let path = crate::comfyui::process::comfyui_stderr_log_path(Some(w.id))?;
                    if path.is_file() {
                        Some((w.id, w.label(), path))
                    } else {
                        None
                    }
                })
                .collect();

            tokio::task::spawn_blocking(move || {
                let legacy_path = crate::comfyui::process::comfyui_stderr_log_path(None);
                let use_legacy = legacy_running
                    || worker_logs.is_empty()
                    || legacy_path
                        .as_ref()
                        .and_then(|lp| lp.metadata().ok()?.modified().ok())
                        .is_some_and(|legacy_mtime| {
                            worker_logs.iter().all(|(_, _, wp)| {
                                wp.metadata()
                                    .ok()
                                    .and_then(|m| m.modified().ok())
                                    .is_some_and(|worker_mtime| legacy_mtime > worker_mtime)
                            })
                        });

                if use_legacy {
                    return crate::comfyui::process::read_comfyui_log_tail(want)
                        .map(|text| text.lines().map(str::to_string).collect())
                        .unwrap_or_default();
                }
                if worker_logs.len() == 1 {
                    return crate::comfyui::process::read_log_tail_from_path(
                        &worker_logs[0].2,
                        want,
                    )
                    .map(|text| text.lines().map(str::to_string).collect())
                    .unwrap_or_default();
                }
                let per_worker = (want / worker_logs.len()).max(50);
                let mut combined = Vec::new();
                for (wid, label, path) in worker_logs {
                    if let Some(text) =
                        crate::comfyui::process::read_log_tail_from_path(&path, per_worker)
                    {
                        if !combined.is_empty() {
                            combined.push(String::new());
                        }
                        combined.push(format!("=== Worker {} ({}) ===", wid, label));
                        combined.extend(text.lines().map(str::to_string));
                    }
                }
                let start = combined.len().saturating_sub(want);
                combined[start..].to_vec()
            })
            .await
            .unwrap_or_default()
        }
        "app" => {
            let all = crate::log_buffer::snapshot_rust();
            let start = all.len().saturating_sub(want);
            all[start..].to_vec()
        }
        _ => Vec::new(),
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_logs(
    state: tauri::State<'_, Arc<AppState>>,
    source: String,
    lines: Option<usize>,
) -> Result<Vec<String>, AppError> {
    Ok(get_logs_internal(&state, &source, lines).await)
}

#[cfg(test)]
mod lan_command_hardening_tests {
    use super::*;

    #[test]
    fn animadex_proxy_stays_under_the_characters_api() {
        let ok = animadex_proxy_url("api/characters/search?q=miku&page=2", None).unwrap();
        assert_eq!(
            ok.as_str(),
            "https://animadex.net/api/characters/search?q=miku&page=2"
        );
        let with_query = animadex_proxy_url("/api/characters/facets", Some("lang=en")).unwrap();
        assert_eq!(
            with_query.as_str(),
            "https://animadex.net/api/characters/facets?lang=en"
        );
        for bad in [
            "api/characters/../../x",
            "api/characters/../admin",
            "api/characters/./../../x",
            "api/characters/%2e%2e/%2E%2E/x",
            "api/characters/.%2e/x",
            "api/characters/..%2fx",
            "api/characters\\..\\..\\x",
            "api/characters/x#frag",
            "api/other/",
            "api/characters",
            "//evil.example/api/characters/",
        ] {
            assert!(animadex_proxy_url(bad, None).is_none(), "{bad}");
        }
    }

    #[test]
    fn civitai_hashes_must_be_short_hex() {
        for ok in [
            "abcdef12",
            "ABCDEF1234",
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        ] {
            assert!(is_valid_civitai_hash(ok), "{ok}");
        }
        let too_long = "a".repeat(65);
        for bad in [
            "",
            "abc1234",
            "abcdefgh",
            "abcdef12/../../models",
            "abcdef12?x=1",
            too_long.as_str(),
        ] {
            assert!(!is_valid_civitai_hash(bad), "{bad}");
        }
    }

    #[test]
    fn civitai_key_falls_back_to_the_configured_one() {
        let s = |v: &str| Some(v.to_string());
        assert_eq!(effective_civitai_key(s("client"), s("host")), s("client"));
        assert_eq!(effective_civitai_key(None, s("host")), s("host"));
        assert_eq!(effective_civitai_key(s("  "), s("host")), s("host"));
        assert_eq!(effective_civitai_key(None, s(" ")), None);
        assert_eq!(effective_civitai_key(None, None), None);
        // The owner's Model Hub holds the stored `env:NAME` and sends it
        // back; it must fall through to the resolved configured key, and a
        // client can never make the server read a variable of its choosing.
        assert_eq!(
            effective_civitai_key(s("env:CIVITAI_TOKEN"), s("host")),
            s("host")
        );
        assert_eq!(effective_civitai_key(s("env:HOME"), None), None);
    }

    #[test]
    fn image_cache_evicts_expired_then_oldest_entries() {
        let ttl = 100;
        // (key, size, age)
        let entries = vec![
            ("expired", 1, 150),
            ("old", 10, 90),
            ("mid", 10, 50),
            ("new", 10, 1),
        ];
        let mut evicted = image_cache_evictions(entries.clone(), 10, 1_000, ttl);
        evicted.sort();
        assert_eq!(evicted, ["expired"]);

        let mut evicted = image_cache_evictions(entries.clone(), 2, 1_000, ttl);
        evicted.sort();
        assert_eq!(evicted, ["expired", "old"]);

        let mut evicted = image_cache_evictions(entries, 10, 15, ttl);
        evicted.sort();
        assert_eq!(evicted, ["expired", "mid", "old"]);

        assert!(image_cache_evictions(Vec::<(&str, u64, u64)>::new(), 1, 1, ttl).is_empty());
    }

    #[test]
    fn sidecar_thumbnails_only_target_existing_model_files() {
        let dir = std::env::temp_dir().join(format!("mooshie-sidecar-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let model = dir.join("model.safetensors");
        let image = dir.join("foo.png");
        let text = dir.join("notes.txt");
        for path in [&model, &image, &text] {
            std::fs::write(path, b"x").unwrap();
        }
        std::fs::create_dir_all(dir.join("folder.safetensors")).unwrap();

        assert!(is_model_sidecar_target(&model));
        assert!(!is_model_sidecar_target(&image));
        assert!(!is_model_sidecar_target(&text));
        assert!(!is_model_sidecar_target(&dir.join("folder.safetensors")));
        assert!(!is_model_sidecar_target(&dir.join("missing.ckpt")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod model_kind_tests {
    use super::*;

    // Tensor names sampled from real files (up to six per tensor group), so the
    // signatures are tested against actual layouts rather than invented keys.
    const FIXTURES: &[(&str, Option<&str>, &str)] = &[
        // Comfy-Org/z_image_turbo qwen_3_4b (Flux 2 Klein / Z-Image encoder)
        (
            "te_qwen3_4b",
            Some("text_encoder"),
            r#"
model.embed_tokens.weight
model.layers.0.input_layernorm.weight
model.layers.0.mlp.down_proj.weight
model.layers.0.mlp.gate_proj.weight
model.layers.0.mlp.up_proj.weight
model.layers.0.post_attention_layernorm.weight
model.layers.0.self_attn.k_norm.weight
model.layers.1.input_layernorm.weight
model.layers.1.mlp.down_proj.weight
model.layers.1.mlp.gate_proj.weight
model.layers.1.mlp.up_proj.weight
model.layers.1.post_attention_layernorm.weight
model.layers.1.self_attn.k_norm.weight
model.layers.10.input_layernorm.weight
model.layers.10.mlp.down_proj.weight
model.layers.10.mlp.gate_proj.weight
model.layers.10.mlp.up_proj.weight
model.layers.10.post_attention_layernorm.weight
model.layers.10.self_attn.k_norm.weight
model.layers.11.input_layernorm.weight
model.layers.11.mlp.down_proj.weight
model.layers.11.mlp.gate_proj.weight
model.layers.11.mlp.up_proj.weight
model.layers.11.post_attention_layernorm.weight
model.layers.11.self_attn.k_norm.weight
model.layers.12.input_layernorm.weight
model.layers.12.mlp.down_proj.weight
model.layers.12.mlp.gate_proj.weight
model.layers.12.mlp.up_proj.weight
model.layers.12.post_attention_layernorm.weight
model.layers.12.self_attn.k_norm.weight
model.layers.13.input_layernorm.weight
model.layers.13.mlp.down_proj.weight
model.layers.13.mlp.gate_proj.weight
model.layers.13.mlp.up_proj.weight
model.layers.13.post_attention_layernorm.weight
model.layers.13.self_attn.k_norm.weight
model.layers.14.input_layernorm.weight
model.layers.14.mlp.down_proj.weight
model.layers.14.mlp.gate_proj.weight
model.layers.14.mlp.up_proj.weight
model.layers.14.post_attention_layernorm.weight
model.layers.14.self_attn.k_norm.weight
model.layers.15.input_layernorm.weight
model.layers.15.mlp.down_proj.weight
model.layers.15.mlp.gate_proj.weight
model.layers.15.mlp.up_proj.weight
model.layers.15.post_attention_layernorm.weight
model.layers.15.self_attn.k_norm.weight
model.layers.16.input_layernorm.weight
model.layers.16.mlp.down_proj.weight
model.layers.16.mlp.gate_proj.weight
model.layers.16.mlp.up_proj.weight
model.layers.16.post_attention_layernorm.weight
model.layers.16.self_attn.k_norm.weight
model.layers.17.input_layernorm.weight
model.layers.17.mlp.down_proj.weight
model.layers.17.mlp.gate_proj.weight
model.layers.17.mlp.up_proj.weight
model.layers.17.post_attention_layernorm.weight
model.layers.17.self_attn.k_norm.weight
model.layers.18.input_layernorm.weight
model.layers.18.mlp.down_proj.weight
model.layers.18.mlp.gate_proj.weight
model.layers.18.mlp.up_proj.weight
model.layers.18.post_attention_layernorm.weight
model.layers.18.self_attn.k_norm.weight
"#,
        ),
        // Comfy-Org/Krea-2 qwen3vl_4b_fp8_scaled
        (
            "te_qwen3vl_4b",
            Some("text_encoder"),
            r#"
model.embed_tokens.weight
model.layers.0.input_layernorm.weight
model.layers.0.mlp.down_proj.comfy_quant
model.layers.0.mlp.down_proj.weight
model.layers.0.mlp.down_proj.weight_scale
model.layers.0.mlp.gate_proj.comfy_quant
model.layers.0.mlp.gate_proj.weight
model.layers.1.input_layernorm.weight
model.layers.1.mlp.down_proj.comfy_quant
model.layers.1.mlp.down_proj.weight
model.layers.1.mlp.down_proj.weight_scale
model.layers.1.mlp.gate_proj.comfy_quant
model.layers.1.mlp.gate_proj.weight
model.layers.10.input_layernorm.weight
model.layers.10.mlp.down_proj.comfy_quant
model.layers.10.mlp.down_proj.weight
model.layers.10.mlp.down_proj.weight_scale
model.layers.10.mlp.gate_proj.comfy_quant
model.layers.10.mlp.gate_proj.weight
model.layers.11.input_layernorm.weight
model.layers.11.mlp.down_proj.comfy_quant
model.layers.11.mlp.down_proj.weight
model.layers.11.mlp.down_proj.weight_scale
model.layers.11.mlp.gate_proj.comfy_quant
model.layers.11.mlp.gate_proj.weight
model.layers.12.input_layernorm.weight
model.layers.12.mlp.down_proj.comfy_quant
model.layers.12.mlp.down_proj.weight
model.layers.12.mlp.down_proj.weight_scale
model.layers.12.mlp.gate_proj.comfy_quant
model.layers.12.mlp.gate_proj.weight
model.layers.13.input_layernorm.weight
model.layers.13.mlp.down_proj.comfy_quant
model.layers.13.mlp.down_proj.weight
model.layers.13.mlp.down_proj.weight_scale
model.layers.13.mlp.gate_proj.comfy_quant
model.layers.13.mlp.gate_proj.weight
model.layers.14.input_layernorm.weight
model.layers.14.mlp.down_proj.comfy_quant
model.layers.14.mlp.down_proj.weight
model.layers.14.mlp.down_proj.weight_scale
model.layers.14.mlp.gate_proj.comfy_quant
model.layers.14.mlp.gate_proj.weight
model.layers.15.input_layernorm.weight
model.layers.15.mlp.down_proj.comfy_quant
model.layers.15.mlp.down_proj.weight
model.layers.15.mlp.down_proj.weight_scale
model.layers.15.mlp.gate_proj.comfy_quant
model.layers.15.mlp.gate_proj.weight
model.layers.16.input_layernorm.weight
model.layers.16.mlp.down_proj.comfy_quant
model.layers.16.mlp.down_proj.weight
model.layers.16.mlp.down_proj.weight_scale
model.layers.16.mlp.gate_proj.comfy_quant
model.layers.16.mlp.gate_proj.weight
model.layers.17.input_layernorm.weight
model.layers.17.mlp.down_proj.comfy_quant
model.layers.17.mlp.down_proj.weight
model.layers.17.mlp.down_proj.weight_scale
model.layers.17.mlp.gate_proj.comfy_quant
model.layers.17.mlp.gate_proj.weight
model.layers.18.input_layernorm.weight
model.layers.18.mlp.down_proj.comfy_quant
model.layers.18.mlp.down_proj.weight
model.layers.18.mlp.down_proj.weight_scale
model.layers.18.mlp.gate_proj.comfy_quant
model.layers.18.mlp.gate_proj.weight
"#,
        ),
        // comfyanonymous/flux_text_encoders t5xxl_fp8_e4m3fn
        (
            "te_t5xxl",
            Some("text_encoder"),
            r#"
encoder.block.0.layer.0.SelfAttention.k.weight
encoder.block.0.layer.0.SelfAttention.o.weight
encoder.block.0.layer.0.SelfAttention.q.weight
encoder.block.0.layer.0.SelfAttention.relative_attention_bias.weight
encoder.block.0.layer.0.SelfAttention.v.weight
encoder.block.0.layer.0.layer_norm.weight
encoder.block.1.layer.0.SelfAttention.k.weight
encoder.block.1.layer.0.SelfAttention.o.weight
encoder.block.1.layer.0.SelfAttention.q.weight
encoder.block.1.layer.0.SelfAttention.v.weight
encoder.block.1.layer.0.layer_norm.weight
encoder.block.1.layer.1.DenseReluDense.wi_0.weight
encoder.block.10.layer.0.SelfAttention.k.weight
encoder.block.10.layer.0.SelfAttention.o.weight
encoder.block.10.layer.0.SelfAttention.q.weight
encoder.block.10.layer.0.SelfAttention.v.weight
encoder.block.10.layer.0.layer_norm.weight
encoder.block.10.layer.1.DenseReluDense.wi_0.weight
encoder.block.11.layer.0.SelfAttention.k.weight
encoder.block.11.layer.0.SelfAttention.o.weight
encoder.block.11.layer.0.SelfAttention.q.weight
encoder.block.11.layer.0.SelfAttention.v.weight
encoder.block.11.layer.0.layer_norm.weight
encoder.block.11.layer.1.DenseReluDense.wi_0.weight
encoder.block.12.layer.0.SelfAttention.k.weight
encoder.block.12.layer.0.SelfAttention.o.weight
encoder.block.12.layer.0.SelfAttention.q.weight
encoder.block.12.layer.0.SelfAttention.v.weight
encoder.block.12.layer.0.layer_norm.weight
encoder.block.12.layer.1.DenseReluDense.wi_0.weight
encoder.block.13.layer.0.SelfAttention.k.weight
encoder.block.13.layer.0.SelfAttention.o.weight
encoder.block.13.layer.0.SelfAttention.q.weight
encoder.block.13.layer.0.SelfAttention.v.weight
encoder.block.13.layer.0.layer_norm.weight
encoder.block.13.layer.1.DenseReluDense.wi_0.weight
encoder.block.14.layer.0.SelfAttention.k.weight
encoder.block.14.layer.0.SelfAttention.o.weight
encoder.block.14.layer.0.SelfAttention.q.weight
encoder.block.14.layer.0.SelfAttention.v.weight
encoder.block.14.layer.0.layer_norm.weight
encoder.block.14.layer.1.DenseReluDense.wi_0.weight
encoder.block.15.layer.0.SelfAttention.k.weight
encoder.block.15.layer.0.SelfAttention.o.weight
encoder.block.15.layer.0.SelfAttention.q.weight
encoder.block.15.layer.0.SelfAttention.v.weight
encoder.block.15.layer.0.layer_norm.weight
encoder.block.15.layer.1.DenseReluDense.wi_0.weight
encoder.block.16.layer.0.SelfAttention.k.weight
encoder.block.16.layer.0.SelfAttention.o.weight
encoder.block.16.layer.0.SelfAttention.q.weight
encoder.block.16.layer.0.SelfAttention.v.weight
encoder.block.16.layer.0.layer_norm.weight
encoder.block.16.layer.1.DenseReluDense.wi_0.weight
encoder.block.17.layer.0.SelfAttention.k.weight
encoder.block.17.layer.0.SelfAttention.o.weight
encoder.block.17.layer.0.SelfAttention.q.weight
encoder.block.17.layer.0.SelfAttention.v.weight
encoder.block.17.layer.0.layer_norm.weight
encoder.block.17.layer.1.DenseReluDense.wi_0.weight
encoder.block.18.layer.0.SelfAttention.k.weight
encoder.block.18.layer.0.SelfAttention.o.weight
encoder.block.18.layer.0.SelfAttention.q.weight
encoder.block.18.layer.0.SelfAttention.v.weight
encoder.block.18.layer.0.layer_norm.weight
encoder.block.18.layer.1.DenseReluDense.wi_0.weight
encoder.block.19.layer.0.SelfAttention.k.weight
encoder.block.19.layer.0.SelfAttention.o.weight
encoder.block.19.layer.0.SelfAttention.q.weight
encoder.block.19.layer.0.SelfAttention.v.weight
encoder.block.19.layer.0.layer_norm.weight
encoder.block.19.layer.1.DenseReluDense.wi_0.weight
shared.weight
"#,
        ),
        // comfyanonymous/flux_text_encoders clip_l
        (
            "te_clip_l",
            Some("text_encoder"),
            r#"
text_model.embeddings.position_embedding.weight
text_model.embeddings.token_embedding.weight
text_model.encoder.layers.0.layer_norm1.bias
text_model.encoder.layers.0.layer_norm1.weight
text_model.encoder.layers.0.layer_norm2.bias
text_model.encoder.layers.0.layer_norm2.weight
text_model.encoder.layers.0.mlp.fc1.bias
text_model.encoder.layers.0.mlp.fc1.weight
text_model.final_layer_norm.bias
text_model.final_layer_norm.weight
"#,
        ),
        // Comfy-Org/Krea-2 qwen_image_vae
        (
            "vae_qwen_image",
            Some("vae"),
            r#"
conv1.bias
conv1.weight
conv2.bias
conv2.weight
decoder.conv1.bias
decoder.conv1.weight
decoder.head.0.gamma
decoder.head.2.bias
decoder.head.2.weight
decoder.middle.0.residual.0.gamma
decoder.middle.0.residual.2.bias
decoder.middle.0.residual.2.weight
decoder.middle.0.residual.3.gamma
decoder.middle.0.residual.6.bias
decoder.middle.0.residual.6.weight
decoder.middle.1.norm.gamma
decoder.middle.1.proj.bias
decoder.middle.1.proj.weight
decoder.middle.1.to_qkv.bias
decoder.middle.1.to_qkv.weight
decoder.middle.2.residual.0.gamma
decoder.middle.2.residual.2.bias
decoder.middle.2.residual.2.weight
decoder.middle.2.residual.3.gamma
decoder.middle.2.residual.6.bias
decoder.middle.2.residual.6.weight
decoder.upsamples.0.residual.0.gamma
decoder.upsamples.0.residual.2.bias
decoder.upsamples.0.residual.2.weight
decoder.upsamples.0.residual.3.gamma
decoder.upsamples.0.residual.6.bias
decoder.upsamples.0.residual.6.weight
"#,
        ),
        // Comfy-Org/z_image_turbo ae (Flux VAE)
        (
            "vae_flux_ae",
            Some("vae"),
            r#"
decoder.conv_in.bias
decoder.conv_in.weight
decoder.conv_out.bias
decoder.conv_out.weight
decoder.mid.attn_1.k.bias
decoder.mid.attn_1.k.weight
decoder.mid.attn_1.norm.bias
decoder.mid.attn_1.norm.weight
decoder.mid.attn_1.proj_out.bias
decoder.mid.attn_1.proj_out.weight
decoder.mid.block_1.conv1.bias
decoder.mid.block_1.conv1.weight
decoder.mid.block_1.conv2.bias
decoder.mid.block_1.conv2.weight
decoder.mid.block_1.norm1.bias
decoder.mid.block_1.norm1.weight
decoder.mid.block_2.conv1.bias
decoder.mid.block_2.conv1.weight
decoder.mid.block_2.conv2.bias
decoder.mid.block_2.conv2.weight
decoder.mid.block_2.norm1.bias
decoder.mid.block_2.norm1.weight
decoder.norm_out.bias
decoder.norm_out.weight
decoder.up.0.block.0.conv1.bias
decoder.up.0.block.0.conv1.weight
decoder.up.0.block.0.conv2.bias
decoder.up.0.block.0.conv2.weight
decoder.up.0.block.0.nin_shortcut.bias
decoder.up.0.block.0.nin_shortcut.weight
decoder.up.1.block.0.conv1.bias
decoder.up.1.block.0.conv1.weight
decoder.up.1.block.0.conv2.bias
decoder.up.1.block.0.conv2.weight
decoder.up.1.block.0.nin_shortcut.bias
decoder.up.1.block.0.nin_shortcut.weight
decoder.up.2.block.0.conv1.bias
decoder.up.2.block.0.conv1.weight
decoder.up.2.block.0.conv2.bias
decoder.up.2.block.0.conv2.weight
decoder.up.2.block.0.norm1.bias
decoder.up.2.block.0.norm1.weight
"#,
        ),
        // stabilityai/sdxl-vae sdxl_vae
        (
            "vae_sdxl",
            Some("vae"),
            r#"
decoder.conv_in.bias
decoder.conv_in.weight
decoder.conv_out.bias
decoder.conv_out.weight
decoder.mid.attn_1.k.bias
decoder.mid.attn_1.k.weight
decoder.mid.attn_1.norm.bias
decoder.mid.attn_1.norm.weight
decoder.mid.attn_1.proj_out.bias
decoder.mid.attn_1.proj_out.weight
decoder.mid.block_1.conv1.bias
decoder.mid.block_1.conv1.weight
decoder.mid.block_1.conv2.bias
decoder.mid.block_1.conv2.weight
decoder.mid.block_1.norm1.bias
decoder.mid.block_1.norm1.weight
decoder.mid.block_2.conv1.bias
decoder.mid.block_2.conv1.weight
decoder.mid.block_2.conv2.bias
decoder.mid.block_2.conv2.weight
decoder.mid.block_2.norm1.bias
decoder.mid.block_2.norm1.weight
decoder.norm_out.bias
decoder.norm_out.weight
decoder.up.0.block.0.conv1.bias
decoder.up.0.block.0.conv1.weight
decoder.up.0.block.0.conv2.bias
decoder.up.0.block.0.conv2.weight
decoder.up.0.block.0.nin_shortcut.bias
decoder.up.0.block.0.nin_shortcut.weight
decoder.up.1.block.0.conv1.bias
decoder.up.1.block.0.conv1.weight
decoder.up.1.block.0.conv2.bias
decoder.up.1.block.0.conv2.weight
decoder.up.1.block.0.nin_shortcut.bias
decoder.up.1.block.0.nin_shortcut.weight
decoder.up.2.block.0.conv1.bias
decoder.up.2.block.0.conv1.weight
decoder.up.2.block.0.conv2.bias
decoder.up.2.block.0.conv2.weight
decoder.up.2.block.0.norm1.bias
decoder.up.2.block.0.norm1.weight
"#,
        ),
        // Comfy-Org/z_image_turbo z_image_turbo_bf16 (bare `layers.`)
        (
            "dm_z_image",
            None,
            r#"
cap_embedder.0.weight
cap_embedder.1.bias
cap_embedder.1.weight
cap_pad_token
context_refiner.0.attention.k_norm.weight
context_refiner.0.attention.out.weight
context_refiner.0.attention.q_norm.weight
context_refiner.0.attention.qkv.weight
context_refiner.0.attention_norm1.weight
context_refiner.0.attention_norm2.weight
context_refiner.0.feed_forward.w1.weight
context_refiner.0.feed_forward.w2.weight
context_refiner.0.feed_forward.w3.weight
context_refiner.0.ffn_norm1.weight
context_refiner.0.ffn_norm2.weight
context_refiner.1.attention.k_norm.weight
context_refiner.1.attention.out.weight
context_refiner.1.attention.q_norm.weight
context_refiner.1.attention.qkv.weight
context_refiner.1.attention_norm1.weight
"#,
        ),
        // Comfy-Org/Krea-2 krea2_turbo_fp8_scaled (`blocks.`/`txtfusion.`)
        (
            "dm_krea2",
            None,
            r#"
blocks.0.attn.gate.weight
blocks.0.attn.gate.weight_scale
blocks.0.attn.qknorm.knorm.scale
blocks.0.attn.qknorm.qnorm.scale
blocks.0.attn.wk.weight
blocks.0.attn.wk.weight_scale
blocks.0.mlp.down.weight
blocks.0.mlp.down.weight_scale
blocks.0.mlp.gate.weight
blocks.0.mlp.gate.weight_scale
blocks.0.mlp.up.weight
blocks.0.mlp.up.weight_scale
blocks.0.mod.lin
blocks.0.postnorm.scale
blocks.0.prenorm.scale
blocks.1.attn.gate.weight
blocks.1.attn.gate.weight_scale
blocks.1.attn.qknorm.knorm.scale
blocks.1.attn.qknorm.qnorm.scale
blocks.1.attn.wk.weight
blocks.1.attn.wk.weight_scale
blocks.1.mlp.down.weight
blocks.1.mlp.down.weight_scale
blocks.1.mlp.gate.weight
blocks.1.mlp.gate.weight_scale
blocks.1.mlp.up.weight
blocks.1.mlp.up.weight_scale
blocks.1.mod.lin
blocks.1.postnorm.scale
blocks.1.prenorm.scale
blocks.10.attn.gate.weight
blocks.10.attn.gate.weight_scale
blocks.10.attn.qknorm.knorm.scale
blocks.10.attn.qknorm.qnorm.scale
blocks.10.attn.wk.weight
blocks.10.attn.wk.weight_scale
blocks.10.mlp.down.weight
blocks.10.mlp.down.weight_scale
blocks.10.mlp.gate.weight
blocks.10.mlp.gate.weight_scale
blocks.10.mlp.up.weight
blocks.10.mlp.up.weight_scale
"#,
        ),
        // stabilityai sd_xl_base_1.0
        (
            "ckpt_sdxl",
            Some("checkpoint"),
            r#"
conditioner.embedders.0.transformer.text_model.embeddings.position_embedding.weight
conditioner.embedders.0.transformer.text_model.embeddings.position_ids
conditioner.embedders.0.transformer.text_model.embeddings.token_embedding.weight
conditioner.embedders.0.transformer.text_model.encoder.layers.0.layer_norm1.bias
conditioner.embedders.0.transformer.text_model.encoder.layers.0.layer_norm1.weight
conditioner.embedders.0.transformer.text_model.encoder.layers.0.layer_norm2.bias
conditioner.embedders.1.model.ln_final.bias
conditioner.embedders.1.model.ln_final.weight
conditioner.embedders.1.model.logit_scale
conditioner.embedders.1.model.positional_embedding
conditioner.embedders.1.model.text_projection
conditioner.embedders.1.model.token_embedding.weight
first_stage_model.decoder.conv_in.bias
first_stage_model.decoder.conv_in.weight
first_stage_model.decoder.conv_out.bias
first_stage_model.decoder.conv_out.weight
first_stage_model.decoder.mid.attn_1.k.bias
first_stage_model.decoder.mid.attn_1.k.weight
first_stage_model.decoder.mid.attn_1.norm.bias
first_stage_model.decoder.mid.attn_1.norm.weight
first_stage_model.decoder.mid.attn_1.proj_out.bias
first_stage_model.decoder.mid.attn_1.proj_out.weight
first_stage_model.decoder.norm_out.bias
first_stage_model.decoder.norm_out.weight
first_stage_model.decoder.up.0.block.0.conv1.bias
first_stage_model.decoder.up.0.block.0.conv1.weight
first_stage_model.decoder.up.0.block.0.conv2.bias
first_stage_model.decoder.up.0.block.0.conv2.weight
first_stage_model.decoder.up.0.block.0.nin_shortcut.bias
first_stage_model.decoder.up.0.block.0.nin_shortcut.weight
first_stage_model.encoder.conv_in.bias
first_stage_model.encoder.conv_in.weight
first_stage_model.encoder.conv_out.bias
first_stage_model.encoder.conv_out.weight
first_stage_model.encoder.down.0.block.0.conv1.bias
first_stage_model.encoder.down.0.block.0.conv1.weight
first_stage_model.encoder.down.0.block.0.conv2.bias
first_stage_model.encoder.down.0.block.0.conv2.weight
first_stage_model.encoder.down.0.block.0.norm1.bias
first_stage_model.encoder.down.0.block.0.norm1.weight
first_stage_model.encoder.mid.attn_1.k.bias
first_stage_model.encoder.mid.attn_1.k.weight
first_stage_model.encoder.mid.attn_1.norm.bias
first_stage_model.encoder.mid.attn_1.norm.weight
first_stage_model.encoder.mid.attn_1.proj_out.bias
first_stage_model.encoder.mid.attn_1.proj_out.weight
first_stage_model.encoder.norm_out.bias
first_stage_model.encoder.norm_out.weight
"#,
        ),
    ];

    #[test]
    fn real_files_classify_by_their_tensor_names() {
        for (name, expected, keys) in FIXTURES {
            let names: Vec<&str> = keys.lines().filter(|l| !l.is_empty()).collect();
            assert_eq!(infer_model_kind_from_key_names(&names), *expected, "{name}");
        }
    }

    /// All-in-one Anima checkpoint as ComfyUI's checkpoint save writes it: the
    /// DiT under `model.diffusion_model.`, the Qwen3-0.6B encoder under the
    /// text-encoder prefix and the Qwen-Image VAE under `first_stage_model.`.
    /// CivitAI fine-tunes such as ColdMilk Anima ship this way (issue 957).
    fn anima_all_in_one_keys(text_encoder_prefix: &str) -> Vec<String> {
        let mut names = Vec::new();
        for i in 0..8 {
            names.push(format!(
                "model.diffusion_model.blocks.{i}.mlp.layer1.weight"
            ));
            names.push(format!(
                "model.diffusion_model.llm_adapter.blocks.{i}.cross_attn.k_proj.weight"
            ));
            names.push(format!(
                "{text_encoder_prefix}qwen3_06b.transformer.model.layers.{i}.mlp.up_proj.weight"
            ));
            names.push(format!(
                "first_stage_model.decoder.upsamples.{i}.residual.0.gamma"
            ));
        }
        names.push(format!(
            "{text_encoder_prefix}qwen3_06b.transformer.model.embed_tokens.weight"
        ));
        names
    }

    #[test]
    fn anima_all_in_one_checkpoint_is_anima_and_a_full_checkpoint() {
        for prefix in ["cond_stage_model.", "text_encoders."] {
            let names = anima_all_in_one_keys(prefix);
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            assert_eq!(
                infer_architecture_from_key_names(&refs).as_deref(),
                Some("anima"),
                "{prefix}"
            );
            assert_eq!(
                infer_model_kind_from_key_names(&refs),
                Some("checkpoint"),
                "{prefix}"
            );
        }
    }

    #[test]
    fn anima_variants_with_model_nested_or_mixed_prefixes_are_detected() {
        let model_prefixed: Vec<String> = (0..8)
            .flat_map(|i| {
                [
                    format!("model.blocks.{i}.mlp.layer1.weight"),
                    format!("model.llm_adapter.blocks.{i}.cross_attn.k_proj.weight"),
                ]
            })
            .collect();
        let nested_prefixed: Vec<String> = (0..8)
            .flat_map(|i| {
                [
                    format!("model.diffusion_model.net.blocks.{i}.mlp.layer1.weight"),
                    format!(
                        "model.diffusion_model.net.llm_adapter.blocks.{i}.cross_attn.k_proj.weight"
                    ),
                ]
            })
            .collect();
        let mixed_prefixed: Vec<String> = (0..8)
            .map(|i| format!("net.blocks.{i}.mlp.layer1.weight"))
            .chain(std::iter::once(
                "llm_adapter.blocks.0.cross_attn.k_proj.weight".to_string(),
            ))
            .collect();

        for (label, keys) in [
            ("model.", &model_prefixed),
            ("model.diffusion_model.net.", &nested_prefixed),
            ("mixed net + root llm_adapter", &mixed_prefixed),
        ] {
            let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
            assert_eq!(
                infer_architecture_from_key_names(&refs).as_deref(),
                Some("anima"),
                "{label}"
            );
        }
        assert_eq!(gguf_arch_to_app_arch("anima"), Some("anima"));
    }

    /// Stability's own `sd3.5_large.safetensors`: the MMDiT under
    /// `model.diffusion_model.` and the VAE under `first_stage_model.`, with no
    /// text encoders. `CheckpointLoaderSimple` gives it a `None` CLIP.
    #[test]
    fn checkpoint_without_text_encoders_is_a_diffusion_model_with_baked_vae() {
        let mut names = Vec::new();
        for i in 0..8 {
            names.push(format!(
                "model.diffusion_model.joint_blocks.{i}.x_block.attn.qkv.weight"
            ));
            names.push(format!(
                "first_stage_model.decoder.up.{i}.block.0.conv1.weight"
            ));
        }
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        assert!(has_vae_but_no_text_encoders(&refs));
        assert_eq!(
            infer_model_kind_from_key_names(&refs),
            Some("diffusion_model")
        );

        // The same file with its encoders baked in stays a full checkpoint.
        for i in 0..8 {
            names.push(format!(
                "text_encoders.clip_l.transformer.text_model.encoder.layers.{i}.mlp.fc1.weight"
            ));
        }
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        assert!(!has_vae_but_no_text_encoders(&refs));
        assert_eq!(infer_model_kind_from_key_names(&refs), Some("checkpoint"));
    }

    #[test]
    fn model_layers_alone_is_not_an_llm() {
        // Without the token-embedding table, `model.layers.` is too generic.
        let names: Vec<String> = (0..8).map(|i| format!("model.layers.{i}.weight")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(infer_model_kind_from_key_names(&refs), None);
    }

    #[test]
    fn gguf_text_models_are_told_apart_from_diffusion_ggufs() {
        // llama.cpp text model (e.g. a Qwen3-4B Flux 2 Klein encoder GGUF).
        assert!(gguf_is_text_model(Some("qwen3"), &["blk.0.attn_q.weight"]));
        assert!(gguf_is_text_model(
            None,
            &["token_embd.weight", "blk.0.attn_q.weight"]
        ));
        assert!(gguf_is_text_model(Some("T5Encoder"), &[]));
        // Image GGUFs, including sd.cpp "pig" files and unknown architectures.
        assert!(!gguf_is_text_model(
            Some("krea2"),
            &["blocks.0.attn.wq.weight"]
        ));
        assert!(!gguf_is_text_model(Some("pig"), &["first.weight"]));
        assert!(!gguf_is_text_model(
            Some("some_future_dit"),
            &["blocks.0.weight"]
        ));
    }
}

#[cfg(test)]
mod h3_video_lora_tests {
    use super::*;

    /// Keys of an ai-toolkit MiniMax H3 LoRA (the 360 Orbit and Anti-Burn LoRAs
    /// look like this), trimmed to a few blocks.
    fn h3_lora_keys() -> Vec<String> {
        let mut keys = Vec::new();
        for block in [
            "blocks.0",
            "blocks.1",
            "token_refiner.blocks.0",
            "token_refiner.blocks.1",
        ] {
            for layer in ["attn.qkv_proj", "attn.out_proj", "mlp.fc1", "mlp.fc2"] {
                for ab in ["lora_A", "lora_B"] {
                    keys.push(format!("diffusion_model.{block}.{layer}.{ab}.weight"));
                }
            }
        }
        keys
    }

    fn write_safetensors(
        name: &str,
        keys: &[String],
        metadata: &[(&str, &str)],
    ) -> std::path::PathBuf {
        let mut header = serde_json::Map::new();
        for key in keys {
            header.insert(
                key.clone(),
                serde_json::json!({"dtype": "BF16", "shape": [16, 16], "data_offsets": [0, 0]}),
            );
        }
        if !metadata.is_empty() {
            let meta: serde_json::Map<String, Value> = metadata
                .iter()
                .map(|(k, v)| (k.to_string(), Value::String(v.to_string())))
                .collect();
            header.insert("__metadata__".into(), Value::Object(meta));
        }
        let json = serde_json::to_vec(&Value::Object(header)).unwrap();
        let dir = std::env::temp_dir().join(format!("mooshie-h3-lora-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let mut bytes = (json.len() as u64).to_le_bytes().to_vec();
        bytes.extend(json);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn civitai_and_trainer_base_models_name_minimax_h3() {
        assert_eq!(model_family_from_base_model("MiniMax H3"), "minimaxh3");
        assert_eq!(
            model_family_from_base_model("minimax_h3_ref2va"),
            "minimaxh3"
        );
        assert_eq!(
            model_family_from_base_model("minimax-h3-fl2va"),
            "minimaxh3"
        );
        assert_ne!(
            model_family_from_base_model("MiniMax H3 Image"),
            "minimaxh3"
        );
        assert_eq!(model_family_from_base_model("SDXL 1.0"), "sdxl");
    }

    #[test]
    fn h3_filenames_resolve_to_minimax_h3() {
        for name in [
            "minimax_h3_flf2v_lora_v1.safetensors",
            "camera_motion_h3_lora_v1_3000_pruned.safetensors",
            "H3_StereoDepth_FL2VA.safetensors",
            "h3-realism-people-t2v-i2v-r2v.safetensors",
            "h3_character_swap_v1.5.safetensors",
            "minimax_h3_fl2va_pruned_int8_convrot.safetensors",
        ] {
            assert_eq!(
                model_family_from_filename(name),
                Some("minimaxh3"),
                "{name}"
            );
        }
        for name in [
            "minimax_h3_image_pruned_bf16.safetensors",
            "h3image_style.safetensors",
            "flux3_klein_h300.safetensors",
            "pony_style_v3.safetensors",
        ] {
            assert_ne!(
                model_family_from_filename(name),
                Some("minimaxh3"),
                "{name}"
            );
        }
    }

    #[test]
    fn h3_lora_keys_are_not_read_as_sd15() {
        let keys = h3_lora_keys();
        let names: Vec<&str> = keys.iter().map(String::as_str).collect();
        assert_eq!(
            infer_architecture_from_key_names(&names).as_deref(),
            Some("minimax_h3")
        );
        assert_eq!(family_from_architecture("minimax_h3"), Some("minimaxh3"));
        assert_eq!(architecture_class("minimaxh3"), Some("minimax_h3"));
    }

    #[test]
    fn h3_dit_keys_tell_video_from_image() {
        let video = [
            "video_patch_proj.weight",
            "audio_patch_proj.weight",
            "blocks.0.attn.qkv_proj.weight",
        ];
        assert_eq!(
            infer_architecture_from_key_names(&video).as_deref(),
            Some("minimax_h3")
        );
        let image = ["video_patch_proj.weight", "blocks.0.attn.qkv_proj.weight"];
        assert_eq!(
            infer_architecture_from_key_names(&image).as_deref(),
            Some("minimax_h3_image")
        );
    }

    #[test]
    fn ideogram_keys_and_names_tell_46_from_legacy_4() {
        let base4 = ["embed_image_indicator.weight", "final_layer.linear.weight"];
        assert_eq!(
            infer_architecture_from_key_names(&base4).as_deref(),
            Some("ideogram4")
        );
        assert_eq!(family_from_architecture("ideogram4"), Some("ideogram4"));
        assert_eq!(architecture_class("ideogram4"), Some("ideogram4"));

        let v46 = [
            "embed_image_indicator.weight",
            "final_layer.linear.weight",
            "ref_latent_proj.weight",
        ];
        assert_eq!(
            infer_architecture_from_key_names(&v46).as_deref(),
            Some("ideogram46")
        );
        assert_eq!(family_from_architecture("ideogram46"), Some("ideogram46"));
        assert_eq!(architecture_class("ideogram46"), Some("ideogram46"));
        assert_eq!(
            model_family_from_filename("ideogram_4.6_int8_convrot.safetensors"),
            Some("ideogram46")
        );
        assert_eq!(
            model_family_from_filename("ideogram4_bf16.safetensors"),
            Some("ideogram4")
        );
    }

    #[test]
    fn lora_headers_decide_over_names() {
        let h3 = write_safetensors("plain_name.safetensors", &h3_lora_keys(), &[]);
        assert_eq!(safetensors_lora_is_h3_video(&h3), Some(true));

        let image = write_safetensors(
            "h3_named_image_lora.safetensors",
            &h3_lora_keys(),
            &[("ss_base_model_version", "minimax_h3_image")],
        );
        assert_eq!(safetensors_lora_is_h3_video(&image), Some(false));

        // A kohya SDXL LoRA carries no H3 keys: not H3, even with "h3" in its name.
        let sdxl_keys: Vec<String> = [
            "lora_unet_input_blocks_4_1_proj_in.lora_down.weight",
            "lora_unet_input_blocks_4_1_proj_in.lora_up.weight",
        ]
        .iter()
        .map(|k| k.to_string())
        .collect();
        let sdxl = write_safetensors("style_h3.safetensors", &sdxl_keys, &[]);
        assert_ne!(safetensors_lora_is_h3_video(&sdxl), Some(true));

        // Unrecognised keys fall back to the trainer's base-model tag.
        let tagged = write_safetensors(
            "tagged.safetensors",
            &["some.custom.layer.lora_A.weight".to_string()],
            &[("base_model", "minimax-h3-fl2va")],
        );
        assert_eq!(safetensors_lora_is_h3_video(&tagged), Some(true));
    }

    #[test]
    fn lora_classification_uses_the_loras_folder() {
        let dir = std::env::temp_dir().join(format!("mooshie-h3-classify-{}", std::process::id()));
        let loras = dir.join("models").join("loras");
        std::fs::create_dir_all(loras.join("video")).unwrap();
        let src = write_safetensors("orbit_src.safetensors", &h3_lora_keys(), &[]);
        std::fs::copy(&src, loras.join("video").join("orbit.safetensors")).unwrap();
        std::fs::write(loras.join("anime.safetensors"), b"not a safetensors file").unwrap();
        let root = dir.to_string_lossy().to_string();

        assert!(lora_is_h3_video(&root, None, "video/orbit.safetensors"));
        assert!(!lora_is_h3_video(&root, None, "anime.safetensors"));
        // Not on disk (a remote server's LoRA): the name decides.
        assert!(lora_is_h3_video(
            &root,
            None,
            "camera_motion_h3_lora.safetensors"
        ));
        assert!(!lora_is_h3_video(&root, None, "detail_tweaker.safetensors"));
        assert!(!lora_is_h3_video(&root, None, "../escape_h3.safetensors"));
        // A remote ComfyUI: no local path at all.
        assert!(lora_is_h3_video(
            "",
            None,
            "minimax_h3_flf2v_lora_v1.safetensors"
        ));
    }

    #[test]
    fn filename_illustrious_detection_avoids_false_positives() {
        assert_eq!(
            model_family_from_filename("redLilyIllu_v10.safetensors"),
            Some("illustrious")
        );
        assert_eq!(
            model_family_from_filename("wai_ilxl_v14.safetensors"),
            Some("illustrious")
        );
        assert_eq!(
            model_family_from_filename("noob_vpred.safetensors"),
            Some("illustrious")
        );
        assert_ne!(
            model_family_from_filename("illusion_xl.safetensors"),
            Some("illustrious")
        );
        assert_ne!(
            model_family_from_filename("illustration_mix.safetensors"),
            Some("illustrious")
        );
    }
}

#[cfg(test)]
mod clipboard_image_tests {
    use super::*;

    fn sample_png_with_metadata() -> Vec<u8> {
        let rgba = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let mut meta = std::collections::HashMap::new();
        meta.insert("prompt".to_string(), "1girl, test_tag".to_string());
        crate::metadata::encode_png_with_metadata_rgba8(
            &rgba,
            2,
            2,
            &meta,
            crate::metadata::MetadataMode::Both,
        )
        .expect("encode sample png")
    }

    fn sample_webp_bytes() -> Vec<u8> {
        let img = image::DynamicImage::ImageRgba8(
            image::RgbaImage::from_raw(
                2,
                2,
                vec![
                    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
                ],
            )
            .expect("rgba image"),
        );
        let mut webp_bytes = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut webp_bytes),
            image::ImageFormat::WebP,
        )
        .expect("encode webp");
        webp_bytes
    }

    #[test]
    fn normalize_clipboard_image_to_png_preserves_png_bytes_verbatim() {
        let png = sample_png_with_metadata();
        let out = normalize_clipboard_image_to_png(png.clone()).expect("png normalize");
        assert_eq!(out, png);
    }

    #[test]
    fn normalize_clipboard_image_to_png_transcodes_webp_to_png() {
        let webp = sample_webp_bytes();
        let out = normalize_clipboard_image_to_png(webp).expect("webp transcode");
        assert!(out.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoded = image::load_from_memory(&out).expect("valid png");
        assert_eq!((decoded.width(), decoded.height()), (2, 2));
    }

    #[test]
    fn read_clipboard_image_file_reads_images_and_rejects_invalid_inputs() {
        let dir = std::env::temp_dir().join(format!(
            "mooshie-clipboard-file-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let png_path = dir.join("copied.png");
        let png = sample_png_with_metadata();
        std::fs::write(&png_path, &png).expect("write png");

        let webp_path = dir.join("copied.webp");
        std::fs::write(&webp_path, sample_webp_bytes()).expect("write webp");

        let txt_path = dir.join("notes.txt");
        std::fs::write(&txt_path, b"not an image").expect("write txt");

        let subdir_path = dir.join("folder.png");
        std::fs::create_dir_all(&subdir_path).expect("create subdir");

        let missing_path = dir.join("missing.png");

        assert_eq!(
            read_clipboard_image_file(&png_path).as_deref(),
            Some(png.as_slice())
        );

        let converted = read_clipboard_image_file(&webp_path).expect("read webp file");
        assert!(converted.starts_with(b"\x89PNG\r\n\x1a\n"));

        assert_eq!(read_clipboard_image_file(&txt_path), None);
        assert_eq!(read_clipboard_image_file(&subdir_path), None);
        assert_eq!(read_clipboard_image_file(&missing_path), None);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod attention_backend_support_tests {
    use super::{compute_backend_support, ComfyKitchenProbe};

    fn find_backend<'a>(
        support: &'a [super::BackendSupport],
        name: &str,
    ) -> &'a super::BackendSupport {
        support
            .iter()
            .find(|s| s.backend == name)
            .expect("backend entry should exist")
    }

    #[test]
    fn comfy_kitchen_support_matrix_covers_nvidia_rocm_and_cpu() {
        let avail = compute_backend_support(Some(8.9), true, true, ComfyKitchenProbe::Available);
        let ck = find_backend(&avail, "comfy_kitchen");
        assert!(ck.supported);
        assert_eq!(ck.reason, None);
        assert_eq!(ck.min_cc, Some(7.5));

        let no_venv_ok = compute_backend_support(Some(8.9), true, true, ComfyKitchenProbe::NoVenv);
        assert!(find_backend(&no_venv_ok, "comfy_kitchen").supported);

        let unavail_ada =
            compute_backend_support(Some(8.9), true, true, ComfyKitchenProbe::Unavailable);
        let ck_ada = find_backend(&unavail_ada, "comfy_kitchen");
        assert!(!ck_ada.supported);
        assert_eq!(ck_ada.reason.as_deref(), Some("comfy_kitchen_unavailable"));

        for probe in [ComfyKitchenProbe::NoVenv, ComfyKitchenProbe::Unavailable] {
            let old_gpu = compute_backend_support(Some(6.1), true, true, probe);
            let ck_old = find_backend(&old_gpu, "comfy_kitchen");
            assert!(!ck_old.supported);
            assert_eq!(ck_old.reason.as_deref(), Some("compute_capability"));
            assert_eq!(ck_old.min_cc, Some(7.5));
        }

        // AMD ROCm RDNA3+: no NVIDIA CC, but comfy_kitchen probes Available
        let rocm = compute_backend_support(None, false, false, ComfyKitchenProbe::Available);
        let ck_rocm = find_backend(&rocm, "comfy_kitchen");
        assert!(ck_rocm.supported);
        assert_eq!(ck_rocm.reason, None);
        assert_eq!(ck_rocm.min_cc, None);
        assert_eq!(
            find_backend(&rocm, "sage_v1").reason.as_deref(),
            Some("no_nvidia_gpu")
        );

        // CPU / macOS: no NVIDIA CC and comfy_kitchen unavailable
        let cpu = compute_backend_support(None, false, false, ComfyKitchenProbe::Unavailable);
        let ck_cpu = find_backend(&cpu, "comfy_kitchen");
        assert!(!ck_cpu.supported);
        assert_eq!(ck_cpu.reason.as_deref(), Some("comfy_kitchen_unavailable"));
        assert_eq!(
            find_backend(&cpu, "sage_v1").reason.as_deref(),
            Some("no_nvidia_gpu")
        );
    }
}
