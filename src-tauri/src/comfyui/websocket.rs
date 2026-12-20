use base64::Engine;
use futures_util::StreamExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
#[cfg(feature = "desktop")]
use tauri::{AppHandle, Emitter};
use tokio_tungstenite::connect_async_with_config;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::error::AppError;
use crate::state::AppState;

const OOM_RESTART_COOLDOWN_MS: u64 = 60_000;
static LAST_OOM_RESTART_MS: AtomicU64 = AtomicU64::new(0);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn format_execution_error_log(
    worker_label: Option<&str>,
    data: &serde_json::Value,
) -> String {
    let prompt_id = data
        .get("prompt_id")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let node_type = data
        .get("node_type")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    let node_id = data
        .get("node_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    let exc_type = data
        .get("exception_type")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("ExecutionError");
    let exc_msg = data
        .get("exception_message")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("(no exception message)");

    let prefix = match worker_label {
        Some(w) => format!("ComfyUI execution_error ({w}, prompt={prompt_id}"),
        None => format!("ComfyUI execution_error (prompt={prompt_id}"),
    };
    let node_part = match (node_type, node_id) {
        (Some(nt), Some(ni)) => format!(", node={nt}#{ni}"),
        (Some(nt), None) => format!(", node={nt}"),
        (None, Some(ni)) => format!(", node=#{ni}"),
        (None, None) => String::new(),
    };

    let tb_lines: Vec<&str> = match data.get("traceback") {
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .flat_map(|s| s.lines())
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .collect(),
        Some(serde_json::Value::String(s)) => s
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .collect(),
        _ => Vec::new(),
    };
    let tb_tail = if tb_lines.is_empty() {
        String::new()
    } else {
        let start = tb_lines.len().saturating_sub(3);
        format!(" | traceback: {}", tb_lines[start..].join(" | "))
    };

    format!("{prefix}{node_part}): {exc_type}: {exc_msg}{tb_tail}")
}

pub(crate) fn is_oom_execution_error(data: &serde_json::Value) -> bool {
    let exc_type = data
        .get("exception_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let exc_msg = data
        .get("exception_message")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let combined = format!("{exc_type}\n{exc_msg}").to_ascii_lowercase();
    combined.contains("outofmemoryerror")
        || combined.contains("cuda out of memory")
        || combined.contains("hip out of memory")
        || combined.contains("allocation on device")
        || combined.contains("would exceed allowed memory")
}

pub(crate) fn try_claim_oom_restart_slot(
    last_restart_ms: &AtomicU64,
    now_ms: u64,
    cooldown_ms: u64,
) -> bool {
    let mut current = last_restart_ms.load(Ordering::Relaxed);
    loop {
        if current != 0 && now_ms.saturating_sub(current) < cooldown_ms {
            return false;
        }
        match last_restart_ms.compare_exchange_weak(
            current,
            now_ms.max(1),
            Ordering::SeqCst,
            Ordering::Relaxed,
        ) {
            Ok(_) => return true,
            Err(actual) => current = actual,
        }
    }
}

async fn maybe_trigger_oom_restart(
    state: &Arc<AppState>,
    data: &serde_json::Value,
    #[cfg(feature = "desktop")] app: Option<AppHandle>,
    event_tx: tokio::sync::broadcast::Sender<crate::state::BroadcastEvent>,
) {
    if !is_oom_execution_error(data) {
        return;
    }
    let (restart_on_oom, server_mode, port) = {
        let config = state.config.read().await;
        (
            config.restart_on_oom,
            config.server_mode.clone(),
            config.server_port,
        )
    };
    if !restart_on_oom || server_mode != crate::config::ServerMode::AutoLaunch {
        return;
    }
    if !try_claim_oom_restart_slot(
        &LAST_OOM_RESTART_MS,
        now_epoch_ms(),
        OOM_RESTART_COOLDOWN_MS,
    ) {
        log::warn!("ComfyUI OOM detected; skipping auto-restart during 60s cooldown");
        return;
    }

    log::warn!("ComfyUI OOM detected; triggering managed auto-restart");
    let payload = serde_json::json!({
        "exception_type": data.get("exception_type").cloned().unwrap_or(serde_json::Value::Null),
        "exception_message": data.get("exception_message").cloned().unwrap_or(serde_json::Value::Null),
    });
    #[cfg(feature = "desktop")]
    if let Some(ref handle) = app {
        let _ = handle.emit("comfyui:oom_restart", payload.clone());
    }
    state.broadcast("comfyui:oom_restart", payload);

    spawn_oom_restart(
        Arc::clone(state),
        port,
        #[cfg(feature = "desktop")]
        app,
        event_tx,
    );
}

// Keep spawn in a sync helper so `maybe_trigger_oom_restart`'s Future does not recurse into WS connect futures (E0391).
fn spawn_oom_restart(
    restart_state: Arc<AppState>,
    port: u16,
    #[cfg(feature = "desktop")] app: Option<AppHandle>,
    event_tx: tokio::sync::broadcast::Sender<crate::state::BroadcastEvent>,
) {
    tokio::spawn(async move {
        use crate::comfyui::process::{self, StartResult, WaitReadyOutcome};

        if let Err(e) = process::stop_comfyui_process(&restart_state).await {
            log::warn!("OOM auto-restart stop failed: {}", e);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        match process::start_comfyui_process_with_generation(&restart_state).await {
            Ok((StartResult::Spawned, launch_gen))
            | Ok((StartResult::AlreadyRunning, launch_gen)) => {
                let configured_worker_mode = {
                    let cfg = restart_state.config.read().await;
                    process::uses_configured_gpu_workers(&cfg)
                };
                if configured_worker_mode {
                    process::wait_all_workers_ready(&restart_state, 120).await;
                    for worker in restart_state.gpu_manager.workers_snapshot() {
                        let status = *worker.status.read().await;
                        if status != crate::comfyui::gpu_manager::WorkerStatus::Idle {
                            continue;
                        }
                        #[cfg(feature = "desktop")]
                        let res = if let Some(ref handle) = app {
                            connect_websocket_for_worker_desktop(
                                handle.clone(),
                                &restart_state,
                                &worker,
                                event_tx.clone(),
                            )
                            .await
                        } else {
                            connect_websocket_for_worker(&restart_state, &worker, event_tx.clone())
                                .await
                        };
                        #[cfg(not(feature = "desktop"))]
                        let res =
                            connect_websocket_for_worker(&restart_state, &worker, event_tx.clone())
                                .await;
                        if let Err(e) = res {
                            log::error!("OOM restart worker {} WS failed: {}", worker.id, e);
                        }
                    }
                    #[cfg(feature = "desktop")]
                    if let Some(ref handle) = app {
                        let _ = handle.emit("comfyui:server_ready", serde_json::json!(null));
                    }
                    restart_state.broadcast("comfyui:server_ready", serde_json::json!(null));
                } else {
                    match process::wait_for_ready_for_generation(&restart_state, 120, launch_gen)
                        .await
                    {
                        Ok(WaitReadyOutcome::Ready) => {
                            #[cfg(feature = "desktop")]
                            let res = if let Some(ref handle) = app {
                                connect_websocket(
                                    handle.clone(),
                                    Arc::clone(&restart_state),
                                    event_tx.clone(),
                                )
                                .await
                            } else {
                                connect_websocket_headless(&restart_state, event_tx.clone()).await
                            };
                            #[cfg(not(feature = "desktop"))]
                            let res =
                                connect_websocket_headless(&restart_state, event_tx.clone()).await;
                            if let Err(e) = res {
                                log::error!("OOM restart WebSocket failed: {}", e);
                            }
                            #[cfg(feature = "desktop")]
                            if let Some(ref handle) = app {
                                let _ =
                                    handle.emit("comfyui:server_ready", serde_json::json!(null));
                            }
                            restart_state
                                .broadcast("comfyui:server_ready", serde_json::json!(null));
                        }
                        Ok(WaitReadyOutcome::Superseded) => {}
                        Err(e) => {
                            let err_str = e.to_string();
                            log::error!(
                                "ComfyUI failed to become ready after OOM restart: {}",
                                err_str
                            );
                            let err_payload =
                                crate::comfyui::nodes::server_error_payload(&err_str, port);
                            #[cfg(feature = "desktop")]
                            if let Some(ref handle) = app {
                                let _ = handle.emit("comfyui:server_error", err_payload.clone());
                            }
                            restart_state.broadcast("comfyui:server_error", err_payload);
                        }
                    }
                }
            }
            Ok((StartResult::Skipped, _)) => {}
            Err(e) => {
                let err_str = e.to_string();
                log::error!("OOM auto-restart failed to start ComfyUI: {}", err_str);
                let err_payload = crate::comfyui::nodes::server_error_payload(&err_str, port);
                #[cfg(feature = "desktop")]
                if let Some(ref handle) = app {
                    let _ = handle.emit("comfyui:server_error", err_payload.clone());
                }
                restart_state.broadcast("comfyui:server_error", err_payload);
            }
        }
    });
}

/// WebSocket config for ComfyUI connections.
///
/// `MooshieSaveImage` streams each finished image back as a single unfragmented
/// binary frame of raw RGBA pixels. A 4x-upscaled 16-bit result (e.g. face
/// detail + tiled upscale) is `w * h * 4ch * 2bytes`, which for large canvases
/// exceeds tungstenite's default 16 MiB `max_frame_size`. When that happens the
/// frame is rejected with a capacity error, the socket resets, and the output
/// image is lost — the UI is left stuck on the last preview frame. These frames
/// come from our own localhost/LAN ComfyUI, so we lift both limits to a generous
/// 1 GiB (covers up to ~8K 16-bit RGBA with headroom) while still bounding
/// allocation against a runaway length header.
pub(crate) fn comfyui_ws_config() -> WebSocketConfig {
    const LIMIT: usize = 1 << 30; // 1 GiB
    WebSocketConfig::default()
        .max_message_size(Some(LIMIT))
        .max_frame_size(Some(LIMIT))
}

/// Result of processing a MOOSHIE_OUTPUT_IMAGE (event_type 100) binary frame.
pub(crate) struct ProcessedOutputImage {
    format: &'static str, // "jxl", "webp", or "png"
    ext: &'static str,    // file extension for the canonical image
    bit_depth: u8,
    image_bytes: Vec<u8>,           // encoded JXL, WebP, or PNG bytes
    display_bytes: Option<Vec<u8>>, // WebP or PNG display copy (for JXL only)
    display_format: &'static str,   // "webp", "png", or "none"
    encode_ms: u64,
    width: Option<u32>,  // size of what actually came back, when the frame says
    height: Option<u32>, // ... so the frontend can record it (see stamp_dimensions)
}

impl ProcessedOutputImage {
    /// Add the image's real size to an event payload, when it is known.
    ///
    /// The frontend cannot assume the request size describes the result: a
    /// NovelAI standalone upscale is sent the *source's* dimensions, because
    /// that is what the API scales from, and comes back four times bigger.
    /// Without this the metadata panel reports the old resolution against the
    /// new image.
    ///
    /// Absent rather than guessed when the frame does not say, so a consumer
    /// can tell "no size here" from a wrong one.
    pub(crate) fn stamp_dimensions(&self, payload: &mut serde_json::Value) {
        if let (Some(w), Some(h)) = (self.width, self.height) {
            payload["width"] = serde_json::json!(w);
            payload["height"] = serde_json::json!(h);
        }
    }
}

/// Read a PNG's size out of its IHDR, without decoding it.
///
/// The passthrough tags hand the PNG over untouched, so unlike the raw-pixel
/// tags there is no header of ours to read the size from. IHDR is the first
/// chunk by spec and its width and height are the first two fields, so this is
/// a fixed-offset read once the signature checks out.
/// `(format, extension)` for a PREVIEW_IMAGE frame's image-type code. ComfyUI
/// sends 1 for JPEG and 2 for PNG; MooshieUI's H3 live preview node sends 3
/// for an animated WebP. Unknown codes keep ComfyUI's JPEG default.
fn preview_image_format(code: u32) -> (&'static str, &'static str) {
    match code {
        2 => ("png", "png"),
        3 => ("webp", "webp"),
        _ => ("jpeg", "jpg"),
    }
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 {
        return None;
    }
    Some((width, height))
}

#[derive(Debug, PartialEq, Eq)]
enum BootObservation {
    Initial,
    Same,
    Restarted { previous: String, current: String },
}

#[derive(Debug, Default)]
struct BootIdTracker {
    current: Option<String>,
}

impl BootIdTracker {
    fn new() -> Self {
        Self { current: None }
    }

    fn observe(&mut self, next: Option<&str>) -> Option<BootObservation> {
        let trimmed = next.map(str::trim).filter(|s| !s.is_empty())?.to_string();
        match &self.current {
            None => {
                self.current = Some(trimmed);
                Some(BootObservation::Initial)
            }
            Some(prev) if prev == &trimmed => Some(BootObservation::Same),
            Some(prev) => {
                let previous = prev.clone();
                self.current = Some(trimmed.clone());
                Some(BootObservation::Restarted {
                    previous,
                    current: trimmed,
                })
            }
        }
    }
}

/// Build an authenticated WebSocket HTTP upgrade request when `auth_token` is present.
pub(crate) fn ws_client_request(
    ws_url: &str,
    auth_token: Option<&str>,
) -> Result<tokio_tungstenite::tungstenite::http::Request<()>, String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::http::header::{HeaderValue, AUTHORIZATION};

    let mut req = ws_url
        .into_client_request()
        .map_err(|e| format!("Invalid WebSocket URL: {e}"))?;
    if let Some(token) = auth_token.map(str::trim).filter(|t| !t.is_empty()) {
        let header_val = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|e| format!("Invalid WebSocket auth header: {e}"))?;
        req.headers_mut().insert(AUTHORIZATION, header_val);
    }
    Ok(req)
}

async fn fetch_server_boot_id(
    client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
) -> Option<String> {
    let url = format!("{}/features", base_url.trim_end_matches('/'));
    let resp = super::gpu_manager::apply_bearer_auth(
        client.get(&url).timeout(std::time::Duration::from_secs(3)),
        auth_token,
    )
    .send()
    .await
    .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let json: serde_json::Value = resp.json().await.ok()?;
    json.get("server_boot_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn release_prompt_on_restart(ws_state: &AppState, current_prompt_id: &mut Option<String>) {
    if let Some(pid) = current_prompt_id.take() {
        ws_state.prompt_queue.finish(&pid);
        ws_state.prompt_queue.drain_notify.notify_waiters();
    }
}

/// Decode a MOOSHIE_OUTPUT_IMAGE binary frame (event_type 100) and, for raw RGBA
/// payloads (format_tags 3/4/5), encode to JXL + a WebP/PNG display copy, or to
/// lossless WebP directly (tag 5).
/// Shared by the Tauri, headless, and multi-GPU WebSocket handlers.
pub(crate) async fn process_output_image(data: &[u8]) -> Option<ProcessedOutputImage> {
    if data.len() < 8 {
        return None;
    }
    let format_tag = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    let started = Instant::now();

    // Taken from the frame rather than from the request, because they are not
    // always the same image size -- see `stamp_dimensions`. The raw-pixel tags
    // carry it in the header they already have; the passthrough tags carry a
    // whole PNG, so it comes out of the IHDR.
    let (width, height) = match format_tag {
        3..=5 if data.len() >= 16 => (
            Some(u32::from(u16::from_be_bytes([data[8], data[9]]))),
            Some(u32::from(u16::from_be_bytes([data[10], data[11]]))),
        ),
        3..=5 => (None, None),
        _ => match png_dimensions(&data[8..]) {
            Some((w, h)) => (Some(w), Some(h)),
            None => (None, None),
        },
    };

    let (out_format, out_ext, bit_depth, image_bytes, display_bytes, display_fmt): (
        &'static str,
        &'static str,
        u8,
        Vec<u8>,
        Option<Vec<u8>>,
        &'static str,
    ) = match format_tag {
        3 | 4 => {
            // Raw RGBA pixels — encode to JXL + display copy
            if data.len() < 16 {
                log::warn!("MooshieSaveImage raw frame too small: len={}", data.len());
                return None;
            }
            let width = u16::from_be_bytes([data[8], data[9]]) as u32;
            let height = u16::from_be_bytes([data[10], data[11]]) as u32;
            let channels = data[12];
            let depth = data[13];
            if channels != 4 || !(depth == 8 || depth == 16) {
                log::warn!(
                    "MooshieSaveImage raw header rejected: ch={} depth={}",
                    channels,
                    depth
                );
                return None;
            }
            let pixels = data[16..].to_vec();
            let w = width;
            let h = height;
            let is_16 = depth == 16;
            let result = tokio::task::spawn_blocking(move || {
                let jxl = if is_16 {
                    crate::jxl::encode_rgba16_visually_lossless(&pixels, w, h)
                } else {
                    crate::jxl::encode_rgba8_visually_lossless(&pixels, w, h)
                };
                let (display, display_fmt): (Option<Vec<u8>>, &'static str) =
                    match crate::jxl::encode_rgba8_webp_from_raw(&pixels, w, h, is_16) {
                        Ok(webp) => (Some(webp), "webp"),
                        Err(e) => {
                            log::warn!("WebP encode failed, falling back to PNG: {}", e);
                            let png = if is_16 {
                                crate::jxl::encode_rgba16_png(&pixels, w, h)
                            } else {
                                crate::jxl::encode_rgba8_png(&pixels, w, h)
                            };
                            match png {
                                Ok(p) => (Some(p), "png"),
                                Err(e2) => {
                                    log::error!("PNG fallback also failed: {}", e2);
                                    (None, "none")
                                }
                            }
                        }
                    };
                jxl.map(|j| (j, display, display_fmt))
            })
            .await;
            let (jxl_bytes, display_opt, disp_fmt) = match result {
                Ok(Ok(triple)) => triple,
                Ok(Err(e)) => {
                    log::error!("JXL encode failed: {}", e);
                    return None;
                }
                Err(e) => {
                    log::error!("JXL encode task panicked: {}", e);
                    return None;
                }
            };
            (
                "jxl",
                "jxl",
                if is_16 { 16 } else { 8 },
                jxl_bytes,
                display_opt,
                disp_fmt,
            )
        }
        5 => {
            // Raw 8-bit RGBA pixels destined for lossless WebP. The canonical
            // image is itself browser-displayable, so no separate display copy
            // is produced (unlike JXL, which browsers cannot render).
            if data.len() < 16 {
                log::warn!("MooshieSaveImage raw frame too small: len={}", data.len());
                return None;
            }
            let width = u16::from_be_bytes([data[8], data[9]]) as u32;
            let height = u16::from_be_bytes([data[10], data[11]]) as u32;
            let channels = data[12];
            let depth = data[13];
            // WebP has no 16-bit sample format, so the Python node always packs
            // 8-bit for this tag; anything else means a protocol mismatch.
            if channels != 4 || depth != 8 {
                log::warn!(
                    "MooshieSaveImage webp header rejected: ch={} depth={}",
                    channels,
                    depth
                );
                return None;
            }
            let pixels = data[16..].to_vec();
            let result = tokio::task::spawn_blocking(move || {
                crate::jxl::encode_rgba8_webp_from_raw(&pixels, width, height, false)
            })
            .await;
            let webp_bytes = match result {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(e)) => {
                    log::error!("WebP encode failed: {}", e);
                    return None;
                }
                Err(e) => {
                    log::error!("WebP encode task panicked: {}", e);
                    return None;
                }
            };
            ("webp", "webp", 8, webp_bytes, None, "none")
        }
        2 => ("png", "png", 16, data[8..].to_vec(), None, "png"),
        _ => ("png", "png", 8, data[8..].to_vec(), None, "png"),
    };

    let encode_ms = started.elapsed().as_millis() as u64;

    if bit_depth == 16 && encode_ms > 500 {
        log::warn!(
            "Slow output WS payload processing: format={} encode_ms={} bytes={}",
            out_format,
            encode_ms,
            image_bytes.len(),
        );
    }

    Some(ProcessedOutputImage {
        format: out_format,
        ext: out_ext,
        bit_depth,
        image_bytes,
        display_bytes,
        display_format: display_fmt,
        encode_ms,
        width,
        height,
    })
}

/// Save the processed output image to temp files and build the SSE event payload.
/// Shared by the headless and multi-GPU WebSocket handlers.
pub(crate) fn build_sse_payload(img: &ProcessedOutputImage, prompt_id: &str) -> serde_json::Value {
    let temp_filename = crate::temp_images::save(&img.image_bytes, img.ext);

    // For JXL: save the pre-computed display copy (WebP/PNG) so the browser
    // can show it directly without server-side transcoding.
    let display_temp_filename: Option<String> = if img.format == "jxl" {
        img.display_bytes.as_ref().and_then(|db| {
            let ext = if img.display_format == "webp" {
                "webp"
            } else {
                "png"
            };
            crate::temp_images::save(db, ext)
        })
    } else {
        None
    };

    log::info!(
        "output_image: format={} temp={:?} display_temp={:?} display_fmt={} bytes={} encode_ms={} prompt_id={}",
        img.format, temp_filename, display_temp_filename, img.display_format,
        img.image_bytes.len(), img.encode_ms, prompt_id,
    );

    let mut payload = if let Some(name) = temp_filename {
        let mut payload = serde_json::json!({
            "temp_filename": name,
            "format": img.format,
            "bit_depth": img.bit_depth,
            "image_bytes": img.image_bytes.len(),
            "encode_ms": img.encode_ms,
            "prompt_id": prompt_id,
        });
        if let Some(ref disp) = display_temp_filename {
            payload["display_temp_filename"] = serde_json::json!(disp);
            payload["display_format"] = serde_json::json!(img.display_format);
        }
        payload
    } else {
        let b64 = base64::engine::general_purpose::STANDARD.encode(&img.image_bytes);
        serde_json::json!({
            "image": b64,
            "format": img.format,
            "bit_depth": img.bit_depth,
            "image_bytes": img.image_bytes.len(),
            "encode_ms": img.encode_ms,
            "prompt_id": prompt_id,
        })
    };
    img.stamp_dimensions(&mut payload);
    payload
}

pub(crate) fn cache_temp_event(
    state: &Arc<AppState>,
    event: &str,
    prompt_id: &str,
    payload: &serde_json::Value,
) {
    let Some(temp_filename) = payload.get("temp_filename").and_then(|v| v.as_str()) else {
        return;
    };
    let ids = state.prompt_queue.related_ids(prompt_id);
    match event {
        "comfyui:preview" => {
            let mut previews = state.last_preview_by_prompt.write().unwrap();
            for id in ids {
                previews.insert(id, temp_filename.to_string());
            }
        }
        "comfyui:output_image" => {
            let mut outputs = state.output_image_cache.write().unwrap();
            for id in ids {
                let entry = outputs.entry(id).or_default();
                if !entry.iter().any(|existing| existing == temp_filename) {
                    entry.push(temp_filename.to_string());
                }
            }
        }
        _ => {}
    }
}

/// Handle a `MooshieSaveVideo` completion (binary WS event 102).
///
/// The payload after the 4-byte big-endian event id is UTF-8 JSON:
/// `{"video_path","poster_path","fps","frame_count","width","height"}` with
/// absolute paths inside ComfyUI's output directory. When `manual_save_mode`
/// is false (default), moves the mp4 and its poster into the owning user's
/// gallery directory, indexes them, and returns the payload to emit as
/// `comfyui:output_video` with `persisted: true`. When `manual_save_mode` is
/// true, skips the gallery write and emits `persisted: false` with the raw
/// ComfyUI output path so the frontend can offer a manual Save button.
/// Any failure logs and returns None -- video output must never crash the WS loop.
async fn handle_video_output(
    state: &std::sync::Arc<crate::state::AppState>,
    data: &[u8],
    prompt_id: &str,
    worker_is_remote: bool,
) -> Option<serde_json::Value> {
    let payload: serde_json::Value = match serde_json::from_slice(data.get(4..)?) {
        Ok(v) => v,
        Err(e) => {
            log::warn!("[video] event 102 carried invalid JSON: {e}");
            return None;
        }
    };
    let mut video_path = std::path::PathBuf::from(payload.get("video_path")?.as_str()?);
    let mut poster_path = payload
        .get("poster_path")
        .and_then(|v| v.as_str())
        .map(std::path::PathBuf::from);
    let external = worker_is_remote
        || !matches!(
            state.config.read().await.server_mode,
            crate::config::ServerMode::AutoLaunch
        );
    if external || !video_path.is_file() {
        match crate::commands::video_drafts::fetch_output(state, &payload, prompt_id, false).await {
            Ok(path) => video_path = path,
            Err(error) => {
                log::warn!("Remote video download failed: {error}");
                return None;
            }
        }
        poster_path = crate::commands::video_drafts::fetch_output(state, &payload, prompt_id, true)
            .await
            .ok();
        // Manual-save discovery expects a sibling poster with this name.
        if let Some(poster) = poster_path.take() {
            let dest = video_path.with_file_name(format!(
                "{}_poster.webp",
                video_path.file_stem()?.to_string_lossy()
            ));
            if tokio::fs::rename(&poster, &dest).await.is_ok() {
                poster_path = Some(dest);
            }
        }
    }
    if let Some(id) = payload["draft_id"].as_str().filter(|id| !id.is_empty()) {
        if let Err(error) =
            crate::commands::video_drafts::attach_record(state, &video_path, id, prompt_id).await
        {
            log::warn!("Could not attach retained draft: {error}");
        }
    }
    let fps = payload.get("fps").and_then(|v| v.as_f64()).unwrap_or(24.0);
    let frame_count = payload
        .get("frame_count")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let width = payload.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let height = payload.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;

    let duration_seconds = if fps > 0.0 {
        frame_count as f64 / fps
    } else {
        0.0
    };

    // Read the flag before any await so the guard is dropped immediately.
    let manual_save_mode = state.config.read().await.manual_save_mode;

    if manual_save_mode {
        // Manual save mode: emit the raw ComfyUI output path. The frontend
        // must call save_video_to_gallery_manual to persist the clip.
        log::debug!(
            "[video] manual_save_mode: skipping gallery write for prompt {prompt_id}, path {}",
            video_path.display()
        );
        return Some(serde_json::json!({
            "type": "video",
            "prompt_id": prompt_id,
            "persisted": false,
            "video_path": video_path.to_string_lossy(),
            "duration_seconds": duration_seconds,
            "fps": fps,
            "frame_count": frame_count,
            "width": width,
            "height": height,
        }));
    }

    // bind_alias copies ownership onto the ComfyUI-side prompt id, so the
    // WS-side id resolves the owner directly. Desktop generations have no
    // owner and land in the root gallery.
    let owner = state.prompt_queue.owner_of(prompt_id);
    let Some(gallery_dir) = crate::webserver::user_gallery_dir(owner.as_deref()) else {
        log::warn!("[video] gallery unavailable, dropping video output for prompt {prompt_id}");
        return None;
    };

    let prompt_id_owned = prompt_id.to_string();
    let saved = tokio::task::spawn_blocking(move || {
        crate::commands::api::save_video_to_gallery(
            &video_path,
            poster_path.as_deref(),
            &gallery_dir,
            &prompt_id_owned,
            fps,
            frame_count,
            width,
            height,
        )
    })
    .await;
    let saved = match saved {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            log::warn!("[video] failed to move video into gallery: {e}");
            return None;
        }
        Err(e) => {
            log::warn!("[video] gallery move task failed: {e}");
            return None;
        }
    };

    Some(serde_json::json!({
        "type": "video",
        "prompt_id": prompt_id,
        "persisted": true,
        "video_filename": saved.video_filename,
        "poster_filename": saved.poster_filename,
        "duration_seconds": duration_seconds,
        "fps": fps,
        "frame_count": frame_count,
        "width": width,
        "height": height,
    }))
}

/// Swap ComfyUI's real prompt id for the placeholder the frontend was handed.
///
/// The SSE fan-out in `webserver.rs` does this for browser clients, but
/// `app.emit` has no such layer, so on desktop the payload reaches the frontend
/// under an id it has never seen and every per-prompt handler drops it. The
/// NovelAI local post-process is the flow that needs this: the frontend holds a
/// `nai-` id for the whole run, and the ComfyUI half of it is alias-bound to
/// that id rather than replacing it, so without this the refined image, its
/// progress events and its completion are all discarded and the run is later
/// declared a lost generation.
///
/// Only the Tauri copy of a payload is rewritten. The SSE copy and the temp
/// event cache stay keyed by the real id, which is what their own alias
/// handling expects.
#[cfg(feature = "desktop")]
fn with_resolved_alias(state: &AppState, mut payload: serde_json::Value) -> serde_json::Value {
    if let Some(raw) = payload.get("prompt_id").and_then(|v| v.as_str()) {
        let resolved = state.prompt_queue.resolve_alias(raw);
        if resolved != raw {
            payload["prompt_id"] = serde_json::Value::String(resolved);
        }
    }
    payload
}

#[cfg(feature = "desktop")]
pub async fn connect_websocket(
    app_handle: AppHandle,
    state: Arc<AppState>,
    event_tx: tokio::sync::broadcast::Sender<crate::state::BroadcastEvent>,
) -> Result<(), AppError> {
    let base_url = state.base_url().await;
    // Hold the handle lock from the "already connected" check until the new
    // task is stored (nothing below awaits). Otherwise two concurrent callers
    // both spawn a task and the second store overwrites the first without
    // aborting it, leaving an orphan socket with the same clientId.
    let mut ws_slot = state.ws_handle.lock().await;
    if ws_slot.as_ref().map(|h| !h.is_finished()).unwrap_or(false) {
        log::debug!("ComfyUI WebSocket already connected; skipping reconnect");
        return Ok(());
    }
    if let Some(h) = ws_slot.take() {
        h.abort();
    }

    let client_id = state.client_id.clone();
    let ws_url = base_url
        .replace("http://", "ws://")
        .replace("https://", "wss://");
    let ws_url = format!("{}/ws?clientId={}", ws_url, client_id);

    let app = app_handle.clone();
    let tx = event_tx.clone();
    // Clone the Arc so the spawned task owns it (needed for queue cleanup).
    let ws_state = Arc::clone(&state);
    let task = tokio::spawn(async move {
        // Helper to emit to both Tauri and SSE broadcast
        let emit = |event: &str, payload: serde_json::Value| {
            ws_state.record_progress_event(event, &payload);
            let _ = app.emit(event, with_resolved_alias(&ws_state, payload.clone()));
            let _ = tx.send(crate::state::BroadcastEvent {
                event: event.to_string(),
                payload,
            });
        };
        // Split emit: send full payload to Tauri (in-process), lightweight to SSE
        let emit_split =
            |event: &str, tauri_payload: serde_json::Value, sse_payload: serde_json::Value| {
                if let Some(prompt_id) = sse_payload.get("prompt_id").and_then(|v| v.as_str()) {
                    cache_temp_event(&ws_state, event, prompt_id, &sse_payload);
                }
                let _ = app.emit(event, with_resolved_alias(&ws_state, tauri_payload));
                let _ = tx.send(crate::state::BroadcastEvent {
                    event: event.to_string(),
                    payload: sse_payload,
                });
            };
        // Persist across reconnects so we can detect prompts that completed
        // while the WebSocket was down and emit a synthetic completion event.
        let mut current_prompt_id: Option<String> = None;
        let mut boot_tracker = BootIdTracker::new();
        let mut backoff_ms: u64 = 0;

        'reconnect: loop {
            if backoff_ms > 0 {
                log::info!("WebSocket reconnecting in {} ms", backoff_ms);
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;

                // If a prompt was mid-execution when we disconnected, query
                // /history/{prompt_id} — if it landed there, it completed
                // during the gap and we lost the terminal `executing { node: null }`
                // event. Emit a synthetic one so the frontend can finalize.
                if let Some(pid) = current_prompt_id.clone() {
                    match ws_state.get_history_for(&pid).await {
                        Ok(history) => {
                            let completed =
                                history.get(&pid).map(|v| !v.is_null()).unwrap_or(false);
                            if completed {
                                log::warn!(
                                    "Prompt {} completed during WS disconnect — emitting synthetic completion",
                                    pid
                                );
                                emit(
                                    "comfyui:executing",
                                    serde_json::json!({"node": null, "prompt_id": pid}),
                                );
                                current_prompt_id = None;
                            }
                        }
                        Err(e) => log::warn!("History query for {} failed: {}", pid, e),
                    }
                }
            }

            let result = connect_async_with_config(&ws_url, Some(comfyui_ws_config()), false).await;
            let (ws_stream, _) = match result {
                Ok(s) => {
                    backoff_ms = 0;
                    s
                }
                Err(e) => {
                    log::error!("WebSocket connection failed: {}", e);
                    emit(
                        "comfyui:connection",
                        serde_json::json!({"connected": false}),
                    );
                    backoff_ms = (backoff_ms.max(500) * 2).min(30_000);
                    continue 'reconnect;
                }
            };

            emit("comfyui:connection", serde_json::json!({"connected": true}));
            if let Some(BootObservation::Restarted { previous, current }) = boot_tracker.observe(
                fetch_server_boot_id(&ws_state.http_client, &base_url, None)
                    .await
                    .as_deref(),
            ) {
                log::info!(
                    "ComfyUI restart detected (server_boot_id changed {} -> {})",
                    previous,
                    current
                );
                release_prompt_on_restart(&ws_state, &mut current_prompt_id);
                emit(
                    "comfyui:server_restarted",
                    serde_json::json!({ "previous_boot_id": previous, "server_boot_id": current }),
                );
            }

            let (_, mut read) = ws_stream.split();

            while let Some(msg) = read.next().await {
                match msg {
                    Ok(tokio_tungstenite::tungstenite::Message::Text(text)) => {
                        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) {
                            let event_type = parsed["type"].as_str().unwrap_or("unknown");
                            let data = &parsed["data"];

                            if let Some(prompt_id) = data["prompt_id"].as_str() {
                                match event_type {
                                    "execution_start" => {
                                        current_prompt_id = Some(prompt_id.to_string());
                                    }
                                    "executing" => {
                                        if data["node"].is_null() {
                                            if current_prompt_id.as_deref() == Some(prompt_id) {
                                                current_prompt_id = None;
                                            }
                                            // Prompt completed — release GPU worker and clean up
                                            // the internal queue. In browser mode this is done by
                                            // the cleanup reactor in webserver.rs; in Tauri desktop
                                            // mode we must do it here so the worker becomes available
                                            // for the next generation.
                                            let resolved =
                                                ws_state.prompt_queue.resolve_alias(prompt_id);
                                            let wid = ws_state.prompt_queue.finish(&resolved);
                                            let alias_state = Arc::clone(&ws_state);
                                            let alias_pid = resolved.clone();
                                            tokio::spawn(async move {
                                                tokio::time::sleep(std::time::Duration::from_secs(
                                                    5,
                                                ))
                                                .await;
                                                alias_state.prompt_queue.cleanup_alias(&alias_pid);
                                            });
                                            if let Some(worker_id) = wid {
                                                ws_state
                                                    .gpu_manager
                                                    .mark_worker_idle(worker_id)
                                                    .await;
                                            }
                                            ws_state.prompt_queue.drain_notify.notify_one();
                                            // Broadcast updated queue positions to the Tauri
                                            // frontend. broadcast_queue_positions() uses event_tx
                                            // (SSE-only); we must call app.emit() directly here.
                                            let updates: Vec<serde_json::Value> = {
                                                let queue =
                                                    ws_state.prompt_queue.queue.read().unwrap();
                                                let total = queue.len();
                                                queue
                                                    .iter()
                                                    .enumerate()
                                                    .map(|(pos, (pid, _))| {
                                                        serde_json::json!({
                                                            "prompt_id": pid,
                                                            "position": pos,
                                                            "total": total,
                                                        })
                                                    })
                                                    .collect()
                                            };
                                            if updates.is_empty() {
                                                emit(
                                                    "mooshie:queue_update",
                                                    serde_json::json!({ "total": 0_u32 }),
                                                );
                                            } else {
                                                for payload in updates {
                                                    emit("mooshie:queue_update", payload);
                                                }
                                            }
                                        } else {
                                            current_prompt_id = Some(prompt_id.to_string());
                                        }
                                    }
                                    "execution_error" => {
                                        // Prompt failed — release GPU worker so the next generation
                                        // can proceed. Without this the worker stays in Running state
                                        // and submit_prompt blocks for 300 s before timing out.
                                        let resolved =
                                            ws_state.prompt_queue.resolve_alias(prompt_id);
                                        let wid = ws_state.prompt_queue.finish(&resolved);
                                        let alias_state = Arc::clone(&ws_state);
                                        let alias_pid = resolved.clone();
                                        tokio::spawn(async move {
                                            tokio::time::sleep(std::time::Duration::from_secs(5))
                                                .await;
                                            alias_state.prompt_queue.cleanup_alias(&alias_pid);
                                        });
                                        if let Some(worker_id) = wid {
                                            ws_state
                                                .gpu_manager
                                                .mark_worker_error_then_idle(worker_id)
                                                .await;
                                        }
                                        ws_state.prompt_queue.drain_notify.notify_one();
                                        let updates: Vec<serde_json::Value> = {
                                            let queue = ws_state.prompt_queue.queue.read().unwrap();
                                            let total = queue.len();
                                            queue
                                                .iter()
                                                .enumerate()
                                                .map(|(pos, (pid, _))| {
                                                    serde_json::json!({
                                                        "prompt_id": pid,
                                                        "position": pos,
                                                        "total": total,
                                                    })
                                                })
                                                .collect()
                                        };
                                        if updates.is_empty() {
                                            emit(
                                                "mooshie:queue_update",
                                                serde_json::json!({ "total": 0_u32 }),
                                            );
                                        } else {
                                            for payload in updates {
                                                emit("mooshie:queue_update", payload);
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }

                            if event_type == "feature_flags" {
                                if let Some(BootObservation::Restarted { previous, current }) =
                                    boot_tracker.observe(
                                        data.get("server_boot_id").and_then(|v| v.as_str()),
                                    )
                                {
                                    log::info!(
                                        "ComfyUI restart detected from feature_flags ({} -> {})",
                                        previous,
                                        current
                                    );
                                    release_prompt_on_restart(&ws_state, &mut current_prompt_id);
                                    emit(
                                        "comfyui:server_restarted",
                                        serde_json::json!({
                                            "previous_boot_id": previous,
                                            "server_boot_id": current,
                                        }),
                                    );
                                }
                            }

                            let event_name = format!("comfyui:{}", event_type);
                            emit(&event_name, data.clone());
                            if event_type == "execution_error" {
                                log::error!("{}", format_execution_error_log(None, data));
                                maybe_trigger_oom_restart(
                                    &ws_state,
                                    data,
                                    Some(app.clone()),
                                    tx.clone(),
                                )
                                .await;
                            }
                        }
                    }
                    Ok(tokio_tungstenite::tungstenite::Message::Binary(data)) => {
                        if data.len() < 4 {
                            continue;
                        }
                        let event_type = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);

                        // Skip binary events if we don't know which prompt they belong to
                        // (prevents cross-user event leaking via SSE)
                        if current_prompt_id.is_none()
                            && matches!(event_type, 1 | 2 | 4 | 100 | 101 | 102)
                        {
                            continue;
                        }

                        match event_type {
                            1 | 2 => {
                                // PREVIEW_IMAGE or UNENCODED_PREVIEW_IMAGE
                                // Bytes 4-7: image format (1=JPEG, 2=PNG)
                                // Bytes 8+: image data
                                if data.len() < 8 {
                                    continue;
                                }
                                let format_type =
                                    u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                                let (format, ext) = preview_image_format(format_type);
                                let image_data = &data[8..];
                                let prompt_id_str = current_prompt_id.as_deref().unwrap();

                                // Tauri: inline base64 (fast, in-process)
                                let b64 =
                                    base64::engine::general_purpose::STANDARD.encode(image_data);
                                let tauri_payload = serde_json::json!({ "image": b64, "format": format, "prompt_id": prompt_id_str });

                                // SSE: save to temp file, send reference
                                let sse_payload = if let Some(temp_filename) =
                                    crate::temp_images::save(image_data, ext)
                                {
                                    serde_json::json!({ "temp_filename": temp_filename, "format": format, "prompt_id": prompt_id_str })
                                } else {
                                    tauri_payload.clone() // fallback to inline
                                };

                                emit_split("comfyui:preview", tauri_payload, sse_payload);
                            }
                            4 => {
                                // PREVIEW_IMAGE_WITH_METADATA
                                if data.len() < 8 {
                                    continue;
                                }
                                let meta_len =
                                    u32::from_be_bytes([data[4], data[5], data[6], data[7]])
                                        as usize;
                                let image_start = 8 + meta_len;
                                if image_start < data.len() {
                                    let image_data = &data[image_start..];
                                    let prompt_id_str = current_prompt_id.as_deref().unwrap();

                                    let b64 = base64::engine::general_purpose::STANDARD
                                        .encode(image_data);
                                    let tauri_payload = serde_json::json!({ "image": b64, "format": "jpeg", "prompt_id": prompt_id_str });

                                    let sse_payload = if let Some(temp_filename) =
                                        crate::temp_images::save(image_data, "jpg")
                                    {
                                        serde_json::json!({ "temp_filename": temp_filename, "format": "jpeg", "prompt_id": prompt_id_str })
                                    } else {
                                        tauri_payload.clone()
                                    };

                                    emit_split("comfyui:preview", tauri_payload, sse_payload);
                                }
                            }
                            100 | 101 => {
                                // MOOSHIE_OUTPUT_IMAGE — use shared processing function
                                let frontend_event = if event_type == 101 {
                                    "comfyui:controlnet_preprocessor"
                                } else {
                                    "comfyui:output_image"
                                };
                                let prompt_id_str = current_prompt_id.as_deref().unwrap();
                                let img = match process_output_image(&data).await {
                                    Some(img) => img,
                                    None => continue,
                                };

                                // Save canonical image to temp dir.
                                let temp_filename =
                                    crate::temp_images::save(&img.image_bytes, img.ext);

                                // For JXL: save the display copy (WebP/PNG) as a second temp file.
                                let display_temp_filename: Option<String> = if img.format == "jxl" {
                                    img.display_bytes.as_ref().and_then(|db| {
                                        let ext = if img.display_format == "webp" {
                                            "webp"
                                        } else {
                                            "png"
                                        };
                                        crate::temp_images::save(db, ext)
                                    })
                                } else {
                                    None
                                };

                                log::info!(
                                "output_image: format={} jxl_temp={:?} display_temp={:?} display_fmt={} bytes={} display_bytes={}",
                                img.format, temp_filename, display_temp_filename, img.display_format,
                                img.image_bytes.len(),
                                img.display_bytes.as_ref().map(|d| d.len()).unwrap_or(0),
                            );

                                // Tauri desktop: reference temp files only (no inline base64).
                                // app.emit() silently drops events exceeding ~1-2 MB.
                                let mut tauri_payload = if img.format == "jxl" {
                                    match (temp_filename.as_ref(), display_temp_filename.as_ref()) {
                                        (Some(jxl_f), Some(disp_f)) => serde_json::json!({
                                            "temp_filename": jxl_f,
                                            "display_temp_filename": disp_f,
                                            "format": "jxl",
                                            "display_format": img.display_format,
                                            "bit_depth": img.bit_depth,
                                            "image_bytes": img.image_bytes.len(),
                                            "encode_ms": img.encode_ms,
                                            "prompt_id": prompt_id_str,
                                        }),
                                        (Some(jxl_f), None) => serde_json::json!({
                                            "temp_filename": jxl_f,
                                            "format": "jxl",
                                            "bit_depth": img.bit_depth,
                                            "image_bytes": img.image_bytes.len(),
                                            "encode_ms": img.encode_ms,
                                            "prompt_id": prompt_id_str,
                                        }),
                                        _ => {
                                            let b64 = base64::engine::general_purpose::STANDARD
                                                .encode(&img.image_bytes);
                                            serde_json::json!({
                                                "jxl_image": b64,
                                                "format": "jxl",
                                                "bit_depth": img.bit_depth,
                                                "image_bytes": img.image_bytes.len(),
                                                "encode_ms": img.encode_ms,
                                                "prompt_id": prompt_id_str,
                                            })
                                        }
                                    }
                                } else if let Some(ref tf) = temp_filename {
                                    serde_json::json!({
                                        "temp_filename": tf,
                                        "format": img.format,
                                        "bit_depth": img.bit_depth,
                                        "image_bytes": img.image_bytes.len(),
                                        "encode_ms": img.encode_ms,
                                        "prompt_id": prompt_id_str,
                                    })
                                } else {
                                    let b64 = base64::engine::general_purpose::STANDARD
                                        .encode(&img.image_bytes);
                                    serde_json::json!({
                                        "image": b64,
                                        "format": img.format,
                                        "bit_depth": img.bit_depth,
                                        "image_bytes": img.image_bytes.len(),
                                        "encode_ms": img.encode_ms,
                                        "prompt_id": prompt_id_str,
                                    })
                                };

                                // SSE payload: always use temp filenames, including the
                                // browser-display copy for JXL.
                                let mut sse_payload = if let Some(name) = temp_filename {
                                    let mut payload = serde_json::json!({
                                        "temp_filename": name,
                                        "format": img.format,
                                        "bit_depth": img.bit_depth,
                                        "image_bytes": img.image_bytes.len(),
                                        "encode_ms": img.encode_ms,
                                        "prompt_id": prompt_id_str,
                                    });
                                    if img.format == "jxl" {
                                        if let Some(ref display_name) = display_temp_filename {
                                            payload["display_temp_filename"] =
                                                serde_json::json!(display_name);
                                            payload["display_format"] =
                                                serde_json::json!(img.display_format);
                                        }
                                    }
                                    payload
                                } else {
                                    tauri_payload.clone()
                                };

                                // Both, because the no-temp-file branch clones the
                                // Tauri payload and stamping twice is a no-op.
                                img.stamp_dimensions(&mut tauri_payload);
                                img.stamp_dimensions(&mut sse_payload);

                                emit_split(frontend_event, tauri_payload, sse_payload);
                            }
                            102 => {
                                let prompt_id_str = current_prompt_id.as_deref().unwrap();
                                if let Some(payload) =
                                    handle_video_output(&ws_state, &data, prompt_id_str, false)
                                        .await
                                {
                                    emit("comfyui:output_video", payload);
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(tokio_tungstenite::tungstenite::Message::Close(_)) => {
                        log::warn!("WebSocket closed by server — will reconnect");
                        break;
                    }
                    Err(e) => {
                        log::error!("WebSocket error: {} — will reconnect", e);
                        break;
                    }
                    _ => {}
                }
            }

            emit(
                "comfyui:connection",
                serde_json::json!({"connected": false}),
            );
            backoff_ms = (backoff_ms.max(500) * 2).min(30_000);
        }
    });

    *ws_slot = Some(task);
    Ok(())
}

/// Connect the WebSocket to ComfyUI without requiring an AppHandle.
/// Events are only sent to the broadcast channel (SSE clients).
/// Handles prompt queue cleanup on completion/error for multi-user isolation.
pub async fn connect_websocket_headless(
    state: &Arc<AppState>,
    event_tx: tokio::sync::broadcast::Sender<crate::state::BroadcastEvent>,
) -> Result<(), AppError> {
    let base_url = state.base_url().await;
    // Held from the check until the new task is stored (see connect_websocket).
    let mut ws_slot = state.ws_handle.lock().await;
    if ws_slot.as_ref().map(|h| !h.is_finished()).unwrap_or(false) {
        log::debug!("ComfyUI WebSocket (headless) already connected; skipping reconnect");
        return Ok(());
    }
    if let Some(h) = ws_slot.take() {
        h.abort();
    }

    let client_id = state.client_id.clone();
    let ws_url = base_url
        .replace("http://", "ws://")
        .replace("https://", "wss://");
    let ws_url = format!("{}/ws?clientId={}", ws_url, client_id);

    let tx = event_tx.clone();
    let ws_state = Arc::clone(state);

    let task = tokio::spawn(async move {
        let emit = |event: &str, payload: serde_json::Value| {
            ws_state.record_progress_event(event, &payload);
            if let Some(prompt_id) = payload.get("prompt_id").and_then(|v| v.as_str()) {
                cache_temp_event(&ws_state, event, prompt_id, &payload);
            }
            let _ = tx.send(crate::state::BroadcastEvent {
                event: event.to_string(),
                payload,
            });
        };
        let mut current_prompt_id: Option<String> = None;
        let mut boot_tracker = BootIdTracker::new();
        let mut backoff_ms: u64 = 0;

        'reconnect: loop {
            if backoff_ms > 0 {
                log::info!("WebSocket (headless) reconnecting in {} ms", backoff_ms);
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;

                if let Some(pid) = current_prompt_id.clone() {
                    match ws_state.get_history_for(&pid).await {
                        Ok(history) => {
                            let completed =
                                history.get(&pid).map(|v| !v.is_null()).unwrap_or(false);
                            if completed {
                                log::warn!(
                                    "Prompt {} completed during WS disconnect (headless) — emitting synthetic completion",
                                    pid
                                );
                                emit(
                                    "comfyui:executing",
                                    serde_json::json!({"node": null, "prompt_id": pid}),
                                );
                                current_prompt_id = None;
                            }
                        }
                        Err(e) => log::warn!("History query for {} failed: {}", pid, e),
                    }
                }
            }

            let result = connect_async_with_config(&ws_url, Some(comfyui_ws_config()), false).await;
            let (ws_stream, _) = match result {
                Ok(s) => {
                    backoff_ms = 0;
                    s
                }
                Err(e) => {
                    log::error!("WebSocket connection failed (headless): {}", e);
                    emit(
                        "comfyui:connection",
                        serde_json::json!({"connected": false}),
                    );
                    backoff_ms = (backoff_ms.max(500) * 2).min(30_000);
                    continue 'reconnect;
                }
            };

            emit("comfyui:connection", serde_json::json!({"connected": true}));
            if let Some(BootObservation::Restarted { previous, current }) = boot_tracker.observe(
                fetch_server_boot_id(&ws_state.http_client, &base_url, None)
                    .await
                    .as_deref(),
            ) {
                log::info!(
                    "ComfyUI restart detected (server_boot_id changed {} -> {})",
                    previous,
                    current
                );
                release_prompt_on_restart(&ws_state, &mut current_prompt_id);
                emit(
                    "comfyui:server_restarted",
                    serde_json::json!({ "previous_boot_id": previous, "server_boot_id": current }),
                );
            }

            let (_, mut read) = ws_stream.split();

            while let Some(msg) = read.next().await {
                match msg {
                    Ok(tokio_tungstenite::tungstenite::Message::Text(text)) => {
                        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) {
                            let event_type = parsed["type"].as_str().unwrap_or("unknown");
                            let data = &parsed["data"];

                            if event_type == "feature_flags" {
                                if let Some(BootObservation::Restarted { previous, current }) =
                                    boot_tracker.observe(
                                        data.get("server_boot_id").and_then(|v| v.as_str()),
                                    )
                                {
                                    log::info!(
                                        "ComfyUI restart detected from feature_flags (headless: {} -> {})",
                                        previous,
                                        current
                                    );
                                    release_prompt_on_restart(&ws_state, &mut current_prompt_id);
                                    emit(
                                        "comfyui:server_restarted",
                                        serde_json::json!({
                                            "previous_boot_id": previous,
                                            "server_boot_id": current,
                                        }),
                                    );
                                }
                            }

                            if let Some(prompt_id) = data["prompt_id"].as_str() {
                                match event_type {
                                    "execution_start" => {
                                        current_prompt_id = Some(prompt_id.to_string());
                                    }
                                    "executing" => {
                                        if data["node"].is_null() {
                                            if current_prompt_id.as_deref() == Some(prompt_id) {
                                                current_prompt_id = None;
                                            }
                                        } else {
                                            current_prompt_id = Some(prompt_id.to_string());
                                        }
                                    }
                                    "execution_error" => {
                                        if current_prompt_id.as_deref() == Some(prompt_id) {
                                            current_prompt_id = None;
                                        }
                                    }
                                    _ => {}
                                }
                            }

                            let event_name = format!("comfyui:{}", event_type);
                            emit(&event_name, data.clone());
                            if event_type == "execution_error" {
                                log::error!("{}", format_execution_error_log(None, data));
                                maybe_trigger_oom_restart(
                                    &ws_state,
                                    data,
                                    #[cfg(feature = "desktop")]
                                    None,
                                    tx.clone(),
                                )
                                .await;
                            }
                        }
                    }
                    Ok(tokio_tungstenite::tungstenite::Message::Binary(data)) => {
                        if data.len() < 4 {
                            continue;
                        }
                        let event_type = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                        // Skip binary events if we don't know which prompt they belong to
                        if current_prompt_id.is_none()
                            && matches!(event_type, 1 | 2 | 4 | 100 | 101 | 102)
                        {
                            continue;
                        }
                        match event_type {
                            1 | 2 => {
                                if data.len() < 8 {
                                    continue;
                                }
                                let format_type =
                                    u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                                let (format, ext) = preview_image_format(format_type);
                                let image_data = &data[8..];
                                let prompt_id_str = current_prompt_id.as_deref().unwrap();

                                // Headless: always save to temp file (SSE-only path)
                                let payload = if let Some(temp_filename) =
                                    crate::temp_images::save(image_data, ext)
                                {
                                    serde_json::json!({ "temp_filename": temp_filename, "format": format, "prompt_id": prompt_id_str })
                                } else {
                                    let b64 = base64::engine::general_purpose::STANDARD
                                        .encode(image_data);
                                    serde_json::json!({ "image": b64, "format": format, "prompt_id": prompt_id_str })
                                };
                                emit("comfyui:preview", payload);
                            }
                            4 => {
                                if data.len() < 8 {
                                    continue;
                                }
                                let meta_len =
                                    u32::from_be_bytes([data[4], data[5], data[6], data[7]])
                                        as usize;
                                let image_start = 8 + meta_len;
                                if image_start < data.len() {
                                    let image_data = &data[image_start..];
                                    let prompt_id_str = current_prompt_id.as_deref().unwrap();

                                    let payload = if let Some(temp_filename) =
                                        crate::temp_images::save(image_data, "jpg")
                                    {
                                        serde_json::json!({ "temp_filename": temp_filename, "format": "jpeg", "prompt_id": prompt_id_str })
                                    } else {
                                        let b64 = base64::engine::general_purpose::STANDARD
                                            .encode(image_data);
                                        serde_json::json!({ "image": b64, "format": "jpeg", "prompt_id": prompt_id_str })
                                    };
                                    emit("comfyui:preview", payload);
                                }
                            }
                            100 | 101 => {
                                let prompt_id_str = current_prompt_id.as_deref().unwrap();
                                let img = match process_output_image(&data).await {
                                    Some(img) => img,
                                    None => continue,
                                };
                                let payload = build_sse_payload(&img, prompt_id_str);
                                let frontend_event = if event_type == 101 {
                                    "comfyui:controlnet_preprocessor"
                                } else {
                                    "comfyui:output_image"
                                };
                                emit(frontend_event, payload);
                            }
                            102 => {
                                let prompt_id_str = current_prompt_id.as_deref().unwrap();
                                if let Some(payload) =
                                    handle_video_output(&ws_state, &data, prompt_id_str, false)
                                        .await
                                {
                                    emit("comfyui:output_video", payload);
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(tokio_tungstenite::tungstenite::Message::Close(_)) => {
                        log::warn!("WebSocket closed by server (headless) — will reconnect");
                        break;
                    }
                    Err(e) => {
                        log::error!("WebSocket error (headless): {} — will reconnect", e);
                        break;
                    }
                    _ => {}
                }
            }

            emit(
                "comfyui:connection",
                serde_json::json!({"connected": false}),
            );
            backoff_ms = (backoff_ms.max(500) * 2).min(30_000);
        }
    });

    *ws_slot = Some(task);
    Ok(())
}

pub async fn disconnect_websocket(state: &AppState) -> Result<(), AppError> {
    let mut handle = state.ws_handle.lock().await;
    if let Some(h) = handle.take() {
        h.abort();
    }
    Ok(())
}

/// Connect a WebSocket to a specific GPU worker's ComfyUI instance.
/// Events are broadcast to the shared event_tx channel.
/// The task handle is stored in the worker so it can be aborted on shutdown.
pub async fn connect_websocket_for_worker(
    state: &Arc<AppState>,
    worker: &std::sync::Arc<super::gpu_manager::GpuWorker>,
    event_tx: tokio::sync::broadcast::Sender<crate::state::BroadcastEvent>,
) -> Result<(), AppError> {
    connect_websocket_for_worker_inner(
        #[cfg(feature = "desktop")]
        None,
        state,
        worker,
        event_tx,
    )
    .await
}

/// Attach the appropriate worker WebSocket task for the current runtime
/// (desktop Tauri events + SSE when an AppHandle is registered, or SSE-only).
pub async fn attach_worker_websocket(
    state: &Arc<AppState>,
    worker: &std::sync::Arc<super::gpu_manager::GpuWorker>,
) -> Result<(), AppError> {
    let event_tx = state.event_tx.clone();
    #[cfg(feature = "desktop")]
    {
        let app = state.app_handle.lock().await.clone();
        if let Some(app_handle) = app {
            return connect_websocket_for_worker_desktop(app_handle, state, worker, event_tx).await;
        }
    }
    connect_websocket_for_worker(state, worker, event_tx).await
}

/// Desktop variant that also mirrors worker events to Tauri listeners.
#[cfg(feature = "desktop")]
pub async fn connect_websocket_for_worker_desktop(
    app_handle: AppHandle,
    state: &Arc<AppState>,
    worker: &std::sync::Arc<super::gpu_manager::GpuWorker>,
    event_tx: tokio::sync::broadcast::Sender<crate::state::BroadcastEvent>,
) -> Result<(), AppError> {
    connect_websocket_for_worker_inner(Some(app_handle), state, worker, event_tx).await
}

async fn connect_websocket_for_worker_inner(
    #[cfg(feature = "desktop")] app_handle: Option<AppHandle>,
    state: &Arc<AppState>,
    worker: &std::sync::Arc<super::gpu_manager::GpuWorker>,
    event_tx: tokio::sync::broadcast::Sender<crate::state::BroadcastEvent>,
) -> Result<(), AppError> {
    // Held from the check until the new task is stored (see connect_websocket).
    let mut ws_slot = worker.ws_handle.lock().await;
    if ws_slot.as_ref().map(|h| !h.is_finished()).unwrap_or(false) {
        log::debug!(
            "Worker {} WebSocket already connected; skipping reconnect",
            worker.id
        );
        return Ok(());
    }
    if let Some(h) = ws_slot.take() {
        h.abort();
    }

    let ws_url = worker
        .base_url()
        .replace("http://", "ws://")
        .replace("https://", "wss://");
    let ws_url = format!("{}/ws?clientId={}", ws_url, state.client_id);

    let worker_id = worker.id;
    let worker_base_url = worker.base_url();
    let worker_auth_token = worker.auth_token();
    let worker_is_remote = worker.is_remote();
    let worker_on_demand = worker.is_on_demand();
    let worker_arc = Arc::clone(worker);
    let tx = event_tx;
    #[cfg(feature = "desktop")]
    let app = app_handle;
    let ws_state = Arc::clone(state);

    let task = tokio::spawn(async move {
        let emit = |event: &str, payload: serde_json::Value| {
            ws_state.record_progress_event(event, &payload);
            #[cfg(feature = "desktop")]
            if let Some(app) = &app {
                let _ = app.emit(event, with_resolved_alias(&ws_state, payload.clone()));
            }
            if let Some(prompt_id) = payload.get("prompt_id").and_then(|v| v.as_str()) {
                cache_temp_event(&ws_state, event, prompt_id, &payload);
            }
            let _ = tx.send(crate::state::BroadcastEvent {
                event: event.to_string(),
                payload,
            });
        };
        let mut current_prompt_id: Option<String> = None;
        let mut boot_tracker = BootIdTracker::new();
        let mut backoff_ms: u64 = 0;

        'reconnect: loop {
            if backoff_ms > 0 {
                log::info!(
                    "Worker {} WebSocket reconnecting in {} ms",
                    worker_id,
                    backoff_ms
                );
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;

                if let Some(pid) = current_prompt_id.clone() {
                    // Ask this socket's own worker: the prompt ran here, and the
                    // first ready worker (`get_history_for`) may be another GPU
                    // whose history has never heard of it.
                    match ws_state
                        .gpu_manager
                        .get_history_from_worker(worker_id, &pid)
                        .await
                    {
                        Ok(history) => {
                            let completed =
                                history.get(&pid).map(|v| !v.is_null()).unwrap_or(false);
                            if completed {
                                log::warn!(
                                    "Worker {}: prompt {} completed during WS disconnect — emitting synthetic completion",
                                    worker_id, pid
                                );
                                emit(
                                    "comfyui:executing",
                                    serde_json::json!({"node": null, "prompt_id": pid}),
                                );
                                current_prompt_id = None;
                            }
                        }
                        Err(e) => log::warn!("History query for {} failed: {}", pid, e),
                    }
                }
            }

            let result = match ws_client_request(&ws_url, worker_auth_token.as_deref()) {
                Ok(req) => connect_async_with_config(req, Some(comfyui_ws_config()), false).await,
                Err(msg) => {
                    log::error!("Worker {} invalid WebSocket request: {}", worker_id, msg);
                    backoff_ms = (backoff_ms.max(500) * 2).min(30_000);
                    continue 'reconnect;
                }
            };
            let (ws_stream, _) = match result {
                Ok(s) => {
                    backoff_ms = 0;
                    s
                }
                Err(e) => {
                    log::error!("Worker {} WebSocket connection failed: {}", worker_id, e);
                    if worker_is_remote {
                        let mut st = worker_arc.status.write().await;
                        if *st == super::gpu_manager::WorkerStatus::Idle {
                            *st = super::gpu_manager::WorkerStatus::Error;
                        }
                    }
                    emit(
                        "comfyui:connection",
                        serde_json::json!({
                            "connected": false,
                            "worker_id": worker_id,
                            "remote": worker_is_remote,
                            "on_demand": worker_on_demand,
                        }),
                    );
                    backoff_ms = (backoff_ms.max(500) * 2).min(30_000);
                    continue 'reconnect;
                }
            };

            log::info!("Worker {} WebSocket connected", worker_id);
            if worker_is_remote {
                let mut st = worker_arc.status.write().await;
                if matches!(
                    *st,
                    super::gpu_manager::WorkerStatus::Stopped
                        | super::gpu_manager::WorkerStatus::Error
                ) {
                    *st = super::gpu_manager::WorkerStatus::Idle;
                    ws_state.gpu_manager.worker_available.notify_one();
                }
            }
            emit(
                "comfyui:connection",
                serde_json::json!({
                    "connected": true,
                    "worker_id": worker_id,
                    "remote": worker_is_remote,
                    "on_demand": worker_on_demand,
                }),
            );
            if let Some(BootObservation::Restarted { previous, current }) = boot_tracker.observe(
                fetch_server_boot_id(
                    &ws_state.http_client,
                    &worker_base_url,
                    worker_auth_token.as_deref(),
                )
                .await
                .as_deref(),
            ) {
                log::info!(
                    "Worker {} ComfyUI restart detected (server_boot_id changed {} -> {})",
                    worker_id,
                    previous,
                    current
                );
                release_prompt_on_restart(&ws_state, &mut current_prompt_id);
                ws_state.gpu_manager.mark_worker_idle(worker_id).await;
                emit(
                    "comfyui:server_restarted",
                    serde_json::json!({
                        "previous_boot_id": previous,
                        "server_boot_id": current,
                        "worker_id": worker_id,
                    }),
                );
            }

            let (_, mut read) = ws_stream.split();

            while let Some(msg) = read.next().await {
                match msg {
                    Ok(tokio_tungstenite::tungstenite::Message::Text(text)) => {
                        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) {
                            let event_type = parsed["type"].as_str().unwrap_or("unknown");
                            let data = &parsed["data"];

                            if event_type == "feature_flags" {
                                if let Some(BootObservation::Restarted { previous, current }) =
                                    boot_tracker.observe(
                                        data.get("server_boot_id").and_then(|v| v.as_str()),
                                    )
                                {
                                    log::info!(
                                        "Worker {} ComfyUI restart detected from feature_flags ({} -> {})",
                                        worker_id,
                                        previous,
                                        current
                                    );
                                    release_prompt_on_restart(&ws_state, &mut current_prompt_id);
                                    ws_state.gpu_manager.mark_worker_idle(worker_id).await;
                                    emit(
                                        "comfyui:server_restarted",
                                        serde_json::json!({
                                            "previous_boot_id": previous,
                                            "server_boot_id": current,
                                            "worker_id": worker_id,
                                        }),
                                    );
                                }
                            }

                            if let Some(prompt_id) = data["prompt_id"].as_str() {
                                match event_type {
                                    "execution_start" => {
                                        current_prompt_id = Some(prompt_id.to_string());
                                    }
                                    "executing" => {
                                        if data["node"].is_null() {
                                            if current_prompt_id.as_deref() == Some(prompt_id) {
                                                current_prompt_id = None;
                                            }
                                        } else {
                                            current_prompt_id = Some(prompt_id.to_string());
                                        }
                                    }
                                    "execution_error" => {
                                        if current_prompt_id.as_deref() == Some(prompt_id) {
                                            current_prompt_id = None;
                                        }
                                    }
                                    _ => {}
                                }
                            }

                            let event_name = format!("comfyui:{}", event_type);
                            emit(&event_name, data.clone());
                            if event_type == "execution_error" {
                                let label = format!("Worker {}", worker_id);
                                log::error!("{}", format_execution_error_log(Some(&label), data));
                            }
                            if event_type == "execution_error" && !worker_is_remote {
                                maybe_trigger_oom_restart(
                                    &ws_state,
                                    data,
                                    #[cfg(feature = "desktop")]
                                    app.clone(),
                                    tx.clone(),
                                )
                                .await;
                            }
                        }
                    }
                    Ok(tokio_tungstenite::tungstenite::Message::Binary(data)) => {
                        if data.len() < 4 {
                            continue;
                        }
                        let event_type = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                        if current_prompt_id.is_none()
                            && matches!(event_type, 1 | 2 | 4 | 100 | 101 | 102)
                        {
                            continue;
                        }
                        match event_type {
                            1 | 2 => {
                                if data.len() < 8 {
                                    continue;
                                }
                                let format_type =
                                    u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                                let (format, ext) = preview_image_format(format_type);
                                let image_data = &data[8..];
                                let prompt_id_str = current_prompt_id.as_deref().unwrap();

                                let payload = if let Some(temp_filename) =
                                    crate::temp_images::save(image_data, ext)
                                {
                                    serde_json::json!({ "temp_filename": temp_filename, "format": format, "prompt_id": prompt_id_str })
                                } else {
                                    let b64 = base64::engine::general_purpose::STANDARD
                                        .encode(image_data);
                                    serde_json::json!({ "image": b64, "format": format, "prompt_id": prompt_id_str })
                                };
                                emit("comfyui:preview", payload);
                            }
                            4 => {
                                if data.len() < 8 {
                                    continue;
                                }
                                let meta_len =
                                    u32::from_be_bytes([data[4], data[5], data[6], data[7]])
                                        as usize;
                                let image_start = 8 + meta_len;
                                if image_start < data.len() {
                                    let image_data = &data[image_start..];
                                    let prompt_id_str = current_prompt_id.as_deref().unwrap();

                                    let payload = if let Some(temp_filename) =
                                        crate::temp_images::save(image_data, "jpg")
                                    {
                                        serde_json::json!({ "temp_filename": temp_filename, "format": "jpeg", "prompt_id": prompt_id_str })
                                    } else {
                                        let b64 = base64::engine::general_purpose::STANDARD
                                            .encode(image_data);
                                        serde_json::json!({ "image": b64, "format": "jpeg", "prompt_id": prompt_id_str })
                                    };
                                    emit("comfyui:preview", payload);
                                }
                            }
                            100 | 101 => {
                                let prompt_id_str = current_prompt_id.as_deref().unwrap();
                                let img = match process_output_image(&data).await {
                                    Some(img) => img,
                                    None => continue,
                                };
                                let payload = build_sse_payload(&img, prompt_id_str);
                                let frontend_event = if event_type == 101 {
                                    "comfyui:controlnet_preprocessor"
                                } else {
                                    "comfyui:output_image"
                                };
                                emit(frontend_event, payload);
                            }
                            102 => {
                                let prompt_id_str = current_prompt_id.as_deref().unwrap();
                                if let Some(payload) = handle_video_output(
                                    &ws_state,
                                    &data,
                                    prompt_id_str,
                                    worker_is_remote,
                                )
                                .await
                                {
                                    emit("comfyui:output_video", payload);
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(tokio_tungstenite::tungstenite::Message::Close(_)) => {
                        log::warn!("Worker {} WebSocket closed — will reconnect", worker_id);
                        break;
                    }
                    Err(e) => {
                        log::error!(
                            "Worker {} WebSocket error: {} — will reconnect",
                            worker_id,
                            e
                        );
                        break;
                    }
                    _ => {}
                }
            }

            if worker_is_remote {
                let mut st = worker_arc.status.write().await;
                if *st == super::gpu_manager::WorkerStatus::Idle {
                    *st = super::gpu_manager::WorkerStatus::Error;
                }
            }
            emit(
                "comfyui:connection",
                serde_json::json!({
                    "connected": false,
                    "worker_id": worker_id,
                    "remote": worker_is_remote,
                    "on_demand": worker_on_demand,
                }),
            );
            backoff_ms = (backoff_ms.max(500) * 2).min(30_000);
        }
    });

    *ws_slot = Some(task);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{png_dimensions, preview_image_format, BootIdTracker, BootObservation};

    #[test]
    fn boot_id_tracker_ignores_blank_and_detects_restarts() {
        let mut tracker = BootIdTracker::new();
        assert_eq!(tracker.observe(None), None);
        assert_eq!(tracker.observe(Some("   ")), None);
        assert_eq!(
            tracker.observe(Some("boot-1")),
            Some(BootObservation::Initial)
        );
        assert_eq!(tracker.observe(Some("boot-1")), Some(BootObservation::Same));
        assert_eq!(
            tracker.observe(Some(" boot-2 ")),
            Some(BootObservation::Restarted {
                previous: "boot-1".into(),
                current: "boot-2".into(),
            })
        );
        assert_eq!(tracker.observe(Some("boot-2")), Some(BootObservation::Same));
    }

    #[test]
    fn preview_image_format_maps_comfyui_codes_and_animated_webp() {
        assert_eq!(preview_image_format(1), ("jpeg", "jpg"));
        assert_eq!(preview_image_format(2), ("png", "png"));
        assert_eq!(preview_image_format(3), ("webp", "webp"));
        assert_eq!(preview_image_format(99), ("jpeg", "jpg"));
    }

    /// A PNG header only: signature, the IHDR length and tag, then the size.
    /// Nothing here decodes the image, so the pixel data is beside the point.
    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes
    }

    #[test]
    fn reads_the_size_out_of_the_ihdr() {
        // The case this exists for: a 4x upscale of a 1024x1024 source, whose
        // request said 1024x1024 and whose result is not that.
        assert_eq!(png_dimensions(&png_header(4096, 4096)), Some((4096, 4096)));
        // Non-square, to catch a width/height swap.
        assert_eq!(png_dimensions(&png_header(832, 1216)), Some((832, 1216)));
    }

    #[test]
    fn anything_that_is_not_a_png_reads_as_unknown() {
        // No size is better than a wrong one: the caller leaves the field off
        // entirely and the frontend keeps the request size.
        assert_eq!(png_dimensions(&[]), None);
        assert_eq!(png_dimensions(b"RIFF____WEBPVP8 "), None);

        // Truncated mid-IHDR: long enough to look plausible, too short to read.
        let mut short = png_header(64, 64);
        short.truncate(20);
        assert_eq!(png_dimensions(&short), None);

        // Right signature, wrong first chunk.
        let mut wrong_chunk = png_header(64, 64);
        wrong_chunk[12..16].copy_from_slice(b"iCCP");
        assert_eq!(png_dimensions(&wrong_chunk), None);

        // A zero side is not a size; treat it as absent rather than record it.
        assert_eq!(png_dimensions(&png_header(0, 64)), None);
        assert_eq!(png_dimensions(&png_header(64, 0)), None);
    }

    #[test]
    fn detects_oom_execution_errors_across_cuda_hip_and_types() {
        assert!(super::is_oom_execution_error(&serde_json::json!({
            "exception_type": "OutOfMemoryError",
            "exception_message": "Allocation failed"
        })));
        assert!(super::is_oom_execution_error(&serde_json::json!({
            "exception_type": "RuntimeError",
            "exception_message": "CUDA out of memory. Tried to allocate 2.00 GiB"
        })));
        assert!(super::is_oom_execution_error(&serde_json::json!({
            "exception_type": "RuntimeError",
            "exception_message": "HIP out of memory while running KSampler"
        })));
        assert!(super::is_oom_execution_error(&serde_json::json!({
            "exception_type": "Exception",
            "exception_message": "Allocation on device 0 would exceed allowed memory"
        })));
        assert!(!super::is_oom_execution_error(&serde_json::json!({
            "exception_type": "ValueError",
            "exception_message": "Checkpoint not found"
        })));
    }

    #[test]
    fn oom_restart_cooldown_blocks_immediate_retries_and_allows_after_window() {
        use std::sync::atomic::AtomicU64;
        let last = AtomicU64::new(0);
        assert!(super::try_claim_oom_restart_slot(&last, 100_000, 60_000));
        assert!(!super::try_claim_oom_restart_slot(&last, 159_999, 60_000));
        assert!(super::try_claim_oom_restart_slot(&last, 160_000, 60_000));
    }

    #[test]
    fn format_execution_error_log_captures_node_exception_and_traceback_tail() {
        let payload = serde_json::json!({
            "prompt_id": "abc-123",
            "node_type": "MooshieSaveVideo",
            "node_id": "42",
            "exception_type": "RuntimeError",
            "exception_message": "ffmpeg exited with status 1",
            "traceback": [
                "  File \"nodes.py\", line 10, in save\n",
                "    raise RuntimeError(\"ffmpeg failed\")\n",
                "  File \"ffmpeg.py\", line 88, in encode\n",
                "RuntimeError: ffmpeg exited with status 1\n"
            ]
        });
        let msg = super::format_execution_error_log(Some("Worker 0"), &payload);
        assert!(msg.contains("Worker 0"));
        assert!(msg.contains("prompt=abc-123"));
        assert!(msg.contains("node=MooshieSaveVideo#42"));
        assert!(msg.contains("RuntimeError: ffmpeg exited with status 1"));
        assert!(msg.contains("ffmpeg.py"));
        assert!(!msg.contains("nodes.py"));
    }
}

#[cfg(test)]
mod connect_race_tests {
    use std::sync::Arc;
    use std::time::Duration;

    /// Two callers that reach the "already connected" check together must end
    /// up with one WebSocket task, not two (the second used to overwrite the
    /// first handle without aborting it, orphaning a socket with the same
    /// clientId). The config write guard parks both callers on `base_url()`,
    /// which is where the old code awaited between its check and its store.
    #[tokio::test]
    async fn concurrent_headless_connects_spawn_one_task() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = crate::config::AppConfig {
            server_port: port,
            server_url: format!("http://127.0.0.1:{port}"),
            ..crate::config::AppConfig::default()
        };
        let state = Arc::new(crate::state::AppState::new(config));
        let (tx, _rx) = tokio::sync::broadcast::channel(16);

        let config_guard = state.config.write().await;
        let callers: Vec<_> = (0..2)
            .map(|_| {
                let state = Arc::clone(&state);
                let tx = tx.clone();
                tokio::spawn(async move { super::connect_websocket_headless(&state, tx).await })
            })
            .collect();
        tokio::task::yield_now().await;
        drop(config_guard);
        for caller in callers {
            caller.await.unwrap().unwrap();
        }

        // Each task opens one socket and then waits forever for a handshake
        // reply that this listener never sends.
        let mut sockets = Vec::new();
        while let Ok(Ok((socket, _))) =
            tokio::time::timeout(Duration::from_millis(1000), listener.accept()).await
        {
            sockets.push(socket);
        }
        assert_eq!(sockets.len(), 1, "expected exactly one WebSocket task");
        super::disconnect_websocket(&state).await.unwrap();
    }
}
