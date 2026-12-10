//! Comfy Partner Nodes & Comfy Cloud image generation (`https://api.comfy.org`).
//!
//! Calls `https://api.comfy.org` with the caller's Comfy API key (`X-API-KEY`),
//! delivering generated 8-bit PNGs over the standard `comfyui:*` progress and
//! `comfyui:output_image` SSE/event pipeline so gallery persistence, sound alerts,
//! and multi-user ownership behave identically to NovelAI and local ComfyUI.
//!
//! Zero `tauri` imports: compiles cleanly in both `desktop` and `server` builds.

use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use reqwest::multipart::{Form, Part};
use reqwest::Method;
use serde_json::{json, Value};

use crate::cloud::comfy_api::{self, RefTagStyle};
use crate::cloud::video::comfy_h3::ComfyVideoGenerateResponse;
use crate::comfyui::types::GenerationParams;
use crate::error::AppError;
use crate::novelai::EventSink;
use crate::state::AppState;

const MAX_POLL_TIME: Duration = Duration::from_secs(12 * 60);

const GEMINI_NANO_BANANA_21_PATH: &str = "/proxy/vertexai/gemini/gemini-nano-banana-2.1";
const GEMINI_NANO_BANANA_PRO_PATH: &str = "/proxy/vertexai/gemini/gemini-3-pro-image";
const GEMINI_NANO_BANANA_3_PATH: &str = "/proxy/vertexai/gemini/gemini-nano-banana-pro-3";
const FLUX3_IMAGE_PATH: &str = "/proxy/bfl/v1/flux-3-image";
const OPENAI_GENERATIONS_PATH: &str = "/proxy/openai/images/generations";
const OPENAI_EDITS_PATH: &str = "/proxy/openai/images/edits";
const SEEDREAM_IMAGE_PATH: &str = "/proxy/byteplus/api/v3/images/generations";
const GROK_IMAGE_GENERATIONS_PATH: &str = "/proxy/xai/v1/images/generations";
const GROK_IMAGE_EDITS_PATH: &str = "/proxy/xai/v1/images/edits";
const MINIMAX_IMAGE_GENERATIONS_PATH: &str = "/proxy/minimax/v1/images/generations";
const MINIMAX_IMAGE_EDITS_PATH: &str = "/proxy/minimax/v1/images/edits";
const KREA_ASSETS_PATH: &str = "/proxy/krea/assets";

pub const COMFY_PARTNER_PREFIX: &str = "comfy-partner:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComfyImageModel {
    NanoBanana21,
    NanoBananaPro,
    NanoBanana3,
    Flux3Image,
    Flux31Image,
    GptImage26,
    Seedream55,
    GrokImage20,
    MinimaxH3Image,
    QwenImage3Pro,
    Krea3Image,
    CloudFlux2,
    CloudZImageTurbo,
    CloudMageFlow,
    CloudMageFlowTurbo,
}

impl ComfyImageModel {
    pub fn parse(checkpoint: &str) -> Result<Self, AppError> {
        let stripped = checkpoint
            .trim()
            .strip_prefix(COMFY_PARTNER_PREFIX)
            .unwrap_or(checkpoint.trim())
            .to_ascii_lowercase();
        match stripped.as_str() {
            "nano-banana-2.1" | "nano_banana_2_1" => Ok(Self::NanoBanana21),
            "nano-banana-pro" | "nano_banana_pro" => Ok(Self::NanoBananaPro),
            "nano-banana-3" | "nano_banana_3" => Ok(Self::NanoBanana3),
            "flux-3-image" | "flux_3_image" => Ok(Self::Flux3Image),
            "flux-3.1-image" | "flux_3_1_image" => Ok(Self::Flux31Image),
            "gpt-image-2.6" | "gpt_image_2_6" => Ok(Self::GptImage26),
            "seedream-5.5" | "seedream_5_5" => Ok(Self::Seedream55),
            "grok-image-2.0" | "grok_image_2_0" => Ok(Self::GrokImage20),
            "minimax-h3-image" | "minimax_h3_image" => Ok(Self::MinimaxH3Image),
            "qwen-image-3-pro" | "qwen_image_3_pro" => Ok(Self::QwenImage3Pro),
            "krea-3-image" | "krea_3_image" => Ok(Self::Krea3Image),
            "cloud-flux-2" | "cloud_flux_2" => Ok(Self::CloudFlux2),
            "cloud-z-image-turbo" | "cloud_z_image_turbo" => Ok(Self::CloudZImageTurbo),
            "cloud-mage-flow" | "cloud_mage_flow" => Ok(Self::CloudMageFlow),
            "cloud-mage-flow-turbo" | "cloud_mage_flow_turbo" => Ok(Self::CloudMageFlowTurbo),
            other => Err(AppError::InvalidWorkflow(format!(
                "Unknown Comfy Partner image model: {other}"
            ))),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::NanoBanana21 => "comfy-partner:nano-banana-2.1",
            Self::NanoBananaPro => "comfy-partner:nano-banana-pro",
            Self::NanoBanana3 => "comfy-partner:nano-banana-3",
            Self::Flux3Image => "comfy-partner:flux-3-image",
            Self::Flux31Image => "comfy-partner:flux-3.1-image",
            Self::GptImage26 => "comfy-partner:gpt-image-2.6",
            Self::Seedream55 => "comfy-partner:seedream-5.5",
            Self::GrokImage20 => "comfy-partner:grok-image-2.0",
            Self::MinimaxH3Image => "comfy-partner:minimax-h3-image",
            Self::QwenImage3Pro => "comfy-partner:qwen-image-3-pro",
            Self::Krea3Image => "comfy-partner:krea-3-image",
            Self::CloudFlux2 => "comfy-partner:cloud-flux-2",
            Self::CloudZImageTurbo => "comfy-partner:cloud-z-image-turbo",
            Self::CloudMageFlow => "comfy-partner:cloud-mage-flow",
            Self::CloudMageFlowTurbo => "comfy-partner:cloud-mage-flow-turbo",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NanoBanana21 => "Nano Banana 2.1",
            Self::NanoBananaPro => "Nano Banana Pro",
            Self::NanoBanana3 => "Nano Banana 3",
            Self::Flux3Image => "FLUX 3 Image",
            Self::Flux31Image => "FLUX 3.1 Image",
            Self::GptImage26 => "GPT Image 2.6",
            Self::Seedream55 => "Seedream 5.5",
            Self::GrokImage20 => "Grok Image 2.0",
            Self::MinimaxH3Image => "MiniMax H3 Image",
            Self::QwenImage3Pro => "Qwen Image 3 Pro",
            Self::Krea3Image => "Krea 3 Image",
            Self::CloudFlux2 => "Comfy Cloud Flux 2 [Beta]",
            Self::CloudZImageTurbo => "Comfy Cloud Z-Image Turbo [Beta]",
            Self::CloudMageFlow => "Comfy Cloud Mage Flow [Beta]",
            Self::CloudMageFlowTurbo => "Comfy Cloud Mage Flow Turbo [Beta]",
        }
    }

    pub fn max_ref_images(self) -> usize {
        match self {
            Self::NanoBanana21 | Self::NanoBananaPro | Self::NanoBanana3 => 14,
            Self::Flux3Image | Self::Flux31Image | Self::Seedream55 => 10,
            Self::GptImage26 | Self::MinimaxH3Image => 16,
            Self::GrokImage20 | Self::QwenImage3Pro => 3,
            Self::Krea3Image => 8,
            Self::CloudFlux2
            | Self::CloudZImageTurbo
            | Self::CloudMageFlow
            | Self::CloudMageFlowTurbo => 0,
        }
    }
}

#[derive(Debug, Clone)]
struct ImagePlan {
    model: ComfyImageModel,
    prompt: String,
    negative_prompt: String,
    quality: String,
    resolution: String,
    aspect_ratio: String,
    seed_u32: u32,
    batch_size: u32,
    fallback_worker_id: Option<u32>,
    ref_filenames: Vec<String>,
}

fn infer_aspect_ratio(params: &GenerationParams) -> String {
    let explicit = params.comfy_partner_aspect_ratio.trim();
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    let (w, h) = (params.width.max(1) as f64, params.height.max(1) as f64);
    let r = w / h;
    if (r - 1.0).abs() < 0.08 {
        "1:1".into()
    } else if r >= 2.05 {
        "21:9".into()
    } else if r >= 1.62 {
        "16:9".into()
    } else if r >= 1.42 {
        "3:2".into()
    } else if r > 1.05 {
        "4:3".into()
    } else if r <= 0.62 {
        "9:16".into()
    } else if r <= 0.71 {
        "2:3".into()
    } else {
        "3:4".into()
    }
}

fn collect_reference_filenames(params: &GenerationParams, max_refs: usize) -> Vec<String> {
    if max_refs == 0 {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut push_unique = |raw: &str| {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    };
    if matches!(
        params.mode.as_str(),
        "img2img" | "image_edit" | "inpainting"
    ) {
        if let Some(input) = params.input_image.as_deref() {
            push_unique(input);
        }
    }
    for name in &params.edit_reference_images {
        push_unique(name);
    }
    if params.style_ref_enabled {
        if let Some(r1) = params.style_ref_image.as_deref() {
            push_unique(r1);
        }
        if let Some(r2) = params.style_ref_image_2.as_deref() {
            push_unique(r2);
        }
    }
    out.truncate(max_refs);
    out
}

fn build_plan(params: &GenerationParams, resolved_seed: i64) -> Result<ImagePlan, AppError> {
    if params.mode == "video" {
        return Err(AppError::InvalidWorkflow(
            "Partner image models require an image generation mode.".into(),
        ));
    }
    let model = ComfyImageModel::parse(&params.checkpoint)?;
    let prompt_raw = params.positive_prompt.trim();
    if prompt_raw.is_empty() {
        return Err(AppError::InvalidWorkflow(
            "Enter a prompt describing the image before generating.".into(),
        ));
    }
    let ref_filenames = collect_reference_filenames(params, model.max_ref_images());
    let prompt = match model {
        ComfyImageModel::MinimaxH3Image | ComfyImageModel::QwenImage3Pro => {
            if ref_filenames.is_empty() {
                prompt_raw.to_string()
            } else {
                comfy_api::resolve_ref_tags(
                    prompt_raw,
                    ref_filenames.len(),
                    RefTagStyle::SpaceOneBased,
                )?
            }
        }
        ComfyImageModel::Krea3Image => {
            if ref_filenames.is_empty() {
                prompt_raw.to_string()
            } else {
                comfy_api::resolve_ref_tags(
                    prompt_raw,
                    ref_filenames.len(),
                    RefTagStyle::LowerSpaceOneBased,
                )?
            }
        }
        _ => prompt_raw.to_string(),
    };

    let seed_u32 = u32::try_from(resolved_seed.rem_euclid(i64::from(u32::MAX) + 1)).unwrap_or(42);
    let batch_size = params.batch_size.clamp(1, 4);

    Ok(ImagePlan {
        model,
        prompt,
        negative_prompt: params.negative_prompt.trim().to_string(),
        quality: params.comfy_partner_quality.trim().to_ascii_lowercase(),
        resolution: params.comfy_partner_resolution.trim().to_ascii_lowercase(),
        aspect_ratio: infer_aspect_ratio(params),
        seed_u32,
        batch_size,
        fallback_worker_id: params.target_worker,
        ref_filenames,
    })
}

fn explicit_ratio(aspect: &str, default: &str) -> String {
    if aspect.is_empty() || aspect.eq_ignore_ascii_case("auto") {
        default.to_string()
    } else {
        aspect.to_string()
    }
}

fn build_gemini_body(
    plan: &ImagePlan,
    ref_b64_pngs: &[String],
    thinking_level: Option<&str>,
) -> Value {
    let mut parts: Vec<Value> = ref_b64_pngs
        .iter()
        .map(|b64| {
            json!({
                "inlineData": {
                    "mimeType": "image/png",
                    "data": b64,
                }
            })
        })
        .collect();
    parts.push(json!({ "text": plan.prompt }));

    let image_size = match plan.resolution.as_str() {
        "2k" => "2K",
        "4k" => "4K",
        "8k" => "8K",
        _ => "1K",
    };
    let mut image_config = json!({ "imageSize": image_size });
    if !plan.aspect_ratio.eq_ignore_ascii_case("auto") && !plan.aspect_ratio.is_empty() {
        image_config["aspectRatio"] = json!(plan.aspect_ratio);
    }

    let mut gen_cfg = json!({
        "responseModalities": ["TEXT", "IMAGE"],
        "imageConfig": image_config,
    });
    if let Some(level) = thinking_level {
        gen_cfg["thinkingConfig"] = json!({ "thinkingLevel": level });
    }
    json!({
        "contents": [{ "role": "user", "parts": parts }],
        "generationConfig": gen_cfg,
    })
}

fn build_flux3_image_body(plan: &ImagePlan, ref_urls: &[String]) -> Value {
    // Strictly obeys Pydantic ConfigDict(extra="forbid") on Flux3ImageRequest: NO seed.
    let res = match plan.resolution.as_str() {
        "768sq" | "768" => "768sq",
        "1.5k" => "1.5k",
        "2k" => "2k",
        "4k" => "4k",
        _ => "1k",
    };
    let mut body = json!({
        "prompt": plan.prompt,
        "aspect_ratio": explicit_ratio(&plan.aspect_ratio, "1:1"),
        "resolution": res,
        "grounding": true,
        "safety_tolerance": 4,
    });
    if !ref_urls.is_empty() {
        body["images"] = json!(ref_urls);
    }
    body
}

fn build_flux31_image_body(plan: &ImagePlan, ref_urls: &[String]) -> Value {
    // Strictly obeys Pydantic ConfigDict(extra="forbid") on Flux31ImageRequest: NO seed.
    let mode = if plan.quality == "fast" {
        "fast"
    } else {
        "quality"
    };
    let resolution = match plan.resolution.as_str() {
        "1.5k" => "2MP",
        "2k" => "4MP",
        "2.5k" => "8MP",
        "3.5k" => "12MP",
        "4k" => "16MP",
        _ => "1MP",
    };
    let aspect =
        if plan.aspect_ratio.trim().is_empty() || plan.aspect_ratio.eq_ignore_ascii_case("auto") {
            "auto"
        } else {
            plan.aspect_ratio.as_str()
        };
    let mut body = json!({
        "prompt": plan.prompt,
        "mode": mode,
        "aspect_ratio": aspect,
        "resolution": resolution,
        "grounding": "auto",
        "safety_tolerance": 4,
        "output_format": "png",
    });
    if !ref_urls.is_empty() {
        body["images"] = json!(ref_urls);
    }
    body
}

fn gpt_image_size(aspect: &str, resolution: &str) -> &'static str {
    let hi = resolution == "2k";
    match aspect {
        "16:9" | "3:2" | "4:3" | "21:9" => {
            if hi {
                "2048x1152"
            } else {
                "1536x1024"
            }
        }
        "9:16" | "2:3" | "3:4" => {
            if hi {
                "1152x2048"
            } else {
                "1024x1536"
            }
        }
        _ => {
            if hi {
                "2048x2048"
            } else {
                "1024x1024"
            }
        }
    }
}

fn gpt_quality(raw: &str) -> &'static str {
    match raw {
        "low" => "low",
        "high" => "high",
        _ => "medium",
    }
}

fn build_gpt_image_json_body(plan: &ImagePlan) -> Value {
    json!({
        "model": "gpt-image-2.6-flare",
        "prompt": plan.prompt,
        "quality": gpt_quality(&plan.quality),
        "background": "opaque",
        "n": plan.batch_size,
        "size": gpt_image_size(&plan.aspect_ratio, &plan.resolution),
        "moderation": "low",
    })
}

fn seedream_dimensions(aspect: &str, resolution: &str) -> String {
    let is_4k = resolution == "4k";
    let (w, h) = match (aspect, is_4k) {
        ("16:9", false) => (2560, 1440),
        ("16:9", true) => (3840, 2160),
        ("9:16", false) => (1440, 2560),
        ("9:16", true) => (2160, 3840),
        ("4:3", false) => (2304, 1728),
        ("4:3", true) => (3264, 2448),
        ("3:4", false) => (1728, 2304),
        ("3:4", true) => (2448, 3264),
        ("3:2", false) => (2496, 1664),
        ("3:2", true) => (3504, 2336),
        ("2:3", false) => (1664, 2496),
        ("2:3", true) => (2336, 3504),
        ("21:9", false) => (3024, 1296),
        ("21:9", true) => (4368, 1872),
        (_, false) => (2048, 2048),
        (_, true) => (2880, 2880),
    };
    format!("{w}x{h}")
}

fn build_seedream_body(plan: &ImagePlan, ref_urls: &[String]) -> Value {
    let mut body = json!({
        "model": "seedream-5-5-261028",
        "prompt": plan.prompt,
        "size": seedream_dimensions(&plan.aspect_ratio, &plan.resolution),
        "seed": plan.seed_u32,
        "watermark": false,
        "output_format": "png",
    });
    if !ref_urls.is_empty() {
        body["image"] = json!(ref_urls);
    }
    body
}

fn build_grok_image_body(plan: &ImagePlan, ref_data_uris: &[String]) -> (&'static str, Value) {
    let res = if plan.resolution == "2k" { "2k" } else { "1k" };
    let quality = if plan.quality == "low" {
        "low"
    } else {
        "medium"
    };
    if ref_data_uris.is_empty() {
        (
            GROK_IMAGE_GENERATIONS_PATH,
            json!({
                "model": "grok-imagine-image-2.0",
                "prompt": plan.prompt,
                "aspect_ratio": explicit_ratio(&plan.aspect_ratio, "1:1"),
                "resolution": res,
                "quality": quality,
                "response_format": "url",
                "seed": plan.seed_u32,
                "n": plan.batch_size,
            }),
        )
    } else {
        let mut body = json!({
            "model": "grok-imagine-image-2.0",
            "prompt": plan.prompt,
            "images": ref_data_uris.iter().map(|url| json!({ "url": url })).collect::<Vec<_>>(),
            "resolution": res,
            "quality": quality,
            "response_format": "url",
            "seed": plan.seed_u32,
            "n": plan.batch_size,
        });
        if !plan.aspect_ratio.eq_ignore_ascii_case("auto") && !plan.aspect_ratio.is_empty() {
            body["aspect_ratio"] = json!(plan.aspect_ratio);
        }
        (GROK_IMAGE_EDITS_PATH, body)
    }
}

fn build_minimax_image_body(plan: &ImagePlan, ref_urls: &[String]) -> (&'static str, Value) {
    let area = if plan.resolution == "4k" { "4K" } else { "2K" };
    let ratio =
        if plan.aspect_ratio.trim().is_empty() || plan.aspect_ratio.eq_ignore_ascii_case("auto") {
            "auto"
        } else {
            plan.aspect_ratio.as_str()
        };
    if ref_urls.is_empty() {
        (
            MINIMAX_IMAGE_GENERATIONS_PATH,
            json!({
                "model": "MiniMax-H3-Image",
                "prompt": plan.prompt,
                "area": area,
                "aspect_ratio": ratio,
                "disable_prompt_enhanced": false,
                "output_format": "png",
            }),
        )
    } else {
        (
            MINIMAX_IMAGE_EDITS_PATH,
            json!({
                "model": "MiniMax-H3-Image",
                "prompt": plan.prompt,
                "images": ref_urls.iter().map(|url| json!({ "image_url": url })).collect::<Vec<_>>(),
                "area": area,
                "aspect_ratio": ratio,
                "output_format": "png",
            }),
        )
    }
}

fn qwen_size_string(aspect: &str, resolution: &str) -> String {
    let high = resolution == "2k";
    let (w, h) = match (aspect, high) {
        ("16:9", false) => (1664, 928),
        ("16:9", true) => (2304, 1296),
        ("9:16", false) => (928, 1664),
        ("9:16", true) => (1296, 2304),
        ("4:3", false) => (1472, 1104),
        ("4:3", true) => (2048, 1536),
        ("3:4", false) => (1104, 1472),
        ("3:4", true) => (1536, 2048),
        ("3:2", false) => (1584, 1056),
        ("3:2", true) => (2160, 1440),
        ("2:3", false) => (1056, 1584),
        ("2:3", true) => (1440, 2160),
        ("21:9", _) => (2100, 900),
        (_, true) => (2048, 2048),
        (_, false) => (1328, 1328),
    };
    format!("{w}*{h}")
}

fn build_qwen_router_body(plan: &ImagePlan, ref_data_uris: &[String]) -> Value {
    let mut content: Vec<Value> = ref_data_uris
        .iter()
        .map(|uri| json!({ "image": uri }))
        .collect();
    content.push(json!({ "text": plan.prompt }));

    let mut parameters = json!({
        "size": qwen_size_string(&plan.aspect_ratio, &plan.resolution),
        "n": plan.batch_size,
        "seed": plan.seed_u32,
        "prompt_extend": true,
        "watermark": false,
    });
    if !plan.negative_prompt.is_empty() {
        parameters["negative_prompt"] = json!(plan.negative_prompt);
    }

    json!({
        "model": "qwen-image-3.0-pro",
        "input": {
            "messages": [{ "role": "user", "content": content }],
        },
        "parameters": parameters,
    })
}

fn build_krea3_router_body(plan: &ImagePlan, ref_urls: &[String]) -> Value {
    let res = if plan.resolution == "2k" { "2k" } else { "1k" };
    let mut body = json!({
        "prompt": plan.prompt,
        "thinking_mode": "fast",
        "resolution": res,
        "seed": plan.seed_u32,
    });
    if !plan.aspect_ratio.eq_ignore_ascii_case("auto") && !plan.aspect_ratio.is_empty() {
        body["aspect_ratio"] = json!(plan.aspect_ratio);
    }
    if !ref_urls.is_empty() {
        body["image_urls"] = json!(ref_urls);
    }
    body
}

fn comfy_cloud_image_ratio(aspect: &str) -> &'static str {
    match aspect {
        "16:9" | "21:9" => "16:9",
        "9:16" => "9:16",
        "4:3" => "4:3",
        "3:4" => "3:4",
        "3:2" => "3:2",
        "2:3" => "2:3",
        _ => "1:1",
    }
}

fn build_comfy_cloud_image_body(plan: &ImagePlan, seed: u32) -> Value {
    let workflow = match plan.model {
        ComfyImageModel::CloudFlux2 => "flux-2/text-to-image",
        ComfyImageModel::CloudZImageTurbo => "z-image-turbo/text-to-image",
        ComfyImageModel::CloudMageFlow => "mage-flow/text-to-image",
        ComfyImageModel::CloudMageFlowTurbo => "mage-flow-turbo/text-to-image",
        _ => unreachable!(),
    };
    let megapixels = if plan.resolution == "2k" { 2.0 } else { 1.0 };
    let mut inputs = json!({
        "prompt": plan.prompt,
        "aspect_ratio": comfy_cloud_image_ratio(&plan.aspect_ratio),
        "megapixels": megapixels,
        "seed": seed,
    });
    if matches!(
        plan.model,
        ComfyImageModel::CloudMageFlow | ComfyImageModel::CloudMageFlowTurbo
    ) {
        inputs["negative_prompt"] = json!(plan.negative_prompt);
    } else if plan.model == ComfyImageModel::CloudFlux2 {
        inputs["turbo"] = json!(plan.quality == "turbo");
    }
    json!({
        "workflow": workflow,
        "inputs": inputs,
    })
}

async fn read_png_bytes(
    state: &AppState,
    filename: &str,
    fallback_worker_id: Option<u32>,
) -> Result<Vec<u8>, AppError> {
    let raw = comfy_api::read_input_image_bytes(state, filename, fallback_worker_id).await?;
    comfy_api::ensure_png_bytes(raw)
}

async fn upload_krea_asset(
    state: &AppState,
    api_key: &str,
    filename: &str,
    fallback_worker_id: Option<u32>,
) -> Result<String, AppError> {
    let png = read_png_bytes(state, filename, fallback_worker_id).await?;
    let part = Part::bytes(png)
        .file_name("image.png")
        .mime_str("image/png")
        .map_err(|e| AppError::Other(format!("Failed preparing Krea asset upload: {e}")))?;
    let form = Form::new().part("file", part);
    let resp = comfy_api::api_multipart_request(
        &state.http_client,
        KREA_ASSETS_PATH,
        api_key,
        form,
        comfy_api::SUBMIT_TIMEOUT,
        comfy_api::MAX_JSON_BYTES,
    )
    .await?;
    resp["image_url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| AppError::Other("Krea asset upload did not return an image_url.".into()))
}

async fn download_validated_image(
    state: &AppState,
    url: &str,
    api_key: &str,
    is_comfy_cloud: bool,
) -> Result<Vec<u8>, AppError> {
    let (clean_url, attach_auth) = if is_comfy_cloud {
        comfy_api::validate_comfy_cloud_output_url(url, "image")?
    } else {
        comfy_api::validate_https_cdn_url(url, "image")?
    };
    let bytes = comfy_api::download_bytes(
        &state.http_client,
        &clean_url,
        attach_auth,
        api_key,
        comfy_api::IMAGE_DOWNLOAD_TIMEOUT,
        comfy_api::MAX_IMAGE_DOWNLOAD_BYTES,
        "image",
    )
    .await?;
    comfy_api::ensure_png_bytes(bytes)
}

async fn generate_single_or_batch(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    api_key: &str,
    plan: &ImagePlan,
) -> Result<Vec<Vec<u8>>, AppError> {
    let label = plan.model.label();
    comfy_api::emit_progress(sink, prompt_id, label, 5);

    match plan.model {
        ComfyImageModel::NanoBanana21
        | ComfyImageModel::NanoBananaPro
        | ComfyImageModel::NanoBanana3 => {
            let mut b64_refs = Vec::with_capacity(plan.ref_filenames.len());
            for name in &plan.ref_filenames {
                let png = read_png_bytes(state, name, plan.fallback_worker_id).await?;
                b64_refs.push(STANDARD.encode(&png));
            }
            let (path, thinking_level) = match plan.model {
                ComfyImageModel::NanoBanana21 => (GEMINI_NANO_BANANA_21_PATH, Some("MINIMAL")),
                ComfyImageModel::NanoBanana3 => (
                    GEMINI_NANO_BANANA_3_PATH,
                    Some(match plan.quality.as_str() {
                        "minimal" => "MINIMAL",
                        "high" => "HIGH",
                        _ => "MEDIUM",
                    }),
                ),
                _ => (GEMINI_NANO_BANANA_PRO_PATH, None),
            };
            let body = build_gemini_body(plan, &b64_refs, thinking_level);
            let mut out = Vec::with_capacity(plan.batch_size as usize);
            for i in 0..plan.batch_size {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    return Err(AppError::Other("Generation cancelled.".into()));
                }
                comfy_api::emit_progress(
                    sink,
                    prompt_id,
                    label,
                    15 + ((i * 75) / plan.batch_size.max(1)),
                );
                let resp = comfy_api::api_json_request_limit(
                    &state.http_client,
                    Method::POST,
                    path,
                    api_key,
                    Some(&body),
                    comfy_api::SUBMIT_TIMEOUT,
                    comfy_api::MAX_INLINE_JSON_BYTES,
                )
                .await?;
                if let Some(reason) = resp["promptFeedback"]["blockReason"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                {
                    return Err(AppError::Other(format!("{label} blocked: {reason}")));
                }
                let parts = resp["candidates"][0]["content"]["parts"]
                    .as_array()
                    .ok_or_else(|| {
                        AppError::Other(format!("{label} returned no content parts."))
                    })?;
                let mut found: Option<Vec<u8>> = None;
                for part in parts {
                    if part["thought"].as_bool() == Some(true) {
                        continue;
                    }
                    if let Some(b64) = part["inlineData"]["data"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                    {
                        let decoded = STANDARD.decode(b64).map_err(|e| {
                            AppError::Other(format!("Failed decoding {label} image: {e}"))
                        })?;
                        found = Some(comfy_api::ensure_png_bytes(decoded)?);
                        break;
                    }
                    if let Some(uri) = part["fileData"]["fileUri"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                    {
                        found = Some(download_validated_image(state, uri, api_key, false).await?);
                        break;
                    }
                }
                let img = found.ok_or_else(|| {
                    AppError::Other(format!("{label} completed without returning an image."))
                })?;
                out.push(img);
            }
            Ok(out)
        }
        ComfyImageModel::Flux3Image => {
            let mut ref_urls = Vec::with_capacity(plan.ref_filenames.len());
            for name in &plan.ref_filenames {
                ref_urls.push(
                    comfy_api::upload_input_image(state, api_key, name, plan.fallback_worker_id)
                        .await?,
                );
            }
            let body = build_flux3_image_body(plan, &ref_urls);
            let mut out = Vec::with_capacity(plan.batch_size as usize);
            for i in 0..plan.batch_size {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    return Err(AppError::Other("Generation cancelled.".into()));
                }
                let initial = comfy_api::api_json_request(
                    &state.http_client,
                    Method::POST,
                    FLUX3_IMAGE_PATH,
                    api_key,
                    Some(&body),
                    comfy_api::SUBMIT_TIMEOUT,
                )
                .await?;
                let polling_url = initial["polling_url"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        AppError::Other("FLUX 3 Image did not return a polling_url.".into())
                    })?;
                let ready = comfy_api::poll_bfl_result(
                    state,
                    sink,
                    prompt_id,
                    label,
                    api_key,
                    polling_url,
                    Duration::from_secs(3),
                    MAX_POLL_TIME,
                    3,
                )
                .await?;
                let url = ready["result"]["sample"].as_str().ok_or_else(|| {
                    AppError::Other("FLUX 3 Image completed without returning a sample URL.".into())
                })?;
                comfy_api::emit_progress(
                    sink,
                    prompt_id,
                    label,
                    20 + (((i + 1) * 70) / plan.batch_size.max(1)),
                );
                out.push(download_validated_image(state, url, api_key, false).await?);
            }
            Ok(out)
        }
        ComfyImageModel::Flux31Image => {
            let mut ref_urls = Vec::with_capacity(plan.ref_filenames.len());
            for name in &plan.ref_filenames {
                ref_urls.push(
                    comfy_api::upload_input_image(state, api_key, name, plan.fallback_worker_id)
                        .await?,
                );
            }
            let body = build_flux31_image_body(plan, &ref_urls);
            let mut out = Vec::with_capacity(plan.batch_size as usize);
            for i in 0..plan.batch_size {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    return Err(AppError::Other("Generation cancelled.".into()));
                }
                let resp = comfy_api::router_op(
                    state,
                    sink,
                    prompt_id,
                    label,
                    "bfl/flux-3.1-image",
                    &body,
                    api_key,
                    MAX_POLL_TIME,
                    comfy_api::MAX_JSON_BYTES,
                )
                .await?;
                let url = resp["result"]["sample"].as_str().ok_or_else(|| {
                    AppError::Other(
                        "FLUX 3.1 Image completed without returning a sample URL.".into(),
                    )
                })?;
                comfy_api::emit_progress(
                    sink,
                    prompt_id,
                    label,
                    20 + (((i + 1) * 70) / plan.batch_size.max(1)),
                );
                out.push(download_validated_image(state, url, api_key, false).await?);
            }
            Ok(out)
        }
        ComfyImageModel::GptImage26 => {
            comfy_api::emit_progress(sink, prompt_id, label, 25);
            let resp = if plan.ref_filenames.is_empty() {
                let body = build_gpt_image_json_body(plan);
                comfy_api::api_json_request_limit(
                    &state.http_client,
                    Method::POST,
                    OPENAI_GENERATIONS_PATH,
                    api_key,
                    Some(&body),
                    comfy_api::SUBMIT_TIMEOUT,
                    comfy_api::MAX_INLINE_JSON_BYTES,
                )
                .await?
            } else {
                let mut form = Form::new()
                    .text("model", "gpt-image-2.6-flare")
                    .text("prompt", plan.prompt.clone())
                    .text("quality", gpt_quality(&plan.quality).to_string())
                    .text("background", "opaque")
                    .text("n", plan.batch_size.to_string())
                    .text(
                        "size",
                        gpt_image_size(&plan.aspect_ratio, &plan.resolution).to_string(),
                    )
                    .text("moderation", "low");
                let single = plan.ref_filenames.len() == 1;
                let field_name = if single { "image" } else { "image[]" };
                for (i, name) in plan.ref_filenames.iter().enumerate() {
                    let png = read_png_bytes(state, name, plan.fallback_worker_id).await?;
                    let part = Part::bytes(png)
                        .file_name(format!("image_{i}.png"))
                        .mime_str("image/png")
                        .map_err(|e| AppError::Other(format!("Failed building edit form: {e}")))?;
                    form = form.part(field_name, part);
                }
                comfy_api::api_multipart_request(
                    &state.http_client,
                    OPENAI_EDITS_PATH,
                    api_key,
                    form,
                    comfy_api::SUBMIT_TIMEOUT,
                    comfy_api::MAX_INLINE_JSON_BYTES,
                )
                .await?
            };
            let items = resp["data"]
                .as_array()
                .ok_or_else(|| AppError::Other("GPT Image 2.6 returned no image data.".into()))?;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                if let Some(b64) = item["b64_json"].as_str().filter(|s| !s.is_empty()) {
                    let bytes = STANDARD.decode(b64).map_err(|e| {
                        AppError::Other(format!("Failed decoding GPT Image base64: {e}"))
                    })?;
                    out.push(comfy_api::ensure_png_bytes(bytes)?);
                } else if let Some(url) = item["url"].as_str().filter(|s| !s.is_empty()) {
                    out.push(download_validated_image(state, url, api_key, false).await?);
                }
            }
            if out.is_empty() {
                return Err(AppError::Other(
                    "GPT Image 2.6 completed without returning any images.".into(),
                ));
            }
            Ok(out)
        }
        ComfyImageModel::Seedream55 => {
            let mut ref_urls = Vec::with_capacity(plan.ref_filenames.len());
            for name in &plan.ref_filenames {
                ref_urls.push(
                    comfy_api::upload_input_image(state, api_key, name, plan.fallback_worker_id)
                        .await?,
                );
            }
            let mut out = Vec::with_capacity(plan.batch_size as usize);
            for i in 0..plan.batch_size {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    return Err(AppError::Other("Generation cancelled.".into()));
                }
                let mut iter_plan = plan.clone();
                iter_plan.seed_u32 = plan.seed_u32.wrapping_add(i);
                let body = build_seedream_body(&iter_plan, &ref_urls);
                comfy_api::emit_progress(
                    sink,
                    prompt_id,
                    label,
                    20 + ((i * 70) / plan.batch_size.max(1)),
                );
                let resp = comfy_api::api_json_request(
                    &state.http_client,
                    Method::POST,
                    SEEDREAM_IMAGE_PATH,
                    api_key,
                    Some(&body),
                    comfy_api::SUBMIT_TIMEOUT,
                )
                .await?;
                let items = resp["data"].as_array().ok_or_else(|| {
                    AppError::Other("Seedream 5.5 returned no image data.".into())
                })?;
                for item in items {
                    if let Some(url) = item["url"].as_str().filter(|s| !s.is_empty()) {
                        out.push(download_validated_image(state, url, api_key, false).await?);
                    }
                }
            }
            if out.is_empty() {
                return Err(AppError::Other(
                    "Seedream 5.5 completed without returning any images.".into(),
                ));
            }
            Ok(out)
        }
        ComfyImageModel::GrokImage20 => {
            let mut data_uris = Vec::with_capacity(plan.ref_filenames.len());
            for name in &plan.ref_filenames {
                let png = read_png_bytes(state, name, plan.fallback_worker_id).await?;
                data_uris.push(format!("data:image/png;base64,{}", STANDARD.encode(&png)));
            }
            let (path, body) = build_grok_image_body(plan, &data_uris);
            comfy_api::emit_progress(sink, prompt_id, label, 25);
            let resp = comfy_api::api_json_request(
                &state.http_client,
                Method::POST,
                path,
                api_key,
                Some(&body),
                comfy_api::SUBMIT_TIMEOUT,
            )
            .await?;
            let items = resp["data"]
                .as_array()
                .ok_or_else(|| AppError::Other("Grok Image 2.0 returned no image data.".into()))?;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                if let Some(url) = item["url"].as_str().filter(|s| !s.is_empty()) {
                    out.push(download_validated_image(state, url, api_key, false).await?);
                }
            }
            if out.is_empty() {
                return Err(AppError::Other(
                    "Grok Image 2.0 completed without returning any images.".into(),
                ));
            }
            Ok(out)
        }
        ComfyImageModel::MinimaxH3Image => {
            let mut ref_urls = Vec::with_capacity(plan.ref_filenames.len());
            for name in &plan.ref_filenames {
                ref_urls.push(
                    comfy_api::upload_input_image(state, api_key, name, plan.fallback_worker_id)
                        .await?,
                );
            }
            let (path, body) = build_minimax_image_body(plan, &ref_urls);
            let mut out = Vec::with_capacity(plan.batch_size as usize);
            for i in 0..plan.batch_size {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    return Err(AppError::Other("Generation cancelled.".into()));
                }
                comfy_api::emit_progress(
                    sink,
                    prompt_id,
                    label,
                    20 + ((i * 70) / plan.batch_size.max(1)),
                );
                let resp = comfy_api::api_json_request(
                    &state.http_client,
                    Method::POST,
                    path,
                    api_key,
                    Some(&body),
                    comfy_api::SUBMIT_TIMEOUT,
                )
                .await?;
                let url = resp["data"][0]["url"].as_str().ok_or_else(|| {
                    AppError::Other(
                        "MiniMax H3 Image completed without returning an image URL.".into(),
                    )
                })?;
                out.push(download_validated_image(state, url, api_key, false).await?);
            }
            Ok(out)
        }
        ComfyImageModel::QwenImage3Pro => {
            let mut data_uris = Vec::with_capacity(plan.ref_filenames.len());
            for name in &plan.ref_filenames {
                let png = read_png_bytes(state, name, plan.fallback_worker_id).await?;
                data_uris.push(format!("data:image/png;base64,{}", STANDARD.encode(&png)));
            }
            let body = build_qwen_router_body(plan, &data_uris);
            let resp = comfy_api::router_op(
                state,
                sink,
                prompt_id,
                label,
                "qwen/qwen-image-3.0-pro",
                &body,
                api_key,
                MAX_POLL_TIME,
                comfy_api::MAX_INLINE_JSON_BYTES,
            )
            .await?;
            let choices = resp["output"]["choices"]
                .as_array()
                .ok_or_else(|| AppError::Other("Qwen Image 3 Pro returned no choices.".into()))?;
            let mut out = Vec::new();
            for choice in choices {
                if let Some(items) = choice["message"]["content"].as_array() {
                    for item in items {
                        if let Some(url) = item["image"].as_str().filter(|s| !s.is_empty()) {
                            out.push(download_validated_image(state, url, api_key, false).await?);
                        }
                    }
                }
            }
            if out.is_empty() {
                return Err(AppError::Other(
                    "Qwen Image 3 Pro completed without returning any image URLs.".into(),
                ));
            }
            Ok(out)
        }
        ComfyImageModel::Krea3Image => {
            let mut ref_urls = Vec::with_capacity(plan.ref_filenames.len());
            for name in &plan.ref_filenames {
                ref_urls
                    .push(upload_krea_asset(state, api_key, name, plan.fallback_worker_id).await?);
            }
            let mut out = Vec::with_capacity(plan.batch_size as usize);
            for i in 0..plan.batch_size {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    return Err(AppError::Other("Generation cancelled.".into()));
                }
                let mut iter_plan = plan.clone();
                iter_plan.seed_u32 = plan.seed_u32.wrapping_add(i);
                let body = build_krea3_router_body(&iter_plan, &ref_urls);
                let resp = comfy_api::router_op(
                    state,
                    sink,
                    prompt_id,
                    label,
                    "krea/krea-3",
                    &body,
                    api_key,
                    MAX_POLL_TIME,
                    comfy_api::MAX_JSON_BYTES,
                )
                .await?;
                let url = resp["result"]["urls"][0].as_str().ok_or_else(|| {
                    AppError::Other("Krea 3 Image completed without returning an image URL.".into())
                })?;
                out.push(download_validated_image(state, url, api_key, false).await?);
            }
            Ok(out)
        }
        ComfyImageModel::CloudFlux2
        | ComfyImageModel::CloudZImageTurbo
        | ComfyImageModel::CloudMageFlow
        | ComfyImageModel::CloudMageFlowTurbo => {
            let mut out = Vec::with_capacity(plan.batch_size as usize);
            for i in 0..plan.batch_size {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    return Err(AppError::Other("Generation cancelled.".into()));
                }
                let body = build_comfy_cloud_image_body(plan, plan.seed_u32.wrapping_add(i));
                let (url, _) = comfy_api::submit_and_poll_comfy_cloud(
                    state,
                    Some((sink, prompt_id, label)),
                    prompt_id,
                    api_key,
                    &body,
                    Duration::from_secs(3),
                    MAX_POLL_TIME,
                    3,
                    "image",
                )
                .await?;
                out.push(download_validated_image(state, &url, api_key, true).await?);
            }
            Ok(out)
        }
    }
}

async fn deliver_image(sink: &EventSink, prompt_id: &str, png: &[u8]) {
    let mut frame = Vec::with_capacity(png.len() + 8);
    frame.extend_from_slice(&100u32.to_be_bytes()); // MOOSHIE_OUTPUT_IMAGE
    frame.extend_from_slice(&1u32.to_be_bytes()); // 8-bit PNG format tag
    frame.extend_from_slice(png);

    match crate::comfyui::websocket::process_output_image(&frame).await {
        Some(img) => {
            let payload = crate::comfyui::websocket::build_sse_payload(&img, prompt_id);
            sink.emit("comfyui:output_image", payload);
        }
        None => log::warn!("[comfy-partner-image] failed processing output image for {prompt_id}"),
    }
}

pub async fn start(
    state: &Arc<AppState>,
    username: Option<&str>,
    params: GenerationParams,
    sink: EventSink,
) -> Result<ComfyVideoGenerateResponse, AppError> {
    crate::temp_images::cleanup(300);

    let resolved_seed = if params.seed < 0 {
        i64::from(rand::random::<u32>())
    } else {
        params.seed
    };
    let plan = build_plan(&params, resolved_seed)?;

    let api_key = crate::cloud::resolve_comfy_api_key(state, username)
        .await
        .ok_or_else(|| {
            AppError::Other(
                "No Comfy Credits API key configured. Add your Comfy API key in Settings > Cloud voice and video."
                    .into(),
            )
        })?;

    let prompt_id = format!("comfy-img-{}", uuid::Uuid::new_v4());
    let seed = i64::from(plan.seed_u32);
    let user_opt = username.map(str::to_string);

    state.prompt_queue.insert(&prompt_id, user_opt);
    state.broadcast_queue_positions();

    let bg_state = Arc::clone(state);
    let bg_prompt_id = prompt_id.clone();
    let label = plan.model.label();
    tokio::spawn(async move {
        sink.emit(
            "comfyui:executing",
            json!({ "prompt_id": bg_prompt_id, "node": label }),
        );

        match generate_single_or_batch(&bg_state, &sink, &bg_prompt_id, &api_key, &plan).await {
            Ok(images) => {
                for png in &images {
                    deliver_image(&sink, &bg_prompt_id, png).await;
                }
                sink.emit(
                    "comfyui:executing",
                    json!({ "prompt_id": bg_prompt_id, "node": Value::Null }),
                );
            }
            Err(err) => {
                log::error!("[comfy-partner-image] job {bg_prompt_id} failed: {err}");
                sink.emit(
                    "comfyui:execution_error",
                    json!({
                        "prompt_id": bg_prompt_id,
                        "exception_message": err.to_string(),
                        "node_type": label,
                    }),
                );
            }
        }

        bg_state.prompt_queue.cancel_and_remove(&bg_prompt_id);
        bg_state.broadcast_queue_positions();
    });

    Ok(ComfyVideoGenerateResponse {
        prompt_id,
        seed,
        worker_id: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image_params(checkpoint: &str) -> GenerationParams {
        GenerationParams {
            mode: "txt2img".into(),
            checkpoint: checkpoint.into(),
            positive_prompt: "a serene lakeside cabin at sunset".into(),
            width: 1024,
            height: 1024,
            batch_size: 1,
            comfy_partner_aspect_ratio: "16:9".into(),
            comfy_partner_resolution: "2k".into(),
            comfy_partner_quality: "high".into(),
            ..Default::default()
        }
    }

    #[test]
    fn parses_all_partner_models_and_rejects_unknown() {
        let ids = [
            "comfy-partner:nano-banana-2.1",
            "comfy-partner:nano-banana-pro",
            "comfy-partner:nano-banana-3",
            "comfy-partner:flux-3-image",
            "comfy-partner:flux-3.1-image",
            "comfy-partner:gpt-image-2.6",
            "comfy-partner:seedream-5.5",
            "comfy-partner:grok-image-2.0",
            "comfy-partner:minimax-h3-image",
            "comfy-partner:qwen-image-3-pro",
            "comfy-partner:krea-3-image",
            "comfy-partner:cloud-flux-2",
            "comfy-partner:cloud-z-image-turbo",
            "comfy-partner:cloud-mage-flow",
            "comfy-partner:cloud-mage-flow-turbo",
        ];
        for id in ids {
            assert_eq!(ComfyImageModel::parse(id).unwrap().id(), id);
        }
        assert!(ComfyImageModel::parse("comfy-partner:nonexistent").is_err());
    }

    #[test]
    fn payload_builders_match_official_partner_node_contracts() {
        let nb21 = build_plan(&image_params("comfy-partner:nano-banana-2.1"), 7).unwrap();
        let nb21_body = build_gemini_body(&nb21, &["B64REF".into()], Some("MINIMAL"));
        assert_eq!(
            nb21_body["generationConfig"]["imageConfig"]["imageSize"],
            "2K"
        );
        assert_eq!(
            nb21_body["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "MINIMAL"
        );

        let nb_pro = build_plan(&image_params("comfy-partner:nano-banana-pro"), 7).unwrap();
        let nb_pro_body = build_gemini_body(&nb_pro, &[], None);
        assert!(nb_pro_body["generationConfig"]
            .get("thinkingConfig")
            .is_none());

        let mut nb3_p = image_params("comfy-partner:nano-banana-3");
        nb3_p.comfy_partner_resolution = "8k".into();
        nb3_p.comfy_partner_quality = "high".into();
        let nb3 = build_plan(&nb3_p, 8).unwrap();
        let nb3_body = build_gemini_body(&nb3, &["B64REF".into()], Some("HIGH"));
        assert_eq!(
            nb3_body["generationConfig"]["imageConfig"]["imageSize"],
            "8K"
        );
        assert_eq!(
            nb3_body["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "HIGH"
        );

        // FLUX 3 Image strictly forbids extra keys (no seed).
        let f3 = build_plan(&image_params("comfy-partner:flux-3-image"), 9).unwrap();
        let f3_body = build_flux3_image_body(&f3, &["https://c/r.png".into()]);
        assert_eq!(f3_body["resolution"], "2k");
        assert!(f3_body.get("seed").is_none());

        // FLUX 3.1 Image maps MP resolutions and omits seed (`extra="forbid"`).
        let mut f31_p = image_params("comfy-partner:flux-3.1-image");
        f31_p.comfy_partner_quality = "fast".into();
        f31_p.comfy_partner_resolution = "2.5k".into();
        f31_p.comfy_partner_aspect_ratio = "auto".into();
        let f31 = build_plan(&f31_p, 10).unwrap();
        let f31_body = build_flux31_image_body(&f31, &["https://c/r.png".into()]);
        assert_eq!(f31_body["mode"], "fast");
        assert_eq!(f31_body["resolution"], "8MP");
        assert_eq!(f31_body["aspect_ratio"], "auto");
        assert_eq!(f31_body["grounding"], "auto");
        assert!(f31_body.get("seed").is_none());

        let gpt = build_plan(&image_params("comfy-partner:gpt-image-2.6"), 11).unwrap();
        let gpt_body = build_gpt_image_json_body(&gpt);
        assert_eq!(gpt_body["model"], "gpt-image-2.6-flare");
        assert_eq!(gpt_body["size"], "2048x1152");
        assert_eq!(gpt_body["moderation"], "low");

        let sd = build_plan(&image_params("comfy-partner:seedream-5.5"), 13).unwrap();
        let sd_body = build_seedream_body(&sd, &[]);
        assert_eq!(sd_body["model"], "seedream-5-5-261028");
        assert_eq!(sd_body["output_format"], "png");

        // Seedream 5.5 4K stays within BytePlus's 8,294,400 px cap across all aspect ratios.
        for ratio in ["1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3", "21:9"] {
            let dim = seedream_dimensions(ratio, "4k");
            let (w, h) = dim.split_once('x').unwrap();
            let px: u64 = w.parse::<u64>().unwrap() * h.parse::<u64>().unwrap();
            assert!(
                px <= 8_294_400,
                "Seedream 4K {ratio} -> {dim} ({px} px) exceeds cap"
            );
        }

        let grok = build_plan(&image_params("comfy-partner:grok-image-2.0"), 15).unwrap();
        let (grok_path, grok_body) = build_grok_image_body(&grok, &[]);
        assert_eq!(grok_path, GROK_IMAGE_GENERATIONS_PATH);
        assert_eq!(grok_body["model"], "grok-imagine-image-2.0");

        let mut mm_p = image_params("comfy-partner:minimax-h3-image");
        mm_p.positive_prompt = "@Image1 standing".into();
        mm_p.edit_reference_images = vec!["a.png".into()];
        let mm = build_plan(&mm_p, 17).unwrap();
        assert_eq!(mm.prompt, "Image 1 standing");
        let (mm_path, mm_body) = build_minimax_image_body(&mm, &["https://c/a.png".into()]);
        assert_eq!(mm_path, MINIMAX_IMAGE_EDITS_PATH);
        assert_eq!(mm_body["model"], "MiniMax-H3-Image");
        assert_eq!(mm_body["area"], "2K");

        let mut mm_auto_p = image_params("comfy-partner:minimax-h3-image");
        mm_auto_p.comfy_partner_aspect_ratio = "auto".into();
        mm_auto_p.comfy_partner_resolution = "4k".into();
        let mm_auto = build_plan(&mm_auto_p, 17).unwrap();
        let (mm_gen_path, mm_gen_body) = build_minimax_image_body(&mm_auto, &[]);
        assert_eq!(mm_gen_path, MINIMAX_IMAGE_GENERATIONS_PATH);
        assert_eq!(mm_gen_body["model"], "MiniMax-H3-Image");
        assert_eq!(mm_gen_body["area"], "4K");
        assert_eq!(mm_gen_body["aspect_ratio"], "auto");

        let mut qwen_p = image_params("comfy-partner:qwen-image-3-pro");
        qwen_p.positive_prompt = "@Image1 smiling".into();
        qwen_p.negative_prompt = "blurry".into();
        qwen_p.edit_reference_images = vec!["a.png".into()];
        let qwen = build_plan(&qwen_p, 19).unwrap();
        assert_eq!(qwen.prompt, "Image 1 smiling");
        let qwen_body = build_qwen_router_body(&qwen, &["data:image/png;base64,A".into()]);
        assert_eq!(qwen_body["parameters"]["negative_prompt"], "blurry");

        let mut krea_p = image_params("comfy-partner:krea-3-image");
        krea_p.positive_prompt = "@Image1 sitting".into();
        krea_p.edit_reference_images = vec!["a.png".into()];
        let krea = build_plan(&krea_p, 21).unwrap();
        assert_eq!(krea.prompt, "image 1 sitting");
        let krea_body = build_krea3_router_body(&krea, &["https://krea/a.png".into()]);
        assert_eq!(krea_body["thinking_mode"], "fast");

        for cloud_id in [
            "comfy-partner:cloud-flux-2",
            "comfy-partner:cloud-z-image-turbo",
            "comfy-partner:cloud-mage-flow",
            "comfy-partner:cloud-mage-flow-turbo",
        ] {
            let p = build_plan(&image_params(cloud_id), 23).unwrap();
            let b = build_comfy_cloud_image_body(&p, 23);
            assert!(b["workflow"].as_str().unwrap().contains("text-to-image"));
        }
    }
}
