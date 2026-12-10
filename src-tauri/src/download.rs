//! Resumable HTTP downloads with HTTP Range / If-Range support and transient
//! retry backoff.

use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::AppError;

/// Maximum time to wait for the next body chunk before treating a transfer as stalled.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum time to wait for response headers on a download request.
pub const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum consecutive failed attempts (with zero new bytes received) before failing.
pub const MAX_TRANSIENT_RETRIES: usize = 6;

const RETRY_BACKOFF_SECS: [u64; 6] = [2, 4, 8, 15, 30, 30];
const PROGRESS_EMIT_INTERVAL_BYTES: u64 = 256 * 1024;
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Parameters passed to the caller's request builder when resuming from an
/// existing `.part` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeRequest {
    pub offset: u64,
    pub if_range: Option<String>,
}

impl ResumeRequest {
    /// Attach `Range` (and `If-Range` when available) to an outgoing request.
    pub fn apply_to_builder(
        &self,
        mut builder: reqwest::RequestBuilder,
    ) -> reqwest::RequestBuilder {
        builder = builder.header(reqwest::header::RANGE, format!("bytes={}-", self.offset));
        if let Some(ref ir) = self.if_range {
            builder = builder.header(reqwest::header::IF_RANGE, ir);
        }
        builder
    }
}

/// Completed partial-file transfer details returned by [`download_resumable`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumedDownload {
    pub downloaded: u64,
    pub expected_len: Option<u64>,
}

/// How to treat the response to a GET that may have carried `Range: bytes={resume_from}-`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeCheck {
    /// The server sent the exact missing tail: append it to the `.part` file.
    Append,
    /// Fresh transfer (nothing to resume, or the server ignored Range / If-Range
    /// and sent the whole file): truncate and write from offset 0.
    Restart,
    /// The `.part` cannot be trusted (416, or a 206 for a different offset):
    /// discard it and request the whole file again.
    Discard,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PartMeta {
    url_key: String,
    #[serde(default)]
    if_range: Option<String>,
}

/// Sidecar metadata path for a `.part` download file.
pub fn part_meta_path(part: &Path) -> PathBuf {
    let mut name = part.file_name().unwrap_or_default().to_os_string();
    name.push(".meta");
    part.with_file_name(name)
}

/// Remove both `<dest>.part` and its `<dest>.part.meta` sidecar if present.
pub fn cleanup_partial_download(part: &Path) {
    let _ = std::fs::remove_file(part);
    let _ = std::fs::remove_file(part_meta_path(part));
}

/// Start offset of a `Content-Range: bytes <start>-<end>/<total>` header.
pub fn content_range_start(value: &str) -> Option<u64> {
    let range = value.trim().strip_prefix("bytes ")?;
    let (span, _total) = range.split_once('/')?;
    let (start, _end) = span.split_once('-')?;
    start.trim().parse().ok()
}

/// Total entity length of a `Content-Range: bytes <start>-<end>/<total>` header
/// when `<total>` is numeric (returns `None` for `*`).
pub fn content_range_total(value: &str) -> Option<u64> {
    let range = value.trim().strip_prefix("bytes ")?;
    let (_span, total) = range.split_once('/')?;
    let total = total.trim();
    if total == "*" {
        return None;
    }
    total.parse().ok()
}

/// Decide whether a server response can append to an existing `.part` file.
pub fn check_resume(status: u16, resume_from: u64, content_range: Option<&str>) -> ResumeCheck {
    if resume_from == 0 {
        return ResumeCheck::Restart;
    }
    match status {
        206 if content_range.and_then(content_range_start) == Some(resume_from) => {
            ResumeCheck::Append
        }
        206 | 416 => ResumeCheck::Discard,
        _ => ResumeCheck::Restart,
    }
}

fn header_str(resp: &reqwest::Response, name: reqwest::header::HeaderName) -> Option<String> {
    resp.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Extract a valid `If-Range` validator from response headers.
/// RFC 9110 forbids weak ETags (`W/"..."`) in `If-Range`, so fall back to `Last-Modified`.
fn extract_if_range(resp: &reqwest::Response) -> Option<String> {
    if let Some(etag) = header_str(resp, reqwest::header::ETAG) {
        if !etag.starts_with("W/") && !etag.starts_with("w/") {
            return Some(etag);
        }
    }
    header_str(resp, reqwest::header::LAST_MODIFIED)
}

fn load_part_meta(part: &Path) -> Option<PartMeta> {
    let bytes = std::fs::read(part_meta_path(part)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_part_meta(part: &Path, meta: &PartMeta) {
    if let Ok(bytes) = serde_json::to_vec(meta) {
        let _ = std::fs::write(part_meta_path(part), bytes);
    }
}

fn backoff_for_attempt(attempt: usize) -> Duration {
    let secs = RETRY_BACKOFF_SECS
        .get(attempt)
        .copied()
        .unwrap_or(*RETRY_BACKOFF_SECS.last().unwrap_or(&30));
    Duration::from_secs(secs)
}

fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500..=599)
}

async fn sleep_with_cancel<FCancel>(
    duration: Duration,
    label: &str,
    part: &Path,
    is_cancelled: &mut FCancel,
) -> Result<(), AppError>
where
    FCancel: FnMut() -> bool,
{
    let deadline = tokio::time::Instant::now() + duration;
    loop {
        if is_cancelled() {
            cleanup_partial_download(part);
            return Err(AppError::Other(format!("Download cancelled: {label}")));
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Ok(());
        }
        tokio::time::sleep((deadline - now).min(CANCEL_POLL_INTERVAL)).await;
    }
}

/// Stream a remote file into `part` with automatic HTTP `Range` / `If-Range`
/// resume and transient retry backoff.
///
/// Partial progress in `part` is preserved on transient stalls, drops, or retry
/// exhaustion so a subsequent attempt can pick up where it stopped. `part` and
/// its sidecar metadata are removed only on user cancellation, a local write
/// error, or when the server signals the existing range cannot be resumed
/// (`416` / mismatched `206`, which triggers an immediate fresh restart).
#[allow(clippy::too_many_arguments)]
pub async fn download_resumable<FReq, Fut, FVal, FProg, FCancel>(
    part: &Path,
    url_key: &str,
    label: &str,
    stall_timeout: Duration,
    response_timeout: Duration,
    max_retries: usize,
    mut send_request: FReq,
    mut validate_response: FVal,
    mut on_progress: FProg,
    mut is_cancelled: FCancel,
) -> Result<ResumedDownload, AppError>
where
    FReq: FnMut(Option<ResumeRequest>) -> Fut,
    Fut: Future<Output = Result<reqwest::Response, AppError>>,
    FVal: FnMut(&reqwest::Response) -> Result<(), AppError>,
    FProg: FnMut(u64, u64),
    FCancel: FnMut() -> bool,
{
    if let Some(parent) = part.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let mut resume_from = std::fs::metadata(part)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .unwrap_or(0);
    let mut if_range: Option<String> = None;

    if resume_from > 0 {
        if let Some(meta) = load_part_meta(part) {
            if meta.url_key == url_key {
                if_range = meta.if_range;
            } else {
                log::info!("Discarding partial download for '{label}' because source URL changed");
                cleanup_partial_download(part);
                resume_from = 0;
            }
        }
    } else {
        let _ = std::fs::remove_file(part_meta_path(part));
    }

    let mut consecutive_failures: usize = 0;
    let mut discarded_once = false;

    loop {
        if is_cancelled() {
            cleanup_partial_download(part);
            return Err(AppError::Other(format!("Download cancelled: {label}")));
        }

        let range_req = (resume_from > 0).then(|| ResumeRequest {
            offset: resume_from,
            if_range: if_range.clone(),
        });

        let resp = match tokio::time::timeout(response_timeout, send_request(range_req)).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                // Only retry transport/HTTP errors; fatal setup errors (e.g. invalid URL) fail at once.
                if matches!(e, AppError::HttpError(_)) && consecutive_failures < max_retries {
                    let wait = backoff_for_attempt(consecutive_failures);
                    consecutive_failures += 1;
                    log::warn!(
                        "Download request failed for '{label}' (attempt {consecutive_failures}/{max_retries}): {e}; retrying in {}s",
                        wait.as_secs()
                    );
                    sleep_with_cancel(wait, label, part, &mut is_cancelled).await?;
                    continue;
                }
                return Err(e);
            }
            Err(_) => {
                if consecutive_failures < max_retries {
                    let wait = backoff_for_attempt(consecutive_failures);
                    consecutive_failures += 1;
                    log::warn!(
                        "Download request timed out for '{label}' after {}s (attempt {consecutive_failures}/{max_retries}); retrying in {}s",
                        response_timeout.as_secs(),
                        wait.as_secs()
                    );
                    sleep_with_cancel(wait, label, part, &mut is_cancelled).await?;
                    continue;
                }
                let hint = if resume_from > 0 {
                    format!(" ({resume_from} bytes saved; retry to resume)")
                } else {
                    String::new()
                };
                return Err(AppError::Other(format!(
                    "Download of '{label}' timed out: no response within {} seconds{hint}",
                    response_timeout.as_secs()
                )));
            }
        };

        let status = resp.status();
        let content_range = header_str(&resp, reqwest::header::CONTENT_RANGE);
        let resume_check = check_resume(status.as_u16(), resume_from, content_range.as_deref());

        if resume_check == ResumeCheck::Discard && !discarded_once {
            log::warn!(
                "Discarding unusable partial download of '{label}' (HTTP {} after {resume_from} bytes); restarting from 0",
                status
            );
            cleanup_partial_download(part);
            resume_from = 0;
            if_range = None;
            discarded_once = true;
            continue;
        }

        if !status.is_success() {
            if is_retryable_status(status.as_u16()) && consecutive_failures < max_retries {
                let wait = backoff_for_attempt(consecutive_failures);
                consecutive_failures += 1;
                log::warn!(
                    "Download of '{label}' returned HTTP {status} (attempt {consecutive_failures}/{max_retries}); retrying in {}s",
                    wait.as_secs()
                );
                sleep_with_cancel(wait, label, part, &mut is_cancelled).await?;
                continue;
            }
            validate_response(&resp)?;
            return Err(AppError::Other(format!(
                "Failed to download '{label}': HTTP {status}"
            )));
        }

        validate_response(&resp)?;

        let resuming = matches!(resume_check, ResumeCheck::Append);
        let mut downloaded: u64 = if resuming { resume_from } else { 0 };
        let expected_total: Option<u64> = if resuming {
            content_range
                .as_deref()
                .and_then(content_range_total)
                .or_else(|| resp.content_length().map(|rem| resume_from + rem))
        } else {
            resp.content_length()
        };
        let total = expected_total.unwrap_or(0);

        if let Some(new_if_range) = extract_if_range(&resp) {
            if_range = Some(new_if_range);
        } else if !resuming {
            if_range = None;
        }
        save_part_meta(
            part,
            &PartMeta {
                url_key: url_key.to_string(),
                if_range: if_range.clone(),
            },
        );

        let mut file = if resuming {
            std::fs::OpenOptions::new().append(true).open(part)?
        } else {
            std::fs::File::create(part)?
        };

        on_progress(downloaded, total);
        let mut last_emit = downloaded;
        let mut resp = resp;

        enum StreamOutcome {
            Eof,
            RetryableFailure(String),
        }

        let outcome = loop {
            match tokio::time::timeout(stall_timeout, resp.chunk()).await {
                Ok(Ok(Some(chunk))) => {
                    if is_cancelled() {
                        drop(file);
                        cleanup_partial_download(part);
                        return Err(AppError::Other(format!("Download cancelled: {label}")));
                    }
                    if let Err(e) = file.write_all(&chunk) {
                        drop(file);
                        cleanup_partial_download(part);
                        return Err(e.into());
                    }
                    if !chunk.is_empty() {
                        consecutive_failures = 0;
                        downloaded += chunk.len() as u64;
                    }
                    if downloaded.saturating_sub(last_emit) >= PROGRESS_EMIT_INTERVAL_BYTES
                        || (total > 0 && downloaded == total)
                    {
                        last_emit = downloaded;
                        on_progress(downloaded, total);
                    }
                }
                Ok(Ok(None)) => break StreamOutcome::Eof,
                Ok(Err(e)) => {
                    break StreamOutcome::RetryableFailure(format!(
                        "Download read error for '{label}': {}",
                        e.without_url()
                    ));
                }
                Err(_) => {
                    break StreamOutcome::RetryableFailure(format!(
                        "Download stalled for '{label}': no data received for {} seconds",
                        stall_timeout.as_secs()
                    ));
                }
            }
        };

        if let Err(e) = file.flush() {
            drop(file);
            cleanup_partial_download(part);
            return Err(e.into());
        }
        drop(file);

        let failure_msg = match outcome {
            StreamOutcome::Eof => {
                if expected_total.is_some_and(|exp| downloaded < exp) {
                    let exp = expected_total.unwrap_or(0);
                    format!(
                        "Download ended early for '{label}': received {downloaded} of {exp} bytes"
                    )
                } else {
                    if downloaded != last_emit {
                        on_progress(downloaded, total);
                    }
                    let _ = std::fs::remove_file(part_meta_path(part));
                    return Ok(ResumedDownload {
                        downloaded,
                        expected_len: expected_total,
                    });
                }
            }
            StreamOutcome::RetryableFailure(msg) => msg,
        };

        resume_from = std::fs::metadata(part)
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .unwrap_or(0);

        if consecutive_failures < max_retries {
            let wait = backoff_for_attempt(consecutive_failures);
            consecutive_failures += 1;
            log::warn!(
                "{failure_msg} ({resume_from} bytes saved, attempt {consecutive_failures}/{max_retries}); resuming in {}s",
                wait.as_secs()
            );
            sleep_with_cancel(wait, label, part, &mut is_cancelled).await?;
            continue;
        }

        let hint = if resume_from > 0 {
            format!(" ({resume_from} bytes saved; retry to resume)")
        } else {
            String::new()
        };
        return Err(AppError::Other(format!("{failure_msg}{hint}")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-download-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn read_http_request(stream: &mut tokio::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 1024];
        loop {
            let n = stream.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    fn parse_header(req: &str, header_name: &str) -> Option<String> {
        let needle = format!("{}:", header_name.to_ascii_lowercase());
        req.lines().find_map(|line| {
            let lower = line.to_ascii_lowercase();
            if lower.starts_with(&needle) {
                Some(line.split_once(':')?.1.trim().to_string())
            } else {
                None
            }
        })
    }

    #[test]
    fn content_range_parsers_handle_valid_and_wildcard_headers() {
        assert_eq!(content_range_start("bytes 100-199/200"), Some(100));
        assert_eq!(content_range_total("bytes 100-199/200"), Some(200));
        assert_eq!(content_range_start("bytes 0-9/*"), Some(0));
        assert_eq!(content_range_total("bytes 0-9/*"), None);
        assert_eq!(content_range_start("bytes */200"), None);
        assert_eq!(content_range_total("bytes */200"), Some(200));
        assert_eq!(content_range_total("bytes */*"), None);
    }

    #[tokio::test]
    async fn resumes_after_mid_stream_drop_and_matches_full_payload() {
        let dir = scratch_dir("mid-stream-drop");
        let part = dir.join("model.bin.part");
        let payload: Vec<u8> = (0..1024).map(|i| (i % 251) as u8).collect();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server_payload = payload.clone();
        let req_count = Arc::new(AtomicUsize::new(0));
        let server_reqs = req_count.clone();
        let server = tokio::spawn(async move {
            // Request 1: send 200 OK with Content-Length 1024, write only 300 bytes, drop socket.
            let (mut s1, _) = listener.accept().await.unwrap();
            let r1 = read_http_request(&mut s1).await;
            assert!(parse_header(&r1, "Range").is_none());
            server_reqs.fetch_add(1, Ordering::SeqCst);
            let hdr1 = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
                server_payload.len()
            );
            s1.write_all(hdr1.as_bytes()).await.unwrap();
            s1.write_all(&server_payload[..300]).await.unwrap();
            drop(s1);

            // Request 2: expect Range: bytes=300- and If-Range: "v1", return 206 with tail.
            let (mut s2, _) = listener.accept().await.unwrap();
            let r2 = read_http_request(&mut s2).await;
            assert_eq!(parse_header(&r2, "Range").as_deref(), Some("bytes=300-"));
            assert_eq!(parse_header(&r2, "If-Range").as_deref(), Some("\"v1\""));
            server_reqs.fetch_add(1, Ordering::SeqCst);
            let tail = &server_payload[300..];
            let hdr2 = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 300-{}/{}\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
                server_payload.len() - 1,
                server_payload.len(),
                tail.len()
            );
            s2.write_all(hdr2.as_bytes()).await.unwrap();
            s2.write_all(tail).await.unwrap();
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("http://{addr}/model.bin");
        let res = download_resumable(
            &part,
            &url,
            "model.bin",
            Duration::from_secs(5),
            Duration::from_secs(5),
            3,
            |resume| {
                let client = client.clone();
                let url = url.clone();
                async move {
                    let mut req = client.get(&url);
                    if let Some(r) = resume {
                        req = req.header(reqwest::header::RANGE, format!("bytes={}-", r.offset));
                        if let Some(ir) = r.if_range {
                            req = req.header(reqwest::header::IF_RANGE, ir);
                        }
                    }
                    req.send().await.map_err(AppError::from)
                }
            },
            |_| Ok(()),
            |_, _| {},
            || false,
        )
        .await
        .unwrap();

        server.await.unwrap();
        assert_eq!(req_count.load(Ordering::SeqCst), 2);
        assert_eq!(res.downloaded, payload.len() as u64);
        assert_eq!(res.expected_len, Some(payload.len() as u64));
        assert_eq!(std::fs::read(&part).unwrap(), payload);
        assert!(!part_meta_path(&part).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn preserves_part_on_stall_exhaustion_then_resumes_on_next_call() {
        let dir = scratch_dir("stall-resume");
        let part = dir.join("big.gguf.part");
        let payload: Vec<u8> = (0..512).map(|i| (i * 7 % 256) as u8).collect();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let p1 = payload.clone();
        let server = tokio::spawn(async move {
            // First download call (max_retries = 0): send 200 bytes then stall past 120ms timeout.
            let (mut s1, _) = listener.accept().await.unwrap();
            let _ = read_http_request(&mut s1).await;
            let hdr1 = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"big1\"\r\nConnection: close\r\n\r\n",
                p1.len()
            );
            s1.write_all(hdr1.as_bytes()).await.unwrap();
            s1.write_all(&p1[..200]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(s1);

            // Second download call: expects Range: bytes=200- and delivers remaining bytes.
            let (mut s2, _) = listener.accept().await.unwrap();
            let r2 = read_http_request(&mut s2).await;
            assert_eq!(parse_header(&r2, "Range").as_deref(), Some("bytes=200-"));
            let tail = &p1[200..];
            let hdr2 = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 200-{}/{}\r\nContent-Length: {}\r\nETag: \"big1\"\r\nConnection: close\r\n\r\n",
                p1.len() - 1,
                p1.len(),
                tail.len()
            );
            s2.write_all(hdr2.as_bytes()).await.unwrap();
            s2.write_all(tail).await.unwrap();
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("http://{addr}/big.gguf");

        let err = download_resumable(
            &part,
            &url,
            "big.gguf",
            Duration::from_millis(120),
            Duration::from_secs(5),
            0,
            |resume| {
                let client = client.clone();
                let url = url.clone();
                async move {
                    let mut req = client.get(&url);
                    if let Some(r) = resume {
                        req = req.header(reqwest::header::RANGE, format!("bytes={}-", r.offset));
                    }
                    req.send().await.map_err(AppError::from)
                }
            },
            |_| Ok(()),
            |_, _| {},
            || false,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("200 bytes saved"));
        assert!(
            part.exists(),
            ".part must stay on disk for cross-attempt resume"
        );
        assert!(part_meta_path(&part).exists());

        let res = download_resumable(
            &part,
            &url,
            "big.gguf",
            Duration::from_secs(5),
            Duration::from_secs(5),
            1,
            |resume| {
                let client = client.clone();
                let url = url.clone();
                async move {
                    let mut req = client.get(&url);
                    if let Some(r) = resume {
                        req = req.header(reqwest::header::RANGE, format!("bytes={}-", r.offset));
                        if let Some(ir) = r.if_range {
                            req = req.header(reqwest::header::IF_RANGE, ir);
                        }
                    }
                    req.send().await.map_err(AppError::from)
                }
            },
            |_| Ok(()),
            |_, _| {},
            || false,
        )
        .await
        .unwrap();

        server.await.unwrap();
        assert_eq!(res.downloaded, payload.len() as u64);
        assert_eq!(std::fs::read(&part).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn restarts_cleanly_on_200_ignore_range_416_and_changed_etag() {
        let dir = scratch_dir("restarts");
        let client = reqwest::Client::builder().no_proxy().build().unwrap();

        // Case 1: 200 OK ignores Range (or If-Range ETag changed) -> truncates old partial.
        {
            let part = dir.join("case200.bin.part");
            std::fs::write(&part, b"stale-prefix").unwrap();
            save_part_meta(
                &part,
                &PartMeta {
                    url_key: "http://example.invalid/case200".into(),
                    if_range: Some("\"old-etag\"".into()),
                },
            );
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut s, _) = listener.accept().await.unwrap();
                let req = read_http_request(&mut s).await;
                assert_eq!(parse_header(&req, "Range").as_deref(), Some("bytes=12-"));
                assert_eq!(
                    parse_header(&req, "If-Range").as_deref(),
                    Some("\"old-etag\"")
                );
                let body = b"fresh-full-body";
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"new-etag\"\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                s.write_all(hdr.as_bytes()).await.unwrap();
                s.write_all(body).await.unwrap();
            });
            let url = format!("http://{addr}/case200");
            // Align sidecar url_key to the live test URL so If-Range is sent.
            save_part_meta(
                &part,
                &PartMeta {
                    url_key: url.clone(),
                    if_range: Some("\"old-etag\"".into()),
                },
            );
            let res = download_resumable(
                &part,
                &url,
                "case200",
                Duration::from_secs(5),
                Duration::from_secs(5),
                1,
                |resume| {
                    let client = client.clone();
                    let url = url.clone();
                    async move {
                        let mut req = client.get(&url);
                        if let Some(r) = resume {
                            req =
                                req.header(reqwest::header::RANGE, format!("bytes={}-", r.offset));
                            if let Some(ir) = r.if_range {
                                req = req.header(reqwest::header::IF_RANGE, ir);
                            }
                        }
                        req.send().await.map_err(AppError::from)
                    }
                },
                |_| Ok(()),
                |_, _| {},
                || false,
            )
            .await
            .unwrap();
            server.await.unwrap();
            assert_eq!(res.downloaded, 15);
            assert_eq!(std::fs::read(&part).unwrap(), b"fresh-full-body");
        }

        // Case 2: 416 Range Not Satisfiable discards stale .part and requests from 0.
        {
            let part = dir.join("case416.bin.part");
            std::fs::write(&part, b"too-long-stale-bytes").unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut s1, _) = listener.accept().await.unwrap();
                let r1 = read_http_request(&mut s1).await;
                assert!(parse_header(&r1, "Range").is_some());
                s1.write_all(
                    b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */5\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();

                let (mut s2, _) = listener.accept().await.unwrap();
                let r2 = read_http_request(&mut s2).await;
                assert!(parse_header(&r2, "Range").is_none());
                s2.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nexact",
                )
                .await
                .unwrap();
            });
            let url = format!("http://{addr}/case416");
            let res = download_resumable(
                &part,
                &url,
                "case416",
                Duration::from_secs(5),
                Duration::from_secs(5),
                1,
                |resume| {
                    let client = client.clone();
                    let url = url.clone();
                    async move {
                        let mut req = client.get(&url);
                        if let Some(r) = resume {
                            req =
                                req.header(reqwest::header::RANGE, format!("bytes={}-", r.offset));
                        }
                        req.send().await.map_err(AppError::from)
                    }
                },
                |_| Ok(()),
                |_, _| {},
                || false,
            )
            .await
            .unwrap();
            server.await.unwrap();
            assert_eq!(res.downloaded, 5);
            assert_eq!(std::fs::read(&part).unwrap(), b"exact");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn user_cancel_deletes_partial_and_sidecar() {
        let dir = scratch_dir("cancel");
        let part = dir.join("cancel.bin.part");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_flag = cancelled.clone();

        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let _ = read_http_request(&mut s).await;
            s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nETag: \"c1\"\r\nConnection: close\r\n\r\nhello",
            )
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            cancel_flag.store(true, Ordering::SeqCst);
            s.write_all(b"world").await.ok();
            tokio::time::sleep(Duration::from_millis(200)).await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("http://{addr}/cancel");
        let err = download_resumable(
            &part,
            &url,
            "cancel.bin",
            Duration::from_secs(5),
            Duration::from_secs(5),
            1,
            |_| {
                let client = client.clone();
                let url = url.clone();
                async move { client.get(&url).send().await.map_err(AppError::from) }
            },
            |_| Ok(()),
            |_, _| {},
            || cancelled.load(Ordering::SeqCst),
        )
        .await
        .unwrap_err();

        server.await.unwrap();
        assert!(err.to_string().contains("cancelled"));
        assert!(!part.exists());
        assert!(!part_meta_path(&part).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
