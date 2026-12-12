//! Local video streaming helpers and Linux desktop loopback HTTP media server.
//!
//! WebKitGTK's GStreamer media pipeline rejects custom URI schemes (`gallery://`)
//! in `<video>` elements before any request reaches the Tauri protocol handler.
//! On Linux desktop, `.mp4` gallery clips are streamed over a per-session,
//! token-gated `127.0.0.1` loopback HTTP server instead. Both that server and
//! browser mode share [`serve_video_file`], which streams unclamped RFC 9110 byte
//! ranges in fixed chunks so seeking works without buffering whole files in RAM.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

/// Information needed by the frontend to reach the loopback video server.
#[cfg(any(feature = "desktop", test))]
#[derive(Debug, Clone, serde::Serialize)]
pub struct LocalVideoServerInfo {
    pub base_url: String,
    pub token: String,
}

fn stream_file_range(file: tokio::fs::File, remaining: u64) -> axum::body::Body {
    use tokio::io::AsyncReadExt;

    const CHUNK_SIZE: usize = 256 * 1024;
    let stream = futures_util::stream::unfold(Some((file, remaining)), |state| async move {
        let (mut file, left) = state?;
        if left == 0 {
            return None;
        }
        let to_read = left.min(CHUNK_SIZE as u64) as usize;
        let mut buf = vec![0u8; to_read];
        match file.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((
                    Ok::<_, std::io::Error>(axum::body::Bytes::from(buf)),
                    Some((file, left - n as u64)),
                ))
            }
            // Ending the stream with the error surfaces a truncated body to the
            // client instead of silently short-reading.
            Err(e) => Some((Err(e), None)),
        }
    });
    axum::body::Body::from_stream(stream)
}

/// Serve an `.mp4` file with streaming single-range support (`200`, `206`, `416`).
pub async fn serve_video_file(
    path: &std::path::Path,
    range: Option<&axum::http::HeaderValue>,
) -> Response {
    use crate::http_range::{parse_streaming, RangeParse};
    use tokio::io::AsyncSeekExt;

    let mut file = match tokio::fs::File::open(path).await {
        Ok(f) => f,
        Err(_) => return (StatusCode::NOT_FOUND, "Video not found").into_response(),
    };
    let len = match file.metadata().await {
        Ok(m) if m.is_file() => m.len(),
        _ => return (StatusCode::NOT_FOUND, "Video not found").into_response(),
    };

    match range
        .and_then(|v| v.to_str().ok())
        .map(|h| parse_streaming(h, len))
    {
        Some(RangeParse::Unsatisfiable) => (
            StatusCode::RANGE_NOT_SATISFIABLE,
            [
                ("content-range", format!("bytes */{len}")),
                ("accept-ranges", "bytes".to_string()),
                ("cache-control", "no-cache".to_string()),
                ("x-content-type-options", "nosniff".to_string()),
            ],
        )
            .into_response(),
        Some(RangeParse::Satisfiable(start, end)) => {
            if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
                return (StatusCode::INTERNAL_SERVER_ERROR, "Seek failed").into_response();
            }
            let range_len = end - start + 1;
            (
                StatusCode::PARTIAL_CONTENT,
                [
                    ("content-type", "video/mp4".to_string()),
                    ("accept-ranges", "bytes".to_string()),
                    ("content-range", format!("bytes {start}-{end}/{len}")),
                    ("content-length", range_len.to_string()),
                    ("cache-control", "no-cache".to_string()),
                    ("x-content-type-options", "nosniff".to_string()),
                ],
                stream_file_range(file, range_len),
            )
                .into_response()
        }
        None | Some(RangeParse::Ignore) => (
            StatusCode::OK,
            [
                ("content-type", "video/mp4".to_string()),
                ("accept-ranges", "bytes".to_string()),
                ("content-length", len.to_string()),
                ("cache-control", "no-cache".to_string()),
                ("x-content-type-options", "nosniff".to_string()),
            ],
            stream_file_range(file, len),
        )
            .into_response(),
    }
}

/// Return connection details for the Linux desktop loopback video server,
/// lazily starting it on the first call. Returns `None` on non-Linux platforms.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn get_local_video_server() -> Result<Option<LocalVideoServerInfo>, crate::error::AppError>
{
    #[cfg(target_os = "linux")]
    {
        let info = ensure_started().await?;
        Ok(Some(info))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(None)
    }
}

/// Gracefully stop the loopback video server on application exit.
#[cfg(feature = "desktop")]
pub async fn shutdown() {
    #[cfg(target_os = "linux")]
    {
        let mut running = RUNNING.lock().await;
        if let Some(old) = running.take() {
            let _ = old.shutdown.send(());
        }
    }
}

#[cfg(any(all(feature = "desktop", target_os = "linux"), test))]
mod loopback {
    use std::path::PathBuf;
    use std::sync::Arc;

    use axum::extract::{Path, State as AxumState};
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::get;
    use axum::Router;
    use subtle::ConstantTimeEq;

    use super::{serve_video_file, LocalVideoServerInfo};
    use crate::commands::api::{is_single_safe_filename, GalleryPathResolveError};
    use crate::error::AppError;

    pub(super) struct Running {
        pub(super) info: LocalVideoServerInfo,
        pub(super) shutdown: tokio::sync::oneshot::Sender<()>,
    }

    pub(super) type PathResolver =
        Arc<dyn Fn(&str) -> Result<PathBuf, GalleryPathResolveError> + Send + Sync>;

    #[derive(Clone)]
    struct ServerState {
        port: u16,
        token: String,
        resolve_path: PathResolver,
    }

    fn new_token() -> String {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    }

    fn token_equals(given: &str, expected: &str) -> bool {
        !expected.is_empty() && bool::from(given.as_bytes().ct_eq(expected.as_bytes()))
    }

    fn extract_query_token(query: &str) -> Option<String> {
        url::form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == "token")
            .map(|(_, v)| v.into_owned())
    }

    fn host_matches_loopback(headers: &HeaderMap, port: u16) -> bool {
        let Some(host) = headers
            .get(axum::http::header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
        else {
            return false;
        };
        host == "127.0.0.1" || host == format!("127.0.0.1:{port}")
    }

    async fn video_handler(
        AxumState(state): AxumState<ServerState>,
        Path(filename): Path<String>,
        headers: HeaderMap,
        req: axum::extract::Request,
    ) -> Response {
        if !host_matches_loopback(&headers, state.port) {
            return (StatusCode::FORBIDDEN, "Invalid host").into_response();
        }
        let query = req.uri().query().unwrap_or("");
        let given = extract_query_token(query).unwrap_or_default();
        if !token_equals(&given, &state.token) {
            return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
        }
        if !is_single_safe_filename(&filename) || !filename.to_ascii_lowercase().ends_with(".mp4") {
            return (StatusCode::BAD_REQUEST, "Invalid video filename").into_response();
        }

        let resolver = Arc::clone(&state.resolve_path);
        let name_for_resolve = filename;
        let resolved = tokio::task::spawn_blocking(move || resolver(&name_for_resolve)).await;
        let file_path = match resolved {
            Ok(Ok(path)) => path,
            Ok(Err(GalleryPathResolveError::InvalidFilename)) => {
                return (StatusCode::BAD_REQUEST, "Invalid video filename").into_response();
            }
            Ok(Err(_)) | Err(_) => {
                return (StatusCode::NOT_FOUND, "Video not found").into_response();
            }
        };

        serve_video_file(&file_path, headers.get(axum::http::header::RANGE)).await
    }

    fn build_router(port: u16, token: String, resolve_path: PathResolver) -> Router {
        Router::new()
            .route("/video/{filename}", get(video_handler))
            .with_state(ServerState {
                port,
                token,
                resolve_path,
            })
    }

    pub(super) async fn start_with_resolver(
        resolve_path: PathResolver,
    ) -> Result<Running, AppError> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| AppError::Other(format!("Failed to bind local video server: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| {
                AppError::Other(format!("Failed to read local video server address: {e}"))
            })?
            .port();
        let token = new_token();
        let app = build_router(port, token.clone(), resolve_path);
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let served = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await;
            if let Err(e) = served {
                log::warn!("Local video server stopped with an error: {e}");
            }
        });
        let base_url = format!("http://127.0.0.1:{port}");
        log::info!("Local video server listening on {base_url}");
        Ok(Running {
            info: LocalVideoServerInfo { base_url, token },
            shutdown: tx,
        })
    }
}

#[cfg(all(feature = "desktop", target_os = "linux"))]
static RUNNING: std::sync::LazyLock<tokio::sync::Mutex<Option<loopback::Running>>> =
    std::sync::LazyLock::new(|| tokio::sync::Mutex::new(None));

#[cfg(all(feature = "desktop", target_os = "linux"))]
async fn ensure_started() -> Result<LocalVideoServerInfo, crate::error::AppError> {
    let mut running = RUNNING.lock().await;
    if let Some(existing) = running.as_ref() {
        return Ok(existing.info.clone());
    }
    let resolver: loopback::PathResolver = std::sync::Arc::new(|filename| {
        let dir = crate::config::gallery_dir()
            .ok_or(crate::commands::api::GalleryPathResolveError::NotFound)?;
        crate::commands::api::resolve_desktop_gallery_path(&dir, filename)
    });
    let started = loopback::start_with_resolver(resolver).await?;
    let info = started.info.clone();
    *running = Some(started);
    Ok(info)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::loopback::{start_with_resolver, PathResolver};
    use crate::commands::api::resolve_gallery_image_path;
    use crate::http_range::OPEN_END_CHUNK;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "mooshie-local-media-{prefix}-{}",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn test_resolver(root: PathBuf) -> PathResolver {
        Arc::new(move |filename| resolve_gallery_image_path(&root, filename))
    }

    fn pattern_bytes(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    #[tokio::test]
    async fn full_get_and_head_requests() {
        let temp = TempDir::new("get-head");
        let payload = pattern_bytes(4096);
        std::fs::write(temp.0.join("clip.mp4"), &payload).unwrap();

        let running = start_with_resolver(test_resolver(temp.0.clone()))
            .await
            .unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!(
            "{}/video/clip.mp4?token={}",
            running.info.base_url, running.info.token
        );

        let get_resp = client.get(&url).send().await.unwrap();
        assert_eq!(get_resp.status(), 200);
        assert_eq!(get_resp.headers()["content-type"], "video/mp4");
        assert_eq!(get_resp.headers()["accept-ranges"], "bytes");
        assert_eq!(get_resp.headers()["content-length"], "4096");
        assert_eq!(get_resp.headers()["x-content-type-options"], "nosniff");
        assert_eq!(get_resp.bytes().await.unwrap().as_ref(), payload.as_slice());

        let head_resp = client.head(&url).send().await.unwrap();
        assert_eq!(head_resp.status(), 200);
        assert_eq!(head_resp.headers()["accept-ranges"], "bytes");
        assert_eq!(head_resp.headers()["content-length"], "4096");
        assert!(head_resp.bytes().await.unwrap().is_empty());

        let _ = running.shutdown.send(());
    }

    #[tokio::test]
    async fn single_range_and_open_ended_range_beyond_8mb_not_clamped() {
        let temp = TempDir::new("range-9mb");
        let len = OPEN_END_CHUNK as usize + 1_048_576;
        let payload = pattern_bytes(len);
        std::fs::write(temp.0.join("large.mp4"), &payload).unwrap();

        let running = start_with_resolver(test_resolver(temp.0.clone()))
            .await
            .unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!(
            "{}/video/large.mp4?token={}",
            running.info.base_url, running.info.token
        );

        let small = client
            .get(&url)
            .header("Range", "bytes=0-9")
            .send()
            .await
            .unwrap();
        assert_eq!(small.status(), 206);
        assert_eq!(small.headers()["content-range"], format!("bytes 0-9/{len}"));
        assert_eq!(small.headers()["content-length"], "10");
        assert_eq!(small.bytes().await.unwrap().as_ref(), &payload[0..10]);

        let open = client
            .get(&url)
            .header("Range", "bytes=1024-")
            .send()
            .await
            .unwrap();
        assert_eq!(open.status(), 206);
        assert_eq!(
            open.headers()["content-range"],
            format!("bytes 1024-{}/{len}", len - 1)
        );
        assert_eq!(open.headers()["content-length"], (len - 1024).to_string());
        let open_bytes = open.bytes().await.unwrap();
        assert_eq!(open_bytes.len(), len - 1024);
        assert_eq!(open_bytes.as_ref(), &payload[1024..]);

        let _ = running.shutdown.send(());
    }

    #[tokio::test]
    async fn unsatisfiable_range_returns_416() {
        let temp = TempDir::new("range-416");
        let payload = pattern_bytes(512);
        std::fs::write(temp.0.join("short.mp4"), &payload).unwrap();

        let running = start_with_resolver(test_resolver(temp.0.clone()))
            .await
            .unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!(
            "{}/video/short.mp4?token={}",
            running.info.base_url, running.info.token
        );

        let resp = client
            .get(&url)
            .header("Range", "bytes=9999999-")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 416);
        assert_eq!(resp.headers()["content-range"], "bytes */512");

        let _ = running.shutdown.send(());
    }

    #[tokio::test]
    async fn auth_and_host_and_filename_guards() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let temp = TempDir::new("guards");
        let clip_bytes = pattern_bytes(128);
        std::fs::write(temp.0.join("my clip (1).mp4"), &clip_bytes).unwrap();
        std::fs::write(temp.0.join("photo.png"), b"png").unwrap();

        let running = start_with_resolver(test_resolver(temp.0.clone()))
            .await
            .unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = &running.info.base_url;
        let token = &running.info.token;

        // Missing token -> 401
        let no_token = client
            .get(format!("{base}/video/my%20clip%20(1).mp4"))
            .send()
            .await
            .unwrap();
        assert_eq!(no_token.status(), 401);

        // Wrong token -> 401
        let wrong_token = client
            .get(format!("{base}/video/my%20clip%20(1).mp4?token=wrong"))
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_token.status(), 401);

        // Non-.mp4 -> 400
        let non_mp4 = client
            .get(format!("{base}/video/photo.png?token={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(non_mp4.status(), 400);

        // Traversal -> 400
        let traversal = client
            .get(format!("{base}/video/..%2Fsecret.mp4?token={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(traversal.status(), 400);

        // Percent-encoded filename with spaces -> 200
        let spaced = client
            .get(format!("{base}/video/my%20clip%20(1).mp4?token={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(spaced.status(), 200);
        assert_eq!(
            spaced.bytes().await.unwrap().as_ref(),
            clip_bytes.as_slice()
        );

        // Missing .mp4 -> 404
        let missing = client
            .get(format!("{base}/video/missing.mp4?token={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), 404);

        // Wrong Host header -> 403
        let addr = base.strip_prefix("http://").unwrap();
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let raw_req = format!(
            "GET /video/my%20clip%20(1).mp4?token={token} HTTP/1.1\r\nHost: evil.example:1234\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(raw_req.as_bytes()).await.unwrap();
        let mut raw_resp = String::new();
        stream.read_to_string(&mut raw_resp).await.unwrap();
        assert!(
            raw_resp.starts_with("HTTP/1.1 403"),
            "Expected 403 response, got: {raw_resp}"
        );

        let _ = running.shutdown.send(());
    }
}
