use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::GenericImageView;
use serde::Serialize;
use serde_json::{json, Value};
#[cfg(feature = "desktop")]
use std::sync::Arc;
#[cfg(feature = "desktop")]
use tauri::State;
use tokio::sync::broadcast::error::RecvError;

use crate::error::AppError;
use crate::state::AppState;

const BG_REMOVAL_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Serialize)]
pub struct BgRemovalStatus {
    pub available: bool,
    pub missing_nodes: Vec<String>,
    pub models: Vec<String>,
    pub has_birefnet: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BgRemovalResult {
    pub image_base64: String,
    pub width: u32,
    pub height: u32,
    pub model: String,
    pub gallery_filename: Option<String>,
}

fn missing_nodes_for_info(info: &Value) -> Vec<String> {
    crate::templates::bg_removal::REQUIRED_NODES
        .iter()
        .filter(|class| !crate::commands::api::node_info_matches(info, class, None))
        .map(|class| (*class).to_string())
        .collect()
}

fn worker_models(info: &Value) -> Vec<String> {
    crate::commands::music::model_names(info, "LoadBackgroundRemovalModel", "bg_removal_name")
}

/// Evaluate ComfyUI v0.50.0 background removal readiness across worker
/// `/object_info` payloads.
pub fn worker_status(infos: &[(u32, Value)]) -> BgRemovalStatus {
    if infos.is_empty() {
        return BgRemovalStatus {
            available: false,
            missing_nodes: crate::templates::bg_removal::REQUIRED_NODES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            models: Vec::new(),
            has_birefnet: false,
        };
    }

    let best = infos
        .iter()
        .map(|(_, info)| {
            let missing = missing_nodes_for_info(info);
            let models = worker_models(info);
            let has_birefnet = models
                .iter()
                .any(|m| crate::templates::splat::is_birefnet(m));
            (missing, models, has_birefnet)
        })
        .min_by_key(|(missing, models, has_birefnet)| {
            (missing.len(), !*has_birefnet, models.is_empty())
        })
        .unwrap();

    let (missing_nodes, models, has_birefnet) = best;
    BgRemovalStatus {
        available: missing_nodes.is_empty(),
        missing_nodes,
        models,
        has_birefnet,
    }
}

fn match_model<'a>(models: &'a [String], requested: &str) -> Option<&'a String> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return None;
    }
    models
        .iter()
        .find(|m| m.as_str() == trimmed)
        .or_else(|| models.iter().find(|m| m.eq_ignore_ascii_case(trimmed)))
        .or_else(|| {
            let req_name = trimmed.replace('\\', "/");
            let req_base = req_name.rsplit('/').next().unwrap_or(&req_name);
            models.iter().find(|m| {
                let norm = m.replace('\\', "/");
                norm.rsplit('/')
                    .next()
                    .unwrap_or(&norm)
                    .eq_ignore_ascii_case(req_base)
            })
        })
}

fn select_worker_and_model(
    infos: &[(u32, Value)],
    requested_model: Option<&str>,
) -> Result<(u32, String), AppError> {
    if infos.is_empty() {
        return Err(AppError::Other(
            "No running GPU worker is available for background removal.".into(),
        ));
    }

    let ready: Vec<(u32, Vec<String>)> = infos
        .iter()
        .filter_map(|(wid, info)| {
            let missing = missing_nodes_for_info(info);
            if missing.is_empty() {
                Some((*wid, worker_models(info)))
            } else {
                None
            }
        })
        .collect();

    if ready.is_empty() {
        let fewest_missing = infos
            .iter()
            .map(|(_, info)| missing_nodes_for_info(info))
            .min_by_key(|m| m.len())
            .unwrap_or_default();
        return Err(AppError::Other(format!(
            "ComfyUI v0.50.0 background removal nodes are not available ({}). Update ComfyUI to v0.50.0 or later.",
            fewest_missing.join(", ")
        )));
    }

    if let Some(req) = requested_model.map(str::trim).filter(|s| !s.is_empty()) {
        for (wid, models) in &ready {
            if let Some(matched) = match_model(models, req) {
                return Ok((*wid, matched.clone()));
            }
        }
        return Err(AppError::Other(format!(
            "Background removal model \"{}\" is not installed on the active worker.",
            req
        )));
    }

    if let Some((wid, models)) = ready.iter().find(|(_, models)| {
        models
            .iter()
            .any(|m| crate::templates::splat::is_birefnet(m))
    }) {
        let model = models
            .iter()
            .find(|m| crate::templates::splat::is_birefnet(m))
            .cloned()
            .unwrap();
        return Ok((*wid, model));
    }

    if let Some((wid, models)) = ready.iter().find(|(_, models)| !models.is_empty()) {
        return Ok((*wid, models[0].clone()));
    }

    Err(AppError::Other(
        "No background removal model is installed. Download birefnet.safetensors first.".into(),
    ))
}

fn suggested_output_filename(gallery_filename: Option<&str>) -> String {
    match gallery_filename
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| Path::new(s).file_stem())
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    {
        Some(stem) => format!("{stem}_nobg.png"),
        None => "removed_bg.png".to_string(),
    }
}

async fn load_input_png_bytes(
    gallery_filename: Option<&str>,
    input_base64: Option<&str>,
    username: Option<&str>,
) -> Result<Vec<u8>, AppError> {
    if let Some(raw_name) = gallery_filename.map(str::trim).filter(|s| !s.is_empty()) {
        let fname = raw_name.to_string();
        let owner = username.map(str::to_string);
        let dir = crate::webserver::user_gallery_dir(username)
            .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;

        return tokio::task::spawn_blocking(move || -> Result<Vec<u8>, AppError> {
            let path = if owner.is_some() {
                crate::commands::api::validate_gallery_filename(&fname)
                    .map_err(|e| AppError::Other(format!("{e}: {fname}")))?;
                let candidate = dir.join(&fname);
                if !candidate.is_file() {
                    return Err(AppError::Other(format!("Gallery image not found: {fname}")));
                }
                candidate
            } else {
                #[cfg(feature = "desktop")]
                {
                    crate::commands::api::resolve_desktop_gallery_path(&dir, &fname)
                        .map_err(|e| AppError::Other(format!("{e}: {fname}")))?
                }
                #[cfg(not(feature = "desktop"))]
                {
                    crate::commands::api::resolve_gallery_image_path(&dir, &fname)
                        .map_err(|e| AppError::Other(format!("{e}: {fname}")))?
                }
            };
            let raw = std::fs::read(&path)?;
            let img = crate::commands::api::decode_gallery_image(&raw).map_err(AppError::Other)?;
            let mut png = Cursor::new(Vec::new());
            img.write_to(&mut png, image::ImageFormat::Png)
                .map_err(|e| AppError::Other(format!("Failed to encode input PNG: {e}")))?;
            Ok(png.into_inner())
        })
        .await
        .map_err(|e| AppError::Other(e.to_string()))?;
    }

    if let Some(raw_b64) = input_base64.map(str::trim).filter(|s| !s.is_empty()) {
        return crate::commands::sam3::decode_image_as_png(raw_b64);
    }

    Err(AppError::Other(
        "Provide either a gallery filename or an input image.".into(),
    ))
}

fn event_matches_prompt(state: &AppState, payload: &Value, prompt_id: &str) -> bool {
    let Some(raw) = payload.get("prompt_id").and_then(Value::as_str) else {
        return false;
    };
    raw == prompt_id || state.prompt_queue.resolve_alias(raw) == prompt_id
}

/// Inspect ComfyUI v0.50.0 background removal node & model availability.
pub async fn status(state: &AppState) -> Result<BgRemovalStatus, AppError> {
    let infos = crate::commands::splat::worker_infos(state).await?;
    Ok(worker_status(&infos))
}

/// Run ComfyUI v0.50.0 `RemoveBackground` (`LoadBackgroundRemovalModel` ->
/// `RemoveBackground` -> `InvertMask` -> `JoinImageWithAlpha` -> `MooshieSaveImage`)
/// and return a base64 PNG plus optional gallery save.
pub async fn remove_background(
    state: &AppState,
    gallery_filename: Option<String>,
    input_base64: Option<String>,
    model: Option<String>,
    resolution: Option<u32>,
    save_to_gallery: bool,
    username: Option<&str>,
) -> Result<BgRemovalResult, AppError> {
    let png_bytes = load_input_png_bytes(
        gallery_filename.as_deref(),
        input_base64.as_deref(),
        username,
    )
    .await?;

    let infos = crate::commands::splat::worker_infos(state).await?;
    let (worker_id, selected_model) = select_worker_and_model(&infos, model.as_deref())?;

    let uploaded_name =
        crate::commands::splat::upload_input(state, worker_id, png_bytes, "png", "mooshie_bg_")
            .await?;

    let res = resolution.unwrap_or(crate::templates::bg_removal::DEFAULT_RESOLUTION);
    let workflow = crate::templates::bg_removal::build(&uploaded_name, &selected_model, res);

    // Subscribe before POST so fast completions cannot miss `comfyui:output_image`.
    let mut rx = state.event_tx.subscribe();

    let submit = state
        .gpu_manager
        .submit_prompt_to_worker_tracked(worker_id, workflow, &state.client_id)
        .await;
    let (submitted_wid, response, reserved) = match submit {
        Ok(tuple) => tuple,
        Err(err) => {
            crate::novelai::cleanup_local_comfy_input(state, &uploaded_name).await;
            return Err(err);
        }
    };

    let prompt_id = response.prompt_id.clone();
    state
        .prompt_queue
        .insert(&prompt_id, username.map(str::to_string));
    state.prompt_queue.set_worker(&prompt_id, submitted_wid);

    let deadline = tokio::time::Instant::now() + BG_REMOVAL_TIMEOUT;
    let mut temp_files: Vec<String> = Vec::new();
    let wait_outcome: Result<(), AppError> = loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Ok(evt)) => {
                if !event_matches_prompt(state, &evt.payload, &prompt_id) {
                    continue;
                }
                match evt.event.as_str() {
                    "comfyui:output_image" => {
                        if let Some(tf) = evt.payload.get("temp_filename").and_then(Value::as_str) {
                            temp_files.push(tf.to_string());
                        }
                    }
                    "comfyui:execution_success" => break Ok(()),
                    "comfyui:executing" if evt.payload.get("node").is_some_and(Value::is_null) => {
                        break Ok(());
                    }
                    "comfyui:execution_interrupted" => {
                        break Err(AppError::Other("Background removal was cancelled.".into()));
                    }
                    "comfyui:execution_error" => {
                        let msg = evt
                            .payload
                            .get("exception_message")
                            .or_else(|| evt.payload.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("ComfyUI background removal execution failed");
                        break Err(AppError::Other(msg.to_string()));
                    }
                    _ => {}
                }
            }
            Ok(Err(RecvError::Lagged(_))) => continue,
            Ok(Err(RecvError::Closed)) => {
                break Err(AppError::Other("Event stream closed.".into()));
            }
            Err(_) => {
                break Err(AppError::Other(
                    "Timed out waiting for background removal to finish.".into(),
                ));
            }
        }
    };

    state.prompt_queue.finish(&prompt_id);
    state.prompt_queue.drain_notify.notify_one();
    crate::novelai::cleanup_local_comfy_input(state, &uploaded_name).await;

    let cached_files = state
        .output_image_cache
        .write()
        .unwrap()
        .remove(&prompt_id)
        .unwrap_or_default();

    if let Err(err) = wait_outcome {
        if reserved {
            state
                .gpu_manager
                .mark_worker_error_then_idle(submitted_wid)
                .await;
        }
        for tf in temp_files.into_iter().chain(cached_files) {
            crate::temp_images::remove(&tf);
        }
        return Err(err);
    }

    let mut all_files = temp_files;
    for tf in cached_files {
        if !all_files.contains(&tf) {
            all_files.push(tf);
        }
    }
    let Some(output_temp) = all_files.pop() else {
        return Err(AppError::Other(
            "Background removal produced no output image.".into(),
        ));
    };
    let output_bytes = crate::temp_images::load(&output_temp);
    crate::temp_images::remove(&output_temp);
    for extra in all_files {
        crate::temp_images::remove(&extra);
    }

    let raw_out = output_bytes.ok_or_else(|| {
        AppError::Other("Background removal output image expired before it was read.".into())
    })?;

    let (png_out, width, height) =
        tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, u32, u32), AppError> {
            let img =
                crate::commands::api::decode_gallery_image(&raw_out).map_err(AppError::Other)?;
            let (w, h) = img.dimensions();
            if raw_out.starts_with(b"\x89PNG\r\n\x1a\n") {
                Ok((raw_out, w, h))
            } else {
                let mut buf = Cursor::new(Vec::new());
                img.write_to(&mut buf, image::ImageFormat::Png)
                    .map_err(|e| AppError::Other(format!("Failed to encode RGBA PNG: {e}")))?;
                Ok((buf.into_inner(), w, h))
            }
        })
        .await
        .map_err(|e| AppError::Other(e.to_string()))??;

    let saved_filename = if save_to_gallery {
        let dir = crate::webserver::user_gallery_dir(username)
            .ok_or_else(|| AppError::Other("Cannot find gallery directory".into()))?;
        if let Some(name) = username {
            let limit = state.web_auth().get_storage_limit(name);
            if limit > 0 {
                let usage = crate::webserver::dir_usage_bytes(&dir);
                if usage + png_out.len() as u64 > limit {
                    return Err(AppError::Other(format!(
                        "Storage limit exceeded ({:.1} MB / {:.1} MB). Download your images and free space, or ask an admin to increase your limit.",
                        usage as f64 / 1_048_576.0,
                        limit as f64 / 1_048_576.0,
                    )));
                }
            }
        }
        let suggested = suggested_output_filename(gallery_filename.as_deref());
        let output_template = state.config.read().await.output_filename_template.clone();
        let bytes_for_save = png_out.clone();
        let prompt_for_save = prompt_id.clone();
        let suggested_for_save = suggested.clone();
        let saved = tokio::task::spawn_blocking(move || {
            crate::webserver::save_to_gallery_in_dir(
                &dir,
                &bytes_for_save,
                &suggested_for_save,
                &prompt_for_save,
                Some("bg_removal"),
                None,
                None,
                output_template.as_deref(),
                false,
            )
        })
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
        .map_err(AppError::Other)?;

        let payload = json!({
            "filename": saved.clone(),
            "prompt_id": prompt_id,
            "mode": "bg_removal",
            "source_filename": suggested,
            "metadata": Value::Null,
        });
        state.broadcast("mooshie:image_saved", payload.clone());
        let _ = state.dispatch_webhook_event("image_saved", payload).await;
        Some(saved)
    } else {
        None
    };

    Ok(BgRemovalResult {
        image_base64: STANDARD.encode(&png_out),
        width,
        height,
        model: selected_model,
        gallery_filename: saved_filename,
    })
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_bg_removal_status(
    state: State<'_, Arc<AppState>>,
) -> Result<BgRemovalStatus, AppError> {
    status(state.inner()).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn remove_background_image(
    state: State<'_, Arc<AppState>>,
    gallery_filename: Option<String>,
    input_base64: Option<String>,
    model: Option<String>,
    resolution: Option<u32>,
    save_to_gallery: Option<bool>,
) -> Result<BgRemovalResult, AppError> {
    remove_background(
        state.inner(),
        gallery_filename,
        input_base64,
        model,
        resolution,
        save_to_gallery.unwrap_or(false),
        None,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_worker_info(models: &[&str]) -> Value {
        json!({
            "LoadImage": { "input": { "required": {} } },
            "LoadBackgroundRemovalModel": {
                "input": {
                    "required": {
                        "bg_removal_name": [models]
                    }
                }
            },
            "RemoveBackground": { "input": { "required": {} } },
            "InvertMask": { "input": { "required": {} } },
            "JoinImageWithAlpha": { "input": { "required": {} } },
            "MooshieSaveImage": { "input": { "required": {} } }
        })
    }

    #[test]
    fn worker_status_detects_missing_nodes_and_birefnet() {
        let empty = worker_status(&[]);
        assert!(!empty.available);
        assert_eq!(
            empty.missing_nodes.len(),
            crate::templates::bg_removal::REQUIRED_NODES.len()
        );
        assert!(!empty.has_birefnet);

        let partial = json!({
            "LoadImage": { "input": { "required": {} } },
            "InvertMask": { "input": { "required": {} } }
        });
        let ready = full_worker_info(&["birefnet.safetensors", "rmbg2.safetensors"]);
        let st = worker_status(&[(1, partial), (2, ready)]);
        assert!(st.available);
        assert!(st.missing_nodes.is_empty());
        assert!(st.has_birefnet);
        assert_eq!(st.models, vec!["birefnet.safetensors", "rmbg2.safetensors"]);
    }

    #[test]
    fn select_worker_and_model_prefers_birefnet_and_rejects_missing() {
        let no_models = full_worker_info(&[]);
        let with_other = full_worker_info(&["u2net.safetensors"]);
        let with_birefnet = full_worker_info(&[
            "u2net.safetensors",
            "background_removal/birefnet.safetensors",
        ]);

        let (wid, model) = select_worker_and_model(
            &[(1, no_models.clone()), (2, with_other), (3, with_birefnet)],
            None,
        )
        .unwrap();
        assert_eq!(wid, 3);
        assert_eq!(model, "background_removal/birefnet.safetensors");

        let (wid_req, model_req) = select_worker_and_model(
            &[(
                3,
                full_worker_info(&["u2net.safetensors", "birefnet.safetensors"]),
            )],
            Some("u2net.safetensors"),
        )
        .unwrap();
        assert_eq!(wid_req, 3);
        assert_eq!(model_req, "u2net.safetensors");

        let err_missing_model = select_worker_and_model(&[(1, no_models)], None).unwrap_err();
        assert!(err_missing_model
            .to_string()
            .contains("birefnet.safetensors"));

        let err_missing_nodes = select_worker_and_model(&[(1, json!({}))], None).unwrap_err();
        assert!(err_missing_nodes.to_string().contains("v0.50.0"));
    }

    #[test]
    fn suggested_output_filename_appends_nobg_suffix() {
        assert_eq!(suggested_output_filename(Some("cat.jxl")), "cat_nobg.png");
        assert_eq!(suggested_output_filename(Some("  ")), "removed_bg.png");
        assert_eq!(suggested_output_filename(None), "removed_bg.png");
    }
}
