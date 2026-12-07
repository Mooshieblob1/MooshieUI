//! SAM3 click-to-select & text-prompted segmentation command shared by desktop
//! and browser mode.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(feature = "desktop")]
use tauri::State;

use crate::comfyui::client::is_safe_view_target;
use crate::comfyui::gpu_manager::{GpuWorker, WorkerStatus};
use crate::error::AppError;
use crate::state::AppState;
use crate::templates::sam3::{self, Sam3Point, SAM3_DEFAULT_MODEL, SAM3_OUTPUT_NODE_ID};

const MAX_INPUT_BYTES: usize = 40 * 1024 * 1024;
const MAX_MASK_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
const POLL_TIMEOUT: Duration = Duration::from_secs(120);
const POLL_INTERVAL: Duration = Duration::from_millis(200);
const DEFAULT_REFINE_ITERATIONS: i32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Sam3MaskResult {
    pub mask_base64: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sam3OutputRef {
    pub filename: String,
    pub subfolder: String,
    pub folder_type: String,
}

/// Decode base64 image data (accepting optional `data:...;base64,` URI prefix)
/// and normalize to PNG bytes for ComfyUI `LoadImage`.
pub(crate) fn decode_image_as_png(raw: &str) -> Result<Vec<u8>, AppError> {
    let payload = raw
        .trim()
        .split_once(";base64,")
        .map(|(_, b64)| b64)
        .unwrap_or_else(|| raw.trim());
    if payload.is_empty() {
        return Err(AppError::Other("Image data is empty.".into()));
    }
    if payload.len() > MAX_INPUT_BYTES / 3 * 4 + 4 {
        return Err(AppError::Other("The image is larger than 40 MiB.".into()));
    }
    let bytes = STANDARD
        .decode(payload)
        .map_err(|e| AppError::Other(format!("Invalid base64 image data: {e}")))?;

    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        // Validate header/dimensions quickly by decoding or checking PNG signature.
        image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .map_err(|e| AppError::Other(format!("Invalid PNG image: {e}")))?;
        return Ok(bytes);
    }

    let decoded = image::load_from_memory(&bytes)
        .map_err(|e| AppError::Other(format!("Unsupported or invalid image format: {e}")))?;
    let mut cursor = Cursor::new(Vec::new());
    decoded
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| AppError::Other(format!("Failed to encode image as PNG: {e}")))?;
    Ok(cursor.into_inner())
}

fn path_basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Match requested SAM3 checkpoint against ComfyUI's `models/checkpoints` list.
pub(crate) fn resolve_sam3_checkpoint(
    requested: Option<&str>,
    installed: &[String],
) -> Result<String, AppError> {
    let target = requested
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(SAM3_DEFAULT_MODEL);

    if let Some(exact) = installed.iter().find(|entry| entry.as_str() == target) {
        return Ok(exact.clone());
    }
    let target_base = path_basename(target);
    if let Some(base_match) = installed
        .iter()
        .find(|entry| path_basename(entry) == target_base)
    {
        return Ok(base_match.clone());
    }
    let target_lower = target_base.to_ascii_lowercase();
    if let Some(ci_match) = installed
        .iter()
        .find(|entry| path_basename(entry).to_ascii_lowercase() == target_lower)
    {
        return Ok(ci_match.clone());
    }

    Err(AppError::Other(format!(
        "SAM3 model '{}' was not found in models/checkpoints. Download it from the Magic Select bar or install it in Settings -> Models.",
        target
    )))
}

fn describe_history_error(status: &Value) -> String {
    let messages = status
        .get("messages")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();

    for message in messages {
        if let Some(payload) = message.get(1) {
            if let Some(text) = payload
                .get("exception_message")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let node_type = payload
                    .get("node_type")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                return match node_type {
                    Some(node) => format!("{node}: {text}"),
                    None => text.to_string(),
                };
            }
        }
    }
    "no error detail reported".to_string()
}

/// Interpret one `/history/{prompt_id}` response for a SAM3 prompt.
/// Returns `None` while the prompt is still running.
pub(crate) fn parse_sam3_history_output(
    history: &Value,
    prompt_id: &str,
) -> Option<Result<Sam3OutputRef, String>> {
    let entry = history.get(prompt_id)?;
    let status = entry.get("status");

    let status_str = status
        .and_then(|s| s.get("status_str"))
        .and_then(Value::as_str);
    if status_str == Some("error") {
        return Some(Err(format!(
            "SAM3 segmentation failed in ComfyUI: {}",
            status.map(describe_history_error).unwrap_or_default()
        )));
    }

    let completed = status
        .and_then(|s| s.get("completed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let outputs = entry.get("outputs");
    let has_outputs = outputs
        .and_then(Value::as_object)
        .is_some_and(|o| !o.is_empty());

    if !completed && !has_outputs {
        return None;
    }

    let first_image = outputs
        .and_then(|o| o.get(SAM3_OUTPUT_NODE_ID))
        .and_then(|n| n.get("images"))
        .and_then(Value::as_array)
        .and_then(|arr| arr.first());

    let Some(img) = first_image else {
        return Some(Err(
            "SAM3 segmentation finished without producing a mask image.".to_string(),
        ));
    };

    let filename = img
        .get("filename")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let subfolder = img
        .get("subfolder")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let folder_type = img
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("temp")
        .trim();

    if !matches!(folder_type, "temp" | "output") || !is_safe_view_target(filename, subfolder) {
        return Some(Err(
            "ComfyUI returned an invalid SAM3 mask path.".to_string()
        ));
    }

    Some(Ok(Sam3OutputRef {
        filename: filename.to_string(),
        subfolder: subfolder.to_string(),
        folder_type: folder_type.to_string(),
    }))
}

async fn resolve_target_worker(
    state: &Arc<AppState>,
    worker_id: Option<u32>,
) -> Result<std::sync::Arc<GpuWorker>, AppError> {
    crate::comfyui::process::mark_legacy_worker_idle(state).await;

    if let Some(id) = worker_id {
        let worker = state
            .gpu_manager
            .worker(id)
            .ok_or_else(|| AppError::Other(format!("Unknown GPU worker {id}")))?;
        let status = *worker.status.read().await;
        if status == WorkerStatus::Disabled {
            return Err(AppError::ConnectionFailed(format!(
                "GPU worker '{}' is disabled.",
                worker.label()
            )));
        }
        if worker.is_remote() && matches!(status, WorkerStatus::Stopped | WorkerStatus::Error) {
            let _ = crate::comfyui::process::probe_and_attach_remote_worker(state, &worker).await;
        }
        let status = *worker.status.read().await;
        if !matches!(status, WorkerStatus::Idle | WorkerStatus::Running) {
            return Err(AppError::ConnectionFailed(format!(
                "GPU worker '{}' is not ready.",
                worker.label()
            )));
        }
        return Ok(worker);
    }

    state.gpu_manager.first_ready_worker().await.ok_or_else(|| {
        AppError::ConnectionFailed("No ComfyUI worker is ready. Start ComfyUI first.".into())
    })
}

async fn poll_for_mask_output(
    state: &AppState,
    worker_id: u32,
    prompt_id: &str,
) -> Result<Sam3OutputRef, AppError> {
    let deadline = tokio::time::Instant::now() + POLL_TIMEOUT;
    loop {
        let history = state
            .gpu_manager
            .get_history_from_worker(worker_id, prompt_id)
            .await?;

        if let Some(outcome) = parse_sam3_history_output(&history, prompt_id) {
            return outcome.map_err(AppError::Other);
        }

        if tokio::time::Instant::now() >= deadline {
            return Err(AppError::Other(
                "SAM3 segmentation timed out waiting for ComfyUI.".to_string(),
            ));
        }

        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn fetch_mask_png(
    state: &AppState,
    worker: &GpuWorker,
    output: &Sam3OutputRef,
) -> Result<Vec<u8>, AppError> {
    let url = format!("{}/view", worker.base_url());
    let mut resp = worker
        .apply_auth(
            state
                .http_client
                .get(&url)
                .query(&[
                    ("filename", output.filename.as_str()),
                    ("subfolder", output.subfolder.as_str()),
                    ("type", output.folder_type.as_str()),
                ])
                .timeout(Duration::from_secs(60)),
        )
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::ApiError {
            status,
            message: crate::http_error::readable_body("ComfyUI", status, &body),
        });
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if bytes.len() + chunk.len() > MAX_MASK_OUTPUT_BYTES {
            return Err(AppError::Other("SAM3 mask output exceeded 64 MiB.".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(crate) async fn segment_image(
    state: &Arc<AppState>,
    image_base64: String,
    positive_points: Vec<Sam3Point>,
    negative_points: Vec<Sam3Point>,
    text_prompt: Option<String>,
    threshold: Option<f64>,
    model_name: Option<String>,
    worker_id: Option<u32>,
) -> Result<Sam3MaskResult, AppError> {
    let clean_text = text_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if positive_points.is_empty() && negative_points.is_empty() && clean_text.is_none() {
        return Err(AppError::Other(
            "Provide at least one positive/negative point or a text prompt for SAM3.".into(),
        ));
    }

    let png_bytes = decode_image_as_png(&image_base64)?;
    let worker = resolve_target_worker(state, worker_id).await?;
    let wid = worker.id;

    let object_info = match state
        .api_get_for_worker(Some(wid), "/object_info/SAM3_Detect")
        .await
    {
        Ok(val) => val,
        Err(AppError::ConnectionFailed(msg)) => return Err(AppError::ConnectionFailed(msg)),
        Err(_) => return Err(AppError::Other(
            "SAM3_Detect requires ComfyUI v0.46.2 or newer. Update ComfyUI in Settings -> Paths."
                .into(),
        )),
    };
    if !crate::commands::api::node_info_matches(&object_info, "SAM3_Detect", None) {
        return Err(AppError::Other(
            "SAM3_Detect requires ComfyUI v0.46.2 or newer. Update ComfyUI in Settings -> Paths."
                .into(),
        ));
    }

    let installed_checkpoints = state
        .get_models_list_for_worker("checkpoints", Some(wid))
        .await?;
    let resolved_checkpoint =
        resolve_sam3_checkpoint(model_name.as_deref(), &installed_checkpoints)?;

    let upload_filename = format!("mooshie_sam3_in_{}.png", uuid::Uuid::new_v4());
    let upload = state
        .upload_image_from_bytes_for_worker(png_bytes, upload_filename, Some(wid))
        .await?;
    let input_ref = if upload.subfolder.is_empty() {
        upload.name.clone()
    } else {
        format!("{}/{}", upload.subfolder, upload.name)
    };

    let workflow = sam3::build(
        &input_ref,
        &positive_points,
        &negative_points,
        clean_text.as_deref(),
        threshold.unwrap_or(0.5),
        DEFAULT_REFINE_ITERATIONS,
        &resolved_checkpoint,
    );

    let client_id = format!("{}-sam3", state.client_id);
    let submit = state
        .gpu_manager
        .submit_prompt_to_worker_tracked(wid, workflow, &client_id)
        .await;
    let (submitted_wid, response, reserved_by_us) = match submit {
        Ok(tuple) => tuple,
        Err(err) => {
            crate::novelai::cleanup_local_comfy_input(state, &upload.name).await;
            return Err(err);
        }
    };

    let poll_result = poll_for_mask_output(state, submitted_wid, &response.prompt_id).await;
    if reserved_by_us {
        state
            .gpu_manager
            .mark_worker_error_then_idle(submitted_wid)
            .await;
    }

    let mask_fetch_result = match poll_result {
        Ok(output_ref) => fetch_mask_png(state, &worker, &output_ref).await,
        Err(err) => Err(err),
    };

    crate::novelai::cleanup_local_comfy_input(state, &upload.name).await;

    let mask_bytes = mask_fetch_result?;
    let decoded = image::load_from_memory(&mask_bytes)
        .map_err(|e| AppError::Other(format!("Failed to decode SAM3 mask PNG: {e}")))?;

    Ok(Sam3MaskResult {
        mask_base64: STANDARD.encode(&mask_bytes),
        width: decoded.width(),
        height: decoded.height(),
    })
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn sam3_segment_image(
    state: State<'_, Arc<AppState>>,
    image_base64: String,
    positive_points: Vec<Sam3Point>,
    negative_points: Vec<Sam3Point>,
    text_prompt: Option<String>,
    threshold: Option<f64>,
    model_name: Option<String>,
    worker_id: Option<u32>,
) -> Result<Sam3MaskResult, AppError> {
    segment_image(
        state.inner(),
        image_base64,
        positive_points,
        negative_points,
        text_prompt,
        threshold,
        model_name,
        worker_id,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decode_image_as_png_strips_data_uri_and_validates() {
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([255, 0, 0, 255]),
        ));
        let mut raw = Cursor::new(Vec::new());
        img.write_to(&mut raw, image::ImageFormat::Png).unwrap();
        let b64 = STANDARD.encode(raw.into_inner());
        let data_uri = format!("data:image/png;base64,{b64}");

        let out = decode_image_as_png(&data_uri).unwrap();
        assert!(out.starts_with(b"\x89PNG\r\n\x1a\n"));

        assert!(decode_image_as_png("").is_err());
        assert!(decode_image_as_png("not_valid_base64!!!").is_err());
    }

    #[test]
    fn resolve_sam3_checkpoint_matches_exact_or_subfolder_basename() {
        let installed = vec![
            "illustrious/model.safetensors".to_string(),
            "sam3/sam3.1_multiplex_fp16.safetensors".to_string(),
        ];

        assert_eq!(
            resolve_sam3_checkpoint(None, &installed).unwrap(),
            "sam3/sam3.1_multiplex_fp16.safetensors"
        );
        assert_eq!(
            resolve_sam3_checkpoint(Some("sam3.1_multiplex_fp16.safetensors"), &installed).unwrap(),
            "sam3/sam3.1_multiplex_fp16.safetensors"
        );
        assert!(resolve_sam3_checkpoint(Some("missing.safetensors"), &installed).is_err());
    }

    #[test]
    fn parse_sam3_history_output_handles_pending_completed_and_error() {
        assert!(parse_sam3_history_output(&json!({}), "p1").is_none());

        let pending = json!({
            "p1": { "status": { "status_str": "success", "completed": false }, "outputs": {} }
        });
        assert!(parse_sam3_history_output(&pending, "p1").is_none());

        let failed = json!({
            "p1": {
                "status": {
                    "status_str": "error",
                    "messages": [["execution_error", { "node_type": "SAM3_Detect", "exception_message": "Out of memory" }]]
                }
            }
        });
        let err = parse_sam3_history_output(&failed, "p1")
            .unwrap()
            .unwrap_err();
        assert!(err.contains("SAM3_Detect: Out of memory"), "{err}");

        let ok = json!({
            "p1": {
                "status": { "status_str": "success", "completed": true },
                "outputs": {
                    "6": {
                        "images": [{ "filename": "ComfyUI_temp_abc_00001_.png", "subfolder": "", "type": "temp" }]
                    }
                }
            }
        });
        assert_eq!(
            parse_sam3_history_output(&ok, "p1").unwrap().unwrap(),
            Sam3OutputRef {
                filename: "ComfyUI_temp_abc_00001_.png".to_string(),
                subfolder: "".to_string(),
                folder_type: "temp".to_string(),
            }
        );
    }

    #[test]
    fn parse_sam3_history_output_rejects_unsafe_paths() {
        let bad = json!({
            "p1": {
                "status": { "status_str": "success", "completed": true },
                "outputs": {
                    "6": {
                        "images": [{ "filename": "../secret.png", "subfolder": "", "type": "temp" }]
                    }
                }
            }
        });
        assert!(parse_sam3_history_output(&bad, "p1").unwrap().is_err());
    }
}
