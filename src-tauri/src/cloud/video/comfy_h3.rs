//! Comfy Partner Nodes & Comfy Cloud video generation (`https://api.comfy.org`).
//!
//! Calls `https://api.comfy.org` with the caller's Comfy API key (`X-API-KEY`),
//! reusing the Video tab's normal `comfyui:*` progress and `comfyui:output_video`
//! gallery contract so cloud jobs behave identically to a remote GPU worker.
//!
//! Supports 12 models:
//! - MiniMax H3, MiniMax H3 Max, MiniMax H3 Max Turbo, Comfy Cloud H3 [Beta]
//! - Google Veo 3.1, Veo 3.1 Fast, Veo 3.1 Lite
//! - xAI Grok Video 1.5, Grok Video 1.5 Lite
//! - LTX 2.5 Fast, LTX 2.5 Pro
//! - FLUX 3 Video, FLUX 3.1 Video, FLUX 3.1 Video Fast
//!
//! Zero `tauri` imports: compiles cleanly in both `desktop` and `server` builds.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use reqwest::Method;
use serde::Serialize;
use serde_json::{json, Value};

use crate::cloud::comfy_api::{self, RefTagStyle, MAX_POLL_ERRORS, POLL_TIMEOUT, SUBMIT_TIMEOUT};
use crate::cloud::scene::audio;
use crate::comfyui::types::GenerationParams;
use crate::error::AppError;
use crate::novelai::EventSink;
use crate::state::AppState;

const MAX_POLL_TIME: Duration = Duration::from_secs(35 * 60);

const HAILUO_03_CREATE_PATH: &str = "/proxy/minimax/v2/video_generation";
const HAILUO_03_QUERY_PATH: &str = "/proxy/minimax/v2/query/video_generation";
const HAILUO_03_MAX_BASE: &str = "/proxy/fal/minimax/h3-max";
const HAILUO_03_MAX_TURBO_BASE: &str = "/proxy/fal/minimax/h3-max-turbo";
const GROK_VIDEO_GENERATE_PATH: &str = "/proxy/xai/v1/videos/generations";
const GROK_VIDEO_STATUS_BASE: &str = "/proxy/xai/v1/videos";
const LTX_V2_BASE: &str = "/proxy/ltx/v2";
const FLUX3_VIDEO_PATH: &str = "/proxy/bfl/v1/flux-3-video";

/// Return payload matching [`crate::commands::workflow::GenerateResponse`],
/// safe to serialize from both `desktop` and `server` builds.
#[derive(Debug, Clone, Serialize)]
pub struct ComfyVideoGenerateResponse {
    pub prompt_id: String,
    #[serde(serialize_with = "crate::comfyui::types::seed_string::serialize")]
    pub seed: i64,
    pub worker_id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComfyH3Model {
    MinimaxH3,
    MinimaxH3Max,
    MinimaxH3MaxTurbo,
    ComfyCloudH3,
    Veo31,
    Veo31Fast,
    Veo31Lite,
    GrokVideo15,
    GrokVideo15Lite,
    Ltx25Fast,
    Ltx25Pro,
    Flux3Video,
    Flux31Video,
    Flux31VideoFast,
}

impl ComfyH3Model {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "minimax_h3_max" | "minimax h3 max" => Self::MinimaxH3Max,
            "minimax_h3_max_turbo" | "minimax h3 max turbo" => Self::MinimaxH3MaxTurbo,
            "comfy_cloud_h3" | "comfy cloud" => Self::ComfyCloudH3,
            "veo_3_1" | "veo-3.1-generate" | "veo-3.1-generate-001" => Self::Veo31,
            "veo_3_1_fast" | "veo-3.1-fast-generate" | "veo-3.1-fast-generate-001" => {
                Self::Veo31Fast
            }
            "veo_3_1_lite" | "veo-3.1-lite" | "veo-3.1-lite-generate-001" => Self::Veo31Lite,
            "grok_video_1_5" | "grok-imagine-video-1.5" => Self::GrokVideo15,
            "grok_video_1_5_lite" | "grok-imagine-video-1.5-lite" => Self::GrokVideo15Lite,
            "ltx_2_5_fast" | "ltx-2-5-fast" | "ltx-2.5 (fast)" => Self::Ltx25Fast,
            "ltx_2_5_pro" | "ltx-2-5-pro" | "ltx-2.5 (pro)" => Self::Ltx25Pro,
            "flux_3_video" | "flux-3-video" | "flux 3 video" => Self::Flux3Video,
            "flux_3_1_video" | "flux-3.1-video" | "flux 3.1 video" => Self::Flux31Video,
            "flux_3_1_video_fast" | "flux-3.1-video-fast" | "flux 3.1 video fast" => {
                Self::Flux31VideoFast
            }
            _ => Self::MinimaxH3,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::MinimaxH3 => "minimax_h3",
            Self::MinimaxH3Max => "minimax_h3_max",
            Self::MinimaxH3MaxTurbo => "minimax_h3_max_turbo",
            Self::ComfyCloudH3 => "comfy_cloud_h3",
            Self::Veo31 => "veo_3_1",
            Self::Veo31Fast => "veo_3_1_fast",
            Self::Veo31Lite => "veo_3_1_lite",
            Self::GrokVideo15 => "grok_video_1_5",
            Self::GrokVideo15Lite => "grok_video_1_5_lite",
            Self::Ltx25Fast => "ltx_2_5_fast",
            Self::Ltx25Pro => "ltx_2_5_pro",
            Self::Flux3Video => "flux_3_video",
            Self::Flux31Video => "flux_3_1_video",
            Self::Flux31VideoFast => "flux_3_1_video_fast",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MinimaxH3 => "MiniMax H3",
            Self::MinimaxH3Max => "MiniMax H3 Max",
            Self::MinimaxH3MaxTurbo => "MiniMax H3 Max Turbo",
            Self::ComfyCloudH3 => "Comfy Cloud H3 [Beta]",
            Self::Veo31 => "Google Veo 3.1",
            Self::Veo31Fast => "Google Veo 3.1 Fast",
            Self::Veo31Lite => "Google Veo 3.1 Lite",
            Self::GrokVideo15 => "Grok Video 1.5",
            Self::GrokVideo15Lite => "Grok Video 1.5 Lite",
            Self::Ltx25Fast => "LTX 2.5 Fast",
            Self::Ltx25Pro => "LTX 2.5 Pro",
            Self::Flux3Video => "FLUX 3 Video",
            Self::Flux31Video => "FLUX 3.1 Video",
            Self::Flux31VideoFast => "FLUX 3.1 Video Fast",
        }
    }

    pub fn min_duration(self) -> u32 {
        match self {
            Self::GrokVideo15 | Self::GrokVideo15Lite => 1,
            Self::MinimaxH3 | Self::Veo31 | Self::Veo31Fast | Self::Veo31Lite => 4,
            Self::MinimaxH3Max
            | Self::MinimaxH3MaxTurbo
            | Self::ComfyCloudH3
            | Self::Flux3Video
            | Self::Flux31Video
            | Self::Flux31VideoFast => 5,
            Self::Ltx25Fast | Self::Ltx25Pro => 6,
        }
    }

    pub fn max_duration(self) -> u32 {
        match self {
            Self::Veo31 | Self::Veo31Fast | Self::Veo31Lite => 8,
            Self::Ltx25Fast | Self::Ltx25Pro => 10,
            Self::Flux3Video | Self::Flux31Video | Self::Flux31VideoFast => 20,
            _ => 15,
        }
    }

    pub fn supports_ref2va(self) -> bool {
        matches!(
            self,
            Self::MinimaxH3
                | Self::MinimaxH3Max
                | Self::GrokVideo15
                | Self::Flux31Video
                | Self::Flux31VideoFast
        )
    }

    pub fn max_ref_images(self) -> usize {
        match self {
            Self::GrokVideo15 => 7,
            Self::Flux31Video | Self::Flux31VideoFast => 8,
            Self::MinimaxH3 | Self::MinimaxH3Max => 9,
            _ => 0,
        }
    }

    pub fn ref_tag_style(self) -> RefTagStyle {
        match self {
            Self::GrokVideo15 => RefTagStyle::GrokZeroBased,
            Self::Flux31Video | Self::Flux31VideoFast => RefTagStyle::LowerSpaceOneBased,
            _ => RefTagStyle::SpaceOneBased,
        }
    }

    pub fn poll_interval(self) -> Duration {
        match self {
            Self::MinimaxH3 => Duration::from_secs(10),
            Self::Veo31 | Self::Veo31Fast | Self::Veo31Lite => Duration::from_secs(9),
            Self::Flux3Video | Self::Flux31Video | Self::Flux31VideoFast => Duration::from_secs(8),
            _ => Duration::from_secs(5),
        }
    }

    fn veo_api_model(self) -> &'static str {
        match self {
            Self::Veo31 => "veo-3.1-generate-001",
            Self::Veo31Fast => "veo-3.1-fast-generate-001",
            Self::Veo31Lite => "veo-3.1-lite-generate-001",
            _ => "",
        }
    }

    fn grok_api_model(self) -> &'static str {
        match self {
            Self::GrokVideo15 => "grok-imagine-video-1.5",
            Self::GrokVideo15Lite => "grok-imagine-video-1.5-lite",
            _ => "",
        }
    }

    fn ltx_api_model(self) -> &'static str {
        match self {
            Self::Ltx25Fast => "ltx-2-5-fast",
            Self::Ltx25Pro => "ltx-2-5-pro",
            _ => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct ValidatedPlan {
    model: ComfyH3Model,
    variant: &'static str,
    prompt: String,
    negative_prompt: String,
    resolution: String,
    duration: u32,
    aspect_ratio: String,
    generate_audio: bool,
    seed_u32: u32,
    fallback_worker_id: Option<u32>,
    first_frame: Option<String>,
    last_frame: Option<String>,
    ref_images: Vec<String>,
}

enum PollOutput {
    Url { url: String, attach_auth: bool },
    Bytes(Vec<u8>),
}

/// Resolve `@ImageN` references using ComfyUI's rules (`@Image1` -> `Image 1`).
pub fn resolve_ref_tags(prompt: &str, image_count: usize) -> Result<String, AppError> {
    comfy_api::resolve_ref_tags(prompt, image_count, RefTagStyle::SpaceOneBased)
}

fn normalize_resolution(model: ComfyH3Model, raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    match model {
        ComfyH3Model::MinimaxH3 => {
            if lower == "2k" {
                "2K".to_string()
            } else {
                "768P".to_string()
            }
        }
        ComfyH3Model::MinimaxH3Max | ComfyH3Model::MinimaxH3MaxTurbo => {
            if lower == "480p" {
                "480P".to_string()
            } else {
                "768P".to_string()
            }
        }
        ComfyH3Model::ComfyCloudH3 => {
            if lower == "720p" {
                "720p".to_string()
            } else {
                "480p".to_string()
            }
        }
        ComfyH3Model::Veo31 | ComfyH3Model::Veo31Fast => match lower.as_str() {
            "1080p" => "1080p".to_string(),
            "4k" | "2160p" => "4k".to_string(),
            _ => "720p".to_string(),
        },
        ComfyH3Model::Veo31Lite => match lower.as_str() {
            "1080p" => "1080p".to_string(),
            _ => "720p".to_string(),
        },
        ComfyH3Model::GrokVideo15 | ComfyH3Model::GrokVideo15Lite => match lower.as_str() {
            "480p" => "480p".to_string(),
            "1080p" => "1080p".to_string(),
            _ => "720p".to_string(),
        },
        ComfyH3Model::Ltx25Fast
        | ComfyH3Model::Flux3Video
        | ComfyH3Model::Flux31Video
        | ComfyH3Model::Flux31VideoFast => match lower.as_str() {
            "1080p" => "1080p".to_string(),
            "1440p" => "1440p".to_string(),
            "4k" | "2160p" => "2160p".to_string(),
            _ => "720p".to_string(),
        },
        ComfyH3Model::Ltx25Pro => match lower.as_str() {
            "1080p" => "1080p".to_string(),
            _ => "720p".to_string(),
        },
    }
}

fn normalize_duration(model: ComfyH3Model, raw: f64) -> u32 {
    let rounded = if raw.is_finite() { raw.round() } else { 5.0 };
    let clamped = (rounded.max(0.0) as u32).clamp(model.min_duration(), model.max_duration());
    match model {
        ComfyH3Model::Veo31 | ComfyH3Model::Veo31Fast | ComfyH3Model::Veo31Lite => {
            if clamped <= 4 {
                4
            } else if clamped <= 6 {
                6
            } else {
                8
            }
        }
        ComfyH3Model::Ltx25Fast | ComfyH3Model::Ltx25Pro => {
            if clamped <= 6 {
                6
            } else if clamped <= 8 {
                8
            } else {
                10
            }
        }
        _ => clamped,
    }
}

fn normalize_ratio(model: ComfyH3Model, raw: &str) -> &'static str {
    let allow_2_3 = matches!(
        model,
        ComfyH3Model::ComfyCloudH3
            | ComfyH3Model::GrokVideo15
            | ComfyH3Model::GrokVideo15Lite
            | ComfyH3Model::Flux3Video
            | ComfyH3Model::Flux31Video
            | ComfyH3Model::Flux31VideoFast
    );
    match raw.trim() {
        "16:9" => "16:9",
        "4:3" => "4:3",
        "1:1" => "1:1",
        "3:4" => "3:4",
        "9:16" => "9:16",
        "21:9" => "21:9",
        "2:3" if allow_2_3 => "2:3",
        "3:2" if allow_2_3 => "3:2",
        "adaptive" => "adaptive",
        _ => "auto",
    }
}

fn build_plan(params: &GenerationParams, resolved_seed: i64) -> Result<ValidatedPlan, AppError> {
    if params.mode != "video" {
        return Err(AppError::InvalidWorkflow(
            "Comfy cloud video requires video generation mode.".into(),
        ));
    }
    let prompt_raw = params.positive_prompt.trim();
    if prompt_raw.is_empty() {
        return Err(AppError::InvalidWorkflow(
            "Enter a prompt describing the video before generating.".into(),
        ));
    }

    let model = ComfyH3Model::parse(&params.video_comfy_model);
    let variant = if params.video_variant.eq_ignore_ascii_case("ref2va") {
        "ref2va"
    } else {
        "fl2va"
    };

    if variant == "ref2va" && !model.supports_ref2va() {
        return Err(AppError::InvalidWorkflow(format!(
            "{} only supports Text / Image / First+Last Video; switch to MiniMax H3, MiniMax H3 Max, Grok Video 1.5, or FLUX 3.1 Video for Reference-to-Video.",
            model.label()
        )));
    }

    let first_frame = params
        .video_first_frame
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let last_frame = params
        .video_last_frame
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let max_refs = model.max_ref_images().max(1);
    let ref_images: Vec<String> = params
        .video_ref_images
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .take(max_refs)
        .map(str::to_string)
        .collect();

    let prompt = if variant == "ref2va" {
        if ref_images.is_empty() {
            return Err(AppError::InvalidWorkflow(
                "Reference-to-Video requires at least one reference image.".into(),
            ));
        }
        comfy_api::resolve_ref_tags(prompt_raw, ref_images.len(), model.ref_tag_style())?
    } else {
        prompt_raw.to_string()
    };

    let duration = normalize_duration(model, params.video_duration_seconds);
    let resolution = normalize_resolution(model, &params.video_comfy_resolution);
    let aspect_ratio = normalize_ratio(model, &params.video_aspect_ratio).to_string();
    let seed_u32 = u32::try_from(resolved_seed.rem_euclid(i64::from(u32::MAX) + 1)).unwrap_or(42);

    Ok(ValidatedPlan {
        model,
        variant,
        prompt,
        negative_prompt: params.negative_prompt.trim().to_string(),
        resolution,
        duration,
        aspect_ratio,
        generate_audio: params.video_comfy_audio,
        seed_u32,
        fallback_worker_id: params.target_worker,
        first_frame,
        last_frame,
        ref_images,
    })
}

fn explicit_ratio_or_default(aspect: &str, default: &str) -> String {
    if aspect == "auto" || aspect == "adaptive" || aspect.is_empty() {
        default.to_string()
    } else {
        aspect.to_string()
    }
}

fn is_portrait_ratio(aspect: &str) -> bool {
    matches!(aspect, "9:16" | "3:4" | "2:3")
}

fn build_minimax_h3_body(
    plan: &ValidatedPlan,
    first_url: Option<&str>,
    last_url: Option<&str>,
    ref_urls: &[String],
) -> Value {
    let mut content = vec![json!({
        "type": "text",
        "text": plan.prompt,
    })];
    let ratio: Option<String> = if plan.variant == "ref2va" {
        for url in ref_urls {
            content.push(json!({
                "type": "image_url",
                "image_url": { "url": url },
                "role": "reference_image",
            }));
        }
        Some(if plan.aspect_ratio == "auto" {
            "adaptive".to_string()
        } else {
            plan.aspect_ratio.clone()
        })
    } else if let Some(first) = first_url {
        content.push(json!({
            "type": "image_url",
            "image_url": { "url": first },
            "role": "first_frame",
        }));
        if let Some(last) = last_url {
            content.push(json!({
                "type": "image_url",
                "image_url": { "url": last },
                "role": "last_frame",
            }));
        }
        None
    } else {
        Some(explicit_ratio_or_default(&plan.aspect_ratio, "16:9"))
    };

    let mut body = json!({
        "model": "MiniMax-H3",
        "content": content,
        "resolution": plan.resolution,
        "duration": plan.duration,
        "seed": plan.seed_u32,
        "aigc_watermark": false,
    });
    if let Some(r) = ratio {
        body["ratio"] = json!(r);
    }
    body
}

fn build_hailuo_max_endpoint_and_body(
    plan: &ValidatedPlan,
    first_url: Option<&str>,
    last_url: Option<&str>,
    ref_urls: &[String],
) -> (&'static str, &'static str, Value) {
    let base = if plan.model == ComfyH3Model::MinimaxH3MaxTurbo {
        HAILUO_03_MAX_TURBO_BASE
    } else {
        HAILUO_03_MAX_BASE
    };

    if plan.variant == "ref2va" {
        let ratio = if plan.aspect_ratio == "auto" {
            "adaptive".to_string()
        } else {
            plan.aspect_ratio.clone()
        };
        return (
            base,
            "reference-to-video",
            json!({
                "prompt": plan.prompt,
                "duration": plan.duration,
                "resolution": plan.resolution,
                "prompt_expansion_mode": "balanced",
                "seed": plan.seed_u32,
                "aspect_ratio": ratio,
                "reference_image_urls": ref_urls,
            }),
        );
    }

    if let Some(img) = first_url {
        let mut body = json!({
            "prompt": plan.prompt,
            "duration": plan.duration,
            "resolution": plan.resolution,
            "prompt_expansion_mode": "balanced",
            "seed": plan.seed_u32,
            "image_url": img,
        });
        if let Some(end) = last_url {
            body["end_image_url"] = json!(end);
        }
        return (base, "image-to-video", body);
    }

    (
        base,
        "text-to-video",
        json!({
            "prompt": plan.prompt,
            "duration": plan.duration,
            "resolution": plan.resolution,
            "prompt_expansion_mode": "balanced",
            "seed": plan.seed_u32,
            "aspect_ratio": explicit_ratio_or_default(&plan.aspect_ratio, "16:9"),
        }),
    )
}

fn build_comfy_cloud_body(
    plan: &ValidatedPlan,
    first_url: Option<&str>,
    last_url: Option<&str>,
) -> Value {
    let workflow = match (first_url, last_url) {
        (None, _) => "minimax-h3/text-to-video",
        (Some(_), None) => "minimax-h3/image-to-video",
        (Some(_), Some(_)) => "minimax-h3/first-last-frame-to-video",
    };
    let ratio = if first_url.is_some() {
        explicit_ratio_or_default(&plan.aspect_ratio, "1:1")
    } else {
        explicit_ratio_or_default(&plan.aspect_ratio, "16:9")
    };
    let mut inputs = json!({
        "prompt": plan.prompt,
        "aspect_ratio": ratio,
        "resolution": plan.resolution,
        "duration_seconds": plan.duration as f64,
        "seed": plan.seed_u32,
    });
    if let Some(first) = first_url {
        let mut assets = json!({
            "first_frame": { "type": "IMAGE", "url": first }
        });
        if let Some(last) = last_url {
            assets["last_frame"] = json!({ "type": "IMAGE", "url": last });
        }
        inputs["assets"] = assets;
    }
    json!({
        "workflow": workflow,
        "inputs": inputs,
    })
}

fn build_veo_body(plan: &ValidatedPlan, first_b64: Option<&str>, last_b64: Option<&str>) -> Value {
    let mut instance = json!({ "prompt": plan.prompt });
    if let Some(first) = first_b64 {
        instance["image"] = json!({
            "bytesBase64Encoded": first,
            "mimeType": "image/png",
        });
        if let Some(last) = last_b64 {
            instance["lastFrame"] = json!({
                "bytesBase64Encoded": last,
                "mimeType": "image/png",
            });
        }
    }
    let aspect = if plan.aspect_ratio == "9:16" {
        "9:16"
    } else {
        "16:9"
    };
    let mut params = json!({
        "aspectRatio": aspect,
        "personGeneration": "ALLOW",
        "durationSeconds": plan.duration,
        "enhancePrompt": true,
        "generateAudio": plan.generate_audio,
        "resolution": plan.resolution,
    });
    if !plan.negative_prompt.is_empty() {
        params["negativePrompt"] = json!(plan.negative_prompt);
    }
    if plan.seed_u32 > 0 {
        params["seed"] = json!(plan.seed_u32);
    }
    json!({
        "instances": [instance],
        "parameters": params,
    })
}

fn build_grok_video_body(
    plan: &ValidatedPlan,
    first_data_uri: Option<&str>,
    ref_urls: &[String],
) -> Value {
    let mut body = json!({
        "model": plan.model.grok_api_model(),
        "prompt": plan.prompt,
        "resolution": plan.resolution,
        "duration": plan.duration,
        "seed": plan.seed_u32,
    });
    if plan.variant == "ref2va" {
        let ratio = if plan.aspect_ratio == "auto" || plan.aspect_ratio == "adaptive" {
            "16:9"
        } else {
            plan.aspect_ratio.as_str()
        };
        body["aspect_ratio"] = json!(ratio);
        body["reference_images"] = json!(ref_urls
            .iter()
            .map(|url| json!({ "url": url }))
            .collect::<Vec<_>>());
    } else {
        if plan.aspect_ratio != "auto" && plan.aspect_ratio != "adaptive" {
            body["aspect_ratio"] = json!(plan.aspect_ratio);
        }
        if let Some(data_uri) = first_data_uri {
            body["image"] = json!({ "url": data_uri });
        }
    }
    body
}

fn ltx_dimensions(resolution: &str, aspect_ratio: &str) -> &'static str {
    let portrait = is_portrait_ratio(aspect_ratio);
    match (resolution, portrait) {
        ("1080p", false) => "1920x1080",
        ("1080p", true) => "1080x1920",
        ("1440p", false) => "2560x1440",
        ("1440p", true) => "1440x2560",
        ("2160p", false) => "3840x2160",
        ("2160p", true) => "2160x3840",
        (_, false) => "1280x720",
        (_, true) => "720x1280",
    }
}

fn build_ltx_endpoint_and_body(
    plan: &ValidatedPlan,
    first_url: Option<&str>,
    last_url: Option<&str>,
) -> (&'static str, Value) {
    let route = if first_url.is_some() {
        "image-to-video"
    } else {
        "text-to-video"
    };
    let mut body = json!({
        "prompt": plan.prompt,
        "model": plan.model.ltx_api_model(),
        "duration": plan.duration,
        "resolution": ltx_dimensions(&plan.resolution, &plan.aspect_ratio),
        "fps": 25,
        "generate_audio": plan.generate_audio,
    });
    if let Some(img) = first_url {
        body["image_uri"] = json!(img);
        if let Some(last) = last_url {
            body["last_frame_uri"] = json!(last);
        }
    }
    (route, body)
}

fn build_flux3_video_body(
    plan: &ValidatedPlan,
    first_url: Option<&str>,
    last_url: Option<&str>,
) -> Value {
    // Strictly obeys Pydantic ConfigDict(extra="forbid") on Flux3VideoRequest: NO seed field.
    let wire_res = match plan.resolution.as_str() {
        "1080p" => "fhd",
        "1440p" => "qhd",
        "2160p" => "uhd",
        _ => "hd",
    };
    let aspect = explicit_ratio_or_default(&plan.aspect_ratio, "16:9");
    let mut body = json!({
        "prompt": plan.prompt,
        "aspect_ratio": aspect,
        "duration": plan.duration,
        "resolution": wire_res,
        "generate_audio": plan.generate_audio,
        "safety_tolerance": 2,
    });
    if let Some(first) = first_url {
        let mut keyframes = vec![first];
        if let Some(last) = last_url {
            keyframes.push(last);
        }
        body["mode"] = json!("i2v");
        body["keyframes"] = json!(keyframes);
    } else {
        body["mode"] = json!("t2v");
    }
    body
}

fn build_flux31_video_body(
    plan: &ValidatedPlan,
    first_url: Option<&str>,
    ref_urls: &[String],
) -> Value {
    // Strictly obeys Pydantic ConfigDict(extra="forbid") on Flux31VideoRequest: NO seed.
    let wire_res = match plan.resolution.as_str() {
        "1080p" => "fhd",
        "1440p" => "qhd",
        "2160p" => "uhd",
        _ => "hd",
    };
    let aspect = if plan.aspect_ratio.is_empty() || plan.aspect_ratio == "adaptive" {
        "auto"
    } else {
        plan.aspect_ratio.as_str()
    };
    let mode = if plan.model == ComfyH3Model::Flux31VideoFast {
        "fast"
    } else {
        "quality"
    };
    let mut body = json!({
        "prompt": plan.prompt,
        "mode": mode,
        "aspect_ratio": aspect,
        "duration": plan.duration,
        "resolution": wire_res,
        "safety_tolerance": 4,
    });
    if plan.variant == "ref2va" && !ref_urls.is_empty() {
        body["references"] = ref_urls
            .iter()
            .map(|url| json!({ "type": "image", "url": url }))
            .collect::<Vec<_>>()
            .into();
    } else if let Some(first) = first_url {
        body["start_frame"] = json!(first);
    }
    body
}

async fn read_base64_png(
    state: &AppState,
    filename: &str,
    fallback_worker_id: Option<u32>,
) -> Result<String, AppError> {
    let raw = comfy_api::read_input_image_bytes(state, filename, fallback_worker_id).await?;
    let png = comfy_api::ensure_png_bytes(raw)?;
    Ok(STANDARD.encode(&png))
}

async fn submit_and_poll(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    api_key: &str,
    plan: &ValidatedPlan,
) -> Result<PollOutput, AppError> {
    let label = plan.model.label();
    comfy_api::emit_progress(sink, prompt_id, label, 2);

    let started = Instant::now();
    let mut consecutive_errors = 0u32;

    match plan.model {
        ComfyH3Model::Veo31 | ComfyH3Model::Veo31Fast | ComfyH3Model::Veo31Lite => {
            let first_b64 = match plan.first_frame.as_deref() {
                Some(name) => Some(read_base64_png(state, name, plan.fallback_worker_id).await?),
                None => None,
            };
            let last_b64 = match (first_b64.is_some(), plan.last_frame.as_deref()) {
                (true, Some(name)) => {
                    Some(read_base64_png(state, name, plan.fallback_worker_id).await?)
                }
                _ => None,
            };
            if state.prompt_queue.is_cancelled(prompt_id) {
                return Err(AppError::Other("Video generation cancelled.".into()));
            }
            comfy_api::emit_progress(sink, prompt_id, label, 5);

            let api_model = plan.model.veo_api_model();
            let body = build_veo_body(plan, first_b64.as_deref(), last_b64.as_deref());
            let created = comfy_api::api_json_request(
                &state.http_client,
                Method::POST,
                &format!("/proxy/veo/{api_model}/generate"),
                api_key,
                Some(&body),
                SUBMIT_TIMEOUT,
            )
            .await?;
            let op_name = created["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::Other(format!("{label} did not return operation name.")))?
                .to_string();
            let poll_path = format!("/proxy/veo/{api_model}/poll");
            let poll_body = json!({ "operationName": op_name });
            loop {
                if comfy_api::sleep_or_cancelled(state, prompt_id, plan.model.poll_interval()).await
                {
                    return Err(AppError::Other("Video generation cancelled.".into()));
                }
                if started.elapsed() > MAX_POLL_TIME {
                    return Err(AppError::Other(format!(
                        "{label} timed out waiting for completion."
                    )));
                }
                match comfy_api::api_json_request_limit(
                    &state.http_client,
                    Method::POST,
                    &poll_path,
                    api_key,
                    Some(&poll_body),
                    POLL_TIMEOUT,
                    comfy_api::MAX_INLINE_JSON_BYTES,
                )
                .await
                {
                    Ok(v) => {
                        consecutive_errors = 0;
                        if v["done"].as_bool() == Some(true) {
                            if let Some(msg) =
                                v["error"]["message"].as_str().filter(|s| !s.is_empty())
                            {
                                return Err(AppError::Other(format!("{label} API error: {msg}")));
                            }
                            if let Some(count) = v["response"]["raiMediaFilteredCount"].as_u64() {
                                if count > 0 {
                                    let reason = v["response"]["raiMediaFilteredReasons"][0]
                                        .as_str()
                                        .unwrap_or("Blocked by Google Responsible AI filter.");
                                    return Err(AppError::Other(format!("{label}: {reason}")));
                                }
                            }
                            let vid = &v["response"]["videos"][0];
                            if let Some(b64) =
                                vid["bytesBase64Encoded"].as_str().filter(|s| !s.is_empty())
                            {
                                let bytes = STANDARD.decode(b64).map_err(|e| {
                                    AppError::Other(format!("Failed decoding Veo video data: {e}"))
                                })?;
                                return Ok(PollOutput::Bytes(bytes));
                            }
                            if let Some(uri) = vid["gcsUri"].as_str().filter(|s| !s.is_empty()) {
                                let (url, attach_auth) =
                                    comfy_api::validate_https_cdn_url(uri, "video")?;
                                return Ok(PollOutput::Url { url, attach_auth });
                            }
                            return Err(AppError::Other(format!(
                                "{label} completed without returning a video."
                            )));
                        }
                        comfy_api::emit_progress(
                            sink,
                            prompt_id,
                            label,
                            comfy_api::time_progress(started.elapsed(), plan.duration),
                        );
                    }
                    Err(e) => {
                        if matches!(&e, AppError::LlmError(_)) {
                            return Err(e);
                        }
                        consecutive_errors += 1;
                        if consecutive_errors >= MAX_POLL_ERRORS {
                            return Err(e);
                        }
                    }
                }
            }
        }
        ComfyH3Model::GrokVideo15 | ComfyH3Model::GrokVideo15Lite => {
            let mut ref_urls = Vec::with_capacity(plan.ref_images.len());
            for name in &plan.ref_images {
                ref_urls.push(
                    comfy_api::upload_input_image(state, api_key, name, plan.fallback_worker_id)
                        .await?,
                );
            }
            let first_data_uri = if plan.variant != "ref2va" {
                match plan.first_frame.as_deref() {
                    Some(name) => Some(format!(
                        "data:image/png;base64,{}",
                        read_base64_png(state, name, plan.fallback_worker_id).await?
                    )),
                    None => None,
                }
            } else {
                None
            };
            if state.prompt_queue.is_cancelled(prompt_id) {
                return Err(AppError::Other("Video generation cancelled.".into()));
            }
            comfy_api::emit_progress(sink, prompt_id, label, 5);

            let body = build_grok_video_body(plan, first_data_uri.as_deref(), &ref_urls);
            let created = comfy_api::api_json_request(
                &state.http_client,
                Method::POST,
                GROK_VIDEO_GENERATE_PATH,
                api_key,
                Some(&body),
                SUBMIT_TIMEOUT,
            )
            .await?;
            let request_id = created["request_id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::Other(format!("{label} did not return request_id.")))?
                .to_string();
            let poll_path = format!("{GROK_VIDEO_STATUS_BASE}/{request_id}");
            loop {
                if comfy_api::sleep_or_cancelled(state, prompt_id, plan.model.poll_interval()).await
                {
                    return Err(AppError::Other("Video generation cancelled.".into()));
                }
                if started.elapsed() > MAX_POLL_TIME {
                    return Err(AppError::Other(format!(
                        "{label} timed out waiting for completion."
                    )));
                }
                match comfy_api::api_json_request(
                    &state.http_client,
                    Method::GET,
                    &poll_path,
                    api_key,
                    None,
                    POLL_TIMEOUT,
                )
                .await
                {
                    Ok(v) => {
                        consecutive_errors = 0;
                        let status = v["status"].as_str().map(|s| s.trim().to_ascii_lowercase());
                        let is_complete = match status.as_deref() {
                            None => v["video"]["url"].as_str().is_some(),
                            Some("done" | "complete" | "completed" | "succeeded" | "success") => {
                                true
                            }
                            Some("failed" | "error" | "expired" | "cancelled" | "canceled") => {
                                return Err(AppError::Other(format!(
                                    "{label} failed ({}).",
                                    status.unwrap_or_default()
                                )));
                            }
                            Some(_) => false,
                        };
                        if is_complete {
                            let url = v["video"]["url"].as_str().ok_or_else(|| {
                                AppError::Other(format!(
                                    "{label} completed without returning a video URL."
                                ))
                            })?;
                            let (url, attach_auth) =
                                comfy_api::validate_https_cdn_url(url, "video")?;
                            return Ok(PollOutput::Url { url, attach_auth });
                        }
                        comfy_api::emit_progress(
                            sink,
                            prompt_id,
                            label,
                            comfy_api::time_progress(started.elapsed(), plan.duration),
                        );
                    }
                    Err(e) => {
                        if matches!(&e, AppError::LlmError(_)) {
                            return Err(e);
                        }
                        consecutive_errors += 1;
                        if consecutive_errors >= MAX_POLL_ERRORS {
                            return Err(e);
                        }
                    }
                }
            }
        }
        _ => {
            let is_flux31 = matches!(
                plan.model,
                ComfyH3Model::Flux31Video | ComfyH3Model::Flux31VideoFast
            );
            let upload_first = !(is_flux31 && plan.variant == "ref2va");
            let upload_last = !is_flux31;
            let first_url = match (upload_first, plan.first_frame.as_deref()) {
                (true, Some(name)) => Some(
                    comfy_api::upload_input_image(state, api_key, name, plan.fallback_worker_id)
                        .await?,
                ),
                _ => None,
            };
            let last_url = match (upload_last, plan.last_frame.as_deref()) {
                (true, Some(name)) => Some(
                    comfy_api::upload_input_image(state, api_key, name, plan.fallback_worker_id)
                        .await?,
                ),
                _ => None,
            };
            let mut ref_urls = Vec::with_capacity(plan.ref_images.len());
            if !is_flux31 || plan.variant == "ref2va" {
                for name in &plan.ref_images {
                    ref_urls.push(
                        comfy_api::upload_input_image(
                            state,
                            api_key,
                            name,
                            plan.fallback_worker_id,
                        )
                        .await?,
                    );
                }
            }

            if state.prompt_queue.is_cancelled(prompt_id) {
                return Err(AppError::Other("Video generation cancelled.".into()));
            }
            comfy_api::emit_progress(sink, prompt_id, label, 5);

            match plan.model {
                ComfyH3Model::MinimaxH3 => {
                    let body = build_minimax_h3_body(
                        plan,
                        first_url.as_deref(),
                        last_url.as_deref(),
                        &ref_urls,
                    );
                    let created = comfy_api::api_json_request(
                        &state.http_client,
                        Method::POST,
                        HAILUO_03_CREATE_PATH,
                        api_key,
                        Some(&body),
                        SUBMIT_TIMEOUT,
                    )
                    .await?;
                    let task_id = created["task_id"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            AppError::Other("Comfy MiniMax H3 did not return a task_id.".into())
                        })?;
                    let poll_path = format!("{HAILUO_03_QUERY_PATH}/{task_id}");
                    loop {
                        if comfy_api::sleep_or_cancelled(
                            state,
                            prompt_id,
                            plan.model.poll_interval(),
                        )
                        .await
                        {
                            return Err(AppError::Other("Video generation cancelled.".into()));
                        }
                        if started.elapsed() > MAX_POLL_TIME {
                            return Err(AppError::Other(
                                "Comfy MiniMax H3 timed out waiting for completion.".into(),
                            ));
                        }
                        match comfy_api::api_json_request(
                            &state.http_client,
                            Method::GET,
                            &poll_path,
                            api_key,
                            None,
                            POLL_TIMEOUT,
                        )
                        .await
                        {
                            Ok(v) => {
                                consecutive_errors = 0;
                                let task = &v["task"];
                                let status =
                                    task["status"].as_str().unwrap_or("").to_ascii_lowercase();
                                match status.as_str() {
                                    "succeeded" | "succeed" | "success" | "completed"
                                    | "finished" | "done" | "complete" => {
                                        let url =
                                            task["content"]["url"].as_str().ok_or_else(|| {
                                                AppError::Other(
                                                    "MiniMax H3 completed without returning a video URL."
                                                        .into(),
                                                )
                                            })?;
                                        let (url, attach_auth) =
                                            comfy_api::validate_https_cdn_url(url, "video")?;
                                        return Ok(PollOutput::Url { url, attach_auth });
                                    }
                                    "failed" | "cancelled" | "canceled" | "expired" | "error" => {
                                        let msg = task["error"]["message"]
                                            .as_str()
                                            .filter(|s| !s.trim().is_empty())
                                            .unwrap_or("MiniMax H3 task failed.");
                                        return Err(AppError::Other(msg.to_string()));
                                    }
                                    _ => {
                                        comfy_api::emit_progress(
                                            sink,
                                            prompt_id,
                                            label,
                                            comfy_api::time_progress(
                                                started.elapsed(),
                                                plan.duration,
                                            ),
                                        );
                                    }
                                }
                            }
                            Err(e) => {
                                if matches!(&e, AppError::LlmError(_)) {
                                    return Err(e);
                                }
                                consecutive_errors += 1;
                                if consecutive_errors >= MAX_POLL_ERRORS {
                                    return Err(e);
                                }
                            }
                        }
                    }
                }
                ComfyH3Model::MinimaxH3Max | ComfyH3Model::MinimaxH3MaxTurbo => {
                    let (base, sub, body) = build_hailuo_max_endpoint_and_body(
                        plan,
                        first_url.as_deref(),
                        last_url.as_deref(),
                        &ref_urls,
                    );
                    let created = comfy_api::api_json_request(
                        &state.http_client,
                        Method::POST,
                        &format!("{base}/{sub}"),
                        api_key,
                        Some(&body),
                        SUBMIT_TIMEOUT,
                    )
                    .await?;
                    let request_id = created["request_id"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            AppError::Other("MiniMax H3 Max did not return a request_id.".into())
                        })?;
                    let status_path = format!("{base}/requests/{request_id}/status");
                    let result_path = format!("{base}/requests/{request_id}");
                    loop {
                        if comfy_api::sleep_or_cancelled(
                            state,
                            prompt_id,
                            plan.model.poll_interval(),
                        )
                        .await
                        {
                            return Err(AppError::Other("Video generation cancelled.".into()));
                        }
                        if started.elapsed() > MAX_POLL_TIME {
                            return Err(AppError::Other(
                                "MiniMax H3 Max timed out waiting for completion.".into(),
                            ));
                        }
                        match comfy_api::api_json_request(
                            &state.http_client,
                            Method::GET,
                            &status_path,
                            api_key,
                            None,
                            POLL_TIMEOUT,
                        )
                        .await
                        {
                            Ok(v) => {
                                consecutive_errors = 0;
                                let status =
                                    v["status"].as_str().unwrap_or("").to_ascii_uppercase();
                                match status.as_str() {
                                    "COMPLETED" | "SUCCEEDED" | "DONE" => break,
                                    "FAILED" | "CANCELLED" | "CANCELED" | "ERROR" => {
                                        return Err(AppError::Other(format!(
                                            "{label} task failed ({status})."
                                        )));
                                    }
                                    _ => {
                                        comfy_api::emit_progress(
                                            sink,
                                            prompt_id,
                                            label,
                                            comfy_api::time_progress(
                                                started.elapsed(),
                                                plan.duration,
                                            ),
                                        );
                                    }
                                }
                            }
                            Err(e) => {
                                if matches!(&e, AppError::LlmError(_)) {
                                    return Err(e);
                                }
                                consecutive_errors += 1;
                                if consecutive_errors >= MAX_POLL_ERRORS {
                                    return Err(e);
                                }
                            }
                        }
                    }
                    let result = comfy_api::api_json_request(
                        &state.http_client,
                        Method::GET,
                        &result_path,
                        api_key,
                        None,
                        POLL_TIMEOUT,
                    )
                    .await?;
                    let url = result["video"]["url"].as_str().ok_or_else(|| {
                        AppError::Other(
                            "MiniMax H3 Max completed without returning a video URL.".into(),
                        )
                    })?;
                    let (url, attach_auth) = comfy_api::validate_https_cdn_url(url, "video")?;
                    Ok(PollOutput::Url { url, attach_auth })
                }
                ComfyH3Model::ComfyCloudH3 => {
                    let body =
                        build_comfy_cloud_body(plan, first_url.as_deref(), last_url.as_deref());
                    let (url, attach_auth) = comfy_api::submit_and_poll_comfy_cloud(
                        state,
                        Some((sink, prompt_id, label)),
                        prompt_id,
                        api_key,
                        &body,
                        plan.model.poll_interval(),
                        MAX_POLL_TIME,
                        plan.duration,
                        "video",
                    )
                    .await?;
                    Ok(PollOutput::Url { url, attach_auth })
                }
                ComfyH3Model::Ltx25Fast | ComfyH3Model::Ltx25Pro => {
                    let (route, body) = build_ltx_endpoint_and_body(
                        plan,
                        first_url.as_deref(),
                        last_url.as_deref(),
                    );
                    let submit = comfy_api::api_json_request(
                        &state.http_client,
                        Method::POST,
                        &format!("{LTX_V2_BASE}/{route}"),
                        api_key,
                        Some(&body),
                        SUBMIT_TIMEOUT,
                    )
                    .await?;
                    let job_id =
                        submit["id"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                AppError::Other(format!("{label} did not return a job id."))
                            })?;
                    let poll_path = format!("{LTX_V2_BASE}/{route}/{job_id}");
                    loop {
                        if comfy_api::sleep_or_cancelled(
                            state,
                            prompt_id,
                            plan.model.poll_interval(),
                        )
                        .await
                        {
                            return Err(AppError::Other("Video generation cancelled.".into()));
                        }
                        if started.elapsed() > MAX_POLL_TIME {
                            return Err(AppError::Other(format!(
                                "{label} timed out waiting for completion."
                            )));
                        }
                        match comfy_api::api_json_request(
                            &state.http_client,
                            Method::GET,
                            &poll_path,
                            api_key,
                            None,
                            POLL_TIMEOUT,
                        )
                        .await
                        {
                            Ok(v) => {
                                consecutive_errors = 0;
                                let status =
                                    v["status"].as_str().unwrap_or("").to_ascii_lowercase();
                                match status.as_str() {
                                    "completed" | "succeeded" | "success" | "finished" | "done"
                                    | "complete" => {
                                        let url =
                                            v["result"]["video_url"].as_str().ok_or_else(|| {
                                                AppError::Other(format!(
                                                    "{label} completed without a video_url."
                                                ))
                                            })?;
                                        let (url, attach_auth) =
                                            comfy_api::validate_https_cdn_url(url, "video")?;
                                        return Ok(PollOutput::Url { url, attach_auth });
                                    }
                                    "failed" | "cancelled" | "canceled" | "error" => {
                                        return Err(AppError::Other(format!(
                                            "{label} job failed ({status})."
                                        )));
                                    }
                                    _ => {
                                        comfy_api::emit_progress(
                                            sink,
                                            prompt_id,
                                            label,
                                            comfy_api::time_progress(
                                                started.elapsed(),
                                                plan.duration,
                                            ),
                                        );
                                    }
                                }
                            }
                            Err(e) => {
                                if matches!(&e, AppError::LlmError(_)) {
                                    return Err(e);
                                }
                                consecutive_errors += 1;
                                if consecutive_errors >= MAX_POLL_ERRORS {
                                    return Err(e);
                                }
                            }
                        }
                    }
                }
                ComfyH3Model::Flux3Video => {
                    let body =
                        build_flux3_video_body(plan, first_url.as_deref(), last_url.as_deref());
                    let initial = comfy_api::api_json_request(
                        &state.http_client,
                        Method::POST,
                        FLUX3_VIDEO_PATH,
                        api_key,
                        Some(&body),
                        SUBMIT_TIMEOUT,
                    )
                    .await?;
                    let polling_url = initial["polling_url"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            AppError::Other("FLUX 3 Video did not return a polling_url.".into())
                        })?;
                    let ready = comfy_api::poll_bfl_result(
                        state,
                        sink,
                        prompt_id,
                        label,
                        api_key,
                        polling_url,
                        plan.model.poll_interval(),
                        MAX_POLL_TIME,
                        plan.duration,
                    )
                    .await?;
                    let url = ready["result"]["sample"].as_str().ok_or_else(|| {
                        AppError::Other(
                            "FLUX 3 Video completed without returning a sample URL.".into(),
                        )
                    })?;
                    let (url, attach_auth) = comfy_api::validate_https_cdn_url(url, "video")?;
                    Ok(PollOutput::Url { url, attach_auth })
                }
                ComfyH3Model::Flux31Video | ComfyH3Model::Flux31VideoFast => {
                    let body = build_flux31_video_body(plan, first_url.as_deref(), &ref_urls);
                    let resp = comfy_api::router_op(
                        state,
                        sink,
                        prompt_id,
                        label,
                        "bfl/flux-3.1-video",
                        &body,
                        api_key,
                        MAX_POLL_TIME,
                        comfy_api::MAX_JSON_BYTES,
                    )
                    .await?;
                    let url = resp["result"]["sample"].as_str().ok_or_else(|| {
                        AppError::Other(format!(
                            "{label} completed without returning a sample URL."
                        ))
                    })?;
                    let (url, attach_auth) = comfy_api::validate_https_cdn_url(url, "video")?;
                    Ok(PollOutput::Url { url, attach_auth })
                }
                _ => unreachable!("handled above"),
            }
        }
    }
}

fn nominal_dimensions(plan: &ValidatedPlan) -> (u32, u32) {
    let portrait = is_portrait_ratio(&plan.aspect_ratio);
    let square = plan.aspect_ratio == "1:1";
    let res = plan.resolution.to_ascii_lowercase();
    if square {
        return match res.as_str() {
            "4k" | "2160p" => (2160, 2160),
            "2k" | "1440p" => (2048, 2048),
            "1080p" => (1080, 1080),
            "480p" => (640, 640),
            _ => (1024, 1024),
        };
    }
    let (w, h) = match res.as_str() {
        "4k" | "2160p" => (3840, 2160),
        "2k" | "1440p" => (2560, 1440),
        "1080p" => (1920, 1080),
        "720p" => (1280, 720),
        "480p" => (854, 480),
        _ => (1366, 768),
    };
    if portrait {
        (h, w)
    } else {
        (w, h)
    }
}

async fn ingest_video(
    state: &Arc<AppState>,
    username: Option<&str>,
    dir: &Path,
    prompt_id: &str,
    plan: &ValidatedPlan,
) -> Result<Value, AppError> {
    let raw = dir.join("raw.mp4");
    let ffmpeg = state.media_tools.path("ffmpeg");
    let (mut width, mut height) = nominal_dimensions(plan);
    let mut fps = 24.0_f64;
    let mut duration = f64::from(plan.duration);
    let mut poster_path: Option<PathBuf> = None;
    let mut final_video = raw.clone();

    if let Some(ffmpeg) = ffmpeg.as_deref() {
        if let Ok(banner) = audio::run_ffmpeg(
            ffmpeg,
            &[
                "-hide_banner".into(),
                "-i".into(),
                raw.to_string_lossy().into_owned(),
            ],
            true,
        )
        .await
        {
            if let Some(info) = audio::parse_video_info(&banner) {
                width = info.width;
                height = info.height;
                if info.fps.is_finite() && info.fps > 0.0 {
                    fps = info.fps;
                }
                if info.duration.is_finite() && info.duration > 0.0 {
                    duration = info.duration;
                }
            }
        }

        let poster_png = dir.join("poster.png");
        let poster_webp = dir.join("poster.webp");
        if audio::run_ffmpeg(
            ffmpeg,
            &[
                "-hide_banner".into(),
                "-y".into(),
                "-i".into(),
                raw.to_string_lossy().into_owned(),
                "-frames:v".into(),
                "1".into(),
                poster_png.to_string_lossy().into_owned(),
            ],
            false,
        )
        .await
        .is_ok()
        {
            let png = poster_png.clone();
            let webp = poster_webp.clone();
            let converted = tokio::task::spawn_blocking(move || -> Result<(), String> {
                let img = image::open(&png).map_err(|e| e.to_string())?;
                img.save_with_format(&webp, image::ImageFormat::WebP)
                    .map_err(|e| e.to_string())
            })
            .await;
            if matches!(converted, Ok(Ok(()))) && poster_webp.is_file() {
                poster_path = Some(poster_webp);
            }
        }

        let metadata_comment = json!({
            "sui_image_params": {
                "prompt": plan.prompt,
                "model": plan.model.label(),
                "seed": plan.seed_u32.to_string(),
                "width": width,
                "height": height,
                "generationmode": "comfy_partner_video",
            },
            "sui_extra_data": {
                "date": chrono::Local::now().format("%Y-%m-%d").to_string(),
            },
            "mooshie_comfy_partner": {
                "provider": "comfy",
                "model_id": plan.model.id(),
                "variant": plan.variant,
                "resolution": plan.resolution,
                "duration": plan.duration,
                "generate_audio": plan.generate_audio,
            },
        })
        .to_string();

        let tagged = dir.join("tagged.mp4");
        if audio::run_ffmpeg(
            ffmpeg,
            &[
                "-hide_banner".into(),
                "-y".into(),
                "-i".into(),
                raw.to_string_lossy().into_owned(),
                "-map".into(),
                "0".into(),
                "-c".into(),
                "copy".into(),
                "-metadata".into(),
                format!("comment={metadata_comment}"),
                "-movflags".into(),
                "+faststart+use_metadata_tags".into(),
                tagged.to_string_lossy().into_owned(),
            ],
            false,
        )
        .await
        .is_ok()
            && tagged.is_file()
        {
            final_video = tagged;
        }
    }

    let gallery = crate::webserver::user_gallery_dir(username)
        .ok_or_else(|| AppError::Other("Cannot locate gallery folder.".into()))?;
    let pid = prompt_id.to_string();
    let frame_count = (duration * fps).round().max(0.0) as u64;
    let saved = tokio::task::spawn_blocking(move || {
        crate::commands::api::save_video_to_gallery(
            &final_video,
            poster_path.as_deref(),
            &gallery,
            &pid,
            fps,
            frame_count,
            width,
            height,
        )
    })
    .await
    .map_err(|e| AppError::Other(format!("Task failed: {e}")))??;

    Ok(json!({
        "type": "video",
        "prompt_id": prompt_id,
        "persisted": true,
        "video_filename": saved.video_filename,
        "poster_filename": saved.poster_filename,
        "duration_seconds": duration,
        "fps": fps,
        "frame_count": frame_count,
        "width": width,
        "height": height,
    }))
}

/// Start a seamless cloud Comfy Partner video generation job on `api.comfy.org`,
/// returning immediately with a synthetic `prompt_id` whose lifecycle flows
/// through the standard `comfyui:*` events.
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

    if username.is_none() {
        crate::mcp::setups::remember(&params);
    }

    let prompt_id = format!("comfy-h3-{}", uuid::Uuid::new_v4());
    let seed = i64::from(plan.seed_u32);
    let user_opt = username.map(str::to_string);

    state.prompt_queue.insert(&prompt_id, user_opt.clone());
    state.broadcast_queue_positions();

    let bg_state = Arc::clone(state);
    let bg_prompt_id = prompt_id.clone();
    let bg_username = user_opt;
    let label = plan.model.label();
    tokio::spawn(async move {
        sink.emit(
            "comfyui:executing",
            json!({ "prompt_id": bg_prompt_id, "node": label }),
        );
        let dir = std::env::temp_dir().join(format!("mooshie-comfy-h3-{bg_prompt_id}"));
        let run_result: Result<Value, AppError> = async {
            tokio::fs::create_dir_all(&dir).await?;
            let raw_path = dir.join("raw.mp4");
            match submit_and_poll(&bg_state, &sink, &bg_prompt_id, &api_key, &plan).await? {
                PollOutput::Url { url, attach_auth } => {
                    comfy_api::emit_progress(&sink, &bg_prompt_id, label, 96);
                    comfy_api::download_to_file(
                        &bg_state.http_client,
                        &url,
                        attach_auth,
                        &api_key,
                        &raw_path,
                        comfy_api::DOWNLOAD_TIMEOUT,
                        comfy_api::MAX_VIDEO_BYTES,
                        "video",
                    )
                    .await?;
                }
                PollOutput::Bytes(bytes) => {
                    comfy_api::emit_progress(&sink, &bg_prompt_id, label, 96);
                    tokio::fs::write(&raw_path, &bytes).await?;
                }
            }
            comfy_api::emit_progress(&sink, &bg_prompt_id, label, 98);
            ingest_video(
                &bg_state,
                bg_username.as_deref(),
                &dir,
                &bg_prompt_id,
                &plan,
            )
            .await
        }
        .await;

        let _ = tokio::fs::remove_dir_all(&dir).await;

        match run_result {
            Ok(payload) => {
                sink.emit("comfyui:output_video", payload);
                sink.emit(
                    "comfyui:executing",
                    json!({ "prompt_id": bg_prompt_id, "node": Value::Null }),
                );
            }
            Err(err) => {
                log::error!("[comfy-partner-video] job {bg_prompt_id} failed: {err}");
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

    fn video_params(model: &str, variant: &str) -> GenerationParams {
        GenerationParams {
            mode: "video".to_string(),
            positive_prompt: "A girl walking under cherry blossoms".to_string(),
            video_variant: variant.to_string(),
            video_comfy_model: model.to_string(),
            video_comfy_resolution: "768P".to_string(),
            video_duration_seconds: 5.0,
            video_aspect_ratio: "16:9".to_string(),
            video_comfy_audio: true,
            ..Default::default()
        }
    }

    #[test]
    fn resolve_ref_tags_matches_comfy_partner_node_rules() {
        assert_eq!(
            resolve_ref_tags("A shot with @Image1 and @image2 dancing", 2).unwrap(),
            "A shot with Image 1 and Image 2 dancing"
        );
        assert_eq!(resolve_ref_tags("@image only", 1).unwrap(), "Image 1 only");
        assert_eq!(
            resolve_ref_tags("contact foo@image1 for details", 1).unwrap(),
            "contact foo@image1 for details"
        );
        assert!(resolve_ref_tags("missing @Image3", 2).is_err());
    }

    #[test]
    fn preflight_rejects_unsupported_ref2va_models_and_empty_prompts() {
        let mut turbo_ref = video_params("minimax_h3_max_turbo", "ref2va");
        turbo_ref.video_ref_images = vec!["ref.png".into()];
        assert!(build_plan(&turbo_ref, 42).is_err());

        let cloud_ref = video_params("comfy_cloud_h3", "ref2va");
        assert!(build_plan(&cloud_ref, 42).is_err());

        let mut veo_ref = video_params("veo_3_1", "ref2va");
        veo_ref.video_ref_images = vec!["a.png".into()];
        assert!(build_plan(&veo_ref, 42).is_err());

        let h3_ref_empty = video_params("minimax_h3", "ref2va");
        assert!(build_plan(&h3_ref_empty, 42).is_err());

        let mut h3_empty_prompt = video_params("minimax_h3", "fl2va");
        h3_empty_prompt.positive_prompt = "   ".into();
        assert!(build_plan(&h3_empty_prompt, 42).is_err());
    }

    #[test]
    fn request_builders_cover_all_partner_video_models() {
        let h3_plan = build_plan(&video_params("minimax_h3", "fl2va"), 99).unwrap();
        let h3_body = build_minimax_h3_body(&h3_plan, None, None, &[]);
        assert_eq!(h3_body["model"], "MiniMax-H3");
        assert_eq!(h3_body["content"][0]["type"], "text");
        assert_eq!(
            h3_body["content"][0]["text"],
            "A girl walking under cherry blossoms"
        );
        assert_eq!(h3_body["resolution"], "768P");
        assert_eq!(h3_body["ratio"], "16:9");
        assert_eq!(h3_body["seed"], 99);
        assert_eq!(h3_body["aigc_watermark"], false);

        let h3_fl_body = build_minimax_h3_body(
            &h3_plan,
            Some("https://cdn.example/first.png"),
            Some("https://cdn.example/last.png"),
            &[],
        );
        assert!(h3_fl_body.get("ratio").is_none());
        assert_eq!(h3_fl_body["content"][1]["role"], "first_frame");
        assert_eq!(h3_fl_body["content"][2]["role"], "last_frame");

        let mut h3_ref_params = video_params("minimax_h3", "ref2va");
        h3_ref_params.video_aspect_ratio = "auto".into();
        h3_ref_params.video_ref_images = vec!["ref.png".into()];
        let h3_ref_plan = build_plan(&h3_ref_params, 17).unwrap();
        let h3_ref_body = build_minimax_h3_body(
            &h3_ref_plan,
            None,
            None,
            &["https://cdn.example/ref.png".into()],
        );
        assert_eq!(h3_ref_body["ratio"], "adaptive");
        assert_eq!(h3_ref_body["content"][1]["role"], "reference_image");

        let mut max_params = video_params("minimax_h3_max", "ref2va");
        max_params.positive_prompt = "@Image1 walks".into();
        max_params.video_ref_images = vec!["a.png".into()];
        let max_plan = build_plan(&max_params, 12).unwrap();
        assert_eq!(max_plan.prompt, "Image 1 walks");
        let (base, sub, max_body) = build_hailuo_max_endpoint_and_body(
            &max_plan,
            None,
            None,
            &["https://cdn.example/a.png".into()],
        );
        assert_eq!(base, HAILUO_03_MAX_BASE);
        assert_eq!(sub, "reference-to-video");
        assert_eq!(
            max_body["reference_image_urls"],
            json!(["https://cdn.example/a.png"])
        );

        let mut turbo_params = video_params("minimax_h3_max_turbo", "fl2va");
        turbo_params.video_first_frame = Some("f.png".into());
        turbo_params.video_comfy_resolution = "480p".into();
        let turbo_plan = build_plan(&turbo_params, 5).unwrap();
        let (tbase, tsub, tbody) =
            build_hailuo_max_endpoint_and_body(&turbo_plan, Some("https://cdn/f.png"), None, &[]);
        assert_eq!(tbase, HAILUO_03_MAX_TURBO_BASE);
        assert_eq!(tsub, "image-to-video");
        assert_eq!(tbody["resolution"], "480P");

        let mut cloud_params = video_params("comfy_cloud_h3", "fl2va");
        cloud_params.video_comfy_resolution = "720p".into();
        cloud_params.video_first_frame = Some("f.png".into());
        cloud_params.video_last_frame = Some("l.png".into());
        let cloud_plan = build_plan(&cloud_params, 7).unwrap();
        let cloud_body = build_comfy_cloud_body(
            &cloud_plan,
            Some("https://cdn/f.png"),
            Some("https://cdn/l.png"),
        );
        assert_eq!(
            cloud_body["workflow"],
            "minimax-h3/first-last-frame-to-video"
        );
        assert_eq!(cloud_body["inputs"]["resolution"], "720p");

        // Veo 3.1 + Lite 4k clamp + audio flag.
        let mut veo_params = video_params("veo_3_1", "fl2va");
        veo_params.video_comfy_resolution = "4k".into();
        veo_params.video_duration_seconds = 7.0;
        let veo_plan = build_plan(&veo_params, 11).unwrap();
        assert_eq!(veo_plan.duration, 8);
        let veo_body = build_veo_body(&veo_plan, Some("FIRST"), Some("LAST"));
        assert_eq!(veo_body["parameters"]["resolution"], "4k");
        assert_eq!(
            veo_body["instances"][0]["lastFrame"]["bytesBase64Encoded"],
            "LAST"
        );

        let mut veo_lite_params = video_params("veo_3_1_lite", "fl2va");
        veo_lite_params.video_comfy_resolution = "4k".into();
        let veo_lite_plan = build_plan(&veo_lite_params, 1).unwrap();
        assert_eq!(veo_lite_plan.resolution, "720p");

        // Grok Video 1.5 ref2va uses <IMAGE_0> + omits auto ratio in I2V/T2V.
        let mut grok_ref = video_params("grok_video_1_5", "ref2va");
        grok_ref.positive_prompt = "@Image1 and @Image2 wave".into();
        grok_ref.video_ref_images = vec!["1.png".into(), "2.png".into()];
        let grok_plan = build_plan(&grok_ref, 3).unwrap();
        assert_eq!(grok_plan.prompt, "<IMAGE_0> and <IMAGE_1> wave");
        let grok_body = build_grok_video_body(
            &grok_plan,
            None,
            &["https://c/1".into(), "https://c/2".into()],
        );
        assert_eq!(grok_body["model"], "grok-imagine-video-1.5");
        assert_eq!(grok_body["reference_images"].as_array().unwrap().len(), 2);

        let mut grok_lite = video_params("grok_video_1_5_lite", "fl2va");
        grok_lite.video_aspect_ratio = "auto".into();
        let grok_lite_plan = build_plan(&grok_lite, 3).unwrap();
        let grok_lite_body = build_grok_video_body(&grok_lite_plan, None, &[]);
        assert!(grok_lite_body.get("aspect_ratio").is_none());

        // LTX 2.5 Fast / Pro portrait dimensions.
        let mut ltx_params = video_params("ltx_2_5_fast", "fl2va");
        ltx_params.video_comfy_resolution = "1080p".into();
        ltx_params.video_aspect_ratio = "9:16".into();
        ltx_params.video_duration_seconds = 9.0;
        let ltx_plan = build_plan(&ltx_params, 5).unwrap();
        assert_eq!(ltx_plan.duration, 10);
        let (ltx_route, ltx_body) = build_ltx_endpoint_and_body(
            &ltx_plan,
            Some("https://c/f.png"),
            Some("https://c/l.png"),
        );
        assert_eq!(ltx_route, "image-to-video");
        assert_eq!(ltx_body["resolution"], "1080x1920");
        assert_eq!(ltx_body["last_frame_uri"], "https://c/l.png");

        // FLUX 3 Video forbids seed field (`extra="forbid"`).
        let mut flux_params = video_params("flux_3_video", "fl2va");
        flux_params.video_comfy_resolution = "1080p".into();
        flux_params.video_duration_seconds = 12.0;
        let flux_plan = build_plan(&flux_params, 42).unwrap();
        let flux_body =
            build_flux3_video_body(&flux_plan, Some("https://c/1.png"), Some("https://c/2.png"));
        assert_eq!(flux_body["mode"], "i2v");
        assert_eq!(flux_body["resolution"], "fhd");
        assert!(flux_body.get("seed").is_none());
        assert_eq!(
            flux_body["keyframes"],
            json!(["https://c/1.png", "https://c/2.png"])
        );

        // FLUX 3.1 Video (quality & fast): I2V uses start_frame, Ref2V uses references + `image N`, NO seed.
        let mut f31_i2v_p = video_params("flux_3_1_video", "fl2va");
        f31_i2v_p.video_comfy_resolution = "1440p".into();
        f31_i2v_p.video_duration_seconds = 10.0;
        f31_i2v_p.video_aspect_ratio = "auto".into();
        let f31_i2v = build_plan(&f31_i2v_p, 42).unwrap();
        let f31_i2v_body = build_flux31_video_body(&f31_i2v, Some("https://c/start.png"), &[]);
        assert_eq!(f31_i2v_body["mode"], "quality");
        assert_eq!(f31_i2v_body["resolution"], "qhd");
        assert_eq!(f31_i2v_body["aspect_ratio"], "auto");
        assert_eq!(f31_i2v_body["start_frame"], "https://c/start.png");
        assert!(f31_i2v_body.get("references").is_none());
        assert!(f31_i2v_body.get("seed").is_none());

        let mut f31_ref_p = video_params("flux_3_1_video_fast", "ref2va");
        f31_ref_p.positive_prompt = "@Image1 enters beside @Image2".into();
        f31_ref_p.video_ref_images = vec!["1.png".into(), "2.png".into()];
        f31_ref_p.video_comfy_resolution = "2160p".into();
        let f31_ref = build_plan(&f31_ref_p, 7).unwrap();
        assert_eq!(f31_ref.prompt, "image 1 enters beside image 2");
        let f31_ref_body = build_flux31_video_body(
            &f31_ref,
            None,
            &["https://c/1.png".into(), "https://c/2.png".into()],
        );
        assert_eq!(f31_ref_body["mode"], "fast");
        assert_eq!(f31_ref_body["resolution"], "uhd");
        assert!(f31_ref_body.get("start_frame").is_none());
        assert_eq!(
            f31_ref_body["references"],
            json!([
                { "type": "image", "url": "https://c/1.png" },
                { "type": "image", "url": "https://c/2.png" },
            ])
        );
        assert!(f31_ref_body.get("seed").is_none());
    }

    #[test]
    fn comfy_cloud_output_url_validation_allows_only_expected_sources() {
        assert_eq!(
            comfy_api::validate_comfy_cloud_output_url(
                "/proxy/comfy-cloud/assets/out.mp4",
                "video"
            )
            .unwrap(),
            (
                "https://api.comfy.org/proxy/comfy-cloud/assets/out.mp4".into(),
                true
            )
        );
        assert_eq!(
            comfy_api::validate_comfy_cloud_output_url(
                "https://storage.googleapis.com/partner-nodes-assets/abc/clip.mp4?sig=1",
                "video"
            )
            .unwrap(),
            (
                "https://storage.googleapis.com/partner-nodes-assets/abc/clip.mp4?sig=1".into(),
                false
            )
        );
        assert!(comfy_api::validate_comfy_cloud_output_url(
            "/proxy/comfy-cloud/../evil.mp4",
            "video"
        )
        .is_err());
        assert!(comfy_api::validate_comfy_cloud_output_url(
            "https://storage.googleapis.com/unlisted-bucket/clip.mp4",
            "video"
        )
        .is_err());
    }
}
