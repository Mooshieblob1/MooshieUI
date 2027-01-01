pub mod bg_removal;
pub mod cascade;
pub mod controlnet;
pub mod face_detect;
pub mod facefix;
pub mod guide_image;
pub mod image_edit;
pub mod img2img;
pub mod inpainting;
pub mod krea2_edit;
pub mod mesh3d;
pub mod moody_moss;
pub mod music;
pub mod outpainting;
pub mod rife;
pub mod sam3;
pub mod segment_detail;
pub mod splat;
pub mod style_ref;
pub mod style_transfer;
pub mod txt2img;
pub mod upscale;
pub mod upscale_standalone;
pub mod video;
pub mod video_deflicker;
pub mod video_interpolate;
pub mod video_ltx;
pub mod video_pan2;
pub mod video_refine;
pub mod video_retake;
pub mod video_wan;

use serde_json::{json, Value};

use crate::comfyui::types::{BaseSources, GenerationParams, PromptSegment, StageContext};

/// True when a refine-only upscale runs without needing any local checkpoint,
/// CLIP, or VAE (SeedVR2 self-contained restoration or pure pixel upscale with
/// `upscale_denoise <= 0.001`).
pub fn is_checkpoint_free_refine(params: &GenerationParams) -> bool {
    params.mode != "video"
        && params.refine_only
        && params.upscale_enabled
        && !params.facefix_enabled
        && params.detail_segments.is_empty()
        && (matches!(params.upscale_method.as_str(), "seedvr2" | "kandinsky_sr")
            || upscale::is_pure_pixel_upscale(params))
}

/// Validate generation parameters before workflow construction.
///
/// Catches missing input images for modes that require them, and ControlNet
/// configurations with no reference image. Without these guards the request
/// reaches ComfyUI's `LoadImage` node with an empty filename, which it
/// resolves to the input directory and crashes with `[Errno 21] Is a directory`.
///
/// Both the Tauri `generate` command and the LAN web server `generate` route
/// must call this before `build_workflow`.
pub fn validate_generation_params(params: &GenerationParams) -> Result<(), String> {
    validate_pause_resume(params)?;
    let torch_backend = params.torch_compile_backend.trim();
    if !matches!(torch_backend, "" | "inductor" | "cudagraphs") {
        return Err(format!(
            "Unknown Torch Compile backend \"{}\" -- expected \"inductor\" or \"cudagraphs\".",
            params.torch_compile_backend
        ));
    }
    let tiling = params.seamless_tiling.trim();
    if !matches!(tiling, "" | "off" | "both" | "x" | "y") {
        return Err(format!(
            "Unknown Seamless Tiling mode \"{}\" -- expected \"off\", \"both\", \"x\", or \"y\".",
            params.seamless_tiling
        ));
    }
    if is_checkpoint_free_refine(params) {
        if params
            .input_image
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            return Err(
                "refine mode requires an input image — please upload one before generating.".into(),
            );
        }
        return Ok(());
    }
    // Registered architectures: supported modes, strict encoder and model
    // slots, and reference count (see `crate::architectures`).
    // Wan first: an image-to-video file should hear that, not an encoder hint.
    crate::architectures::wan::validate(params)?;
    crate::architectures::validate(params)?;

    // Video mode has its own parameter set; validate it and return early so
    // image-only guards (input images, ControlNet, style transfer) never
    // fire on stale image-mode state.
    if params.mode == "video" {
        let raw_engine = params.video_engine.trim();
        if !matches!(raw_engine, "" | "minimax_h3" | "ltx25" | "wan22" | "pan2") {
            return Err(format!(
                "Unknown video engine \"{}\" — expected \"minimax_h3\", \"ltx25\", \"wan22\" or \"pan2\".",
                params.video_engine
            ));
        }
        match video::engine(params) {
            "ltx25" => return video_ltx::validate(params),
            "wan22" => return video_wan::validate(params),
            "pan2" => return video_pan2::validate(params),
            _ => {}
        }
        if params.video_save_draft {
            let (w, h) =
                video::compute_h3_dimensions(&params.video_aspect_ratio, params.video_megapixels);
            if u64::from(w) * u64::from(h) * 4 > 2_200_000 {
                return Err("Retained drafts require a smaller resolution (about 0.5 MP or less) for 2× refinement.".into());
            }
        }
        if !matches!(video::acceleration(params), "standard" | "turbo" | "vdn") {
            return Err("Unknown video acceleration mode. Choose Standard, Turbo or VDN.".into());
        }
        if video::acceleration(params) == "turbo" {
            match params.video_turbo_preset.as_str() {
                "" | "larryvrh" => (),
                "lightx2v_fl2v_4" | "lightx2v_fl2v_8" if params.video_variant == "fl2va" => (),
                "pdd_fl2va_8" if params.video_variant == "fl2va" => (),
                "lightx2v_ref2v_8"
                | "lightx2v_fusion_ref2v_4"
                | "lightx2v_fusion_ref2v_8"
                | "pdd_ref2va_8"
                    if params.video_variant == "ref2va" =>
                {
                    ()
                }
                _ => {
                    return Err(
                        "Choose a Turbo preset that matches the selected video variant.".into(),
                    )
                }
            }
            if let Some((filename, _, _)) = video::lora_preset(params) {
                if let Some(selected) = params
                    .video_turbo_lora
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                {
                    if selected.replace('\\', "/").rsplit('/').next() != Some(filename) {
                        return Err("The Turbo adapter does not match its sampling preset.".into());
                    }
                }
            }
        }
        if video::acceleration(params) == "vdn"
            && params
                .video_diffusion_model
                .as_deref()
                .is_some_and(|name| name.to_ascii_lowercase().ends_with(".gguf"))
        {
            return Err("VDN requires a MiniMax H3 safetensors diffusion model; GGUF adapter merging is not supported by this integration.".into());
        }
        if !matches!(params.video_variant.as_str(), "fl2va" | "ref2va") {
            return Err(format!(
                "Unknown video variant \"{}\" — expected \"fl2va\" or \"ref2va\".",
                params.video_variant
            ));
        }
        for (label, file) in [
            ("a diffusion model", params.video_diffusion_model.as_deref()),
            ("a text encoder", params.video_clip_model.as_deref()),
            ("a video VAE", params.video_vae_model.as_deref()),
            ("an audio VAE", params.video_audio_vae_model.as_deref()),
        ] {
            if file.map(str::trim).unwrap_or("").is_empty() {
                return Err(format!(
                    "Video generation requires {} — open the model panel to download the MiniMax H3 files.",
                    label
                ));
            }
        }
        let diffusion = params
            .video_diffusion_model
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        let diffusion_lower = diffusion.to_lowercase();
        if crate::architectures::family_from_text(diffusion).is_some() {
            return Err(format!(
                "\"{}\" is an image model, not a MiniMax H3 video model. Pick an H3 video diffusion model for video, or load this one in Text to Image.",
                diffusion
            ));
        }
        if !video::H3_DIFFUSION_MARKERS
            .iter()
            .any(|marker| diffusion_lower.contains(marker))
        {
            return Err(format!(
                "\"{}\" does not look like a MiniMax H3 model — only MiniMax H3 is supported for video in this version. If this file really is one, rename it to include \"minimax\" or \"h3\".",
                diffusion
            ));
        }
        let other_variant = if params.video_variant == "fl2va" {
            "ref2va"
        } else {
            "fl2va"
        };
        if diffusion_lower.contains(other_variant) {
            return Err(format!(
                "\"{}\" is a {} model, but the {} variant is selected — pick the matching diffusion model or switch variants.",
                diffusion, other_variant, params.video_variant
            ));
        }
        if !(1.0..=15.0).contains(&params.video_duration_seconds) {
            return Err(format!(
                "Video duration must be between 1 and 15 seconds (got {}).",
                params.video_duration_seconds
            ));
        }
        if params.video_variant == "ref2va" {
            // The Director builds its own reference set from the timeline (shot
            // stills and cast photos), so the settings panel's slots are only
            // mandatory when the timeline is not driving the graph.
            let timeline_drives = params
                .video_timeline_data
                .as_deref()
                .is_some_and(|data| !data.trim().is_empty());
            let ref_image_count = params
                .video_ref_images
                .iter()
                .filter(|s| !s.trim().is_empty())
                .count();
            let ref_video_count = params
                .video_ref_videos
                .iter()
                .filter(|s| !s.trim().is_empty())
                .count();
            if ref_image_count == 0 && ref_video_count == 0 && !timeline_drives {
                return Err(
                    "Reference-to-video needs at least one reference image or video — please upload one before generating.".into(),
                );
            }
            if ref_image_count > 9 {
                return Err("Reference-to-video supports at most 9 reference images.".into());
            }
            if ref_video_count > 3 {
                return Err("Reference-to-video supports at most 3 reference videos.".into());
            }
        }
        return Ok(());
    }

    if cascade::is_cascade(params) {
        cascade::validate(params)?;
    }

    let needs_input_image = matches!(
        params.mode.as_str(),
        "img2img" | "inpainting" | "outpainting"
    ) || params.refine_only;

    if needs_input_image
        && params
            .input_image
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        return Err(format!(
            "{} mode requires an input image — please upload one before generating.",
            if params.refine_only {
                "refine"
            } else {
                params.mode.as_str()
            }
        ));
    }

    if matches!(params.mode.as_str(), "inpainting")
        && params
            .mask_image
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        return Err(
            "Inpainting mode requires a mask image — please paint a mask before generating.".into(),
        );
    }

    if params.mode == "outpainting"
        && params.outpaint_top == 0
        && params.outpaint_bottom == 0
        && params.outpaint_left == 0
        && params.outpaint_right == 0
    {
        return Err(
            "Outpainting mode requires padding on at least one side (top, bottom, left or right)."
                .into(),
        );
    }

    if matches!(params.mode.as_str(), "image_edit")
        && params
            .edit_reference_images
            .first()
            .map(|s| s.trim())
            .unwrap_or("")
            .is_empty()
    {
        return Err(
            "Image Edit mode requires a reference image — please upload one before generating."
                .into(),
        );
    }

    // Any other family would fall through to a plain txt2img graph that
    // ignores the reference image entirely.
    if params.mode == "image_edit" && !image_edit::supports_family(&params.model_architecture) {
        return Err(format!(
            "Image Edit mode needs a Qwen Image Edit, Qwen Image Edit Plus, Flux.1 Kontext, Flux.2 Klein, FLUX 3 Klein, Krea 2, MOSS-Image or Anima model. The selected model family ('{}') cannot edit images — pick one of those or switch mode.",
            params.model_architecture
        ));
    }

    // Krea 2 edits through an edit LoRA, which the frontend resolves to an
    // installed file. Without one the graph would load an empty LoRA name.
    if params.mode == "image_edit"
        && params.model_architecture == "krea2"
        && params.krea2_edit_lora.trim().is_empty()
    {
        return Err(format!(
            "Krea 2 {} needs its edit LoRA. Download it from the Image Edit panel, then generate again.",
            krea2_edit::method(params).label()
        ));
    }

    if controlnet::raw_enabled_controlnet_count(params) > controlnet::MAX_CONTROLNET_SLOTS {
        return Err(format!(
            "At most {} ControlNet layers can be stacked at once.",
            controlnet::MAX_CONTROLNET_SLOTS
        ));
    }

    for cn in controlnet::active_controlnets(params) {
        if cn.image.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Err(
                "ControlNet is enabled but no reference image was provided — please upload one or disable ControlNet.".into(),
            );
        }
        if cn
            .controlnet_model
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            return Err(
                "ControlNet is enabled but no ControlNet model is selected — please pick one or disable ControlNet.".into(),
            );
        }
        if cn.preset.as_deref().is_some_and(|p| p == "inpainting")
            && params
                .mask_image
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        {
            return Err(
                "The Anima inpainting ControlNet preset requires a mask — please paint a mask before generating.".into(),
            );
        }
    }

    if params.style_transfer_enabled {
        if params.model_architecture != "anima" {
            return Err(
                "Style transfer (Untwisting RoPE) is only supported for Anima models.".into(),
            );
        }
        if params.mode != "txt2img" {
            return Err(
                "Style transfer is only available in txt2img mode — switch mode or disable style transfer.".into(),
            );
        }
        if params
            .style_reference_image
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            return Err(
                "Style transfer is enabled but no style reference image was provided — please upload one.".into(),
            );
        }
        if !controlnet::active_controlnets(params).is_empty() {
            return Err(
                "Style transfer cannot be used with ControlNet enabled — disable one of them."
                    .into(),
            );
        }
        if params.upscale_enabled {
            return Err(
                "Style transfer cannot be used with upscale enabled in this version — disable upscale.".into(),
            );
        }
        if params.facefix_enabled {
            return Err(
                "Style transfer cannot be used with face fix enabled in this version — disable face fix.".into(),
            );
        }
        if !params.detail_segments.is_empty() {
            return Err(
                "Style transfer cannot be used with <segment> refinement in this version — remove segment tags from the prompt.".into(),
            );
        }
    }

    if params.style_ref_enabled && params.mode != "video" && params.mode != "image_edit" {
        if !style_ref::family_supports_style_ref(&params.model_architecture) {
            return Err(format!(
                "Style reference is only available for SD1.5, SDXL, Flux.1 and Anima models. \
                 The selected model family ('{}') is not supported. \
                 Disable style reference or switch to a supported model.",
                params.model_architecture
            ));
        }
        style_ref::validate_snapref(params)?;
        style_ref::validate_role_ref_kv(params)?;
        style_ref::validate_anima_art_style(params)?;
        if !style_ref::snapref_active(params)
            && !style_ref::role_ref_kv_active(params)
            && params
                .style_ref_image
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        {
            return Err(
                "Style reference is enabled but no reference image was provided. \
                 Please upload a style reference image."
                    .into(),
            );
        }
    }

    // Style transfer builds its own graph without the inject pipeline, so the
    // Anima character reference would be dropped without a word.
    if style_ref::anima_ref_active(params) && params.style_transfer_enabled {
        return Err(
            "Style transfer and the Anima Style Reference cannot be used together. Disable one of them."
                .into(),
        );
    }

    // SD3 split checks the registry cannot express: some encoder picked, and a
    // VAE picked unless the file brings its own.
    crate::architectures::sd3::validate(params)?;

    // Krea 2 hard-requires the Qwen3-VL 4B text encoder (12x2560=30720-dim
    // conditioning). With any other encoder, ComfyUI fails deep inside sampling
    // with a cryptic feature-count error, so fail fast here instead.
    if params.model_architecture == "krea2" && params.use_split_model {
        if params.clip_type.as_deref() != Some("krea2") {
            return Err(
                "Krea 2 requires the CLIP loader type \"krea2\" (ComfyUI 0.26.0 or newer). Re-select the Krea 2 model so the text encoder settings refresh, or update ComfyUI.".into(),
            );
        }
        let clip_model = params.clip_model.as_deref().map(str::trim).unwrap_or("");
        if clip_model.is_empty() {
            return Err(
                "Krea 2 requires the Qwen3-VL 4B text encoder, but none is selected. Open the model panel to download it (qwen3vl_4b_fp8_scaled.safetensors), or pick it under Text Encoder.".into(),
            );
        }
        let clip_lower = clip_model.to_lowercase();
        if !crate::commands::api::KREA2_TEXT_ENCODER_MARKERS
            .iter()
            .any(|marker| clip_lower.contains(marker))
        {
            return Err(format!(
                "Krea 2 requires the Qwen3-VL 4B text encoder, but \"{}\" is selected — other encoders produce a conditioning-size error in ComfyUI. Download qwen3vl_4b_fp8_scaled.safetensors from the model panel, or if this file really is a Qwen3-VL 4B encoder, rename it to include \"qwen3vl_4b\".",
                clip_model
            ));
        }
    }

    // FLUX 3 Image Klein needs ComfyUI's "flux3" CLIP type (v0.41.0+) and the
    // stock Qwen3-VL 4B encoder; anything else fails inside ComfyUI with a
    // conditioning-size error, so fail fast with the fix instead.
    if matches!(
        params.model_architecture.as_str(),
        "flux3klein" | "flux3kleinbase"
    ) && params.use_split_model
    {
        if params.clip_type.as_deref() != Some("flux3") {
            return Err(
                "FLUX 3 Klein requires the CLIP loader type \"flux3\" (ComfyUI 0.41.0 or newer). Re-select the FLUX 3 Klein model so the text encoder settings refresh, or update ComfyUI.".into(),
            );
        }
        let clip_model = params.clip_model.as_deref().map(str::trim).unwrap_or("");
        let clip_lower = clip_model.to_lowercase();
        if clip_model.is_empty()
            || !crate::commands::api::FLUX3_TEXT_ENCODER_MARKERS
                .iter()
                .any(|marker| clip_lower.contains(marker))
        {
            return Err(format!(
                "FLUX 3 Klein requires the Qwen3-VL 4B text encoder, but {} is selected. Open the model panel to download it (qwen3vl_4b_fp8_scaled.safetensors, shared with Krea 2), or if this file really is a Qwen3-VL 4B encoder, rename it to include \"qwen3vl_4b\".",
                if clip_model.is_empty() {
                    "none".to_string()
                } else {
                    format!("\"{clip_model}\"")
                }
            ));
        }
    }

    Ok(())
}

/// Settings that every stage of a paused run must share. The first stage's
/// latent is already sampled at its resolution and batch size with a given
/// model, so a later stage cannot change any of these.
fn pause_locked_settings(params: &GenerationParams) -> [(&'static str, String); 9] {
    [
        ("width", params.width.to_string()),
        ("height", params.height.to_string()),
        ("batch size", params.batch_size.to_string()),
        ("checkpoint", params.checkpoint.clone()),
        ("split model", params.use_split_model.to_string()),
        (
            "diffusion model",
            params.diffusion_model.clone().unwrap_or_default(),
        ),
        (
            "text encoder",
            params.clip_model.clone().unwrap_or_default(),
        ),
        ("VAE", params.vae.clone().unwrap_or_default()),
        ("model architecture", params.model_architecture.clone()),
    ]
}

/// The schedule every stage's pause step indexes into. A stage that pauses
/// again must keep it; only the stage that finishes the run may switch to
/// another scheduler or step count, sampling an explicit sigma tail instead.
fn sampler_discards_penultimate_sigma(sampler: &str) -> bool {
    // ComfyUI KSampler.calculate_sigmas builds one extra step for these
    // samplers, then removes the penultimate sigma. Earlier boundaries differ.
    matches!(
        sampler,
        "dpm_2" | "dpm_2_ancestral" | "uni_pc" | "uni_pc_bh2"
    )
}

fn pause_schedule_settings(params: &GenerationParams) -> [(&'static str, String); 3] {
    [
        ("steps", params.steps.to_string()),
        ("scheduler", params.scheduler.clone()),
        (
            "sampler noise schedule",
            sampler_discards_penultimate_sigma(&params.sampler_name).to_string(),
        ),
    ]
}

fn check_locked(
    wanted: &[(&'static str, String)],
    actual: &[(&'static str, String)],
) -> Result<(), String> {
    for ((name, wanted), (_, actual)) in wanted.iter().zip(actual) {
        if wanted != actual {
            return Err(format!(
                "Cannot change the {name} while a generation is paused (paused stage used \"{wanted}\", current is \"{actual}\"). Discard the paused run to change it."
            ));
        }
    }
    Ok(())
}

/// Check a pause request or a resumed run before it is built.
///
/// Every stage must stop strictly after the one before it and before the
/// schedule ends, and must agree with the first stage on the settings its
/// latent was sampled with (see `pause_locked_settings`). Steps and
/// scheduler are locked too, except on a final stage that finishes the run.
fn validate_pause_resume(params: &GenerationParams) -> Result<(), String> {
    // A registered architecture's dedicated txt2img graph has no stages to
    // stop between.
    if pause_resume_active(params) && crate::architectures::builder(params).is_some() {
        let label = crate::architectures::find(&params.model_architecture)
            .map_or("This model", |(_, family)| family.label);
        return Err(format!(
            "{label} cannot pause partway through a generation. Clear the pause step and generate again."
        ));
    }
    if params.mode != "txt2img" {
        if !params.resume_stages.is_empty() {
            return Err(
                "A paused generation can only be continued in Text to Image mode.".to_string(),
            );
        }
        return Ok(());
    }

    let first = params
        .resume_stages
        .first()
        .map(|stage| stage.params.as_ref())
        .unwrap_or(params);
    let schedule_steps = first.steps;
    let locked = pause_locked_settings(first);
    let schedule = pause_schedule_settings(first);
    let mut prev_end: u32 = 0;

    for (index, stage) in params.resume_stages.iter().enumerate() {
        let number = index + 1;
        let stage_params = &stage.params;
        if stage_params.mode != "txt2img" {
            return Err(format!(
                "Paused stage {number} was not a Text to Image generation."
            ));
        }
        let end = stage_params.pause_at_step.ok_or_else(|| {
            format!("Paused stage {number} has no pause step, so there is nothing to resume from.")
        })?;
        if end <= prev_end || end >= schedule_steps {
            return Err(format!(
                "Paused stage {number} stopped at step {end}, which must be after step {prev_end} and before the final step ({schedule_steps})."
            ));
        }
        check_locked(&locked, &pause_locked_settings(stage_params))?;
        check_locked(&schedule, &pause_schedule_settings(stage_params))?;
        prev_end = end;
    }

    check_locked(&locked, &pause_locked_settings(params))?;
    let finishing = params.pause_at_step.is_none();
    let resuming = !params.resume_stages.is_empty();
    if !(finishing && resuming) {
        check_locked(&schedule, &pause_schedule_settings(params))?;
    } else if params.steps <= prev_end {
        return Err(format!(
            "Steps must be greater than {prev_end}, the step the run paused at, so at least one step remains to sample."
        ));
    }

    if let Some(pause_at) = params.pause_at_step {
        if pause_at <= prev_end || pause_at >= schedule_steps {
            return Err(format!(
                "Pause step {pause_at} must be after step {prev_end} and before the final step ({schedule_steps})."
            ));
        }
    }

    if !resuming && (params.resume_edit_image.is_some() || params.resume_edit_mask.is_some()) {
        return Err("There is no paused generation to paint the edit into.".to_string());
    }

    Ok(())
}

pub struct WorkflowResult {
    pub workflow: serde_json::Map<String, Value>,
    pub next_id: u32,
    pub image_output: (String, u32),
    pub model_source: (String, u32),
    pub clip_source: (String, u32),
    pub positive_source: (String, u32),
    pub negative_source: (String, u32),
    pub vae_source: (String, u32),
    /// The KSampler node ID — needed to rewire positive/negative after ControlNet injection.
    pub sampler_id: String,
    /// Model for the appended refinement samplers (upscale/facefix/segment)
    /// when it must differ from `model_source`. The Anima ReStyler's Cosmos
    /// reference patch concatenates a fixed-size reference latent on every
    /// step, so it only works at the base generation size — reusing it in a
    /// hires or detailer pass crashes with a tensor size mismatch. `None`
    /// means the chains use `model_source` as usual.
    pub refiner_model_source: Option<(String, u32)>,
    /// Loader outputs before the LoRA chain, so a later stage of a paused run
    /// can build its own LoRA chain on the same loaded model. `None` for
    /// templates that cannot be paused.
    pub base_sources: Option<BaseSources>,
}

impl WorkflowResult {
    /// Model source for the appended refinement samplers (upscale/facefix/segment).
    pub fn refiner_model(&self) -> (String, u32) {
        self.refiner_model_source
            .clone()
            .unwrap_or_else(|| self.model_source.clone())
    }
}

/// Outputs from the model loading stage (checkpoint or split model).
pub struct ModelLoadResult {
    pub model_source: (String, u32),
    pub clip_source: (String, u32),
    pub vae_source: (String, u32),
    pub next_id: u32,
    /// Loader outputs before the LoRA chain, for later stages of a paused run.
    pub base: BaseSources,
}

/// Absolute path to use when the active model is stored in a folder that doesn't
/// match what it actually is (a split-file model in `checkpoints/`, or a full
/// checkpoint in `diffusion_models/`).
///
/// `model_source_category` is set by the frontend when detection reclassified the
/// model; `resolved_model_path` is filled in by the `generate` command. Both are
/// required — without the resolved path there is nothing for the path loaders to
/// open, so the caller falls back to the stock loaders.
pub(crate) fn misplaced_model_path(params: &GenerationParams) -> Option<&str> {
    params.model_source_category.as_deref()?;
    params
        .resolved_model_path
        .as_deref()
        .filter(|p| !p.is_empty())
}

/// Loader node for a split diffusion model: GGUF, a file outside its folder
/// (by absolute path), or the stock `UNETLoader`.
///
/// GGUF quantized models cannot be loaded by core UNETLoader, so they go
/// through the ComfyUI-GGUF custom node (installed at ComfyUI setup).
pub(crate) fn unet_loader_node(
    unet_name: &str,
    misplaced_path: Option<&str>,
    _params: &GenerationParams,
) -> Value {
    if unet_name.to_ascii_lowercase().ends_with(".gguf") {
        json!({
            "class_type": "UnetLoaderGGUF",
            "inputs": {
                "unet_name": unet_name
            }
        })
    } else if let Some(path) = misplaced_path {
        // Split-file model physically stored in another folder (usually
        // checkpoints/). UNETLoader validates unet_name against its own folder
        // listing and would reject it, so load by absolute path instead.
        json!({
            "class_type": "MooshieDiffusionLoaderPath",
            "inputs": {
                "unet_path": path,
                "weight_dtype": "default"
            }
        })
    } else {
        json!({
            "class_type": "UNETLoader",
            "inputs": {
                "unet_name": unet_name,
                "model_name": unet_name,
                "weight_dtype": "default"
            }
        })
    }
}

/// The stock split-model loaders: the diffusion model (`unet_name`, through
/// [`unet_loader_node`]), `CLIPLoader` (or `CLIPLoaderGGUF`) and `VAELoader`.
/// UNETLoader gets both unet_name and model_name for compatibility across
/// standard ComfyUI and custom nodes (e.g. ComfyUI-Flow-Control).
pub(crate) fn split_loader_nodes(
    workflow: &mut serde_json::Map<String, Value>,
    mut next_id: u32,
    params: &GenerationParams,
    unet_name: &str,
    misplaced_path: Option<&str>,
) -> crate::architectures::LoaderOutput {
    // UNETLoader for diffusion model. Pass both unet_name and model_name for compatibility
    // across standard ComfyUI and custom nodes (e.g. ComfyUI-Flow-Control).
    // GGUF quantized models cannot be loaded by core UNETLoader — route them
    // through the ComfyUI-GGUF custom node instead (installed at ComfyUI setup).
    let unet_id = next_id.to_string();
    let unet_node = unet_loader_node(unet_name, misplaced_path, params);
    workflow.insert(unet_id.clone(), unet_node);
    let model_source = (unet_id, 0);
    next_id += 1;

    // CLIPLoader for text encoder (GGUF-quantized encoders need CLIPLoaderGGUF)
    let clip_id = next_id.to_string();
    let clip_type = params.clip_type.as_deref().unwrap_or("wan");
    let clip_name = params.clip_model.as_deref().unwrap_or("");
    let clip_class = if clip_name.to_ascii_lowercase().ends_with(".gguf") {
        "CLIPLoaderGGUF"
    } else {
        "CLIPLoader"
    };
    workflow.insert(
        clip_id.clone(),
        json!({
            "class_type": clip_class,
            "inputs": {
                "clip_name": clip_name,
                "type": clip_type
            }
        }),
    );
    let clip_source = (clip_id, 0);
    next_id += 1;

    // VAELoader — always needed for split models (use params.vae or a default)
    let vae_id = next_id.to_string();
    let vae_name = params.vae.as_deref().unwrap_or("");
    workflow.insert(
        vae_id.clone(),
        json!({
            "class_type": "VAELoader",
            "inputs": {
                "vae_name": vae_name
            }
        }),
    );
    let vae_source = (vae_id, 0);
    next_id += 1;
    crate::architectures::LoaderOutput {
        model: model_source,
        clip: clip_source,
        vae: vae_source,
        next_id,
    }
}

/// Load model nodes — either a single CheckpointLoaderSimple or split UNETLoader + CLIPLoader + VAELoader.
/// Also handles the LoRA chain and optional separate VAE override.
pub fn load_model_nodes(
    workflow: &mut serde_json::Map<String, Value>,
    mut next_id: u32,
    params: &GenerationParams,
) -> ModelLoadResult {
    let (mut model_source, mut clip_source, mut vae_source);

    // A later stage of a paused run reuses the first stage's loader nodes so
    // the checkpoint is not loaded twice. Only the LoRA chain below is rebuilt,
    // which is what lets the resumed stage add, drop or reweight LoRAs.
    let resumed_base = params.stage.as_ref().and_then(|s| s.base.clone());

    if let Some(base) = resumed_base {
        model_source = base.model;
        clip_source = base.clip;
        vae_source = base.vae;
    } else if params.model_architecture == "nanosaur" {
        // NanoSaurLoader — custom all-in-one loader for Nanosaur models.
        // Outputs: MODEL(0), CLIP(1), VAE(2). Includes its own sampler patch.
        let loader_id = next_id.to_string();
        workflow.insert(
            loader_id.clone(),
            json!({
                "class_type": "NanoSaurLoader",
                "inputs": {
                    "unet_name": params.diffusion_model.as_deref().unwrap_or("nanosaur_diffusion_model.safetensors"),
                    "text_encoder_name": params.clip_model.as_deref().unwrap_or("nanosaur_text_encoder.safetensors"),
                    "vae_name": params.vae.as_deref().unwrap_or("nanosaur_vae_decoder.safetensors"),
                    "uncond_crossover_percent": 1.0,
                    "weight_dtype": "default",
                    "clip_device": "default"
                }
            }),
        );
        model_source = (loader_id.clone(), 0);
        clip_source = (loader_id.clone(), 1);
        vae_source = (loader_id, 2);
        next_id += 1;

        return ModelLoadResult {
            base: BaseSources {
                model: model_source.clone(),
                clip: clip_source.clone(),
                vae: vae_source.clone(),
            },
            model_source,
            clip_source,
            vae_source,
            next_id,
        };
    } else if let Some(loader) =
        crate::architectures::loader(params).filter(|_| params.use_split_model)
    {
        // A registered architecture with its own loaders (several encoders,
        // a custom loader node, ...). The LoRA chain below runs on them.
        let loaded = loader(workflow, next_id, params);
        model_source = loaded.model;
        clip_source = loaded.clip;
        vae_source = loaded.vae;
        next_id = loaded.next_id;
    } else if params.use_split_model {
        let loaded = split_loader_nodes(
            workflow,
            next_id,
            params,
            params.diffusion_model.as_deref().unwrap_or(""),
            misplaced_model_path(params),
        );
        model_source = loaded.model;
        clip_source = loaded.clip;
        vae_source = loaded.vae;
        next_id = loaded.next_id;
    } else {
        // Standard CheckpointLoaderSimple, or the path-based Mooshie loader when the
        // checkpoint physically lives outside models/checkpoints/.
        let checkpoint_id = next_id.to_string();
        let checkpoint_node = if let Some(path) = misplaced_model_path(params) {
            json!({
                "class_type": "MooshieCheckpointLoaderPath",
                "inputs": {
                    "ckpt_path": path
                }
            })
        } else {
            json!({
                "class_type": "CheckpointLoaderSimple",
                "inputs": {
                    "ckpt_name": params.checkpoint
                }
            })
        };
        workflow.insert(checkpoint_id.clone(), checkpoint_node);
        model_source = (checkpoint_id.clone(), 0);
        clip_source = (checkpoint_id.clone(), 1);
        vae_source = (checkpoint_id.clone(), 2);
        next_id += 1;
    }

    let base_model = model_source.clone();
    let base_clip = clip_source.clone();

    // LoRA chain
    for lora in &params.loras {
        if lora.name.trim().is_empty() {
            log::warn!(
                "Skipping LoRA with empty name — this should have been filtered by the frontend"
            );
            continue;
        }
        // Wan 2.2 A14B LoRAs come as high/low-noise pairs; a high-noise half
        // only belongs on the high-noise expert (architectures/wan.rs).
        if !crate::architectures::wan::lora_applies_to_main_model(params, &lora.name) {
            continue;
        }
        let lora_id = next_id.to_string();
        workflow.insert(
            lora_id.clone(),
            json!({
                "class_type": "LoraLoader",
                "inputs": {
                    "model": [model_source.0, model_source.1],
                    "clip": [clip_source.0, clip_source.1],
                    "lora_name": lora.name,
                    "strength_model": lora.strength_model,
                    "strength_clip": lora.strength_clip
                }
            }),
        );
        model_source = (lora_id.clone(), 0);
        clip_source = (lora_id, 1);
        next_id += 1;
    }

    // Optional separate VAE override (only for non-split models, split already has its own VAE).
    // A resumed stage inherits the first stage's VAE source, override included.
    let resumed = params.stage.as_ref().is_some_and(|s| s.base.is_some());
    if !params.use_split_model && !resumed {
        if let Some(ref vae_name) = params.vae {
            if !vae_name.is_empty() {
                let vae_id = next_id.to_string();
                workflow.insert(
                    vae_id.clone(),
                    json!({
                        "class_type": "VAELoader",
                        "inputs": {
                            "vae_name": vae_name
                        }
                    }),
                );
                vae_source = (vae_id, 0);
                next_id += 1;
            }
        }
    }

    // Anima TeaCache — wraps the fully-assembled model (after LoRAs) in a
    // step-caching function. Inserted here rather than as a post-hoc inject_*
    // step in `build_workflow` because this is the one function every
    // Anima-capable template routes through, including `style_transfer::build`,
    // which bypasses the entire `inject_*` pipeline.
    // The character reference runs its own Anima forward pass with an extra
    // reference call per step, which TeaCache's step cache was not built for,
    // so TeaCache stays off while it is on.
    if params.model_architecture == "anima"
        && params.anima_teacache_enabled
        && !style_ref::anima_ref_active(params)
    {
        let teacache_id = next_id.to_string();
        workflow.insert(
            teacache_id.clone(),
            json!({
                "class_type": "MooshieAnimaTeaCache",
                "inputs": {
                    "model": [model_source.0, model_source.1],
                    "rel_l1_thresh": 0.15,
                    "start_step": 2,
                    "end_step": -2,
                    "total_steps": params.steps
                }
            }),
        );
        model_source = (teacache_id, 0);
        next_id += 1;
    }

    ModelLoadResult {
        base: BaseSources {
            model: base_model,
            clip: base_clip,
            vae: vae_source.clone(),
        },
        model_source,
        clip_source,
        vae_source,
        next_id,
    }
}

/// `video_metadata_supported` is the result of probing the ComfyUI server for a
/// `MooshieSaveVideo` new enough to declare `metadata_json`. It is ignored for
/// image modes, which embed metadata in Rust after the fact.
pub fn build_workflow(
    params: &GenerationParams,
    seed: i64,
    video_metadata_supported: bool,
) -> Value {
    if params.mode == "video" {
        // Video builds its own complete graph and must bypass finish_workflow
        // (upscale/facefix/segment chains and MooshieSaveImage are image-only).
        return video::build(params, seed, video_metadata_supported);
    }

    let workflow = if pause_resume_active(params) {
        build_paused_workflow(params, seed)
    } else if params.style_transfer_enabled && params.model_architecture == "anima" {
        let result = style_transfer::build(params, seed);
        finish_workflow(result, params, seed)
    } else if moody_moss::area_detail_active(params) {
        let result = moody_moss::build_area_detail(params, seed);
        finish_workflow(result, &moody_moss::area_detail_finish_params(params), seed)
    } else {
        let result = build_image_stage(params, seed);
        finish_workflow(result, params, seed)
    };
    apply_architecture_text_encode(workflow, params)
}

/// Rewrite prompt encoders for a registered architecture whose text encoder
/// needs its own node. Runs on the finished graph so every template and
/// appended chain (hires fix, face fix, segment detail) is covered.
fn apply_architecture_text_encode(mut workflow: Value, params: &GenerationParams) -> Value {
    if let Some(map) = workflow.as_object_mut() {
        crate::architectures::apply_text_encode(map, params);
    }
    workflow
}

/// Whether this request pauses partway through sampling or resumes a paused run.
fn pause_resume_active(params: &GenerationParams) -> bool {
    params.mode == "txt2img" && (params.pause_at_step.is_some() || !params.resume_stages.is_empty())
}

/// Settings that cannot take part in a paused run.
///
/// Style transfer samples through its own `SamplerCustomAdvanced` graph, which
/// has no start/end step, and Anima TeaCache keeps a step counter inside the
/// cached model patch that would carry over from one stage into the next. Both
/// are switched off for every stage rather than rejected, so a user who pauses
/// simply gets the plain sampler.
fn strip_unpausable_settings(params: &mut GenerationParams) {
    params.style_transfer_enabled = false;
    params.anima_teacache_enabled = false;
    params.easycache_enabled = false;
}

/// Assemble a paused or resumed txt2img run.
///
/// Every earlier stage is rebuilt from the parameters it originally ran with,
/// producing byte-identical nodes with the same IDs, so ComfyUI's execution
/// cache hands back its latent instead of sampling it again. This request's
/// settings then become the final stage, sampling from the last cached latent.
/// Only the final stage is decoded and saved.
fn build_paused_workflow(params: &GenerationParams, seed: i64) -> Value {
    let mut combined = serde_json::Map::new();
    let mut next_id: u32 = 1;
    let mut start_step: u32 = 0;
    let mut latent: Option<(String, u32)> = None;
    let mut base: Option<BaseSources> = None;
    // The first stage fixes the schedule every pause step indexes into.
    let first = params
        .resume_stages
        .first()
        .map(|stage| stage.params.as_ref())
        .unwrap_or(params);
    // Only the boundary before the final step is needed by the edit/tail
    // nodes, so the extra schedule step reproduces KSampler's paused sigma
    // without needing to remove its penultimate entry here.
    let schedule = Some((
        first.scheduler.clone(),
        first.steps + u32::from(sampler_discards_penultimate_sigma(&first.sampler_name)),
    ));

    for stage in &params.resume_stages {
        let mut stage_params = (*stage.params).clone();
        // A stage's own history is already covered by the stages before it.
        stage_params.resume_stages.clear();
        strip_unpausable_settings(&mut stage_params);
        // The frontend never sends `resolved_model_path`; the generate command
        // fills it in per request. The model cannot change across a paused
        // run, so the path resolved for this request is the one the stage
        // was built with, and the loader node must come out identical.
        if stage_params.resolved_model_path.is_none() {
            stage_params.resolved_model_path = params.resolved_model_path.clone();
        }
        let end_step = stage_params.pause_at_step;
        stage_params.stage = Some(StageContext {
            first_id: next_id,
            start_step,
            end_step,
            latent: latent.clone(),
            base: base.clone(),
            schedule: schedule.clone(),
            custom_tail: false,
        });

        let result = build_image_stage(&stage_params, stage.seed);
        let mut workflow = result.workflow;
        // The intermediate was decoded when the stage was first shown; the
        // resumed graph only needs its latent.
        workflow.remove(&result.image_output.0);
        combined.extend(workflow);

        next_id = result.next_id;
        latent = Some((result.sampler_id, 0));
        if base.is_none() {
            base = result.base_sources;
        }
        start_step = end_step.unwrap_or(start_step);
    }

    let mut final_params = params.clone();
    final_params.resume_stages.clear();
    strip_unpausable_settings(&mut final_params);
    // A finishing stage may sample the rest on another scheduler or step
    // count; validation guarantees that never happens on a stage that pauses.
    let custom_tail = latent.is_some()
        && params.pause_at_step.is_none()
        && (params.scheduler != first.scheduler
            || params.steps != first.steps
            || sampler_discards_penultimate_sigma(&params.sampler_name)
                != sampler_discards_penultimate_sigma(&first.sampler_name));
    final_params.stage = Some(StageContext {
        first_id: next_id,
        start_step,
        end_step: params.pause_at_step,
        latent,
        base,
        schedule,
        custom_tail,
    });

    let mut result = build_image_stage(&final_params, seed);
    combined.extend(std::mem::take(&mut result.workflow));
    result.workflow = combined;
    finish_workflow(result, &final_params, seed)
}

/// Build one image template plus the model/conditioning patches that every
/// image mode shares. `finish_workflow` appends the post-process chains.
fn build_image_stage(params: &GenerationParams, seed: i64) -> WorkflowResult {
    if is_checkpoint_free_refine(params) {
        return img2img::build_checkpoint_free_refine(params);
    }

    // A registered architecture's dedicated graph for this mode, else the
    // generic template.
    let mut result = if let Some(build) = crate::architectures::builder(params) {
        build(params, seed)
    } else {
        match params.mode.as_str() {
            "img2img" => img2img::build(params, seed),
            "inpainting" => inpainting::build(params, seed),
            "outpainting" => outpainting::build(params, seed),
            "image_edit" => image_edit::build(params, seed),
            _ => txt2img::build(params, seed),
        }
    };

    // Apply rectified flow scheduling for SD3/Flux/AuraFlow (patches model before sampling)
    inject_rectified_flow(&mut result, params);

    // v-prediction + zero-terminal SNR for NoobAI / Illustrious SDXL variants
    inject_vpred_zsnr_sampling(&mut result, params);

    // Apply FluxGuidance for Flux Dev (positive conditioning guidance)
    inject_flux_guidance(&mut result, params);

    // Apply Smart Guidance (positive-biased adaptive guidance) — patches model so all
    // downstream KSamplers (main, upscale, facefix) inherit it.
    inject_smart_guidance(&mut result, params);

    // NAG + APG (core ComfyUI model patchers) for SDXL-family models
    inject_sdxl_guidance_extras(&mut result, params);

    // BlockSparseAttention (ComfyUI v0.48+ built-in Spark/Sol sparse attention)
    inject_sparse_attention(&mut result, params);

    // Inject enabled ControlNet stack (up to MAX_CONTROLNET_SLOTS)
    let active_cns = controlnet::active_controlnets(params);
    if !active_cns.is_empty() {
        if params.model_architecture == "anima" {
            let mask = params.mask_image.as_deref();
            for cn in &active_cns {
                if cn
                    .controlnet_model
                    .as_deref()
                    .is_some_and(|m| !m.trim().is_empty())
                    && cn.image.as_deref().is_some_and(|i| !i.trim().is_empty())
                {
                    controlnet::inject_anima_lllite(&mut result, cn, mask);
                }
            }
        } else {
            let mut injected_any = false;
            for cn in &active_cns {
                if cn
                    .controlnet_model
                    .as_deref()
                    .is_some_and(|m| !m.trim().is_empty())
                    && cn.image.as_deref().is_some_and(|i| !i.trim().is_empty())
                {
                    controlnet::inject_controlnet(&mut result, cn);
                    injected_any = true;
                }
            }
            if injected_any {
                // Rewire the primary KSampler once after chaining all ControlNet layers
                if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
                    if let Some(inputs) = sampler_node.get_mut("inputs") {
                        inputs["positive"] =
                            json!([result.positive_source.0, result.positive_source.1]);
                        inputs["negative"] =
                            json!([result.negative_source.0, result.negative_source.1]);
                    }
                }
            }
        }
    }

    // Inject style reference if enabled (IP-Adapter for SD1.5/SDXL, Flux Redux for Flux.1)
    if params.style_ref_enabled && params.mode != "video" && params.mode != "image_edit" {
        if style_ref::family_supports_style_ref(&params.model_architecture) {
            style_ref::inject_style_ref(&mut result, params);
        }
    }

    // Guide image (txt2img). After every model patch above, so it wraps the
    // final model and its schedule percentages read the final sampling shift.
    // Skipped on Moody Moss 4K HD: its main sampler runs on a 1.5x upscaled
    // latent, so a base-sized guide latent would mismatch its dimensions and
    // sync_moody_moss_first_pass would also mirror the main sampler's model.
    if !txt2img::moody_moss_hd_active(params) {
        guide_image::inject_guide_image(&mut result, params);
    }

    // ComfyUI v0.50.0 native performance & tiling patches. Placed after
    // ControlNet/style_ref/guide_image and before resume stage / manual sigmas
    // / multi-pass sampler sync so every pass sees the patched model and VAE.
    inject_seamless_tiling(&mut result, params);
    inject_easycache(&mut result, params);
    inject_torch_compile(&mut result, params);

    // Resumed stage extras (sigma tail, painted edit). Last, because they
    // read the schedule off the fully patched model the injects above built.
    inject_resume_stage(&mut result, params, seed);

    // A registered family distilled for a fixed sigma schedule (Turbo models).
    crate::architectures::apply_manual_sigmas(&mut result, params);

    // The patches above rewire only the main sampler, which for Moody Moss
    // 4K HD is the second pass. The first pass must see the same model and
    // conditioning.
    if txt2img::moody_moss_hd_active(params) {
        sync_moody_moss_first_pass(&mut result);
    }
    if crate::architectures::wan::two_expert_active(params) {
        crate::architectures::wan::sync_high_noise_pass(&mut result);
    }
    if crate::architectures::sensenova::self_correction_active(params) {
        crate::architectures::sensenova::sync_self_correction_samplers(&mut result);
    }

    result
}

/// Copy the main sampler's model and conditioning onto the Moody Moss first
/// pass, found through the `LatentUpscaleBy` that feeds the main sampler.
fn sync_moody_moss_first_pass(result: &mut WorkflowResult) {
    let Some(main_inputs) = result
        .workflow
        .get(&result.sampler_id)
        .and_then(|node| node.get("inputs"))
        .cloned()
    else {
        return;
    };
    let linked_id = |value: &Value| value.get(0).and_then(Value::as_str).map(str::to_string);
    let Some(upscale_id) = linked_id(&main_inputs["latent_image"]) else {
        return;
    };
    let Some(first_id) = result
        .workflow
        .get(&upscale_id)
        .filter(|node| node["class_type"] == "LatentUpscaleBy")
        .and_then(|node| linked_id(&node["inputs"]["samples"]))
    else {
        return;
    };
    if let Some(first_inputs) = result
        .workflow
        .get_mut(&first_id)
        .filter(|node| node["class_type"] == "KSamplerAdvanced")
        .and_then(|node| node.get_mut("inputs"))
    {
        for key in ["model", "positive", "negative"] {
            first_inputs[key] = main_inputs[key].clone();
        }
    }
}

/// Wire up what a resumed stage needs beyond KSamplerAdvanced's step range.
///
/// Both extras need the paused run's schedule as a sigma tensor, rebuilt with
/// `BasicScheduler` on the fully patched model (the same model the first
/// stage's sampler saw, so the sigmas match):
///
/// - a **painted edit**: the edited preview is loaded, scaled to the run's
///   size, VAE-encoded and handed to `MooshieResumeEdit`, which noises it to
///   the paused sigma and blends it into the paused latent under the mask.
///   The sampler then starts from that blend instead of the paused latent.
/// - a **custom tail**: `MooshieSigmaTail` turns the paused sigma into a
///   fresh schedule on this stage's scheduler and remaining step count, and
///   the template's `SamplerCustom` samples it.
fn inject_resume_stage(result: &mut WorkflowResult, params: &GenerationParams, seed: i64) {
    let Some(stage) = params.stage.as_ref() else {
        return;
    };
    let Some(paused_latent) = stage.latent.clone() else {
        return;
    };
    let Some((scheduler, steps)) = stage.schedule.clone() else {
        return;
    };
    let wants_edit = params
        .resume_edit_image
        .as_deref()
        .is_some_and(|name| !name.trim().is_empty());
    if !wants_edit && !stage.custom_tail {
        return;
    }

    let sigmas_id = result.next_id.to_string();
    result.workflow.insert(
        sigmas_id.clone(),
        json!({
            "class_type": "BasicScheduler",
            "inputs": {
                "model": [result.model_source.0.clone(), result.model_source.1],
                "scheduler": scheduler,
                "steps": steps,
                "denoise": 1.0
            }
        }),
    );
    result.next_id += 1;

    if wants_edit {
        let load_id = result.next_id.to_string();
        result.workflow.insert(
            load_id.clone(),
            json!({
                "class_type": "LoadImage",
                "inputs": {
                    "image": params.resume_edit_image.as_deref().unwrap_or("")
                }
            }),
        );
        result.next_id += 1;

        let scale_id = result.next_id.to_string();
        result.workflow.insert(
            scale_id.clone(),
            json!({
                "class_type": "ImageScale",
                "inputs": {
                    "image": [load_id, 0],
                    "width": params.width,
                    "height": params.height,
                    "upscale_method": "lanczos",
                    "crop": "disabled"
                }
            }),
        );
        result.next_id += 1;

        let encode_id = result.next_id.to_string();
        result.workflow.insert(
            encode_id.clone(),
            json!({
                "class_type": "VAEEncode",
                "inputs": {
                    "pixels": [scale_id, 0],
                    "vae": [result.vae_source.0.clone(), result.vae_source.1]
                }
            }),
        );
        result.next_id += 1;

        let mask_source = params
            .resume_edit_mask
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .map(|name| {
                let mask_id = result.next_id.to_string();
                result.workflow.insert(
                    mask_id.clone(),
                    json!({
                        "class_type": "LoadImageMask",
                        "inputs": {
                            "image": name,
                            "channel": "red"
                        }
                    }),
                );
                result.next_id += 1;
                mask_id
            });

        let blend_id = result.next_id.to_string();
        let mut inputs = json!({
            "model": [result.model_source.0.clone(), result.model_source.1],
            "sigmas": [sigmas_id.clone(), 0],
            "at_step": stage.start_step,
            "edited_latent": [encode_id, 0],
            "paused_latent": [paused_latent.0, paused_latent.1],
            // Offset so the edit's noise differs from the sampler's own.
            "seed": (seed as u64).wrapping_add(11)
        });
        if let Some(mask_id) = mask_source {
            inputs["mask"] = json!([mask_id, 0]);
        }
        result.workflow.insert(
            blend_id.clone(),
            json!({
                "class_type": "MooshieResumeEdit",
                "inputs": inputs
            }),
        );
        result.next_id += 1;

        if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
            if let Some(inputs) = sampler_node.get_mut("inputs") {
                inputs["latent_image"] = json!([blend_id, 0]);
            }
        }
    }

    if stage.custom_tail {
        let tail_id = result.next_id.to_string();
        result.workflow.insert(
            tail_id.clone(),
            json!({
                "class_type": "MooshieSigmaTail",
                "inputs": {
                    "model": [result.model_source.0.clone(), result.model_source.1],
                    "sigmas": [sigmas_id, 0],
                    "at_step": stage.start_step,
                    "scheduler": params.scheduler,
                    "steps": params.steps.saturating_sub(stage.start_step).max(1)
                }
            }),
        );
        result.next_id += 1;

        if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
            if let Some(inputs) = sampler_node.get_mut("inputs") {
                inputs["sigmas"] = json!([tail_id, 0]);
            }
        }
    }
}

/// Seed for an appended refinement sampler: the generation seed plus the
/// chain's fixed offset (`+1` upscale, `+2` face fix, `+3 + i` per segment).
///
/// ComfyUI seeds are unsigned 64-bit, and a resolved seed can be as large as
/// `i64::MAX`, so the sum is taken in `u64` and wraps within that range
/// instead of overflowing.
pub(crate) fn offset_seed(seed: i64, offset: u64) -> u64 {
    (seed as u64).wrapping_add(offset)
}

fn finish_workflow(mut result: WorkflowResult, params: &GenerationParams, seed: i64) -> Value {
    // A stage that stops partway through the schedule produces a half-denoised
    // preview for the user to look at, not a finished image: upscaling,
    // face fixing or segment refinement would run on noise. Those chains run
    // once, on the stage that completes the schedule.
    let intermediate = params
        .stage
        .as_ref()
        .is_some_and(|stage| stage.end_step.is_some());
    let pre_upscale_image = result.image_output.clone();
    let final_image = if params.upscale_enabled && !intermediate {
        upscale::append_upscale_chain(&mut result, params, seed)
    } else {
        result.image_output.clone()
    };

    // Optionally save the base image before upscaling. Skipped in refine-only
    // mode, where the pre-upscale image is just the unchanged input image.
    if params.upscale_enabled
        && params.save_pre_upscale_image
        && !params.refine_only
        && !intermediate
    {
        let pre_save_id = result.next_id.to_string();
        result.next_id += 1;
        let output_format = match params.output_format.as_str() {
            "jxl" => "jxl_raw",
            "webp" => "webp_raw",
            _ => "png",
        };
        result.workflow.insert(
            pre_save_id,
            json!({
                "class_type": "MooshieSaveImage",
                "inputs": {
                    "images": [pre_upscale_image.0, pre_upscale_image.1],
                    "bit_depth": params.output_bit_depth,
                    "output_format": output_format
                }
            }),
        );
    }

    // Apply face fix (FaceDetailer) after upscale if enabled
    let final_image = if params.facefix_enabled && !intermediate {
        facefix::append_facefix_chain(&mut result, params, final_image, seed)
    } else {
        final_image
    };

    // Apply <segment:...> auto-refinement after facefix so face fix results
    // feed into segment detection.
    let final_image = if !params.detail_segments.is_empty() && !intermediate {
        segment_detail::append_segment_chain(&mut result, params, final_image, seed)
    } else {
        final_image
    };

    // Moody Moss 4K HD finishing (face detail, skin contrast, SeedVR2 blend),
    // last so SeedVR2 restores the fully detailed image.
    let final_image = if !intermediate {
        moody_moss::append_finish(&mut result, params, final_image, seed)
    } else {
        final_image
    };

    let save_id = result.next_id.to_string();
    let output_format = match params.output_format.as_str() {
        "jxl" => "jxl_raw",
        "webp" => "webp_raw",
        _ => "png",
    };
    result.workflow.insert(
        save_id,
        json!({
            "class_type": "MooshieSaveImage",
            "inputs": {
                "images": [final_image.0, final_image.1],
                "bit_depth": params.output_bit_depth,
                "output_format": output_format
            }
        }),
    );

    Value::Object(result.workflow)
}

/// Returns the frontend v-pred flag.
pub fn is_vpred_model(params: &GenerationParams) -> bool {
    params.is_vpred_model
}

/// Returns true when the resolved architecture uses a 16-channel latent bucket.
/// Anima/Wan (Wan2.1-based) need this — a 4-channel latent fails at decode.
pub fn needs_sd3_latent(params: &GenerationParams) -> bool {
    crate::architectures::sd3::is_sd3(&params.model_architecture)
        || matches!(
            params.model_architecture.as_str(),
            "flux"
                | "flux1d"
                | "flux1s"
                | "flux1krea"
                | "chroma"
                | "zib"
                | "zit"
                | "qwen"
                | "qwen_edit"
                | "qwen_edit_plus"
                | "flux1kontext"
                | "anima"
                | "krea2"
        )
}

/// Returns true when the resolved architecture uses the Flux.2 latent node.
pub fn needs_flux2_latent(params: &GenerationParams) -> bool {
    matches!(
        params.model_architecture.as_str(),
        "flux2d"
            | "flux2klein9b"
            | "flux2klein9bbase"
            | "flux2klein4b"
            | "flux2klein4bbase"
            | "flux3klein"
            | "flux3kleinbase"
            | "mossimage"
            | "mossimagebase"
            | "ideogram4"
            | "ideogram46"
    )
}

/// TODO:
/// flux2 uses "Flux2Scheduler" - adding this would be fairly complex, because it is not compatible with the current scheduler UI and would require a separate workflow path.

/// Insert a VAE decode node into the workflow.
/// Uses `VAEDecodeTiled` for Mugen (Flux2VAE SDXL requires tiled decode to handle the larger
/// latent space correctly), and standard `VAEDecode` for all other architectures.
/// Returns `(decode_node_id, next_id)`.
pub fn insert_vae_decode(
    workflow: &mut serde_json::Map<String, Value>,
    next_id: u32,
    sampler_id: &str,
    vae_source: &(String, u32),
    params: &GenerationParams,
) -> (String, u32) {
    let decode_id = next_id.to_string();
    if params.model_architecture == "mugen" {
        workflow.insert(
            decode_id.clone(),
            json!({
                "class_type": "VAEDecodeTiled",
                "inputs": {
                    "samples": [sampler_id, 0],
                    "vae": [vae_source.0, vae_source.1],
                    "tile_size": 512,
                    "overlap": 64,
                    "temporal_size": 64,
                    "temporal_overlap": 8
                }
            }),
        );
    } else {
        workflow.insert(
            decode_id.clone(),
            json!({
                "class_type": "VAEDecode",
                "inputs": {
                    "samples": [sampler_id, 0],
                    "vae": [vae_source.0, vae_source.1]
                }
            }),
        );
    }
    (decode_id, next_id + 1)
}

/// SDXL-architecture families: the UNet that area conditioning
/// (`ConditioningSetAreaPercentage`) is wired for. Mirrors the frontend's
/// `familyIsSdxlLike` (`src/lib/utils/modelFamily.ts`), which decides whether
/// `positive_regions` are sent at all, so a region the UI accepted is never
/// silently dropped here.
pub fn is_sdxl_like_family(arch: &str) -> bool {
    matches!(arch, "sdxl" | "illustrious" | "pony" | "mugen")
}

/// Positive prompt context for the `<segment:...>` detailer encodes (main
/// prompt and schedule segments).
///
/// LoRA tags are deliberately not added: core `CLIPTextEncode` has no LoRA
/// syntax and would encode `<lora:name:weight>` as literal prompt text. LoRAs
/// reach the detailers through the loader chain's model and CLIP instead.
pub fn build_regional_context_prompt(params: &GenerationParams) -> String {
    let mut parts: Vec<String> = Vec::new();

    let base = params.positive_prompt.trim();
    if !base.is_empty() {
        parts.push(base.to_string());
    }

    for segment in &params.positive_segments {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }
        if parts.iter().any(|p| p == text) {
            continue;
        }
        parts.push(text.to_string());
    }

    parts.join(", ")
}

/// Merge global context with a local prompt (a `<segment:...>` detailer prompt).
///
/// Not used for `positive_regions`: the frontend already merges each region
/// with its own context (which leaves scheduled segments out on purpose), so
/// merging again here would repeat the base prompt.
pub fn merge_regional_encode_text(context: &str, region_text: &str) -> String {
    let context = context.trim();
    let local = region_text.trim();
    if local.is_empty() {
        return context.to_string();
    }
    if context.is_empty() {
        return local.to_string();
    }
    if local.contains(context) || context.contains(local) {
        return if local.len() >= context.len() {
            local.to_string()
        } else {
            format!("{context}, {local}")
        };
    }
    format!("{context}, {local}")
}

/// Remove `<lora:name:weight>` tags from text bound for core `CLIPTextEncode`,
/// which has no LoRA syntax and would encode them as literal prompt text. The
/// frontend puts them into regional prompt context, and users type them into
/// the prompt itself; the LoRAs are applied by the loader chain.
///
/// Like the frontend's tag matcher, a `<` right after `:` is not a tag (the
/// `:<` emoticon escape), and an unterminated tag is left alone. Commas left
/// dangling by a removed tag are tidied; text without tags is returned as is.
pub fn strip_lora_tags(text: &str) -> String {
    const OPEN: &str = "<lora:";
    // ASCII lowercasing keeps byte offsets identical to `text`.
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut copied_to = 0;
    let mut search_from = 0;
    let mut removed = false;
    while let Some(offset) = lower[search_from..].find(OPEN) {
        let start = search_from + offset;
        if text[..start].ends_with(':') {
            search_from = start + 1;
            continue;
        }
        let Some(len) = text[start..].find('>') else {
            break;
        };
        out.push_str(&text[copied_to..start]);
        copied_to = start + len + 1;
        search_from = copied_to;
        removed = true;
    }
    if !removed {
        return text.to_string();
    }
    out.push_str(&text[copied_to..]);
    out.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Helpers for tests that build a whole image workflow and inspect the graph.
#[cfg(test)]
pub(crate) mod graph_test_util {
    use crate::comfyui::types::GenerationParams;
    use serde_json::Value;

    /// Minimal params for a full `build_workflow` run.
    pub fn params(mode: &str, arch: &str) -> GenerationParams {
        GenerationParams {
            mode: mode.to_string(),
            positive_prompt: "1girl, smiling".to_string(),
            negative_prompt: "blurry".to_string(),
            checkpoint: "model.safetensors".to_string(),
            model_architecture: arch.to_string(),
            sampler_name: "euler".to_string(),
            scheduler: "normal".to_string(),
            steps: 20,
            cfg: 5.0,
            width: 1024,
            height: 1024,
            batch_size: 1,
            denoise: 1.0,
            upscale_denoise: 0.4,
            upscale_steps: 10,
            input_image: Some("input.png".to_string()),
            mask_image: Some("mask.png".to_string()),
            output_format: "png".to_string(),
            ..GenerationParams::default()
        }
    }

    pub fn build(params: &GenerationParams) -> Value {
        super::build_workflow(params, 42, false)
    }

    /// `(id, node)` of every node of a class.
    pub fn nodes<'a>(workflow: &'a Value, class_type: &str) -> Vec<(&'a str, &'a Value)> {
        workflow
            .as_object()
            .expect("workflow is an object")
            .iter()
            .filter(|(_, node)| node["class_type"] == class_type)
            .map(|(id, node)| (id.as_str(), node))
            .collect()
    }

    /// The only node of a class.
    pub fn single<'a>(workflow: &'a Value, class_type: &str) -> &'a Value {
        let found = nodes(workflow, class_type);
        assert_eq!(found.len(), 1, "expected exactly one {class_type}");
        found[0].1
    }

    /// The node a `[id, output]` input links to.
    pub fn linked<'a>(workflow: &'a Value, link: &Value) -> &'a Value {
        let id = link[0].as_str().expect("input is a link");
        &workflow[id]
    }
}

#[cfg(test)]
mod regional_prompt_tests {
    use super::graph_test_util::{build, nodes, params};
    use super::*;
    use crate::comfyui::types::{PositiveRegion, PromptSegment};

    fn region(text: &str) -> PositiveRegion {
        PositiveRegion {
            text: text.to_string(),
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 1.0,
            strength: 1.0,
        }
    }

    fn encoded_texts(workflow: &serde_json::Value) -> Vec<String> {
        nodes(workflow, "CLIPTextEncode")
            .into_iter()
            .map(|(_, node)| node["inputs"]["text"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn every_sdxl_like_family_the_frontend_sends_regions_for_gets_them() {
        for arch in ["sdxl", "illustrious", "pony", "mugen"] {
            let mut p = params("txt2img", arch);
            p.positive_regions = vec![region("1girl, smiling, red hair")];
            let workflow = build(&p);
            assert_eq!(
                nodes(&workflow, "ConditioningSetAreaPercentage").len(),
                1,
                "{arch}: region was dropped"
            );
        }
        // Families without SDXL area conditioning still skip them.
        let mut p = params("txt2img", "flux1d");
        p.positive_regions = vec![region("1girl, red hair")];
        assert!(nodes(&build(&p), "ConditioningSetAreaPercentage").is_empty());
    }

    #[test]
    fn region_text_is_encoded_as_sent_without_lora_tags() {
        let mut p = params("txt2img", "pony");
        // The frontend merges the region with the base prompt and LoRA tags,
        // and keeps scheduled segments out of it.
        p.positive_segments = vec![PromptSegment {
            text: "snowing".to_string(),
            start: 0.5,
            end: 1.0,
        }];
        p.loras = vec![crate::comfyui::types::LoraParam {
            name: "style.safetensors".to_string(),
            strength_model: 0.8,
            strength_clip: 0.8,
        }];
        p.positive_regions = vec![region(
            "1girl, smiling, <lora:style.safetensors:0.8>, red hair",
        )];
        let workflow = build(&p);

        let area = nodes(&workflow, "ConditioningSetAreaPercentage")[0].1;
        let encode = &workflow[area["inputs"]["conditioning"][0].as_str().unwrap()];
        assert_eq!(encode["inputs"]["text"], "1girl, smiling, red hair");
        for text in encoded_texts(&workflow) {
            assert!(!text.contains("<lora:"), "LoRA tag reached CLIP: {text}");
        }
    }

    #[test]
    fn strip_lora_tags_keeps_everything_else() {
        assert_eq!(
            strip_lora_tags("a, <LoRA:x.safetensors:1>, b, <lora:y:0.5>"),
            "a, b"
        );
        assert_eq!(strip_lora_tags("<lora:x:1>, a"), "a");
        assert_eq!(strip_lora_tags("<lora:x:1>"), "");
        // No tag: untouched, including spacing.
        assert_eq!(strip_lora_tags("a,b ,  c"), "a,b ,  c");
        // `:<` is the emoticon escape, and an unclosed tag is not a tag.
        assert_eq!(strip_lora_tags("smile :<lora:x>"), "smile :<lora:x>");
        assert_eq!(strip_lora_tags("a, <lora:x"), "a, <lora:x");
    }

    #[test]
    fn segment_detail_context_has_no_lora_tags() {
        let mut p = params("txt2img", "sdxl");
        p.loras = vec![crate::comfyui::types::LoraParam {
            name: "style.safetensors".to_string(),
            strength_model: 1.0,
            strength_clip: 1.0,
        }];
        p.detail_segments = vec![crate::comfyui::types::DetailSegment {
            target: "face".to_string(),
            prompt: "blue eyes <lora:eyes:0.6>".to_string(),
            creativity: 0.4,
            threshold: 0.5,
        }];
        let workflow = build(&p);
        let detailer = nodes(&workflow, "MooshieSegmentDetailer")[0].1;
        let encode = &workflow[detailer["inputs"]["positive"][0].as_str().unwrap()];
        assert_eq!(encode["inputs"]["text"], "1girl, smiling, blue eyes");
    }
}

#[cfg(test)]
mod validation_and_seed_tests {
    use super::graph_test_util::{build, linked, nodes, params, single};
    use super::*;
    use crate::comfyui::types::{ControlNetParam, DetailSegment};

    #[test]
    fn refinement_seeds_wrap_within_comfyuis_unsigned_range() {
        let mut p = params("txt2img", "sdxl");
        p.upscale_enabled = true;
        p.upscale_method = "latent".to_string();
        p.upscale_scale = 1.5;
        p.facefix_enabled = true;
        p.detail_segments = vec![DetailSegment {
            target: "hand".to_string(),
            prompt: String::new(),
            creativity: 0.4,
            threshold: 0.5,
        }];
        // Would overflow (and panic in debug builds) with plain i64 addition.
        let workflow = build_workflow(&p, i64::MAX, false);
        let top = 1u64 << 63;

        let samplers = nodes(&workflow, "KSampler");
        let mut seeds: Vec<u64> = samplers
            .iter()
            .map(|(_, n)| n["inputs"]["seed"].as_u64().unwrap())
            .collect();
        seeds.sort_unstable();
        assert_eq!(seeds, vec![i64::MAX as u64, top], "base and upscale");
        assert_eq!(
            single(&workflow, "MooshieFaceDetailer")["inputs"]["seed"],
            top + 1
        );
        assert_eq!(
            single(&workflow, "MooshieSegmentDetailer")["inputs"]["seed"],
            top + 2
        );
        assert_eq!(offset_seed(-1, 1), 0, "wraps instead of overflowing");
    }

    #[test]
    fn image_edit_rejects_a_family_without_an_edit_graph() {
        let mut p = params("image_edit", "sdxl");
        p.edit_reference_images = vec!["ref.png".to_string()];
        let err = validate_generation_params(&p).unwrap_err();
        assert!(err.contains("Image Edit mode needs"), "{err}");
        assert!(err.contains("sdxl"), "{err}");

        for arch in ["qwen_edit", "qwen_edit_plus", "flux1kontext", "anima"] {
            p.model_architecture = arch.to_string();
            assert!(validate_generation_params(&p).is_ok(), "{arch}");
        }
    }

    #[test]
    fn krea2_image_edit_needs_an_edit_lora() {
        let mut p = params("image_edit", "krea2");
        p.edit_reference_images = vec!["ref.png".to_string()];
        p.krea2_edit_method = "identity".to_string();
        let err = validate_generation_params(&p).unwrap_err();
        assert!(err.contains("Identity Edit needs its edit LoRA"), "{err}");

        p.krea2_edit_lora = "krea2_identity_edit_v2_r128.safetensors".to_string();
        assert!(validate_generation_params(&p).is_ok());

        // txt2img on Krea 2 never needs one.
        let p = params("txt2img", "krea2");
        assert!(validate_generation_params(&p).is_ok());
    }

    #[test]
    fn flux3_klein_needs_the_flux3_clip_type_and_a_qwen3vl_4b_encoder() {
        let mut p = params("image_edit", "flux3klein");
        p.edit_reference_images = vec!["ref.png".to_string()];
        p.use_split_model = true;
        p.diffusion_model = Some("flux3-image-klein-int8-convrot.safetensors".to_string());
        p.clip_model = Some("qwen3vl_4b_fp8_scaled.safetensors".to_string());
        p.clip_type = Some("flux3".to_string());
        assert!(validate_generation_params(&p).is_ok());
        assert!(
            needs_flux2_latent(&p),
            "FLUX 3 samples in the Flux 2 latent space"
        );

        p.clip_type = Some("krea2".to_string());
        let err = validate_generation_params(&p).unwrap_err();
        assert!(err.contains("\"flux3\""), "{err}");

        p.clip_type = Some("flux3".to_string());
        p.clip_model = Some("qwen_3_4b.safetensors".to_string());
        let err = validate_generation_params(&p).unwrap_err();
        assert!(err.contains("Qwen3-VL 4B"), "{err}");
    }

    #[test]
    fn moss_image_needs_the_moss_clip_type_and_a_qwen35_9b_encoder() {
        for family in ["mossimage", "mossimagebase"] {
            let mut p = params("txt2img", family);
            p.use_split_model = true;
            p.diffusion_model = Some("moss_image_sft_int8_convrot.safetensors".to_string());
            p.clip_model = Some("qwen3.5_9b_w4a8_gptq.safetensors".to_string());
            p.clip_type = Some("moss_image".to_string());
            assert!(validate_generation_params(&p).is_ok());
            assert!(
                needs_flux2_latent(&p),
                "MOSS-Image samples in the Flux 2 latent space"
            );

            p.clip_type = Some("flux3".to_string());
            let err = validate_generation_params(&p).unwrap_err();
            assert!(err.contains("\"moss_image\""), "{err}");

            p.clip_type = Some("moss_image".to_string());
            p.clip_model = Some("qwen3vl_4b_fp8_scaled.safetensors".to_string());
            let err = validate_generation_params(&p).unwrap_err();
            assert!(err.contains("qwen3.5_9b_w4a8_gptq"), "{err}");
        }
    }

    #[test]
    fn moss_image_edits_with_up_to_four_references() {
        for family in ["mossimage", "mossimagebase"] {
            let mut p = params("image_edit", family);
            p.use_split_model = true;
            p.diffusion_model = Some("moss_image_sft_int8_convrot.safetensors".to_string());
            p.clip_model = Some("qwen3.5_9b_w4a8_gptq.safetensors".to_string());
            p.clip_type = Some("moss_image".to_string());
            p.edit_reference_images = (0..4).map(|i| format!("ref{i}.png")).collect();
            assert!(validate_generation_params(&p).is_ok());
            assert!(image_edit::supports_family(family));

            p.edit_reference_images.push("ref4.png".to_string());
            let err = validate_generation_params(&p).unwrap_err();
            assert!(err.contains("up to 4"), "{err}");
        }
    }

    #[test]
    fn moss_image_edit_runs_its_dedicated_graph() {
        let mut p = params("image_edit", "mossimage");
        p.use_split_model = true;
        p.diffusion_model = Some("moss_image_sft_int8_convrot.safetensors".to_string());
        p.clip_model = Some("qwen3.5_9b_w4a8_gptq.safetensors".to_string());
        p.clip_type = Some("moss_image".to_string());
        p.vae = Some("flux2-vae_small.safetensors".to_string());
        p.edit_reference_images = vec!["ref0.png".to_string()];
        let workflow = build_workflow(&p, 1, true);
        let classes: Vec<&str> = workflow
            .as_object()
            .expect("workflow object")
            .values()
            .filter_map(|n| n["class_type"].as_str())
            .collect();
        assert!(classes.contains(&"TextEncodeMOSSImageEdit"), "{classes:?}");
        assert!(
            classes.contains(&"SkipLayerGuidanceDiTSimple"),
            "{classes:?}"
        );
    }

    #[test]
    fn controlnet_without_a_model_is_rejected_not_skipped() {
        let mut p = params("txt2img", "sdxl");
        let mut cn = ControlNetParam {
            enabled: true,
            preset: None,
            controlnet_model: None,
            image: Some("pose.png".to_string()),
            preprocessor: None,
            strength: 1.0,
            start_percent: 0.0,
            end_percent: 1.0,
        };
        p.controlnet = Some(cn.clone());
        let err = validate_generation_params(&p).unwrap_err();
        assert!(err.contains("no ControlNet model"), "{err}");

        cn.controlnet_model = Some("  ".to_string());
        p.controlnet = Some(cn.clone());
        assert!(validate_generation_params(&p).is_err());

        cn.controlnet_model = Some("pose.safetensors".to_string());
        p.controlnet = Some(cn.clone());
        assert!(validate_generation_params(&p).is_ok());

        // A disabled panel is still ignored.
        cn.enabled = false;
        cn.controlnet_model = None;
        p.controlnet = Some(cn);
        assert!(validate_generation_params(&p).is_ok());
    }

    #[test]
    fn typed_lora_tags_never_reach_the_main_prompt_encodes() {
        let mut p = params("txt2img", "sdxl");
        p.positive_prompt = "1girl, <lora:style.safetensors:0.8>, smiling".to_string();
        p.negative_prompt = "blurry, <lora:neg:1>".to_string();
        p.positive_segments = vec![PromptSegment {
            text: "snowing <lora:snow:0.5>".to_string(),
            start: 0.5,
            end: 1.0,
        }];
        let workflow = build(&p);
        for (_, node) in nodes(&workflow, "CLIPTextEncode") {
            let text = node["inputs"]["text"].as_str().unwrap();
            assert!(!text.contains("<lora:"), "LoRA tag reached CLIP: {text}");
        }
        let sampler = single(&workflow, "KSampler");
        assert_eq!(
            linked(&workflow, &sampler["inputs"]["negative"])["inputs"]["text"],
            "blurry"
        );

        // Qwen Image Edit encodes through its own node.
        let mut edit = params("image_edit", "qwen_edit");
        edit.edit_reference_images = vec!["ref.png".to_string()];
        edit.positive_prompt = "make it red <lora:x:1>".to_string();
        let workflow = build(&edit);
        let encodes = nodes(&workflow, "TextEncodeQwenImageEdit");
        assert!(encodes
            .iter()
            .any(|(_, n)| n["inputs"]["prompt"] == "make it red"));
    }
}

/// CLIP-based ComfyUI families whose text encoder benefits from splitting
/// `BREAK` boundaries into separate `CLIPTextEncode` chunks chained via
/// `ConditioningConcat`. Non-CLIP encoders (LLM / T5 / Qwen) and NovelAI leave
/// `BREAK` stripped/untouched.
pub fn supports_break_chunking(arch: &str) -> bool {
    matches!(arch, "sd15" | "sdxl" | "illustrious" | "pony" | "mugen")
}

/// Split a prompt on whole-word `BREAK` (or `<break>`) boundaries, trimming
/// whitespace and stray boundary commas from each chunk and dropping empties.
/// Always returns at least one element (possibly `""` for an empty prompt).
pub fn split_break_chunks(prompt: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let bytes = prompt.as_bytes();
    let mut chunk_start = 0usize;
    let mut i = 0usize;

    let trim_chunk = |raw: &str| -> String {
        raw.trim()
            .trim_matches(|c: char| c == ',' || c.is_whitespace())
            .trim()
            .to_string()
    };

    while i < bytes.len() {
        if prompt[i..].starts_with("BREAK") {
            let prev_is_word = prompt[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
            let next_is_word = prompt[i + 5..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
            if !prev_is_word && !next_is_word {
                let piece = trim_chunk(&prompt[chunk_start..i]);
                if !piece.is_empty() {
                    chunks.push(piece);
                }
                i += 5;
                chunk_start = i;
                continue;
            }
        } else if bytes.len() - i >= 7 && prompt[i..].is_char_boundary(7) {
            if prompt[i..i + 7].eq_ignore_ascii_case("<break>") {
                let piece = trim_chunk(&prompt[chunk_start..i]);
                if !piece.is_empty() {
                    chunks.push(piece);
                }
                i += 7;
                chunk_start = i;
                continue;
            }
        }
        let ch_len = prompt[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    let tail = trim_chunk(&prompt[chunk_start..]);
    if !tail.is_empty() {
        chunks.push(tail);
    }
    if chunks.is_empty() {
        chunks.push(String::new());
    }
    chunks
}

/// Encode `text` into one `CLIPTextEncode` (or multiple chained via
/// `ConditioningConcat` when `break_chunks` is enabled and `BREAK` splits it).
pub fn encode_clip_prompt(
    workflow: &mut serde_json::Map<String, Value>,
    mut next_id: u32,
    clip_source: &(String, u32),
    text: &str,
    break_chunks: bool,
) -> ((String, u32), u32) {
    let cleaned = strip_lora_tags(text);
    let chunks = if break_chunks {
        split_break_chunks(&cleaned)
    } else {
        vec![cleaned]
    };

    let mut iter = chunks.into_iter();
    let first_text = iter.next().unwrap_or_default();
    let first_id = next_id.to_string();
    workflow.insert(
        first_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_source.0, clip_source.1],
                "text": first_text
            }
        }),
    );
    next_id += 1;

    let mut current = (first_id, 0u32);
    for chunk in iter {
        let chunk_id = next_id.to_string();
        workflow.insert(
            chunk_id.clone(),
            json!({
                "class_type": "CLIPTextEncode",
                "inputs": {
                    "clip": [clip_source.0, clip_source.1],
                    "text": chunk
                }
            }),
        );
        next_id += 1;

        let concat_id = next_id.to_string();
        workflow.insert(
            concat_id.clone(),
            json!({
                "class_type": "ConditioningConcat",
                "inputs": {
                    "conditioning_to": [current.0, current.1],
                    "conditioning_from": [chunk_id, 0]
                }
            }),
        );
        next_id += 1;
        current = (concat_id, 0);
    }

    (current, next_id)
}

/// Build a conditioning output that combines a base prompt with optional timestep-scheduled segments.
///
/// When `segments` is empty, this creates a single `CLIPTextEncode` and returns its output —
/// identical to the previous behavior with zero overhead.
///
/// When segments are present, each segment gets its own `CLIPTextEncode` → `ConditioningSetTimestepRange`,
/// then all are chained together with `ConditioningCombine`.
///
/// `<lora:name:weight>` tags typed into the prompt are removed from every
/// encoded text (see [`strip_lora_tags`]): the frontend sends them as typed,
/// and only the LoRA panel's entries are loaded.
///
/// Returns `(conditioning_source, next_id)`.
pub fn build_scheduled_conditioning(
    workflow: &mut serde_json::Map<String, Value>,
    next_id: u32,
    clip_source: &(String, u32),
    base_prompt: &str,
    segments: &[PromptSegment],
) -> ((String, u32), u32) {
    build_scheduled_conditioning_with_break(
        workflow,
        next_id,
        clip_source,
        base_prompt,
        segments,
        false,
    )
}

/// Architecture-aware twin of [`build_scheduled_conditioning`]: enables `BREAK`
/// chunking via `ConditioningConcat` for CLIP-based ComfyUI families.
pub fn build_scheduled_conditioning_for_arch(
    workflow: &mut serde_json::Map<String, Value>,
    next_id: u32,
    clip_source: &(String, u32),
    base_prompt: &str,
    segments: &[PromptSegment],
    arch: &str,
) -> ((String, u32), u32) {
    build_scheduled_conditioning_with_break(
        workflow,
        next_id,
        clip_source,
        base_prompt,
        segments,
        supports_break_chunking(arch),
    )
}

fn build_scheduled_conditioning_with_break(
    workflow: &mut serde_json::Map<String, Value>,
    mut next_id: u32,
    clip_source: &(String, u32),
    base_prompt: &str,
    segments: &[PromptSegment],
    break_chunks: bool,
) -> ((String, u32), u32) {
    // Base prompt — always encoded (may be empty if user put everything in segments)
    let (mut combined_source, nid) =
        encode_clip_prompt(workflow, next_id, clip_source, base_prompt, break_chunks);
    next_id = nid;

    if segments.is_empty() {
        return (combined_source, next_id);
    }

    for segment in segments {
        // Encode segment text
        let (seg_clip_source, nid) =
            encode_clip_prompt(workflow, next_id, clip_source, &segment.text, break_chunks);
        next_id = nid;

        // Set timestep range on the segment conditioning
        let range_id = next_id.to_string();
        workflow.insert(
            range_id.clone(),
            json!({
                "class_type": "ConditioningSetTimestepRange",
                "inputs": {
                    "conditioning": [seg_clip_source.0, seg_clip_source.1],
                    "start": segment.start,
                    "end": segment.end
                }
            }),
        );
        next_id += 1;

        // Combine with running chain
        let combine_id = next_id.to_string();
        workflow.insert(
            combine_id.clone(),
            json!({
                "class_type": "ConditioningCombine",
                "inputs": {
                    "conditioning_1": [combined_source.0, combined_source.1],
                    "conditioning_2": [range_id, 0]
                }
            }),
        );
        combined_source = (combine_id, 0);
        next_id += 1;
    }

    (combined_source, next_id)
}

/// Inject rectified flow scheduling for models that use it (SD3, Flux, AuraFlow, Mugen).
/// Patches the model with `ModelSamplingSD3`, `ModelSamplingFlux`, `ModelSamplingAuraFlow`,
/// or for Mugen: `ModelSamplingSD3` with higher shift (8-12 range, default 10).
/// Rewires the KSampler in all cases.
fn inject_rectified_flow(result: &mut WorkflowResult, params: &GenerationParams) {
    // Nanosaur handles flow matching internally via NanoSaurLoader — skip injection
    if params.model_architecture == "nanosaur" {
        return;
    }

    if params.model_architecture == "mugen" {
        // ModelSamplingSD3 with elevated shift for Flux2VAE SDXL (recommended range: 8-12)
        let node_id = result.next_id.to_string();
        result.workflow.insert(
            node_id.clone(),
            json!({
                "class_type": "ModelSamplingSD3",
                "inputs": {
                    "model": [result.model_source.0.clone(), result.model_source.1],
                    "shift": 10.0
                }
            }),
        );
        result.model_source = (node_id, 0);
        result.next_id += 1;

        // Rewire KSampler to use patched model
        if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
            if let Some(inputs) = sampler_node.get_mut("inputs") {
                inputs["model"] = json!([result.model_source.0, result.model_source.1]);
            }
        }
    } else if crate::architectures::sd3::is_sd3(&params.model_architecture) {
        // ModelSamplingSD3 — discrete flow matching with constant shift
        let node_id = result.next_id.to_string();
        result.workflow.insert(
            node_id.clone(),
            json!({
                "class_type": "ModelSamplingSD3",
                "inputs": {
                    "model": [result.model_source.0.clone(), result.model_source.1],
                    "shift": 3.0
                }
            }),
        );
        result.model_source = (node_id, 0);
        result.next_id += 1;

        // Rewire KSampler to use patched model
        if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
            if let Some(inputs) = sampler_node.get_mut("inputs") {
                inputs["model"] = json!([result.model_source.0, result.model_source.1]);
            }
        }
    } else if matches!(
        params.model_architecture.as_str(),
        "flux" | "flux1d" | "flux1s" | "flux1krea" | "chroma"
    ) {
        // ModelSamplingFlux — resolution-dependent shift for Flux family
        let node_id = result.next_id.to_string();
        result.workflow.insert(
            node_id.clone(),
            json!({
                "class_type": "ModelSamplingFlux",
                "inputs": {
                    "model": [result.model_source.0.clone(), result.model_source.1],
                    "max_shift": 1.15,
                    "base_shift": 0.5,
                    "width": params.width,
                    "height": params.height
                }
            }),
        );
        result.model_source = (node_id, 0);
        result.next_id += 1;

        // Rewire KSampler to use patched model
        if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
            if let Some(inputs) = sampler_node.get_mut("inputs") {
                inputs["model"] = json!([result.model_source.0, result.model_source.1]);
            }
        }
    } else if params.model_architecture == "auraflow" {
        // ModelSamplingAuraFlow — discrete flow matching with shift 1.73, multiplier 1.0
        let node_id = result.next_id.to_string();
        result.workflow.insert(
            node_id.clone(),
            json!({
                "class_type": "ModelSamplingAuraFlow",
                "inputs": {
                    "model": [result.model_source.0.clone(), result.model_source.1],
                    "shift": 1.73
                }
            }),
        );
        result.model_source = (node_id, 0);
        result.next_id += 1;

        // Rewire KSampler to use patched model
        if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
            if let Some(inputs) = sampler_node.get_mut("inputs") {
                inputs["model"] = json!([result.model_source.0, result.model_source.1]);
            }
        }
    }
}

/// Patch SDXL-family v-prediction models with zero-terminal SNR discrete sampling.
/// ComfyUI model loader already detects most v-pred models on its own, except when the header (in .safetensors) does not contain a top-level v_pred entry.
fn inject_vpred_zsnr_sampling(result: &mut WorkflowResult, params: &GenerationParams) {
    if !params.is_sdxl_like || !is_vpred_model(params) {
        return;
    }

    let node_id = result.next_id.to_string();
    result.workflow.insert(
        node_id.clone(),
        json!({
            "class_type": "ModelSamplingDiscrete",
            "inputs": {
                "model": [result.model_source.0.clone(), result.model_source.1],
                "sampling": "v_prediction",
                "zsnr": true
            }
        }),
    );
    result.model_source = (node_id, 0);
    result.next_id += 1;

    // RescaleCFG companion: v-pred models oversaturate at normal CFG without a
    // per-step rescale of the guidance vector. MooshieSoftGuidance implements
    // the same math as ComfyUI's core RescaleCFG (Common Diffusion Noise
    // Schedules, Appendix I) and ships with the app, so no extra install.
    if params.vpred_rescale_cfg && params.vpred_rescale_cfg_multiplier > 0.0 {
        let rescale_id = result.next_id.to_string();
        result.workflow.insert(
            rescale_id.clone(),
            json!({
                "class_type": "MooshieSoftGuidance",
                "inputs": {
                    "model": [result.model_source.0.clone(), result.model_source.1],
                    "multiplier": params.vpred_rescale_cfg_multiplier.clamp(0.0, 1.0)
                }
            }),
        );
        result.model_source = (rescale_id, 0);
        result.next_id += 1;
    }

    if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
        if let Some(inputs) = sampler_node.get_mut("inputs") {
            inputs["model"] = json!([result.model_source.0, result.model_source.1]);
        }
    }
}

/// Inject FluxGuidance for Flux Dev models (not Schnell which is guidance-distilled).
/// Patches the positive conditioning with guidance=3.5 and rewires the KSampler.
fn inject_smart_guidance(result: &mut WorkflowResult, params: &GenerationParams) {
    if !params.smart_guidance {
        return;
    }

    let node_id = result.next_id.to_string();
    result.workflow.insert(
        node_id.clone(),
        json!({
            "class_type": "MooshieSmartGuidance",
            "inputs": {
                "model": [result.model_source.0.clone(), result.model_source.1]
            }
        }),
    );
    result.model_source = (node_id, 0);
    result.next_id += 1;

    // Rewire KSampler to use the Smart Guidance-patched model
    if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
        if let Some(inputs) = sampler_node.get_mut("inputs") {
            inputs["model"] = json!([result.model_source.0, result.model_source.1]);
        }
    }
}

/// NAG (Normalized Attention Guidance) and APG (Adaptive Projected Guidance)
/// for SDXL-family models. Both are core ComfyUI model patchers that stack with
/// Smart Guidance and RescaleCFG: NAG patches attn1 so the negative prompt
/// stays effective (works even at CFG 1), APG projects the guidance vector to
/// its perpendicular component to prevent oversaturation at higher CFG.
fn inject_sdxl_guidance_extras(result: &mut WorkflowResult, params: &GenerationParams) {
    if !params.is_sdxl_like {
        return;
    }

    if params.nag_enabled {
        let node_id = result.next_id.to_string();
        result.workflow.insert(
            node_id.clone(),
            json!({
                "class_type": "NAGuidance",
                "inputs": {
                    "model": [result.model_source.0.clone(), result.model_source.1],
                    "nag_scale": params.nag_scale.clamp(0.0, 50.0),
                    "nag_alpha": 0.5,
                    "nag_tau": 1.5
                }
            }),
        );
        result.model_source = (node_id, 0);
        result.next_id += 1;
    }

    // APG intercepts pre-CFG and needs both cond and uncond batches, which only
    // exist at CFG > 1 — at CFG <= 1 ComfyUI skips the uncond pass entirely.
    if params.apg_enabled && params.cfg > 1.0 {
        let node_id = result.next_id.to_string();
        result.workflow.insert(
            node_id.clone(),
            json!({
                "class_type": "APG",
                "inputs": {
                    "model": [result.model_source.0.clone(), result.model_source.1],
                    "eta": params.apg_eta.clamp(-10.0, 10.0),
                    "norm_threshold": params.apg_norm_threshold.clamp(0.0, 50.0),
                    "momentum": params.apg_momentum.clamp(-5.0, 1.0)
                }
            }),
        );
        result.model_source = (node_id, 0);
        result.next_id += 1;
    }

    if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
        if let Some(inputs) = sampler_node.get_mut("inputs") {
            inputs["model"] = json!([result.model_source.0, result.model_source.1]);
        }
    }
}

/// Wrap `model_source` in ComfyUI's built-in `BlockSparseAttention` node
/// (`comfy_extras/nodes_sparse_attention.py`, v0.48+) when enabled.
///
/// Only `"spark-attn"`, `"sol-attn"`, and (when `allow_vsa` is true) `"vsa"`
/// emit a node; any other value leaves `model_source` unchanged.
pub fn append_sparse_attention_node(
    workflow: &mut serde_json::Map<String, Value>,
    next_id: &mut u32,
    model_source: (String, u32),
    params: &GenerationParams,
    allow_vsa: bool,
    is_h3: bool,
) -> (String, u32) {
    let mode = params.sparse_attention.trim().to_ascii_lowercase();
    let selection = match mode.as_str() {
        "spark-attn" => "spark-attn",
        "sol-attn" => "sol-attn",
        "vsa" if allow_vsa => "vsa",
        _ => return model_source,
    };

    let mut inputs = serde_json::Map::new();
    inputs.insert(
        "model".to_string(),
        json!([model_source.0.as_str(), model_source.1]),
    );
    inputs.insert("selection".to_string(), json!(selection));
    if matches!(selection, "spark-attn" | "vsa") {
        let keep = if params.sparse_attention_keep_percent.is_finite() {
            params.sparse_attention_keep_percent.clamp(0.5, 95.0)
        } else {
            20.0
        };
        inputs.insert("selection.keep_percent".to_string(), json!(keep));
    } else {
        let tau = if params.sparse_attention_tau.is_finite() {
            params.sparse_attention_tau.clamp(0.0, 4.0)
        } else {
            1.3
        };
        inputs.insert("selection.tau".to_string(), json!(tau));
    }
    inputs.insert("start_percent".to_string(), json!(0.0));
    inputs.insert("end_percent".to_string(), json!(1.0));
    inputs.insert("dense_blocks".to_string(), json!(""));
    inputs.insert("min_tokens".to_string(), json!(12288));
    inputs.insert("extra_tokens".to_string(), json!(256));
    let sink_conditioning = if is_h3 && params.sparse_attention_ref_only {
        "text_and_audio"
    } else {
        "exact_kv_and_rows"
    };
    inputs.insert("sink_conditioning".to_string(), json!(sink_conditioning));
    inputs.insert("verbose".to_string(), json!(false));

    let node_id = next_id.to_string();
    workflow.insert(
        node_id.clone(),
        json!({
            "class_type": "BlockSparseAttention",
            "inputs": Value::Object(inputs),
        }),
    );
    *next_id += 1;
    (node_id, 0)
}

fn rewire_model_target(
    workflow: &mut serde_json::Map<String, Value>,
    node_id: &str,
    patched_link: &Value,
) {
    let nested_guide_id = workflow
        .get(node_id)
        .and_then(|s| s["inputs"].get("model"))
        .and_then(|m| m.get(0))
        .and_then(Value::as_str)
        .filter(|id| {
            workflow
                .get(*id)
                .is_some_and(|n| n["class_type"] == "LatentApplyOperationCFG")
        })
        .map(str::to_string);

    let target_id = nested_guide_id.as_deref().unwrap_or(node_id);
    if let Some(inputs) = workflow
        .get_mut(target_id)
        .and_then(|n| n.get_mut("inputs"))
        .and_then(Value::as_object_mut)
    {
        if inputs.contains_key("model") {
            inputs.insert("model".to_string(), patched_link.clone());
        }
    }
}

fn rewire_sampler_model(result: &mut WorkflowResult, next: (String, u32)) {
    if next == result.model_source {
        return;
    }
    result.model_source = next;
    let patched_link = json!([result.model_source.0, result.model_source.1]);

    // Preserve `LatentApplyOperationCFG` inserted by `guide_image::inject_guide_image`
    // so downstream wrappers patch its upstream `model` input instead of dropping
    // guide-image conditioning from the sampler.
    let guider_id = result
        .workflow
        .get(&result.sampler_id)
        .and_then(|s| s["inputs"].get("guider"))
        .and_then(|g| g.get(0))
        .and_then(Value::as_str)
        .map(str::to_string);

    rewire_model_target(&mut result.workflow, &result.sampler_id, &patched_link);
    if let Some(gid) = guider_id {
        rewire_model_target(&mut result.workflow, &gid, &patched_link);
    }
}

fn inject_sparse_attention(result: &mut WorkflowResult, params: &GenerationParams) {
    let next = append_sparse_attention_node(
        &mut result.workflow,
        &mut result.next_id,
        result.model_source.clone(),
        params,
        false,
        false,
    );
    rewire_sampler_model(result, next);
}

fn inject_seamless_tiling(result: &mut WorkflowResult, params: &GenerationParams) {
    let (tile_x, tile_y) = match params.seamless_tiling.trim() {
        "both" => (true, true),
        "x" => (true, false),
        "y" => (false, true),
        _ => return,
    };

    let prev_model = result.model_source.clone();
    let tiling_model_id = result.next_id.to_string();
    result.next_id += 1;
    result.workflow.insert(
        tiling_model_id.clone(),
        json!({
            "class_type": "SeamlessTiling",
            "inputs": {
                "model": [prev_model.0, prev_model.1],
                "tile_x": tile_x,
                "tile_y": tile_y,
            }
        }),
    );
    rewire_sampler_model(result, (tiling_model_id, 0));

    let prev_vae = result.vae_source.clone();
    let prev_vae_link = json!([prev_vae.0, prev_vae.1]);
    let tiling_vae_id = result.next_id.to_string();
    result.next_id += 1;
    result.workflow.insert(
        tiling_vae_id.clone(),
        json!({
            "class_type": "SeamlessTilingVAE",
            "inputs": {
                "vae": prev_vae_link,
                "tile_x": tile_x,
                "tile_y": tile_y,
            }
        }),
    );
    let tiled_vae_link = json!([tiling_vae_id, 0]);
    for (id, node) in result.workflow.iter_mut() {
        if id == &tiling_vae_id {
            continue;
        }
        let class_type = node["class_type"].as_str().unwrap_or("");
        if matches!(class_type, "VAEDecode" | "VAEDecodeTiled" | "VAEEncode") {
            if let Some(inputs) = node.get_mut("inputs").and_then(Value::as_object_mut) {
                if inputs.get("vae") == Some(&prev_vae_link) {
                    inputs.insert("vae".to_string(), tiled_vae_link.clone());
                }
            }
        }
    }
    result.vae_source = (tiling_vae_id, 0);
}

/// Wrap `model_source` in ComfyUI v0.50.0's built-in `EasyCache` node when enabled.
pub fn append_easycache_node(
    workflow: &mut serde_json::Map<String, Value>,
    next_id: &mut u32,
    model_source: (String, u32),
    params: &GenerationParams,
) -> (String, u32) {
    if !params.easycache_enabled {
        return model_source;
    }
    let reuse_threshold = if params.easycache_threshold.is_finite() {
        params.easycache_threshold.clamp(0.0, 3.0)
    } else {
        0.2
    };
    let start_percent = if params.easycache_start.is_finite() {
        params.easycache_start.clamp(0.0, 1.0)
    } else {
        0.15
    };
    let end_percent = if params.easycache_end.is_finite() {
        params.easycache_end.clamp(0.0, 1.0)
    } else {
        0.95
    };
    let node_id = next_id.to_string();
    *next_id += 1;
    workflow.insert(
        node_id.clone(),
        json!({
            "class_type": "EasyCache",
            "inputs": {
                "model": [model_source.0, model_source.1],
                "reuse_threshold": reuse_threshold,
                "start_percent": start_percent,
                "end_percent": end_percent,
                "verbose": false,
            }
        }),
    );
    (node_id, 0)
}

fn inject_easycache(result: &mut WorkflowResult, params: &GenerationParams) {
    if !params.easycache_enabled || params.anima_teacache_enabled || params.stage.is_some() {
        return;
    }
    let next = append_easycache_node(
        &mut result.workflow,
        &mut result.next_id,
        result.model_source.clone(),
        params,
    );
    rewire_sampler_model(result, next);
}

/// Wrap `model_source` in ComfyUI v0.50.0's built-in `TorchCompileModel` node when enabled.
pub fn append_torch_compile_node(
    workflow: &mut serde_json::Map<String, Value>,
    next_id: &mut u32,
    model_source: (String, u32),
    params: &GenerationParams,
) -> (String, u32) {
    if !params.torch_compile_enabled {
        return model_source;
    }
    let backend = match params.torch_compile_backend.trim() {
        "cudagraphs" => "cudagraphs",
        _ => "inductor",
    };
    let node_id = next_id.to_string();
    *next_id += 1;
    workflow.insert(
        node_id.clone(),
        json!({
            "class_type": "TorchCompileModel",
            "inputs": {
                "model": [model_source.0, model_source.1],
                "backend": backend,
            }
        }),
    );
    (node_id, 0)
}

fn inject_torch_compile(result: &mut WorkflowResult, params: &GenerationParams) {
    if !params.torch_compile_enabled {
        return;
    }
    let next = append_torch_compile_node(
        &mut result.workflow,
        &mut result.next_id,
        result.model_source.clone(),
        params,
    );
    rewire_sampler_model(result, next);
}

fn inject_flux_guidance(result: &mut WorkflowResult, params: &GenerationParams) {
    if !matches!(
        params.model_architecture.as_str(),
        "flux" | "flux1d" | "flux1krea"
    ) {
        return;
    }

    let node_id = result.next_id.to_string();
    result.workflow.insert(
        node_id.clone(),
        json!({
            "class_type": "FluxGuidance",
            "inputs": {
                "conditioning": [result.positive_source.0.clone(), result.positive_source.1],
                "guidance": params.flux_guidance
            }
        }),
    );
    result.positive_source = (node_id, 0);
    result.next_id += 1;

    // Rewire KSampler to use guided positive conditioning
    if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
        if let Some(inputs) = sampler_node.get_mut("inputs") {
            inputs["positive"] = json!([result.positive_source.0, result.positive_source.1]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Minimal params for a split-model generation targeting a Flux2-Klein-9B
    /// file. `serde_json::from_value` gives us the `Default` semantics of all
    /// the `#[serde(default)]` fields we don't care about.
    fn klein_split_params(family: &str) -> GenerationParams {
        let mut value = json!({
            "mode": "txt2img",
            "positive_prompt": "a red fox",
            "negative_prompt": "",
            "checkpoint": "",
            "loras": [],
            "sampler_name": "euler",
            "scheduler": "normal",
            "steps": 20,
            "cfg": 1.0,
            "seed": "42",
            "width": 1024,
            "height": 1024,
            "batch_size": 1,
            "denoise": 1.0,
            "upscale_enabled": false,
            "upscale_method": "latent",
            "upscale_scale": 2.0,
            "upscale_denoise": 0.5,
            "upscale_steps": 10,
            "upscale_tile_size": 512,
            "upscale_tiling": false,
            "use_split_model": true,
            "diffusion_model": "flux2-klein-9b-int8-convrot.safetensors",
            "model_architecture": family
        });
        // Krea 2 split-model validation requires clip_type = "krea2".
        if family == "krea2" {
            value["clip_type"] = json!("krea2");
        }
        // Flux.2 Klein validation requires the flux2 CLIP type and a Qwen3
        // encoder of the model's size.
        if family.starts_with("flux2klein") {
            value["clip_type"] = json!("flux2");
            value["clip_model"] = json!(if family.starts_with("flux2klein9b") {
                "qwen_3_8b_fp8mixed.safetensors"
            } else {
                "qwen_3_4b.safetensors"
            });
        }
        serde_json::from_value(value).expect("test params must deserialize")
    }

    /// MOSS-Image txt2img as in Comfy-Org's template: UNETLoader, CLIPLoader
    /// with type moss_image, the Flux 2 VAE and an EmptyFlux2LatentImage.
    #[test]
    fn moss_image_txt2img_wires_the_moss_clip_type_and_flux2_latent() {
        let mut value = serde_json::to_value(klein_split_params("mossimage")).unwrap();
        value["diffusion_model"] = json!("moss_image_sft_int8_convrot.safetensors");
        value["clip_model"] = json!("qwen3.5_9b_w4a8_gptq.safetensors");
        value["clip_type"] = json!("moss_image");
        value["vae"] = json!("flux2-vae_small.safetensors");
        value["steps"] = json!(25);
        value["cfg"] = json!(2.5);
        value["sampler_name"] = json!("er_sde");
        value["scheduler"] = json!("simple");
        let params: GenerationParams = serde_json::from_value(value).unwrap();
        assert!(validate_generation_params(&params).is_ok());
        let workflow = build_workflow(&params, 42, false);
        let nodes: Vec<&Value> = workflow.as_object().unwrap().values().collect();
        let of = |class: &str| {
            nodes
                .iter()
                .find(|n| n["class_type"] == json!(class))
                .unwrap_or_else(|| panic!("{class} missing: {workflow}"))
        };
        assert_eq!(
            of("UNETLoader")["inputs"]["unet_name"],
            json!("moss_image_sft_int8_convrot.safetensors")
        );
        let clip = of("CLIPLoader");
        assert_eq!(clip["inputs"]["type"], json!("moss_image"));
        assert_eq!(
            clip["inputs"]["clip_name"],
            json!("qwen3.5_9b_w4a8_gptq.safetensors")
        );
        of("EmptyFlux2LatentImage");
        assert_eq!(of("KSampler")["inputs"]["cfg"], json!(2.5));
    }

    fn moody_moss_params(steps: u32) -> GenerationParams {
        let mut value = serde_json::to_value(klein_split_params("mossimage")).unwrap();
        value["diffusion_model"] = json!("Moody-Moss-Mix-V4.1_00001__clean-fp8.safetensors");
        value["clip_model"] = json!("qwen3.5_9b_w4a8_gptq.safetensors");
        value["clip_type"] = json!("moss_image");
        value["vae"] = json!("flux2-vae_small.safetensors");
        value["steps"] = json!(steps);
        value["cfg"] = json!(3.0);
        value["sampler_name"] = json!("euler");
        value["scheduler"] = json!("simple");
        value["width"] = json!(832);
        value["height"] = json!(1248);
        value["moody_moss_hd"] = json!(true);
        serde_json::from_value(value).unwrap()
    }

    fn kolors_params() -> serde_json::Value {
        let mut value = serde_json::to_value(klein_split_params("kolors")).unwrap();
        value["diffusion_model"] = json!("kolors_unet_fp16.safetensors");
        value["clip_model"] = json!("kolors_chatglm3.fp16-00001-of-00003.safetensors");
        value["clip_type"] = json!("kolors");
        value["vae"] = json!("kolors_vae_fp16.safetensors");
        value["cfg"] = json!(5.0);
        value["loras"] = json!([{"name": "kolors_style.safetensors", "strength_model": 0.8, "strength_clip": 1.0}]);
        value
    }

    /// Kolors (architectures/kolors.rs) runs through the bundled MooshieKolorsLoader (UNet + ChatGLM3),
    /// a stock VAELoader, and core CLIPTextEncode/KSampler/LoraLoader.
    #[test]
    fn kolors_txt2img_uses_the_bundled_loader() {
        let params: GenerationParams = serde_json::from_value(kolors_params()).unwrap();
        assert!(validate_generation_params(&params).is_ok());
        let workflow = build_workflow(&params, 42, false);
        let loaders = nodes_of(&workflow, "MooshieKolorsLoader");
        assert_eq!(loaders.len(), 1, "{workflow}");
        let (loader_id, loader) = loaders[0];
        assert_eq!(
            loader["inputs"]["unet_name"],
            json!("kolors_unet_fp16.safetensors")
        );
        assert_eq!(
            loader["inputs"]["text_encoder_name"],
            json!("kolors_chatglm3.fp16-00001-of-00003.safetensors")
        );
        assert_eq!(loader["inputs"]["unet_path"], json!(""));
        for class in ["UNETLoader", "CLIPLoader", "CheckpointLoaderSimple"] {
            assert!(
                nodes_of(&workflow, class).is_empty(),
                "{class} must not be emitted"
            );
        }
        let vaes = nodes_of(&workflow, "VAELoader");
        assert_eq!(
            vaes[0].1["inputs"]["vae_name"],
            json!("kolors_vae_fp16.safetensors")
        );
        // The LoRA chains off the loader's MODEL and CLIP outputs.
        let lora = nodes_of(&workflow, "LoraLoader")[0].1;
        assert_eq!(lora["inputs"]["model"], json!([loader_id, 0]));
        assert_eq!(lora["inputs"]["clip"], json!([loader_id, 1]));
        assert_eq!(
            nodes_of(&workflow, "KSampler")[0].1["inputs"]["cfg"],
            json!(5.0)
        );
    }

    #[test]
    fn kolors_unet_in_checkpoints_loads_by_path() {
        let mut value = kolors_params();
        value["model_source_category"] = json!("checkpoints");
        value["resolved_model_path"] = json!("/models/checkpoints/kolors_unet_fp16.safetensors");
        let params: GenerationParams = serde_json::from_value(value).unwrap();
        let workflow = build_workflow(&params, 42, false);
        let loader = nodes_of(&workflow, "MooshieKolorsLoader")[0].1;
        assert_eq!(
            loader["inputs"]["unet_path"],
            json!("/models/checkpoints/kolors_unet_fp16.safetensors")
        );
    }

    #[test]
    fn kolors_rejects_what_cannot_work() {
        let check = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut value = kolors_params();
            edit(&mut value);
            let params: GenerationParams = serde_json::from_value(value).unwrap();
            validate_generation_params(&params)
        };
        assert!(check(&|v| v["use_split_model"] = json!(false))
            .unwrap_err()
            .contains("separate files"));
        assert!(check(&|v| v["clip_model"] = json!("qwen_3_4b.safetensors"))
            .unwrap_err()
            .contains("kolors_chatglm3.fp16-00001-of-00003.safetensors"));
        assert!(check(&|v| v["clip_model"] = json!(null))
            .unwrap_err()
            .contains("none is selected"));
        assert!(check(&|v| {
            v["controlnet"] = json!({
                "enabled": true,
                "image": "pose.png",
                "controlnet_model": "sdxl_canny.safetensors",
                "strength": 1.0,
                "start_percent": 0.0,
                "end_percent": 1.0
            })
        })
        .unwrap_err()
        .contains("ControlNet"));
    }

    fn nodes_of<'a>(workflow: &'a Value, class: &str) -> Vec<(&'a String, &'a Value)> {
        workflow
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, n)| n["class_type"] == json!(class))
            .collect()
    }

    /// Moody Moss 4K HD as the author's V3 workflow runs it at 25 steps:
    /// KSamplerAdvanced 0-15 of 18 with leftover noise, LatentUpscaleBy
    /// bicubic 1.5, KSamplerAdvanced 6-25 of 25 with fresh noise from seed+72.
    #[test]
    fn moody_moss_hd_samples_in_two_passes_around_a_latent_upscale() {
        let mut params = moody_moss_params(25);
        // Smart Guidance patches only the main sampler; the first pass must
        // follow it.
        params.smart_guidance = true;
        assert!(validate_generation_params(&params).is_ok());
        let workflow = build_workflow(&params, 42, false);

        assert!(nodes_of(&workflow, "KSampler").is_empty(), "{workflow}");
        let upscale = nodes_of(&workflow, "LatentUpscaleBy");
        assert_eq!(upscale.len(), 1, "{workflow}");
        let (upscale_id, upscale) = upscale[0];
        assert_eq!(upscale["inputs"]["upscale_method"], json!("bicubic"));
        assert_eq!(upscale["inputs"]["scale_by"], json!(1.5));

        let first_id = upscale["inputs"]["samples"][0].as_str().unwrap();
        let first = &workflow[first_id];
        assert_eq!(first["class_type"], json!("KSamplerAdvanced"));
        assert_eq!(first["inputs"]["steps"], json!(18));
        assert_eq!(first["inputs"]["start_at_step"], json!(0));
        assert_eq!(first["inputs"]["end_at_step"], json!(15));
        assert_eq!(
            first["inputs"]["return_with_leftover_noise"],
            json!("enable")
        );
        assert_eq!(first["inputs"]["noise_seed"], json!(42));
        let empty_id = first["inputs"]["latent_image"][0].as_str().unwrap();
        assert_eq!(
            workflow[empty_id]["class_type"],
            json!("EmptyFlux2LatentImage")
        );

        let second: Vec<_> = nodes_of(&workflow, "KSamplerAdvanced")
            .into_iter()
            .filter(|(id, _)| id.as_str() != first_id)
            .collect();
        assert_eq!(second.len(), 1, "{workflow}");
        let (second_id, second) = second[0];
        assert_eq!(second["inputs"]["latent_image"][0], json!(upscale_id));
        assert_eq!(second["inputs"]["steps"], json!(25));
        assert_eq!(second["inputs"]["start_at_step"], json!(6));
        assert_eq!(second["inputs"]["add_noise"], json!("enable"));
        assert_eq!(
            second["inputs"]["return_with_leftover_noise"],
            json!("disable")
        );
        assert_eq!(second["inputs"]["noise_seed"], json!(42 + 69));
        assert_eq!(second["inputs"]["cfg"], json!(3.0));

        for key in ["model", "positive", "negative"] {
            assert_eq!(first["inputs"][key], second["inputs"][key], "{key}");
        }
        let model_id = second["inputs"]["model"][0].as_str().unwrap();
        assert_eq!(
            workflow[model_id]["class_type"],
            json!("MooshieSmartGuidance")
        );

        // The second pass is the one decoded and saved.
        let decode = nodes_of(&workflow, "VAEDecode");
        assert_eq!(decode.len(), 1, "{workflow}");
        assert_eq!(decode[0].1["inputs"]["samples"][0], json!(second_id));
    }

    #[test]
    fn moody_moss_passes_keep_the_workflow_proportions() {
        use super::txt2img::{moody_moss_passes, MoodyMossPasses};
        assert_eq!(
            moody_moss_passes(25),
            MoodyMossPasses {
                first_steps: 18,
                first_end: 15,
                second_start: 6
            }
        );
        for steps in 0..=80 {
            let p = moody_moss_passes(steps);
            assert!(
                p.first_end >= 1 && p.first_end < p.first_steps,
                "{steps}: {p:?}"
            );
            assert!(p.second_start < steps.max(2), "{steps}: {p:?}");
        }
    }

    /// The flag only reshapes MOSS-Image txt2img. Another model, another mode
    /// or a paused run keeps its own sampler.
    #[test]
    fn moody_moss_hd_is_ignored_outside_moss_txt2img() {
        let mut sdxl = moody_moss_params(25);
        sdxl.model_architecture = "sdxl".to_string();
        assert!(!txt2img::moody_moss_hd_active(&sdxl));

        let mut img2img = moody_moss_params(25);
        img2img.mode = "img2img".to_string();
        assert!(!txt2img::moody_moss_hd_active(&img2img));

        let mut off = moody_moss_params(25);
        off.moody_moss_hd = false;
        let workflow = build_workflow(&off, 42, false);
        assert_eq!(nodes_of(&workflow, "KSampler").len(), 1, "{workflow}");
        assert!(nodes_of(&workflow, "LatentUpscaleBy").is_empty());

        let mut paused = moody_moss_params(25);
        paused.pause_at_step = Some(10);
        let workflow = build_workflow(&paused, 42, false);
        assert!(
            nodes_of(&workflow, "LatentUpscaleBy").is_empty(),
            "{workflow}"
        );
    }

    #[test]
    fn moody_moss_hd_skips_guide_image() {
        let mut params = moody_moss_params(25);
        params.guide_image_enabled = true;
        params.guide_image = Some("guide.png".to_string());
        params.guide_strength = 0.6;
        params.guide_end_percent = 0.35;
        let workflow = build_workflow(&params, 42, false);
        assert!(
            nodes_of(&workflow, "LatentApplyOperationCFG").is_empty(),
            "guide image must not attach to Moody Moss 4K HD's upscaled pass: {workflow}"
        );
        assert!(
            nodes_of(&workflow, "LatentOperationBlend").is_empty(),
            "{workflow}"
        );
    }

    #[test]
    fn int8_convrot_split_model_emits_stock_unetloader_and_ignores_legacy_flags() {
        let mut value = serde_json::to_value(klein_split_params("flux2klein9b")).unwrap();
        value["diffusion_model"] = json!("flux2-klein-9b-int8-convrot.safetensors");
        value["int8_fast_enabled"] = json!(true);
        value["int8_fast_convrot"] = json!(true);
        let params: GenerationParams =
            serde_json::from_value(value).expect("legacy int8_fast fields must be ignored");
        assert!(validate_generation_params(&params).is_ok());
        let mut workflow = serde_json::Map::new();
        let result = load_model_nodes(&mut workflow, 1, &params);
        let node = workflow
            .get(&result.model_source.0)
            .expect("model source node must be present");
        assert_eq!(
            node["class_type"],
            json!("UNETLoader"),
            "INT8 ConvRot models must load through stock UNETLoader"
        );
    }

    // ----- pause / resume -----

    /// Plain SDXL checkpoint txt2img params, the simplest graph that can pause.
    fn pausable_params() -> GenerationParams {
        serde_json::from_value(json!({
            "mode": "txt2img",
            "positive_prompt": "a red fox",
            "negative_prompt": "blurry",
            "checkpoint": "sdxl.safetensors",
            "loras": [],
            "sampler_name": "euler",
            "scheduler": "normal",
            "steps": 20,
            "cfg": 6.0,
            "seed": "42",
            "width": 1024,
            "height": 1024,
            "batch_size": 1,
            "denoise": 1.0,
            "upscale_enabled": false,
            "upscale_method": "latent",
            "upscale_scale": 2.0,
            "upscale_denoise": 0.5,
            "upscale_steps": 10,
            "upscale_tile_size": 512,
            "upscale_tiling": false,
            "use_split_model": false,
            "model_architecture": "sdxl",
            "is_sdxl_like": true
        }))
        .expect("test params must deserialize")
    }

    fn nodes_of_class<'a>(
        workflow: &'a serde_json::Map<String, Value>,
        class: &str,
    ) -> Vec<(&'a String, &'a Value)> {
        let mut nodes: Vec<_> = workflow
            .iter()
            .filter(|(_, node)| node["class_type"] == json!(class))
            .collect();
        nodes.sort_by_key(|(id, _)| id.parse::<u32>().unwrap_or(u32::MAX));
        nodes
    }

    fn resume_stage(params: &GenerationParams, seed: i64) -> crate::comfyui::types::ResumeStage {
        crate::comfyui::types::ResumeStage {
            params: Box::new(params.clone()),
            seed,
            worker_id: Some(0),
        }
    }

    #[test]
    fn pause_stops_early_and_keeps_leftover_noise() {
        let mut params = pausable_params();
        params.pause_at_step = Some(5);
        // Post-process chains must not run on a half-denoised preview.
        params.upscale_enabled = true;
        params.facefix_enabled = true;

        let workflow = build_workflow(&params, 42, false);
        let workflow = workflow.as_object().expect("workflow is an object");

        assert!(
            nodes_of_class(workflow, "KSampler").is_empty(),
            "a paused run must not use the plain KSampler"
        );
        let samplers = nodes_of_class(workflow, "KSamplerAdvanced");
        assert_eq!(samplers.len(), 1, "one sampler for the first stage");
        let inputs = &samplers[0].1["inputs"];
        assert_eq!(inputs["add_noise"], json!("enable"));
        assert_eq!(inputs["start_at_step"], json!(0));
        assert_eq!(inputs["end_at_step"], json!(5));
        assert_eq!(
            inputs["steps"],
            json!(20),
            "schedule is built from the full step count"
        );
        assert_eq!(inputs["return_with_leftover_noise"], json!("enable"));
        assert_eq!(inputs["noise_seed"], json!(42));

        assert_eq!(nodes_of_class(workflow, "VAEDecode").len(), 1);
        assert_eq!(nodes_of_class(workflow, "MooshieSaveImage").len(), 1);
        assert!(
            nodes_of_class(workflow, "MooshieFaceDetailer").is_empty()
                && nodes_of_class(workflow, "LatentUpscaleBy").is_empty()
                && nodes_of_class(workflow, "ImageScaleBy").is_empty(),
            "upscale and face fix wait for the stage that finishes the schedule"
        );

        // The same settings do run them once the schedule finishes.
        params.pause_at_step = None;
        let full = build_workflow(&params, 42, false);
        let full = full.as_object().unwrap();
        assert_eq!(nodes_of_class(full, "MooshieFaceDetailer").len(), 1);
        assert_eq!(nodes_of_class(full, "ImageScaleBy").len(), 1);
    }

    #[test]
    fn resume_rebuilds_the_paused_stage_verbatim_and_samples_the_rest() {
        let mut first = pausable_params();
        first.pause_at_step = Some(5);
        let paused = build_workflow(&first, 42, false);
        let paused = paused.as_object().unwrap();
        let paused_sampler_id = nodes_of_class(paused, "KSamplerAdvanced")[0].0.clone();
        let paused_decode_id = nodes_of_class(paused, "VAEDecode")[0].0.clone();
        let paused_save_id = nodes_of_class(paused, "MooshieSaveImage")[0].0.clone();

        // The user changes the prompt, CFG, sampler and adds a LoRA before continuing.
        let mut second = pausable_params();
        second.positive_prompt = "a red fox wearing a crown".to_string();
        second.cfg = 4.0;
        second.sampler_name = "dpmpp_2m".to_string();
        second.loras = vec![crate::comfyui::types::LoraParam {
            name: "crown.safetensors".to_string(),
            strength_model: 0.8,
            strength_clip: 0.8,
        }];
        second.seed = 7;
        second.resume_stages = vec![resume_stage(&first, 42)];
        validate_generation_params(&second).expect("resume with unlocked changes is valid");

        let resumed = build_workflow(&second, 7, false);
        let resumed = resumed.as_object().unwrap();

        // Every node of the paused stage except its decode and save comes back
        // byte-identical under the same ID, which is what lets ComfyUI's
        // execution cache serve the latent instead of sampling it again.
        for (id, node) in paused {
            if *id == paused_decode_id || *id == paused_save_id {
                continue;
            }
            assert_eq!(
                resumed.get(id),
                Some(node),
                "paused-stage node {id} must be rebuilt unchanged"
            );
        }
        assert!(
            resumed
                .get(&paused_decode_id)
                .is_none_or(|n| n["class_type"] != json!("VAEDecode")),
            "the intermediate is not decoded again on resume"
        );

        let samplers = nodes_of_class(resumed, "KSamplerAdvanced");
        assert_eq!(samplers.len(), 2, "paused stage plus the resumed stage");
        let (_, second_sampler) = samplers[1];
        let inputs = &second_sampler["inputs"];
        assert_eq!(
            inputs["add_noise"],
            json!("disable"),
            "noise was added by the first stage"
        );
        assert_eq!(inputs["start_at_step"], json!(5));
        assert_eq!(inputs["end_at_step"], json!(10000));
        assert_eq!(inputs["return_with_leftover_noise"], json!("disable"));
        assert_eq!(inputs["latent_image"], json!([paused_sampler_id, 0]));
        assert_eq!(inputs["cfg"], json!(4.0));
        assert_eq!(inputs["sampler_name"], json!("dpmpp_2m"));
        assert_eq!(inputs["noise_seed"], json!(7));

        // The new prompt feeds the resumed sampler only.
        let positive_id = inputs["positive"][0].as_str().unwrap();
        assert_eq!(
            resumed[positive_id]["inputs"]["text"],
            json!("a red fox wearing a crown")
        );

        // The checkpoint is loaded once; the resumed stage's LoRA chain starts
        // from the first stage's loader outputs.
        let loaders = nodes_of_class(resumed, "CheckpointLoaderSimple");
        assert_eq!(loaders.len(), 1, "one checkpoint load for the whole run");
        let loras = nodes_of_class(resumed, "LoraLoader");
        assert_eq!(loras.len(), 1);
        assert_eq!(loras[0].1["inputs"]["model"], json!([loaders[0].0, 0]));
        assert_eq!(
            loras[0].1["inputs"]["lora_name"],
            json!("crown.safetensors")
        );
        assert_eq!(inputs["model"], json!([loras[0].0, 0]));

        assert_eq!(nodes_of_class(resumed, "VAEDecode").len(), 1);
        assert_eq!(nodes_of_class(resumed, "MooshieSaveImage").len(), 1);
    }

    #[test]
    fn resume_can_pause_again_later_in_the_schedule() {
        let mut first = pausable_params();
        first.pause_at_step = Some(5);
        let mut second = pausable_params();
        second.pause_at_step = Some(12);
        second.resume_stages = vec![resume_stage(&first, 42)];
        let mut third = pausable_params();
        third.resume_stages = vec![resume_stage(&first, 42), resume_stage(&second, 42)];
        validate_generation_params(&third).expect("ascending pause steps are valid");

        let workflow = build_workflow(&third, 42, false);
        let workflow = workflow.as_object().unwrap();
        let ranges: Vec<(u64, u64)> = nodes_of_class(workflow, "KSamplerAdvanced")
            .iter()
            .map(|(_, n)| {
                (
                    n["inputs"]["start_at_step"].as_u64().unwrap(),
                    n["inputs"]["end_at_step"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(ranges, vec![(0, 5), (5, 12), (12, 10000)]);
        assert_eq!(nodes_of_class(workflow, "VAEDecode").len(), 1);
    }

    #[test]
    fn pause_validation_rejects_bad_steps_and_locked_changes() {
        let mut params = pausable_params();
        params.pause_at_step = Some(0);
        assert!(
            validate_generation_params(&params).is_err(),
            "pause at 0 is no pause"
        );
        params.pause_at_step = Some(20);
        assert!(
            validate_generation_params(&params).is_err(),
            "pause at the last step is no pause"
        );
        params.pause_at_step = Some(19);
        assert!(validate_generation_params(&params).is_ok());

        let mut first = pausable_params();
        first.pause_at_step = Some(5);

        let mut same_step = pausable_params();
        same_step.pause_at_step = Some(5);
        same_step.resume_stages = vec![resume_stage(&first, 42)];
        assert!(
            validate_generation_params(&same_step).is_err(),
            "a second pause must come after the first"
        );

        // Steps may change on the stage that finishes the run (it samples a
        // sigma tail), but not on one that pauses again.
        let mut changed_steps = pausable_params();
        changed_steps.steps = 30;
        changed_steps.resume_stages = vec![resume_stage(&first, 42)];
        assert!(validate_generation_params(&changed_steps).is_ok());
        changed_steps.pause_at_step = Some(12);
        let err = validate_generation_params(&changed_steps).unwrap_err();
        assert!(
            err.contains("steps"),
            "error names the locked setting: {err}"
        );

        let mut changed_size = pausable_params();
        changed_size.width = 768;
        changed_size.resume_stages = vec![resume_stage(&first, 42)];
        assert!(validate_generation_params(&changed_size).is_err());

        let mut wrong_mode = pausable_params();
        wrong_mode.mode = "img2img".to_string();
        wrong_mode.input_image = Some("in.png".to_string());
        wrong_mode.resume_stages = vec![resume_stage(&first, 42)];
        assert!(validate_generation_params(&wrong_mode).is_err());
    }

    #[test]
    fn pause_switches_off_teacache_and_style_transfer() {
        let mut params = pausable_params();
        params.model_architecture = "anima".to_string();
        params.is_sdxl_like = false;
        params.anima_teacache_enabled = true;
        params.style_transfer_enabled = true;
        params.style_reference_image = Some("ref.png".to_string());
        params.pause_at_step = Some(5);

        let workflow = build_workflow(&params, 42, false);
        let workflow = workflow.as_object().unwrap();
        assert!(nodes_of_class(workflow, "MooshieAnimaTeaCache").is_empty());
        assert!(
            nodes_of_class(workflow, "SamplerCustomAdvanced").is_empty(),
            "style transfer's own sampler graph must not be used"
        );
        assert_eq!(nodes_of_class(workflow, "KSamplerAdvanced").len(), 1);
    }

    fn anima_character_ref_params() -> GenerationParams {
        let mut params = pausable_params();
        params.model_architecture = "anima".to_string();
        params.is_sdxl_like = false;
        params.style_ref_enabled = true;
        params.style_ref_image = Some("character.png".to_string());
        params
    }

    #[test]
    fn anima_character_ref_patches_the_ksampler_model_and_skips_teacache() {
        let mut params = anima_character_ref_params();
        params.anima_teacache_enabled = true;
        assert!(validate_generation_params(&params).is_ok());

        let workflow = build_workflow(&params, 42, false);
        let workflow = workflow.as_object().unwrap();
        assert!(nodes_of_class(workflow, "MooshieAnimaTeaCache").is_empty());
        let adapters = nodes_of_class(workflow, "AnimaRefAdapter");
        assert_eq!(adapters.len(), 1);
        let (_, sampler) = nodes_of_class(workflow, "KSampler")[0];
        let model = sampler["inputs"]["model"][0].as_str().unwrap();
        assert_eq!(workflow[model]["class_type"], "AnimaRefAdapter");
    }

    #[test]
    fn anima_teacache_still_runs_without_the_character_ref() {
        let mut params = anima_character_ref_params();
        params.style_ref_enabled = false;
        params.anima_teacache_enabled = true;
        let workflow = build_workflow(&params, 42, false);
        let workflow = workflow.as_object().unwrap();
        assert_eq!(nodes_of_class(workflow, "MooshieAnimaTeaCache").len(), 1);
        assert!(nodes_of_class(workflow, "AnimaRefAdapter").is_empty());
    }

    #[test]
    fn snapref_flows_through_the_image_pipeline_and_skips_teacache() {
        for mode in ["txt2img", "img2img", "inpainting"] {
            let mut params = anima_character_ref_params();
            params.mode = mode.into();
            params.input_image = Some("input.png".into());
            params.mask_image = Some("mask.png".into());
            params.style_ref_image = None;
            params.anima_ref_method = "snapref".into();
            params.snapref_adapter = Some("snapref_v2a.safetensors".into());
            params.snapref_mode = "Character".into();
            params.snapref_fidelity = 0.5;
            params.snapref_references = vec![crate::comfyui::types::SnapRefReference {
                image: Some("character.png".into()),
                strength: 1.0,
                role: None,
            }];
            params.anima_teacache_enabled = true;
            assert!(validate_generation_params(&params).is_ok());
            let workflow = build_workflow(&params, 42, false);
            let workflow = workflow.as_object().unwrap();
            assert_eq!(nodes_of_class(workflow, "SnapRefSimple").len(), 1);
            assert!(nodes_of_class(workflow, "MooshieAnimaTeaCache").is_empty());
            params.mode = "txt2img".into();
            params.style_transfer_enabled = true;
            params.style_reference_image = Some("style.png".into());
            assert!(validate_generation_params(&params).is_err());
        }
    }

    #[test]
    fn anima_art_style_flows_through_the_image_pipeline_and_skips_teacache() {
        for mode in ["txt2img", "img2img", "inpainting"] {
            let mut params = anima_character_ref_params();
            params.mode = mode.into();
            params.input_image = Some("input.png".into());
            params.mask_image = Some("mask.png".into());
            params.style_ref_image = Some("style.png".into());
            params.anima_ref_method = "art_style".into();
            params.anima_art_style_match = 0.6;
            params.anima_art_style_megapixels = 1.0;
            params.anima_teacache_enabled = true;
            assert!(validate_generation_params(&params).is_ok(), "{mode}");
            let workflow = build_workflow(&params, 42, false);
            let workflow = workflow.as_object().unwrap();
            let styles = nodes_of_class(workflow, "MooshieAnimaArtStyle");
            assert_eq!(styles.len(), 1, "{mode}");
            assert!(nodes_of_class(workflow, "AnimaRefAdapter").is_empty());
            assert!(nodes_of_class(workflow, "MooshieAnimaTeaCache").is_empty());
            let picture = styles[0].1["inputs"]["image"][0].as_str().unwrap();
            assert_eq!(workflow[picture]["inputs"]["image"], "style.png");
            params.mode = "txt2img".into();
            params.style_transfer_enabled = true;
            params.style_reference_image = Some("style.png".into());
            assert!(validate_generation_params(&params).is_err());
        }
    }

    #[test]
    fn anima_art_style_needs_a_picture_and_sane_settings() {
        let mut params = anima_character_ref_params();
        params.anima_ref_method = "art_style".into();
        params.anima_art_style_match = 0.6;
        params.anima_art_style_megapixels = 1.0;
        params.style_ref_image = None;
        assert!(validate_generation_params(&params).is_err());
        params.style_ref_image = Some("style.png".into());
        params.anima_art_style_megapixels = 8.0;
        assert!(validate_generation_params(&params).is_err());
        params.anima_art_style_megapixels = 1.0;
        params.anima_art_style_match = f32::NAN;
        assert!(validate_generation_params(&params).is_err());
        params.anima_art_style_match = 0.0;
        assert!(validate_generation_params(&params).is_ok());
    }

    #[test]
    fn anima_character_ref_rejects_style_transfer() {
        let mut params = anima_character_ref_params();
        params.style_transfer_enabled = true;
        params.style_reference_image = Some("style.png".to_string());
        let err = validate_generation_params(&params).unwrap_err();
        assert!(err.contains("Anima Style Reference"), "{err}");
    }

    #[test]
    fn style_transfer_rf_inversion_sends_otip_inputs() {
        let mut params = pausable_params();
        params.model_architecture = "anima".to_string();
        params.is_sdxl_like = false;
        params.style_transfer_enabled = true;
        params.style_reference_image = Some("ref.png".to_string());

        let workflow = build_workflow(&params, 42, false);
        let workflow = workflow.as_object().unwrap();
        let rf = nodes_of_class(workflow, "RFInversion");
        assert_eq!(rf.len(), 1);
        let inputs = &rf[0].1["inputs"];
        assert_eq!(inputs["otip_strength"], 0.0);
        assert_eq!(inputs["otip_clip_norm"], 20.0);
    }

    #[test]
    fn full_run_without_pause_still_uses_plain_ksampler() {
        let params = pausable_params();
        let workflow = build_workflow(&params, 42, false);
        let workflow = workflow.as_object().unwrap();
        assert_eq!(nodes_of_class(workflow, "KSampler").len(), 1);
        assert!(nodes_of_class(workflow, "KSamplerAdvanced").is_empty());
    }

    #[test]
    fn finishing_stage_can_change_scheduler_and_steps_via_sigma_tail() {
        let mut first = pausable_params();
        first.pause_at_step = Some(5);

        let mut last = pausable_params();
        last.scheduler = "karras".to_string();
        last.steps = 30;
        last.sampler_name = "dpmpp_2m".to_string();
        last.resume_stages = vec![resume_stage(&first, 42)];
        validate_generation_params(&last).expect("finishing stage may change the schedule");

        let workflow = build_workflow(&last, 42, false);
        let workflow = workflow.as_object().unwrap();

        // The paused stage still indexes the original schedule.
        let advanced = nodes_of_class(workflow, "KSamplerAdvanced");
        assert_eq!(advanced.len(), 1);
        assert_eq!(advanced[0].1["inputs"]["end_at_step"], json!(5));
        assert_eq!(advanced[0].1["inputs"]["scheduler"], json!("normal"));

        // The finishing stage samples an explicit tail from the paused sigma.
        let custom = nodes_of_class(workflow, "SamplerCustom");
        assert_eq!(custom.len(), 1);
        let inputs = &custom[0].1["inputs"];
        assert_eq!(inputs["add_noise"], json!(false));
        assert_eq!(inputs["latent_image"], json!([advanced[0].0, 0]));
        let select_id = inputs["sampler"][0].as_str().unwrap();
        assert_eq!(
            workflow[select_id]["inputs"]["sampler_name"],
            json!("dpmpp_2m")
        );
        let tail_id = inputs["sigmas"][0].as_str().unwrap();
        let tail = &workflow[tail_id];
        assert_eq!(tail["class_type"], json!("MooshieSigmaTail"));
        assert_eq!(tail["inputs"]["at_step"], json!(5));
        assert_eq!(tail["inputs"]["scheduler"], json!("karras"));
        assert_eq!(
            tail["inputs"]["steps"],
            json!(25),
            "30 total minus the 5 already sampled"
        );
        let sigmas_id = tail["inputs"]["sigmas"][0].as_str().unwrap();
        let sigmas = &workflow[sigmas_id];
        assert_eq!(sigmas["class_type"], json!("BasicScheduler"));
        assert_eq!(sigmas["inputs"]["scheduler"], json!("normal"));
        assert_eq!(
            sigmas["inputs"]["steps"],
            json!(20),
            "the paused run's own schedule"
        );
        assert_eq!(
            nodes_of_class(workflow, "VAEDecode")[0].1["inputs"]["samples"],
            json!([custom[0].0, 0])
        );
    }

    #[test]
    fn schedule_change_is_rejected_on_a_stage_that_pauses_again() {
        let mut first = pausable_params();
        first.pause_at_step = Some(5);

        let mut again = pausable_params();
        again.scheduler = "karras".to_string();
        again.pause_at_step = Some(12);
        again.resume_stages = vec![resume_stage(&first, 42)];
        let err = validate_generation_params(&again).unwrap_err();
        assert!(err.contains("scheduler"), "{err}");

        let mut too_few = pausable_params();
        too_few.steps = 5;
        too_few.resume_stages = vec![resume_stage(&first, 42)];
        assert!(
            validate_generation_params(&too_few).is_err(),
            "nothing left to sample"
        );
    }

    #[test]
    fn painted_edit_is_renoised_and_blended_before_resuming() {
        let mut first = pausable_params();
        first.pause_at_step = Some(8);

        let mut last = pausable_params();
        last.resume_edit_image = Some("paused_edit.png".to_string());
        last.resume_edit_mask = Some("canvas_mask.png".to_string());
        last.resume_stages = vec![resume_stage(&first, 42)];
        validate_generation_params(&last).expect("edit on a resumed run is valid");

        let workflow = build_workflow(&last, 42, false);
        let workflow = workflow.as_object().unwrap();

        let blend = nodes_of_class(workflow, "MooshieResumeEdit");
        assert_eq!(blend.len(), 1);
        let inputs = &blend[0].1["inputs"];
        assert_eq!(
            inputs["seed"],
            json!(53),
            "edit noise uses the resolved workflow seed"
        );
        assert_eq!(inputs["at_step"], json!(8));
        let samplers = nodes_of_class(workflow, "KSamplerAdvanced");
        assert_eq!(inputs["paused_latent"], json!([samplers[0].0, 0]));
        assert_eq!(
            samplers[1].1["inputs"]["latent_image"],
            json!([blend[0].0, 0]),
            "the resumed sampler starts from the blend"
        );
        let encode_id = inputs["edited_latent"][0].as_str().unwrap();
        assert_eq!(workflow[encode_id]["class_type"], json!("VAEEncode"));
        let scale_id = workflow[encode_id]["inputs"]["pixels"][0].as_str().unwrap();
        assert_eq!(workflow[scale_id]["inputs"]["width"], json!(1024));
        let load_id = workflow[scale_id]["inputs"]["image"][0].as_str().unwrap();
        assert_eq!(
            workflow[load_id]["inputs"]["image"],
            json!("paused_edit.png")
        );
        let mask_id = inputs["mask"][0].as_str().unwrap();
        assert_eq!(
            workflow[mask_id]["inputs"]["image"],
            json!("canvas_mask.png")
        );
        let sigmas_id = inputs["sigmas"][0].as_str().unwrap();
        assert_eq!(workflow[sigmas_id]["class_type"], json!("BasicScheduler"));

        // An edit with nothing paused is refused rather than silently dropped.
        let mut orphan = pausable_params();
        orphan.resume_edit_image = Some("paused_edit.png".to_string());
        assert!(validate_generation_params(&orphan).is_err());
    }

    #[test]
    fn resume_preserves_dpm2_and_unipc_noise_boundaries() {
        for sampler in ["dpm_2", "dpm_2_ancestral", "uni_pc", "uni_pc_bh2"] {
            let mut first = pausable_params();
            first.sampler_name = sampler.into();
            first.pause_at_step = Some(8);
            let mut last = pausable_params();
            last.resume_stages = vec![resume_stage(&first, 42)];
            last.resume_edit_image = Some("edit.png".into());
            validate_generation_params(&last).expect("finishing can change sampler schedules");
            let workflow = build_workflow(&last, 42, false);
            let workflow = workflow.as_object().unwrap();
            let schedulers = nodes_of_class(workflow, "BasicScheduler");
            assert_eq!(schedulers[0].1["inputs"]["steps"], json!(first.steps + 1));
            assert_eq!(nodes_of_class(workflow, "SamplerCustom").len(), 1);
            assert_eq!(nodes_of_class(workflow, "MooshieSigmaTail").len(), 1);

            last.pause_at_step = Some(12);
            assert!(
                validate_generation_params(&last).is_err(),
                "an intermediate pause must retain the original noise schedule"
            );
            last.sampler_name = sampler.into();
            validate_generation_params(&last).expect("same schedule can pause again");
        }
    }

    #[test]
    fn break_chunking_splits_clip_models_with_conditioning_concat() {
        for arch in ["sd15", "sdxl", "illustrious", "pony"] {
            let mut p = pausable_params();
            p.model_architecture = arch.into();
            p.positive_prompt =
                "1girl, blue hair, BREAK, beach, sunset, <break> BREAKFAST, smiling".into();
            p.negative_prompt = "lowres, BREAK, blurry".into();
            let workflow = build_workflow(&p, 42, false);
            let workflow = workflow.as_object().unwrap();

            let encodes = nodes_of_class(workflow, "CLIPTextEncode");
            let texts: Vec<&str> = encodes
                .iter()
                .map(|(_, n)| n["inputs"]["text"].as_str().unwrap())
                .collect();
            assert!(texts.contains(&"1girl, blue hair"), "{arch}: {texts:?}");
            assert!(texts.contains(&"beach, sunset"), "{arch}: {texts:?}");
            assert!(texts.contains(&"BREAKFAST, smiling"), "{arch}: {texts:?}");
            assert!(texts.contains(&"lowres"), "{arch}: {texts:?}");
            assert!(texts.contains(&"blurry"), "{arch}: {texts:?}");

            let concats = nodes_of_class(workflow, "ConditioningConcat");
            assert_eq!(concats.len(), 3, "{arch}: expected 2 pos + 1 neg concats");

            let sampler = nodes_of_class(workflow, "KSampler")[0].1;
            let pos_id = sampler["inputs"]["positive"][0].as_str().unwrap();
            let neg_id = sampler["inputs"]["negative"][0].as_str().unwrap();
            assert_eq!(workflow[pos_id]["class_type"], json!("ConditioningConcat"));
            assert_eq!(workflow[neg_id]["class_type"], json!("ConditioningConcat"));
        }
    }

    #[test]
    fn break_chunking_keeps_non_clip_models_single_encode() {
        let mut p = pausable_params();
        p.model_architecture = "anima".into();
        p.positive_prompt = "1girl, BREAK, beach".into();
        p.negative_prompt = "lowres, BREAK, blurry".into();
        let workflow = build_workflow(&p, 42, false);
        let workflow = workflow.as_object().unwrap();
        assert!(nodes_of_class(workflow, "ConditioningConcat").is_empty());
        assert_eq!(nodes_of_class(workflow, "CLIPTextEncode").len(), 2);
    }

    #[test]
    fn sparse_attention_image_supports_spark_and_sol_ignores_vsa_and_rewires_guiders() {
        let mut p_off = pausable_params();
        p_off.sparse_attention = "off".into();
        let wf_off = build_workflow(&p_off, 1, false);
        assert!(nodes_of_class(wf_off.as_object().unwrap(), "BlockSparseAttention").is_empty());

        // `vsa` is video-only and ignored on image workflows.
        let mut p_vsa = pausable_params();
        p_vsa.sparse_attention = "vsa".into();
        let wf_vsa = build_workflow(&p_vsa, 1, false);
        assert!(nodes_of_class(wf_vsa.as_object().unwrap(), "BlockSparseAttention").is_empty());

        // `spark-attn` emits selection.keep_percent (no tau) and rewires KSampler.
        let mut p_spark = pausable_params();
        p_spark.sparse_attention = "spark-attn".into();
        p_spark.sparse_attention_keep_percent = 35.0;
        p_spark.sparse_attention_ref_only = true; // ignored on image stage
        let wf_spark = build_workflow(&p_spark, 1, false);
        let obj = wf_spark.as_object().unwrap();
        let sparse = nodes_of_class(obj, "BlockSparseAttention");
        assert_eq!(sparse.len(), 1);
        assert_eq!(sparse[0].1["inputs"]["selection"], "spark-attn");
        assert_eq!(sparse[0].1["inputs"]["selection.keep_percent"], 35.0);
        assert!(sparse[0].1["inputs"].get("selection.tau").is_none());
        assert_eq!(
            sparse[0].1["inputs"]["sink_conditioning"],
            "exact_kv_and_rows"
        );
        let sampler = nodes_of_class(obj, "KSampler")[0].1;
        assert_eq!(sampler["inputs"]["model"], json!([sparse[0].0, 0]));

        // `sol-attn` emits selection.tau (no keep_percent) and rewires CFGGuider/BasicGuider too.
        let mut p_sol = klein_split_params("flux2klein9b");
        p_sol.model_architecture = "qwenimage21turbo".into();
        p_sol.diffusion_model = Some("qwen_image_2.1_turbo_int8_convrot.safetensors".into());
        p_sol.clip_model = Some("qwen3vl_8b_int8_convrot.safetensors".into());
        p_sol.vae = Some("qwen_image_2.1_vae_bf16.safetensors".into());
        p_sol.sparse_attention = "sol-attn".into();
        p_sol.sparse_attention_tau = 1.8;
        let wf_sol = build_workflow(&p_sol, 2, false);
        let sol_obj = wf_sol.as_object().unwrap();
        let sparse_sol = nodes_of_class(sol_obj, "BlockSparseAttention");
        assert_eq!(sparse_sol.len(), 1);
        assert_eq!(sparse_sol[0].1["inputs"]["selection"], "sol-attn");
        assert_eq!(sparse_sol[0].1["inputs"]["selection.tau"], 1.8);
        assert!(sparse_sol[0].1["inputs"]
            .get("selection.keep_percent")
            .is_none());
        let sca = nodes_of_class(sol_obj, "SamplerCustomAdvanced")[0].1;
        let guider_id = sca["inputs"]["guider"][0].as_str().unwrap();
        assert_eq!(
            sol_obj[guider_id]["inputs"]["model"],
            json!([sparse_sol[0].0, 0])
        );
    }

    #[test]
    fn ref2va_validation_accepts_reference_video_and_enforces_limits() {
        let mut p = pausable_params();
        p.mode = "video".into();
        p.video_engine = "minimax_h3".into();
        p.video_variant = "ref2va".into();
        p.video_duration_seconds = 5.0;
        p.video_diffusion_model = Some("minimax_h3_ref2va_nvfp4.safetensors".into());
        p.video_clip_model = Some("qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors".into());
        p.video_vae_model = Some("minimax_h3_video_vae_fp16.safetensors".into());
        p.video_audio_vae_model = Some("minimax_h3_audio_vae_fp32.safetensors".into());

        assert!(validate_generation_params(&p).is_err());

        p.video_ref_videos = vec!["clip.mp4".into()];
        validate_generation_params(&p).expect("a reference video satisfies ref2va without images");

        p.video_ref_videos = vec![
            "1.mp4".into(),
            "2.mp4".into(),
            "3.mp4".into(),
            "4.mp4".into(),
        ];
        assert!(validate_generation_params(&p).is_err());
    }

    #[test]
    fn seamless_tiling_wraps_model_and_matching_vaes_and_validates() {
        for (mode, expected_x, expected_y) in
            [("both", true, true), ("x", true, false), ("y", false, true)]
        {
            // txt2img with guide image: LatentApplyOperationCFG stays wrapped around SeamlessTiling.
            let mut txt = pausable_params();
            txt.guide_image_enabled = true;
            txt.guide_image = Some("guide.png".into());
            txt.seamless_tiling = mode.into();
            validate_generation_params(&txt).expect("valid tiling mode");

            let wf_txt = build_workflow(&txt, 7, false);
            let obj_txt = wf_txt.as_object().unwrap();

            let model_tile = nodes_of_class(obj_txt, "SeamlessTiling");
            assert_eq!(model_tile.len(), 1);
            assert_eq!(model_tile[0].1["inputs"]["tile_x"], json!(expected_x));
            assert_eq!(model_tile[0].1["inputs"]["tile_y"], json!(expected_y));

            let sampler_txt = nodes_of_class(obj_txt, "KSampler")[0].1;
            let apply_id = sampler_txt["inputs"]["model"][0].as_str().unwrap();
            assert_eq!(obj_txt[apply_id]["class_type"], "LatentApplyOperationCFG");
            assert_eq!(
                obj_txt[apply_id]["inputs"]["model"],
                json!([model_tile[0].0, 0])
            );

            let vae_tile_txt = nodes_of_class(obj_txt, "SeamlessTilingVAE");
            assert_eq!(vae_tile_txt.len(), 1);
            for encode in nodes_of_class(obj_txt, "VAEEncode") {
                assert_eq!(encode.1["inputs"]["vae"], json!([vae_tile_txt[0].0, 0]));
            }
            for decode in nodes_of_class(obj_txt, "VAEDecode") {
                assert_eq!(decode.1["inputs"]["vae"], json!([vae_tile_txt[0].0, 0]));
            }

            // img2img: SeamlessTiling wires directly into KSampler and wraps VAEEncode + VAEDecode.
            let mut img = pausable_params();
            img.mode = "img2img".into();
            img.input_image = Some("source.png".into());
            img.seamless_tiling = mode.into();
            validate_generation_params(&img).expect("valid img2img tiling mode");

            let wf_img = build_workflow(&img, 8, false);
            let obj_img = wf_img.as_object().unwrap();
            let img_model_tile = nodes_of_class(obj_img, "SeamlessTiling");
            assert_eq!(img_model_tile.len(), 1);
            let sampler_img = nodes_of_class(obj_img, "KSampler")[0].1;
            assert_eq!(
                sampler_img["inputs"]["model"],
                json!([img_model_tile[0].0, 0])
            );
            let img_vae_tile = nodes_of_class(obj_img, "SeamlessTilingVAE");
            assert_eq!(img_vae_tile.len(), 1);
            assert!(!nodes_of_class(obj_img, "VAEEncode").is_empty());
            for encode in nodes_of_class(obj_img, "VAEEncode") {
                assert_eq!(encode.1["inputs"]["vae"], json!([img_vae_tile[0].0, 0]));
            }
            for decode in nodes_of_class(obj_img, "VAEDecode") {
                assert_eq!(decode.1["inputs"]["vae"], json!([img_vae_tile[0].0, 0]));
            }
        }

        let mut bad = pausable_params();
        bad.seamless_tiling = "diagonal".into();
        assert!(validate_generation_params(&bad).is_err());
    }

    #[test]
    fn easycache_wires_into_sampler_and_never_stacks_with_teacache() {
        let mut p = pausable_params();
        p.easycache_enabled = true;
        p.easycache_threshold = 0.35;
        p.easycache_start = 0.1;
        p.easycache_end = 0.9;
        let wf = build_workflow(&p, 11, false);
        let obj = wf.as_object().unwrap();
        let ec = nodes_of_class(obj, "EasyCache");
        assert_eq!(ec.len(), 1);
        assert_eq!(ec[0].1["inputs"]["reuse_threshold"], 0.35);
        assert_eq!(ec[0].1["inputs"]["start_percent"], 0.1);
        assert_eq!(ec[0].1["inputs"]["end_percent"], 0.9);
        assert_eq!(ec[0].1["inputs"]["verbose"], json!(false));
        let sampler = nodes_of_class(obj, "KSampler")[0].1;
        assert_eq!(sampler["inputs"]["model"], json!([ec[0].0, 0]));

        // Must never stack EasyCache when Anima TeaCache is enabled.
        let mut stacked = p.clone();
        stacked.anima_teacache_enabled = true;
        let wf_stacked = build_workflow(&stacked, 11, false);
        assert!(nodes_of_class(wf_stacked.as_object().unwrap(), "EasyCache").is_empty());

        // Paused/resumed runs strip EasyCache just like Anima TeaCache.
        let mut paused = p.clone();
        paused.pause_at_step = Some(4);
        let wf_paused = build_workflow(&paused, 11, false);
        assert!(nodes_of_class(wf_paused.as_object().unwrap(), "EasyCache").is_empty());
    }

    #[test]
    fn torch_compile_wraps_final_model_and_validates_backend() {
        let mut p = klein_split_params("flux2klein9b");
        p.model_architecture = "qwenimage21turbo".into();
        p.diffusion_model = Some("qwen_image_2.1_turbo_int8_convrot.safetensors".into());
        p.clip_model = Some("qwen3vl_8b_int8_convrot.safetensors".into());
        p.clip_type = Some("qwen_image".into());
        p.vae = Some("qwen_image_2.1_vae_bf16.safetensors".into());
        p.easycache_enabled = true;
        p.seamless_tiling = "both".into();
        p.torch_compile_enabled = true;
        p.torch_compile_backend = "cudagraphs".into();
        validate_generation_params(&p).expect("valid torch compile backend");

        let wf = build_workflow(&p, 19, false);
        let obj = wf.as_object().unwrap();
        let compile = nodes_of_class(obj, "TorchCompileModel");
        let ec = nodes_of_class(obj, "EasyCache");
        let tiling = nodes_of_class(obj, "SeamlessTiling");
        assert_eq!(compile.len(), 1);
        assert_eq!(compile[0].1["inputs"]["backend"], "cudagraphs");
        // SeamlessTiling -> EasyCache -> TorchCompileModel -> CFGGuider -> SamplerCustomAdvanced
        assert_eq!(ec[0].1["inputs"]["model"], json!([tiling[0].0, 0]));
        assert_eq!(compile[0].1["inputs"]["model"], json!([ec[0].0, 0]));
        let sca = nodes_of_class(obj, "SamplerCustomAdvanced")[0].1;
        let guider_id = sca["inputs"]["guider"][0].as_str().unwrap();
        assert_eq!(obj[guider_id]["inputs"]["model"], json!([compile[0].0, 0]));

        let mut bad = p.clone();
        bad.torch_compile_backend = "tvm".into();
        assert!(validate_generation_params(&bad).is_err());
    }

    fn cn_slot(model: &str, image: &str, enabled: bool) -> crate::comfyui::types::ControlNetParam {
        crate::comfyui::types::ControlNetParam {
            enabled,
            preset: None,
            controlnet_model: Some(model.into()),
            image: Some(image.into()),
            preprocessor: None,
            strength: 0.75,
            start_percent: 0.0,
            end_percent: 1.0,
        }
    }

    #[test]
    fn multi_controlnet_chains_two_and_three_slots_into_ksampler() {
        let mut p = pausable_params();
        p.controlnets = vec![
            cn_slot("pose.safetensors", "pose.png", true),
            cn_slot("depth.safetensors", "depth.png", true),
            cn_slot("skipped.safetensors", "skip.png", false),
            cn_slot("canny.safetensors", "canny.png", true),
        ];
        validate_generation_params(&p).expect("three enabled slots validate");

        let wf = build_workflow(&p, 42, false);
        let obj = wf.as_object().unwrap();
        let applies = nodes_of_class(obj, "ControlNetApplyAdvanced");
        assert_eq!(applies.len(), 3);
        let loaders = nodes_of_class(obj, "ControlNetLoader");
        assert_eq!(loaders.len(), 3);

        // Identify the ordered chain from raw CLIPTextEncode into KSampler.
        let sampler = nodes_of_class(obj, "KSampler")[0].1;
        let tail_id = sampler["inputs"]["positive"][0].as_str().unwrap();
        assert_eq!(sampler["inputs"]["negative"][0].as_str().unwrap(), tail_id);

        let third = &obj[tail_id]["inputs"];
        let mid_id = third["positive"][0].as_str().unwrap();
        assert_eq!(third["negative"][0].as_str().unwrap(), mid_id);
        assert_eq!(obj[mid_id]["class_type"], "ControlNetApplyAdvanced");

        let second = &obj[mid_id]["inputs"];
        let head_id = second["positive"][0].as_str().unwrap();
        assert_eq!(second["negative"][0].as_str().unwrap(), head_id);
        assert_eq!(obj[head_id]["class_type"], "ControlNetApplyAdvanced");

        let first = &obj[head_id]["inputs"];
        let raw_pos_id = first["positive"][0].as_str().unwrap();
        assert_eq!(obj[raw_pos_id]["class_type"], "CLIPTextEncode");
        assert_ne!(head_id, mid_id);
        assert_ne!(mid_id, tail_id);

        // Confirm loaded model order matches pose -> depth -> canny.
        let cn_name = |apply_id: &str| {
            let loader_id = obj[apply_id]["inputs"]["control_net"][0].as_str().unwrap();
            obj[loader_id]["inputs"]["control_net_name"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(cn_name(head_id), "pose.safetensors");
        assert_eq!(cn_name(mid_id), "depth.safetensors");
        assert_eq!(cn_name(tail_id), "canny.safetensors");
    }

    #[test]
    fn multi_controlnet_stacks_anima_lllite_and_unwraps_for_facefix() {
        let mut p = pausable_params();
        p.model_architecture = "anima".into();
        p.is_sdxl_like = false;
        p.facefix_enabled = true;
        p.facefix_detector = Some("face_yolov8m.pt".into());
        p.controlnets = vec![
            cn_slot("anima-lllite-depth.safetensors", "depth.png", true),
            cn_slot("anima-lllite-canny.safetensors", "canny.png", true),
        ];

        let wf = build_workflow(&p, 42, false);
        let obj = wf.as_object().unwrap();
        let applies = nodes_of_class(obj, "AnimaLLLiteApply");
        assert_eq!(applies.len(), 2);

        let sampler = nodes_of_class(obj, "KSampler")[0].1;
        let tail_id = sampler["inputs"]["model"][0].as_str().unwrap();
        assert_eq!(obj[tail_id]["class_type"], "AnimaLLLiteApply");
        let head_id = obj[tail_id]["inputs"]["model"][0].as_str().unwrap();
        assert_eq!(obj[head_id]["class_type"], "AnimaLLLiteApply");
        let base_model_id = obj[head_id]["inputs"]["model"][0].as_str().unwrap();
        assert_ne!(obj[base_model_id]["class_type"], "AnimaLLLiteApply");

        // MooshieFaceDetailer must unwrap ALL stacked AnimaLLLiteApply patches back to the base model.
        let detailer = nodes_of_class(obj, "MooshieFaceDetailer")[0].1;
        assert_eq!(
            detailer["inputs"]["model"][0].as_str().unwrap(),
            base_model_id
        );
    }

    #[test]
    fn multi_controlnet_validates_every_enabled_slot_and_max_limit() {
        let mut p = pausable_params();
        p.controlnets = vec![
            cn_slot("pose.safetensors", "pose.png", true),
            cn_slot("", "depth.png", true),
        ];
        assert!(validate_generation_params(&p).is_err());

        p.controlnets = vec![
            cn_slot("m1.safetensors", "i1.png", true),
            cn_slot("m2.safetensors", "i2.png", true),
            cn_slot("m3.safetensors", "i3.png", true),
            cn_slot("m4.safetensors", "i4.png", true),
            cn_slot("m5.safetensors", "i5.png", true),
        ];
        assert!(validate_generation_params(&p).is_err());

        p.controlnets[4].enabled = false;
        assert!(validate_generation_params(&p).is_ok());
    }

    #[test]
    fn kandinsky_sr_refine_only_is_checkpoint_free_and_builds_workflow() {
        let mut p = pausable_params();
        p.mode = "img2img".into();
        p.checkpoint.clear();
        p.input_image = Some("photo.png".into());
        p.refine_only = true;
        p.upscale_enabled = true;
        p.upscale_method = "kandinsky_sr".into();
        p.upscale_scale = 2.0;
        p.upscale_creativity = 4.5;
        p.upscale_tile_size = 1024;

        assert!(is_checkpoint_free_refine(&p));
        validate_generation_params(&p).expect("checkpoint-free kandinsky_sr refine validates");
        let wf = build_workflow(&p, 42, false);
        let obj = wf.as_object().unwrap();
        assert!(nodes_of_class(obj, "CheckpointLoaderSimple").is_empty());
        assert_eq!(nodes_of_class(obj, "KandinskyImageSRScheduler").len(), 1);
        assert_eq!(
            nodes_of_class(obj, "KandinskyImageSRScheduler")[0].1["inputs"]["creativity"],
            4.5
        );
    }
}
