//! Seamless MiniMax H3 video generation via Comfy Partner Nodes & Comfy Cloud.
//!
//! Calls `https://api.comfy.org` with the caller's Comfy API key (`X-API-KEY`),
//! reusing the Video tab's normal `comfyui:*` progress and `comfyui:output_video`
//! gallery contract so cloud jobs behave identically to a remote GPU worker.
//!
//! Zero `tauri` imports: compiles cleanly in both `desktop` and `server` builds.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

use crate::cloud::scene::audio;
use crate::comfyui::types::GenerationParams;
use crate::error::AppError;
use crate::novelai::EventSink;
use crate::prompt_assistant::comfy::{self, COMFY_API_BASE};
use crate::state::AppState;

const NODE_LABEL: &str = "MiniMax H3 (Comfy Cloud)";
const SUBMIT_TIMEOUT: Duration = Duration::from_secs(120);
const POLL_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
const MAX_VIDEO_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_POLL_TIME: Duration = Duration::from_secs(35 * 60);
const MAX_POLL_ERRORS: u32 = 12;
const MAX_REF_IMAGES: usize = 9;

const HAILUO_03_CREATE_PATH: &str = "/proxy/minimax/v2/video_generation";
const HAILUO_03_QUERY_PATH: &str = "/proxy/minimax/v2/query/video_generation";
const HAILUO_03_MAX_BASE: &str = "/proxy/fal/minimax/h3-max";
const HAILUO_03_MAX_TURBO_BASE: &str = "/proxy/fal/minimax/h3-max-turbo";
const COMFY_CLOUD_GENERATE_PATH: &str = "/proxy/comfy-cloud/workflow/generate";
const COMFY_CLOUD_TASK_BASE: &str = "/proxy/comfy-cloud/workflow/tasks";

const ALLOWED_GCS_BUCKETS: &[&str] = &[
    "comfy-cloud-assets",
    "comfy-cloud-assets-stg",
    "comfy-cloud-assets-test",
    "partner-nodes-assets",
    "partner-nodes-assets-staging",
];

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
}

impl ComfyH3Model {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "minimax_h3_max" | "minimax h3 max" => Self::MinimaxH3Max,
            "minimax_h3_max_turbo" | "minimax h3 max turbo" => Self::MinimaxH3MaxTurbo,
            "comfy_cloud_h3" | "comfy cloud" => Self::ComfyCloudH3,
            _ => Self::MinimaxH3,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::MinimaxH3 => "minimax_h3",
            Self::MinimaxH3Max => "minimax_h3_max",
            Self::MinimaxH3MaxTurbo => "minimax_h3_max_turbo",
            Self::ComfyCloudH3 => "comfy_cloud_h3",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MinimaxH3 => "MiniMax H3",
            Self::MinimaxH3Max => "MiniMax H3 Max",
            Self::MinimaxH3MaxTurbo => "MiniMax H3 Max Turbo",
            Self::ComfyCloudH3 => "Comfy Cloud H3 [Beta]",
        }
    }

    pub fn min_duration(self) -> u32 {
        match self {
            Self::MinimaxH3 => 4,
            Self::MinimaxH3Max | Self::MinimaxH3MaxTurbo | Self::ComfyCloudH3 => 5,
        }
    }

    pub fn supports_ref2va(self) -> bool {
        matches!(self, Self::MinimaxH3 | Self::MinimaxH3Max)
    }

    pub fn poll_interval(self) -> Duration {
        match self {
            Self::MinimaxH3 => Duration::from_secs(10),
            Self::MinimaxH3Max | Self::MinimaxH3MaxTurbo | Self::ComfyCloudH3 => {
                Duration::from_secs(5)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct ValidatedPlan {
    model: ComfyH3Model,
    variant: &'static str,
    prompt: String,
    resolution: String,
    duration: u32,
    aspect_ratio: String,
    seed_u32: u32,
    first_frame: Option<String>,
    last_frame: Option<String>,
    ref_images: Vec<String>,
}

/// Resolve `@Image1..@Image9` references using ComfyUI's exact rules from
/// `nodes_minimax.py::_hailuo03_resolve_ref_tags` (`@Image1` -> `Image 1`).
pub fn resolve_ref_tags(prompt: &str, image_count: usize) -> Result<String, AppError> {
    let bytes = prompt.as_bytes();
    let mut out = String::with_capacity(prompt.len());
    let mut pos = 0;
    let mut prev_end: isize = -1;
    let mut idx = 0;

    while idx < bytes.len() {
        if bytes[idx] != b'@' {
            let ch = prompt[idx..].chars().next().expect("valid utf8 boundary");
            idx += ch.len_utf8();
            continue;
        }

        let start = idx;
        let preceded_by_word = start > 0
            && (start as isize) != prev_end
            && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        if preceded_by_word {
            idx += 1;
            continue;
        }

        let after_at = &prompt[start + 1..];
        let is_image_kw = after_at.len() >= 5 && after_at[..5].eq_ignore_ascii_case("image");
        if !is_image_kw {
            idx += 1;
            continue;
        }

        let mut end = start + 6;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        // `(?!\w)` check on ASCII boundary.
        if end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
            idx += 1;
            continue;
        }

        let digits = &prompt[start + 6..end];
        let ref_index = if digits.is_empty() {
            1usize
        } else {
            digits.parse::<usize>().map_err(|_| {
                AppError::InvalidWorkflow(format!(
                    "Invalid @Image reference index in prompt: @{digits}"
                ))
            })?
        };
        if ref_index == 0 || ref_index > image_count {
            return Err(AppError::InvalidWorkflow(format!(
                "The prompt references @Image{ref_index}, but {image_count} reference image(s) are attached."
            )));
        }

        out.push_str(&prompt[pos..start]);
        out.push_str(&format!("Image {ref_index}"));
        pos = end;
        prev_end = end as isize;
        idx = end;
    }

    out.push_str(&prompt[pos..]);
    Ok(out)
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
    }
}

fn normalize_ratio(raw: &str, allow_portrait_2_3: bool) -> &'static str {
    match raw.trim() {
        "16:9" => "16:9",
        "4:3" => "4:3",
        "1:1" => "1:1",
        "3:4" => "3:4",
        "9:16" => "9:16",
        "21:9" => "21:9",
        "2:3" if allow_portrait_2_3 => "2:3",
        "3:2" if allow_portrait_2_3 => "3:2",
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
            "{} only supports First-Last Frame / Text-to-Video mode. Switch to MiniMax H3 or MiniMax H3 Max for reference-to-video.",
            model.label()
        )));
    }

    let ref_images: Vec<String> = params
        .video_ref_images
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(MAX_REF_IMAGES)
        .collect();
    let first_frame = params
        .video_first_frame
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let last_frame = if first_frame.is_some() {
        params
            .video_last_frame
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    } else {
        None
    };

    let prompt = if variant == "ref2va" {
        if ref_images.is_empty() {
            return Err(AppError::InvalidWorkflow(
                "Reference-to-Video requires at least one reference image.".into(),
            ));
        }
        resolve_ref_tags(prompt_raw, ref_images.len())?
    } else {
        prompt_raw.to_string()
    };

    let duration_f = if params.video_duration_seconds.is_finite() {
        params.video_duration_seconds.round()
    } else {
        5.0
    };
    let duration = (duration_f.max(0.0) as u32).clamp(model.min_duration(), 15);
    let resolution = normalize_resolution(model, &params.video_comfy_resolution);
    let aspect_ratio = normalize_ratio(
        &params.video_aspect_ratio,
        model == ComfyH3Model::ComfyCloudH3,
    )
    .to_string();
    let seed_u32 = u32::try_from(resolved_seed.rem_euclid(i64::from(u32::MAX) + 1)).unwrap_or(42);

    Ok(ValidatedPlan {
        model,
        variant,
        prompt,
        resolution,
        duration,
        aspect_ratio,
        seed_u32,
        first_frame,
        last_frame,
        ref_images,
    })
}

fn sniff_image_mime<'a>(bytes: &[u8], filename: &str) -> (&'a str, &'a str) {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", "png")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        ("image/webp", "webp")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        ("image/jpeg", "jpg")
    } else if filename.to_ascii_lowercase().ends_with(".webp") {
        ("image/webp", "webp")
    } else if filename.to_ascii_lowercase().ends_with(".jpg")
        || filename.to_ascii_lowercase().ends_with(".jpeg")
    {
        ("image/jpeg", "jpg")
    } else {
        ("image/png", "png")
    }
}

async fn upload_input_image(
    state: &AppState,
    api_key: &str,
    filename: &str,
) -> Result<String, AppError> {
    let bytes = state.get_input_image_bytes(filename, "").await?;
    let (content_type, ext) = sniff_image_mime(&bytes, filename);
    comfy::upload_bytes(
        &state.http_client,
        api_key,
        bytes,
        &format!("frame.{ext}"),
        content_type,
    )
    .await
}

fn explicit_ratio_or_default(aspect: &str, default: &str) -> String {
    if matches!(aspect, "" | "auto" | "adaptive") {
        default.to_string()
    } else {
        aspect.to_string()
    }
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
    if plan.variant == "ref2va" {
        for url in ref_urls {
            content.push(json!({
                "type": "image_url",
                "image_url": { "url": url },
                "role": "reference_image",
            }));
        }
    } else {
        if let Some(url) = first_url {
            content.push(json!({
                "type": "image_url",
                "image_url": { "url": url },
                "role": "first_frame",
            }));
        }
        if let Some(url) = last_url {
            content.push(json!({
                "type": "image_url",
                "image_url": { "url": url },
                "role": "last_frame",
            }));
        }
    }

    let mut body = json!({
        "model": "MiniMax-H3",
        "content": content,
        "resolution": plan.resolution,
        "duration": plan.duration,
        "seed": plan.seed_u32,
        "aigc_watermark": false,
    });
    if plan.variant == "ref2va" {
        let ratio = if plan.aspect_ratio == "auto" {
            "adaptive".to_string()
        } else {
            plan.aspect_ratio.clone()
        };
        body["ratio"] = json!(ratio);
    } else if first_url.is_none() {
        body["ratio"] = json!(explicit_ratio_or_default(&plan.aspect_ratio, "16:9"));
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

fn is_dot_clean_path(decoded: &str) -> bool {
    !decoded
        .split('/')
        .any(|segment| segment == "." || segment == "..")
}

/// Validate and normalize an output video URL from Comfy Cloud (mirrors
/// `comfy_api_nodes/nodes_comfy_cloud.py::_validated_output_url`).
pub fn validate_comfy_cloud_output_url(raw: &str) -> Result<(String, bool), AppError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('/') {
        if !trimmed.starts_with("/proxy/comfy-cloud/") || !is_dot_clean_path(trimmed) {
            return Err(AppError::Other(
                "Comfy Cloud returned an invalid relative video URL.".into(),
            ));
        }
        return Ok((format!("{COMFY_API_BASE}{trimmed}"), true));
    }
    let url = url::Url::parse(trimmed)
        .map_err(|_| AppError::Other("Comfy Cloud returned a malformed video URL.".into()))?;
    let host_ok = url
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("storage.googleapis.com"));
    let path = url.path();
    let bucket = path.trim_start_matches('/').split('/').next().unwrap_or("");
    if url.scheme() != "https"
        || !host_ok
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || !is_dot_clean_path(path)
        || !ALLOWED_GCS_BUCKETS.contains(&bucket)
    {
        return Err(AppError::Other(
            "Comfy Cloud returned an unexpected output video URL.".into(),
        ));
    }
    Ok((url.to_string(), false))
}

fn validate_https_cdn_url(raw: &str) -> Result<String, AppError> {
    let url = url::Url::parse(raw.trim())
        .map_err(|_| AppError::Other("Comfy returned a malformed video download URL.".into()))?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(AppError::Other(
            "Comfy returned a non-HTTPS video download URL.".into(),
        ));
    }
    Ok(url.to_string())
}

fn log_credits_header(headers: &reqwest::header::HeaderMap, context: &str) {
    if let Some(val) = headers
        .get(comfy::PRICE_CREDITS_HEADER)
        .and_then(|v| v.to_str().ok())
    {
        log::info!("[comfy-h3] {context} credits used: {val}");
    }
}

async fn api_json_request(
    client: &reqwest::Client,
    method: reqwest::Method,
    path: &str,
    api_key: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<Value, AppError> {
    let url = format!("{COMFY_API_BASE}{path}");
    let mut req =
        comfy::attach_comfy_headers(client.request(method, &url).timeout(timeout), api_key);
    if let Some(payload) = body {
        req = req.json(payload);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| AppError::Other(format!("Comfy API request failed: {e}")))?;

    if !resp.status().is_success() {
        let mut resp = resp;
        let status = resp.status();
        let (bytes, _) = crate::prompt_assistant::server::read_limited(&mut resp, 16 * 1024)
            .await
            .unwrap_or_default();
        let detail =
            crate::http_error::detail_suffix(status.as_u16(), &String::from_utf8_lossy(&bytes));
        if let Some(mapped) = comfy::map_http_error("comfy", COMFY_API_BASE, status, &detail) {
            return Err(mapped);
        }
        return Err(AppError::Other(format!(
            "Comfy API returned HTTP {}{detail}",
            status.as_u16()
        )));
    }

    log_credits_header(resp.headers(), path);
    crate::prompt_assistant::server::bounded_json(resp, MAX_JSON_BYTES, "Comfy API response").await
}

fn emit_progress(sink: &EventSink, prompt_id: &str, value: u32) {
    sink.emit(
        "comfyui:progress",
        json!({ "prompt_id": prompt_id, "value": value.min(99), "max": 100, "node": NODE_LABEL }),
    );
}

fn time_progress(elapsed: Duration, duration_seconds: u32) -> u32 {
    let expected = 45.0 + f64::from(duration_seconds) * 10.0;
    (5.0 + 90.0 * (elapsed.as_secs_f64() / expected).min(1.0)) as u32
}

async fn sleep_or_cancelled(state: &AppState, prompt_id: &str, total: Duration) -> bool {
    let step = Duration::from_secs(1);
    let end = Instant::now() + total;
    loop {
        if state.prompt_queue.is_cancelled(prompt_id) {
            return true;
        }
        let now = Instant::now();
        if now >= end {
            return false;
        }
        tokio::time::sleep((end - now).min(step)).await;
    }
}

async fn submit_and_poll(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    api_key: &str,
    plan: &ValidatedPlan,
) -> Result<(String, bool), AppError> {
    emit_progress(sink, prompt_id, 2);

    let first_url = match plan.first_frame.as_deref() {
        Some(name) => Some(upload_input_image(state, api_key, name).await?),
        None => None,
    };
    let last_url = match plan.last_frame.as_deref() {
        Some(name) => Some(upload_input_image(state, api_key, name).await?),
        None => None,
    };
    let mut ref_urls = Vec::with_capacity(plan.ref_images.len());
    for name in &plan.ref_images {
        ref_urls.push(upload_input_image(state, api_key, name).await?);
    }

    if state.prompt_queue.is_cancelled(prompt_id) {
        return Err(AppError::Other("Video generation cancelled.".into()));
    }
    emit_progress(sink, prompt_id, 5);

    let started = Instant::now();
    let mut consecutive_errors = 0u32;

    match plan.model {
        ComfyH3Model::MinimaxH3 => {
            let body =
                build_minimax_h3_body(plan, first_url.as_deref(), last_url.as_deref(), &ref_urls);
            let created = api_json_request(
                &state.http_client,
                reqwest::Method::POST,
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
                })?
                .to_string();
            let poll_path = format!("{HAILUO_03_QUERY_PATH}/{task_id}");
            loop {
                if sleep_or_cancelled(state, prompt_id, plan.model.poll_interval()).await {
                    return Err(AppError::Other("Video generation cancelled.".into()));
                }
                if started.elapsed() > MAX_POLL_TIME {
                    return Err(AppError::Other(
                        "Comfy MiniMax H3 timed out waiting for completion.".into(),
                    ));
                }
                match api_json_request(
                    &state.http_client,
                    reqwest::Method::GET,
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
                        let status = task["status"].as_str().unwrap_or("").to_ascii_lowercase();
                        match status.as_str() {
                            "succeeded" | "succeed" | "success" | "completed" | "finished"
                            | "done" | "complete" => {
                                let url = task["content"]["url"].as_str().ok_or_else(|| {
                                    AppError::Other(
                                        "MiniMax H3 completed without returning a video URL."
                                            .into(),
                                    )
                                })?;
                                return Ok((validate_https_cdn_url(url)?, false));
                            }
                            "failed" | "cancelled" | "canceled" | "expired" | "error" => {
                                let msg = task["error"]["message"]
                                    .as_str()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or("MiniMax H3 task failed.");
                                return Err(AppError::Other(msg.to_string()));
                            }
                            _ => {
                                emit_progress(
                                    sink,
                                    prompt_id,
                                    time_progress(started.elapsed(), plan.duration),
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
            let submit_path = format!("{base}/{sub}");
            let created = api_json_request(
                &state.http_client,
                reqwest::Method::POST,
                &submit_path,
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
                })?
                .to_string();
            let status_path = format!("{base}/requests/{request_id}/status");
            let result_path = format!("{base}/requests/{request_id}");
            loop {
                if sleep_or_cancelled(state, prompt_id, plan.model.poll_interval()).await {
                    return Err(AppError::Other("Video generation cancelled.".into()));
                }
                if started.elapsed() > MAX_POLL_TIME {
                    return Err(AppError::Other(
                        "MiniMax H3 Max timed out waiting for completion.".into(),
                    ));
                }
                match api_json_request(
                    &state.http_client,
                    reqwest::Method::GET,
                    &status_path,
                    api_key,
                    None,
                    POLL_TIMEOUT,
                )
                .await
                {
                    Ok(v) => {
                        consecutive_errors = 0;
                        let status = v["status"].as_str().unwrap_or("").to_ascii_uppercase();
                        match status.as_str() {
                            "COMPLETED" | "SUCCEEDED" | "DONE" => break,
                            "FAILED" | "CANCELLED" | "CANCELED" | "ERROR" => {
                                return Err(AppError::Other(format!(
                                    "{} task failed ({status}).",
                                    plan.model.label()
                                )));
                            }
                            _ => {
                                emit_progress(
                                    sink,
                                    prompt_id,
                                    time_progress(started.elapsed(), plan.duration),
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
            let result = api_json_request(
                &state.http_client,
                reqwest::Method::GET,
                &result_path,
                api_key,
                None,
                POLL_TIMEOUT,
            )
            .await?;
            let url = result["video"]["url"].as_str().ok_or_else(|| {
                AppError::Other("MiniMax H3 Max completed without returning a video URL.".into())
            })?;
            Ok((validate_https_cdn_url(url)?, false))
        }
        ComfyH3Model::ComfyCloudH3 => {
            let body = build_comfy_cloud_body(plan, first_url.as_deref(), last_url.as_deref());
            let created = api_json_request(
                &state.http_client,
                reqwest::Method::POST,
                COMFY_CLOUD_GENERATE_PATH,
                api_key,
                Some(&body),
                SUBMIT_TIMEOUT,
            )
            .await?;
            let task_id = created["task_id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::Other("Comfy Cloud did not return a task_id.".into()))?
                .to_string();
            let encoded_id =
                percent_encoding::utf8_percent_encode(&task_id, percent_encoding::NON_ALPHANUMERIC)
                    .to_string();
            let poll_path = format!("{COMFY_CLOUD_TASK_BASE}/{encoded_id}");
            let cancel_path = format!("{poll_path}/cancel");
            loop {
                if sleep_or_cancelled(state, prompt_id, plan.model.poll_interval()).await {
                    let _ = api_json_request(
                        &state.http_client,
                        reqwest::Method::POST,
                        &cancel_path,
                        api_key,
                        None,
                        Duration::from_secs(10),
                    )
                    .await;
                    return Err(AppError::Other("Video generation cancelled.".into()));
                }
                if started.elapsed() > MAX_POLL_TIME {
                    return Err(AppError::Other(
                        "Comfy Cloud H3 timed out waiting for completion.".into(),
                    ));
                }
                match api_json_request(
                    &state.http_client,
                    reqwest::Method::GET,
                    &poll_path,
                    api_key,
                    None,
                    POLL_TIMEOUT,
                )
                .await
                {
                    Ok(v) => {
                        consecutive_errors = 0;
                        let status = v["status"].as_str().unwrap_or("").to_ascii_lowercase();
                        match status.as_str() {
                            "succeeded" | "succeed" | "success" | "completed" | "finished"
                            | "done" | "complete" => {
                                let out_url = v["output_url"].as_str().ok_or_else(|| {
                                    AppError::Other(
                                        "Comfy Cloud completed without an output_url.".into(),
                                    )
                                })?;
                                return validate_comfy_cloud_output_url(out_url);
                            }
                            "failed" | "cancelled" | "canceled" | "error" => {
                                let msg = v["error"]
                                    .as_str()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or("Comfy Cloud workflow failed.");
                                return Err(AppError::Other(msg.to_string()));
                            }
                            _ => {
                                let pct = v["progress"]
                                    .as_f64()
                                    .filter(|p| p.is_finite())
                                    .map(|p| p.clamp(5.0, 95.0) as u32)
                                    .unwrap_or_else(|| {
                                        time_progress(started.elapsed(), plan.duration)
                                    });
                                emit_progress(sink, prompt_id, pct);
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
    }
}

async fn download_video(
    client: &reqwest::Client,
    url: &str,
    attach_auth: bool,
    api_key: &str,
    dest: &Path,
) -> Result<(), AppError> {
    let req = if attach_auth {
        comfy::attach_comfy_headers(client.get(url).timeout(DOWNLOAD_TIMEOUT), api_key)
    } else {
        // External signed GCS / CDN URLs must never receive X-API-KEY.
        client.get(url).timeout(DOWNLOAD_TIMEOUT)
    };
    let mut resp = req
        .send()
        .await
        .map_err(|e| AppError::Other(format!("Failed to download generated video: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "Downloading generated video failed (HTTP {}).",
            resp.status().as_u16()
        )));
    }
    let mut file = tokio::fs::File::create(dest).await?;
    let mut written: u64 = 0;
    while let Some(chunk) = resp.chunk().await? {
        written = written.saturating_add(chunk.len() as u64);
        if written > MAX_VIDEO_BYTES {
            return Err(AppError::Other(
                "Downloaded video exceeded 1 GiB size limit.".into(),
            ));
        }
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

fn nominal_dimensions(plan: &ValidatedPlan) -> (u32, u32) {
    let high = plan.resolution == "2K";
    let low = plan.resolution.eq_ignore_ascii_case("480p");
    match plan.aspect_ratio.as_str() {
        "9:16" => {
            if high {
                (1440, 2560)
            } else if low {
                (480, 854)
            } else {
                (768, 1366)
            }
        }
        "1:1" => {
            if high {
                (2048, 2048)
            } else if low {
                (640, 640)
            } else {
                (1024, 1024)
            }
        }
        _ => {
            if high {
                (2560, 1440)
            } else if low {
                (854, 480)
            } else {
                (1366, 768)
            }
        }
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
                "generationmode": "comfy_minimax_h3",
            },
            "sui_extra_data": {
                "date": chrono::Local::now().format("%Y-%m-%d").to_string(),
            },
            "mooshie_comfy_h3": {
                "provider": "comfy",
                "model_id": plan.model.id(),
                "variant": plan.variant,
                "resolution": plan.resolution,
                "duration": plan.duration,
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

/// Start a seamless cloud MiniMax H3 video generation job on `api.comfy.org`,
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
                "No Comfy Credits API key configured. Add your ck_... key in Settings > Cloud Providers."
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
    tokio::spawn(async move {
        sink.emit(
            "comfyui:executing",
            json!({ "prompt_id": bg_prompt_id, "node": NODE_LABEL }),
        );
        let dir = std::env::temp_dir().join(format!("mooshie-comfy-h3-{bg_prompt_id}"));
        let run_result: Result<Value, AppError> = async {
            tokio::fs::create_dir_all(&dir).await?;
            let (url, attach_auth) =
                submit_and_poll(&bg_state, &sink, &bg_prompt_id, &api_key, &plan).await?;
            emit_progress(&sink, &bg_prompt_id, 96);
            download_video(
                &bg_state.http_client,
                &url,
                attach_auth,
                &api_key,
                &dir.join("raw.mp4"),
            )
            .await?;
            emit_progress(&sink, &bg_prompt_id, 98);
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
                log::error!("[comfy-h3] job {bg_prompt_id} failed: {err}");
                sink.emit(
                    "comfyui:execution_error",
                    json!({
                        "prompt_id": bg_prompt_id,
                        "exception_message": err.to_string(),
                        "node_type": NODE_LABEL,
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
        // Email-style prefix is left alone.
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

        let h3_ref_empty = video_params("minimax_h3", "ref2va");
        assert!(build_plan(&h3_ref_empty, 42).is_err());

        let mut h3_empty_prompt = video_params("minimax_h3", "fl2va");
        h3_empty_prompt.positive_prompt = "   ".into();
        assert!(build_plan(&h3_empty_prompt, 42).is_err());
    }

    #[test]
    fn request_builders_cover_all_four_models() {
        let h3_plan = build_plan(&video_params("minimax_h3", "fl2va"), 99).unwrap();
        let h3_body = build_minimax_h3_body(&h3_plan, None, None, &[]);
        assert_eq!(h3_body["model"], "MiniMax-H3");
        assert_eq!(h3_body["resolution"], "768P");
        assert_eq!(h3_body["ratio"], "16:9");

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
    }

    #[test]
    fn comfy_cloud_output_url_validation_allows_only_expected_sources() {
        assert_eq!(
            validate_comfy_cloud_output_url("/proxy/comfy-cloud/assets/out.mp4").unwrap(),
            (
                "https://api.comfy.org/proxy/comfy-cloud/assets/out.mp4".into(),
                true
            )
        );
        assert_eq!(
            validate_comfy_cloud_output_url(
                "https://storage.googleapis.com/partner-nodes-assets/abc/clip.mp4?sig=1"
            )
            .unwrap(),
            (
                "https://storage.googleapis.com/partner-nodes-assets/abc/clip.mp4?sig=1".into(),
                false
            )
        );
        assert!(validate_comfy_cloud_output_url("/proxy/comfy-cloud/../evil.mp4").is_err());
        assert!(validate_comfy_cloud_output_url(
            "https://storage.googleapis.com/unlisted-bucket/clip.mp4"
        )
        .is_err());
        assert!(validate_comfy_cloud_output_url(
            "http://storage.googleapis.com/comfy-cloud-assets/a.mp4"
        )
        .is_err());
    }
}
