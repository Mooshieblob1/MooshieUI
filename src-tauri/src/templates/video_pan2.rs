//! Local PAN 2 / Fast PAN 2 video workflow builder (ComfyUI v0.48.0+ core nodes).
//!
//! Emits a complete graph ending in `MooshieSaveVideo`:
//! `UNETLoader`/`UnetLoaderGGUF` -> optional `LoraLoaderModelOnly` chain ->
//! optional `BlockSparseAttention` (VSA2 for Fast PAN 2, Spark/Sol) ->
//! `CLIPLoader`/`CLIPLoaderGGUF` (`type="pan2"`) -> `CLIPTextEncode`
//! (positive & negative) -> `VAELoader` -> `Wan22ImageToVideoLatent`
//! (with optional `LoadImage` -> `start_image` for I2V) -> `KSampler` ->
//! `VAEDecode` -> optional RIFE -> `CreateVideo` -> `MooshieSaveVideo`.
//!
//! Note: Do NOT insert `ModelSamplingSD3`. Base PAN 2 already configures
//! `shift = 9.0` in `comfy/supported_models.py::PAN2`, and Fast PAN 2 PDD
//! replaces `model_sampling` with `MiniMaxH3ImageModelSampling` from checkpoint
//! `pdd_sigmas` metadata; overriding it with `ModelSamplingSD3` would break
//! 8-step PDD sampling.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::comfyui::types::GenerationParams;

use super::video::{
    active_loras, append_lora_chain, compute_video_dimensions, format_loras_metadata,
    load_clip_node, load_unet_node, video_metadata_json,
};

pub const PAN2_FPS: f64 = 24.0;
pub const PAN2_MAX_DURATION_SECONDS: f64 = 20.0;

/// PAN 2 emits 24 fps on the Wan 2.2 VAE 4k+1 frame grid (e.g., 121 for 5s,
/// 241 for 10s, 481 for 20s).
pub fn compute_pan2_frame_length(seconds: f64) -> u32 {
    let base = (seconds * PAN2_FPS).round().max(1.0) as u32;
    base.saturating_sub(1).div_ceil(4).max(1) * 4 + 1
}

/// Target dimensions snapped to multiples of 32 for `Wan22ImageToVideoLatent`.
pub fn compute_pan2_dimensions(aspect_ratio: &str, megapixels: f64) -> (u32, u32) {
    compute_video_dimensions(aspect_ratio, megapixels, 32)
}

fn pan2_sampler_name(params: &GenerationParams) -> &str {
    params
        .video_sampler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("euler")
}

fn pan2_scheduler_name(params: &GenerationParams) -> &str {
    params
        .video_scheduler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("simple")
}

fn pan2_steps(params: &GenerationParams) -> u32 {
    params.steps.max(1)
}

fn pan2_cfg(params: &GenerationParams) -> f64 {
    if params.cfg.is_finite() && params.cfg >= 1.0 {
        params.cfg
    } else {
        1.0
    }
}

pub(crate) fn metadata_params(params: &GenerationParams, seed: i64) -> HashMap<String, String> {
    let (width, height) =
        compute_pan2_dimensions(&params.video_aspect_ratio, params.video_megapixels);
    let steps = pan2_steps(params);
    let cfg = pan2_cfg(params);
    let fps = if params.video_rife_enabled {
        crate::templates::rife::RifeSettings::from_params(params).output_fps(PAN2_FPS)
    } else {
        PAN2_FPS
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
    put("cfg", cfg.to_string());
    put("mode", "video".to_string());
    put("size", format!("{width}x{height}"));
    put("sampler", pan2_sampler_name(params).to_string());
    put("scheduler", pan2_scheduler_name(params).to_string());
    put("loras", format_loras_metadata(&loras));
    put("mooshie_video_engine", "pan2".to_string());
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
    for (label, file) in [
        ("a diffusion model", params.video_diffusion_model.as_deref()),
        ("a text encoder", params.video_clip_model.as_deref()),
        ("a VAE", params.video_vae_model.as_deref()),
    ] {
        if file.map(str::trim).unwrap_or("").is_empty() {
            return Err(format!(
                "PAN 2 video generation requires {} - select or download the PAN 2 model files first.",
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
            "\"{}\" is an image model, not a PAN 2 video model. Pick a PAN 2 diffusion model in Video settings.",
            diffusion
        ));
    }
    if !(1.0..=PAN2_MAX_DURATION_SECONDS).contains(&params.video_duration_seconds) {
        return Err(format!(
            "PAN 2 video duration must be between 1 and {} seconds (got {}).",
            PAN2_MAX_DURATION_SECONDS as u32, params.video_duration_seconds
        ));
    }
    Ok(())
}

pub fn build(params: &GenerationParams, seed: i64, include_metadata: bool) -> Value {
    let (width, height) =
        compute_pan2_dimensions(&params.video_aspect_ratio, params.video_megapixels);
    let frames = compute_pan2_frame_length(params.video_duration_seconds);
    let first_frame = params
        .video_first_frame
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
    let lora_model_id = append_lora_chain(&mut workflow, &mut next_id, unet_id, &active);
    let (model_id, _) = super::append_sparse_attention_node(
        &mut workflow,
        &mut next_id,
        (lora_model_id, 0),
        params,
        true,
        false,
    );
    let (model_id, _) =
        super::append_easycache_node(&mut workflow, &mut next_id, (model_id, 0), params);
    let (model_id, _) =
        super::append_torch_compile_node(&mut workflow, &mut next_id, (model_id, 0), params);

    let clip_name = params.video_clip_model.as_deref().unwrap_or("");
    let clip_id = next_id.to_string();
    workflow.insert(clip_id.clone(), load_clip_node(clip_name, "pan2"));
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

    let mut latent_inputs = serde_json::Map::new();
    latent_inputs.insert("vae".to_string(), json!([vae_id.as_str(), 0]));
    latent_inputs.insert("width".to_string(), json!(width));
    latent_inputs.insert("height".to_string(), json!(height));
    latent_inputs.insert("length".to_string(), json!(frames));
    latent_inputs.insert("batch_size".to_string(), json!(1));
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
        latent_inputs.insert("start_image".to_string(), json!([load_id.as_str(), 0]));
    }
    let latent_id = next_id.to_string();
    workflow.insert(
        latent_id.clone(),
        json!({
            "class_type": "Wan22ImageToVideoLatent",
            "inputs": Value::Object(latent_inputs)
        }),
    );
    next_id += 1;

    let sampler_id = next_id.to_string();
    workflow.insert(
        sampler_id.clone(),
        json!({
            "class_type": "KSampler",
            "inputs": {
                "model": [model_id.as_str(), 0],
                "seed": seed,
                "steps": pan2_steps(params),
                "cfg": pan2_cfg(params),
                "sampler_name": pan2_sampler_name(params),
                "scheduler": pan2_scheduler_name(params),
                "positive": [pos_id.as_str(), 0],
                "negative": [neg_id.as_str(), 0],
                "latent_image": [latent_id.as_str(), 0],
                "denoise": 1.0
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
                "samples": [sampler_id.as_str(), 0],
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
        (rife_id, settings.output_fps(PAN2_FPS))
    } else {
        (decode_id, PAN2_FPS)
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

    fn pan2_params() -> GenerationParams {
        serde_json::from_value(json!({
            "mode": "video",
            "positive_prompt": "a train gliding through misty alpine peaks at sunrise",
            "negative_prompt": "blurry, watermark",
            "checkpoint": "",
            "loras": [],
            "sampler_name": "dpmpp_2m",
            "scheduler": "karras",
            "steps": 8,
            "cfg": 1.0,
            "seed": "43",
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
            "video_engine": "pan2",
            "video_duration_seconds": 5.0,
            "video_megapixels": 0.9,
            "video_aspect_ratio": "16:9",
            "video_sampler": "euler",
            "video_scheduler": "simple",
            "video_diffusion_model": "fastpan2_int8_convrot.safetensors",
            "video_clip_model": "qwen3.5_9b_int8_convrot.safetensors",
            "video_vae_model": "wan2.2_vae.safetensors"
        }))
        .expect("valid pan2 test params")
    }

    fn nodes_of_type<'a>(wf: &'a Value, class_type: &str) -> Vec<&'a Value> {
        wf.as_object()
            .unwrap()
            .values()
            .filter(|n| n["class_type"] == class_type)
            .collect()
    }

    fn node_id_of_type(wf: &Value, class_type: &str) -> String {
        wf.as_object()
            .unwrap()
            .iter()
            .find(|(_, n)| n["class_type"] == class_type)
            .map(|(id, _)| id.clone())
            .unwrap()
    }

    #[test]
    fn pan2_geometry_matches_24fps_4k_plus_1_and_32px_grid() {
        assert_eq!(compute_pan2_frame_length(5.0), 121);
        assert_eq!(compute_pan2_frame_length(10.0), 241);
        assert_eq!(compute_pan2_frame_length(20.0), 481);
        for s in [1.0, 2.5, 5.0, 10.0, 15.0, 20.0] {
            let f = compute_pan2_frame_length(s);
            assert_eq!((f - 1) % 4, 0, "frames {f} must satisfy 4k+1");
        }
        let (w, h) = compute_pan2_dimensions("16:9", 0.878592);
        assert_eq!(w % 32, 0);
        assert_eq!(h % 32, 0);
    }

    #[test]
    fn pan2_t2v_graph_wiring_and_no_modelsamplingsd3() {
        let p = pan2_params();
        let wf = build(&p, 43, true);

        assert_eq!(nodes_of_type(&wf, "UNETLoader").len(), 1);
        assert_eq!(nodes_of_type(&wf, "CLIPLoader").len(), 1);
        assert_eq!(nodes_of_type(&wf, "VAELoader").len(), 1);
        assert_eq!(nodes_of_type(&wf, "CLIPTextEncode").len(), 2);
        assert_eq!(nodes_of_type(&wf, "Wan22ImageToVideoLatent").len(), 1);
        assert_eq!(nodes_of_type(&wf, "KSampler").len(), 1);
        assert_eq!(nodes_of_type(&wf, "VAEDecode").len(), 1);
        assert_eq!(nodes_of_type(&wf, "CreateVideo").len(), 1);
        assert_eq!(nodes_of_type(&wf, "MooshieSaveVideo").len(), 1);
        assert_eq!(nodes_of_type(&wf, "LoadImage").len(), 0);
        assert_eq!(nodes_of_type(&wf, "ModelSamplingSD3").len(), 0);

        let clip = nodes_of_type(&wf, "CLIPLoader")[0];
        assert_eq!(clip["inputs"]["type"], json!("pan2"));

        let lat = nodes_of_type(&wf, "Wan22ImageToVideoLatent")[0];
        assert!(lat["inputs"].get("start_image").is_none());
        assert_eq!(lat["inputs"]["length"], json!(121));

        let sampler = nodes_of_type(&wf, "KSampler")[0];
        assert_eq!(sampler["inputs"]["steps"], json!(8));
        assert_eq!(sampler["inputs"]["cfg"], json!(1.0));
        assert_eq!(sampler["inputs"]["sampler_name"], json!("euler"));
        assert_eq!(sampler["inputs"]["scheduler"], json!("simple"));

        let create = nodes_of_type(&wf, "CreateVideo")[0];
        assert_eq!(create["inputs"]["fps"], json!(24.0));

        let save = nodes_of_type(&wf, "MooshieSaveVideo")[0];
        let meta_raw = save["inputs"]["metadata_json"].as_str().unwrap();
        assert!(meta_raw.contains("pan2"));

        let meta = metadata_params(&p, 43);
        assert_eq!(meta["mooshie_video_engine"], "pan2");
        assert_eq!(meta["mooshie_video_fps"], "24");
    }

    #[test]
    fn pan2_i2v_wires_start_image_and_ignores_last_frame() {
        let mut p = pan2_params();
        p.video_first_frame = Some("start.png".into());
        p.video_last_frame = Some("end.png".into());
        let wf = build(&p, 99, false);

        assert_eq!(nodes_of_type(&wf, "LoadImage").len(), 1);
        let load_id = node_id_of_type(&wf, "LoadImage");
        let lat = nodes_of_type(&wf, "Wan22ImageToVideoLatent")[0];
        assert_eq!(lat["inputs"]["start_image"], json!([load_id, 0]));
        let save = nodes_of_type(&wf, "MooshieSaveVideo")[0];
        assert!(save["inputs"].get("metadata_json").is_none());
    }

    #[test]
    fn pan2_vsa2_and_gguf_and_loras_and_rife_wire_cleanly() {
        let mut p = pan2_params();
        p.video_diffusion_model = Some("fastpan2.gguf".into());
        p.video_clip_model = Some("qwen3.5_9b.gguf".into());
        p.video_loras = vec![LoraParam {
            name: "pan2_motion.safetensors".into(),
            strength_model: 0.75,
            strength_clip: 0.0,
        }];
        p.sparse_attention = "vsa".into();
        p.sparse_attention_keep_percent = 10.0;
        p.sparse_attention_ref_only = true;
        p.video_rife_enabled = true;
        p.video_rife_multiplier = 2;

        let wf = build(&p, 7, true);
        assert_eq!(nodes_of_type(&wf, "UnetLoaderGGUF").len(), 1);
        assert_eq!(nodes_of_type(&wf, "CLIPLoaderGGUF").len(), 1);
        assert_eq!(
            nodes_of_type(&wf, "CLIPLoaderGGUF")[0]["inputs"]["type"],
            json!("pan2")
        );
        assert_eq!(nodes_of_type(&wf, "LoraLoaderModelOnly").len(), 1);

        let sparse = nodes_of_type(&wf, "BlockSparseAttention");
        assert_eq!(sparse.len(), 1);
        assert_eq!(sparse[0]["inputs"]["selection"], json!("vsa"));
        assert_eq!(sparse[0]["inputs"]["selection.keep_percent"], json!(10.0));
        assert_eq!(
            sparse[0]["inputs"]["sink_conditioning"],
            json!("exact_kv_and_rows")
        );
        let sparse_id = node_id_of_type(&wf, "BlockSparseAttention");
        let lora_id = node_id_of_type(&wf, "LoraLoaderModelOnly");
        assert_eq!(sparse[0]["inputs"]["model"], json!([lora_id, 0]));
        assert_eq!(
            nodes_of_type(&wf, "KSampler")[0]["inputs"]["model"],
            json!([sparse_id, 0])
        );

        let create = nodes_of_type(&wf, "CreateVideo")[0];
        assert_eq!(create["inputs"]["fps"], json!(48.0));
        let meta = metadata_params(&p, 7);
        assert_eq!(meta["mooshie_video_fps"], "48");
        assert_eq!(meta["mooshie_video_rife"], "true");
    }

    #[test]
    fn pan2_validation_and_template_dispatch() {
        let p = pan2_params();
        assert!(crate::templates::validate_generation_params(&p).is_ok());

        let wf = crate::templates::build_workflow(&p, 12, false);
        assert_eq!(nodes_of_type(&wf, "Wan22ImageToVideoLatent").len(), 1);
        assert_eq!(
            nodes_of_type(&wf, "CLIPLoader")[0]["inputs"]["type"],
            json!("pan2")
        );

        let mut missing_diff = pan2_params();
        missing_diff.video_diffusion_model = None;
        assert!(crate::templates::validate_generation_params(&missing_diff).is_err());

        let mut missing_clip = pan2_params();
        missing_clip.video_clip_model = None;
        assert!(crate::templates::validate_generation_params(&missing_clip).is_err());

        let mut missing_vae = pan2_params();
        missing_vae.video_vae_model = None;
        assert!(crate::templates::validate_generation_params(&missing_vae).is_err());

        let mut image_model = pan2_params();
        image_model.video_diffusion_model = Some("moss_image_sft_int8_convrot.safetensors".into());
        assert!(crate::templates::validate_generation_params(&image_model).is_err());

        let mut too_short = pan2_params();
        too_short.video_duration_seconds = 0.5;
        assert!(crate::templates::validate_generation_params(&too_short).is_err());

        let mut max_dur = pan2_params();
        max_dur.video_duration_seconds = 20.0;
        assert!(crate::templates::validate_generation_params(&max_dur).is_ok());

        let mut too_long = pan2_params();
        too_long.video_duration_seconds = 21.0;
        assert!(crate::templates::validate_generation_params(&too_long).is_err());
    }
}
