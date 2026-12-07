use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
#[cfg(feature = "desktop")]
use tauri::State;

use crate::comfyui::gpu_manager::{apply_bearer_auth, WorkerStatus};
use crate::error::AppError;
use crate::state::AppState;

const COLAB_PAIRING_PREFIX: &str = "mooshie-colab:";
const MIN_TOKEN_LEN: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColabPairingPayload {
    #[serde(default = "default_pairing_version")]
    pub v: u32,
    pub url: String,
    pub token: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub idle_minutes: Option<u32>,
    #[serde(default)]
    pub drive_mounted: Option<bool>,
}

fn default_pairing_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColabWorkerStatus {
    pub provider: String,
    pub gpu_name: Option<String>,
    pub vram_total_mb: Option<u64>,
    pub vram_free_mb: Option<u64>,
    pub drive_mounted: bool,
    pub model_storage: String,
    pub idle_shutdown_minutes: u32,
    pub idle_seconds_remaining: Option<u64>,
    pub active_downloads: u32,
    pub busy: bool,
    pub remote_downloads_supported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteDownloadProgress {
    pub filename: String,
    pub downloaded: u64,
    pub total: u64,
    pub done: bool,
}

#[derive(Debug, Deserialize)]
struct RemoteDownloadStartResponse {
    download_id: String,
}

#[derive(Debug, Deserialize)]
struct RemoteDownloadStatusResponse {
    #[serde(default)]
    downloaded: u64,
    #[serde(default)]
    total: u64,
    status: String,
    #[serde(default)]
    error: Option<String>,
}

pub(crate) fn clamp_idle_minutes(minutes: u32) -> u32 {
    if minutes == 0 {
        0
    } else {
        minutes.clamp(5, 240)
    }
}

/// Parse a `mooshie-colab:<base64url-json>` pairing code (or raw JSON payload)
/// emitted by `colab/mooshieui_colab_worker.ipynb`.
pub fn parse_colab_pairing_input(raw: &str) -> Result<ColabPairingPayload, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Other(
            "Enter a Colab pairing code or JSON payload.".into(),
        ));
    }

    let mut payload: ColabPairingPayload = if trimmed.starts_with('{') {
        serde_json::from_str(trimmed)
            .map_err(|e| AppError::Other(format!("Invalid Colab pairing JSON: {e}")))?
    } else {
        let lower_prefix_match = trimmed
            .get(..COLAB_PAIRING_PREFIX.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(COLAB_PAIRING_PREFIX));
        if !lower_prefix_match {
            return Err(AppError::Other(
                "Pairing code must start with `mooshie-colab:`.".into(),
            ));
        }
        let encoded: String = trimmed[COLAB_PAIRING_PREFIX.len()..]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if encoded.is_empty() {
            return Err(AppError::Other(
                "Pairing code is missing encoded data after `mooshie-colab:`.".into(),
            ));
        }
        let bytes = URL_SAFE_NO_PAD
            .decode(&encoded)
            .or_else(|_| URL_SAFE.decode(&encoded))
            .map_err(|e| AppError::Other(format!("Invalid base64url pairing code: {e}")))?;
        serde_json::from_slice(&bytes)
            .map_err(|e| AppError::Other(format!("Invalid Colab pairing payload: {e}")))?
    };

    if payload.v != 1 {
        return Err(AppError::Other(format!(
            "Unsupported Colab pairing code version: {}",
            payload.v
        )));
    }

    let normalized_url =
        crate::config::normalize_remote_worker_url(&payload.url).map_err(AppError::Other)?;
    if !normalized_url.starts_with("https://") {
        return Err(AppError::Other(
            "Colab pairing URLs must use https://.".into(),
        ));
    }
    payload.url = normalized_url;

    let token = payload.token.trim().to_string();
    if token.len() < MIN_TOKEN_LEN {
        return Err(AppError::Other(format!(
            "Colab pairing token must be at least {MIN_TOKEN_LEN} characters."
        )));
    }
    payload.token = token;

    payload.label = payload
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    payload.idle_minutes = payload.idle_minutes.map(clamp_idle_minutes);

    Ok(payload)
}

/// Probe optional `/mooshie/colab/status` on a remote worker.
/// Returns `None` for standard remote ComfyUI instances without the Colab proxy.
pub async fn probe_colab_status_at(
    http_client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
) -> Option<ColabWorkerStatus> {
    let url = format!("{}/mooshie/colab/status", base_url.trim_end_matches('/'));
    let resp = apply_bearer_auth(
        http_client.get(&url).timeout(Duration::from_secs(5)),
        auth_token,
    )
    .send()
    .await
    .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<ColabWorkerStatus>().await.ok()
}

fn require_remote_worker(
    state: &AppState,
    worker_id: u32,
) -> Result<Arc<crate::comfyui::gpu_manager::GpuWorker>, AppError> {
    let worker = state
        .gpu_manager
        .worker(worker_id)
        .ok_or_else(|| AppError::Other(format!("GPU worker {worker_id} not found")))?;
    if !worker.is_remote() {
        return Err(AppError::Other(format!(
            "GPU worker {worker_id} ({}) is a local worker, not a remote/Colab worker.",
            worker.label()
        )));
    }
    Ok(worker)
}

pub async fn get_colab_worker_status_inner(
    state: &AppState,
    worker_id: u32,
) -> Result<ColabWorkerStatus, AppError> {
    let worker = require_remote_worker(state, worker_id)?;
    let url = format!(
        "{}/mooshie/colab/status",
        worker.base_url().trim_end_matches('/')
    );
    let resp = worker
        .apply_auth(state.http_client.get(&url).timeout(Duration::from_secs(5)))
        .send()
        .await
        .map_err(|e| AppError::ConnectionFailed(format!("Colab worker unreachable: {e}")))?;

    let status = resp.status().as_u16();
    if status == 401 || status == 403 {
        return Err(AppError::Other(
            "Authentication rejected by Colab worker. Verify your Bearer token.".into(),
        ));
    }
    if status == 404 {
        return Err(AppError::Other(
            "This remote worker does not expose Colab runtime controls.".into(),
        ));
    }
    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Other(crate::http_error::readable_body(
            "Colab worker",
            status,
            &body,
        )));
    }

    resp.json::<ColabWorkerStatus>()
        .await
        .map_err(|e| AppError::Other(format!("Invalid Colab status response: {e}")))
}

pub async fn set_colab_idle_timeout_inner(
    state: &AppState,
    worker_id: u32,
    idle_shutdown_minutes: u32,
) -> Result<ColabWorkerStatus, AppError> {
    if idle_shutdown_minutes != 0 && !(5..=240).contains(&idle_shutdown_minutes) {
        return Err(AppError::Other(
            "Idle shutdown timeout must be 0 (off) or between 5 and 240 minutes.".into(),
        ));
    }

    let worker = require_remote_worker(state, worker_id)?;
    let url = format!(
        "{}/mooshie/colab/config",
        worker.base_url().trim_end_matches('/')
    );
    let resp = worker
        .apply_auth(
            state
                .http_client
                .post(&url)
                .json(&serde_json::json!({ "idle_shutdown_minutes": idle_shutdown_minutes }))
                .timeout(Duration::from_secs(10)),
        )
        .send()
        .await
        .map_err(|e| AppError::ConnectionFailed(format!("Colab worker unreachable: {e}")))?;

    let code = resp.status().as_u16();
    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Other(crate::http_error::readable_body(
            "Colab worker",
            code,
            &body,
        )));
    }

    let updated: ColabWorkerStatus = resp
        .json()
        .await
        .map_err(|e| AppError::Other(format!("Invalid Colab config response: {e}")))?;

    let worker_base = worker.base_url();
    {
        let mut cfg = state.config.write().await;
        let idx = worker_id as usize;
        let by_idx_matches = cfg.gpu_workers.get(idx).is_some_and(|w| {
            w.remote_url
                .as_deref()
                .and_then(|u| crate::config::normalize_remote_worker_url(u).ok())
                .is_some_and(|norm| norm.eq_ignore_ascii_case(&worker_base))
        });
        if by_idx_matches {
            cfg.gpu_workers[idx].idle_shutdown_minutes = Some(updated.idle_shutdown_minutes);
        } else if let Some(entry) = cfg.gpu_workers.iter_mut().find(|w| {
            w.remote_url
                .as_deref()
                .and_then(|u| crate::config::normalize_remote_worker_url(u).ok())
                .is_some_and(|norm| norm.eq_ignore_ascii_case(&worker_base))
        }) {
            entry.idle_shutdown_minutes = Some(updated.idle_shutdown_minutes);
        }
        if let Err(e) = crate::config::save_config(&cfg) {
            log::warn!("Failed to persist updated Colab idle timeout: {e}");
        }
        state.gpu_manager.sync_from_config(&cfg).await;
    }

    Ok(updated)
}

pub async fn stop_colab_worker_inner(state: &AppState, worker_id: u32) -> Result<(), AppError> {
    let worker = require_remote_worker(state, worker_id)?;
    let url = format!(
        "{}/mooshie/colab/shutdown",
        worker.base_url().trim_end_matches('/')
    );
    let resp = worker
        .apply_auth(
            state
                .http_client
                .post(&url)
                .timeout(Duration::from_secs(10)),
        )
        .send()
        .await
        .map_err(|e| AppError::ConnectionFailed(format!("Colab worker unreachable: {e}")))?;

    let code = resp.status().as_u16();
    if code == 401 || code == 403 {
        return Err(AppError::Other(
            "Authentication rejected by Colab worker. Verify your Bearer token.".into(),
        ));
    }
    if code == 404 {
        return Err(AppError::Other(
            "This remote worker does not expose a shutdown endpoint.".into(),
        ));
    }
    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Other(crate::http_error::readable_body(
            "Colab worker",
            code,
            &body,
        )));
    }

    {
        let mut ws_slot = worker.ws_handle.lock().await;
        if let Some(h) = ws_slot.take() {
            h.abort();
        }
    }
    *worker.status.write().await = WorkerStatus::Stopped;
    Ok(())
}

/// Forward a model download to a remote Colab/proxy worker and stream progress
/// via `on_progress` until completion, failure, or cancellation.
pub async fn download_model_to_remote_worker<F>(
    state: &AppState,
    worker_id: u32,
    url: &str,
    category: &str,
    filename: &str,
    expected_sha256: Option<&str>,
    on_progress: F,
) -> Result<(), AppError>
where
    F: Fn(RemoteDownloadProgress) + Send + Sync,
{
    let worker = require_remote_worker(state, worker_id)?;
    crate::commands::api::validate_model_download_target("", None, category, filename, None)?;

    let trimmed_url = url.trim();
    if trimmed_url.is_empty() {
        return Err(AppError::Other("Download URL is required.".into()));
    }

    state.clear_download_cancel(filename);

    let auth_header: Option<String> = if crate::comfyui::client::is_huggingface_url(trimmed_url) {
        let cfg = state.config.read().await;
        crate::comfyui::client::huggingface_token_for_url_with_config(trimmed_url, Some(&cfg))
            .map(|token| format!("Bearer {token}"))
    } else if crate::comfyui::client::is_civitai_url(trimmed_url)
        && !reqwest::Url::parse(trimmed_url)
            .is_ok_and(|u| u.query_pairs().any(|(k, _)| k == "token"))
    {
        state
            .config
            .read()
            .await
            .civitai_key()
            .map(|key| format!("Bearer {key}"))
    } else {
        None
    };

    let base_url = worker.base_url();
    let start_url = format!("{}/mooshie/remote/download", base_url.trim_end_matches('/'));
    let resp = worker
        .apply_auth(
            state
                .http_client
                .post(&start_url)
                .json(&serde_json::json!({
                    "url": trimmed_url,
                    "category": category,
                    "filename": filename,
                    "expected_sha256": expected_sha256,
                    "auth_header": auth_header,
                }))
                .timeout(Duration::from_secs(30)),
        )
        .send()
        .await
        .map_err(|e| AppError::ConnectionFailed(format!("Remote worker unreachable: {e}")))?;

    let code = resp.status().as_u16();
    if code == 404 || code == 405 {
        return Err(AppError::Other(
            "This remote worker does not support remote model downloads.".into(),
        ));
    }
    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Other(crate::http_error::readable_body(
            "Remote download",
            code,
            &body,
        )));
    }

    let started: RemoteDownloadStartResponse = resp
        .json()
        .await
        .map_err(|e| AppError::Other(format!("Invalid remote download response: {e}")))?;

    on_progress(RemoteDownloadProgress {
        filename: filename.to_string(),
        downloaded: 0,
        total: 0,
        done: false,
    });

    let status_url = format!(
        "{}/mooshie/remote/downloads/{}",
        base_url.trim_end_matches('/'),
        started.download_id
    );
    let mut consecutive_poll_errors = 0u32;

    loop {
        if state.is_download_cancelled(filename) {
            let _ = cancel_remote_worker_download_http(state, &worker, filename).await;
            state.clear_download_cancel(filename);
            on_progress(RemoteDownloadProgress {
                filename: filename.to_string(),
                downloaded: 0,
                total: 0,
                done: true,
            });
            return Err(AppError::Other(format!("Download cancelled: {filename}")));
        }

        let poll = worker
            .apply_auth(
                state
                    .http_client
                    .get(&status_url)
                    .timeout(Duration::from_secs(10)),
            )
            .send()
            .await;

        let resp = match poll {
            Ok(r) => {
                consecutive_poll_errors = 0;
                r
            }
            Err(e) => {
                consecutive_poll_errors += 1;
                if consecutive_poll_errors >= 6 {
                    state.clear_download_cancel(filename);
                    on_progress(RemoteDownloadProgress {
                        filename: filename.to_string(),
                        downloaded: 0,
                        total: 0,
                        done: true,
                    });
                    return Err(AppError::ConnectionFailed(format!(
                        "Lost connection while polling remote download: {e}"
                    )));
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }
        };

        let poll_code = resp.status().as_u16();
        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            state.clear_download_cancel(filename);
            on_progress(RemoteDownloadProgress {
                filename: filename.to_string(),
                downloaded: 0,
                total: 0,
                done: true,
            });
            return Err(AppError::Other(crate::http_error::readable_body(
                "Remote download",
                poll_code,
                &body,
            )));
        }

        let status: RemoteDownloadStatusResponse = resp
            .json()
            .await
            .map_err(|e| AppError::Other(format!("Invalid remote download status: {e}")))?;

        match status.status.as_str() {
            "downloading" => {
                on_progress(RemoteDownloadProgress {
                    filename: filename.to_string(),
                    downloaded: status.downloaded,
                    total: status.total,
                    done: false,
                });
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            "completed" => {
                state.clear_download_cancel(filename);
                on_progress(RemoteDownloadProgress {
                    filename: filename.to_string(),
                    downloaded: status.downloaded.max(status.total),
                    total: status.total.max(status.downloaded),
                    done: true,
                });
                return Ok(());
            }
            "cancelled" => {
                state.clear_download_cancel(filename);
                on_progress(RemoteDownloadProgress {
                    filename: filename.to_string(),
                    downloaded: status.downloaded,
                    total: status.total,
                    done: true,
                });
                return Err(AppError::Other(format!("Download cancelled: {filename}")));
            }
            _ => {
                state.clear_download_cancel(filename);
                on_progress(RemoteDownloadProgress {
                    filename: filename.to_string(),
                    downloaded: status.downloaded,
                    total: status.total,
                    done: true,
                });
                return Err(AppError::Other(
                    status
                        .error
                        .unwrap_or_else(|| "Remote model download failed".to_string()),
                ));
            }
        }
    }
}

async fn cancel_remote_worker_download_http(
    state: &AppState,
    worker: &crate::comfyui::gpu_manager::GpuWorker,
    filename: &str,
) -> Result<(), AppError> {
    let url = format!(
        "{}/mooshie/remote/cancel_download",
        worker.base_url().trim_end_matches('/')
    );
    let resp = worker
        .apply_auth(
            state
                .http_client
                .post(&url)
                .json(&serde_json::json!({ "filename": filename }))
                .timeout(Duration::from_secs(10)),
        )
        .send()
        .await
        .map_err(|e| AppError::ConnectionFailed(format!("Remote worker unreachable: {e}")))?;
    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Other(crate::http_error::readable_body(
            "Remote cancel",
            code,
            &body,
        )));
    }
    Ok(())
}

pub async fn cancel_remote_worker_download(
    state: &AppState,
    worker_id: u32,
    filename: &str,
) -> Result<(), AppError> {
    state.request_download_cancel(filename);
    let worker = require_remote_worker(state, worker_id)?;
    cancel_remote_worker_download_http(state, &worker, filename).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn parse_colab_pairing(raw: String) -> Result<ColabPairingPayload, AppError> {
    parse_colab_pairing_input(&raw)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_colab_worker_status(
    state: State<'_, Arc<AppState>>,
    worker_id: u32,
) -> Result<ColabWorkerStatus, AppError> {
    get_colab_worker_status_inner(&state, worker_id).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn set_colab_idle_timeout(
    state: State<'_, Arc<AppState>>,
    worker_id: u32,
    idle_shutdown_minutes: u32,
) -> Result<ColabWorkerStatus, AppError> {
    set_colab_idle_timeout_inner(&state, worker_id, idle_shutdown_minutes).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn stop_colab_worker(
    state: State<'_, Arc<AppState>>,
    worker_id: u32,
) -> Result<(), AppError> {
    stop_colab_worker_inner(&state, worker_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, GpuWorkerConfig};
    use std::sync::{Arc as StdArc, Mutex as StdMutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn parse_pairing_code_with_and_without_padding_and_whitespace() {
        let raw_json = serde_json::json!({
            "v": 1,
            "url": "https://demo-tunnel.trycloudflare.com/",
            "token": "secret-colab-token-0123456789",
            "label": "Colab L4",
            "idle_minutes": 300,
            "drive_mounted": true
        })
        .to_string();
        let encoded_no_pad = URL_SAFE_NO_PAD.encode(raw_json.as_bytes());
        let with_ws = format!("  mooshie-colab:{}\n ", encoded_no_pad);
        let parsed = parse_colab_pairing_input(&with_ws).unwrap();
        assert_eq!(parsed.url, "https://demo-tunnel.trycloudflare.com");
        assert_eq!(parsed.token, "secret-colab-token-0123456789");
        assert_eq!(parsed.label.as_deref(), Some("Colab L4"));
        assert_eq!(parsed.idle_minutes, Some(240));
        assert_eq!(parsed.drive_mounted, Some(true));

        let padded = format!("mooshie-colab:{}", URL_SAFE.encode(raw_json.as_bytes()));
        assert!(parse_colab_pairing_input(&padded).is_ok());

        let raw_parsed = parse_colab_pairing_input(&raw_json).unwrap();
        assert_eq!(raw_parsed.url, "https://demo-tunnel.trycloudflare.com");
    }

    #[test]
    fn parse_pairing_code_rejects_http_short_token_and_bad_prefix() {
        let http_code = format!(
            "mooshie-colab:{}",
            URL_SAFE_NO_PAD.encode(
                r#"{"v":1,"url":"http://127.0.0.1:8189","token":"secret-colab-token-1234"}"#
            )
        );
        assert!(parse_colab_pairing_input(&http_code).is_err());

        let short_token = format!(
            "mooshie-colab:{}",
            URL_SAFE_NO_PAD
                .encode(r#"{"v":1,"url":"https://demo.trycloudflare.com","token":"too-short"}"#)
        );
        assert!(parse_colab_pairing_input(&short_token).is_err());

        assert!(parse_colab_pairing_input("not-a-pairing-code").is_err());
    }

    async fn read_http_request(sock: &mut tokio::net::TcpStream) -> (String, String, String) {
        let mut buf = vec![0u8; 16384];
        let mut n_total = 0;
        loop {
            let n = sock.read(&mut buf[n_total..]).await.unwrap();
            if n == 0 {
                break;
            }
            n_total += n;
            let s = String::from_utf8_lossy(&buf[..n_total]);
            if let Some(hdr_end) = s.find("\r\n\r\n") {
                let headers_str = &s[..hdr_end];
                let clen = headers_str
                    .lines()
                    .find_map(|ln| {
                        let (k, v) = ln.split_once(':')?;
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            v.trim().parse::<usize>().ok()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                if n_total >= hdr_end + 4 + clen {
                    break;
                }
            }
        }
        let raw = String::from_utf8_lossy(&buf[..n_total]).to_string();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
        let first_line = head.lines().next().unwrap_or("");
        (first_line.to_string(), head.to_string(), body.to_string())
    }

    #[tokio::test]
    async fn colab_status_config_stop_and_remote_download_work_with_bearer_auth() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let idle_minutes = StdArc::new(StdMutex::new(15u32));
        let stopped = StdArc::new(StdMutex::new(false));
        let poll_count = StdArc::new(StdMutex::new(0u32));
        let cancelled = StdArc::new(StdMutex::new(false));
        let expected_auth = "Bearer colab-secret-token-987654321".to_string();

        let idle_srv = StdArc::clone(&idle_minutes);
        let stopped_srv = StdArc::clone(&stopped);
        let poll_srv = StdArc::clone(&poll_count);
        let cancel_srv = StdArc::clone(&cancelled);

        let srv = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let idle_srv = StdArc::clone(&idle_srv);
                let stopped_srv = StdArc::clone(&stopped_srv);
                let poll_srv = StdArc::clone(&poll_srv);
                let cancel_srv = StdArc::clone(&cancel_srv);
                let auth_hdr = expected_auth.clone();
                tokio::spawn(async move {
                    let (req_line, headers, body) = read_http_request(&mut sock).await;
                    let authed = headers.lines().any(|ln| {
                        ln.to_ascii_lowercase()
                            .contains(&auth_hdr.to_ascii_lowercase())
                    });
                    if !authed {
                        let msg = r#"{"error":"Unauthorized"}"#;
                        let reply = format!(
                            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            msg.len(),
                            msg
                        );
                        let _ = sock.write_all(reply.as_bytes()).await;
                        return;
                    }

                    let (status, resp_body) = if req_line.starts_with("GET /mooshie/colab/status ")
                    {
                        let mins = *idle_srv.lock().unwrap();
                        (
                            "200 OK",
                            serde_json::json!({
                                "provider": "colab",
                                "gpu_name": "NVIDIA L4",
                                "vram_total_mb": 24576,
                                "vram_free_mb": 22000,
                                "drive_mounted": true,
                                "model_storage": "/content/drive/MyDrive/MooshieUI/models",
                                "idle_shutdown_minutes": mins,
                                "idle_seconds_remaining": mins * 60,
                                "active_downloads": 0,
                                "busy": false,
                                "remote_downloads_supported": true
                            })
                            .to_string(),
                        )
                    } else if req_line.starts_with("POST /mooshie/colab/config ") {
                        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
                        let new_mins = parsed["idle_shutdown_minutes"].as_u64().unwrap() as u32;
                        *idle_srv.lock().unwrap() = new_mins;
                        (
                            "200 OK",
                            serde_json::json!({
                                "provider": "colab",
                                "gpu_name": "NVIDIA L4",
                                "vram_total_mb": 24576,
                                "vram_free_mb": 22000,
                                "drive_mounted": true,
                                "model_storage": "/content/drive/MyDrive/MooshieUI/models",
                                "idle_shutdown_minutes": new_mins,
                                "idle_seconds_remaining": new_mins * 60,
                                "active_downloads": 0,
                                "busy": false,
                                "remote_downloads_supported": true
                            })
                            .to_string(),
                        )
                    } else if req_line.starts_with("POST /mooshie/colab/shutdown ") {
                        *stopped_srv.lock().unwrap() = true;
                        ("200 OK", r#"{"ok":true,"stopping":true}"#.to_string())
                    } else if req_line.starts_with("POST /mooshie/remote/download ") {
                        (
                            "200 OK",
                            r#"{"download_id":"dl123","status":"downloading"}"#.to_string(),
                        )
                    } else if req_line.starts_with("GET /mooshie/remote/downloads/dl123 ") {
                        let mut p = poll_srv.lock().unwrap();
                        *p += 1;
                        if *p == 1 {
                            (
                                "200 OK",
                                r#"{"download_id":"dl123","filename":"test.safetensors","downloaded":512,"total":1024,"status":"downloading"}"#.to_string(),
                            )
                        } else {
                            (
                                "200 OK",
                                r#"{"download_id":"dl123","filename":"test.safetensors","downloaded":1024,"total":1024,"status":"completed"}"#.to_string(),
                            )
                        }
                    } else if req_line.starts_with("POST /mooshie/remote/cancel_download ") {
                        *cancel_srv.lock().unwrap() = true;
                        ("200 OK", r#"{"cancelled":1}"#.to_string())
                    } else {
                        ("404 Not Found", r#"{"error":"not found"}"#.to_string())
                    };

                    let reply = format!(
                        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        status,
                        resp_body.len(),
                        resp_body
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                });
            }
        });

        let config = AppConfig {
            gpu_workers: vec![GpuWorkerConfig {
                gpu_index: 0,
                port: None,
                enabled: true,
                label: Some("Colab L4".into()),
                vram_mode: None,
                remote_url: Some(format!("http://{addr}")),
                on_demand: true,
                auth_token: Some("colab-secret-token-987654321".into()),
                provider: Some("colab".into()),
                idle_shutdown_minutes: Some(15),
            }],
            ..AppConfig::default()
        };
        let state = AppState::new(config);

        let status = get_colab_worker_status_inner(&state, 0).await.unwrap();
        assert_eq!(status.provider, "colab");
        assert_eq!(status.idle_shutdown_minutes, 15);
        assert!(status.drive_mounted);

        let updated = set_colab_idle_timeout_inner(&state, 0, 30).await.unwrap();
        assert_eq!(updated.idle_shutdown_minutes, 30);
        assert_eq!(
            state.gpu_manager.worker(0).unwrap().idle_shutdown_minutes(),
            Some(30)
        );

        let events = StdArc::new(StdMutex::new(Vec::<RemoteDownloadProgress>::new()));
        let ev_copy = StdArc::clone(&events);
        download_model_to_remote_worker(
            &state,
            0,
            "https://huggingface.co/example/test.safetensors",
            "loras",
            "test.safetensors",
            None,
            move |p| ev_copy.lock().unwrap().push(p),
        )
        .await
        .unwrap();
        {
            let recorded = events.lock().unwrap();
            assert!(recorded.iter().any(|p| !p.done && p.downloaded == 512));
            assert!(recorded
                .last()
                .is_some_and(|p| p.done && p.downloaded == 1024));
        }

        cancel_remote_worker_download(&state, 0, "test.safetensors")
            .await
            .unwrap();
        assert!(*cancelled.lock().unwrap());

        stop_colab_worker_inner(&state, 0).await.unwrap();
        assert!(*stopped.lock().unwrap());
        assert_eq!(
            *state.gpu_manager.worker(0).unwrap().status.read().await,
            WorkerStatus::Stopped
        );

        srv.abort();
    }

    #[tokio::test]
    async fn remote_download_returns_clean_error_when_endpoint_is_404() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let _ = read_http_request(&mut sock).await;
                    let reply = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found";
                    let _ = sock.write_all(reply.as_bytes()).await;
                });
            }
        });

        let config = AppConfig {
            gpu_workers: vec![GpuWorkerConfig {
                gpu_index: 0,
                enabled: true,
                remote_url: Some(format!("http://{addr}")),
                on_demand: true,
                ..GpuWorkerConfig::default()
            }],
            ..AppConfig::default()
        };
        let state = AppState::new(config);

        let err = download_model_to_remote_worker(
            &state,
            0,
            "https://huggingface.co/example/test.safetensors",
            "loras",
            "test.safetensors",
            None,
            |_| {},
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(err.contains("does not support remote model downloads"));

        srv.abort();
    }
}
