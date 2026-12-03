//! Shared HTTP, upload, polling, download, and tag helpers for Comfy Credits
//! Partner Nodes and Comfy Cloud workflows (`https://api.comfy.org`).
//!
//! Zero `tauri` imports: compiles cleanly in both `desktop` and `server` builds.

use std::io::Cursor;
use std::path::Path;
use std::time::{Duration, Instant};

use reqwest::Method;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

use crate::error::AppError;
use crate::novelai::EventSink;
use crate::prompt_assistant::comfy::{self, COMFY_API_BASE};
use crate::state::AppState;

pub const SUBMIT_TIMEOUT: Duration = Duration::from_secs(120);
pub const POLL_TIMEOUT: Duration = Duration::from_secs(30);
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
pub const IMAGE_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
pub const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_INLINE_JSON_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_VIDEO_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_IMAGE_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_POLL_ERRORS: u32 = 12;

pub const COMFY_CLOUD_GENERATE_PATH: &str = "/proxy/comfy-cloud/workflow/generate";
pub const COMFY_CLOUD_TASK_BASE: &str = "/proxy/comfy-cloud/workflow/tasks";
pub const BFL_POLL_PROXY_PATH: &str = "/proxy/bfl/v1/get_result";

pub const ALLOWED_GCS_BUCKETS: &[&str] = &[
    "comfy-cloud-assets",
    "comfy-cloud-assets-stg",
    "comfy-cloud-assets-test",
    "partner-nodes-assets",
    "partner-nodes-assets-staging",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefTagStyle {
    /// `@Image1` -> `Image 1` (MiniMax, Qwen).
    SpaceOneBased,
    /// `@Image1` -> `image 1` (Krea).
    LowerSpaceOneBased,
    /// `@Image1` -> `<IMAGE_0>` (xAI Grok).
    GrokZeroBased,
}

/// Resolve `@ImageN` references across Comfy Partner Nodes using word-boundary rules.
pub fn resolve_ref_tags(
    prompt: &str,
    image_count: usize,
    style: RefTagStyle,
) -> Result<String, AppError> {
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
        match style {
            RefTagStyle::SpaceOneBased => out.push_str(&format!("Image {ref_index}")),
            RefTagStyle::LowerSpaceOneBased => out.push_str(&format!("image {ref_index}")),
            RefTagStyle::GrokZeroBased => out.push_str(&format!("<IMAGE_{}>", ref_index - 1)),
        }
        pos = end;
        prev_end = end as isize;
        idx = end;
    }

    out.push_str(&prompt[pos..]);
    Ok(out)
}

pub fn is_dot_clean_path(decoded: &str) -> bool {
    !decoded
        .split('/')
        .any(|segment| segment == "." || segment == "..")
}

/// Resolve a relative API path (`/proxy/...` or `/v2/...`) or exact `COMFY_API_BASE` URL,
/// rejecting external origins so `X-API-KEY` is never sent off-origin.
pub fn resolve_comfy_api_url(path_or_url: &str) -> Result<String, AppError> {
    let trimmed = path_or_url.trim();
    if trimmed.starts_with('/') {
        let path_part = trimmed.split('?').next().unwrap_or(trimmed);
        if !is_dot_clean_path(path_part) {
            return Err(AppError::Other("Invalid Comfy API path.".into()));
        }
        return Ok(format!("{COMFY_API_BASE}{trimmed}"));
    }
    let parsed =
        url::Url::parse(trimmed).map_err(|_| AppError::Other("Malformed Comfy API URL.".into()))?;
    let expected = url::Url::parse(COMFY_API_BASE).expect("valid COMFY_API_BASE");
    if parsed.scheme() != expected.scheme()
        || parsed.host_str() != expected.host_str()
        || parsed.port_or_known_default() != expected.port_or_known_default()
        || !is_dot_clean_path(parsed.path())
    {
        return Err(AppError::Other(
            "Refusing to send Comfy credentials to an unverified host.".into(),
        ));
    }
    Ok(parsed.to_string())
}

/// Validate and normalize an output URL returned by Comfy Cloud (`media_kind` is `"image"`,
/// `"video"`, or `"audio"`). Returns `(url, attach_comfy_auth)`.
pub fn validate_comfy_cloud_output_url(
    raw: &str,
    media_kind: &str,
) -> Result<(String, bool), AppError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('/') {
        let path_part = trimmed.split('?').next().unwrap_or(trimmed);
        if !path_part.starts_with("/proxy/comfy-cloud/") || !is_dot_clean_path(path_part) {
            return Err(AppError::Other(format!(
                "Comfy Cloud returned an invalid relative {media_kind} URL."
            )));
        }
        return Ok((format!("{COMFY_API_BASE}{trimmed}"), true));
    }
    let url = url::Url::parse(trimmed).map_err(|_| {
        AppError::Other(format!(
            "Comfy Cloud returned a malformed {media_kind} URL."
        ))
    })?;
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
        return Err(AppError::Other(format!(
            "Comfy Cloud returned an unexpected output {media_kind} URL."
        )));
    }
    Ok((url.to_string(), false))
}

pub fn validate_https_cdn_url(raw: &str, media_kind: &str) -> Result<(String, bool), AppError> {
    let trimmed = raw.trim();
    if trimmed.starts_with("/proxy/")
        && is_dot_clean_path(trimmed.split('?').next().unwrap_or(trimmed))
    {
        return Ok((format!("{COMFY_API_BASE}{trimmed}"), true));
    }
    let url = url::Url::parse(trimmed)
        .map_err(|_| AppError::Other(format!("Comfy returned a malformed {media_kind} URL.")))?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(AppError::Other(format!(
            "Comfy returned a non-HTTPS {media_kind} download URL."
        )));
    }
    let attach_auth = url.as_str().starts_with(COMFY_API_BASE);
    Ok((url.to_string(), attach_auth))
}

pub fn log_credits_header(headers: &reqwest::header::HeaderMap, context: &str) {
    if let Some(val) = headers
        .get(comfy::PRICE_CREDITS_HEADER)
        .and_then(|v| v.to_str().ok())
    {
        log::info!("[comfy-partner] {context} credits used: {val}");
    }
}

async fn send_comfy_request(
    req: reqwest::RequestBuilder,
    context: &str,
    max_bytes: usize,
) -> Result<Value, AppError> {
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

    log_credits_header(resp.headers(), context);
    crate::prompt_assistant::server::bounded_json(resp, max_bytes, "Comfy API response").await
}

pub async fn api_json_request(
    client: &reqwest::Client,
    method: Method,
    path_or_url: &str,
    api_key: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<Value, AppError> {
    api_json_request_with_query(
        client,
        method,
        path_or_url,
        &[],
        api_key,
        body,
        timeout,
        MAX_JSON_BYTES,
    )
    .await
}

pub async fn api_json_request_limit(
    client: &reqwest::Client,
    method: Method,
    path_or_url: &str,
    api_key: &str,
    body: Option<&Value>,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Value, AppError> {
    api_json_request_with_query(
        client,
        method,
        path_or_url,
        &[],
        api_key,
        body,
        timeout,
        max_bytes,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn api_json_request_with_query(
    client: &reqwest::Client,
    method: Method,
    path_or_url: &str,
    query: &[(&str, &str)],
    api_key: &str,
    body: Option<&Value>,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Value, AppError> {
    let url = resolve_comfy_api_url(path_or_url)?;
    let mut req =
        comfy::attach_comfy_headers(client.request(method, &url).timeout(timeout), api_key);
    if !query.is_empty() {
        req = req.query(query);
    }
    if let Some(payload) = body {
        req = req.json(payload);
    }
    send_comfy_request(req, path_or_url, max_bytes).await
}

pub async fn api_multipart_request(
    client: &reqwest::Client,
    path_or_url: &str,
    api_key: &str,
    form: reqwest::multipart::Form,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Value, AppError> {
    let url = resolve_comfy_api_url(path_or_url)?;
    let req =
        comfy::attach_comfy_headers(client.post(&url).timeout(timeout), api_key).multipart(form);
    send_comfy_request(req, path_or_url, max_bytes).await
}

pub fn emit_progress(sink: &EventSink, prompt_id: &str, node_label: &str, value: u32) {
    sink.emit(
        "comfyui:progress",
        json!({
            "prompt_id": prompt_id,
            "value": value.min(99),
            "max": 100,
            "node": node_label,
        }),
    );
}

pub fn time_progress(elapsed: Duration, duration_seconds: u32) -> u32 {
    let expected = (duration_seconds.max(1) as f32 * 14.0).max(45.0);
    let frac = (elapsed.as_secs_f32() / expected).clamp(0.0, 1.0);
    5 + (frac * 88.0).round() as u32
}

pub async fn sleep_or_cancelled(state: &AppState, prompt_id: &str, total: Duration) -> bool {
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

/// Submit and poll a `/proxy/comfy-cloud/workflow/generate` workflow task.
#[allow(clippy::too_many_arguments)]
pub async fn submit_and_poll_comfy_cloud(
    state: &AppState,
    sink: Option<(&EventSink, &str, &str)>,
    prompt_id: &str,
    api_key: &str,
    body: &Value,
    poll_interval: Duration,
    max_poll_time: Duration,
    duration_hint: u32,
    media_kind: &str,
) -> Result<(String, bool), AppError> {
    let created = api_json_request(
        &state.http_client,
        Method::POST,
        COMFY_CLOUD_GENERATE_PATH,
        api_key,
        Some(body),
        SUBMIT_TIMEOUT,
    )
    .await?;
    let task_id = created["task_id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Other("Comfy Cloud did not return a task_id.".into()))?;
    let encoded_id =
        percent_encoding::utf8_percent_encode(task_id, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    let poll_path = format!("{COMFY_CLOUD_TASK_BASE}/{encoded_id}");
    let cancel_path = format!("{poll_path}/cancel");

    let started = Instant::now();
    let mut consecutive_errors = 0u32;

    loop {
        if sleep_or_cancelled(state, prompt_id, poll_interval).await {
            let _ = api_json_request(
                &state.http_client,
                Method::POST,
                &cancel_path,
                api_key,
                None,
                Duration::from_secs(10),
            )
            .await;
            return Err(AppError::Other("Generation cancelled.".into()));
        }
        if started.elapsed() > max_poll_time {
            return Err(AppError::Other(
                "Comfy Cloud workflow timed out waiting for completion.".into(),
            ));
        }
        match api_json_request(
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
                let status = v["status"].as_str().unwrap_or("").to_ascii_lowercase();
                match status.as_str() {
                    "succeeded" | "succeed" | "success" | "completed" | "finished" | "done"
                    | "complete" => {
                        let out_url = v["output_url"].as_str().ok_or_else(|| {
                            AppError::Other("Comfy Cloud completed without an output_url.".into())
                        })?;
                        return validate_comfy_cloud_output_url(out_url, media_kind);
                    }
                    "failed" | "cancelled" | "canceled" | "error" => {
                        let msg = v["error"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("Comfy Cloud workflow failed.");
                        return Err(AppError::Other(msg.to_string()));
                    }
                    _ => {
                        if let Some((es, pid, label)) = sink {
                            let pct = v["progress"]
                                .as_f64()
                                .filter(|p| p.is_finite())
                                .map(|p| p.clamp(5.0, 95.0) as u32)
                                .unwrap_or_else(|| time_progress(started.elapsed(), duration_hint));
                            emit_progress(es, pid, label, pct);
                        }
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

/// Poll BFL `polling_url` (either direct `https://api.comfy.org/...` / `/proxy/bfl/...` or
/// wrapped through `/proxy/bfl/v1/get_result?polling_url=...`).
#[allow(clippy::too_many_arguments)]
pub async fn poll_bfl_result(
    state: &AppState,
    sink: &EventSink,
    prompt_id: &str,
    node_label: &str,
    api_key: &str,
    polling_url: &str,
    poll_interval: Duration,
    max_poll_time: Duration,
    duration_hint: u32,
) -> Result<Value, AppError> {
    let direct_comfy = polling_url.starts_with('/') || resolve_comfy_api_url(polling_url).is_ok();
    let started = Instant::now();
    let mut consecutive_errors = 0u32;

    loop {
        if sleep_or_cancelled(state, prompt_id, poll_interval).await {
            return Err(AppError::Other("Generation cancelled.".into()));
        }
        if started.elapsed() > max_poll_time {
            return Err(AppError::Other(format!(
                "{node_label} timed out waiting for completion."
            )));
        }

        let resp = if direct_comfy {
            api_json_request(
                &state.http_client,
                Method::GET,
                polling_url,
                api_key,
                None,
                POLL_TIMEOUT,
            )
            .await
        } else {
            api_json_request_with_query(
                &state.http_client,
                Method::GET,
                BFL_POLL_PROXY_PATH,
                &[("polling_url", polling_url)],
                api_key,
                None,
                POLL_TIMEOUT,
                MAX_JSON_BYTES,
            )
            .await
        };

        match resp {
            Ok(v) => {
                consecutive_errors = 0;
                let status = v["status"].as_str().unwrap_or("");
                match status {
                    "Ready" => return Ok(v),
                    "Request Moderated" | "Content Moderated" | "Error" | "Task not found" => {
                        let detail = v["result"]["error"]
                            .as_str()
                            .or_else(|| v["error"].as_str())
                            .unwrap_or(status);
                        return Err(AppError::Other(format!("{node_label} failed: {detail}")));
                    }
                    _ => {
                        let pct = v["progress"]
                            .as_f64()
                            .filter(|p| p.is_finite())
                            .map(|p| {
                                let scaled = if p <= 1.0 { p * 100.0 } else { p };
                                scaled.clamp(5.0, 95.0) as u32
                            })
                            .unwrap_or_else(|| time_progress(started.elapsed(), duration_hint));
                        emit_progress(sink, prompt_id, node_label, pct);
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

/// Execute a Comfy model-router operation (`/v2/models/{model}/requests`), matching
/// `comfy_api_nodes/util/client.py::router_op_raw`.
#[allow(clippy::too_many_arguments)]
pub async fn router_op(
    state: &AppState,
    sink: &EventSink,
    prompt_id: &str,
    node_label: &str,
    model_path: &str,
    payload: &Value,
    api_key: &str,
    max_poll_time: Duration,
    max_result_bytes: usize,
) -> Result<Value, AppError> {
    let requests_path = format!("/v2/models/{model_path}/requests");
    let submit = api_json_request(
        &state.http_client,
        Method::POST,
        &requests_path,
        api_key,
        Some(payload),
        SUBMIT_TIMEOUT,
    )
    .await?;
    let request_id = submit["request_id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Other(format!("{node_label} did not return a request_id.")))?;

    let req_path = format!("{requests_path}/{request_id}");
    let status_path = format!("{req_path}/status");
    let cancel_path = format!("{req_path}/cancel");
    let started = Instant::now();
    let mut consecutive_errors = 0u32;

    loop {
        if sleep_or_cancelled(state, prompt_id, Duration::from_secs(3)).await {
            let _ = api_json_request(
                &state.http_client,
                Method::PUT,
                &cancel_path,
                api_key,
                None,
                Duration::from_secs(10),
            )
            .await;
            return Err(AppError::Other("Generation cancelled.".into()));
        }
        if started.elapsed() > max_poll_time {
            return Err(AppError::Other(format!(
                "{node_label} timed out waiting for completion."
            )));
        }
        match api_json_request(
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
                if let Some(err_type) = v["error_type"].as_str().filter(|s| !s.is_empty()) {
                    let msg = v["error_message"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(err_type);
                    return Err(AppError::Other(format!("{node_label} failed: {msg}")));
                }
                let st = v["status"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if matches!(st.as_str(), "completed" | "ok" | "succeeded" | "done") {
                    break;
                }
                emit_progress(
                    sink,
                    prompt_id,
                    node_label,
                    time_progress(started.elapsed(), 4),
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

    api_json_request_limit(
        &state.http_client,
        Method::GET,
        &req_path,
        api_key,
        None,
        SUBMIT_TIMEOUT,
        max_result_bytes,
    )
    .await
}

pub async fn download_bytes(
    client: &reqwest::Client,
    url: &str,
    attach_auth: bool,
    api_key: &str,
    timeout: Duration,
    max_bytes: usize,
    media_kind: &str,
) -> Result<Vec<u8>, AppError> {
    let req = if attach_auth {
        comfy::attach_comfy_headers(client.get(url).timeout(timeout), api_key)
    } else {
        // External signed GCS / CDN URLs must never receive X-API-KEY.
        client.get(url).timeout(timeout)
    };
    let mut resp = req
        .send()
        .await
        .map_err(|e| AppError::Other(format!("Failed to download generated {media_kind}: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "Downloading generated {media_kind} failed (HTTP {}).",
            resp.status().as_u16()
        )));
    }
    let (bytes, truncated) = crate::prompt_assistant::server::read_limited(&mut resp, max_bytes)
        .await
        .map_err(|e| AppError::Other(format!("Failed reading generated {media_kind}: {e}")))?;
    if truncated {
        return Err(AppError::Other(format!(
            "Downloaded {media_kind} exceeded {} MiB limit.",
            max_bytes / (1024 * 1024)
        )));
    }
    Ok(bytes)
}

pub async fn download_to_file(
    client: &reqwest::Client,
    url: &str,
    attach_auth: bool,
    api_key: &str,
    dest: &Path,
    timeout: Duration,
    max_bytes: u64,
    media_kind: &str,
) -> Result<(), AppError> {
    let req = if attach_auth {
        comfy::attach_comfy_headers(client.get(url).timeout(timeout), api_key)
    } else {
        client.get(url).timeout(timeout)
    };
    let mut resp = req
        .send()
        .await
        .map_err(|e| AppError::Other(format!("Failed to download generated {media_kind}: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "Downloading generated {media_kind} failed (HTTP {}).",
            resp.status().as_u16()
        )));
    }
    let mut file = tokio::fs::File::create(dest).await?;
    let mut written: u64 = 0;
    while let Some(chunk) = resp.chunk().await? {
        written = written.saturating_add(chunk.len() as u64);
        if written > max_bytes {
            return Err(AppError::Other(format!(
                "Downloaded {media_kind} exceeded {} MiB size limit.",
                max_bytes / (1024 * 1024)
            )));
        }
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

pub fn sniff_image_mime<'a>(bytes: &[u8], filename: &str) -> (&'a str, &'a str) {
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

/// Fetch uploaded input image bytes from primary worker, falling back to `fallback_worker_id`
/// or any configured worker if the image was uploaded while a remote/Colab worker was selected.
pub async fn read_input_image_bytes(
    state: &AppState,
    filename: &str,
    fallback_worker_id: Option<u32>,
) -> Result<Vec<u8>, AppError> {
    let first_err = match state.get_input_image_bytes(filename, "").await {
        Ok(bytes) => return Ok(bytes),
        Err(e) => e,
    };
    if let Some(wid) = fallback_worker_id {
        if let Ok(bytes) = state
            .get_input_image_bytes_for_worker(filename, "", Some(wid))
            .await
        {
            return Ok(bytes);
        }
    }
    for worker in state.gpu_manager.workers_snapshot() {
        if Some(worker.id) == fallback_worker_id {
            continue;
        }
        if let Ok(bytes) = state
            .get_input_image_bytes_for_worker(filename, "", Some(worker.id))
            .await
        {
            return Ok(bytes);
        }
    }
    Err(first_err)
}

pub async fn upload_input_image(
    state: &AppState,
    api_key: &str,
    filename: &str,
    fallback_worker_id: Option<u32>,
) -> Result<String, AppError> {
    let bytes = read_input_image_bytes(state, filename, fallback_worker_id).await?;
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

/// Normalize arbitrary downloaded image bytes into 8-bit PNG bytes expected by
/// `websocket::process_output_image`.
pub fn ensure_png_bytes(bytes: Vec<u8>) -> Result<Vec<u8>, AppError> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(bytes);
    }
    let img = image::load_from_memory(&bytes)
        .map_err(|e| AppError::Other(format!("Failed decoding downloaded partner image: {e}")))?;
    let mut out = Vec::with_capacity(bytes.len().max(1024));
    img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| AppError::Other(format!("Failed encoding partner image to PNG: {e}")))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_ref_tags_supports_all_partner_syntaxes() {
        assert_eq!(
            resolve_ref_tags("@Image1@image2 talking", 2, RefTagStyle::SpaceOneBased).unwrap(),
            "Image 1Image 2 talking"
        );
        assert_eq!(
            resolve_ref_tags("@Image1 on chair", 1, RefTagStyle::LowerSpaceOneBased).unwrap(),
            "image 1 on chair"
        );
        assert_eq!(
            resolve_ref_tags("@image and @Image2 walk", 2, RefTagStyle::GrokZeroBased).unwrap(),
            "<IMAGE_0> and <IMAGE_1> walk"
        );
        // Email address should pass through untouched.
        assert_eq!(
            resolve_ref_tags("mail user@image1.com now", 1, RefTagStyle::SpaceOneBased).unwrap(),
            "mail user@image1.com now"
        );
        assert!(resolve_ref_tags("@Image3", 2, RefTagStyle::GrokZeroBased).is_err());
    }

    #[test]
    fn validate_urls_enforce_ssrf_boundaries() {
        assert!(resolve_comfy_api_url("/proxy/bfl/v1/flux-3-image").is_ok());
        assert!(
            resolve_comfy_api_url("https://api.comfy.org/v2/models/krea/krea-3/requests").is_ok()
        );
        assert!(resolve_comfy_api_url("/proxy/../etc/passwd").is_err());
        assert!(resolve_comfy_api_url("https://evil.example/proxy/bfl").is_err());

        let (rel, auth) =
            validate_comfy_cloud_output_url("/proxy/comfy-cloud/assets/a.png", "image").unwrap();
        assert_eq!(rel, "https://api.comfy.org/proxy/comfy-cloud/assets/a.png");
        assert!(auth);

        let (gcs, auth2) = validate_comfy_cloud_output_url(
            "https://storage.googleapis.com/partner-nodes-assets/out.mp4",
            "video",
        )
        .unwrap();
        assert!(gcs.contains("partner-nodes-assets"));
        assert!(!auth2);
        assert!(validate_comfy_cloud_output_url(
            "https://storage.googleapis.com/bad-bucket/x",
            "video"
        )
        .is_err());
        assert!(validate_https_cdn_url("http://insecure.example/x.mp4", "video").is_err());
    }

    #[test]
    fn ensure_png_bytes_converts_jpeg_and_keeps_png() {
        let img = image::DynamicImage::new_rgb8(4, 4);
        let mut jpg = Vec::new();
        img.write_to(&mut Cursor::new(&mut jpg), image::ImageFormat::Jpeg)
            .unwrap();
        let png = ensure_png_bytes(jpg).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let roundtrip = ensure_png_bytes(png.clone()).unwrap();
        assert_eq!(roundtrip, png);
    }
}
