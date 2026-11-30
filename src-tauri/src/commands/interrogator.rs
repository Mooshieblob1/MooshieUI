use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::error::AppError;
use crate::interrogator::{
    CategoryThresholds, InterrogationResult, InterrogatorModelStatus, TagResult,
};
use crate::interrogator_ops::{self, BatchZipEntry};
use crate::interrogator_py::PythonTaggerStatus;
use crate::prompt_assistant::vision::Frame;
use crate::state::AppState;

/// Settings for one interrogation run: model id, venv, resolved directory, and thresholds.
struct RunSettings {
    model_id: String,
    venv_path: String,
    model_dir: PathBuf,
    thresholds: CategoryThresholds,
    /// Set when Kaloscope artist detection is enabled.
    artist_threshold: Option<f32>,
    artist_top_k: usize,
}

async fn ensure_model_and_runtime(
    app: &AppHandle,
    state: &State<'_, Arc<AppState>>,
    model_id: &str,
    model_dir: &std::path::Path,
    is_custom: bool,
    needs_kaloscope: bool,
) -> Result<(), AppError> {
    let root_dir = { state.interrogator.read().await.root_dir() };
    let needs_ort = needs_kaloscope
        || is_custom
        || crate::interrogator::find_model(model_id)
            .map(|m| !m.family.is_python())
            .unwrap_or(true);

    if !is_custom {
        if model_id == crate::kaloscope::MODEL_ID {
            if !crate::kaloscope::is_downloaded_at(&root_dir) {
                crate::kaloscope::ensure_downloaded_at(app, &state.http_client, &root_dir).await?;
            }
        } else if !crate::interrogator::is_model_id_downloaded_at(model_id, model_dir) {
            crate::interrogator::ensure_model_downloaded_at(
                app,
                &state.http_client,
                model_dir,
                model_id,
            )
            .await?;
        }
    }
    if needs_ort && !crate::interrogator::is_ort_library_present_at(&root_dir) {
        crate::interrogator::ensure_ort_library_at(app, &state.http_client, &root_dir).await?;
    }
    if needs_kaloscope && !crate::kaloscope::is_downloaded_at(&root_dir) {
        crate::kaloscope::ensure_downloaded_at(app, &state.http_client, &root_dir).await?;
    }
    Ok(())
}

/// Read the selected model, resolve its directory (custom or built-in), and make
/// sure the model files and runtime dependencies are present.
async fn prepare_run(
    app: &AppHandle,
    state: &State<'_, Arc<AppState>>,
) -> Result<RunSettings, AppError> {
    let (
        model_id,
        venv_path,
        custom_models,
        general_threshold,
        character_threshold,
        artist_threshold,
    ) = {
        let config = state.config.read().await;
        (
            config.interrogator_model.clone(),
            config.venv_path.clone(),
            config.interrogator_custom_models.clone(),
            config.interrogator_general_threshold,
            config.interrogator_character_threshold,
            config
                .interrogator_detect_artists
                .then_some(config.interrogator_artist_threshold),
        )
    };

    let root_dir = { state.interrogator.read().await.root_dir() };
    let model_dir = crate::interrogator::resolve_model_dir(&model_id, &root_dir, &custom_models)?;
    let is_custom = custom_models.iter().any(|m| m.id == model_id);

    ensure_model_and_runtime(
        app,
        state,
        &model_id,
        &model_dir,
        is_custom,
        artist_threshold.is_some(),
    )
    .await?;

    Ok(RunSettings {
        model_id,
        venv_path,
        model_dir,
        thresholds: CategoryThresholds {
            general: general_threshold,
            character: character_threshold,
            copyright: 0.5,
            artist: 0.5,
            meta: general_threshold,
            rating: 0.0,
        },
        artist_threshold,
        artist_top_k: crate::kaloscope::MAX_ARTISTS,
    })
}

async fn resolve_desktop_image_bytes(
    image_base64: Option<String>,
    gallery_filename: Option<String>,
    file_path: Option<String>,
) -> Result<Vec<u8>, AppError> {
    let sources =
        image_base64.is_some() as u8 + gallery_filename.is_some() as u8 + file_path.is_some() as u8;
    if sources != 1 {
        return Err(AppError::InterrogatorError(
            "Provide exactly one image source (imageBase64, galleryFilename, or filePath).".into(),
        ));
    }
    if let Some(b64) = image_base64 {
        use base64::Engine;
        return base64::engine::general_purpose::STANDARD
            .decode(&b64)
            .map_err(|e| AppError::InterrogatorError(format!("Invalid base64: {}", e)));
    }
    if let Some(filename) = gallery_filename {
        if !crate::commands::api::is_single_safe_filename(&filename) {
            return Err(AppError::Other("Invalid filename".into()));
        }
        let dir = crate::config::gallery_dir()
            .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
        return std::fs::read(dir.join(&filename)).map_err(AppError::from);
    }
    let path = file_path.unwrap_or_default();
    std::fs::read(&path)
        .map_err(|e| AppError::InterrogatorError(format!("Failed to read image file: {}", e)))
}

/// Shared helper: ensure model downloaded, read thresholds, run hybrid inference.
async fn run_interrogation(
    app: &AppHandle,
    state: &State<'_, Arc<AppState>>,
    image_bytes: Vec<u8>,
) -> Result<InterrogationResult, AppError> {
    let settings = prepare_run(app, state).await?;

    let app2 = app.clone();
    let app_state = Arc::clone(state.inner());
    let image_bytes = Arc::new(image_bytes);
    let bytes = image_bytes.clone();
    let mut result = tokio::task::spawn_blocking(move || {
        let needs_load = {
            let mut guard = app_state.interrogator.blocking_write();
            guard.set_model(&settings.model_id, settings.model_dir.clone());
            guard.needs_load(settings.artist_threshold.is_some())
        };
        if needs_load {
            app2.emit("interrogator:stage", "loading_model").ok();
        }
        app2.emit("interrogator:stage", "running_inference").ok();
        interrogator_ops::run_hybrid_interrogation_blocking(
            &app_state,
            &settings.venv_path,
            &settings.model_id,
            settings.model_dir,
            &bytes,
            settings.thresholds,
            settings.artist_threshold,
            settings.artist_top_k,
        )
    })
    .await
    .map_err(|e| AppError::InterrogatorError(format!("Inference task failed: {}", e)))??;
    result.image_token = Some(state.interrogate_frames.insert(Frame::Bytes(image_bytes)));
    Ok(result)
}

/// Shared helper that takes a DynamicImage directly (clipboard flow).
async fn run_interrogation_from_image(
    app: &AppHandle,
    state: &State<'_, Arc<AppState>>,
    img: image::DynamicImage,
) -> Result<InterrogationResult, AppError> {
    let settings = prepare_run(app, state).await?;
    let is_python = crate::interrogator::find_model(&settings.model_id)
        .map(|m| m.family.is_python())
        .unwrap_or(false);

    if is_python {
        let mut cursor = std::io::Cursor::new(Vec::new());
        img.write_to(&mut cursor, image::ImageFormat::Png)
            .map_err(|e| AppError::InterrogatorError(format!("Failed to encode image: {}", e)))?;
        return run_interrogation(app, state, cursor.into_inner()).await;
    }

    let app2 = app.clone();
    let app_state = Arc::clone(state.inner());
    let img = Arc::new(img);
    let frame = img.clone();
    let mut result = tokio::task::spawn_blocking(move || {
        if let Ok(mut py_guard) = app_state.python_tagger.lock() {
            py_guard.unload();
        }
        let mut guard = app_state.interrogator.blocking_write();
        guard.set_model(&settings.model_id, settings.model_dir);
        if guard.needs_load(settings.artist_threshold.is_some()) {
            app2.emit("interrogator:stage", "loading_model").ok();
        }
        guard.load_session()?;
        app2.emit("interrogator:stage", "running_inference").ok();
        guard.interrogate_with_thresholds(
            (*frame).clone(),
            settings.thresholds,
            settings.artist_threshold,
            settings.artist_top_k,
        )
    })
    .await
    .map_err(|e| AppError::InterrogatorError(format!("Inference task failed: {}", e)))??;
    result.image_token = Some(state.interrogate_frames.insert(Frame::Image(img)));
    Ok(result)
}

/// Accept image as base64-encoded string (much smaller than JSON number array).
#[tauri::command]
pub async fn interrogate_image(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    image_base64: String,
) -> Result<InterrogationResult, AppError> {
    use base64::Engine;
    let image_bytes = base64::engine::general_purpose::STANDARD
        .decode(&image_base64)
        .map_err(|e| AppError::InterrogatorError(format!("Invalid base64: {}", e)))?;
    run_interrogation(&app, &state, image_bytes).await
}

/// Accept a file path and read it in Rust -- zero bytes over IPC.
#[tauri::command]
pub async fn interrogate_image_path(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<InterrogationResult, AppError> {
    let image_bytes = std::fs::read(&path)
        .map_err(|e| AppError::InterrogatorError(format!("Failed to read image file: {}", e)))?;
    run_interrogation(&app, &state, image_bytes).await
}

#[tauri::command]
pub async fn interrogate_gallery_image(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    filename: String,
) -> Result<InterrogationResult, AppError> {
    // One plain gallery filename: no separators, traversal, drive prefix or NUL.
    if !crate::commands::api::is_single_safe_filename(&filename) {
        return Err(AppError::Other("Invalid filename".into()));
    }

    let dir = crate::config::gallery_dir()
        .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
    let path = dir.join(&filename);
    let image_bytes = std::fs::read(&path)?;
    run_interrogation(&app, &state, image_bytes).await
}

/// Read clipboard image natively (bypasses WebView clipboard restrictions) and run interrogation.
#[tauri::command]
pub async fn interrogate_clipboard(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<InterrogationResult, AppError> {
    let clipboard_image = app
        .clipboard()
        .read_image()
        .map_err(|e| AppError::InterrogatorError(format!("No image in clipboard: {}", e)))?;

    let rgba = clipboard_image.rgba().to_vec();
    let w = clipboard_image.width();
    let h = clipboard_image.height();

    let rgba_img = image::RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| AppError::InterrogatorError("Invalid clipboard image data".into()))?;

    let dynamic = image::DynamicImage::from(rgba_img);
    run_interrogation_from_image(&app, &state, dynamic).await
}

/// List the selectable taggers (built-in + custom) along with whether each is
/// already downloaded.
#[tauri::command]
pub async fn list_interrogator_models(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<InterrogatorModelStatus>, AppError> {
    let (root_dir, custom_models) = {
        let interrogator = state.interrogator.read().await;
        let config = state.config.read().await;
        (
            interrogator.root_dir(),
            config.interrogator_custom_models.clone(),
        )
    };
    Ok(crate::interrogator::model_statuses_with_custom(
        &root_dir,
        &custom_models,
    ))
}

/// Delete a downloaded built-in tagger's (or the Kaloscope artist detector's)
/// files to reclaim disk space. Deleting a model that is currently loaded also
/// drops its cached session, so the next run re-downloads it rather than
/// inferring against files that no longer exist.
/// Custom models are rejected -- use `remove_custom_interrogator_model` instead.
#[tauri::command]
pub async fn delete_interrogator_model(
    state: State<'_, Arc<AppState>>,
    model_id: String,
) -> Result<(), AppError> {
    let (root_dir, custom_models) = {
        let interrogator = state.interrogator.read().await;
        let config = state.config.read().await;
        (
            interrogator.root_dir(),
            config.interrogator_custom_models.clone(),
        )
    };
    let is_python = crate::interrogator::find_model(&model_id)
        .map(|m| m.family.is_python())
        .unwrap_or(false);
    if is_python {
        if let Ok(mut py_guard) = state.python_tagger.lock() {
            py_guard.unload();
        }
    }
    crate::interrogator::delete_model_files_at(&root_dir, &model_id, &custom_models)?;

    state
        .interrogator
        .write()
        .await
        .forget_deleted_model(&model_id);
    Ok(())
}

/// Register a local ONNX tagger folder as a custom model. The folder must
/// contain `model.onnx` and `selected_tags.csv` from a WD v3-family model.
/// The id is derived from the folder name with a "custom-" prefix.
/// MooshieUI never downloads or deletes files from this path.
#[tauri::command]
pub async fn add_custom_interrogator_model(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<(), AppError> {
    let dir = PathBuf::from(&path);
    // Resolve symlinks and remove any `..` traversal before doing I/O.
    let dir = dir
        .canonicalize()
        .map_err(|e| AppError::InterrogatorError(format!("Cannot access '{}': {}", path, e)))?;
    let path = dir.to_string_lossy().to_string();

    // Validate that the folder contains the required files.
    if !dir.join(crate::interrogator::MODEL_FILENAME).exists() {
        return Err(AppError::InterrogatorError(format!(
            "Folder '{}' does not contain model.onnx. Provide the folder that holds both model.onnx and selected_tags.csv from the same WD v3-family model release.",
            dir.display()
        )));
    }
    if !dir.join(crate::interrogator::TAGS_FILENAME).exists() {
        return Err(AppError::InterrogatorError(format!(
            "Folder '{}' does not contain selected_tags.csv. Provide the folder that holds both model.onnx and selected_tags.csv from the same WD v3-family model release.",
            dir.display()
        )));
    }

    let folder_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "custom".to_string());
    let id = format!("custom-{}", folder_name);
    let label = folder_name.clone();

    let mut config = state.config.write().await;

    // Avoid duplicate ids.
    if config.interrogator_custom_models.iter().any(|m| m.id == id) {
        return Err(AppError::InterrogatorError(format!(
            "A custom model with id '{}' is already registered.",
            id
        )));
    }

    config
        .interrogator_custom_models
        .push(crate::config::CustomInterrogatorModel { id, label, path });
    crate::config::save_config(&config).map_err(AppError::Other)?;
    Ok(())
}

/// Remove a custom model registration from the config. Never deletes any files
/// on disk -- the user's folder is left untouched.
#[tauri::command]
pub async fn remove_custom_interrogator_model(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), AppError> {
    let mut config = state.config.write().await;
    let before = config.interrogator_custom_models.len();
    config.interrogator_custom_models.retain(|m| m.id != id);
    if config.interrogator_custom_models.len() == before {
        return Err(AppError::InterrogatorError(format!(
            "No custom model with id '{}' found in config.",
            id
        )));
    }
    // If the removed model was active, fall back to the default.
    if config.interrogator_model == id {
        config.interrogator_model = crate::interrogator::DEFAULT_INTERROGATOR_MODEL.to_string();
    }
    crate::config::save_config(&config).map_err(AppError::Other)?;
    Ok(())
}

/// Run interrogation from the dedicated Tagger tab with an explicit model id and
/// low threshold floor so the frontend can adjust category sliders live.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn tagger_interrogate(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    model_id: String,
    image_base64: Option<String>,
    gallery_filename: Option<String>,
    file_path: Option<String>,
    floor_threshold: Option<f32>,
    detect_artists: Option<bool>,
    artist_top_k: Option<usize>,
) -> Result<InterrogationResult, AppError> {
    let image_bytes =
        resolve_desktop_image_bytes(image_base64, gallery_filename, file_path).await?;
    let floor = floor_threshold.unwrap_or(0.03).clamp(0.01, 0.99);
    let thresholds = CategoryThresholds::floor(floor);
    let detect_artists = detect_artists.unwrap_or(false);
    let artist_top_k = artist_top_k.unwrap_or(10).clamp(1, 25);

    let (venv_path, custom_models, artist_threshold) = {
        let config = state.config.read().await;
        (
            config.venv_path.clone(),
            config.interrogator_custom_models.clone(),
            detect_artists.then_some(0.001_f32),
        )
    };
    let root_dir = { state.interrogator.read().await.root_dir() };
    let model_dir = crate::interrogator::resolve_model_dir(&model_id, &root_dir, &custom_models)?;
    let is_custom = custom_models.iter().any(|m| m.id == model_id);

    ensure_model_and_runtime(
        &app,
        &state,
        &model_id,
        &model_dir,
        is_custom,
        detect_artists,
    )
    .await?;

    let app2 = app.clone();
    let app_state = Arc::clone(state.inner());
    let image_bytes = Arc::new(image_bytes);
    let bytes = image_bytes.clone();
    let mut result = tokio::task::spawn_blocking(move || {
        let needs_load = {
            let mut guard = app_state.interrogator.blocking_write();
            guard.set_model(&model_id, model_dir.clone());
            guard.needs_load(detect_artists)
        };
        if needs_load {
            app2.emit("interrogator:stage", "loading_model").ok();
        }
        app2.emit("interrogator:stage", "running_inference").ok();
        interrogator_ops::run_hybrid_interrogation_blocking(
            &app_state,
            &venv_path,
            &model_id,
            model_dir,
            &bytes,
            thresholds,
            artist_threshold,
            artist_top_k,
        )
    })
    .await
    .map_err(|e| AppError::InterrogatorError(format!("Inference task failed: {}", e)))??;
    result.image_token = Some(state.interrogate_frames.insert(Frame::Bytes(image_bytes)));
    Ok(result)
}

/// Run Kaloscope 3.0 artist detection standalone and return top `top_k` matches.
#[tauri::command]
pub async fn tagger_detect_artists(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    image_base64: Option<String>,
    gallery_filename: Option<String>,
    file_path: Option<String>,
    top_k: Option<usize>,
) -> Result<Vec<TagResult>, AppError> {
    let image_bytes =
        resolve_desktop_image_bytes(image_base64, gallery_filename, file_path).await?;
    let top_k = top_k.unwrap_or(10).clamp(1, 25);

    let root_dir = { state.interrogator.read().await.root_dir() };
    if !crate::kaloscope::is_downloaded_at(&root_dir) {
        crate::kaloscope::ensure_downloaded_at(&app, &state.http_client, &root_dir).await?;
    }
    if !crate::interrogator::is_ort_library_present_at(&root_dir) {
        crate::interrogator::ensure_ort_library_at(&app, &state.http_client, &root_dir).await?;
    }

    let app2 = app.clone();
    let interrogator = state.interrogator.clone();
    tokio::task::spawn_blocking(move || {
        app2.emit("interrogator:stage", "running_inference").ok();
        let mut guard = interrogator.blocking_write();
        guard.detect_artists_only(&image_bytes, top_k, 0.001)
    })
    .await
    .map_err(|e| AppError::InterrogatorError(format!("Artist detection task failed: {}", e)))?
}

/// Explicitly pre-download a model (or `kaloscope-3`) without running inference.
#[tauri::command]
pub async fn tagger_download_model(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    model_id: String,
) -> Result<(), AppError> {
    let custom_models = { state.config.read().await.interrogator_custom_models.clone() };
    if custom_models.iter().any(|m| m.id == model_id) {
        return Ok(());
    }
    let root_dir = { state.interrogator.read().await.root_dir() };
    let model_dir = if model_id == crate::kaloscope::MODEL_ID {
        crate::kaloscope::model_dir(&root_dir)
    } else {
        crate::interrogator::resolve_model_dir(&model_id, &root_dir, &custom_models)?
    };
    ensure_model_and_runtime(&app, &state, &model_id, &model_dir, false, false).await
}

/// Unload cached ONNX sessions and stop the Python tagger worker to free RAM/VRAM.
#[tauri::command]
pub async fn tagger_unload_models(state: State<'_, Arc<AppState>>) -> Result<(), AppError> {
    let app_state = Arc::clone(state.inner());
    tokio::task::spawn_blocking(move || interrogator_ops::unload_all_blocking(&app_state))
        .await
        .map_err(|e| AppError::InterrogatorError(format!("Unload task failed: {}", e)))?;
    Ok(())
}

/// Probe the managed ComfyUI Python venv for torch, timm, safetensors, and GPU support.
#[tauri::command]
pub async fn tagger_python_status(
    state: State<'_, Arc<AppState>>,
) -> Result<PythonTaggerStatus, AppError> {
    let venv_path = { state.config.read().await.venv_path.clone() };
    Ok(crate::interrogator_py::check_python_status(&venv_path).await)
}

/// Build a base64-encoded ZIP containing sanitized `{stem}.txt` caption files.
#[tauri::command]
pub async fn tagger_export_batch_zip(entries: Vec<BatchZipEntry>) -> Result<String, AppError> {
    tokio::task::spawn_blocking(move || interrogator_ops::build_batch_txt_zip(entries))
        .await
        .map_err(|e| AppError::InterrogatorError(format!("ZIP task failed: {}", e)))?
}

/// Look up Danbooru / Safebooru post counts for artist names.
#[tauri::command]
pub async fn tagger_booru_artist_info(
    state: State<'_, Arc<AppState>>,
    names: Vec<String>,
    safebooru: bool,
) -> Result<HashMap<String, u64>, AppError> {
    interrogator_ops::fetch_booru_artist_counts(&state.http_client, &names, safebooru).await
}

/// Fetch one safe preview thumbnail for an artist as a data URI (CSP/CORS safe).
#[tauri::command]
pub async fn tagger_booru_artist_preview(
    state: State<'_, Arc<AppState>>,
    artist: String,
    safebooru: bool,
) -> Result<Option<String>, AppError> {
    interrogator_ops::fetch_booru_artist_preview(&state.http_client, &artist, safebooru).await
}
