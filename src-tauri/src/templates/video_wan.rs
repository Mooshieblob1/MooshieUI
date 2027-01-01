//! Local Wan 2.2 video workflow builder (ComfyUI v0.46.2 core nodes).
//!
//! Supports:
//! - 14B Dual-Expert (`video_wan_dual_expert = true` and `video_wan_mode != "ti2v_5b"`):
//!   high-noise + low-noise `UNETLoader`/`UnetLoaderGGUF` with separate LoRA stacks,
//!   `ModelSamplingSD3(shift=5.0)`, and two-pass `KSamplerAdvanced` (`0..split_step`,
//!   `split_step..steps`).
//! - 14B Single-Expert (`video_wan_dual_expert = false`): single expert + `KSampler`.
//! - TI2V-5B (`video_wan_mode = "ti2v_5b"`): single 5B model + `Wan22ImageToVideoLatent`
//!   (T2V when no start frame, I2V when `video_first_frame` is present) + `KSampler`.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::comfyui::types::GenerationParams;

use super::video::{
    active_loras, append_lora_chain, compute_video_dimensions, format_loras_metadata,
    load_clip_node, load_unet_node, video_metadata_json,
};

pub const WAN_FPS: f64 = 16.0;
pub const WAN_SHIFT: f64 = 5.0;
pub const WAN_S2V_SHIFT: f64 = 8.0;
pub const WAN_S2V_MAX_CHUNK_FRAMES: u32 = 77;

/// Normalize `video_wan_mode` to `"t2v" | "i2v" | "ti2v_5b" | "s2v"`.
pub fn wan_mode(params: &GenerationParams) -> &str {
    match params.video_wan_mode.trim() {
        "i2v" => "i2v",
        "ti2v_5b" => "ti2v_5b",
        "s2v" => "s2v",
        _ => "t2v",
    }
}

/// True when dual-expert 14B sampling is active (`video_wan_dual_expert && mode == "t2v" | "i2v"`).
pub fn is_dual_expert(params: &GenerationParams) -> bool {
    params.video_wan_dual_expert && !matches!(wan_mode(params), "ti2v_5b" | "s2v")
}

/// Snap Wan context window length onto ComfyUI's `4n + 1 >= 17` grid (default 81).
pub fn snap_wan_context_length(raw: Option<u32>) -> u32 {
    let v = raw.unwrap_or(81).max(17);
    let n = ((v - 1 + 2) / 4).max(4);
    n * 4 + 1
}

/// Snap Wan context window overlap cleanly below `context_length` (default 30).
pub fn snap_wan_context_overlap(raw: Option<u32>, context_length: u32) -> u32 {
    raw.unwrap_or(30).min(context_length.saturating_sub(1))
}

/// Wan 2.2 uses the 4k+1 frame grid at 16 fps (e.g., 81 frames for 5s).
pub fn compute_wan_frame_length(seconds: f64) -> u32 {
    let base = (seconds * WAN_FPS).round().max(1.0) as u32;
    base.saturating_sub(1).div_ceil(4).max(1) * 4 + 1
}

/// Wan dimensions: 32-px grid for TI2V-5B (`Wan22ImageToVideoLatent` 16x VAE),
/// 16-px grid for 14B (`EmptyHunyuanLatentVideo` / `WanImageToVideo`).
pub fn compute_wan_dimensions(aspect_ratio: &str, megapixels: f64, mode: &str) -> (u32, u32) {
    let step = if mode == "ti2v_5b" { 32 } else { 16 };
    compute_video_dimensions(aspect_ratio, megapixels, step)
}

fn wan_sampler_name(params: &GenerationParams) -> &str {
    params
        .video_sampler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let s = params.sampler_name.trim();
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        })
        .unwrap_or("euler")
}

fn wan_scheduler_name(params: &GenerationParams) -> &str {
    params
        .video_scheduler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("simple")
}

fn wan_steps(params: &GenerationParams) -> u32 {
    params.steps.max(1)
}

pub(crate) fn metadata_params(params: &GenerationParams, seed: i64) -> HashMap<String, String> {
    let mode = wan_mode(params);
    let dual = is_dual_expert(params);
    let (width, height) =
        compute_wan_dimensions(&params.video_aspect_ratio, params.video_megapixels, mode);
    let steps = if dual {
        params.steps.max(2)
    } else {
        wan_steps(params)
    };
    let fps = if params.video_rife_enabled {
        crate::templates::rife::RifeSettings::from_params(params).output_fps(WAN_FPS)
    } else {
        WAN_FPS
    };
    let high_loras = active_loras(&params.video_loras);

    let mut out = HashMap::new();
    let mut put = |k: &str, v: String| {
        if !v.is_empty() {
            out.insert(k.to_string(), v);
        }
    };
    put("positive_prompt", params.positive_prompt.clone());
    put("negative_prompt", params.negative_prompt.clone());
    put(
        "model",
        params.video_diffusion_model.clone().unwrap_or_default(),
    );
    put("seed", seed.to_string());
    put("steps", steps.to_string());
    put("cfg", params.cfg.to_string());
    put("mode", "video".to_string());
    put("size", format!("{width}x{height}"));
    put("sampler", wan_sampler_name(params).to_string());
    put("scheduler", wan_scheduler_name(params).to_string());
    put("loras", format_loras_metadata(&high_loras));
    put("mooshie_video_engine", "wan22".to_string());
    put("mooshie_video_wan_mode", mode.to_string());
    put("mooshie_video_wan_dual_expert", dual.to_string());
    if dual {
        if let Some(low_model) = params
            .video_low_noise_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            put("mooshie_video_low_noise_model", low_model.to_string());
        }
    }
    put("mooshie_video_fps", format!("{fps}"));
    put(
        "mooshie_video_duration_seconds",
        params.video_duration_seconds.to_string(),
    );
    if params.video_rife_enabled {
        put("mooshie_video_rife", "true".to_string());
        put(
            "mooshie_video_interp_engine",
            params.video_interp_engine.clone(),
        );
    }
    out
}

pub fn validate(params: &GenerationParams) -> Result<(), String> {
    let mode = params.video_wan_mode.trim();
    if !matches!(mode, "" | "t2v" | "i2v" | "ti2v_5b" | "s2v") {
        return Err(format!(
            "Unknown Wan 2.2 mode \"{}\": expected \"t2v\", \"i2v\", \"ti2v_5b\", or \"s2v\".",
            params.video_wan_mode
        ));
    }

    for (label, file) in [
        (
            if is_dual_expert(params) {
                "a high-noise diffusion model"
            } else {
                "a diffusion model"
            },
            params.video_diffusion_model.as_deref(),
        ),
        ("a text encoder", params.video_clip_model.as_deref()),
        ("a VAE", params.video_vae_model.as_deref()),
    ] {
        if file.map(str::trim).unwrap_or("").is_empty() {
            return Err(format!(
                "Wan 2.2 video generation requires {} — select or download the Wan 2.2 files first.",
                label
            ));
        }
    }

    if is_dual_expert(params)
        && params
            .video_low_noise_model
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        return Err(
            "Wan 2.2 14B dual-expert mode requires a low-noise diffusion model — select both High-Noise and Low-Noise experts or disable Dual-Expert mode."
                .into(),
        );
    }

    if wan_mode(params) == "i2v"
        && params
            .video_first_frame
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        return Err(
            "Wan 2.2 Image-to-Video needs a start frame image — upload a First Frame before generating."
                .into(),
        );
    }

    if wan_mode(params) == "s2v" {
        if params
            .video_audio_input
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            return Err(
                "Wan 2.2 S2V needs an audio input: upload or record an audio clip before generating."
                    .into(),
            );
        }
        if params
            .video_audio_encoder
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            return Err(
                "Wan 2.2 S2V needs an audio encoder (wav2vec2): select or download one before generating."
                    .into(),
            );
        }
    }

    if !(1.0..=15.0).contains(&params.video_duration_seconds) {
        return Err(format!(
            "Video duration must be between 1 and 15 seconds (got {}).",
            params.video_duration_seconds
        ));
    }
    Ok(())
}

fn build_expert_chain(
    workflow: &mut serde_json::Map<String, Value>,
    next_id: &mut u32,
    unet_name: &str,
    loras: &[&crate::comfyui::types::LoraParam],
    params: &GenerationParams,
) -> String {
    let unet_id = next_id.to_string();
    workflow.insert(unet_id.clone(), load_unet_node(unet_name));
    *next_id += 1;

    let loras_out = append_lora_chain(workflow, next_id, unet_id, loras);

    let shift = if wan_mode(params) == "s2v" {
        WAN_S2V_SHIFT
    } else {
        WAN_SHIFT
    };
    let shift_id = next_id.to_string();
    workflow.insert(
        shift_id.clone(),
        json!({
            "class_type": "ModelSamplingSD3",
            "inputs": {
                "model": [loras_out.as_str(), 0],
                "shift": shift
            }
        }),
    );
    *next_id += 1;
    let (out_id, _) =
        super::append_sparse_attention_node(workflow, next_id, (shift_id, 0), params, true, false);
    let (out_id, _) = super::append_easycache_node(workflow, next_id, (out_id, 0), params);
    let (out_id, _) = super::append_torch_compile_node(workflow, next_id, (out_id, 0), params);
    if params.video_context_windows {
        let ctx_len = snap_wan_context_length(params.video_context_length);
        let ctx_overlap = snap_wan_context_overlap(params.video_context_overlap, ctx_len);
        let retain_first_frame = params
            .video_first_frame
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let ctx_id = next_id.to_string();
        workflow.insert(
            ctx_id.clone(),
            json!({
                "class_type": "WanContextWindowsManual",
                "inputs": {
                    "model": [out_id.as_str(), 0],
                    "context_length": ctx_len,
                    "context_overlap": ctx_overlap,
                    "context_schedule": "uniform_standard",
                    "context_stride": 1,
                    "closed_loop": false,
                    "fuse_method": "pyramid",
                    "freenoise": true,
                    "retain_first_frame": retain_first_frame,
                    "split_conds_to_windows": false
                }
            }),
        );
        *next_id += 1;
        return ctx_id;
    }
    out_id
}

fn build_wan_s2v(params: &GenerationParams, seed: i64, include_metadata: bool) -> Value {
    let (width, height) =
        compute_wan_dimensions(&params.video_aspect_ratio, params.video_megapixels, "s2v");
    let total_frames = compute_wan_frame_length(params.video_duration_seconds);

    let ref_image = params
        .video_first_frame
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut workflow = serde_json::Map::new();
    let mut next_id: u32 = 1;

    let clip_name = params.video_clip_model.as_deref().unwrap_or("");
    let clip_id = next_id.to_string();
    workflow.insert(clip_id.clone(), load_clip_node(clip_name, "wan"));
    next_id += 1;

    let vae_id = next_id.to_string();
    workflow.insert(
        vae_id.clone(),
        json!({
            "class_type": "VAELoader",
            "inputs": { "vae_name": params.video_vae_model.as_deref().unwrap_or("") }
        }),
    );
    next_id += 1;

    let pos_id = next_id.to_string();
    workflow.insert(
        pos_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_id.as_str(), 0],
                "text": params.positive_prompt
            }
        }),
    );
    next_id += 1;

    let neg_id = next_id.to_string();
    workflow.insert(
        neg_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_id.as_str(), 0],
                "text": params.negative_prompt
            }
        }),
    );
    next_id += 1;

    let high_loras = active_loras(&params.video_loras);
    let model_id = build_expert_chain(
        &mut workflow,
        &mut next_id,
        params.video_diffusion_model.as_deref().unwrap_or(""),
        &high_loras,
        params,
    );

    let load_audio_id = next_id.to_string();
    workflow.insert(
        load_audio_id.clone(),
        json!({
            "class_type": "LoadAudio",
            "inputs": {
                "audio": params.video_audio_input.as_deref().unwrap_or("").trim()
            }
        }),
    );
    next_id += 1;

    let audio_enc_loader_id = next_id.to_string();
    workflow.insert(
        audio_enc_loader_id.clone(),
        json!({
            "class_type": "AudioEncoderLoader",
            "inputs": {
                "audio_encoder_name": params.video_audio_encoder.as_deref().unwrap_or("").trim()
            }
        }),
    );
    next_id += 1;

    let audio_enc_id = next_id.to_string();
    workflow.insert(
        audio_enc_id.clone(),
        json!({
            "class_type": "AudioEncoderEncode",
            "inputs": {
                "audio_encoder": [audio_enc_loader_id.as_str(), 0],
                "audio": [load_audio_id.as_str(), 0]
            }
        }),
    );
    next_id += 1;

    let ref_img_id = ref_image.map(|img| {
        let id = next_id.to_string();
        workflow.insert(
            id.clone(),
            json!({
                "class_type": "LoadImage",
                "inputs": { "image": img }
            }),
        );
        next_id += 1;
        id
    });

    let sampler = wan_sampler_name(params);
    let scheduler = wan_scheduler_name(params);
    let steps = wan_steps(params);

    let first_chunk_len = total_frames.min(WAN_S2V_MAX_CHUNK_FRAMES);
    let mut s2v_inputs = serde_json::Map::new();
    s2v_inputs.insert("positive".to_string(), json!([pos_id.as_str(), 0]));
    s2v_inputs.insert("negative".to_string(), json!([neg_id.as_str(), 0]));
    s2v_inputs.insert("vae".to_string(), json!([vae_id.as_str(), 0]));
    s2v_inputs.insert("width".to_string(), json!(width));
    s2v_inputs.insert("height".to_string(), json!(height));
    s2v_inputs.insert("length".to_string(), json!(first_chunk_len));
    s2v_inputs.insert("batch_size".to_string(), json!(1));
    s2v_inputs.insert(
        "audio_encoder_output".to_string(),
        json!([audio_enc_id.as_str(), 0]),
    );
    if let Some(ref rid) = ref_img_id {
        s2v_inputs.insert("ref_image".to_string(), json!([rid.as_str(), 0]));
    }
    let s2v_id = next_id.to_string();
    workflow.insert(
        s2v_id.clone(),
        json!({
            "class_type": "WanSoundImageToVideo",
            "inputs": Value::Object(s2v_inputs)
        }),
    );
    next_id += 1;

    let first_sampler_id = next_id.to_string();
    workflow.insert(
        first_sampler_id.clone(),
        json!({
            "class_type": "KSampler",
            "inputs": {
                "model": [model_id.as_str(), 0],
                "seed": seed,
                "steps": steps,
                "cfg": params.cfg,
                "sampler_name": sampler,
                "scheduler": scheduler,
                "positive": [s2v_id.as_str(), 0],
                "negative": [s2v_id.as_str(), 1],
                "latent_image": [s2v_id.as_str(), 2],
                "denoise": 1.0
            }
        }),
    );
    next_id += 1;

    let mut accum_latent_id = first_sampler_id;
    let mut emitted_frames = first_chunk_len;
    let mut chunk_idx: u32 = 1;

    while emitted_frames < total_frames {
        let remaining = total_frames - emitted_frames;
        let step_frames = remaining.min(WAN_S2V_MAX_CHUNK_FRAMES - 1);
        let chunk_len = step_frames + 1;
        emitted_frames += step_frames;

        let mut ext_inputs = serde_json::Map::new();
        ext_inputs.insert("positive".to_string(), json!([pos_id.as_str(), 0]));
        ext_inputs.insert("negative".to_string(), json!([neg_id.as_str(), 0]));
        ext_inputs.insert("vae".to_string(), json!([vae_id.as_str(), 0]));
        ext_inputs.insert("length".to_string(), json!(chunk_len));
        ext_inputs.insert(
            "video_latent".to_string(),
            json!([accum_latent_id.as_str(), 0]),
        );
        ext_inputs.insert(
            "audio_encoder_output".to_string(),
            json!([audio_enc_id.as_str(), 0]),
        );
        if let Some(ref rid) = ref_img_id {
            ext_inputs.insert("ref_image".to_string(), json!([rid.as_str(), 0]));
        }
        let ext_id = next_id.to_string();
        workflow.insert(
            ext_id.clone(),
            json!({
                "class_type": "WanSoundImageToVideoExtend",
                "inputs": Value::Object(ext_inputs)
            }),
        );
        next_id += 1;

        let chunk_sampler_id = next_id.to_string();
        workflow.insert(
            chunk_sampler_id.clone(),
            json!({
                "class_type": "KSampler",
                "inputs": {
                    "model": [model_id.as_str(), 0],
                    "seed": seed.saturating_add(i64::from(chunk_idx)),
                    "steps": steps,
                    "cfg": params.cfg,
                    "sampler_name": sampler,
                    "scheduler": scheduler,
                    "positive": [ext_id.as_str(), 0],
                    "negative": [ext_id.as_str(), 1],
                    "latent_image": [ext_id.as_str(), 2],
                    "denoise": 1.0
                }
            }),
        );
        next_id += 1;

        let concat_id = next_id.to_string();
        workflow.insert(
            concat_id.clone(),
            json!({
                "class_type": "LatentConcat",
                "inputs": {
                    "samples1": [accum_latent_id.as_str(), 0],
                    "samples2": [chunk_sampler_id.as_str(), 0],
                    "dim": "t"
                }
            }),
        );
        next_id += 1;
        accum_latent_id = concat_id;
        chunk_idx += 1;
    }

    // Official Wan 2.2 S2V VAE overbake fix: prepend the initial latent frame,
    // decode the combined sequence, and drop the 4 prepended dummy pixel frames.
    let cut_id = next_id.to_string();
    workflow.insert(
        cut_id.clone(),
        json!({
            "class_type": "LatentCut",
            "inputs": {
                "samples": [accum_latent_id.as_str(), 0],
                "dim": "t",
                "index": 0,
                "amount": 1
            }
        }),
    );
    next_id += 1;

    let overbake_concat_id = next_id.to_string();
    workflow.insert(
        overbake_concat_id.clone(),
        json!({
            "class_type": "LatentConcat",
            "inputs": {
                "samples1": [cut_id.as_str(), 0],
                "samples2": [accum_latent_id.as_str(), 0],
                "dim": "t"
            }
        }),
    );
    next_id += 1;

    let decode_id = next_id.to_string();
    workflow.insert(
        decode_id.clone(),
        json!({
            "class_type": "VAEDecode",
            "inputs": {
                "samples": [overbake_concat_id.as_str(), 0],
                "vae": [vae_id.as_str(), 0]
            }
        }),
    );
    next_id += 1;

    let trim_id = next_id.to_string();
    workflow.insert(
        trim_id.clone(),
        json!({
            "class_type": "ImageFromBatch",
            "inputs": {
                "image": [decode_id.as_str(), 0],
                "batch_index": 4,
                "length": 4096
            }
        }),
    );
    next_id += 1;

    let (frames_source_id, fps) = if params.video_rife_enabled {
        let settings = crate::templates::rife::RifeSettings::from_params(params);
        let rife_id = next_id.to_string();
        workflow.insert(rife_id.clone(), settings.node(json!([trim_id.as_str(), 0])));
        next_id += 1;
        (rife_id, settings.output_fps(WAN_FPS))
    } else {
        (trim_id, WAN_FPS)
    };

    let create_video_id = next_id.to_string();
    workflow.insert(
        create_video_id.clone(),
        json!({
            "class_type": "CreateVideo",
            "inputs": {
                "images": [frames_source_id.as_str(), 0],
                "fps": fps,
                "audio": [load_audio_id.as_str(), 0]
            }
        }),
    );
    next_id += 1;

    let mut save_inputs = serde_json::Map::new();
    save_inputs.insert("video".to_string(), json!([create_video_id.as_str(), 0]));
    save_inputs.insert("filename_prefix".to_string(), json!("mooshie_video"));
    if include_metadata {
        save_inputs.insert(
            "metadata_json".to_string(),
            json!(video_metadata_json(params, seed)),
        );
    }
    let save_id = next_id.to_string();
    workflow.insert(
        save_id,
        json!({
            "class_type": "MooshieSaveVideo",
            "inputs": Value::Object(save_inputs)
        }),
    );

    Value::Object(workflow)
}

pub fn build(params: &GenerationParams, seed: i64, include_metadata: bool) -> Value {
    let mode = wan_mode(params);
    if mode == "s2v" {
        return build_wan_s2v(params, seed, include_metadata);
    }
    let dual = is_dual_expert(params);
    let (width, height) =
        compute_wan_dimensions(&params.video_aspect_ratio, params.video_megapixels, mode);
    let frames = compute_wan_frame_length(params.video_duration_seconds);

    let first_frame = params
        .video_first_frame
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let last_frame = params
        .video_last_frame
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut workflow = serde_json::Map::new();
    let mut next_id: u32 = 1;

    let clip_name = params.video_clip_model.as_deref().unwrap_or("");
    let clip_id = next_id.to_string();
    workflow.insert(clip_id.clone(), load_clip_node(clip_name, "wan"));
    next_id += 1;

    let vae_id = next_id.to_string();
    workflow.insert(
        vae_id.clone(),
        json!({
            "class_type": "VAELoader",
            "inputs": { "vae_name": params.video_vae_model.as_deref().unwrap_or("") }
        }),
    );
    next_id += 1;

    let pos_id = next_id.to_string();
    workflow.insert(
        pos_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_id.as_str(), 0],
                "text": params.positive_prompt
            }
        }),
    );
    next_id += 1;

    let neg_id = next_id.to_string();
    workflow.insert(
        neg_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_id.as_str(), 0],
                "text": params.negative_prompt
            }
        }),
    );
    next_id += 1;

    let high_loras = active_loras(&params.video_loras);
    let high_model_id = build_expert_chain(
        &mut workflow,
        &mut next_id,
        params.video_diffusion_model.as_deref().unwrap_or(""),
        &high_loras,
        params,
    );

    let low_model_id = if dual {
        let low_loras = active_loras(&params.video_low_noise_loras);
        Some(build_expert_chain(
            &mut workflow,
            &mut next_id,
            params.video_low_noise_model.as_deref().unwrap_or(""),
            &low_loras,
            params,
        ))
    } else {
        None
    };

    let (pos_link, neg_link, latent_link) = match mode {
        "ti2v_5b" => {
            let mut inputs = serde_json::Map::new();
            inputs.insert("vae".to_string(), json!([vae_id.as_str(), 0]));
            inputs.insert("width".to_string(), json!(width));
            inputs.insert("height".to_string(), json!(height));
            inputs.insert("length".to_string(), json!(frames));
            inputs.insert("batch_size".to_string(), json!(1));
            if let Some(start_img) = first_frame {
                let load_id = next_id.to_string();
                workflow.insert(
                    load_id.clone(),
                    json!({
                        "class_type": "LoadImage",
                        "inputs": { "image": start_img }
                    }),
                );
                next_id += 1;
                inputs.insert("start_image".to_string(), json!([load_id.as_str(), 0]));
            }
            let latent_id = next_id.to_string();
            workflow.insert(
                latent_id.clone(),
                json!({
                    "class_type": "Wan22ImageToVideoLatent",
                    "inputs": Value::Object(inputs)
                }),
            );
            next_id += 1;
            (
                json!([pos_id.as_str(), 0]),
                json!([neg_id.as_str(), 0]),
                json!([latent_id.as_str(), 0]),
            )
        }
        "i2v" => {
            let start_id = next_id.to_string();
            workflow.insert(
                start_id.clone(),
                json!({
                    "class_type": "LoadImage",
                    "inputs": { "image": first_frame.unwrap_or("") }
                }),
            );
            next_id += 1;

            let i2v_id = next_id.to_string();
            if let Some(end_img) = last_frame {
                let end_id = next_id.to_string();
                workflow.insert(
                    end_id.clone(),
                    json!({
                        "class_type": "LoadImage",
                        "inputs": { "image": end_img }
                    }),
                );
                next_id += 1;
                let flf_id = next_id.to_string();
                workflow.insert(
                    flf_id.clone(),
                    json!({
                        "class_type": "WanFirstLastFrameToVideo",
                        "inputs": {
                            "positive": [pos_id.as_str(), 0],
                            "negative": [neg_id.as_str(), 0],
                            "vae": [vae_id.as_str(), 0],
                            "width": width,
                            "height": height,
                            "length": frames,
                            "batch_size": 1,
                            "start_image": [start_id.as_str(), 0],
                            "end_image": [end_id.as_str(), 0]
                        }
                    }),
                );
                next_id += 1;
                (
                    json!([flf_id.as_str(), 0]),
                    json!([flf_id.as_str(), 1]),
                    json!([flf_id.as_str(), 2]),
                )
            } else {
                workflow.insert(
                    i2v_id.clone(),
                    json!({
                        "class_type": "WanImageToVideo",
                        "inputs": {
                            "positive": [pos_id.as_str(), 0],
                            "negative": [neg_id.as_str(), 0],
                            "vae": [vae_id.as_str(), 0],
                            "width": width,
                            "height": height,
                            "length": frames,
                            "batch_size": 1,
                            "start_image": [start_id.as_str(), 0]
                        }
                    }),
                );
                next_id += 1;
                (
                    json!([i2v_id.as_str(), 0]),
                    json!([i2v_id.as_str(), 1]),
                    json!([i2v_id.as_str(), 2]),
                )
            }
        }
        _ => {
            let empty_id = next_id.to_string();
            workflow.insert(
                empty_id.clone(),
                json!({
                    "class_type": "EmptyHunyuanLatentVideo",
                    "inputs": {
                        "width": width,
                        "height": height,
                        "length": frames,
                        "batch_size": 1
                    }
                }),
            );
            next_id += 1;
            (
                json!([pos_id.as_str(), 0]),
                json!([neg_id.as_str(), 0]),
                json!([empty_id.as_str(), 0]),
            )
        }
    };

    let sampler = wan_sampler_name(params);
    let scheduler = wan_scheduler_name(params);

    let sampled_id = if let Some(low_id) = low_model_id {
        let total_steps = params.steps.max(2);
        let split_step = (total_steps / 2).max(1);

        let pass1_id = next_id.to_string();
        workflow.insert(
            pass1_id.clone(),
            json!({
                "class_type": "KSamplerAdvanced",
                "inputs": {
                    "model": [high_model_id.as_str(), 0],
                    "add_noise": "enable",
                    "noise_seed": seed,
                    "steps": total_steps,
                    "cfg": params.cfg,
                    "sampler_name": sampler,
                    "scheduler": scheduler,
                    "positive": pos_link.clone(),
                    "negative": neg_link.clone(),
                    "latent_image": latent_link,
                    "start_at_step": 0,
                    "end_at_step": split_step,
                    "return_with_leftover_noise": "enable"
                }
            }),
        );
        next_id += 1;

        let pass2_id = next_id.to_string();
        workflow.insert(
            pass2_id.clone(),
            json!({
                "class_type": "KSamplerAdvanced",
                "inputs": {
                    "model": [low_id.as_str(), 0],
                    "add_noise": "disable",
                    "noise_seed": seed,
                    "steps": total_steps,
                    "cfg": params.cfg,
                    "sampler_name": sampler,
                    "scheduler": scheduler,
                    "positive": pos_link,
                    "negative": neg_link,
                    "latent_image": [pass1_id.as_str(), 0],
                    "start_at_step": split_step,
                    "end_at_step": total_steps,
                    "return_with_leftover_noise": "disable"
                }
            }),
        );
        next_id += 1;
        pass2_id
    } else {
        let steps = wan_steps(params);
        let sampler_id = next_id.to_string();
        workflow.insert(
            sampler_id.clone(),
            json!({
                "class_type": "KSampler",
                "inputs": {
                    "model": [high_model_id.as_str(), 0],
                    "seed": seed,
                    "steps": steps,
                    "cfg": params.cfg,
                    "sampler_name": sampler,
                    "scheduler": scheduler,
                    "positive": pos_link,
                    "negative": neg_link,
                    "latent_image": latent_link,
                    "denoise": 1.0
                }
            }),
        );
        next_id += 1;
        sampler_id
    };

    let decode_id = next_id.to_string();
    workflow.insert(
        decode_id.clone(),
        json!({
            "class_type": "VAEDecode",
            "inputs": {
                "samples": [sampled_id.as_str(), 0],
                "vae": [vae_id.as_str(), 0]
            }
        }),
    );
    next_id += 1;

    let (frames_source_id, fps) = if params.video_rife_enabled {
        let settings = crate::templates::rife::RifeSettings::from_params(params);
        let rife_id = next_id.to_string();
        workflow.insert(
            rife_id.clone(),
            settings.node(json!([decode_id.as_str(), 0])),
        );
        next_id += 1;
        (rife_id, settings.output_fps(WAN_FPS))
    } else {
        (decode_id, WAN_FPS)
    };

    let create_video_id = next_id.to_string();
    workflow.insert(
        create_video_id.clone(),
        json!({
            "class_type": "CreateVideo",
            "inputs": {
                "images": [frames_source_id.as_str(), 0],
                "fps": fps
            }
        }),
    );
    next_id += 1;

    let mut save_inputs = serde_json::Map::new();
    save_inputs.insert("video".to_string(), json!([create_video_id.as_str(), 0]));
    save_inputs.insert("filename_prefix".to_string(), json!("mooshie_video"));
    if include_metadata {
        save_inputs.insert(
            "metadata_json".to_string(),
            json!(video_metadata_json(params, seed)),
        );
    }
    let save_id = next_id.to_string();
    workflow.insert(
        save_id,
        json!({
            "class_type": "MooshieSaveVideo",
            "inputs": Value::Object(save_inputs)
        }),
    );

    Value::Object(workflow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comfyui::types::LoraParam;

    fn wan_params(mode: &str) -> GenerationParams {
        let mut v = json!({
            "mode": "video",
            "positive_prompt": "a golden retriever running along a sunny beach",
            "negative_prompt": "blurry, static",
            "checkpoint": "",
            "loras": [],
            "sampler_name": "euler",
            "scheduler": "simple",
            "steps": 20,
            "cfg": 3.5,
            "seed": "42",
            "width": 0,
            "height": 0,
            "batch_size": 1,
            "denoise": 1.0,
            "upscale_enabled": false,
            "upscale_method": "latent",
            "upscale_scale": 1.0,
            "upscale_denoise": 0.5,
            "upscale_steps": 10,
            "upscale_tile_size": 1024,
            "upscale_tiling": false,
            "video_engine": "wan22",
            "video_wan_mode": mode,
            "video_wan_dual_expert": mode != "ti2v_5b",
            "video_duration_seconds": 5.0,
            "video_megapixels": 0.4,
            "video_aspect_ratio": "16:9",
            "video_diffusion_model": if mode == "ti2v_5b" {
                "wan2.2_ti2v_5B_fp16.safetensors"
            } else if mode == "i2v" {
                "wan2.2_i2v_high_noise_14B_fp8_scaled.safetensors"
            } else {
                "wan2.2_t2v_high_noise_14B_fp8_scaled.safetensors"
            },
            "video_low_noise_model": if mode == "i2v" {
                Some("wan2.2_i2v_low_noise_14B_fp8_scaled.safetensors")
            } else if mode == "t2v" {
                Some("wan2.2_t2v_low_noise_14B_fp8_scaled.safetensors")
            } else {
                None
            },
            "video_clip_model": "umt5_xxl_fp8_e4m3fn_scaled.safetensors",
            "video_vae_model": if mode == "ti2v_5b" {
                "wan2.2_vae.safetensors"
            } else {
                "wan_2.1_vae.safetensors"
            }
        });
        if mode == "i2v" {
            v["video_first_frame"] = json!("start.png");
        }
        serde_json::from_value(v).expect("valid wan test params")
    }

    fn nodes_of_type<'a>(wf: &'a Value, class_type: &str) -> Vec<&'a Value> {
        wf.as_object()
            .unwrap()
            .values()
            .filter(|n| n["class_type"] == class_type)
            .collect()
    }

    #[test]
    fn wan_frame_count_snaps_to_4k_plus_1_at_16_fps() {
        assert_eq!(compute_wan_frame_length(5.0), 81);
        assert_eq!(compute_wan_frame_length(3.0), 49);
        for s in [1.0, 2.5, 4.0, 5.0, 8.0] {
            let f = compute_wan_frame_length(s);
            assert_eq!((f - 1) % 4, 0, "frames {f} must satisfy 4k+1");
        }
    }

    #[test]
    fn dual_expert_t2v_builds_two_passes_and_separate_lora_stacks() {
        let mut p = wan_params("t2v");
        p.steps = 4;
        p.video_loras = vec![LoraParam {
            name: "wan2.2_t2v_lightx2v_4steps_lora_v1.1_high_noise.safetensors".into(),
            strength_model: 1.0,
            strength_clip: 0.0,
        }];
        p.video_low_noise_loras = vec![LoraParam {
            name: "wan2.2_t2v_lightx2v_4steps_lora_v1.1_low_noise.safetensors".into(),
            strength_model: 1.0,
            strength_clip: 0.0,
        }];

        let wf = build(&p, 777, true);
        assert_eq!(nodes_of_type(&wf, "UNETLoader").len(), 2);
        assert_eq!(nodes_of_type(&wf, "LoraLoaderModelOnly").len(), 2);
        assert_eq!(nodes_of_type(&wf, "ModelSamplingSD3").len(), 2);
        assert_eq!(nodes_of_type(&wf, "EmptyHunyuanLatentVideo").len(), 1);
        assert_eq!(nodes_of_type(&wf, "KSamplerAdvanced").len(), 2);
        assert_eq!(nodes_of_type(&wf, "KSampler").len(), 0);

        let clip = nodes_of_type(&wf, "CLIPLoader")[0];
        assert_eq!(clip["inputs"]["type"], json!("wan"));

        let samplers = nodes_of_type(&wf, "KSamplerAdvanced");
        let pass1 = samplers
            .iter()
            .find(|n| n["inputs"]["add_noise"] == "enable")
            .unwrap();
        let pass2 = samplers
            .iter()
            .find(|n| n["inputs"]["add_noise"] == "disable")
            .unwrap();
        assert_eq!(pass1["inputs"]["start_at_step"], json!(0));
        assert_eq!(pass1["inputs"]["end_at_step"], json!(2));
        assert_eq!(
            pass1["inputs"]["return_with_leftover_noise"],
            json!("enable")
        );
        assert_eq!(pass2["inputs"]["start_at_step"], json!(2));
        assert_eq!(pass2["inputs"]["end_at_step"], json!(4));
        assert_eq!(
            pass2["inputs"]["return_with_leftover_noise"],
            json!("disable")
        );

        let create = nodes_of_type(&wf, "CreateVideo")[0];
        assert_eq!(create["inputs"]["fps"], json!(16.0));
        let save = nodes_of_type(&wf, "MooshieSaveVideo")[0];
        assert!(save["inputs"].get("metadata_json").is_some());
    }

    #[test]
    fn i2v_uses_wan_image_to_video_or_first_last_frame_node() {
        let p = wan_params("i2v");
        let wf = build(&p, 42, false);
        assert_eq!(nodes_of_type(&wf, "WanImageToVideo").len(), 1);
        assert_eq!(nodes_of_type(&wf, "WanFirstLastFrameToVideo").len(), 0);

        let mut flf = wan_params("i2v");
        flf.video_last_frame = Some("end.png".into());
        let wf_flf = build(&flf, 42, false);
        assert_eq!(nodes_of_type(&wf_flf, "WanFirstLastFrameToVideo").len(), 1);
    }

    #[test]
    fn ti2v_5b_uses_single_expert_and_wan22_latent_with_32px_grid() {
        let p_t2v = wan_params("ti2v_5b");
        let wf_t2v = build(&p_t2v, 11, false);
        assert_eq!(nodes_of_type(&wf_t2v, "UNETLoader").len(), 1);
        assert_eq!(nodes_of_type(&wf_t2v, "KSampler").len(), 1);
        assert_eq!(nodes_of_type(&wf_t2v, "KSamplerAdvanced").len(), 0);
        let lat = nodes_of_type(&wf_t2v, "Wan22ImageToVideoLatent")[0];
        assert!(lat["inputs"].get("start_image").is_none());
        let w = lat["inputs"]["width"].as_u64().unwrap();
        let h = lat["inputs"]["height"].as_u64().unwrap();
        assert_eq!(w % 32, 0);
        assert_eq!(h % 32, 0);

        let mut p_i2v = wan_params("ti2v_5b");
        p_i2v.video_first_frame = Some("frame0.png".into());
        let wf_i2v = build(&p_i2v, 11, false);
        let lat_i2v = nodes_of_type(&wf_i2v, "Wan22ImageToVideoLatent")[0];
        assert!(lat_i2v["inputs"].get("start_image").is_some());
    }

    #[test]
    fn single_expert_14b_uses_ksampler_when_dual_expert_disabled() {
        let mut p = wan_params("t2v");
        p.video_wan_dual_expert = false;
        p.video_low_noise_model = None;
        let wf = build(&p, 9, false);
        assert_eq!(nodes_of_type(&wf, "UNETLoader").len(), 1);
        assert_eq!(nodes_of_type(&wf, "KSampler").len(), 1);
        assert_eq!(nodes_of_type(&wf, "KSamplerAdvanced").len(), 0);
    }

    #[test]
    fn validate_generation_params_and_build_workflow_dispatch_wan22() {
        let mut p = wan_params("t2v");
        assert!(crate::templates::validate_generation_params(&p).is_ok());

        let wf = crate::templates::build_workflow(&p, 9, false);
        assert_eq!(nodes_of_type(&wf, "EmptyHunyuanLatentVideo").len(), 1);

        p.video_low_noise_model = None;
        assert!(crate::templates::validate_generation_params(&p).is_err());

        let mut p_i2v = wan_params("i2v");
        assert!(crate::templates::validate_generation_params(&p_i2v).is_ok());
        p_i2v.video_first_frame = None;
        assert!(crate::templates::validate_generation_params(&p_i2v).is_err());

        let p_5b = wan_params("ti2v_5b");
        assert!(crate::templates::validate_generation_params(&p_5b).is_ok());

        let mut sparse_p = wan_params("t2v");
        sparse_p.sparse_attention = "spark-attn".into();
        sparse_p.sparse_attention_keep_percent = 25.0;
        let wf_sparse = build(&sparse_p, 9, false);
        assert_eq!(nodes_of_type(&wf_sparse, "BlockSparseAttention").len(), 2);

        // Context Windows wiring on Wan 2.2
        let mut ctx_p = wan_params("i2v");
        ctx_p.video_context_windows = true;
        ctx_p.video_context_length = Some(80);
        ctx_p.video_context_overlap = Some(28);
        let wf_ctx = build(&ctx_p, 11, false);
        let ctx_nodes = nodes_of_type(&wf_ctx, "WanContextWindowsManual");
        assert_eq!(ctx_nodes.len(), 2);
        assert_eq!(ctx_nodes[0]["inputs"]["context_length"], 81);
        assert_eq!(ctx_nodes[0]["inputs"]["context_overlap"], 28);
        assert_eq!(
            ctx_nodes[0]["inputs"]["context_schedule"],
            "uniform_standard"
        );
        assert_eq!(ctx_nodes[0]["inputs"]["fuse_method"], "pyramid");
        assert_eq!(ctx_nodes[0]["inputs"]["freenoise"], true);
        assert_eq!(ctx_nodes[0]["inputs"]["retain_first_frame"], true);
        assert_eq!(ctx_nodes[0]["inputs"]["split_conds_to_windows"], false);
        assert_eq!(snap_wan_context_length(None), 81);
        assert_eq!(snap_wan_context_overlap(None, 81), 30);

        // Wan 2.2 S2V validation + single-chunk (<= 77 frames)
        let mut s2v = wan_params("s2v");
        s2v.video_diffusion_model = Some("wan2.2_s2v_14B_fp8_scaled.safetensors".into());
        s2v.video_low_noise_model = None;
        s2v.video_duration_seconds = 3.0; // 49 frames <= 77
        assert!(crate::templates::validate_generation_params(&s2v).is_err());
        s2v.video_audio_input = Some("voice.wav".into());
        assert!(crate::templates::validate_generation_params(&s2v).is_err());
        s2v.video_audio_encoder = Some("wav2vec2_large_english_fp16.safetensors".into());
        assert!(crate::templates::validate_generation_params(&s2v).is_ok());
        assert!(!is_dual_expert(&s2v));

        let wf_s2v_single = build(&s2v, 55, false);
        assert_eq!(nodes_of_type(&wf_s2v_single, "LoadAudio").len(), 1);
        assert_eq!(nodes_of_type(&wf_s2v_single, "AudioEncoderLoader").len(), 1);
        assert_eq!(nodes_of_type(&wf_s2v_single, "AudioEncoderEncode").len(), 1);
        assert_eq!(
            nodes_of_type(&wf_s2v_single, "WanSoundImageToVideo").len(),
            1
        );
        assert_eq!(
            nodes_of_type(&wf_s2v_single, "WanSoundImageToVideoExtend").len(),
            0
        );
        assert_eq!(nodes_of_type(&wf_s2v_single, "LatentCut").len(), 1);
        assert_eq!(nodes_of_type(&wf_s2v_single, "LatentConcat").len(), 1);
        assert_eq!(nodes_of_type(&wf_s2v_single, "ImageFromBatch").len(), 1);
        assert_eq!(
            nodes_of_type(&wf_s2v_single, "ModelSamplingSD3")[0]["inputs"]["shift"],
            8.0
        );
        assert_eq!(
            nodes_of_type(&wf_s2v_single, "ImageFromBatch")[0]["inputs"]["batch_index"],
            4
        );
        assert!(nodes_of_type(&wf_s2v_single, "CreateVideo")[0]["inputs"]
            .get("audio")
            .is_some());

        // Wan 2.2 S2V multi-chunk (> 77 frames, e.g. 10s = 161 frames -> 1 base + 2 extend)
        s2v.video_duration_seconds = 10.0;
        s2v.video_first_frame = Some("portrait.png".into());
        let wf_s2v_multi = build(&s2v, 55, true);
        assert_eq!(nodes_of_type(&wf_s2v_multi, "LoadImage").len(), 1);
        assert_eq!(
            nodes_of_type(&wf_s2v_multi, "WanSoundImageToVideo").len(),
            1
        );
        assert_eq!(
            nodes_of_type(&wf_s2v_multi, "WanSoundImageToVideoExtend").len(),
            2
        );
        assert_eq!(nodes_of_type(&wf_s2v_multi, "KSampler").len(), 3);
        // 2 chunk concats + 1 VAE overbake fix concat
        assert_eq!(nodes_of_type(&wf_s2v_multi, "LatentConcat").len(), 3);
        assert_eq!(nodes_of_type(&wf_s2v_multi, "MooshieSaveVideo").len(), 1);
    }
}
