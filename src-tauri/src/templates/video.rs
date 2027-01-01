//! MiniMax H3 video workflow builder (fl2va and ref2va variants).
//!
//! Unlike the image builders, `build` returns the final workflow JSON
//! directly and never goes through `finish_workflow` — upscale, face fix,
//! segment refinement, and `MooshieSaveImage` are all image-only concepts.
//! The terminal node is `MooshieSaveVideo` (deployed by PR 2).

use serde_json::{json, Value};

use crate::comfyui::types::{GenerationParams, LoraParam};

/// Filename markers identifying MiniMax H3 model files (matched as lowercase
/// substrings, any-match). Consumed by the video arm of
/// `validate_generation_params`; PR 5's model onboarding reuses them to
/// filter dropdown lists.
pub const H3_DIFFUSION_MARKERS: [&str; 2] = ["minimax", "h3"];

/// taeh3 tiny autoencoder in `models/vae_approx`, decoded for live previews.
/// `VAELoader` only lists video TAEs whose file stem is exactly the TAE name.
pub const H3_PREVIEW_TAE_FILENAME: &str = "taeh3.safetensors";

/// Sampling steps for the undistilled base model.
pub const H3_DEFAULT_STEPS: u32 = 20;

/// Step bounds for the Turbo LoRA. Below 4 the distilled model has no schedule
/// left to work with; above 8 it stops improving and starts over-sharpening.
pub const H3_TURBO_MIN_STEPS: u32 = 4;
pub const H3_TURBO_MAX_STEPS: u32 = 8;
pub const H3_VDN_STEPS: u32 = 8;

/// Resolve the active local video engine (`"minimax_h3"` | `"ltx25"` | `"wan22"` | `"pan2"`).
pub fn engine(params: &GenerationParams) -> &str {
    match params.video_engine.trim() {
        "ltx25" => "ltx25",
        "wan22" => "wan22",
        "pan2" => "pan2",
        _ => "minimax_h3",
    }
}

/// Filter named LoRAs with non-zero finite strength.
pub(crate) fn active_loras(loras: &[LoraParam]) -> Vec<&LoraParam> {
    loras
        .iter()
        .filter(|l| !l.name.trim().is_empty())
        .filter(|l| l.strength_model.is_finite() && l.strength_model != 0.0)
        .collect()
}

/// Emit `UNETLoader` or `UnetLoaderGGUF` depending on `.gguf` suffix.
pub(crate) fn load_unet_node(unet_name: &str) -> Value {
    if unet_name.to_ascii_lowercase().ends_with(".gguf") {
        json!({
            "class_type": "UnetLoaderGGUF",
            "inputs": { "unet_name": unet_name }
        })
    } else {
        json!({
            "class_type": "UNETLoader",
            "inputs": {
                "unet_name": unet_name,
                "weight_dtype": "default"
            }
        })
    }
}

/// Emit `CLIPLoader` or `CLIPLoaderGGUF` depending on `.gguf` suffix.
pub(crate) fn load_clip_node(clip_name: &str, clip_type: &str) -> Value {
    if clip_name.to_ascii_lowercase().ends_with(".gguf") {
        json!({
            "class_type": "CLIPLoaderGGUF",
            "inputs": {
                "clip_name": clip_name,
                "type": clip_type
            }
        })
    } else {
        json!({
            "class_type": "CLIPLoader",
            "inputs": {
                "clip_name": clip_name,
                "type": clip_type
            }
        })
    }
}

/// Chain `LoraLoaderModelOnly` nodes onto `initial_model_id` and return the final model node id.
pub(crate) fn append_lora_chain(
    workflow: &mut serde_json::Map<String, Value>,
    next_id: &mut u32,
    initial_model_id: String,
    loras: &[&LoraParam],
) -> String {
    let mut current_id = initial_model_id;
    for lora in loras {
        let id = next_id.to_string();
        workflow.insert(
            id.clone(),
            json!({
                "class_type": "LoraLoaderModelOnly",
                "inputs": user_lora_inputs(&current_id, lora)
            }),
        );
        *next_id += 1;
        current_id = id;
    }
    current_id
}

/// Format active LoRAs as `name:strength, ...` for SwarmUI metadata.
pub(crate) fn format_loras_metadata(loras: &[&LoraParam]) -> String {
    loras
        .iter()
        .map(|l| format!("{}:{}", l.name.trim(), l.strength_model))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn acceleration(params: &GenerationParams) -> &str {
    if params.video_acceleration.is_empty() {
        if params.video_turbo_enabled {
            "turbo"
        } else {
            "standard"
        }
    } else {
        &params.video_acceleration
    }
}

/// Turbo presets that load a plain LoRA through `LoraLoaderModelOnly` and fix
/// their own sampling: `(adapter filename, steps, video sigma shift)`. Every
/// one samples with Euler on the `simple` schedule and an audio shift of 3.0.
///
/// The PDD (Parallel Decoding Distillation) adapters carry a bank of 32
/// per-interval output heads that ComfyUI blends per step from the sampler's
/// sigmas. Their grid was built on the released 12.0/3.0 shifts, and eight
/// steps land exactly on its block boundaries, so both the step count and
/// the shift are part of the adapter, not a preference.
pub fn lora_preset(params: &GenerationParams) -> Option<(&'static str, u32, f64)> {
    if acceleration(params) != "turbo" {
        return None;
    }
    LORA_PRESETS
        .iter()
        .find(|(id, ..)| *id == params.video_turbo_preset)
        .map(|&(_, file, steps, shift)| (file, steps, shift))
}

/// `(preset id, adapter filename, steps, video sigma shift)` for every
/// LoRA-loaded Turbo preset. See [`lora_preset`].
const LORA_PRESETS: [(&str, &str, u32, f64); 7] = [
    (
        "lightx2v_fl2v_4",
        "minimax_h3_fl2v_turbo_4step_v1.2_768p_comfyui_bf16.safetensors",
        4,
        6.0,
    ),
    (
        "lightx2v_fl2v_8",
        "minimax_h3_fl2v_turbo_8step_v1.0_768p_comfyui_bf16.safetensors",
        8,
        6.0,
    ),
    (
        "lightx2v_ref2v_8",
        "minimax_h3_ref2v_turbo_8step_v1.0_768p_comfyui_bf16.safetensors",
        8,
        12.0,
    ),
    (
        "lightx2v_fusion_ref2v_4",
        "minimax_h3_ref2v_turbo_fusion_4step_v1.0_lite_r32_pruned_comfyui.safetensors",
        4,
        12.0,
    ),
    (
        "lightx2v_fusion_ref2v_8",
        "minimax_h3_ref2v_turbo_fusion_8step_v1.0_lite_r32_pruned_comfyui.safetensors",
        8,
        12.0,
    ),
    (
        "pdd_fl2va_8",
        "MiniMax-H3-FL2VA-Acc-8Step_pruned_comfy.safetensors",
        8,
        12.0,
    ),
    (
        "pdd_ref2va_8",
        "MiniMax-H3-Ref2VA-Acc-8Step_pruned_comfy.safetensors",
        8,
        12.0,
    ),
];

fn lora_basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// True when `name` is one of the acceleration adapters the sampling-mode
/// picker loads itself (any Turbo preset, the default Turbo LoRA, or the
/// Turbo LoRA the user chose). Added again as a user LoRA it would be applied
/// twice, or carry a distilled schedule into a graph that is not built for it.
fn is_acceleration_adapter(params: &GenerationParams, name: &str) -> bool {
    let base = lora_basename(name);
    LORA_PRESETS
        .iter()
        .any(|(_, file, ..)| base.eq_ignore_ascii_case(file))
        || base.eq_ignore_ascii_case(crate::comfyui::nodes::H3_TURBO_LORA_FILENAME)
        || params
            .video_turbo_lora
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some_and(|turbo| base.eq_ignore_ascii_case(lora_basename(turbo)))
}

/// The user's H3 LoRAs that actually change the model: named, with a
/// non-zero strength, and not an acceleration adapter (see
/// [`is_acceleration_adapter`]). Shared by the main graph, retake and 2x
/// refinement so a character or style LoRA stays on for every pass.
pub(crate) fn user_loras(params: &GenerationParams) -> Vec<&LoraParam> {
    params
        .video_loras
        .iter()
        .filter(|l| !l.name.trim().is_empty())
        .filter(|l| l.strength_model.is_finite() && l.strength_model != 0.0)
        .filter(|l| !is_acceleration_adapter(params, &l.name))
        .collect()
}

/// `LoraLoaderModelOnly` node inputs for one user LoRA on top of `model`.
pub(crate) fn user_lora_inputs(model: &str, lora: &LoraParam) -> Value {
    json!({
        "model": [model, 0],
        "lora_name": lora.name.trim(),
        "strength_model": lora.strength_model
    })
}

/// `name:strength, ...` for the metadata `loras` field, the format Image Info
/// and the gallery search already read for images.
fn user_loras_metadata(params: &GenerationParams) -> String {
    user_loras(params)
        .iter()
        .map(|l| format!("{}:{}", l.name.trim(), l.strength_model))
        .collect::<Vec<_>>()
        .join(", ")
}

/// True for the PDD presets. Their heads change every step, so anything that
/// replays a previous step's model output (TeaCache) would apply the wrong
/// interval's velocity.
pub fn is_pdd_preset(params: &GenerationParams) -> bool {
    lora_preset(params).is_some() && params.video_turbo_preset.starts_with("pdd_")
}

fn sampling_steps(params: &GenerationParams) -> u32 {
    if let Some((_, steps, _)) = lora_preset(params) {
        return steps;
    }
    match acceleration(params) {
        "vdn" => H3_VDN_STEPS,
        "turbo" => params
            .video_turbo_steps
            .clamp(H3_TURBO_MIN_STEPS, H3_TURBO_MAX_STEPS),
        _ => H3_DEFAULT_STEPS,
    }
}

fn sampler_name(params: &GenerationParams) -> &str {
    if lora_preset(params).is_some() {
        return "euler";
    }
    match acceleration(params) {
        "vdn" => "er_sde",
        "turbo" => "minimax_h3_turbo",
        _ => params
            .video_sampler
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("res_multistep"),
    }
}

fn scheduler_name(params: &GenerationParams) -> &str {
    match acceleration(params) {
        "vdn" => "beta",
        "turbo" => "simple",
        _ => params
            .video_scheduler
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("simple"),
    }
}

/// MiniMax H3 emits 24 fps and only accepts frame counts on the 17n+5 grid
/// (widget: min 5, max 3600, step 17). Snaps the requested duration UP to
/// the next valid count, clamped to the largest on-grid value <= 3600.
pub fn compute_h3_frame_length(seconds: f64) -> u32 {
    let base = ((seconds * 24.0).round() as i64).max(5);
    let snapped = base + (5 - (base % 17)).rem_euclid(17);
    snapped.min(3592) as u32
}

/// `W:H` -> numerator/denominator. Accepts any positive pair, not just the five
/// UI presets: when the user picks "match image" the frontend resolves the
/// selection to the uploaded frame's own pixel dimensions ("1920:1080") before
/// sending it. Anything unparseable falls back to 16:9.
fn parse_aspect_ratio(aspect_ratio: &str) -> (f64, f64) {
    let mut parts = aspect_ratio.split(':');
    let parsed = match (parts.next(), parts.next(), parts.next()) {
        (Some(w), Some(h), None) => w
            .trim()
            .parse::<f64>()
            .ok()
            .zip(h.trim().parse::<f64>().ok()),
        _ => None,
    };
    match parsed {
        Some((rw, rh)) if rw.is_finite() && rh.is_finite() && rw > 0.0 && rh > 0.0 => (rw, rh),
        _ => (16.0, 9.0),
    }
}

/// Width/height from a target megapixel budget and aspect ratio, snapped to
/// multiples of `step`. Unknown ratios fall back to 16:9.
pub(crate) fn compute_video_dimensions(
    aspect_ratio: &str,
    megapixels: f64,
    step: u32,
) -> (u32, u32) {
    let (rw, rh) = parse_aspect_ratio(aspect_ratio);
    let step = step.max(8);
    let pixels = megapixels.max(0.05) * 1_000_000.0;
    let height = (pixels * rh / rw).sqrt();
    let width = height * rw / rh;
    let snap = |v: f64| ((v / f64::from(step)).round() as u32).max(2) * step;
    (snap(width), snap(height))
}

/// Width/height from a target megapixel budget and aspect ratio, snapped to
/// multiples of 32 (the H3 width/height widget step). Replaces the official
/// workflow's ResolutionSelector custom node. Unknown ratios fall back to
/// 16:9.
pub fn compute_h3_dimensions(aspect_ratio: &str, megapixels: f64) -> (u32, u32) {
    compute_video_dimensions(aspect_ratio, megapixels, 32)
}

/// Flat parameter map for the metadata embedded in a generated video.
///
/// Keys are the same internal names the image path uses, so
/// `format_swarmui_json` maps them onto SwarmUI's field names and a video read
/// comes back through `parse_swarmui_json` looking exactly like an image read.
/// Everything video-specific goes under a `mooshie_` prefix, which the
/// formatter strips and files under `mooshie_extra`.
pub(crate) fn video_metadata_params(
    params: &GenerationParams,
    seed: i64,
) -> std::collections::HashMap<String, String> {
    match engine(params) {
        "ltx25" => return super::video_ltx::metadata_params(params, seed),
        "wan22" => return super::video_wan::metadata_params(params, seed),
        "pan2" => return super::video_pan2::metadata_params(params, seed),
        _ => {}
    }

    let (width, height) =
        compute_h3_dimensions(&params.video_aspect_ratio, params.video_megapixels);
    let steps = sampling_steps(params);
    // Interpolation multiplies H3's native 24 fps (2x-4x) without changing the
    // clip's duration; the same rate the graph hands `CreateVideo`.
    let fps = if params.video_rife_enabled {
        crate::templates::rife::RifeSettings::from_params(params).output_fps(24.0)
    } else {
        24.0
    };

    let mut out = std::collections::HashMap::new();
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
    put("mode", "video".to_string());
    put("size", format!("{width}x{height}"));
    put("sampler", sampler_name(params).to_string());
    put("scheduler", scheduler_name(params).to_string());
    put(
        "mooshie_video_acceleration",
        acceleration(params).to_string(),
    );
    if acceleration(params) == "vdn" {
        put(
            "mooshie_video_vdn_checkpoint",
            params.video_vdn_precision.checkpoint().to_string(),
        );
    }
    put("loras", user_loras_metadata(params));
    put("mooshie_video_variant", params.video_variant.clone());
    put("mooshie_video_fps", format!("{fps}"));
    put(
        "mooshie_video_duration_seconds",
        params.video_duration_seconds.to_string(),
    );
    if acceleration(params) == "turbo" {
        put("mooshie_video_turbo", "true".to_string());
        put(
            "mooshie_video_turbo_preset",
            if params.video_turbo_preset.is_empty() {
                "larryvrh".into()
            } else {
                params.video_turbo_preset.clone()
            },
        );
        put(
            "mooshie_video_turbo_lora",
            params.video_turbo_lora.clone().unwrap_or_else(|| {
                lora_preset(params)
                    .map_or(crate::comfyui::nodes::H3_TURBO_LORA_FILENAME, |p| p.0)
                    .into()
            }),
        );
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

/// The SwarmUI JSON string sent to `MooshieSaveVideo`'s `metadata_json` input.
pub(crate) fn video_metadata_json(params: &GenerationParams, seed: i64) -> String {
    crate::metadata::format_swarmui_json(&video_metadata_params(params, seed))
}

/// Snap MiniMax H3 context window length onto ComfyUI's `17n + 5 >= 22` grid (default 124).
pub fn snap_h3_context_length(raw: Option<u32>) -> u32 {
    let v = raw.unwrap_or(124).max(22);
    let n = ((v - 5 + 8) / 17).max(1);
    n * 17 + 5
}

/// Snap MiniMax H3 context window overlap onto ComfyUI's `17n + 5 >= 5` grid (default 39).
pub fn snap_h3_context_overlap(raw: Option<u32>, context_length: u32) -> u32 {
    let v = raw.unwrap_or(39).max(5);
    let n = (v - 5 + 8) / 17;
    let max_overlap = context_length.saturating_sub(17).max(5);
    (n * 17 + 5).min(max_overlap)
}

/// Build the complete MiniMax H3 video workflow for either variant.
///
/// Returns the final workflow JSON directly — never routed through
/// `finish_workflow`. The negative prompt is unused by design: `BasicGuider`
/// has no negative conditioning input.
///
/// `include_metadata` is false when the ComfyUI server's `MooshieSaveVideo` is
/// too old to declare the input. Setting an undeclared input fails ComfyUI's
/// prompt validation outright, so an old node has to mean a bare video rather
/// than a failed generation.
pub fn build(params: &GenerationParams, seed: i64, include_metadata: bool) -> Value {
    match engine(params) {
        "ltx25" => return super::video_ltx::build(params, seed, include_metadata),
        "wan22" => return super::video_wan::build(params, seed, include_metadata),
        "pan2" => return super::video_pan2::build(params, seed, include_metadata),
        _ => {}
    }

    let (width, height) =
        compute_h3_dimensions(&params.video_aspect_ratio, params.video_megapixels);
    let length = compute_h3_frame_length(params.video_duration_seconds);

    let mut workflow = serde_json::Map::new();
    let mut next_id: u32 = 1;

    // Choose UnetLoaderGGUF for GGUF-quantized DiTs (e.g. W4A8 mixed-quant);
    // the standard UNETLoader cannot open them. The GGUF pack is auto-installed
    // at ComfyUI setup (nodes.rs), so the node is always present.
    let unet_name = params.video_diffusion_model.as_deref().unwrap_or("");
    let unet_id = next_id.to_string();
    workflow.insert(unet_id.clone(), load_unet_node(unet_name));
    next_id += 1;

    // The user's own H3 LoRAs (style, character, camera motion, ...): model-only
    // and straight on the DiT, so every acceleration adapter below patches the
    // already-styled model. Weight patches add up, so the order among them does
    // not matter; Turbo/VDN hooks and the sigma shift stay last, next to the
    // sampler, as in the published workflows.
    let dit_id = append_lora_chain(&mut workflow, &mut next_id, unet_id, &user_loras(params));

    // MiniMax-H3 Turbo LoRA (optional): a distilled adapter that collapses
    // sampling to 4-8 steps. It sits between the DiT and both MODEL consumers
    // (`BasicScheduler` and `BasicGuider`) — re-pointing only one of them would
    // schedule sigmas for a model the guider never sees.
    let model_source_id = if acceleration(params) == "vdn" {
        let vdn_id = next_id.to_string();
        workflow.insert(
            vdn_id.clone(),
            json!({
                "class_type": "ApplyVDNH3",
                "inputs": {
                    "model": [dit_id.as_str(), 0],
                    "vdn_checkpoint": params.video_vdn_precision.checkpoint(),
                    "apply_turbo_adapter": true,
                    "strength": 1.0,
                    "lora_mode": "merge",
                    "branch_weights": "auto",
                    "retain_buffers": "auto",
                    "attention_backend": "grouped",
                    "verbose": false
                }
            }),
        );
        next_id += 1;
        vdn_id
    } else if let Some((filename, _, shift)) = lora_preset(params) {
        let lora_id = next_id.to_string();
        workflow.insert(lora_id.clone(), json!({"class_type": "LoraLoaderModelOnly", "inputs": {
            "model": [dit_id.as_str(), 0], "lora_name": params.video_turbo_lora.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(filename), "strength_model": 1.0
        }}));
        next_id += 1;
        let shift_id = next_id.to_string();
        workflow.insert(
            shift_id.clone(),
            json!({"class_type": "MiniMaxH3SigmaShift", "inputs": {
                "model": [lora_id, 0], "shift_video": shift, "shift_audio": 3.0
            }}),
        );
        next_id += 1;
        shift_id
    } else if acceleration(params) == "turbo" {
        let lora_id = next_id.to_string();
        workflow.insert(
            lora_id.clone(),
            json!({
                "class_type": "MiniMaxH3TurboLoRA",
                "inputs": {
                    "model": [dit_id.as_str(), 0],
                    "lora_name": params
                        .video_turbo_lora
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(crate::comfyui::nodes::H3_TURBO_LORA_FILENAME),
                    "strength": 1.0,
                    // false = bypass: the adapter is applied at run time instead of
                    // being merged into the base weights. Sharper, at a higher peak
                    // VRAM cost; merging only pays off on cards that cannot hold both.
                    "low_vram": false
                }
            }),
        );
        next_id += 1;
        lora_id
    } else {
        dit_id
    };

    let (model_source_id, _) = super::append_sparse_attention_node(
        &mut workflow,
        &mut next_id,
        (model_source_id, 0),
        params,
        true,
        true,
    );

    // CLIPLoaderGGUF for GGUF-quantized text encoders (e.g. Qwen3-VL in GGUF).
    // The node accepts the same `type` input as CLIPLoader (ComfyUI-GGUF pack,
    // auto-installed). Non-GGUF encoders continue to use the standard CLIPLoader.
    let clip_name = params.video_clip_model.as_deref().unwrap_or("");
    let clip_id = next_id.to_string();
    workflow.insert(clip_id.clone(), load_clip_node(clip_name, "minimax"));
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

    // A non-empty `video_timeline_data` routes the graph through the vendored
    // `MooshieH3Director` instead of the plain native H3 node: same model, same
    // sampler, but the conditioning and latent come from a compiled timeline.
    let timeline_data = params
        .video_timeline_data
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let is_ref2va = params.video_variant == "ref2va";

    let h3_id = if let Some(timeline) = timeline_data {
        let mut inputs = serde_json::Map::new();
        inputs.insert("clip".to_string(), json!([clip_id.as_str(), 0]));
        inputs.insert("vae".to_string(), json!([vae_id.as_str(), 0]));
        inputs.insert("audio_vae".to_string(), json!([audio_vae_id.as_str(), 0]));
        // `model` and `model_ref2va` are lazy inputs and the node evaluates only
        // the one matching `reference_mode`. Wiring exactly the matching socket
        // keeps ComfyUI from loading ~42 GB of DiT twice; the other stays
        // `_UNCONNECTED`, which `check_lazy_status` accepts without a warning.
        inputs.insert(
            if is_ref2va { "model_ref2va" } else { "model" }.to_string(),
            json!([model_source_id.as_str(), 0]),
        );
        inputs.insert("timeline_data".to_string(), json!(timeline));
        // `global_prompt` is `force_input`, so it cannot carry a widget value.
        // The node falls back to `timeline_data["global_prompt"]`, which is where
        // the frontend puts the composed positive prompt.
        //
        // The seconds widgets are inert: `resolve_window` reads `start_frame` and
        // `duration_frames` (or the unconnected `start`/`end`/`duration` sockets)
        // and nothing else. They are emitted consistently anyway so the numbers
        // agree for anyone who opens the graph in ComfyUI.
        let duration_frames = ((params.video_duration_seconds * 24.0).round() as i64).max(5);
        inputs.insert("start_second".to_string(), json!(0.0));
        inputs.insert(
            "end_second".to_string(),
            json!(params.video_duration_seconds),
        );
        inputs.insert(
            "duration_seconds".to_string(),
            json!(params.video_duration_seconds),
        );
        inputs.insert("start_frame".to_string(), json!(0));
        inputs.insert("end_frame".to_string(), json!(duration_frames));
        inputs.insert("duration_frames".to_string(), json!(duration_frames));
        inputs.insert("frame_rate".to_string(), json!(24.0));
        inputs.insert("display_mode".to_string(), json!("seconds"));
        // Declared but never read by `execute` — they mirror editor state for the
        // node's own JS panel, which MooshieUI does not vendor. Still required
        // inputs, so ComfyUI rejects the prompt outright when they are missing.
        inputs.insert("local_prompts".to_string(), json!(""));
        inputs.insert("segment_lengths".to_string(), json!(""));
        inputs.insert("guide_strength".to_string(), json!(""));
        // Canvas: hand the node the same dimensions the native path computes so
        // the aspect/megapixel picker still decides the output size. Without
        // these it would size the canvas off the first timeline image.
        inputs.insert("custom_width".to_string(), json!(width));
        inputs.insert("custom_height".to_string(), json!(height));
        inputs.insert("divisible_by".to_string(), json!(32));
        inputs.insert("resize_method".to_string(), json!("crop"));
        inputs.insert("img_compression".to_string(), json!(0));
        inputs.insert("ref_image_size".to_string(), json!("match"));
        inputs.insert(
            "shift_video".to_string(),
            json!(lora_preset(params).map_or(12.0, |p| p.2)),
        );
        inputs.insert("shift_audio".to_string(), json!(3.0));
        inputs.insert("inpaint_audio".to_string(), json!(true));
        inputs.insert("override_audio".to_string(), json!(false));
        inputs.insert(
            "use_custom_motion".to_string(),
            json!(params.video_timeline_custom_motion),
        );
        inputs.insert(
            "use_custom_audio".to_string(),
            json!(params.video_timeline_custom_audio),
        );
        // Unlike the native ref2va node, `ref_images` is one batched IMAGE rather
        // than nine Autogrow slots, so the reference uploads are chained through
        // `ImageBatch`. The node counts `ref_images.shape[0]` and only reads them
        // at all when `reference_mode` is on.
        if is_ref2va {
            let mut batch_id: Option<String> = None;
            for filename in params
                .video_ref_images
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .take(9)
            {
                let load_id = next_id.to_string();
                workflow.insert(
                    load_id.clone(),
                    json!({ "class_type": "LoadImage", "inputs": { "image": filename } }),
                );
                next_id += 1;
                batch_id = Some(match batch_id {
                    None => load_id,
                    Some(previous) => {
                        let id = next_id.to_string();
                        workflow.insert(
                            id.clone(),
                            json!({
                                "class_type": "ImageBatch",
                                "inputs": {
                                    "image1": [previous.as_str(), 0],
                                    "image2": [load_id.as_str(), 0]
                                }
                            }),
                        );
                        next_id += 1;
                        id
                    }
                });
            }
            if let Some(id) = batch_id {
                inputs.insert("ref_images".to_string(), json!([id.as_str(), 0]));
            }
        }
        let id = next_id.to_string();
        workflow.insert(
            id.clone(),
            json!({ "class_type": "MooshieH3Director", "inputs": inputs }),
        );
        next_id += 1;
        id
    } else if is_ref2va {
        let mut inputs = serde_json::Map::new();
        inputs.insert("clip".to_string(), json!([clip_id.as_str(), 0]));
        inputs.insert("vae".to_string(), json!([vae_id.as_str(), 0]));
        // `audio_vae` is optional on the node since ComfyUI v0.35.0 and only
        // encodes reference audio. Leave it unconnected unless reference videos
        // are passing audio through; `VAEDecodeAudio` below still reads the loader.
        inputs.insert("prompt".to_string(), json!(params.positive_prompt));
        inputs.insert("width".to_string(), json!(width));
        inputs.insert("height".to_string(), json!(height));
        inputs.insert("length".to_string(), json!(length));
        inputs.insert("ref_image_size".to_string(), json!("match"));
        for (i, filename) in params
            .video_ref_images
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .take(9)
            .enumerate()
        {
            let load_id = next_id.to_string();
            workflow.insert(
                load_id.clone(),
                json!({ "class_type": "LoadImage", "inputs": { "image": filename } }),
            );
            next_id += 1;
            // ComfyUI's Autogrow (COMFY_AUTOGROW_V3) expands the `ref_images` slot into
            // dotted paths: the template names are 0-based (`[f"{prefix}{i}" for i in
            // range(max)]`) and each is prefixed with the Autogrow input's own id, so the
            // first reference image is `ref_images.ref_image_0`. `build_nested_inputs`
            // then splits on `.` to hand the node a single `ref_images` dict. A bare
            // `ref_image_0` (or any 1-based name) is rejected with
            // "execute() got an unexpected keyword argument".
            inputs.insert(
                format!("ref_images.ref_image_{}", i),
                json!([load_id.as_str(), 0]),
            );
        }
        let ref_videos: Vec<&str> = params
            .video_ref_videos
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .take(3)
            .collect();
        if !ref_videos.is_empty() {
            if params.video_ref_video_audio {
                inputs.insert("audio_vae".to_string(), json!([audio_vae_id.as_str(), 0]));
            }
            for (i, filename) in ref_videos.iter().enumerate() {
                let load_id = next_id.to_string();
                workflow.insert(
                    load_id.clone(),
                    json!({
                        "class_type": "MooshieLoadReferenceVideo",
                        "inputs": {
                            "video": filename,
                            "include_audio": params.video_ref_video_audio,
                            "max_seconds": 15.0,
                            "fps": 24.0
                        }
                    }),
                );
                next_id += 1;
                inputs.insert(
                    format!("ref_videos.ref_video_{}", i),
                    json!([load_id.as_str(), 0]),
                );
                if params.video_ref_video_audio {
                    inputs.insert(
                        format!("ref_video_audios.ref_video_audio_{}", i),
                        json!([load_id.as_str(), 1]),
                    );
                }
            }
        }
        let id = next_id.to_string();
        workflow.insert(
            id.clone(),
            json!({ "class_type": "MiniMaxH3ReferenceToVideo", "inputs": inputs }),
        );
        next_id += 1;
        id
    } else {
        let mut inputs = serde_json::Map::new();
        inputs.insert("clip".to_string(), json!([clip_id.as_str(), 0]));
        inputs.insert("vae".to_string(), json!([vae_id.as_str(), 0]));
        inputs.insert("prompt".to_string(), json!(params.positive_prompt));
        inputs.insert("width".to_string(), json!(width));
        inputs.insert("height".to_string(), json!(height));
        inputs.insert("length".to_string(), json!(length));
        for (key, frame) in [
            ("first_frame", params.video_first_frame.as_deref()),
            ("last_frame", params.video_last_frame.as_deref()),
        ] {
            let filename = frame.map(str::trim).unwrap_or("");
            if filename.is_empty() {
                continue;
            }
            let load_id = next_id.to_string();
            workflow.insert(
                load_id.clone(),
                json!({ "class_type": "LoadImage", "inputs": { "image": filename } }),
            );
            next_id += 1;
            // The H3 node resizes the frames itself, but asymmetrically: the
            // first frame is the geometry anchor and gets a plain stretch onto
            // the canvas (crop "disabled"), the last frame a cover-crop. The
            // canvas aspect is the requested one rounded to a multiple of 32
            // per axis, so it never matches the source exactly — even the "auto"
            // ratio lands a few percent off — and the anchor comes out visibly
            // squashed. Worse, one image in both slots then enters as two
            // different geometries and the clip morphs between them.
            //
            // Cropping to the canvas here makes the node's own resize a no-op
            // for both slots: same framing in, same framing out.
            let crop_id = next_id.to_string();
            workflow.insert(
                crop_id.clone(),
                json!({
                    "class_type": "ImageScale",
                    "inputs": {
                        "image": [load_id.as_str(), 0],
                        "width": width,
                        "height": height,
                        "upscale_method": "lanczos",
                        "crop": "center"
                    }
                }),
            );
            next_id += 1;
            inputs.insert(key.to_string(), json!([crop_id.as_str(), 0]));
        }
        let id = next_id.to_string();
        workflow.insert(
            id.clone(),
            json!({ "class_type": "MiniMaxH3ImageToVideo", "inputs": inputs }),
        );
        next_id += 1;
        id
    };

    // The Director re-emits the MODEL it selected on output 0 and shifts
    // conditioning/latent one slot down the list, so every downstream consumer
    // hangs off it. Taking MODEL from the loader instead would bypass the lazy
    // `model`/`model_ref2va` evaluation entirely.
    let uses_director = timeline_data.is_some();
    let model_source = if uses_director {
        (h3_id.clone(), 0)
    } else {
        (model_source_id.clone(), 0)
    };
    let (conditioning_slot, latent_slot) = if uses_director { (1, 2) } else { (0, 1) };

    let noise_id = next_id.to_string();
    workflow.insert(
        noise_id.clone(),
        json!({ "class_type": "RandomNoise", "inputs": { "noise_seed": seed } }),
    );
    next_id += 1;

    // The Turbo pack ships its own SAMPLER: it applies the distilled model's
    // sigma shift (12.0 video / 3.0 audio) internally, so it replaces
    // `KSamplerSelect` outright rather than wrapping it.
    // When Turbo is off the user may supply a custom sampler (e.g. "euler" for
    // the custom tier); fall back to the H3 preset "res_multistep".
    let sampler_name = sampler_name(params);
    let sampler_select_id = next_id.to_string();
    workflow.insert(
        sampler_select_id.clone(),
        if acceleration(params) == "turbo" && lora_preset(params).is_none() {
            json!({ "class_type": "MiniMaxH3TurboSampler", "inputs": {} })
        } else {
            json!({
                "class_type": "KSamplerSelect",
                "inputs": { "sampler_name": sampler_name }
            })
        },
    );
    next_id += 1;

    let steps = sampling_steps(params);

    // TeaCache wraps the model in a cached-forward-pass function: it reuses the
    // previous step's output while the accumulated input delta stays under
    // threshold. Inserted after `steps` is known (needed for the "last N
    // steps" guard) and before the scheduler/guider fan `model_link` out to
    // both consumers, so both pick up the wrapped model transparently.
    // PDD is excluded: TeaCache returns the previous step's final output, and
    // with PDD that output came from a different block of heads.
    // EasyCache (ComfyUI v0.50.0) only attaches when TeaCache is off so the two
    // step-reuse caches never stack.
    let model_source =
        if params.video_teacache_enabled && acceleration(params) != "vdn" && !is_pdd_preset(params)
        {
            let teacache_id = next_id.to_string();
            workflow.insert(
                teacache_id.clone(),
                json!({
                    "class_type": "MiniMaxH3TeaCache",
                    "inputs": {
                        "model": [model_source.0.as_str(), model_source.1],
                        "rel_l1_thresh": 0.15,
                        "start_step": 2,
                        "end_step": -2,
                        "total_steps": steps
                    }
                }),
            );
            next_id += 1;
            (teacache_id, 0)
        } else if !params.video_teacache_enabled {
            super::append_easycache_node(&mut workflow, &mut next_id, model_source, params)
        } else {
            model_source
        };

    let model_source =
        super::append_torch_compile_node(&mut workflow, &mut next_id, model_source, params);
    let model_link = json!([model_source.0.as_str(), model_source.1]);

    // Live preview wraps the sampler's step callback, so it sits on the model
    // both the scheduler and guider receive. It changes no sampling math.
    let model_link = if params.video_live_preview {
        let tae_id = next_id.to_string();
        workflow.insert(
            tae_id.clone(),
            json!({
                "class_type": "VAELoader",
                "inputs": { "vae_name": H3_PREVIEW_TAE_FILENAME }
            }),
        );
        next_id += 1;
        let preview_id = next_id.to_string();
        workflow.insert(
            preview_id.clone(),
            json!({
                "class_type": "MooshieH3LivePreview",
                "inputs": {
                    "model": model_link,
                    "vae": [tae_id.as_str(), 0],
                    "max_side": 384,
                    "fps": 12,
                    "max_frames": 72,
                    "quality": 60
                }
            }),
        );
        next_id += 1;
        json!([preview_id.as_str(), 0])
    } else {
        model_link
    };

    let model_link = if params.video_context_windows {
        let ctx_len = snap_h3_context_length(params.video_context_length);
        let ctx_overlap = snap_h3_context_overlap(params.video_context_overlap, ctx_len);
        let ctx_id = next_id.to_string();
        workflow.insert(
            ctx_id.clone(),
            json!({
                "class_type": "MiniMaxH3ContextWindows",
                "inputs": {
                    "model": model_link,
                    "context_length": ctx_len,
                    "context_overlap": ctx_overlap,
                    "fuse_method": "pyramid",
                    "freenoise": true,
                    "split_conds_to_windows": false,
                    "sequential_steps": 0,
                    "carry_frames": 5
                }
            }),
        );
        next_id += 1;
        json!([ctx_id.as_str(), 0])
    } else {
        model_link
    };

    // Custom scheduler override (e.g. "beta" for the custom tier). Only active
    // when Turbo is off; fall back to the H3 preset "simple".
    let scheduler_name = scheduler_name(params);
    let scheduler_id = next_id.to_string();
    workflow.insert(
        scheduler_id.clone(),
        json!({
            "class_type": "BasicScheduler",
            "inputs": {
                "model": model_link.clone(),
                "scheduler": scheduler_name,
                "steps": steps,
                "denoise": 1.0
            }
        }),
    );
    next_id += 1;

    let guider_id = next_id.to_string();
    workflow.insert(
        guider_id.clone(),
        json!({
            "class_type": "BasicGuider",
            "inputs": {
                "model": model_link,
                "conditioning": [h3_id.as_str(), conditioning_slot]
            }
        }),
    );
    next_id += 1;

    let sampler_id = next_id.to_string();
    workflow.insert(
        sampler_id.clone(),
        json!({
            "class_type": "SamplerCustomAdvanced",
            "inputs": {
                "noise": [noise_id.as_str(), 0],
                "guider": [guider_id.as_str(), 0],
                "sampler": [sampler_select_id.as_str(), 0],
                "sigmas": [scheduler_id.as_str(), 0],
                "latent_image": [h3_id.as_str(), latent_slot]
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

    // The Director's `combined_audio` (output 3) is the timeline's own audio bed.
    // With no audio segments it is digital silence, not a passthrough, so it may
    // only replace H3's jointly-generated stereo when the timeline actually
    // carries audio. Otherwise the native decode stays in the graph.
    let audio_link = if uses_director && params.video_timeline_custom_audio {
        json!([h3_id.as_str(), 3])
    } else {
        let audio_decode_id = next_id.to_string();
        workflow.insert(
            audio_decode_id.clone(),
            json!({
                "class_type": "VAEDecodeAudio",
                "inputs": {
                    "samples": [sampler_id.as_str(), 0],
                    "vae": [audio_vae_id.as_str(), 0]
                }
            }),
        );
        next_id += 1;
        json!([audio_decode_id.as_str(), 0])
    };

    // Frame interpolation emits `(N - 1) * multiplier + 1` frames, so
    // `CreateVideo.fps` has to rise by the same factor or the clip would play
    // back in slow motion instead of just looking smoother.
    let (frames_source_id, fps) = if params.video_rife_enabled {
        let settings = crate::templates::rife::RifeSettings::from_params(params);
        let rife_id = next_id.to_string();
        workflow.insert(
            rife_id.clone(),
            settings.node(json!([decode_id.as_str(), 0])),
        );
        next_id += 1;
        (rife_id, settings.output_fps(24.0))
    } else {
        (decode_id.clone(), 24.0)
    };

    let create_video_id = next_id.to_string();
    workflow.insert(
        create_video_id.clone(),
        json!({
            "class_type": "CreateVideo",
            "inputs": {
                "images": [frames_source_id.as_str(), 0],
                "audio": audio_link,
                "fps": fps
            }
        }),
    );
    next_id += 1;

    let mut save_inputs = serde_json::Map::new();
    if params.video_save_draft {
        let draft_node = next_id.to_string();
        next_id += 1;
        let mut draft_params =
            serde_json::to_value(params).expect("serializable generation parameters");
        draft_params["seed"] = json!(seed);
        draft_params["video_frame_count"] =
            json!(compute_h3_frame_length(params.video_duration_seconds));
        let mut inputs = json!({"samples": [sampler_id.as_str(), 1], "positive": [h3_id.as_str(), conditioning_slot],
            "draft_id": uuid::Uuid::new_v4().simple().to_string(), "params_json": draft_params.to_string()});
        if uses_director && params.video_timeline_custom_audio {
            inputs["audio"] = json!([h3_id.as_str(), 3]);
        }
        workflow.insert(
            draft_node.clone(),
            json!({"class_type": "MooshieH3SaveDraft", "inputs": inputs}),
        );
        save_inputs.insert("draft_id".into(), json!([draft_node, 0]));
    }
    let save_id = next_id.to_string();
    save_inputs.insert("video".to_string(), json!([create_video_id.as_str(), 0]));
    save_inputs.insert("filename_prefix".to_string(), json!("mooshie_video"));
    if include_metadata {
        save_inputs.insert(
            "metadata_json".to_string(),
            json!(video_metadata_json(params, seed)),
        );
    }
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

    use crate::comfyui::types::GenerationParams;

    /// Minimal deserialization-based constructor — `GenerationParams` has
    /// required fields and no `Default`, so tests build it from JSON. The
    /// diffusion filename is derived from the variant so validation's
    /// cross-variant guard (Task 3) accepts it.
    fn video_params(variant: &str) -> GenerationParams {
        serde_json::from_value(json!({
            "mode": "video",
            "positive_prompt": "a red fox running through snow",
            "negative_prompt": "",
            "checkpoint": "",
            "loras": [],
            "sampler_name": "euler",
            "scheduler": "normal",
            "steps": 28,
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
            "video_variant": variant,
            "video_duration_seconds": 5.0,
            "video_megapixels": 0.4,
            "video_aspect_ratio": "16:9",
            "video_diffusion_model": format!("minimax_h3_{variant}_nvfp4.safetensors"),
            "video_clip_model": "qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors",
            "video_vae_model": "minimax_h3_video_vae_fp16.safetensors",
            "video_audio_vae_model": "minimax_h3_audio_vae_fp32.safetensors"
        }))
        .expect("valid test params")
    }

    #[test]
    fn lora_presets_route_their_exact_steps_shift_and_adapter() {
        for (preset, variant, steps, shift) in [
            ("lightx2v_fl2v_4", "fl2va", 4, 6.0),
            ("lightx2v_fl2v_8", "fl2va", 8, 6.0),
            ("lightx2v_ref2v_8", "ref2va", 8, 12.0),
            ("lightx2v_fusion_ref2v_4", "ref2va", 4, 12.0),
            ("lightx2v_fusion_ref2v_8", "ref2va", 8, 12.0),
            ("pdd_fl2va_8", "fl2va", 8, 12.0),
            ("pdd_ref2va_8", "ref2va", 8, 12.0),
        ] {
            let mut params = video_params(variant);
            params.video_acceleration = "turbo".into();
            params.video_turbo_preset = preset.into();
            params.video_turbo_steps = 6;
            let workflow = build(&params, 42, true);
            assert!(nodes_of_class(&workflow, "MiniMaxH3TurboSampler").is_empty());
            assert!(nodes_of_class(&workflow, "MiniMaxH3TurboLoRA").is_empty());
            let adapter = nodes_of_class(&workflow, "LoraLoaderModelOnly")[0];
            assert_eq!(
                adapter["inputs"]["lora_name"],
                lora_preset(&params).unwrap().0
            );
            assert_eq!(adapter["inputs"]["strength_model"], 1.0);
            let shifted = nodes_of_class(&workflow, "MiniMaxH3SigmaShift")[0];
            assert_eq!(shifted["inputs"]["shift_video"], shift);
            assert_eq!(shifted["inputs"]["shift_audio"], 3.0);
            let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
            let guider = nodes_of_class(&workflow, "BasicGuider")[0];
            assert_eq!(scheduler["inputs"]["steps"], steps);
            assert_eq!(scheduler["inputs"]["scheduler"], "simple");
            assert_eq!(scheduler["inputs"]["model"], guider["inputs"]["model"]);
            assert_eq!(
                nodes_of_class(&workflow, "KSamplerSelect")[0]["inputs"]["sampler_name"],
                "euler"
            );
            assert_eq!(
                video_metadata_params(&params, 42)["mooshie_video_turbo_preset"],
                preset
            );
        }
    }

    #[test]
    fn pdd_presets_skip_teacache_and_keep_the_director_shift() {
        for (preset, variant) in [("pdd_fl2va_8", "fl2va"), ("pdd_ref2va_8", "ref2va")] {
            let mut params = video_params(variant);
            params.video_acceleration = "turbo".into();
            params.video_turbo_preset = preset.into();
            params.video_teacache_enabled = true;
            if variant == "ref2va" {
                params.video_ref_images = vec!["ref.png".to_string()];
            }
            assert!(is_pdd_preset(&params));
            let workflow = build(&params, 7, false);
            // A cached output would carry the previous interval's heads.
            assert!(nodes_of_class(&workflow, "MiniMaxH3TeaCache").is_empty());
            assert_eq!(super::super::validate_generation_params(&params), Ok(()));
        }

        // TeaCache still stacks with the other LoRA presets.
        let mut params = video_params("fl2va");
        params.video_acceleration = "turbo".into();
        params.video_turbo_preset = "lightx2v_fl2v_8".into();
        params.video_teacache_enabled = true;
        assert!(!is_pdd_preset(&params));
        assert_eq!(
            nodes_of_class(&build(&params, 7, false), "MiniMaxH3TeaCache").len(),
            1
        );

        // A PDD id under Standard is inert: no adapter, no preset.
        let mut params = video_params("fl2va");
        params.video_turbo_preset = "pdd_fl2va_8".into();
        assert!(!is_pdd_preset(&params));
        assert!(lora_preset(&params).is_none());
    }

    #[test]
    fn live_preview_wraps_the_sampled_model_for_both_paths() {
        let plain = build(&video_params("fl2va"), 1, false);
        assert!(nodes_of_class(&plain, "MooshieH3LivePreview").is_empty());

        for timeline in [false, true] {
            let mut params = video_params("fl2va");
            params.video_live_preview = true;
            params.video_teacache_enabled = true;
            if timeline {
                params.video_timeline_data = Some(TIMELINE_JSON.to_string());
            }
            let workflow = build(&params, 1, false);
            let preview_id = node_id_of_class(&workflow, "MooshieH3LivePreview");
            let preview = nodes_of_class(&workflow, "MooshieH3LivePreview")[0];
            let teacache_id = node_id_of_class(&workflow, "MiniMaxH3TeaCache");
            // Preview sits after TeaCache and feeds both MODEL consumers.
            assert_eq!(preview["inputs"]["model"], json!([teacache_id, 0]));
            let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
            let guider = nodes_of_class(&workflow, "BasicGuider")[0];
            assert_eq!(scheduler["inputs"]["model"], json!([preview_id, 0]));
            assert_eq!(guider["inputs"]["model"], json!([preview_id, 0]));
            let tae_id = preview["inputs"]["vae"][0].as_str().unwrap();
            assert_eq!(
                workflow[tae_id]["inputs"]["vae_name"],
                json!(H3_PREVIEW_TAE_FILENAME)
            );
        }
    }

    #[test]
    fn pdd_validation_rejects_the_other_variant() {
        let err = |params: &GenerationParams| {
            super::super::validate_generation_params(params).unwrap_err()
        };
        let mut params = video_params("fl2va");
        params.video_acceleration = "turbo".into();
        params.video_turbo_preset = "pdd_ref2va_8".into();
        assert!(err(&params).contains("Turbo preset that matches"));

        let mut params = video_params("ref2va");
        params.video_ref_images = vec!["ref.png".to_string()];
        params.video_acceleration = "turbo".into();
        params.video_turbo_preset = "pdd_fl2va_8".into();
        assert!(err(&params).contains("Turbo preset that matches"));

        params.video_turbo_preset = "pdd_ref2va_8".into();
        params.video_turbo_lora =
            Some("MiniMax-H3-FL2VA-Acc-8Step_pruned_comfy.safetensors".into());
        assert!(err(&params).contains("Turbo adapter does not match"));

        params.video_turbo_lora = Some(format!("nested/{}", lora_preset(&params).unwrap().0));
        assert_eq!(super::super::validate_generation_params(&params), Ok(()));
    }

    #[test]
    fn lightx_validation_rejects_wrong_variant_and_adapter() {
        for bad_ref2va in [
            "lightx2v_ref2v_8",
            "lightx2v_fusion_ref2v_4",
            "lightx2v_fusion_ref2v_8",
        ] {
            let mut params = video_params("fl2va");
            params.video_acceleration = "turbo".into();
            params.video_turbo_preset = bad_ref2va.into();
            assert!(super::super::validate_generation_params(&params).is_err());
        }
        let mut params = video_params("fl2va");
        params.video_acceleration = "turbo".into();
        params.video_turbo_preset = "lightx2v_fl2v_4".into();
        params.video_turbo_lora = Some("wrong.safetensors".into());
        assert!(super::super::validate_generation_params(&params).is_err());
        params.video_turbo_lora = Some(format!("nested/{}", lora_preset(&params).unwrap().0));
        assert!(super::super::validate_generation_params(&params).is_ok());

        let mut ref_params = video_params("ref2va");
        ref_params.video_ref_images = vec!["ref.png".to_string()];
        ref_params.video_acceleration = "turbo".into();
        ref_params.video_turbo_preset = "lightx2v_fusion_ref2v_4".into();
        ref_params.video_turbo_lora = Some("wrong.safetensors".into());
        assert!(super::super::validate_generation_params(&ref_params).is_err());
        ref_params.video_turbo_lora = Some(lora_preset(&ref_params).unwrap().0.to_string());
        assert!(super::super::validate_generation_params(&ref_params).is_ok());
    }

    #[test]
    fn draft_retention_is_opt_in_and_captures_clean_latents_and_seed() {
        let mut params = video_params("fl2va");
        assert!(nodes_of_class(&build(&params, 123, true), "MooshieH3SaveDraft").is_empty());
        params.video_save_draft = true;
        let workflow = build(&params, 123, true);
        let draft = nodes_of_class(&workflow, "MooshieH3SaveDraft")[0];
        assert_eq!(draft["inputs"]["samples"][1], 1);
        let saved: Value =
            serde_json::from_str(draft["inputs"]["params_json"].as_str().unwrap()).unwrap();
        assert_eq!(saved["seed"], 123);
        assert_eq!(saved["video_frame_count"], compute_h3_frame_length(5.0));
        assert_eq!(draft["inputs"]["draft_id"].as_str().unwrap().len(), 32);
        assert!(nodes_of_class(&workflow, "MooshieSaveVideo")[0]["inputs"]["draft_id"].is_array());
        params.video_megapixels = 1.0;
        assert!(super::super::validate_generation_params(&params)
            .unwrap_err()
            .contains("smaller resolution"));
    }

    #[test]
    fn refinement_rebuilds_guider_preserves_audio_and_does_not_reapply_acceleration() {
        let mut params = video_params("fl2va");
        params.video_acceleration = "vdn".into();
        params.video_rife_enabled = true;
        let workflow = super::super::video_refine::build(
            &params,
            &"a".repeat(32),
            "source.mp4",
            832,
            480,
            8,
            0.35,
        );
        for class in [
            "ApplyVDNH3",
            "MiniMaxH3TurboSampler",
            "LoraLoaderModelOnly",
            "MooshieH3SaveDraft",
            "DisableNoise",
        ] {
            assert!(nodes_of_class(&workflow, class).is_empty(), "{class}");
        }
        let upscale_id = workflow
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, n)| n["class_type"] == "MooshieH3UpscaleDraft")
            .unwrap()
            .0;
        assert_eq!(
            nodes_of_class(&workflow, "BasicGuider")[0]["inputs"]["conditioning"],
            json!([upscale_id, 1])
        );
        let sampler = nodes_of_class(&workflow, "SamplerCustomAdvanced")[0];
        assert_eq!(sampler["inputs"]["sigmas"], json!([upscale_id, 2]));
        assert_eq!(sampler["inputs"]["latent_image"], json!([upscale_id, 0]));
        assert_eq!(nodes_of_class(&workflow, "RandomNoise").len(), 1);
        assert_eq!(nodes_of_class(&workflow, "MooshieH3RestoreAudio").len(), 1);
        let save = nodes_of_class(&workflow, "MooshieSaveVideo")[0];
        let metadata =
            crate::metadata::parse_swarmui_json(save["inputs"]["metadata_json"].as_str().unwrap())
                .unwrap();
        assert_eq!(metadata["size"], "1664x960");
        assert_eq!(metadata["mooshie_video_acceleration"], "standard");
        assert!(!metadata.contains_key("mooshie_video_vdn_checkpoint"));
        assert!(save["inputs"].get("draft_id").is_none());
    }

    fn nodes_of_class<'a>(workflow: &'a Value, class_type: &str) -> Vec<&'a Value> {
        workflow
            .as_object()
            .expect("workflow is an object")
            .values()
            .filter(|node| node["class_type"] == class_type)
            .collect()
    }

    #[test]
    fn fl2va_graph_has_expected_shape() {
        let workflow = build(&video_params("fl2va"), 42, false);
        assert_eq!(nodes_of_class(&workflow, "MiniMaxH3ImageToVideo").len(), 1);
        assert!(nodes_of_class(&workflow, "MiniMaxH3ReferenceToVideo").is_empty());
        assert!(nodes_of_class(&workflow, "LoadImage").is_empty());
        assert_eq!(nodes_of_class(&workflow, "UNETLoader").len(), 1);
        assert_eq!(nodes_of_class(&workflow, "VAELoader").len(), 2);
        assert_eq!(nodes_of_class(&workflow, "VAEDecode").len(), 1);
        assert_eq!(nodes_of_class(&workflow, "VAEDecodeAudio").len(), 1);
        assert_eq!(nodes_of_class(&workflow, "MooshieSaveVideo").len(), 1);
        assert!(nodes_of_class(&workflow, "MooshieSaveImage").is_empty());

        let h3 = nodes_of_class(&workflow, "MiniMaxH3ImageToVideo")[0];
        assert_eq!(
            h3["inputs"]["prompt"],
            json!("a red fox running through snow")
        );
        assert_eq!(h3["inputs"]["width"], json!(832));
        assert_eq!(h3["inputs"]["height"], json!(480));
        assert_eq!(h3["inputs"]["length"], json!(124));
        assert!(h3["inputs"].get("first_frame").is_none());
        assert!(h3["inputs"].get("last_frame").is_none());

        let clip = nodes_of_class(&workflow, "CLIPLoader")[0];
        assert_eq!(clip["inputs"]["type"], json!("minimax"));

        let noise = nodes_of_class(&workflow, "RandomNoise")[0];
        assert_eq!(noise["inputs"]["noise_seed"], json!(42));

        let sampler_select = nodes_of_class(&workflow, "KSamplerSelect")[0];
        assert_eq!(
            sampler_select["inputs"]["sampler_name"],
            json!("res_multistep")
        );

        let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
        assert_eq!(scheduler["inputs"]["scheduler"], json!("simple"));
        assert_eq!(scheduler["inputs"]["steps"], json!(20));
        assert_eq!(scheduler["inputs"]["denoise"], json!(1.0));

        let sampler = nodes_of_class(&workflow, "SamplerCustomAdvanced")[0];
        assert_eq!(sampler["inputs"]["latent_image"][1], json!(1));

        let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
        assert_eq!(create_video["inputs"]["fps"], json!(24.0));
        assert!(create_video["inputs"]["audio"].is_array());

        let save = nodes_of_class(&workflow, "MooshieSaveVideo")[0];
        assert_eq!(save["inputs"]["filename_prefix"], json!("mooshie_video"));
    }

    #[test]
    fn fl2va_wires_first_and_last_frames() {
        let mut params = video_params("fl2va");
        params.video_first_frame = Some("first.png".to_string());
        params.video_last_frame = Some("last.png".to_string());
        let workflow = build(&params, 1, false);
        assert_eq!(nodes_of_class(&workflow, "LoadImage").len(), 2);
        let h3 = nodes_of_class(&workflow, "MiniMaxH3ImageToVideo")[0];
        assert!(h3["inputs"]["first_frame"].is_array());
        assert!(h3["inputs"]["last_frame"].is_array());
    }

    /// `MiniMaxH3ImageToVideo` resizes `first_frame` with crop "disabled" — a
    /// plain stretch onto a canvas whose aspect is only ever the requested one
    /// rounded to a multiple of 32 — while `last_frame` gets a cover-crop. Both
    /// frames have to arrive already at the canvas size so neither is distorted
    /// and the same image in both slots yields the same geometry.
    #[test]
    fn fl2va_crops_frames_to_the_canvas_before_the_h3_node() {
        let mut params = video_params("fl2va");
        params.video_first_frame = Some("first.png".to_string());
        params.video_last_frame = Some("last.png".to_string());
        let workflow = build(&params, 1, false);

        let scales = nodes_of_class(&workflow, "ImageScale");
        assert_eq!(scales.len(), 2, "one crop per supplied frame");
        for scale in &scales {
            assert_eq!(scale["inputs"]["width"], json!(832));
            assert_eq!(scale["inputs"]["height"], json!(480));
            assert_eq!(scale["inputs"]["crop"], json!("center"));
            assert!(scale["inputs"]["image"].is_array());
        }

        // The H3 node must read the crops, not the raw LoadImage outputs.
        let load_ids: Vec<String> = workflow
            .as_object()
            .expect("workflow is an object")
            .iter()
            .filter(|(_, node)| node["class_type"] == "LoadImage")
            .map(|(id, _)| id.clone())
            .collect();
        let h3 = nodes_of_class(&workflow, "MiniMaxH3ImageToVideo")[0];
        for key in ["first_frame", "last_frame"] {
            let source = h3["inputs"][key][0]
                .as_str()
                .expect("frame input is a link")
                .to_string();
            assert!(
                !load_ids.contains(&source),
                "{key} is wired straight to LoadImage"
            );
            assert_eq!(workflow[&source]["class_type"], json!("ImageScale"));
        }
    }

    #[test]
    fn fl2va_ignores_blank_frame_entries() {
        let mut params = video_params("fl2va");
        params.video_first_frame = Some("  ".to_string());
        let workflow = build(&params, 1, false);
        assert!(nodes_of_class(&workflow, "LoadImage").is_empty());
        let h3 = nodes_of_class(&workflow, "MiniMaxH3ImageToVideo")[0];
        assert!(h3["inputs"].get("first_frame").is_none());
    }

    #[test]
    fn ref2va_wires_reference_images_individually() {
        let mut params = video_params("ref2va");
        params.video_ref_images = vec![
            "a.png".to_string(),
            "b.png".to_string(),
            "".to_string(),
            "c.png".to_string(),
        ];
        let workflow = build(&params, 1, false);
        assert!(nodes_of_class(&workflow, "MiniMaxH3ImageToVideo").is_empty());
        let h3 = nodes_of_class(&workflow, "MiniMaxH3ReferenceToVideo")[0];
        assert!(h3["inputs"]["vae"].is_array());
        // No reference audio can reach this node, so the optional audio VAE
        // socket is left unconnected; the decode chain still owns the loader.
        assert!(h3["inputs"].get("audio_vae").is_none());
        assert_eq!(h3["inputs"]["ref_image_size"], json!("match"));
        assert!(h3["inputs"]["ref_images.ref_image_0"].is_array());
        assert!(h3["inputs"]["ref_images.ref_image_1"].is_array());
        assert!(h3["inputs"]["ref_images.ref_image_2"].is_array());
        assert!(h3["inputs"].get("ref_images.ref_image_3").is_none());
        assert_eq!(nodes_of_class(&workflow, "LoadImage").len(), 3);
    }

    #[test]
    fn ref2va_wires_reference_videos_and_audio_when_enabled() {
        let mut params = video_params("ref2va");
        params.video_ref_images = vec!["char.png".to_string()];
        params.video_ref_videos = vec![
            "clip1.mp4".to_string(),
            "".to_string(),
            "clip2.mp4".to_string(),
            "clip3.mp4".to_string(),
            "clip4.mp4".to_string(),
        ];
        params.video_ref_video_audio = true;
        let workflow = build(&params, 1, false);
        let loaders = nodes_of_class(&workflow, "MooshieLoadReferenceVideo");
        assert_eq!(loaders.len(), 3);
        assert_eq!(loaders[0]["inputs"]["video"], json!("clip1.mp4"));
        assert_eq!(loaders[0]["inputs"]["include_audio"], json!(true));
        let h3 = nodes_of_class(&workflow, "MiniMaxH3ReferenceToVideo")[0];
        assert!(h3["inputs"]["audio_vae"].is_array());
        assert!(h3["inputs"]["ref_videos.ref_video_0"].is_array());
        assert!(h3["inputs"]["ref_videos.ref_video_1"].is_array());
        assert!(h3["inputs"]["ref_videos.ref_video_2"].is_array());
        assert!(h3["inputs"].get("ref_videos.ref_video_3").is_none());
        assert!(h3["inputs"]["ref_video_audios.ref_video_audio_0"].is_array());
        assert!(h3["inputs"]["ref_video_audios.ref_video_audio_1"].is_array());
        assert!(h3["inputs"]["ref_video_audios.ref_video_audio_2"].is_array());
        assert!(h3["inputs"]
            .get("ref_video_audios.ref_video_audio_3")
            .is_none());
    }

    #[test]
    fn ref2va_skips_reference_video_audio_when_disabled() {
        let mut params = video_params("ref2va");
        params.video_ref_videos = vec!["clip1.mp4".to_string()];
        params.video_ref_video_audio = false;
        let workflow = build(&params, 1, false);
        let loaders = nodes_of_class(&workflow, "MooshieLoadReferenceVideo");
        assert_eq!(loaders.len(), 1);
        assert_eq!(loaders[0]["inputs"]["include_audio"], json!(false));
        let h3 = nodes_of_class(&workflow, "MiniMaxH3ReferenceToVideo")[0];
        assert!(h3["inputs"].get("audio_vae").is_none());
        assert!(h3["inputs"]["ref_videos.ref_video_0"].is_array());
        assert!(h3["inputs"]
            .get("ref_video_audios.ref_video_audio_0")
            .is_none());
    }

    /// Workflow key of the (single) node with `class_type` — needed to assert
    /// on wiring, since ids are positional and shift when a node is spliced in.
    fn node_id_of_class(workflow: &Value, class_type: &str) -> String {
        workflow
            .as_object()
            .expect("workflow is an object")
            .iter()
            .find(|(_, node)| node["class_type"] == class_type)
            .map(|(id, _)| id.clone())
            .unwrap_or_else(|| panic!("no {class_type} node in workflow"))
    }

    #[test]
    fn rife_disabled_wires_decode_straight_to_create_video() {
        let workflow = build(&video_params("fl2va"), 1, false);
        assert!(nodes_of_class(&workflow, "RIFE VFI").is_empty());

        let decode_id = node_id_of_class(&workflow, "VAEDecode");
        let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
        assert_eq!(create_video["inputs"]["images"], json!([decode_id, 0]));
        assert_eq!(create_video["inputs"]["fps"], json!(24.0));
    }

    #[test]
    fn rife_enabled_splices_interpolation_and_doubles_fps() {
        let mut params = video_params("fl2va");
        params.video_rife_enabled = true;
        let workflow = build(&params, 1, false);

        assert_eq!(nodes_of_class(&workflow, "RIFE VFI").len(), 1);
        let rife = nodes_of_class(&workflow, "RIFE VFI")[0];
        let decode_id = node_id_of_class(&workflow, "VAEDecode");
        assert_eq!(rife["inputs"]["frames"], json!([decode_id, 0]));
        assert_eq!(
            rife["inputs"]["ckpt_name"],
            json!(crate::comfyui::nodes::RIFE_CKPT_FILENAME)
        );
        assert_eq!(rife["inputs"]["multiplier"], json!(2));

        // ComfyUI rejects a prompt outright when a required widget is absent,
        // so every input the node declares has to be sent.
        for key in [
            "frames",
            "ckpt_name",
            "clear_cache_after_n_frames",
            "multiplier",
            "fast_mode",
            "ensemble",
            "scale_factor",
            "dtype",
            "torch_compile",
            "batch_size",
        ] {
            assert!(rife["inputs"].get(key).is_some(), "missing widget {key}");
        }

        let rife_id = node_id_of_class(&workflow, "RIFE VFI");
        let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
        assert_eq!(create_video["inputs"]["images"], json!([rife_id, 0]));
        assert_eq!(create_video["inputs"]["fps"], json!(48.0));
        // Interpolation touches frames only; audio still comes from the
        // audio VAE at its own rate.
        assert!(create_video["inputs"]["audio"].is_array());
        assert_eq!(nodes_of_class(&workflow, "MooshieSaveVideo").len(), 1);
    }

    #[test]
    fn gmfss_engine_swaps_the_interpolation_node_in_the_inline_graph() {
        let mut params = video_params("fl2va");
        params.video_rife_enabled = true;
        params.video_interp_engine = "gmfss".to_string();
        let workflow = build(&params, 1, false);

        assert!(nodes_of_class(&workflow, "RIFE VFI").is_empty());
        assert_eq!(nodes_of_class(&workflow, "GMFSS Fortuna VFI").len(), 1);
        let gmfss = nodes_of_class(&workflow, "GMFSS Fortuna VFI")[0];
        let decode_id = node_id_of_class(&workflow, "VAEDecode");
        assert_eq!(gmfss["inputs"]["frames"], json!([decode_id, 0]));
        assert_eq!(gmfss["inputs"]["ckpt_name"], json!("GMFSS_fortuna_union"));
        assert_eq!(gmfss["inputs"]["multiplier"], json!(2));

        let gmfss_id = node_id_of_class(&workflow, "GMFSS Fortuna VFI");
        let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
        assert_eq!(create_video["inputs"]["images"], json!([gmfss_id, 0]));
        assert_eq!(create_video["inputs"]["fps"], json!(48.0));
    }

    #[test]
    fn rife_multiplier_drives_both_the_node_and_the_output_fps() {
        for (multiplier, expected_fps) in [(3u32, 72.0), (4u32, 96.0)] {
            let mut params = video_params("fl2va");
            params.video_rife_enabled = true;
            params.video_rife_multiplier = multiplier;
            let workflow = build(&params, 1, false);

            let rife = nodes_of_class(&workflow, "RIFE VFI")[0];
            assert_eq!(rife["inputs"]["multiplier"], json!(multiplier));
            let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
            assert_eq!(create_video["inputs"]["fps"], json!(expected_fps));
            // The embedded metadata reports the rate the clip was saved at.
            assert_eq!(
                video_metadata_params(&params, 1)["mooshie_video_fps"],
                format!("{expected_fps}")
            );
        }
        let mut params = video_params("fl2va");
        params.video_rife_enabled = true;
        params.video_rife_multiplier = 2;
        assert_eq!(video_metadata_params(&params, 1)["mooshie_video_fps"], "48");
        params.video_rife_enabled = false;
        assert_eq!(video_metadata_params(&params, 1)["mooshie_video_fps"], "24");
    }

    #[test]
    fn rife_advanced_widgets_reach_the_node() {
        let mut params = video_params("fl2va");
        params.video_rife_enabled = true;
        params.video_rife_scale_factor = 0.5;
        params.video_rife_fast_mode = false;
        params.video_rife_ensemble = false;
        let workflow = build(&params, 1, false);

        let rife = nodes_of_class(&workflow, "RIFE VFI")[0];
        assert_eq!(rife["inputs"]["scale_factor"], json!(0.5));
        assert_eq!(rife["inputs"]["fast_mode"], json!(false));
        assert_eq!(rife["inputs"]["ensemble"], json!(false));
    }

    #[test]
    fn rife_multiplier_from_an_untrusted_client_is_clamped() {
        let mut params = video_params("fl2va");
        params.video_rife_enabled = true;
        params.video_rife_multiplier = 32;
        let workflow = build(&params, 1, false);

        let rife = nodes_of_class(&workflow, "RIFE VFI")[0];
        assert_eq!(rife["inputs"]["multiplier"], json!(4));
        let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
        assert_eq!(create_video["inputs"]["fps"], json!(96.0));
    }

    #[test]
    fn turbo_disabled_leaves_the_base_sampling_path_alone() {
        let workflow = build(&video_params("fl2va"), 1, false);
        assert!(nodes_of_class(&workflow, "MiniMaxH3TurboLoRA").is_empty());
        assert!(nodes_of_class(&workflow, "MiniMaxH3TurboSampler").is_empty());

        let unet_id = node_id_of_class(&workflow, "UNETLoader");
        let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
        let guider = nodes_of_class(&workflow, "BasicGuider")[0];
        assert_eq!(scheduler["inputs"]["model"], json!([unet_id, 0]));
        assert_eq!(guider["inputs"]["model"], json!([unet_id, 0]));
        assert_eq!(scheduler["inputs"]["steps"], json!(H3_DEFAULT_STEPS));
    }

    #[test]
    fn turbo_enabled_inserts_the_lora_and_swaps_the_sampler() {
        let mut params = video_params("fl2va");
        params.video_turbo_enabled = true;
        params.video_turbo_steps = 6;
        let workflow = build(&params, 1, false);

        assert_eq!(nodes_of_class(&workflow, "MiniMaxH3TurboLoRA").len(), 1);
        assert_eq!(nodes_of_class(&workflow, "MiniMaxH3TurboSampler").len(), 1);
        // The turbo sampler applies the distilled sigma shift itself, so the
        // stock sampler node is replaced rather than wrapped.
        assert!(nodes_of_class(&workflow, "KSamplerSelect").is_empty());

        let unet_id = node_id_of_class(&workflow, "UNETLoader");
        let lora = nodes_of_class(&workflow, "MiniMaxH3TurboLoRA")[0];
        assert_eq!(lora["inputs"]["model"], json!([unet_id, 0]));
        assert_eq!(
            lora["inputs"]["lora_name"],
            json!(crate::comfyui::nodes::H3_TURBO_LORA_FILENAME)
        );
        assert_eq!(lora["inputs"]["strength"], json!(1.0));
        assert_eq!(lora["inputs"]["low_vram"], json!(false));

        // Both MODEL consumers must move to the adapter: scheduling sigmas for
        // the base model while guiding the distilled one produces noise.
        let lora_id = node_id_of_class(&workflow, "MiniMaxH3TurboLoRA");
        let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
        let guider = nodes_of_class(&workflow, "BasicGuider")[0];
        assert_eq!(scheduler["inputs"]["model"], json!([lora_id, 0]));
        assert_eq!(guider["inputs"]["model"], json!([lora_id, 0]));
        assert_eq!(scheduler["inputs"]["steps"], json!(6));

        let sampler_id = node_id_of_class(&workflow, "MiniMaxH3TurboSampler");
        let sampler = nodes_of_class(&workflow, "SamplerCustomAdvanced")[0];
        assert_eq!(sampler["inputs"]["sampler"], json!([sampler_id, 0]));
    }

    #[test]
    fn turbo_steps_are_clamped_to_the_distilled_range() {
        for (requested, expected) in [(0, H3_TURBO_MIN_STEPS), (99, H3_TURBO_MAX_STEPS), (4, 4)] {
            let mut params = video_params("fl2va");
            params.video_turbo_enabled = true;
            params.video_turbo_steps = requested;
            let workflow = build(&params, 1, false);
            let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
            assert_eq!(
                scheduler["inputs"]["steps"],
                json!(expected),
                "steps {requested} should clamp to {expected}"
            );
        }
    }

    #[test]
    fn turbo_honours_an_explicit_adapter_filename() {
        let mut params = video_params("fl2va");
        params.video_turbo_enabled = true;
        params.video_turbo_lora = Some("  minimax_h3_turbo_4step_ema.safetensors  ".to_string());
        let workflow = build(&params, 1, false);
        let lora = nodes_of_class(&workflow, "MiniMaxH3TurboLoRA")[0];
        assert_eq!(
            lora["inputs"]["lora_name"],
            json!("minimax_h3_turbo_4step_ema.safetensors")
        );

        // A blank override is a cleared dropdown, not a request for a nameless
        // adapter — it falls back to the recommended checkpoint.
        params.video_turbo_lora = Some("   ".to_string());
        let workflow = build(&params, 1, false);
        let lora = nodes_of_class(&workflow, "MiniMaxH3TurboLoRA")[0];
        assert_eq!(
            lora["inputs"]["lora_name"],
            json!(crate::comfyui::nodes::H3_TURBO_LORA_FILENAME)
        );
    }

    #[test]
    fn turbo_composes_with_rife_interpolation() {
        let mut params = video_params("fl2va");
        params.video_turbo_enabled = true;
        params.video_rife_enabled = true;
        let workflow = build(&params, 1, false);

        assert_eq!(nodes_of_class(&workflow, "MiniMaxH3TurboLoRA").len(), 1);
        let rife_id = node_id_of_class(&workflow, "RIFE VFI");
        let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
        assert_eq!(create_video["inputs"]["images"], json!([rife_id, 0]));
        assert_eq!(create_video["inputs"]["fps"], json!(48.0));
    }

    /// Minimal compiled timeline. `build` only checks that the string is
    /// non-blank and passes it through verbatim — the node parses it, not us.
    const TIMELINE_JSON: &str =
        r#"{"global_prompt":"a red fox","segments":[],"reference_mode":"OFF"}"#;

    fn director_params(variant: &str) -> GenerationParams {
        let mut params = video_params(variant);
        params.video_timeline_data = Some(TIMELINE_JSON.to_string());
        params
    }

    #[test]
    fn timeline_routes_the_graph_through_the_director() {
        let workflow = build(&director_params("fl2va"), 1, false);

        assert_eq!(nodes_of_class(&workflow, "MooshieH3Director").len(), 1);
        assert!(nodes_of_class(&workflow, "MiniMaxH3ImageToVideo").is_empty());
        assert!(nodes_of_class(&workflow, "MiniMaxH3ReferenceToVideo").is_empty());

        let director_id = node_id_of_class(&workflow, "MooshieH3Director");
        let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
        assert_eq!(director["inputs"]["timeline_data"], json!(TIMELINE_JSON));
        // The canvas still comes from the aspect/megapixel picker, not from the
        // first timeline image.
        assert_eq!(director["inputs"]["custom_width"], json!(832));
        assert_eq!(director["inputs"]["custom_height"], json!(480));
        assert_eq!(director["inputs"]["divisible_by"], json!(32));

        // Every non-optional input has to be present or ComfyUI rejects the
        // prompt during validation, including the three the node declares but
        // never reads.
        for key in [
            "clip",
            "vae",
            "audio_vae",
            "start_second",
            "end_second",
            "duration_seconds",
            "start_frame",
            "end_frame",
            "duration_frames",
            "frame_rate",
            "display_mode",
            "local_prompts",
            "segment_lengths",
            "guide_strength",
            "resize_method",
            "img_compression",
            "ref_image_size",
            "shift_video",
            "shift_audio",
            "inpaint_audio",
            "override_audio",
            "use_custom_motion",
            "use_custom_audio",
        ] {
            assert!(director["inputs"].get(key).is_some(), "missing input {key}");
        }
        // `global_prompt` is `force_input`, so a widget value would be rejected;
        // the node reads it out of `timeline_data` instead.
        assert!(director["inputs"].get("global_prompt").is_none());

        // MODEL comes off the Director's own output 0, and conditioning/latent
        // sit one slot further down than on the native nodes.
        let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
        let guider = nodes_of_class(&workflow, "BasicGuider")[0];
        let sampler = nodes_of_class(&workflow, "SamplerCustomAdvanced")[0];
        assert_eq!(scheduler["inputs"]["model"], json!([director_id, 0]));
        assert_eq!(guider["inputs"]["model"], json!([director_id, 0]));
        assert_eq!(guider["inputs"]["conditioning"], json!([director_id, 1]));
        assert_eq!(sampler["inputs"]["latent_image"], json!([director_id, 2]));
    }

    #[test]
    fn a_blank_timeline_keeps_the_native_path() {
        for timeline in [None, Some(String::new()), Some("   ".to_string())] {
            let mut params = video_params("fl2va");
            params.video_timeline_data = timeline.clone();
            let workflow = build(&params, 1, false);
            assert!(
                nodes_of_class(&workflow, "MooshieH3Director").is_empty(),
                "director spliced in for {timeline:?}"
            );
            assert_eq!(nodes_of_class(&workflow, "MiniMaxH3ImageToVideo").len(), 1);
        }
    }

    #[test]
    fn director_wires_exactly_one_model_socket_per_variant() {
        // Both MODEL inputs are lazy and only the one matching `reference_mode`
        // is evaluated. Wiring both would load ~42 GB of DiT twice.
        let workflow = build(&director_params("fl2va"), 1, false);
        let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
        assert!(director["inputs"]["model"].is_array());
        assert!(director["inputs"].get("model_ref2va").is_none());

        let mut params = director_params("ref2va");
        params.video_ref_images = vec!["a.png".to_string()];
        let workflow = build(&params, 1, false);
        let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
        assert!(director["inputs"]["model_ref2va"].is_array());
        assert!(director["inputs"].get("model").is_none());
    }

    #[test]
    fn director_batches_reference_images_into_one_input() {
        // `ref_images` on the Director is a single batched IMAGE, not the native
        // node's nine Autogrow slots, so the uploads chain through `ImageBatch`.
        let mut params = director_params("ref2va");
        params.video_ref_images = vec![
            "a.png".to_string(),
            "b.png".to_string(),
            "  ".to_string(),
            "c.png".to_string(),
        ];
        let workflow = build(&params, 1, false);

        assert_eq!(nodes_of_class(&workflow, "LoadImage").len(), 3);
        assert_eq!(nodes_of_class(&workflow, "ImageBatch").len(), 2);
        let batch_id = {
            let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
            director["inputs"]["ref_images"][0]
                .as_str()
                .expect("ref_images points at a node")
                .to_string()
        };
        // The Director reads the LAST batch in the chain, which is the only one
        // nothing else consumes.
        let last_batch = &workflow[&batch_id];
        assert_eq!(last_batch["class_type"], json!("ImageBatch"));

        // One image needs no batching at all.
        let mut params = director_params("ref2va");
        params.video_ref_images = vec!["only.png".to_string()];
        let workflow = build(&params, 1, false);
        assert!(nodes_of_class(&workflow, "ImageBatch").is_empty());
        let load_id = node_id_of_class(&workflow, "LoadImage");
        let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
        assert_eq!(director["inputs"]["ref_images"], json!([load_id, 0]));

        // fl2va never reads references, so it never uploads them either.
        let workflow = build(&director_params("fl2va"), 1, false);
        assert!(nodes_of_class(&workflow, "LoadImage").is_empty());
        let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
        assert!(director["inputs"].get("ref_images").is_none());
    }

    #[test]
    fn director_audio_replaces_the_decode_only_when_the_timeline_has_audio() {
        // With no audio segments the Director's `combined_audio` is digital
        // silence rather than a passthrough, so the native decode has to stay.
        let workflow = build(&director_params("fl2va"), 1, false);
        let decode_id = node_id_of_class(&workflow, "VAEDecodeAudio");
        let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
        assert_eq!(create_video["inputs"]["audio"], json!([decode_id, 0]));

        let mut params = director_params("fl2va");
        params.video_timeline_custom_audio = true;
        let workflow = build(&params, 1, false);
        assert!(nodes_of_class(&workflow, "VAEDecodeAudio").is_empty());
        let director_id = node_id_of_class(&workflow, "MooshieH3Director");
        let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
        assert_eq!(create_video["inputs"]["audio"], json!([director_id, 3]));
    }

    #[test]
    fn director_motion_and_audio_widgets_track_the_compiled_timeline() {
        let mut params = director_params("fl2va");
        params.video_timeline_custom_motion = true;
        params.video_timeline_custom_audio = true;
        let workflow = build(&params, 1, false);
        let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
        assert_eq!(director["inputs"]["use_custom_motion"], json!(true));
        assert_eq!(director["inputs"]["use_custom_audio"], json!(true));

        let workflow = build(&director_params("fl2va"), 1, false);
        let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
        assert_eq!(director["inputs"]["use_custom_motion"], json!(false));
        assert_eq!(director["inputs"]["use_custom_audio"], json!(false));
    }

    #[test]
    fn director_window_resolves_to_the_native_frame_length() {
        // `resolve_window` reads `start_frame`/`duration_frames` only, then the
        // planner snaps the count onto the 17n+5 grid. The result has to match
        // what the native path would have asked for.
        fn align(mut frames: i64) -> i64 {
            while frames % 17 != 5 {
                frames += 1;
            }
            frames
        }
        for tenths in 10..=150 {
            let seconds = tenths as f64 / 10.0;
            let mut params = director_params("fl2va");
            params.video_duration_seconds = seconds;
            let workflow = build(&params, 1, false);
            let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
            assert_eq!(director["inputs"]["start_frame"], json!(0));
            assert_eq!(director["inputs"]["frame_rate"], json!(24.0));
            let frames = director["inputs"]["duration_frames"]
                .as_i64()
                .expect("duration_frames is an integer");
            assert_eq!(
                align(frames),
                i64::from(compute_h3_frame_length(seconds)),
                "director window disagrees with the native length at {seconds} s"
            );
        }
    }

    #[test]
    fn director_still_composes_with_turbo_and_rife() {
        let mut params = director_params("fl2va");
        params.video_turbo_enabled = true;
        params.video_rife_enabled = true;
        let workflow = build(&params, 1, false);

        // The adapter feeds the Director, and the Director still owns MODEL
        // downstream — taking it from the LoRA would skip the lazy evaluation.
        let lora_id = node_id_of_class(&workflow, "MiniMaxH3TurboLoRA");
        let director_id = node_id_of_class(&workflow, "MooshieH3Director");
        let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
        assert_eq!(director["inputs"]["model"], json!([lora_id, 0]));
        let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
        assert_eq!(scheduler["inputs"]["model"], json!([director_id, 0]));

        let rife_id = node_id_of_class(&workflow, "RIFE VFI");
        let create_video = nodes_of_class(&workflow, "CreateVideo")[0];
        assert_eq!(create_video["inputs"]["images"], json!([rife_id, 0]));
        assert_eq!(create_video["inputs"]["fps"], json!(48.0));
    }

    #[test]
    fn frame_length_snaps_up_to_17n_plus_5() {
        assert_eq!(compute_h3_frame_length(5.0), 124);
        assert_eq!(compute_h3_frame_length(1.0), 39);
        assert_eq!(compute_h3_frame_length(15.0), 362);
        // Robustness at the edges: never below the widget minimum,
        // never above the largest on-grid value <= 3600.
        assert_eq!(compute_h3_frame_length(0.0), 5);
        assert_eq!(compute_h3_frame_length(500.0), 3592);
    }

    #[test]
    fn frame_length_is_always_on_grid() {
        for tenths in 10..=150 {
            let length = compute_h3_frame_length(tenths as f64 / 10.0);
            assert_eq!(
                length % 17,
                5,
                "off-grid length {} for {} s",
                length,
                tenths as f64 / 10.0
            );
        }
    }

    #[test]
    fn dimensions_hit_known_targets() {
        assert_eq!(compute_h3_dimensions("16:9", 0.4), (832, 480));
        assert_eq!(compute_h3_dimensions("9:16", 0.4), (480, 832));
        assert_eq!(compute_h3_dimensions("1:1", 0.4), (640, 640));
        assert_eq!(compute_h3_dimensions("4:3", 0.4), (736, 544));
        assert_eq!(compute_h3_dimensions("3:4", 0.4), (544, 736));
        assert_eq!(compute_h3_dimensions("16:9", 0.6), (1024, 576));
        // Unknown ratios fall back to 16:9.
        assert_eq!(compute_h3_dimensions("bogus", 0.4), (832, 480));
    }

    #[test]
    fn dimensions_accept_literal_pixel_ratios() {
        // "Match image" sends the frame's own dimensions instead of a preset;
        // an exactly-16:9 image must land on the same result as the preset.
        assert_eq!(
            compute_h3_dimensions("1920:1080", 0.4),
            compute_h3_dimensions("16:9", 0.4)
        );
        assert_eq!(compute_h3_dimensions("1000:1000", 0.4), (640, 640));
        // Degenerate pairs fall back rather than dividing by zero.
        assert_eq!(compute_h3_dimensions("1920:0", 0.4), (832, 480));
        assert_eq!(compute_h3_dimensions("-16:9", 0.4), (832, 480));
        assert_eq!(compute_h3_dimensions("16:9:1", 0.4), (832, 480));
    }

    #[test]
    fn dimensions_are_multiples_of_32() {
        for ratio in ["16:9", "9:16", "1:1", "4:3", "3:4"] {
            for mp in [0.2, 0.4, 0.6, 1.0] {
                let (w, h) = compute_h3_dimensions(ratio, mp);
                assert_eq!(w % 32, 0);
                assert_eq!(h % 32, 0);
                assert!(w >= 64 && h >= 64);
            }
        }
    }

    #[test]
    fn build_workflow_dispatches_video_without_finish_workflow() {
        let workflow = crate::templates::build_workflow(&video_params("fl2va"), 42, true);
        assert_eq!(nodes_of_class(&workflow, "MooshieSaveVideo").len(), 1);
        assert!(nodes_of_class(&workflow, "MooshieSaveImage").is_empty());
    }

    #[test]
    fn validate_accepts_valid_video_params() {
        assert!(crate::templates::validate_generation_params(&video_params("fl2va")).is_ok());
    }

    #[test]
    fn validate_rejects_unknown_variant() {
        let mut params = video_params("fl2va");
        params.video_variant = "t2v".to_string();
        assert!(crate::templates::validate_generation_params(&params).is_err());
    }

    #[test]
    fn validate_rejects_missing_model_files() {
        let mut params = video_params("fl2va");
        params.video_clip_model = None;
        let err = crate::templates::validate_generation_params(&params).unwrap_err();
        assert!(err.contains("text encoder"), "unexpected error: {err}");
    }

    #[test]
    fn validate_rejects_non_h3_diffusion_model() {
        let mut params = video_params("fl2va");
        params.video_diffusion_model = Some("wan2.2_t2v_fp8.safetensors".to_string());
        assert!(crate::templates::validate_generation_params(&params).is_err());
    }

    #[test]
    fn validate_rejects_the_h3_image_model() {
        let mut params = video_params("fl2va");
        params.video_diffusion_model =
            Some("minimax_h3_image_pruned_int8_convrot.safetensors".to_string());
        let err = crate::templates::validate_generation_params(&params).unwrap_err();
        assert!(err.contains("image model"), "unexpected error: {err}");
    }

    #[test]
    fn validate_rejects_cross_variant_diffusion_model() {
        let mut params = video_params("fl2va");
        params.video_diffusion_model = Some("minimax_h3_ref2va_nvfp4.safetensors".to_string());
        assert!(crate::templates::validate_generation_params(&params).is_err());
    }

    #[test]
    fn validate_rejects_out_of_range_duration() {
        let mut params = video_params("fl2va");
        params.video_duration_seconds = 0.5;
        assert!(crate::templates::validate_generation_params(&params).is_err());
        params.video_duration_seconds = 16.0;
        assert!(crate::templates::validate_generation_params(&params).is_err());
    }

    #[test]
    fn validate_rejects_ref2va_without_references() {
        let params = video_params("ref2va");
        let err = crate::templates::validate_generation_params(&params).unwrap_err();
        assert!(err.contains("reference image"), "unexpected error: {err}");
    }

    #[test]
    fn validate_accepts_ref2va_without_references_when_timeline_drives() {
        // The Director derives its reference set from the timeline's shot
        // stills and cast photos, so the settings panel's slots are optional.
        let params = director_params("ref2va");
        assert!(crate::templates::validate_generation_params(&params).is_ok());
    }

    #[test]
    fn validate_still_caps_ref2va_references_with_a_timeline() {
        let mut params = director_params("ref2va");
        params.video_ref_images = (0..10).map(|i| format!("ref{i}.png")).collect();
        let err = crate::templates::validate_generation_params(&params).unwrap_err();
        assert!(err.contains("at most 9"), "unexpected error: {err}");
    }

    #[test]
    fn validate_video_ignores_stale_image_mode_flags() {
        // Mode switches can leave image-only toggles set; they must not
        // block video generation (the video arm early-returns).
        let mut params = video_params("fl2va");
        params.style_transfer_enabled = true;
        assert!(crate::templates::validate_generation_params(&params).is_ok());
    }

    #[test]
    fn metadata_json_round_trips_through_the_swarmui_parser() {
        let params = video_params("fl2va");
        let json = video_metadata_json(&params, 42);
        let read = crate::metadata::parse_swarmui_json(&json).expect("parses");

        assert_eq!(
            read.get("positive_prompt").map(String::as_str),
            Some("a red fox running through snow")
        );
        assert_eq!(read.get("seed").map(String::as_str), Some("42"));
        assert_eq!(read.get("mode").map(String::as_str), Some("video"));
    }

    #[test]
    fn save_node_carries_metadata_when_the_node_supports_it() {
        let workflow = build(&video_params("fl2va"), 42, true);
        let save = nodes_of_class(&workflow, "MooshieSaveVideo");
        let sent = save[0]["inputs"]["metadata_json"]
            .as_str()
            .expect("metadata_json is a string");
        assert!(sent.contains("sui_image_params"));
    }

    #[test]
    fn save_node_omits_metadata_when_the_node_is_too_old() {
        let workflow = build(&video_params("fl2va"), 42, false);
        let save = nodes_of_class(&workflow, "MooshieSaveVideo");
        assert!(save[0]["inputs"].get("metadata_json").is_none());
    }

    #[test]
    fn metadata_records_the_resolved_dimensions_and_steps() {
        let params = video_params("fl2va");
        let flat = video_metadata_params(&params, 7);
        let (w, h) = compute_h3_dimensions(&params.video_aspect_ratio, params.video_megapixels);

        assert_eq!(
            flat.get("size").map(String::as_str),
            Some(&format!("{w}x{h}")[..])
        );
        assert_eq!(
            flat.get("steps").map(String::as_str),
            Some(&H3_DEFAULT_STEPS.to_string()[..])
        );
    }

    // -----------------------------------------------------------------
    // Custom-tier: GGUF loader branches and sampler/scheduler overrides
    // -----------------------------------------------------------------

    #[test]
    fn gguf_dit_uses_unet_loader_gguf() {
        let mut params = video_params("fl2va");
        params.video_diffusion_model = Some("minimax_h3_fl2va_w4a8.gguf".to_string());
        let workflow = build(&params, 1, false);
        assert_eq!(nodes_of_class(&workflow, "UnetLoaderGGUF").len(), 1);
        assert!(nodes_of_class(&workflow, "UNETLoader").is_empty());
        let loader = nodes_of_class(&workflow, "UnetLoaderGGUF")[0];
        assert_eq!(
            loader["inputs"]["unet_name"],
            json!("minimax_h3_fl2va_w4a8.gguf")
        );
    }

    #[test]
    fn non_gguf_dit_uses_standard_unet_loader() {
        let mut params = video_params("fl2va");
        params.video_diffusion_model = Some("minimax_h3_fl2va_int8.safetensors".to_string());
        let workflow = build(&params, 1, false);
        assert_eq!(nodes_of_class(&workflow, "UNETLoader").len(), 1);
        assert!(nodes_of_class(&workflow, "UnetLoaderGGUF").is_empty());
    }

    #[test]
    fn gguf_text_encoder_uses_clip_loader_gguf() {
        let mut params = video_params("fl2va");
        params.video_clip_model = Some("qwen3vl_32b_minimax_h3_q4_k_m.gguf".to_string());
        let workflow = build(&params, 1, false);
        assert_eq!(nodes_of_class(&workflow, "CLIPLoaderGGUF").len(), 1);
        assert!(nodes_of_class(&workflow, "CLIPLoader").is_empty());
        let loader = nodes_of_class(&workflow, "CLIPLoaderGGUF")[0];
        assert_eq!(loader["inputs"]["type"], json!("minimax"));
        assert_eq!(
            loader["inputs"]["clip_name"],
            json!("qwen3vl_32b_minimax_h3_q4_k_m.gguf")
        );
    }

    #[test]
    fn non_gguf_text_encoder_uses_standard_clip_loader() {
        let workflow = build(&video_params("fl2va"), 1, false);
        assert_eq!(nodes_of_class(&workflow, "CLIPLoader").len(), 1);
        assert!(nodes_of_class(&workflow, "CLIPLoaderGGUF").is_empty());
    }

    #[test]
    fn custom_sampler_is_forwarded_to_ksampler_select() {
        let mut params = video_params("fl2va");
        params.video_sampler = Some("euler".to_string());
        let workflow = build(&params, 1, false);
        let sampler_select = nodes_of_class(&workflow, "KSamplerSelect")[0];
        assert_eq!(sampler_select["inputs"]["sampler_name"], json!("euler"));
    }

    #[test]
    fn custom_scheduler_is_forwarded_to_basic_scheduler() {
        let mut params = video_params("fl2va");
        params.video_scheduler = Some("beta".to_string());
        let workflow = build(&params, 1, false);
        let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
        assert_eq!(scheduler["inputs"]["scheduler"], json!("beta"));
    }

    #[test]
    fn turbo_overrides_sampler_even_with_custom_sampler_set() {
        let mut params = video_params("fl2va");
        params.video_turbo_enabled = true;
        params.video_sampler = Some("euler".to_string());
        let workflow = build(&params, 1, false);
        // Turbo replaces KSamplerSelect outright; the custom sampler is ignored.
        assert!(nodes_of_class(&workflow, "KSamplerSelect").is_empty());
        assert_eq!(nodes_of_class(&workflow, "MiniMaxH3TurboSampler").len(), 1);
    }

    #[test]
    fn turbo_uses_simple_scheduler_even_with_custom_scheduler_set() {
        let mut params = video_params("fl2va");
        params.video_turbo_enabled = true;
        params.video_scheduler = Some("beta".to_string());
        let workflow = build(&params, 1, false);
        // Turbo always uses "simple" regardless of the custom scheduler field.
        let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
        assert_eq!(scheduler["inputs"]["scheduler"], json!("simple"));
    }

    /// Dev utility for the manual structural probe (not part of the suite).
    /// Writes ready-to-POST /prompt bodies for both variants to the system
    /// temp dir. Run:
    /// `cargo test --manifest-path src-tauri/Cargo.toml print_h3_workflow_json -- --ignored --nocapture`
    #[test]
    #[ignore = "dev utility for the manual ComfyUI structural probe"]
    fn print_h3_workflow_json() {
        for variant in ["fl2va", "ref2va"] {
            let mut params = video_params(variant);
            if variant == "ref2va" {
                params.video_ref_images = vec!["ref_probe.png".to_string()];
            }
            let body = json!({ "prompt": build(&params, 42, true) });
            let path = std::env::temp_dir().join(format!("h3_{variant}_workflow.json"));
            std::fs::write(&path, serde_json::to_string_pretty(&body).unwrap()).unwrap();
            println!("wrote {}", path.display());
        }
    }

    #[test]
    fn explicit_acceleration_overrides_legacy_turbo_and_preserves_old_requests() {
        let mut params = video_params("fl2va");
        params.video_turbo_enabled = true;
        assert_eq!(acceleration(&params), "turbo");
        assert_eq!(
            nodes_of_class(&build(&params, 1, false), "MiniMaxH3TurboLoRA").len(),
            1
        );
        params.video_acceleration = "standard".into();
        let workflow = build(&params, 1, false);
        assert!(nodes_of_class(&workflow, "MiniMaxH3TurboLoRA").is_empty());
        assert!(nodes_of_class(&workflow, "ApplyVDNH3").is_empty());
        assert_eq!(
            nodes_of_class(&workflow, "BasicScheduler")[0]["inputs"]["steps"],
            H3_DEFAULT_STEPS
        );
    }

    #[test]
    fn vdn_uses_its_own_adapter_schedule_and_metadata_despite_stale_turbo_settings() {
        let mut params = video_params("fl2va");
        params.video_acceleration = "vdn".into();
        params.video_turbo_enabled = true;
        params.video_turbo_steps = 4;
        params.video_teacache_enabled = true;
        params.video_sampler = Some("euler".into());
        params.video_scheduler = Some("normal".into());
        let workflow = build(&params, 1, true);
        assert!(nodes_of_class(&workflow, "MiniMaxH3TurboLoRA").is_empty());
        assert!(nodes_of_class(&workflow, "MiniMaxH3TurboSampler").is_empty());
        assert!(nodes_of_class(&workflow, "MiniMaxH3TeaCache").is_empty());
        let patch = nodes_of_class(&workflow, "ApplyVDNH3")[0];
        assert_eq!(patch["inputs"]["apply_turbo_adapter"], true);
        assert_eq!(patch["inputs"]["lora_mode"], "merge");
        assert_eq!(patch["inputs"]["attention_backend"], "grouped");
        let model = json!([node_id_of_class(&workflow, "ApplyVDNH3"), 0]);
        assert_eq!(
            nodes_of_class(&workflow, "BasicGuider")[0]["inputs"]["model"],
            model
        );
        let scheduler = nodes_of_class(&workflow, "BasicScheduler")[0];
        assert_eq!(scheduler["inputs"]["model"], model);
        assert_eq!(scheduler["inputs"]["steps"], 8);
        assert_eq!(scheduler["inputs"]["scheduler"], "beta");
        assert_eq!(
            nodes_of_class(&workflow, "KSamplerSelect")[0]["inputs"]["sampler_name"],
            "er_sde"
        );
        let metadata = video_metadata_params(&params, 1);
        assert_eq!(metadata["sampler"], "er_sde");
        assert_eq!(metadata["scheduler"], "beta");
        assert_eq!(metadata["steps"], "8");
        assert_eq!(metadata["mooshie_video_acceleration"], "vdn");
        assert!(!metadata.contains_key("mooshie_video_turbo"));
    }

    #[test]
    fn vdn_keeps_keyframes_references_timeline_and_audio_routes() {
        for variant in ["fl2va", "ref2va"] {
            for timeline in [false, true] {
                let mut params = if timeline {
                    director_params(variant)
                } else {
                    video_params(variant)
                };
                params.video_acceleration = "vdn".into();
                params.video_first_frame = Some("first.png".into());
                params.video_last_frame = Some("last.png".into());
                params.video_ref_images = vec!["ref.png".into()];
                assert!(super::super::validate_generation_params(&params).is_ok());
                let workflow = build(&params, 42, false);
                let vdn = node_id_of_class(&workflow, "ApplyVDNH3");
                let model = if timeline {
                    let director = nodes_of_class(&workflow, "MooshieH3Director")[0];
                    let input = if variant == "fl2va" {
                        "model"
                    } else {
                        "model_ref2va"
                    };
                    assert_eq!(director["inputs"][input], json!([vdn, 0]));
                    json!([node_id_of_class(&workflow, "MooshieH3Director"), 0])
                } else {
                    json!([vdn, 0])
                };
                assert_eq!(
                    nodes_of_class(&workflow, "BasicGuider")[0]["inputs"]["model"],
                    model
                );
                assert_eq!(
                    nodes_of_class(&workflow, "BasicScheduler")[0]["inputs"]["model"],
                    model
                );
                assert_eq!(nodes_of_class(&workflow, "VAEDecodeAudio").len(), 1);
                assert_eq!(nodes_of_class(&workflow, "MooshieSaveVideo").len(), 1);
            }
        }
    }

    #[test]
    fn vdn_rejects_unsupported_mode_and_gguf_but_standard_keeps_gguf() {
        let mut params = video_params("fl2va");
        params.video_acceleration = "typo".into();
        assert!(super::super::validate_generation_params(&params).is_err());
        params.video_acceleration = "vdn".into();
        params.video_diffusion_model = Some("minimax_h3_fl2va.gguf".into());
        assert!(super::super::validate_generation_params(&params)
            .unwrap_err()
            .contains("GGUF"));
        params.video_acceleration = "standard".into();
        assert!(super::super::validate_generation_params(&params).is_ok());
    }

    fn with_user_loras(mut params: GenerationParams, loras: &[(&str, f64)]) -> GenerationParams {
        params.video_loras = loras
            .iter()
            .map(|&(name, strength)| LoraParam {
                name: name.into(),
                strength_model: strength,
                strength_clip: strength,
            })
            .collect();
        params
    }

    /// `[source id, 0]` of a node's `model` input.
    fn model_source(node: &Value) -> String {
        node["inputs"]["model"][0]
            .as_str()
            .expect("model input is a link")
            .to_string()
    }

    /// The user LoRA nodes, in chain order from the DiT outwards.
    fn user_lora_chain<'a>(workflow: &'a Value, from: &str) -> Vec<(&'a String, &'a Value)> {
        let nodes = workflow.as_object().expect("workflow is an object");
        let mut chain = Vec::new();
        let mut current = from.to_string();
        while let Some((id, node)) = nodes.iter().find(|(_, n)| {
            n["class_type"] == "LoraLoaderModelOnly" && n["inputs"]["model"][0] == current.as_str()
        }) {
            chain.push((id, node));
            current = id.clone();
        }
        chain
    }

    #[test]
    fn user_loras_chain_on_the_dit_before_every_acceleration_mode() {
        let loras = [
            ("h3/orbit.safetensors", 0.8),
            ("h3_antiburn_universal_v1.safetensors", 1.2),
        ];
        let modes: [(&str, &str, &str); 4] = [
            ("standard", "", "BasicGuider"),
            ("turbo", "larryvrh", "MiniMaxH3TurboLoRA"),
            ("turbo", "pdd_fl2va_8", "MiniMaxH3SigmaShift"),
            ("vdn", "", "ApplyVDNH3"),
        ];
        for (acceleration, preset, consumer) in modes {
            let mut params = with_user_loras(video_params("fl2va"), &loras);
            params.video_acceleration = acceleration.into();
            params.video_turbo_preset = preset.into();
            let workflow = build(&params, 7, true);
            let unet_id = node_id_of_class(&workflow, "UNETLoader");
            let chain = user_lora_chain(&workflow, &unet_id);
            // The PDD adapter is a LoraLoaderModelOnly too, the last in the chain.
            let pdd = preset == "pdd_fl2va_8";
            assert_eq!(
                chain.len(),
                if pdd { 3 } else { 2 },
                "{acceleration}/{preset}"
            );
            assert_eq!(chain[0].1["inputs"]["lora_name"], "h3/orbit.safetensors");
            assert_eq!(chain[0].1["inputs"]["strength_model"], 0.8);
            assert_eq!(
                chain[1].1["inputs"]["lora_name"],
                "h3_antiburn_universal_v1.safetensors"
            );
            assert_eq!(chain[1].1["inputs"]["strength_model"], 1.2);
            let last = chain[1].0.clone();

            // Whatever comes next reads the styled model, never the bare DiT.
            let next: Vec<&Value> = workflow
                .as_object()
                .unwrap()
                .values()
                .filter(|n| n["inputs"]["model"][0] == last.as_str())
                .collect();
            assert!(!next.is_empty(), "{acceleration}/{preset}");
            if pdd {
                // The PDD adapter sits between the user LoRAs and the shift.
                let adapter = next[0];
                assert_eq!(adapter["class_type"], "LoraLoaderModelOnly");
                assert_eq!(
                    adapter["inputs"]["lora_name"],
                    lora_preset(&params).unwrap().0
                );
                let shift = nodes_of_class(&workflow, consumer)[0];
                assert_ne!(model_source(shift), unet_id);
            } else {
                assert!(
                    next.iter().any(|n| n["class_type"] == consumer),
                    "{acceleration}/{preset}: {next:?}"
                );
            }
            for node in workflow.as_object().unwrap().values() {
                if node["class_type"] != "LoraLoaderModelOnly" {
                    assert_ne!(
                        node["inputs"]["model"][0],
                        unet_id.as_str(),
                        "{acceleration}/{preset}: {} skips the user LoRAs",
                        node["class_type"]
                    );
                }
            }
        }
    }

    #[test]
    fn user_loras_skip_empty_zero_and_acceleration_adapters() {
        let mut params = with_user_loras(
            video_params("fl2va"),
            &[
                ("", 1.0),
                ("muted.safetensors", 0.0),
                (
                    "loras/MiniMax-H3-FL2VA-Acc-8Step_pruned_comfy.safetensors",
                    1.0,
                ),
                (crate::comfyui::nodes::H3_TURBO_LORA_FILENAME, 1.0),
                ("my_custom_turbo.safetensors", 1.0),
                ("style.safetensors", 0.6),
            ],
        );
        params.video_acceleration = "turbo".into();
        params.video_turbo_lora = Some("sub/my_custom_turbo.safetensors".into());
        let names: Vec<&str> = user_loras(&params)
            .iter()
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(names, ["style.safetensors"]);

        // The custom Turbo LoRA is only an adapter while it is the one in use.
        params.video_turbo_lora = None;
        let names: Vec<&str> = user_loras(&params)
            .iter()
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(names, ["my_custom_turbo.safetensors", "style.safetensors"]);
    }

    #[test]
    fn no_user_loras_leaves_the_graph_unchanged() {
        let params = video_params("ref2va");
        let workflow = build(&params, 3, true);
        assert!(nodes_of_class(&workflow, "LoraLoaderModelOnly").is_empty());
        assert!(!video_metadata_params(&params, 3).contains_key("loras"));
    }

    #[test]
    fn user_loras_are_recorded_in_the_metadata() {
        let params = with_user_loras(
            video_params("fl2va"),
            &[("h3/orbit.safetensors", 0.8), ("off.safetensors", 0.0)],
        );
        let meta = video_metadata_params(&params, 9);
        assert_eq!(meta["loras"], "h3/orbit.safetensors:0.8");
        assert!(video_metadata_json(&params, 9).contains("h3/orbit.safetensors:0.8"));
    }

    #[test]
    fn retake_and_refine_keep_the_user_loras() {
        let params = with_user_loras(video_params("fl2va"), &[("style.safetensors", 0.7)]);
        for workflow in [
            crate::templates::video_retake::build(&params, "draft", "clip.mp4", 0, 24, 8, 1),
            crate::templates::video_refine::build(&params, "draft", "clip.mp4", 512, 288, 8, 0.6),
        ] {
            let unet_id = node_id_of_class(&workflow, "UNETLoader");
            let chain = user_lora_chain(&workflow, &unet_id);
            assert_eq!(chain.len(), 1);
            assert_eq!(chain[0].1["inputs"]["strength_model"], 0.7);
            let shift = nodes_of_class(&workflow, "MiniMaxH3SigmaShift")[0];
            assert_eq!(&model_source(shift), chain[0].0);
        }
    }

    #[test]
    fn video_generation_ignores_stale_novelai_and_image_state() {
        let mut params = video_params("fl2va");
        params.checkpoint = "nai-diffusion-5-full".into();
        params.input_image = Some("stale.png".into());
        params.model_architecture = "mingimage".into();
        params.use_split_model = true;
        params.clip_model = None;
        params.refine_only = true;
        params.upscale_enabled = true;
        params.upscale_method = "seedvr2".into();

        crate::templates::upscale_standalone::rewrite_novelai_request(&mut params)
            .expect("video ignores stale NovelAI checkpoint");
        assert_eq!(params.mode, "video");
        crate::templates::validate_generation_params(&params)
            .expect("video skips stale image architecture validation");
        assert!(crate::architectures::required_node_classes(&params).is_empty());

        let workflow = crate::templates::build_workflow(&params, 42, false);
        assert_eq!(nodes_of_class(&workflow, "MooshieSaveVideo").len(), 1);
    }

    #[test]
    fn sparse_attention_wires_into_h3_and_respects_ref_only_sink() {
        let mut p_spark = video_params("ref2va");
        p_spark.sparse_attention = "spark-attn".into();
        p_spark.sparse_attention_keep_percent = 25.0;
        p_spark.sparse_attention_ref_only = true;
        let wf_spark = build(&p_spark, 11, false);
        let sparse = nodes_of_class(&wf_spark, "BlockSparseAttention");
        assert_eq!(sparse.len(), 1);
        assert_eq!(sparse[0]["inputs"]["selection"], "spark-attn");
        assert_eq!(sparse[0]["inputs"]["selection.keep_percent"], 25.0);
        assert!(sparse[0]["inputs"].get("selection.tau").is_none());
        assert_eq!(sparse[0]["inputs"]["sink_conditioning"], "text_and_audio");
        let sparse_id = node_id_of_class(&wf_spark, "BlockSparseAttention");
        assert_eq!(
            nodes_of_class(&wf_spark, "BasicGuider")[0]["inputs"]["model"],
            json!([sparse_id, 0])
        );
        assert_eq!(
            nodes_of_class(&wf_spark, "BasicScheduler")[0]["inputs"]["model"],
            json!([sparse_id, 0])
        );

        let mut p_vsa = video_params("fl2va");
        p_vsa.sparse_attention = "vsa".into();
        p_vsa.sparse_attention_keep_percent = 10.0;
        p_vsa.sparse_attention_ref_only = false;
        let wf_vsa = build(&p_vsa, 12, false);
        let vsa = nodes_of_class(&wf_vsa, "BlockSparseAttention");
        assert_eq!(vsa.len(), 1);
        assert_eq!(vsa[0]["inputs"]["selection"], "vsa");
        assert_eq!(vsa[0]["inputs"]["selection.keep_percent"], 10.0);
        assert_eq!(vsa[0]["inputs"]["sink_conditioning"], "exact_kv_and_rows");

        let mut ctx_p = video_params("fl2va");
        ctx_p.video_context_windows = true;
        ctx_p.video_context_length = Some(120);
        ctx_p.video_context_overlap = Some(38);
        let wf_ctx = build(&ctx_p, 13, false);
        let ctx = nodes_of_class(&wf_ctx, "MiniMaxH3ContextWindows");
        assert_eq!(ctx.len(), 1);
        assert_eq!(ctx[0]["inputs"]["context_length"], 124);
        assert_eq!(ctx[0]["inputs"]["context_overlap"], 39);
        assert_eq!(ctx[0]["inputs"]["fuse_method"], "pyramid");
        assert_eq!(ctx[0]["inputs"]["freenoise"], true);
        assert_eq!(ctx[0]["inputs"]["split_conds_to_windows"], false);
        assert_eq!(ctx[0]["inputs"]["sequential_steps"], 0);
        assert_eq!(ctx[0]["inputs"]["carry_frames"], 5);
        assert_eq!(snap_h3_context_length(None), 124);
        assert_eq!(snap_h3_context_overlap(None, 124), 39);
        let ctx_id = wf_ctx
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, node)| node["class_type"] == "MiniMaxH3ContextWindows")
            .unwrap()
            .0
            .clone();
        assert_eq!(
            nodes_of_class(&wf_ctx, "BasicScheduler")[0]["inputs"]["model"],
            json!([ctx_id, 0])
        );
        assert_eq!(
            nodes_of_class(&wf_ctx, "BasicGuider")[0]["inputs"]["model"],
            json!([ctx_id, 0])
        );
    }

    #[test]
    fn easycache_and_torch_compile_wire_into_h3_without_stacking_with_teacache() {
        let mut p = video_params("fl2va");
        p.easycache_enabled = true;
        p.easycache_threshold = 0.25;
        p.easycache_start = 0.2;
        p.easycache_end = 0.9;
        p.torch_compile_enabled = true;
        p.torch_compile_backend = "inductor".into();
        p.video_teacache_enabled = false;
        let wf = build(&p, 7, false);
        let ec = nodes_of_class(&wf, "EasyCache");
        let tc = nodes_of_class(&wf, "TorchCompileModel");
        assert_eq!(ec.len(), 1);
        assert_eq!(ec[0]["inputs"]["reuse_threshold"], 0.25);
        assert_eq!(ec[0]["inputs"]["start_percent"], 0.2);
        assert_eq!(ec[0]["inputs"]["end_percent"], 0.9);
        assert_eq!(tc.len(), 1);
        let ec_id = node_id_of_class(&wf, "EasyCache");
        let tc_id = node_id_of_class(&wf, "TorchCompileModel");
        assert_eq!(tc[0]["inputs"]["model"], json!([ec_id, 0]));
        assert_eq!(tc[0]["inputs"]["backend"], "inductor");
        assert_eq!(
            nodes_of_class(&wf, "BasicScheduler")[0]["inputs"]["model"],
            json!([tc_id, 0])
        );

        let mut stacked = p.clone();
        stacked.video_teacache_enabled = true;
        let wf_stacked = build(&stacked, 7, false);
        assert!(nodes_of_class(&wf_stacked, "EasyCache").is_empty());
        assert_eq!(nodes_of_class(&wf_stacked, "MiniMaxH3TeaCache").len(), 1);
        assert_eq!(nodes_of_class(&wf_stacked, "TorchCompileModel").len(), 1);
    }
}
