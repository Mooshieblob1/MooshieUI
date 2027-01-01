//! Local LTX-2.5 video + audio workflow builder (ComfyUI v0.46.2 core nodes).
//!
//! Emits a complete graph ending in `MooshieSaveVideo`:
//! `UNETLoader`/`UnetLoaderGGUF` + `CLIPLoader(type="ltxv")` + `VAELoader`
//! (video + audio) -> `CLIPTextEncode` -> `LTXVConditioning(frame_rate=24)` ->
//! `EmptyLTXVLatentVideo` (+ optional `LTXVImgToVideoInplace` or `LTXVAddGuide`)
//! + `LTXVEmptyLatentAudio` -> `LTXVConcatAVLatent` -> `SamplerCustomAdvanced`
//! with `LTXVDualCFGGuider` & `ManualSigmas` -> `LTXVSeparateAVLatent` -> optional
//! Stage 2 (`LatentUpscaleModelLoader` -> `LTXVLatentUpsampler` -> refine pass)
//! -> `VAEDecodeTiled` + `LTXVAudioVAEDecode` -> optional RIFE -> `CreateVideo`
//! -> `MooshieSaveVideo`.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::comfyui::types::GenerationParams;

use super::video::{
    active_loras, append_lora_chain, compute_video_dimensions, format_loras_metadata,
    load_clip_node, load_unet_node, video_metadata_json,
};

pub const LTX_FPS: f64 = 24.0;
pub const LTX_STAGE1_SIGMAS: &str =
    "1.0, 0.99375, 0.9875, 0.98125, 0.975, 0.909375, 0.725, 0.421875, 0.0";
pub const LTX_STAGE2_SIGMAS: &str = "0.85, 0.7250, 0.4219, 0.0";

/// LTX-2.5 emits 24 fps on the 8k+1 frame grid (e.g., 97 frames for 4s, 121 for 5s).
pub fn compute_ltx_frame_length(seconds: f64) -> u32 {
    let base = (seconds * LTX_FPS).round().max(1.0) as u32;
    base.saturating_sub(1).div_ceil(8).max(1) * 8 + 1
}

/// Snap LTX-2.5 context window length onto ComfyUI's `8n + 1 >= 17` grid (default 145).
pub fn snap_ltx_context_length(raw: Option<u32>) -> u32 {
    let v = raw.unwrap_or(145).max(17);
    let n = ((v - 1 + 4) / 8).max(2);
    n * 8 + 1
}

/// Snap LTX-2.5 context window overlap onto ComfyUI's multiple-of-8 grid (default 40).
pub fn snap_ltx_context_overlap(raw: Option<u32>, context_length: u32) -> u32 {
    let v = raw.unwrap_or(40);
    let snapped = ((v + 4) / 8) * 8;
    let max_overlap = context_length.saturating_sub(9) & !7;
    snapped.min(max_overlap)
}

/// Target dimensions snapped to multiples of 64 so Stage 1 half-resolution
/// (`width / 2`, `height / 2`) always lands on `EmptyLTXVLatentVideo`'s 32-px grid.
pub fn compute_ltx_dimensions(aspect_ratio: &str, megapixels: f64) -> (u32, u32) {
    compute_video_dimensions(aspect_ratio, megapixels, 64)
}

fn two_stage_upscaler(params: &GenerationParams) -> Option<&str> {
    if !params.video_two_stage_upscale {
        return None;
    }
    params
        .video_latent_upscaler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn ltx_sampler_name(params: &GenerationParams) -> &str {
    params
        .video_sampler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("euler_ancestral")
}

fn dual_cfg_scales(params: &GenerationParams) -> (f64, f64) {
    let video_cfg = if params.cfg.is_finite() && params.cfg > 0.0 {
        params.cfg
    } else {
        1.0
    };
    let audio_cfg = if video_cfg <= 1.05 { 1.0 } else { 7.0 };
    (video_cfg, audio_cfg)
}

pub(crate) fn metadata_params(params: &GenerationParams, seed: i64) -> HashMap<String, String> {
    let (width, height) =
        compute_ltx_dimensions(&params.video_aspect_ratio, params.video_megapixels);
    let upscaler = two_stage_upscaler(params);
    let steps = if upscaler.is_some() { 11 } else { 8 };
    let fps = if params.video_rife_enabled {
        crate::templates::rife::RifeSettings::from_params(params).output_fps(LTX_FPS)
    } else {
        LTX_FPS
    };
    let loras = active_loras(&params.video_loras);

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
    put("cfg", dual_cfg_scales(params).0.to_string());
    put("mode", "video".to_string());
    put("size", format!("{width}x{height}"));
    put("sampler", ltx_sampler_name(params).to_string());
    put("scheduler", "manual".to_string());
    put("loras", format_loras_metadata(&loras));
    put("mooshie_video_engine", "ltx25".to_string());
    put("mooshie_video_fps", format!("{fps}"));
    put(
        "mooshie_video_duration_seconds",
        params.video_duration_seconds.to_string(),
    );
    put(
        "mooshie_video_two_stage_upscale",
        upscaler.is_some().to_string(),
    );
    if let Some(name) = upscaler {
        put("mooshie_video_latent_upscaler", name.to_string());
    }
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
    for (label, file) in [
        ("a diffusion model", params.video_diffusion_model.as_deref()),
        ("a text encoder", params.video_clip_model.as_deref()),
        ("a video VAE", params.video_vae_model.as_deref()),
        ("an audio VAE", params.video_audio_vae_model.as_deref()),
    ] {
        if file.map(str::trim).unwrap_or("").is_empty() {
            return Err(format!(
                "LTX-2.5 generation requires {} — select or download the LTX-2.5 model files first.",
                label
            ));
        }
    }
    let diffusion = params
        .video_diffusion_model
        .as_deref()
        .map(str::trim)
        .unwrap_or("");
    if crate::architectures::family_from_text(diffusion).is_some() {
        return Err(format!(
            "\"{}\" is an image model, not an LTX-2.5 video model. Pick an LTX-2.5 diffusion model in Video settings.",
            diffusion
        ));
    }
    if !(1.0..=15.0).contains(&params.video_duration_seconds) {
        return Err(format!(
            "Video duration must be between 1 and 15 seconds (got {}).",
            params.video_duration_seconds
        ));
    }
    Ok(())
}

fn insert_preprocessed_keyframe(
    workflow: &mut serde_json::Map<String, Value>,
    next_id: &mut u32,
    filename: &str,
    width: u32,
    height: u32,
) -> String {
    let load_id = next_id.to_string();
    workflow.insert(
        load_id.clone(),
        json!({
            "class_type": "LoadImage",
            "inputs": { "image": filename }
        }),
    );
    *next_id += 1;

    let scale_id = next_id.to_string();
    workflow.insert(
        scale_id.clone(),
        json!({
            "class_type": "ImageScale",
            "inputs": {
                "image": [load_id.as_str(), 0],
                "upscale_method": "lanczos",
                "width": width,
                "height": height,
                "crop": "center"
            }
        }),
    );
    *next_id += 1;

    let prep_id = next_id.to_string();
    workflow.insert(
        prep_id.clone(),
        json!({
            "class_type": "LTXVPreprocess",
            "inputs": {
                "image": [scale_id.as_str(), 0],
                "img_compression": 18
            }
        }),
    );
    *next_id += 1;

    prep_id
}

pub fn build(params: &GenerationParams, seed: i64, include_metadata: bool) -> Value {
    let (target_w, target_h) =
        compute_ltx_dimensions(&params.video_aspect_ratio, params.video_megapixels);
    let upscaler_name = two_stage_upscaler(params);
    let (stage1_w, stage1_h) = if upscaler_name.is_some() {
        (target_w / 2, target_h / 2)
    } else {
        (target_w, target_h)
    };
    let frames = compute_ltx_frame_length(params.video_duration_seconds);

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

    let unet_name = params.video_diffusion_model.as_deref().unwrap_or("");
    let unet_id = next_id.to_string();
    workflow.insert(unet_id.clone(), load_unet_node(unet_name));
    next_id += 1;

    let active = active_loras(&params.video_loras);
    let model_id = append_lora_chain(&mut workflow, &mut next_id, unet_id, &active);
    let (model_id, _) = super::append_sparse_attention_node(
        &mut workflow,
        &mut next_id,
        (model_id, 0),
        params,
        true,
        false,
    );
    let (model_id, _) =
        super::append_easycache_node(&mut workflow, &mut next_id, (model_id, 0), params);
    let (model_id, _) =
        super::append_torch_compile_node(&mut workflow, &mut next_id, (model_id, 0), params);
    let model_id = if params.video_context_windows {
        let ctx_len = snap_ltx_context_length(params.video_context_length);
        let ctx_overlap = snap_ltx_context_overlap(params.video_context_overlap, ctx_len);
        let ctx_id = next_id.to_string();
        workflow.insert(
            ctx_id.clone(),
            json!({
                "class_type": "LTXVContextWindows",
                "inputs": {
                    "model": [model_id.as_str(), 0],
                    "context_length": ctx_len,
                    "context_overlap": ctx_overlap,
                    "context_schedule": "uniform_standard",
                    "context_stride": 1,
                    "closed_loop": false,
                    "fuse_method": "pyramid",
                    "freenoise": true,
                    "retain_first_frame": first_frame.is_some(),
                    "split_conds_to_windows": false
                }
            }),
        );
        next_id += 1;
        ctx_id
    } else {
        model_id
    };

    let clip_name = params.video_clip_model.as_deref().unwrap_or("");
    let clip_id = next_id.to_string();
    workflow.insert(clip_id.clone(), load_clip_node(clip_name, "ltxv"));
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

    let audio_vae_id = next_id.to_string();
    workflow.insert(
        audio_vae_id.clone(),
        json!({
            "class_type": "VAELoader",
            "inputs": { "vae_name": params.video_audio_vae_model.as_deref().unwrap_or("") }
        }),
    );
    next_id += 1;

    let pos_encode_id = next_id.to_string();
    workflow.insert(
        pos_encode_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_id.as_str(), 0],
                "text": params.positive_prompt
            }
        }),
    );
    next_id += 1;

    let neg_encode_id = next_id.to_string();
    workflow.insert(
        neg_encode_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_id.as_str(), 0],
                "text": params.negative_prompt
            }
        }),
    );
    next_id += 1;

    let cond_id = next_id.to_string();
    workflow.insert(
        cond_id.clone(),
        json!({
            "class_type": "LTXVConditioning",
            "inputs": {
                "positive": [pos_encode_id.as_str(), 0],
                "negative": [neg_encode_id.as_str(), 0],
                "frame_rate": LTX_FPS
            }
        }),
    );
    next_id += 1;

    let empty_video_id = next_id.to_string();
    workflow.insert(
        empty_video_id.clone(),
        json!({
            "class_type": "EmptyLTXVLatentVideo",
            "inputs": {
                "width": stage1_w,
                "height": stage1_h,
                "length": frames,
                "batch_size": 1
            }
        }),
    );
    next_id += 1;

    let mut pos_link = json!([cond_id.as_str(), 0]);
    let mut neg_link = json!([cond_id.as_str(), 1]);
    let mut video_latent_link = json!([empty_video_id.as_str(), 0]);
    let mut first_prep_id: Option<String> = None;
    let mut used_guides = false;

    if let Some(end_img) = last_frame {
        // When an end keyframe is present, append keyframes via `LTXVAddGuide`
        // (and strip them cleanly with `LTXVCropGuides` after Stage 1).
        used_guides = true;
        if let Some(start_img) = first_frame {
            let prep_start = insert_preprocessed_keyframe(
                &mut workflow,
                &mut next_id,
                start_img,
                stage1_w,
                stage1_h,
            );
            first_prep_id = Some(prep_start.clone());
            let g_start_id = next_id.to_string();
            workflow.insert(
                g_start_id.clone(),
                json!({
                    "class_type": "LTXVAddGuide",
                    "inputs": {
                        "positive": pos_link,
                        "negative": neg_link,
                        "vae": [vae_id.as_str(), 0],
                        "latent": video_latent_link,
                        "image": [prep_start.as_str(), 0],
                        "frame_idx": 0,
                        "strength": 0.7
                    }
                }),
            );
            next_id += 1;
            pos_link = json!([g_start_id.as_str(), 0]);
            neg_link = json!([g_start_id.as_str(), 1]);
            video_latent_link = json!([g_start_id.as_str(), 2]);
        }

        let prep_end =
            insert_preprocessed_keyframe(&mut workflow, &mut next_id, end_img, stage1_w, stage1_h);
        let g_end_id = next_id.to_string();
        workflow.insert(
            g_end_id.clone(),
            json!({
                "class_type": "LTXVAddGuide",
                "inputs": {
                    "positive": pos_link,
                    "negative": neg_link,
                    "vae": [vae_id.as_str(), 0],
                    "latent": video_latent_link,
                    "image": [prep_end.as_str(), 0],
                    "frame_idx": -1,
                    "strength": 0.7
                }
            }),
        );
        next_id += 1;
        pos_link = json!([g_end_id.as_str(), 0]);
        neg_link = json!([g_end_id.as_str(), 1]);
        video_latent_link = json!([g_end_id.as_str(), 2]);
    } else if let Some(start_img) = first_frame {
        let prep_start = insert_preprocessed_keyframe(
            &mut workflow,
            &mut next_id,
            start_img,
            target_w,
            target_h,
        );
        first_prep_id = Some(prep_start.clone());
        let i2v_id = next_id.to_string();
        workflow.insert(
            i2v_id.clone(),
            json!({
                "class_type": "LTXVImgToVideoInplace",
                "inputs": {
                    "vae": [vae_id.as_str(), 0],
                    "image": [prep_start.as_str(), 0],
                    "latent": video_latent_link,
                    "strength": 0.7,
                    "bypass": false
                }
            }),
        );
        next_id += 1;
        video_latent_link = json!([i2v_id.as_str(), 0]);
    }

    let empty_audio_id = next_id.to_string();
    workflow.insert(
        empty_audio_id.clone(),
        json!({
            "class_type": "LTXVEmptyLatentAudio",
            "inputs": {
                "frames_number": frames,
                "frame_rate": LTX_FPS,
                "batch_size": 1,
                "audio_vae": [audio_vae_id.as_str(), 0]
            }
        }),
    );
    next_id += 1;

    let concat1_id = next_id.to_string();
    workflow.insert(
        concat1_id.clone(),
        json!({
            "class_type": "LTXVConcatAVLatent",
            "inputs": {
                "video_latent": video_latent_link,
                "audio_latent": [empty_audio_id.as_str(), 0]
            }
        }),
    );
    next_id += 1;

    let (video_cfg, audio_cfg) = dual_cfg_scales(params);
    let guider1_id = next_id.to_string();
    workflow.insert(
        guider1_id.clone(),
        json!({
            "class_type": "LTXVDualCFGGuider",
            "inputs": {
                "model": [model_id.as_str(), 0],
                "positive": pos_link.clone(),
                "negative": neg_link.clone(),
                "video_cfg": video_cfg,
                "audio_cfg": audio_cfg
            }
        }),
    );
    next_id += 1;

    let sampler_name = ltx_sampler_name(params);
    let sampler_select1_id = next_id.to_string();
    workflow.insert(
        sampler_select1_id.clone(),
        json!({
            "class_type": "KSamplerSelect",
            "inputs": { "sampler_name": sampler_name }
        }),
    );
    next_id += 1;

    let sigmas1_id = next_id.to_string();
    workflow.insert(
        sigmas1_id.clone(),
        json!({
            "class_type": "ManualSigmas",
            "inputs": { "sigmas": LTX_STAGE1_SIGMAS }
        }),
    );
    next_id += 1;

    let noise1_id = next_id.to_string();
    workflow.insert(
        noise1_id.clone(),
        json!({
            "class_type": "RandomNoise",
            "inputs": { "noise_seed": seed }
        }),
    );
    next_id += 1;

    let sampler1_id = next_id.to_string();
    workflow.insert(
        sampler1_id.clone(),
        json!({
            "class_type": "SamplerCustomAdvanced",
            "inputs": {
                "noise": [noise1_id.as_str(), 0],
                "guider": [guider1_id.as_str(), 0],
                "sampler": [sampler_select1_id.as_str(), 0],
                "sigmas": [sigmas1_id.as_str(), 0],
                "latent_image": [concat1_id.as_str(), 0]
            }
        }),
    );
    next_id += 1;

    let sep1_id = next_id.to_string();
    workflow.insert(
        sep1_id.clone(),
        json!({
            "class_type": "LTXVSeparateAVLatent",
            "inputs": { "av_latent": [sampler1_id.as_str(), 0] }
        }),
    );
    next_id += 1;

    let mut stage1_video_link = json!([sep1_id.as_str(), 0]);
    let mut stage_pos_link = pos_link;
    let mut stage_neg_link = neg_link;

    if used_guides {
        let crop_id = next_id.to_string();
        workflow.insert(
            crop_id.clone(),
            json!({
                "class_type": "LTXVCropGuides",
                "inputs": {
                    "positive": stage_pos_link,
                    "negative": stage_neg_link,
                    "latent": stage1_video_link
                }
            }),
        );
        next_id += 1;
        stage_pos_link = json!([crop_id.as_str(), 0]);
        stage_neg_link = json!([crop_id.as_str(), 1]);
        stage1_video_link = json!([crop_id.as_str(), 2]);
    }

    let (final_video_link, final_audio_link) = if let Some(upscaler) = upscaler_name {
        let upscaler_loader_id = next_id.to_string();
        workflow.insert(
            upscaler_loader_id.clone(),
            json!({
                "class_type": "LatentUpscaleModelLoader",
                "inputs": { "model_name": upscaler }
            }),
        );
        next_id += 1;

        let upsample_id = next_id.to_string();
        workflow.insert(
            upsample_id.clone(),
            json!({
                "class_type": "LTXVLatentUpsampler",
                "inputs": {
                    "samples": stage1_video_link,
                    "upscale_model": [upscaler_loader_id.as_str(), 0],
                    "vae": [vae_id.as_str(), 0]
                }
            }),
        );
        next_id += 1;

        let stage2_video_link = if !used_guides {
            if let Some(ref prep_id) = first_prep_id {
                let i2v2_id = next_id.to_string();
                workflow.insert(
                    i2v2_id.clone(),
                    json!({
                        "class_type": "LTXVImgToVideoInplace",
                        "inputs": {
                            "vae": [vae_id.as_str(), 0],
                            "image": [prep_id.as_str(), 0],
                            "latent": [upsample_id.as_str(), 0],
                            "strength": 1.0,
                            "bypass": false
                        }
                    }),
                );
                next_id += 1;
                json!([i2v2_id.as_str(), 0])
            } else {
                json!([upsample_id.as_str(), 0])
            }
        } else {
            json!([upsample_id.as_str(), 0])
        };

        let concat2_id = next_id.to_string();
        workflow.insert(
            concat2_id.clone(),
            json!({
                "class_type": "LTXVConcatAVLatent",
                "inputs": {
                    "video_latent": stage2_video_link,
                    "audio_latent": [sep1_id.as_str(), 1]
                }
            }),
        );
        next_id += 1;

        let guider2_id = next_id.to_string();
        workflow.insert(
            guider2_id.clone(),
            json!({
                "class_type": "LTXVDualCFGGuider",
                "inputs": {
                    "model": [model_id.as_str(), 0],
                    "positive": stage_pos_link,
                    "negative": stage_neg_link,
                    "video_cfg": video_cfg,
                    "audio_cfg": audio_cfg
                }
            }),
        );
        next_id += 1;

        let sampler_select2_id = next_id.to_string();
        workflow.insert(
            sampler_select2_id.clone(),
            json!({
                "class_type": "KSamplerSelect",
                "inputs": { "sampler_name": sampler_name }
            }),
        );
        next_id += 1;

        let sigmas2_id = next_id.to_string();
        workflow.insert(
            sigmas2_id.clone(),
            json!({
                "class_type": "ManualSigmas",
                "inputs": { "sigmas": LTX_STAGE2_SIGMAS }
            }),
        );
        next_id += 1;

        let noise2_id = next_id.to_string();
        workflow.insert(
            noise2_id.clone(),
            json!({
                "class_type": "RandomNoise",
                "inputs": { "noise_seed": seed }
            }),
        );
        next_id += 1;

        let sampler2_id = next_id.to_string();
        workflow.insert(
            sampler2_id.clone(),
            json!({
                "class_type": "SamplerCustomAdvanced",
                "inputs": {
                    "noise": [noise2_id.as_str(), 0],
                    "guider": [guider2_id.as_str(), 0],
                    "sampler": [sampler_select2_id.as_str(), 0],
                    "sigmas": [sigmas2_id.as_str(), 0],
                    "latent_image": [concat2_id.as_str(), 0]
                }
            }),
        );
        next_id += 1;

        let sep2_id = next_id.to_string();
        workflow.insert(
            sep2_id.clone(),
            json!({
                "class_type": "LTXVSeparateAVLatent",
                "inputs": { "av_latent": [sampler2_id.as_str(), 0] }
            }),
        );
        next_id += 1;

        (json!([sep2_id.as_str(), 0]), json!([sep2_id.as_str(), 1]))
    } else {
        (stage1_video_link, json!([sep1_id.as_str(), 1]))
    };

    let decode_id = next_id.to_string();
    workflow.insert(
        decode_id.clone(),
        json!({
            "class_type": "VAEDecodeTiled",
            "inputs": {
                "samples": final_video_link,
                "vae": [vae_id.as_str(), 0],
                "tile_size": 512,
                "overlap": 64,
                "temporal_size": 64,
                "temporal_overlap": 8
            }
        }),
    );
    next_id += 1;

    let audio_decode_id = next_id.to_string();
    workflow.insert(
        audio_decode_id.clone(),
        json!({
            "class_type": "LTXVAudioVAEDecode",
            "inputs": {
                "samples": final_audio_link,
                "audio_vae": [audio_vae_id.as_str(), 0]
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
        (rife_id, settings.output_fps(LTX_FPS))
    } else {
        (decode_id, LTX_FPS)
    };

    let create_video_id = next_id.to_string();
    workflow.insert(
        create_video_id.clone(),
        json!({
            "class_type": "CreateVideo",
            "inputs": {
                "images": [frames_source_id.as_str(), 0],
                "audio": [audio_decode_id.as_str(), 0],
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

    fn ltx_params() -> GenerationParams {
        serde_json::from_value(json!({
            "mode": "video",
            "positive_prompt": "waves crashing at sunrise with seagull calls",
            "negative_prompt": "blurry, watermark",
            "checkpoint": "",
            "loras": [],
            "sampler_name": "euler",
            "scheduler": "normal",
            "steps": 20,
            "cfg": 1.0,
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
            "video_engine": "ltx25",
            "video_duration_seconds": 4.0,
            "video_megapixels": 0.5,
            "video_aspect_ratio": "16:9",
            "video_diffusion_model": "ltx-2.5-22b-distilled-transformer-comfy-int8-convrot.safetensors",
            "video_clip_model": "gemma4-12b-with-proj-ltx-2.5-comfy-int8-convrot.safetensors",
            "video_vae_model": "ltx-2.5-video-vae-bf16.safetensors",
            "video_audio_vae_model": "ltx-2.5-audio-vae-bf16.safetensors",
            "video_latent_upscaler": "ltx-2.5-latent-spatial-upscaler-x2-bf16-1.0.safetensors",
            "video_two_stage_upscale": true
        }))
        .expect("valid ltx test params")
    }

    fn nodes_of_type<'a>(wf: &'a Value, class_type: &str) -> Vec<&'a Value> {
        wf.as_object()
            .unwrap()
            .values()
            .filter(|n| n["class_type"] == class_type)
            .collect()
    }

    #[test]
    fn ltx_frame_count_snaps_to_8k_plus_1_grid() {
        assert_eq!(compute_ltx_frame_length(4.0), 97);
        assert_eq!(compute_ltx_frame_length(5.0), 121);
        assert_eq!(compute_ltx_frame_length(1.0), 25);
        for s in [1.0, 2.5, 3.0, 4.0, 5.0, 8.0, 10.0] {
            let f = compute_ltx_frame_length(s);
            assert_eq!((f - 1) % 8, 0, "frames {f} for {s}s must be 8k+1");
        }
    }

    #[test]
    fn ltx_dimensions_snap_to_64_so_stage1_half_is_divisible_by_32() {
        for (ar, mp) in [("16:9", 0.5), ("9:16", 0.7), ("1:1", 0.4), ("21:9", 0.9)] {
            let (w, h) = compute_ltx_dimensions(ar, mp);
            assert_eq!(w % 64, 0, "{ar} width {w} must be multiple of 64");
            assert_eq!(h % 64, 0, "{ar} height {h} must be multiple of 64");
            assert_eq!((w / 2) % 32, 0);
            assert_eq!((h / 2) % 32, 0);
        }
    }

    #[test]
    fn two_stage_t2v_builds_stage1_half_res_and_stage2_latent_upscaler() {
        let p = ltx_params();
        let (target_w, target_h) =
            compute_ltx_dimensions(&p.video_aspect_ratio, p.video_megapixels);
        let wf = build(&p, 123, true);

        let empty = nodes_of_type(&wf, "EmptyLTXVLatentVideo")[0];
        assert_eq!(empty["inputs"]["width"], json!(target_w / 2));
        assert_eq!(empty["inputs"]["height"], json!(target_h / 2));
        assert_eq!(empty["inputs"]["length"], json!(97));

        let clip = nodes_of_type(&wf, "CLIPLoader")[0];
        assert_eq!(clip["inputs"]["type"], json!("ltxv"));

        let audio_latent = nodes_of_type(&wf, "LTXVEmptyLatentAudio")[0];
        assert_eq!(audio_latent["inputs"]["frames_number"], json!(97));
        assert_eq!(audio_latent["inputs"]["frame_rate"], json!(24.0));
        assert!(audio_latent["inputs"].get("audio_vae").is_some());

        assert_eq!(nodes_of_type(&wf, "LTXVLatentUpsampler").len(), 1);
        assert_eq!(nodes_of_type(&wf, "LatentUpscaleModelLoader").len(), 1);
        assert_eq!(nodes_of_type(&wf, "SamplerCustomAdvanced").len(), 2);

        let sigmas: Vec<&str> = nodes_of_type(&wf, "ManualSigmas")
            .iter()
            .filter_map(|n| n["inputs"]["sigmas"].as_str())
            .collect();
        assert!(sigmas.contains(&LTX_STAGE1_SIGMAS));
        assert!(sigmas.contains(&LTX_STAGE2_SIGMAS));

        let save = nodes_of_type(&wf, "MooshieSaveVideo")[0];
        assert!(save["inputs"].get("metadata_json").is_some());
    }

    #[test]
    fn single_stage_when_two_stage_disabled_or_upscaler_unset() {
        let mut p = ltx_params();
        p.video_two_stage_upscale = false;
        let (target_w, target_h) =
            compute_ltx_dimensions(&p.video_aspect_ratio, p.video_megapixels);
        let wf = build(&p, 7, false);

        let empty = nodes_of_type(&wf, "EmptyLTXVLatentVideo")[0];
        assert_eq!(empty["inputs"]["width"], json!(target_w));
        assert_eq!(empty["inputs"]["height"], json!(target_h));
        assert_eq!(nodes_of_type(&wf, "LTXVLatentUpsampler").len(), 0);
        assert_eq!(nodes_of_type(&wf, "SamplerCustomAdvanced").len(), 1);

        let save = nodes_of_type(&wf, "MooshieSaveVideo")[0];
        assert!(save["inputs"].get("metadata_json").is_none());

        let mut p2 = ltx_params();
        p2.video_latent_upscaler = None;
        let wf2 = build(&p2, 7, false);
        assert_eq!(nodes_of_type(&wf2, "LTXVLatentUpsampler").len(), 0);
    }

    #[test]
    fn gguf_models_switch_to_gguf_loaders_and_loras_chain() {
        let mut p = ltx_params();
        p.video_diffusion_model = Some("ltx-2.5-22b-distilled-UD-Q4_K_XL.gguf".into());
        p.video_clip_model = Some("gemma4-12b-Q4_K_M.gguf".into());
        p.video_loras = vec![LoraParam {
            name: "camera_push.safetensors".into(),
            strength_model: 0.8,
            strength_clip: 0.0,
        }];
        let wf = build(&p, 99, false);
        assert_eq!(nodes_of_type(&wf, "UnetLoaderGGUF").len(), 1);
        assert_eq!(nodes_of_type(&wf, "CLIPLoaderGGUF").len(), 1);
        assert_eq!(nodes_of_type(&wf, "LoraLoaderModelOnly").len(), 1);
    }

    #[test]
    fn i2v_and_fl2v_keyframes_wire_appropriate_nodes() {
        let mut p_i2v = ltx_params();
        p_i2v.video_first_frame = Some("start.png".into());
        let wf_i2v = build(&p_i2v, 55, false);
        // Once for Stage 1 and once for Stage 2 re-pinning
        assert_eq!(nodes_of_type(&wf_i2v, "LTXVImgToVideoInplace").len(), 2);
        assert_eq!(nodes_of_type(&wf_i2v, "LTXVAddGuide").len(), 0);

        let mut p_fl2v = ltx_params();
        p_fl2v.video_first_frame = Some("start.png".into());
        p_fl2v.video_last_frame = Some("end.png".into());
        let wf_fl2v = build(&p_fl2v, 55, false);
        assert_eq!(nodes_of_type(&wf_fl2v, "LTXVAddGuide").len(), 2);
        assert_eq!(nodes_of_type(&wf_fl2v, "LTXVCropGuides").len(), 1);
    }

    #[test]
    fn validate_generation_params_and_build_workflow_dispatch_ltx25() {
        let p = ltx_params();
        assert!(crate::templates::validate_generation_params(&p).is_ok());

        let wf = crate::templates::build_workflow(&p, 7, false);
        assert_eq!(nodes_of_type(&wf, "LTXVConditioning").len(), 1);

        let mut missing_clip = ltx_params();
        missing_clip.video_clip_model = None;
        assert!(crate::templates::validate_generation_params(&missing_clip).is_err());

        let mut unknown = ltx_params();
        unknown.video_engine = "invalid_engine".into();
        assert!(crate::templates::validate_generation_params(&unknown).is_err());

        let mut sparse_p = ltx_params();
        sparse_p.sparse_attention = "vsa".into();
        sparse_p.sparse_attention_keep_percent = 12.0;
        let wf_sparse = build(&sparse_p, 7, false);
        let sparse = nodes_of_type(&wf_sparse, "BlockSparseAttention");
        assert_eq!(sparse.len(), 1);
        assert_eq!(sparse[0]["inputs"]["selection"], "vsa");
        assert_eq!(sparse[0]["inputs"]["selection.keep_percent"], 12.0);
        assert_eq!(
            sparse[0]["inputs"]["sink_conditioning"],
            "exact_kv_and_rows"
        );

        let mut ctx_p = ltx_params();
        ctx_p.video_context_windows = true;
        ctx_p.video_context_length = Some(140);
        ctx_p.video_context_overlap = Some(37);
        ctx_p.video_first_frame = Some("first.png".into());
        let wf_ctx = build(&ctx_p, 8, false);
        let ctx_nodes = nodes_of_type(&wf_ctx, "LTXVContextWindows");
        assert_eq!(ctx_nodes.len(), 1);
        assert_eq!(ctx_nodes[0]["inputs"]["context_length"], 137);
        assert_eq!(ctx_nodes[0]["inputs"]["context_overlap"], 40);
        assert_eq!(
            ctx_nodes[0]["inputs"]["context_schedule"],
            "uniform_standard"
        );
        assert_eq!(ctx_nodes[0]["inputs"]["context_stride"], 1);
        assert_eq!(ctx_nodes[0]["inputs"]["closed_loop"], false);
        assert_eq!(ctx_nodes[0]["inputs"]["fuse_method"], "pyramid");
        assert_eq!(ctx_nodes[0]["inputs"]["freenoise"], true);
        assert_eq!(ctx_nodes[0]["inputs"]["retain_first_frame"], true);
        assert_eq!(ctx_nodes[0]["inputs"]["split_conds_to_windows"], false);
        assert_eq!(snap_ltx_context_length(None), 145);
        assert_eq!(snap_ltx_context_overlap(None, 145), 40);
    }
}
