//! Route handlers for the MooshieUI browser extension bridge (`/api/v1/*`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State as AxumState};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::state::AppState;

use super::{emit_to_frontend, BridgeDownloadStatus, DOWNLOADS};

const VALID_IMAGE_TARGETS: &[&str] = &[
    "picker",
    "metadata",
    "img2img",
    "edit",
    "inpaint",
    "outpaint",
    "controlnet",
    "reference",
    "character",
    "style",
    "video_first_frame",
    "video_last_frame",
    "video_reference",
    "model3d",
    "comic",
    "tagger",
    "gallery",
    "editor",
];

const VALID_TEXT_TARGETS: &[&str] = &[
    "positive_append",
    "positive_replace",
    "negative_append",
    "negative_replace",
    "preset",
    "wildcard",
    "booru_tags",
];

const VALID_MEDIA_TARGETS: &[&str] = &["music_style", "music_link", "video_scene"];

const CHECKABLE_MODEL_CATEGORIES: &[&str] = &[
    "checkpoints",
    "loras",
    "vae",
    "controlnet",
    "embeddings",
    "diffusion_models",
    "text_encoders",
    "upscale_models",
    "latent_upscale_models",
    "audio_encoders",
    "unet",
    "clip",
    "model_patches",
];

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn json_error(status: StatusCode, message: impl Into<String>) -> Response {
    (
        status,
        Json(json!({
            "ok": false,
            "error": message.into(),
        })),
    )
        .into_response()
}

fn decode_base64_payload(raw: &str) -> Result<Vec<u8>, String> {
    let trimmed = raw.trim();
    let b64 = if let Some(rest) = trimmed.strip_prefix("data:") {
        rest.split_once(";base64,")
            .map(|(_, data)| data.trim())
            .ok_or_else(|| "Unsupported data URI (expected base64)".to_string())?
    } else {
        trimmed
    };
    if b64.is_empty() {
        return Err("Empty base64 payload".to_string());
    }
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(b64))
        .map_err(|e| format!("Invalid base64 payload: {e}"))
}

/// Sniff image container magic bytes and return `(ext, mime_type)`.
/// Rejects HTML, scripts, and unrecognized payloads.
pub fn sniff_image_bytes(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(("png", "image/png"));
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(("jpg", "image/jpeg"));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("webp", "image/webp"));
    }
    if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Some(("gif", "image/gif"));
    }
    if (bytes.len() >= 12
        && bytes[0..12]
            == [
                0x00, 0x00, 0x00, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A,
            ])
        || (bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0x0A)
    {
        return Some(("jxl", "image/jxl"));
    }
    if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(
            &bytes[8..12],
            b"avif" | b"avis" | b"mif1" | b"heic" | b"heix"
        )
    {
        return Some(("avif", "image/avif"));
    }
    if bytes.len() >= 2 && &bytes[0..2] == b"BM" {
        return Some(("bmp", "image/bmp"));
    }
    None
}

fn sanitize_stem(raw: Option<&str>, fallback: &str) -> String {
    let base = raw
        .unwrap_or(fallback)
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(fallback);
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base).trim();
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned
        .trim()
        .trim_matches(|c: char| matches!(c, '.' | '_' | '-'))
        .trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.chars().take(80).collect()
    }
}

fn resolve_gallery_path(dir: &Path, filename: &str) -> Result<PathBuf, String> {
    #[cfg(feature = "desktop")]
    {
        crate::commands::api::resolve_desktop_gallery_path(dir, filename)
            .map_err(|e| format!("{e}: {filename}"))
    }
    #[cfg(not(feature = "desktop"))]
    {
        crate::commands::api::resolve_gallery_image_path(dir, filename)
            .map_err(|e| format!("{e}: {filename}"))
    }
}

// ---------------------------------------------------------------------------
// 1. GET /api/v1/status
// ---------------------------------------------------------------------------

pub async fn get_status(AxumState(state): AxumState<Arc<AppState>>) -> Response {
    let browser_mode = { state.config.read().await.browser_mode };
    let mode = if cfg!(feature = "desktop") {
        if browser_mode {
            "browser"
        } else {
            "desktop"
        }
    } else {
        "server"
    };

    let worker_ready = {
        use crate::comfyui::gpu_manager::WorkerStatus;
        let workers = state.gpu_manager.workers_snapshot();
        let mut any_ready = false;
        for w in workers {
            let s = *w.status.read().await;
            if matches!(s, WorkerStatus::Idle | WorkerStatus::Running) {
                any_ready = true;
                break;
            }
        }
        any_ready
    };
    let ws_connected = state
        .ws_handle
        .try_lock()
        .is_ok_and(|g| g.as_ref().is_some_and(|h| !h.is_finished()));
    let setups_count = crate::mcp::setups::count();

    Json(json!({
        "ok": true,
        "app": "MooshieUI",
        "version": env!("CARGO_PKG_VERSION"),
        "bridge_version": 1,
        "mode": mode,
        "comfyui_connected": worker_ready || ws_connected,
        "capabilities": {
            "interrogator": cfg!(any(feature = "desktop", feature = "server")),
            "watermark": crate::watermark::is_ready(),
            "quick_generate": setups_count > 0,
            "setups_count": setups_count,
        }
    }))
    .into_response()
}

// ---------------------------------------------------------------------------
// 2. POST /api/v1/import/image
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ImportImageRequest {
    image_base64: String,
    filename: Option<String>,
    mime_type: Option<String>,
    target: String,
    source_url: Option<String>,
    page_title: Option<String>,
    focus: Option<bool>,
}

pub async fn import_image(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<ImportImageRequest>,
) -> Response {
    let target = req.target.trim().to_ascii_lowercase();
    if !VALID_IMAGE_TARGETS.contains(&target.as_str()) {
        return json_error(
            StatusCode::BAD_REQUEST,
            format!("Unsupported image target '{target}'"),
        );
    }

    let bytes = match decode_base64_payload(&req.image_base64) {
        Ok(b) => b,
        Err(e) => return json_error(StatusCode::BAD_REQUEST, e),
    };
    let Some((ext, detected_mime)) = sniff_image_bytes(&bytes) else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Unrecognized or unsupported image bytes",
        );
    };
    let stem = sanitize_stem(req.filename.as_deref(), "extension_import");
    let safe_filename = format!("{stem}.{ext}");

    if target == "gallery" {
        let existing_meta = crate::metadata::read_image_metadata(&bytes).ok().flatten();
        let bytes_for_save = bytes;
        let name_for_save = safe_filename.clone();
        let stem_for_save = stem.clone();
        let save_res = tokio::task::spawn_blocking(move || -> Result<String, String> {
            if let Some(ref meta) = existing_meta {
                crate::commands::api::save_to_gallery_inner(
                    &bytes_for_save,
                    &name_for_save,
                    "extension",
                    Some("txt2img"),
                    Some(meta),
                    None,
                    crate::watermark::owner_choice(),
                )
                .map_err(|e| e.to_string())
            } else {
                // Keep non-AI images untouched instead of adding AI disclosure.
                let dir = crate::config::gallery_dir()
                    .ok_or_else(|| "Cannot find gallery directory".to_string())?;
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let (saved_name, path) = crate::commands::api::write_new_gallery_file(
                    &dir,
                    &stem_for_save,
                    ext,
                    &bytes_for_save,
                )
                .map_err(|e| e.to_string())?;
                let fmt = crate::metadata::detect_format(&bytes_for_save);
                crate::gallery_index::upsert(&path, bytes_for_save.len() as u64, fmt, None);
                crate::watermark::index_saved(
                    &path,
                    &bytes_for_save,
                    &crate::watermark::Protected::untouched(&bytes_for_save),
                );
                Ok(saved_name)
            }
        })
        .await;

        let gallery_filename = match save_res {
            Ok(Ok(name)) => name,
            Ok(Err(e)) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
            Err(e) => {
                return json_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Gallery save task failed: {e}"),
                )
            }
        };

        emit_to_frontend(
            &state,
            "mooshieui:extension-action",
            json!({
                "kind": "image",
                "target": "gallery",
                "gallery_filename": gallery_filename,
                "filename": safe_filename,
                "mime_type": req.mime_type.as_deref().unwrap_or(detected_mime),
                "source_url": req.source_url,
                "page_title": req.page_title,
            }),
            req.focus.unwrap_or(false),
        )
        .await;

        return Json(json!({
            "ok": true,
            "target": "gallery",
            "temp_filename": Value::Null,
            "gallery_filename": gallery_filename,
        }))
        .into_response();
    }

    let Some(temp_filename) = crate::temp_images::save(&bytes, ext) else {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to write temporary image",
        );
    };

    emit_to_frontend(
        &state,
        "mooshieui:extension-action",
        json!({
            "kind": "image",
            "target": target,
            "temp_filename": temp_filename,
            "filename": safe_filename,
            "mime_type": req.mime_type.as_deref().unwrap_or(detected_mime),
            "source_url": req.source_url,
            "page_title": req.page_title,
        }),
        req.focus.unwrap_or(true),
    )
    .await;

    Json(json!({
        "ok": true,
        "target": target,
        "temp_filename": temp_filename,
        "gallery_filename": Value::Null,
    }))
    .into_response()
}

// ---------------------------------------------------------------------------
// 3. POST /api/v1/import/text
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ImportTextRequest {
    text: String,
    target: String,
    negative: Option<String>,
    name: Option<String>,
    tags: Option<Vec<String>>,
    source_url: Option<String>,
    focus: Option<bool>,
}

pub async fn import_text(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<ImportTextRequest>,
) -> Response {
    let target = req.target.trim().to_ascii_lowercase();
    if !VALID_TEXT_TARGETS.contains(&target.as_str()) {
        return json_error(
            StatusCode::BAD_REQUEST,
            format!("Unsupported text target '{target}'"),
        );
    }
    let text = req.text.trim().to_string();
    if text.is_empty() && req.tags.as_ref().is_none_or(|t| t.is_empty()) {
        return json_error(StatusCode::BAD_REQUEST, "Text or tags cannot be empty");
    }

    if target == "wildcard" {
        let stem = sanitize_stem(req.name.as_deref(), "extension_wildcard");
        let rel_path = format!("{stem}.txt");
        let content = if text.contains('\n') {
            text.clone()
        } else if let Some(ref tags) = req.tags {
            tags.join("\n")
        } else {
            text.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        };
        if let Err(e) = crate::commands::wildcards::save(&rel_path, &content) {
            return json_error(StatusCode::BAD_REQUEST, e.to_string());
        }
        emit_to_frontend(
            &state,
            "mooshieui:extension-action",
            json!({
                "kind": "text",
                "target": "wildcard",
                "name": rel_path,
                "text": content,
                "source_url": req.source_url,
            }),
            req.focus.unwrap_or(false),
        )
        .await;
        return Json(json!({ "ok": true, "target": "wildcard", "name": rel_path })).into_response();
    }

    emit_to_frontend(
        &state,
        "mooshieui:extension-action",
        json!({
            "kind": "text",
            "target": target,
            "text": text,
            "negative": req.negative,
            "name": req.name,
            "tags": req.tags,
            "source_url": req.source_url,
        }),
        req.focus.unwrap_or(false),
    )
    .await;

    Json(json!({ "ok": true, "target": target })).into_response()
}

// ---------------------------------------------------------------------------
// 4. POST /api/v1/import/media
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ImportMediaRequest {
    url: Option<String>,
    media_base64: Option<String>,
    filename: Option<String>,
    media_kind: String,
    target: String,
    source_url: Option<String>,
    focus: Option<bool>,
}

fn allowed_media_ext(filename: Option<&str>, media_kind: &str) -> Option<&'static str> {
    let ext = filename
        .and_then(|n| n.rsplit_once('.'))
        .map(|(_, e)| e.trim().to_ascii_lowercase());
    match (media_kind, ext.as_deref()) {
        ("audio", Some("mp3")) => Some("mp3"),
        ("audio", Some("wav")) => Some("wav"),
        ("audio", Some("ogg")) => Some("ogg"),
        ("audio", Some("flac")) => Some("flac"),
        ("audio", Some("m4a")) => Some("m4a"),
        ("audio", None) => Some("mp3"),
        ("video", Some("mp4")) => Some("mp4"),
        ("video", Some("webm")) => Some("webm"),
        ("video", Some("mov")) => Some("mov"),
        ("video", None) => Some("mp4"),
        _ => None,
    }
}

pub async fn import_media(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<ImportMediaRequest>,
) -> Response {
    let media_kind = req.media_kind.trim().to_ascii_lowercase();
    if media_kind != "audio" && media_kind != "video" {
        return json_error(StatusCode::BAD_REQUEST, "media_kind must be audio or video");
    }
    let target = req.target.trim().to_ascii_lowercase();
    if !VALID_MEDIA_TARGETS.contains(&target.as_str()) {
        return json_error(
            StatusCode::BAD_REQUEST,
            format!("Unsupported media target '{target}'"),
        );
    }

    let validated_url = if let Some(ref raw_url) = req.url {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            None
        } else {
            match reqwest::Url::parse(trimmed) {
                Ok(u) if matches!(u.scheme(), "http" | "https") => Some(u.to_string()),
                _ => return json_error(StatusCode::BAD_REQUEST, "Invalid http(s) media URL"),
            }
        }
    } else {
        None
    };

    let temp_filename = if let Some(ref b64) = req.media_base64 {
        let Some(ext) = allowed_media_ext(req.filename.as_deref(), &media_kind) else {
            return json_error(StatusCode::BAD_REQUEST, "Unsupported media file extension");
        };
        let bytes = match decode_base64_payload(b64) {
            Ok(b) => b,
            Err(e) => return json_error(StatusCode::BAD_REQUEST, e),
        };
        let Some(name) = crate::temp_images::save(&bytes, ext) else {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to write temporary media file",
            );
        };
        Some(name)
    } else {
        None
    };

    if validated_url.is_none() && temp_filename.is_none() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Provide either url or media_base64",
        );
    }

    emit_to_frontend(
        &state,
        "mooshieui:extension-action",
        json!({
            "kind": "media",
            "media_kind": media_kind,
            "target": target,
            "url": validated_url,
            "temp_filename": temp_filename,
            "filename": req.filename,
            "source_url": req.source_url,
        }),
        req.focus.unwrap_or(true),
    )
    .await;

    Json(json!({
        "ok": true,
        "target": target,
        "temp_filename": temp_filename,
    }))
    .into_response()
}

// ---------------------------------------------------------------------------
// 5. POST /api/v1/interrogate
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct InterrogateRequest {
    image_base64: String,
    detect_artists: Option<bool>,
}

pub async fn interrogate(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<InterrogateRequest>,
) -> Response {
    #[cfg(not(any(feature = "desktop", feature = "server")))]
    {
        let _ = (state, req);
        return json_error(
            StatusCode::NOT_IMPLEMENTED,
            "Interrogation is not available in this build",
        );
    }
    #[cfg(any(feature = "desktop", feature = "server"))]
    {
        let bytes = match decode_base64_payload(&req.image_base64) {
            Ok(b) => b,
            Err(e) => return json_error(StatusCode::BAD_REQUEST, e),
        };
        if sniff_image_bytes(&bytes).is_none() {
            return json_error(
                StatusCode::BAD_REQUEST,
                "Unrecognized or unsupported image bytes",
            );
        }
        let arc_bytes = Arc::new(bytes);
        let mut result = match crate::webserver::run_interrogation_headless_ex(
            &state,
            arc_bytes.clone(),
            req.detect_artists,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        result.image_token = Some(
            state
                .interrogate_frames
                .insert(crate::prompt_assistant::vision::Frame::Bytes(arc_bytes)),
        );

        let mut tags: Vec<String> = Vec::new();
        for t in &result.artist_tags {
            let clean = t.name.replace('_', " ").trim().to_string();
            if !clean.is_empty() && !tags.contains(&clean) {
                tags.push(clean);
            }
        }
        for t in &result.character_tags {
            let clean = t.name.replace('_', " ").trim().to_string();
            if !clean.is_empty() && !tags.contains(&clean) {
                tags.push(clean);
            }
        }
        for t in &result.general_tags {
            let clean = t.name.replace('_', " ").trim().to_string();
            if !clean.is_empty() && !tags.contains(&clean) {
                tags.push(clean);
            }
        }
        let prompt_string = tags.join(", ");

        Json(json!({
            "ok": true,
            "result": result,
            "prompt_string": prompt_string,
        }))
        .into_response()
    }
}

// ---------------------------------------------------------------------------
// 6. POST /api/v1/models/check
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ModelCheckRequest {
    #[serde(default)]
    hashes: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
    civitai_model_id: Option<u64>,
    civitai_version_id: Option<u64>,
}

#[derive(Serialize)]
struct ModelCheckMatch {
    category: String,
    filename: String,
    match_type: &'static str,
}

fn sidecar_matches_civitai(
    model_path: &Path,
    target_model_id: Option<u64>,
    target_version_id: Option<u64>,
) -> bool {
    if target_model_id.is_none() && target_version_id.is_none() {
        return false;
    }
    for suffix in [".civitai.info", ".metadata.json", ".cm-info.json"] {
        let Some(sidecar) = crate::commands::api::sidecar_metadata_path(model_path, suffix) else {
            continue;
        };
        let Ok(Some(val)) = crate::commands::api::read_json_sidecar(&sidecar) else {
            continue;
        };
        let mid = val.get("modelId").and_then(|v| v.as_u64()).or_else(|| {
            val.get("civitai")
                .and_then(|c| c.get("modelId"))
                .and_then(|v| v.as_u64())
        });
        let vid = val
            .get("id")
            .and_then(|v| v.as_u64())
            .or_else(|| val.get("versionId").and_then(|v| v.as_u64()))
            .or_else(|| {
                val.get("civitai")
                    .and_then(|c| c.get("id"))
                    .and_then(|v| v.as_u64())
            });
        if let Some(want_vid) = target_version_id {
            if vid == Some(want_vid) {
                return true;
            }
        }
        if let Some(want_mid) = target_model_id {
            if mid == Some(want_mid) && target_version_id.is_none() {
                return true;
            }
        }
    }
    false
}

pub async fn check_models(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<ModelCheckRequest>,
) -> Response {
    let (comfyui_path, extra_model_paths) = {
        let cfg = state.config.read().await;
        (cfg.comfyui_path.clone(), cfg.extra_model_paths.clone())
    };
    if comfyui_path.is_empty() && extra_model_paths.as_deref().unwrap_or("").trim().is_empty() {
        return Json(json!({ "installed": false, "matches": [] })).into_response();
    }

    let wanted_hashes: HashSet<String> = req
        .hashes
        .iter()
        .map(|h| h.trim().to_ascii_uppercase())
        .filter(|h| !h.is_empty())
        .collect();
    let wanted_names: HashSet<String> = req
        .filenames
        .iter()
        .filter_map(|f| {
            let base = f.rsplit(['/', '\\']).next().unwrap_or(f).trim();
            (!base.is_empty()).then(|| base.to_ascii_lowercase())
        })
        .collect();

    let res = tokio::task::spawn_blocking(move || {
        let mut matches = Vec::new();
        for &cat in CHECKABLE_MODEL_CATEGORIES {
            let Ok(files) = crate::commands::api::list_model_files_for_config(
                &comfyui_path,
                extra_model_paths.as_deref(),
                cat,
            ) else {
                continue;
            };
            for file in files {
                let mut matched_type: Option<&'static str> = None;
                if !wanted_hashes.is_empty() {
                    if let Some(sha) =
                        crate::model_hash_cache::cached_sha256_if_fresh(Path::new(&file.path))
                    {
                        let upper = sha.to_ascii_uppercase();
                        if wanted_hashes.contains(&upper) {
                            matched_type = Some("sha256");
                        } else if upper.len() >= 10 && wanted_hashes.contains(&upper[..10]) {
                            matched_type = Some("autov2");
                        }
                    }
                }
                if matched_type.is_none()
                    && (req.civitai_model_id.is_some() || req.civitai_version_id.is_some())
                    && sidecar_matches_civitai(
                        Path::new(&file.path),
                        req.civitai_model_id,
                        req.civitai_version_id,
                    )
                {
                    matched_type = Some("civitai_sidecar");
                }
                if matched_type.is_none() && !wanted_names.is_empty() {
                    let base = file
                        .filename
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(&file.filename)
                        .to_ascii_lowercase();
                    if wanted_names.contains(&base) {
                        matched_type = Some("filename");
                    }
                }
                if let Some(match_type) = matched_type {
                    matches.push(ModelCheckMatch {
                        category: file.category,
                        filename: file.filename,
                        match_type,
                    });
                }
            }
        }
        matches
    })
    .await;

    match res {
        Ok(matches) => Json(json!({
            "installed": !matches.is_empty(),
            "matches": matches,
        }))
        .into_response(),
        Err(e) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Model check task failed: {e}"),
        ),
    }
}

// ---------------------------------------------------------------------------
// 7. POST /api/v1/models/download & GET /api/v1/downloads
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct DownloadModelRequest {
    source: String,
    url: Option<String>,
    civitai_model_id: Option<u64>,
    civitai_version_id: Option<u64>,
    hf_repo: Option<String>,
    hf_path: Option<String>,
    category: Option<String>,
    filename: Option<String>,
    expected_sha256: Option<String>,
}

pub fn map_civitai_type_to_category(model_type: &str) -> &'static str {
    match model_type.trim().to_ascii_lowercase().as_str() {
        "checkpoint" => "checkpoints",
        "lora" | "locon" | "dora" => "loras",
        "vae" => "vae",
        "controlnet" => "controlnet",
        "textualinversion" | "embedding" => "embeddings",
        "upscaler" => "upscale_models",
        "poses" | "motionmodule" | "aestheticgradient" | "hypernetwork" => "checkpoints",
        _ => "checkpoints",
    }
}

fn update_bridge_download(
    filename: &str,
    category: &str,
    status: &str,
    downloaded: u64,
    total: u64,
    error: Option<String>,
) {
    let mut map = DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner());
    map.insert(
        filename.to_string(),
        BridgeDownloadStatus {
            filename: filename.to_string(),
            category: category.to_string(),
            status: status.to_string(),
            downloaded,
            total,
            error,
            updated_ms: now_ms(),
        },
    );
    if map.len() > 32 {
        let mut keys_by_time: Vec<(String, u64)> = map
            .iter()
            .filter(|(_, v)| v.status != "downloading")
            .map(|(k, v)| (k.clone(), v.updated_ms))
            .collect();
        keys_by_time.sort_by_key(|(_, ts)| *ts);
        for (k, _) in keys_by_time.into_iter().take(map.len() - 32) {
            map.remove(&k);
        }
    }
}

fn emit_download_progress(
    state: &Arc<AppState>,
    filename: &str,
    downloaded: u64,
    total: u64,
    done: bool,
) {
    let payload = json!({
        "filename": filename,
        "downloaded": downloaded,
        "total": total,
        "done": done,
    });
    state.broadcast("download:progress", payload);
    #[cfg(feature = "desktop")]
    {
        use tauri::Emitter;
        if let Ok(guard) = state.app_handle.try_lock() {
            if let Some(app) = guard.as_ref() {
                let _ = app.emit(
                    "download:progress",
                    crate::setup::DownloadProgress {
                        filename: filename.to_string(),
                        downloaded,
                        total,
                        done,
                    },
                );
            }
        }
    }
}

struct ResolvedDownload {
    url: String,
    category: String,
    filename: String,
    expected_sha256: Option<String>,
    trigger_words: Vec<String>,
    preview_url: Option<String>,
}

async fn resolve_civitai_download(
    state: &Arc<AppState>,
    req: &DownloadModelRequest,
) -> Result<ResolvedDownload, String> {
    let model_id = req
        .civitai_model_id
        .ok_or_else(|| "civitai_model_id is required for source='civitai'".to_string())?;
    let model = crate::commands::api::civitai_get_model_internal(state, model_id, None)
        .await
        .map_err(|e| e.to_string())?;

    let model_type = model
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("Checkpoint");
    let category = req
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| map_civitai_type_to_category(model_type))
        .to_string();

    let versions = model
        .get("modelVersions")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "CivitAI model has no versions".to_string())?;
    let version = if let Some(vid) = req.civitai_version_id {
        versions
            .iter()
            .find(|v| v.get("id").and_then(|id| id.as_u64()) == Some(vid))
            .ok_or_else(|| format!("CivitAI version {vid} not found on model {model_id}"))?
    } else {
        versions
            .first()
            .ok_or_else(|| "CivitAI model has no downloadable versions".to_string())?
    };

    let files = version
        .get("files")
        .and_then(|f| f.as_array())
        .ok_or_else(|| "CivitAI version has no files".to_string())?;
    let file = files
        .iter()
        .find(|f| f.get("primary").and_then(|p| p.as_bool()) == Some(true))
        .or_else(|| files.first())
        .ok_or_else(|| "CivitAI version has no downloadable files".to_string())?;

    let download_url = req
        .url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| file.get("downloadUrl").and_then(|v| v.as_str()))
        .ok_or_else(|| "CivitAI file is missing downloadUrl".to_string())?
        .to_string();

    let raw_name = req
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| file.get("name").and_then(|v| v.as_str()))
        .ok_or_else(|| "CivitAI file is missing name".to_string())?;
    let filename = raw_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw_name)
        .to_string();

    let expected_sha256 = req.expected_sha256.clone().or_else(|| {
        file.get("hashes")
            .and_then(|h| h.get("SHA256"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    });

    let trigger_words: Vec<String> = version
        .get("trainedWords")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::trim).filter(|s| !s.is_empty()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let preview_url = version
        .get("images")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|img| img.get("url"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Ok(ResolvedDownload {
        url: download_url,
        category,
        filename,
        expected_sha256,
        trigger_words,
        preview_url,
    })
}

async fn resolve_hf_download(
    state: &Arc<AppState>,
    req: &DownloadModelRequest,
) -> Result<ResolvedDownload, String> {
    let hf_repo = req
        .hf_repo
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "hf_repo is required for source='huggingface'".to_string())?;
    let tree = crate::commands::huggingface::list_huggingface_repo_files_internal(
        state,
        hf_repo.to_string(),
        None,
    )
    .await
    .map_err(|e| e.to_string())?;

    let target_file = if let Some(ref wanted) = req.hf_path {
        let w = wanted.trim();
        tree.files
            .iter()
            .find(|f| f.path == w || f.filename == w)
            .ok_or_else(|| format!("File '{w}' not found in {hf_repo}"))?
    } else if let Some(ref highlighted) = tree.highlighted_file {
        tree.files
            .iter()
            .find(|f| &f.path == highlighted)
            .or_else(|| tree.files.iter().find(|f| f.is_model_file))
            .ok_or_else(|| format!("No model files found in {hf_repo}"))?
    } else {
        tree.files
            .iter()
            .find(|f| f.is_model_file)
            .ok_or_else(|| format!("No model files found in {hf_repo}"))?
    };

    let category = req
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(target_file.suggested_category.as_str())
        .to_string();
    let filename = req
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(target_file.suggested_filename.as_str())
        .to_string();

    Ok(ResolvedDownload {
        url: req
            .url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| target_file.download_url.clone()),
        category,
        filename,
        expected_sha256: req
            .expected_sha256
            .clone()
            .or_else(|| target_file.sha256.clone()),
        trigger_words: Vec::new(),
        preview_url: None,
    })
}

pub async fn download_model(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<DownloadModelRequest>,
) -> Response {
    let source = req.source.trim().to_ascii_lowercase();
    let resolved = match source.as_str() {
        "civitai" => resolve_civitai_download(&state, &req).await,
        "huggingface" => resolve_hf_download(&state, &req).await,
        "direct" => {
            let url = req
                .url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "url is required for source='direct'".to_string());
            let category = req
                .category
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("checkpoints")
                .to_string();
            let filename = req
                .filename
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "filename is required for source='direct'".to_string());
            match (url, filename) {
                (Ok(u), Ok(f)) => Ok(ResolvedDownload {
                    url: u.to_string(),
                    category,
                    filename: f.to_string(),
                    expected_sha256: req.expected_sha256.clone(),
                    trigger_words: Vec::new(),
                    preview_url: None,
                }),
                (Err(e), _) | (_, Err(e)) => Err(e),
            }
        }
        other => Err(format!("Unsupported download source '{other}'")),
    };

    let resolved = match resolved {
        Ok(r) => r,
        Err(e) => return json_error(StatusCode::BAD_REQUEST, e),
    };

    if !reqwest::Url::parse(&resolved.url).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Download URL must use http or https",
        );
    }

    let (comfyui_path_cfg, extra_model_paths, hf_token) = {
        let cfg = state.config.read().await;
        if let Err(e) = crate::commands::api::validate_model_download_target(
            &cfg.comfyui_path,
            cfg.extra_model_paths.as_deref(),
            &resolved.category,
            &resolved.filename,
            None,
        ) {
            return json_error(StatusCode::BAD_REQUEST, e.to_string());
        }
        (
            cfg.comfyui_path.clone(),
            cfg.extra_model_paths.clone(),
            crate::comfyui::client::resolve_hf_token(Some(&cfg)),
        )
    };

    if let Some(ref expected_sha) = resolved.expected_sha256 {
        match crate::commands::api::find_existing_model_by_sha256_for_category(
            &comfyui_path_cfg,
            extra_model_paths.as_deref(),
            &resolved.category,
            None,
            expected_sha,
        )
        .await
        {
            Ok(Some(matched)) => {
                update_bridge_download(
                    &resolved.filename,
                    &resolved.category,
                    "deduplicated",
                    matched.size_bytes,
                    matched.size_bytes,
                    None,
                );
                emit_download_progress(
                    &state,
                    &resolved.filename,
                    matched.size_bytes,
                    matched.size_bytes,
                    true,
                );
                return Json(json!({
                    "ok": true,
                    "status": "deduplicated",
                    "filename": matched.relative_filename,
                    "category": resolved.category,
                    "trigger_words": resolved.trigger_words,
                    "preview_url": resolved.preview_url,
                }))
                .into_response();
            }
            Ok(None) => {}
            Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    }

    let comfyui_root = if comfyui_path_cfg.is_empty() {
        ".".to_string()
    } else {
        comfyui_path_cfg
    };
    let models_dir = Path::new(&comfyui_root)
        .join("models")
        .join(&resolved.category);
    if let Err(e) = tokio::fs::create_dir_all(&models_dir).await {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let dest = models_dir.join(&resolved.filename);
    let dl_client = match state.http_client_for_url(&resolved.url).await {
        Ok(c) => c,
        Err(e) => return json_error(StatusCode::BAD_REQUEST, e.to_string()),
    };

    if let Ok(true) = crate::comfyui::client::reuse_existing_model_download_with_hf(
        &dl_client,
        Some(&state.http_client_no_redirect),
        hf_token.as_deref(),
        &resolved.url,
        &dest,
        &resolved.filename,
        resolved.expected_sha256.as_deref(),
    )
    .await
    {
        update_bridge_download(&resolved.filename, &resolved.category, "reused", 1, 1, None);
        emit_download_progress(&state, &resolved.filename, 1, 1, true);
        return Json(json!({
            "ok": true,
            "status": "reused",
            "filename": resolved.filename,
            "category": resolved.category,
            "trigger_words": resolved.trigger_words,
            "preview_url": resolved.preview_url,
        }))
        .into_response();
    }

    let filename_resp = resolved.filename.clone();
    let category_resp = resolved.category.clone();
    let trigger_words_resp = resolved.trigger_words.clone();
    let preview_url_resp = resolved.preview_url.clone();

    update_bridge_download(
        &resolved.filename,
        &resolved.category,
        "downloading",
        0,
        0,
        None,
    );
    state.clear_download_cancel(&resolved.filename);

    let bg_state = Arc::clone(&state);
    tokio::spawn(async move {
        let civitai_key = if crate::comfyui::client::is_civitai_url(&resolved.url)
            && !crate::webserver::url_has_token_param(&resolved.url)
        {
            crate::commands::api::civitai_key_with_fallback(&bg_state, None).await
        } else {
            None
        };
        let part = crate::comfyui::client::partial_download_path(&dest);
        let url_key = crate::comfyui::client::redact_url_for_display(&resolved.url);
        let fname = resolved.filename.clone();
        let cat = resolved.category.clone();

        let dl_result = crate::download::download_resumable(
            &part,
            &url_key,
            &fname,
            crate::download::STALL_TIMEOUT,
            crate::download::RESPONSE_TIMEOUT,
            crate::download::MAX_TRANSIENT_RETRIES,
            |resume| {
                let dl_client = dl_client.clone();
                let no_redirect_client = bg_state.http_client_no_redirect.clone();
                let url = resolved.url.clone();
                let hf_token = hf_token.clone();
                let civitai_key = civitai_key.clone();
                async move {
                    crate::comfyui::client::send_model_download_request(
                        &dl_client,
                        &no_redirect_client,
                        &url,
                        hf_token.as_deref(),
                        civitai_key.as_deref(),
                        Some("MooshieUI/1.3.0"),
                        resume,
                    )
                    .await
                }
            },
            |resp| {
                if !resp.status().is_success() {
                    let status = resp.status();
                    return Err(crate::error::AppError::Other(
                        crate::comfyui::client::download_status_error_message(
                            &resolved.url,
                            status,
                        ),
                    ));
                }
                let content_type = resp
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_lowercase();
                crate::comfyui::client::reject_non_model_download_content_type(
                    &resolved.url,
                    &content_type,
                )
            },
            |downloaded, total| {
                update_bridge_download(&fname, &cat, "downloading", downloaded, total, None);
                emit_download_progress(&bg_state, &fname, downloaded, total, false);
            },
            || bg_state.is_download_cancelled(&fname),
        )
        .await;

        let res = match dl_result {
            Ok(res) => res,
            Err(e) => {
                if bg_state.is_download_cancelled(&fname) {
                    bg_state.clear_download_cancel(&fname);
                }
                update_bridge_download(&fname, &cat, "failed", 0, 0, Some(e.to_string()));
                emit_download_progress(&bg_state, &fname, 0, 0, true);
                return;
            }
        };

        let total = res.expected_len.unwrap_or(res.downloaded);
        if let Err(e) = crate::comfyui::client::finalize_partial_download(
            &part,
            &dest,
            &fname,
            res.downloaded,
            res.expected_len,
            resolved.expected_sha256.as_deref(),
        )
        .await
        {
            update_bridge_download(
                &fname,
                &cat,
                "failed",
                res.downloaded,
                total,
                Some(e.to_string()),
            );
            emit_download_progress(&bg_state, &fname, res.downloaded, total, true);
            return;
        }

        update_bridge_download(&fname, &cat, "done", res.downloaded, total, None);
        emit_download_progress(&bg_state, &fname, res.downloaded, total, true);
    });

    Json(json!({
        "ok": true,
        "status": "started",
        "filename": filename_resp,
        "category": category_resp,
        "trigger_words": trigger_words_resp,
        "preview_url": preview_url_resp,
    }))
    .into_response()
}

pub async fn list_downloads() -> Response {
    let mut items: Vec<BridgeDownloadStatus> = DOWNLOADS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    items.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms));
    Json(json!({ "ok": true, "downloads": items })).into_response()
}

// ---------------------------------------------------------------------------
// 8. POST /api/v1/gallery/lookup & POST /api/v1/gallery/reveal
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct GalleryLookupRequest {
    watermark_id_hex: Option<String>,
    image_base64: Option<String>,
}

fn encode_uri_component(name: &str) -> String {
    percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC).to_string()
}

pub async fn gallery_lookup(Json(req): Json<GalleryLookupRequest>) -> Response {
    let Some(dir) = crate::config::gallery_dir() else {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Cannot find gallery directory",
        );
    };

    if let Some(ref hex) = req.watermark_id_hex {
        let cleaned = hex.trim().trim_start_matches("0x").trim_start_matches("0X");
        let Ok(id) = u64::from_str_radix(cleaned, 16) else {
            return json_error(StatusCode::BAD_REQUEST, "Invalid watermark_id_hex");
        };
        let dir_clone = dir.clone();
        let found = tokio::task::spawn_blocking(move || {
            let path = crate::gallery_index::path_for_watermark(id, &dir_clone)?;
            let filename = path.file_name()?.to_string_lossy().into_owned();
            let meta = crate::metadata::read_file_metadata(&path);
            Some((filename, meta))
        })
        .await;

        return match found {
            Ok(Some((filename, meta))) => {
                let enc = encode_uri_component(&filename);
                Json(json!({
                    "found": true,
                    "filename": filename,
                    "match_source": "watermark",
                    "watermark_id_hex": format!("0x{id:014x}"),
                    "metadata": meta,
                    "thumbnail_url": format!("/api/v1/gallery/thumbnail/{enc}"),
                    "file_url": format!("/api/v1/gallery/file/{enc}"),
                }))
                .into_response()
            }
            Ok(None) => Json(json!({ "found": false })).into_response(),
            Err(e) => json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Gallery lookup task failed: {e}"),
            ),
        };
    }

    let Some(ref b64) = req.image_base64 else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Provide watermark_id_hex or image_base64",
        );
    };
    let bytes = match decode_base64_payload(b64) {
        Ok(b) => b,
        Err(e) => return json_error(StatusCode::BAD_REQUEST, e),
    };
    if sniff_image_bytes(&bytes).is_none() {
        return json_error(StatusCode::BAD_REQUEST, "Invalid image bytes");
    }

    let dir_clone = dir.clone();
    let recovered = tokio::task::spawn_blocking(move || {
        crate::watermark::recover_with_path(&bytes, &dir_clone)
    })
    .await;

    match recovered {
        Ok(Some(matched)) => {
            let filename = matched
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned());
            let enc = filename.as_deref().map(encode_uri_component);
            Json(json!({
                "found": filename.is_some(),
                "filename": filename,
                "match_source": matched.source,
                "watermark_id_hex": matched.watermark_id.map(|id| format!("0x{id:014x}")),
                "metadata": matched.metadata,
                "thumbnail_url": enc.as_deref().map(|e| format!("/api/v1/gallery/thumbnail/{e}")),
                "file_url": enc.as_deref().map(|e| format!("/api/v1/gallery/file/{e}")),
            }))
            .into_response()
        }
        Ok(None) => Json(json!({ "found": false })).into_response(),
        Err(e) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Gallery lookup task failed: {e}"),
        ),
    }
}

#[derive(Deserialize)]
pub struct GalleryRevealRequest {
    filename: String,
}

pub async fn gallery_reveal(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<GalleryRevealRequest>,
) -> Response {
    let filename = req.filename.trim().to_string();
    if !crate::commands::api::is_single_safe_filename(&filename) {
        return json_error(StatusCode::BAD_REQUEST, "Invalid gallery filename");
    }
    let Some(dir) = crate::config::gallery_dir() else {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Cannot find gallery directory",
        );
    };
    if let Err(e) = resolve_gallery_path(&dir, &filename) {
        return json_error(StatusCode::NOT_FOUND, e);
    }

    emit_to_frontend(
        &state,
        "mooshieui:extension-action",
        json!({
            "kind": "reveal_gallery",
            "filename": filename,
        }),
        true,
    )
    .await;

    Json(json!({ "ok": true, "filename": filename })).into_response()
}

// ---------------------------------------------------------------------------
// 9. GET /api/v1/gallery/recent, /thumbnail/{filename}, /file/{filename}
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct RecentGalleryQuery {
    limit: Option<usize>,
}

pub async fn gallery_recent(Query(query): Query<RecentGalleryQuery>) -> Response {
    let limit = query.limit.unwrap_or(12).clamp(1, 24);
    let entries = match crate::commands::api::list_gallery_image_entries_core().await {
        Ok(e) => e,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };

    let items: Vec<Value> = entries
        .into_iter()
        .take(limit)
        .map(|entry| {
            let enc = encode_uri_component(&entry.filename);
            let is_video = entry.filename.to_ascii_lowercase().ends_with(".mp4");
            json!({
                "filename": entry.filename,
                "is_video": is_video,
                "created_at": entry.modified_ms,
                "size_bytes": entry.size_bytes,
                "thumbnail_url": format!("/api/v1/gallery/thumbnail/{enc}"),
                "file_url": format!("/api/v1/gallery/file/{enc}"),
            })
        })
        .collect();

    Json(json!({ "ok": true, "items": items })).into_response()
}

pub async fn gallery_thumbnail(AxumPath(filename): AxumPath<String>) -> Response {
    if !crate::commands::api::is_single_safe_filename(&filename) {
        return json_error(StatusCode::BAD_REQUEST, "Invalid filename");
    }
    let Some(dir) = crate::config::gallery_dir() else {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Cannot find gallery directory",
        );
    };
    let res = tokio::task::spawn_blocking(move || {
        #[cfg(feature = "desktop")]
        if crate::linked_folders::is_token(&filename) {
            return crate::commands::api::resolve_desktop_gallery_path(&dir, &filename)
                .map_err(|e| format!("{e}: {filename}"))
                .and_then(|path| crate::commands::api::generate_thumbnail_at(&path, 256));
        }
        crate::commands::api::generate_thumbnail(&dir, &filename, 256)
    })
    .await;

    match res {
        Ok(Ok(bytes)) => (
            StatusCode::OK,
            [
                (CONTENT_TYPE, "image/webp"),
                (CACHE_CONTROL, "private, max-age=300"),
            ],
            bytes,
        )
            .into_response(),
        Ok(Err(e)) => json_error(StatusCode::NOT_FOUND, e),
        Err(e) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Thumbnail task failed: {e}"),
        ),
    }
}

#[derive(Deserialize)]
pub struct GalleryFileQuery {
    format: Option<String>,
}

pub async fn gallery_file(
    AxumPath(filename): AxumPath<String>,
    Query(query): Query<GalleryFileQuery>,
) -> Response {
    if !crate::commands::api::is_single_safe_filename(&filename) {
        return json_error(StatusCode::BAD_REQUEST, "Invalid filename");
    }
    let Some(dir) = crate::config::gallery_dir() else {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Cannot find gallery directory",
        );
    };
    let want_png = query
        .format
        .as_deref()
        .is_some_and(|f| f.eq_ignore_ascii_case("png"));

    if want_png && !filename.to_ascii_lowercase().ends_with(".mp4") {
        let path = match resolve_gallery_path(&dir, &filename) {
            Ok(p) => p,
            Err(e) => return json_error(StatusCode::NOT_FOUND, e),
        };
        let lower = filename.to_ascii_lowercase();
        let bytes = if lower.ends_with(".jxl") || lower.ends_with(".webp") {
            match crate::commands::api::load_gallery_image_png_from_dir(&dir, &filename).await {
                Ok(b) => b,
                Err(_) => {
                    // Fallback when file lives in a desktop linked folder.
                    let raw = match tokio::fs::read(&path).await {
                        Ok(b) => b,
                        Err(e) => return json_error(StatusCode::NOT_FOUND, e.to_string()),
                    };
                    tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
                        let img = crate::commands::api::decode_gallery_image(&raw)?;
                        let mut buf = std::io::Cursor::new(Vec::new());
                        img.write_to(&mut buf, image::ImageFormat::Png)
                            .map_err(|e| format!("PNG encode failed: {e}"))?;
                        Ok(buf.into_inner())
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r)
                    .unwrap_or_default()
                }
            }
        } else {
            match tokio::fs::read(&path).await {
                Ok(b) => b,
                Err(e) => return json_error(StatusCode::NOT_FOUND, e.to_string()),
            }
        };
        if bytes.is_empty() {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to load gallery PNG bytes",
            );
        }
        return (
            StatusCode::OK,
            [
                (CONTENT_TYPE, "image/png"),
                (CACHE_CONTROL, "private, no-store"),
            ],
            bytes,
        )
            .into_response();
    }

    let path = match resolve_gallery_path(&dir, &filename) {
        Ok(p) => p,
        Err(e) => return json_error(StatusCode::NOT_FOUND, e),
    };
    let bytes = match tokio::fs::read(&path).await {
        Ok(b) => b,
        Err(e) => return json_error(StatusCode::NOT_FOUND, e.to_string()),
    };
    let lower = filename.to_ascii_lowercase();
    let content_type = if lower.ends_with(".mp4") {
        "video/mp4"
    } else if lower.ends_with(".jxl") {
        "image/jxl"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "image/png"
    };
    (
        StatusCode::OK,
        [
            (CONTENT_TYPE, content_type),
            (CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// 10. GET /api/v1/queue, GET /api/v1/queue/preview/{prompt_id}, POST /api/v1/queue/cancel
// ---------------------------------------------------------------------------

pub async fn get_queue(AxumState(state): AxumState<Arc<AppState>>) -> Response {
    let queued_prompt_ids: Vec<String> = {
        let q = state.prompt_queue.queue.read().unwrap();
        q.iter().map(|(id, _)| id.clone()).collect()
    };
    let comfy_queue_total = state
        .get_queue_info()
        .await
        .ok()
        .map(|info| info.queue_running.len() + info.queue_pending.len())
        .unwrap_or(0);
    let current_progress = state.current_progress.lock().ok().and_then(|g| g.clone());
    let active_jobs = crate::mcp::jobs::active();
    let recent_jobs = crate::mcp::jobs::recent(6);

    let queue_total = queued_prompt_ids
        .len()
        .max(comfy_queue_total)
        .max(active_jobs.len());
    let generating = queue_total > 0 || current_progress.is_some();

    let latest_preview_prompt_id = {
        let previews = state.last_preview_by_prompt.read().unwrap();
        current_progress
            .as_ref()
            .and_then(|p| {
                (!p.prompt_id.is_empty() && previews.contains_key(&p.prompt_id))
                    .then(|| p.prompt_id.clone())
            })
            .or_else(|| {
                queued_prompt_ids
                    .iter()
                    .find(|id| previews.contains_key(*id))
                    .cloned()
            })
    };

    Json(json!({
        "ok": true,
        "generating": generating,
        "queue_total": queue_total,
        "queued_prompt_ids": queued_prompt_ids,
        "current_progress": current_progress,
        "latest_preview_prompt_id": latest_preview_prompt_id,
        "active_jobs": active_jobs,
        "recent_jobs": recent_jobs,
    }))
    .into_response()
}

pub async fn get_queue_preview(
    AxumState(state): AxumState<Arc<AppState>>,
    AxumPath(prompt_id): AxumPath<String>,
) -> Response {
    let temp_filename = {
        let previews = state.last_preview_by_prompt.read().unwrap();
        let resolved = state.prompt_queue.resolve_alias(&prompt_id);
        previews
            .get(&prompt_id)
            .or_else(|| previews.get(&resolved))
            .cloned()
    };
    let Some(temp_name) = temp_filename else {
        return json_error(StatusCode::NOT_FOUND, "No preview available for prompt");
    };
    let Some(bytes) = crate::temp_images::load(&temp_name) else {
        return json_error(StatusCode::NOT_FOUND, "Preview temp file expired");
    };
    let content_type = sniff_image_bytes(&bytes)
        .map(|(_, mime)| mime)
        .unwrap_or("image/png");
    (
        StatusCode::OK,
        [(CONTENT_TYPE, content_type), (CACHE_CONTROL, "no-store")],
        bytes,
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct CancelQueueRequest {
    job_id: Option<String>,
    prompt_id: Option<String>,
    #[serde(default)]
    all: bool,
}

pub async fn cancel_queue(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<CancelQueueRequest>,
) -> Response {
    if let Some(ref job_id) = req.job_id {
        return match crate::mcp::jobs::cancel(&state, job_id).await {
            Ok(job) => Json(json!({ "ok": true, "job": job })).into_response(),
            Err(e) => json_error(StatusCode::BAD_REQUEST, e),
        };
    }
    if req.all {
        if let Err(e) = state.interrupt_user_prompts(None).await {
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        return Json(json!({ "ok": true, "cancelled": "all" })).into_response();
    }
    if let Some(ref prompt_id) = req.prompt_id {
        if let Err(e) = state.interrupt_prompt(Some(prompt_id.as_str())).await {
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        return Json(json!({ "ok": true, "cancelled": prompt_id })).into_response();
    }
    if let Err(e) = state.interrupt_user_prompts(None).await {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    Json(json!({ "ok": true, "cancelled": "all" })).into_response()
}

// ---------------------------------------------------------------------------
// 11. GET /api/v1/setups, POST /api/v1/generate, GET /api/v1/generate/{job_id}
// ---------------------------------------------------------------------------

pub async fn list_setups() -> Response {
    let setups: Vec<Value> = crate::mcp::setups::list()
        .into_iter()
        .map(|s| {
            let p = &s.params;
            json!({
                "model": s.model,
                "mode": p.mode,
                "width": p.width,
                "height": p.height,
                "is_novelai": crate::mcp::setups::is_novelai(p),
                "last_used_ms": s.last_used_ms,
            })
        })
        .collect();
    Json(json!({ "ok": true, "setups": setups })).into_response()
}

#[derive(Deserialize)]
pub struct BridgeGenerateRequest {
    prompt: String,
    negative_prompt: Option<String>,
    model: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    steps: Option<u32>,
    cfg: Option<f64>,
    seed: Option<i64>,
}

pub async fn generate(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<BridgeGenerateRequest>,
) -> Response {
    let setups = crate::mcp::setups::list();
    let setup = match crate::mcp::setups::find(
        &setups,
        req.model.as_deref(),
        crate::mcp::setups::Purpose::Generate,
    ) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::BAD_REQUEST, e),
    };

    let overrides = crate::mcp::setups::Overrides {
        prompt: req.prompt,
        negative_prompt: req.negative_prompt,
        width: req.width,
        height: req.height,
        steps: req.steps,
        cfg: req.cfg,
        seed: req.seed,
        ..Default::default()
    };
    let params = match crate::mcp::setups::apply(&setup.params, &overrides) {
        Ok(p) => p,
        Err(e) => return json_error(StatusCode::BAD_REQUEST, e),
    };

    let rx = crate::mcp::jobs::start(state, params);
    let job = rx.borrow().clone();
    Response::builder()
        .status(StatusCode::ACCEPTED)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "ok": true, "job": job }).to_string()))
        .unwrap()
}

pub async fn get_job(AxumPath(job_id): AxumPath<String>) -> Response {
    let Some(rx) = crate::mcp::jobs::get(&job_id) else {
        return json_error(StatusCode::NOT_FOUND, format!("No job '{job_id}'"));
    };
    let job = rx.borrow().clone();
    Json(json!({ "ok": true, "job": job })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_supported_image_formats_and_rejects_html() {
        assert_eq!(
            sniff_image_bytes(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
            Some(("png", "image/png"))
        );
        assert_eq!(
            sniff_image_bytes(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(("jpg", "image/jpeg"))
        );
        assert_eq!(
            sniff_image_bytes(b"RIFF\x00\x00\x00\x00WEBP"),
            Some(("webp", "image/webp"))
        );
        assert_eq!(sniff_image_bytes(b"GIF89a"), Some(("gif", "image/gif")));
        assert_eq!(
            sniff_image_bytes(&[0xFF, 0x0A, 0x00]),
            Some(("jxl", "image/jxl"))
        );
        assert_eq!(sniff_image_bytes(b"<!DOCTYPE html><html>"), None);
        assert_eq!(sniff_image_bytes(b"<svg></svg>"), None);
        assert_eq!(sniff_image_bytes(b""), None);
    }

    #[test]
    fn maps_civitai_model_types_to_valid_categories() {
        for (input, expected) in [
            ("Checkpoint", "checkpoints"),
            ("LORA", "loras"),
            ("LoCon", "loras"),
            ("DoRA", "loras"),
            ("VAE", "vae"),
            ("Controlnet", "controlnet"),
            ("TextualInversion", "embeddings"),
            ("Upscaler", "upscale_models"),
            ("SomethingElse", "checkpoints"),
        ] {
            let cat = map_civitai_type_to_category(input);
            assert_eq!(cat, expected);
            assert!(
                !crate::commands::api::category_subdirs(cat).is_empty(),
                "category {cat} must be valid"
            );
        }
    }

    #[test]
    fn sanitizes_filenames_safely() {
        assert_eq!(
            sanitize_stem(Some("../../evil/foo.bar.png"), "fallback"),
            "foo_bar"
        );
        assert_eq!(sanitize_stem(Some("..."), "fallback"), "fallback");
        assert_eq!(sanitize_stem(None, "fallback"), "fallback");
    }
}
