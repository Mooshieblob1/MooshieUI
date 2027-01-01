use std::sync::Arc;

use tauri::State;

use crate::comfyui::types::GenerationParams;
use crate::error::AppError;
use crate::state::AppState;
use crate::templates;

/// Response from the generate command, includes the resolved seed.
/// The seed is serialized as a string: 63-bit values exceed JavaScript's
/// 2^53 safe-integer range and would be silently rounded as a JSON number.
#[derive(serde::Serialize)]
pub struct GenerateResponse {
    pub prompt_id: String,
    #[serde(serialize_with = "crate::comfyui::types::seed_string::serialize")]
    pub seed: i64,
    /// GPU worker the prompt was submitted to. A paused generation sends it
    /// back with the resume so the same process serves the cached latent.
    pub worker_id: u32,
}

#[tauri::command]
pub async fn generate(
    state: State<'_, Arc<AppState>>,
    params: GenerationParams,
) -> Result<GenerateResponse, AppError> {
    // Clean up temp images from previous generations (> 5 min old).
    // temp_images::init() already wipes the dir on startup; this handles
    // accumulation within a long session.
    crate::temp_images::cleanup(300);

    let mut params = params;
    // A NovelAI checkpoint arriving here means a local pass over an image
    // NovelAI has already produced, i.e. the Refine button. ComfyUI has no such
    // model file, so swap in the local one the NovelAI panel names before
    // anything downstream reads the checkpoint.
    templates::upscale_standalone::rewrite_novelai_request(&mut params)
        .map_err(AppError::InvalidWorkflow)?;

    // Validate input image is present for modes that require it. Without this
    // guard, ComfyUI's LoadImage node receives an empty filename and reports
    // `[Errno 21] Is a directory: '<input_dir>/'`, which surfaces as a generic
    // execution error far away from the actual cause.
    templates::validate_generation_params(&params).map_err(AppError::InvalidWorkflow)?;
    let preferred_worker = params
        .target_worker
        .or_else(|| params.resume_stages.last().and_then(|s| s.worker_id));
    let target_is_remote =
        preferred_worker.is_some_and(|wid| state.gpu_manager.is_remote_worker(wid));
    let (target_base_url, target_auth) = state.endpoint_for_worker(preferred_worker).await?;

    crate::comfyui::nodes::verify_snapref_for_generation(
        &state.http_client,
        &target_base_url,
        target_auth.as_deref(),
        &params,
    )
    .await
    .map_err(AppError::InvalidWorkflow)?;
    crate::comfyui::nodes::verify_role_ref_kv_for_generation(
        &state.http_client,
        &target_base_url,
        target_auth.as_deref(),
        &params,
    )
    .await
    .map_err(AppError::InvalidWorkflow)?;
    crate::comfyui::nodes::verify_architecture_nodes_for_generation(
        &state.http_client,
        &target_base_url,
        target_auth.as_deref(),
        &params,
    )
    .await
    .map_err(AppError::InvalidWorkflow)?;
    crate::comfyui::nodes::verify_controlnet_nodes_for_generation(
        &state.http_client,
        &target_base_url,
        target_auth.as_deref(),
        &params,
    )
    .await
    .map_err(AppError::InvalidWorkflow)?;
    crate::comfyui::nodes::verify_kandinsky_sr_for_generation(
        state.inner(),
        preferred_worker,
        &mut params,
    )
    .await
    .map_err(AppError::InvalidWorkflow)?;
    // A remote ComfyUI lists and loads its own model files, so the local
    // install is only consulted when the targeted worker runs locally.
    let models_are_local = {
        let config = state.config.read().await;
        let active_loras = if params.mode == "video" {
            &params.video_loras
        } else {
            &params.loras
        };
        crate::commands::api::validate_generation_loras_for_worker(
            &config,
            &state.gpu_manager,
            preferred_worker,
            active_loras,
        )?;
        if params.mode == "video"
            && crate::templates::video::engine(&params) == "wan22"
            && crate::templates::video_wan::is_dual_expert(&params)
        {
            crate::commands::api::validate_generation_loras_for_worker(
                &config,
                &state.gpu_manager,
                preferred_worker,
                &params.video_low_noise_loras,
            )?;
        }
        crate::commands::api::generation_models_are_local_for_worker(
            &config,
            &state.gpu_manager,
            preferred_worker,
        )
    };

    // The MiniMax H3 nodes are verified here rather than at startup: they are
    // video-only and need ComfyUI >= 0.30, so an older or external server can be
    // perfectly healthy for image generation without them. Checking only in video
    // mode keeps every other generation free of the round trip, and turns what
    // would otherwise be a raw ComfyUI prompt-validation error into an actionable
    // message. mode == "video" always uses one of these nodes (native or,
    // when a timeline drives the graph, the vendored Director) — see
    // `templates::video::build`.
    if params.mode == "video" {
        crate::comfyui::nodes::verify_required_h3_nodes_for_generation(
            &state.http_client,
            &target_base_url,
            target_auth.as_deref(),
            &params,
        )
        .await
        .map_err(AppError::InvalidWorkflow)?;
    }

    // Misplaced model: the file lives in a folder that doesn't match what it
    // actually is (e.g. a Flux unet dropped into models/checkpoints/). ComfyUI's
    // stock loaders validate the filename against their own folder listing and
    // would reject it, so resolve an absolute path here and let the workflow use
    // the Mooshie path-based loader nodes instead.
    //
    // Skipped for a remote server: a path on this machine means nothing to it,
    // and the file need not exist here. Without `resolved_model_path` the
    // templates keep the stock loaders, which address the model by name.
    let local_source_category = params
        .model_source_category
        .clone()
        .filter(|_| models_are_local && params.mode != "video");
    if let Some(source_category) = local_source_category {
        let active_model = if params.use_split_model {
            params.diffusion_model.clone()
        } else {
            Some(params.checkpoint.clone())
        };
        if let Some(filename) = active_model.filter(|f| !f.is_empty()) {
            let resolved = {
                let config = state.config.read().await;
                crate::commands::api::resolve_model_path(
                    &config.comfyui_path,
                    config.extra_model_paths.as_deref(),
                    &source_category,
                    &filename,
                )
            };
            match resolved {
                Some(path) => {
                    params.resolved_model_path = Some(path.to_string_lossy().to_string());
                }
                None => {
                    return Err(AppError::InvalidWorkflow(format!(
                        "Model file not found: {}/{}",
                        source_category, filename
                    )));
                }
            }
        }
    }

    let seed = if params.seed < 0 {
        (rand::random::<u64>() >> 1) as i64
    } else {
        params.seed
    };

    // Probed rather than assumed: a remote or hosted ComfyUI is not installed by
    // `ensure_mooshie_nodes()`, so its node file can predate `metadata_json`, and
    // setting an input a node does not declare fails prompt validation. This
    // mirrors the H3 Director check above, which is the same shape of problem.
    let video_metadata_supported = if params.mode == "video" {
        crate::comfyui::nodes::node_declares_input(
            &state.http_client,
            &target_base_url,
            target_auth.as_deref(),
            "MooshieSaveVideo",
            "metadata_json",
        )
        .await
    } else {
        false
    };

    crate::mcp::setups::remember(&params);
    let workflow = templates::build_workflow(&params, seed, video_metadata_supported);
    if !target_is_remote {
        crate::comfyui::process::mark_legacy_worker_idle(state.inner()).await;
    }
    log::info!(
        "generate: output_format={}, output_bit_depth={}, mode={}, architecture={}, positive_regions={}",
        params.output_format,
        params.output_bit_depth,
        params.mode,
        params.model_architecture,
        params.positive_regions.len(),
    );
    if !templates::controlnet::active_controlnets(&params).is_empty()
        || params.facefix_enabled
        || !params.loras.is_empty()
    {
        log::info!(
            "Workflow JSON: {}",
            serde_json::to_string_pretty(&workflow).unwrap_or_default()
        );
    }

    if target_is_remote {
        if let Some(w) = preferred_worker.and_then(|id| state.gpu_manager.worker(id)) {
            let ws_missing = w
                .ws_handle
                .lock()
                .await
                .as_ref()
                .is_none_or(|h| h.is_finished());
            let not_ready = matches!(
                *w.status.read().await,
                crate::comfyui::gpu_manager::WorkerStatus::Stopped
                    | crate::comfyui::gpu_manager::WorkerStatus::Error
            );
            if ws_missing || not_ready {
                let _ = crate::comfyui::process::probe_and_attach_remote_worker(state.inner(), &w)
                    .await;
            }
        }
    }

    // Release the prompt-assistant LLM's VRAM so it doesn't starve local
    // diffusion models (not needed when executing on a remote worker).
    if !target_is_remote {
        state.free_llm_vram_for_generation().await;
    }

    // Route through GPU manager for multi-GPU distribution. An explicit
    // target_worker or resumed run prefers that specific worker.
    let timeout = std::time::Duration::from_secs(300);
    let (worker_id, response) = state
        .gpu_manager
        .submit_prompt_preferring(preferred_worker, workflow, &state.client_id, timeout)
        .await?;

    // Track the Tauri (host) prompt in the shared queue so LAN users see
    // an accurate queue position.  None = admin / host user.
    state.prompt_queue.insert(&response.prompt_id, None);
    state
        .prompt_queue
        .set_worker(&response.prompt_id, worker_id);
    state.broadcast_queue_positions();

    Ok(GenerateResponse {
        prompt_id: response.prompt_id,
        seed,
        worker_id,
    })
}

#[derive(serde::Serialize)]
pub struct ControlNetPreprocessorPreviewResponse {
    pub prompt_id: String,
}

#[tauri::command]
pub async fn generate_controlnet_preprocessor_preview(
    state: State<'_, Arc<AppState>>,
    image: String,
    preprocessor: String,
    target_worker: Option<u32>,
) -> Result<ControlNetPreprocessorPreviewResponse, AppError> {
    crate::temp_images::cleanup(300);

    if image.trim().is_empty() {
        return Err(AppError::InvalidWorkflow(
            "ControlNet preprocessor preview needs a control image.".into(),
        ));
    }
    if preprocessor.trim().is_empty() {
        return Err(AppError::InvalidWorkflow(
            "ControlNet preprocessor preview needs a preprocessor.".into(),
        ));
    }

    if let Some(wid) = target_worker {
        if let Some(w) = state.gpu_manager.worker(wid) {
            if w.is_remote() {
                let ws_missing = w
                    .ws_handle
                    .lock()
                    .await
                    .as_ref()
                    .is_none_or(|h| h.is_finished());
                let not_ready = matches!(
                    *w.status.read().await,
                    crate::comfyui::gpu_manager::WorkerStatus::Stopped
                        | crate::comfyui::gpu_manager::WorkerStatus::Error
                );
                if ws_missing || not_ready {
                    let _ =
                        crate::comfyui::process::probe_and_attach_remote_worker(state.inner(), &w)
                            .await;
                }
            }
        }
    }

    let workflow = templates::controlnet::build_preprocessor_preview_workflow(
        image.trim(),
        preprocessor.trim(),
    );
    let timeout = std::time::Duration::from_secs(120);
    let (worker_id, response) = state
        .gpu_manager
        .submit_prompt_preferring(target_worker, workflow, &state.client_id, timeout)
        .await?;

    state.prompt_queue.insert(&response.prompt_id, None);
    state
        .prompt_queue
        .set_worker(&response.prompt_id, worker_id);
    state.broadcast_queue_positions();

    Ok(ControlNetPreprocessorPreviewResponse {
        prompt_id: response.prompt_id,
    })
}
