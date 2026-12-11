//! Local HTTP bridge for the MooshieUI browser extension (Chromium & Firefox).
//!
//! Opt-in and loopback-only (`127.0.0.1`). Every request is authenticated via a
//! per-install bearer token paired from Settings -> Browser Extension, plus
//! strict Host/Origin validation so arbitrary websites cannot reach it.
//!
//! Settings live in `extension_bridge.json` next to `config.json` (same pattern
//! as `mcp.json`) so stale `AppConfig` saves never turn the bridge off or roll
//! its token back.

pub mod routes;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Request, State as AxumState};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_MAX_AGE, AUTHORIZATION, ORIGIN, VARY,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use subtle::ConstantTimeEq;

use crate::state::AppState;

pub const DEFAULT_PORT: u16 = 3220;
const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExtensionBridgeSettings {
    pub enabled: bool,
    pub port: u16,
    pub token: String,
}

impl Default for ExtensionBridgeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_PORT,
            token: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ExtensionBridgeStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub url: String,
    pub token: String,
    pub error: Option<String>,
    pub setups: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct BridgeDownloadStatus {
    pub filename: String,
    pub category: String,
    pub status: String,
    pub downloaded: u64,
    pub total: u64,
    pub error: Option<String>,
    pub updated_ms: u64,
}

struct Running {
    port: u16,
    shutdown: tokio::sync::oneshot::Sender<()>,
}

static SETTINGS: LazyLock<Mutex<ExtensionBridgeSettings>> =
    LazyLock::new(|| Mutex::new(load_settings()));
static RUNNING: LazyLock<tokio::sync::Mutex<Option<Running>>> =
    LazyLock::new(|| tokio::sync::Mutex::new(None));
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);
pub(crate) static DOWNLOADS: LazyLock<Mutex<HashMap<String, BridgeDownloadStatus>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn settings_path() -> Option<PathBuf> {
    crate::config::app_data_dir().map(|d| d.join("extension_bridge.json"))
}

fn new_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn load_settings() -> ExtensionBridgeSettings {
    let mut settings = settings_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<ExtensionBridgeSettings>(&s).ok())
        .unwrap_or_default();
    if settings.port == 0 {
        settings.port = DEFAULT_PORT;
    }
    settings
}

fn save_settings(settings: &ExtensionBridgeSettings) -> Result<(), String> {
    let path = settings_path().ok_or("Cannot find app data directory")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())
}

pub(crate) fn current_settings() -> ExtensionBridgeSettings {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn url_for(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

pub async fn status() -> ExtensionBridgeStatus {
    let settings = current_settings();
    let running = RUNNING.lock().await.as_ref().map(|r| r.port);
    let port = running.unwrap_or(settings.port);
    ExtensionBridgeStatus {
        enabled: settings.enabled,
        running: running.is_some(),
        port,
        url: url_for(port),
        token: settings.token,
        error: if settings.enabled {
            LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone()
        } else {
            None
        },
        setups: crate::mcp::setups::count(),
    }
}

pub async fn set_settings(
    state: Arc<AppState>,
    enabled: bool,
    port: u16,
) -> Result<ExtensionBridgeStatus, String> {
    if port < 1024 {
        return Err("Pick a port from 1024 to 65535.".into());
    }
    {
        let mut settings = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        settings.enabled = enabled;
        settings.port = port;
        if settings.token.is_empty() {
            settings.token = new_token();
        }
        save_settings(&settings)?;
    }
    sync(state).await;
    Ok(status().await)
}

pub async fn regenerate_token() -> Result<ExtensionBridgeStatus, String> {
    {
        let mut settings = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        settings.token = new_token();
        save_settings(&settings)?;
    }
    Ok(status().await)
}

pub async fn sync(state: Arc<AppState>) {
    let settings = current_settings();
    let mut running = RUNNING.lock().await;
    let wanted = settings.enabled.then_some(settings.port);
    if running.as_ref().map(|r| r.port) == wanted {
        return;
    }
    if let Some(old) = running.take() {
        let _ = old.shutdown.send(());
        log::info!("Extension bridge on port {} stopped", old.port);
    }
    *LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let Some(port) = wanted else {
        return;
    };
    if settings.token.is_empty() {
        let mut s = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        s.token = new_token();
        let _ = save_settings(&s);
    }
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(e) => {
            log::warn!("Extension bridge could not listen on 127.0.0.1:{port}: {e}");
            *LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(format!("Port {port} is not available: {e}"));
            return;
        }
    };
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let app = router(state);
    tokio::spawn(async move {
        let served = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
        if let Err(e) = served {
            log::warn!("Extension bridge stopped with an error: {e}");
        }
    });
    log::info!("Extension bridge listening on {}", url_for(port));
    *running = Some(Running { port, shutdown: tx });
}

pub async fn shutdown() {
    let mut running = RUNNING.lock().await;
    if let Some(old) = running.take() {
        let _ = old.shutdown.send(());
    }
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/api/v1/status", get(routes::get_status))
        .route("/api/v1/import/image", post(routes::import_image))
        .route("/api/v1/import/text", post(routes::import_text))
        .route("/api/v1/import/media", post(routes::import_media))
        .route("/api/v1/interrogate", post(routes::interrogate))
        .route("/api/v1/models/check", post(routes::check_models))
        .route("/api/v1/models/download", post(routes::download_model))
        .route("/api/v1/downloads", get(routes::list_downloads))
        .route("/api/v1/gallery/lookup", post(routes::gallery_lookup))
        .route("/api/v1/gallery/reveal", post(routes::gallery_reveal))
        .route("/api/v1/gallery/recent", get(routes::gallery_recent))
        .route(
            "/api/v1/gallery/thumbnail/{filename}",
            get(routes::gallery_thumbnail),
        )
        .route("/api/v1/gallery/file/{filename}", get(routes::gallery_file))
        .route("/api/v1/queue", get(routes::get_queue))
        .route(
            "/api/v1/queue/preview/{prompt_id}",
            get(routes::get_queue_preview),
        )
        .route("/api/v1/queue/cancel", post(routes::cancel_queue))
        .route("/api/v1/setups", get(routes::list_setups))
        .route("/api/v1/generate", post(routes::generate))
        .route("/api/v1/generate/{job_id}", get(routes::get_job))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security_layer,
        ))
        .with_state(state)
}

/// Whether an `Origin` header belongs to a browser extension or local loopback.
pub fn is_allowed_extension_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b.is_ascii_control() || b == b' ') {
        return false;
    }
    for prefix in [
        "chrome-extension://",
        "moz-extension://",
        "safari-web-extension://",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return !rest.is_empty() && !rest.contains('/');
        }
    }
    let Some(rest) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
    else {
        return false;
    };
    if rest.contains('/') || rest.contains('@') {
        return false;
    }
    let host = if let Some(v6) = rest.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        rest.split(':').next().unwrap_or("")
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

fn token_equals(given: &str, expected: &str) -> bool {
    !expected.is_empty() && bool::from(given.as_bytes().ct_eq(expected.as_bytes()))
}

pub fn token_matches(headers: &HeaderMap, expected: &str) -> bool {
    headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|given| token_equals(given.trim(), expected))
}

fn attach_cors_headers(headers: &mut HeaderMap, origin: Option<&str>) {
    headers.insert(VARY, HeaderValue::from_static("Origin"));
    if let Some(orig) = origin {
        if let Ok(val) = HeaderValue::from_str(orig) {
            headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, val);
            headers.insert(
                ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
            );
            headers.insert(
                ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static("Authorization, Content-Type"),
            );
            headers.insert(ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
        }
    }
}

async fn security_layer(
    AxumState(_state): AxumState<Arc<AppState>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let headers = req.headers();
    if !crate::webserver::host_header_is_local(headers) {
        return (StatusCode::FORBIDDEN, "Host not allowed").into_response();
    }

    let allowed_origin = match headers.get(ORIGIN) {
        Some(val) => {
            let Ok(origin_str) = val.to_str() else {
                return (StatusCode::FORBIDDEN, "Origin not allowed").into_response();
            };
            if !is_allowed_extension_origin(origin_str) {
                return (StatusCode::FORBIDDEN, "Origin not allowed").into_response();
            }
            Some(origin_str.trim().to_string())
        }
        None => None,
    };

    if req.method() == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        attach_cors_headers(resp.headers_mut(), allowed_origin.as_deref());
        return resp;
    }

    let settings = current_settings();
    if !token_matches(headers, &settings.token) {
        let mut resp = (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "ok": false,
                "error": "Missing or invalid MooshieUI extension bridge token. Copy it from Settings > Browser Extension."
            })),
        )
            .into_response();
        attach_cors_headers(resp.headers_mut(), allowed_origin.as_deref());
        return resp;
    }

    let mut resp = next.run(req).await;
    attach_cors_headers(resp.headers_mut(), allowed_origin.as_deref());
    resp
}

/// Emit an event to browser SSE subscribers and (on desktop) the Tauri window,
/// optionally bringing the desktop window to the front.
pub(crate) async fn emit_to_frontend(
    state: &Arc<AppState>,
    event: &str,
    payload: Value,
    focus_window: bool,
) {
    let mut sse_payload = payload.clone();
    if let Some(obj) = sse_payload.as_object_mut() {
        obj.insert("_target_user".to_string(), Value::Null);
    }
    state.broadcast(event, sse_payload);
    #[cfg(feature = "desktop")]
    {
        use tauri::Emitter;
        let maybe_app = state.app_handle.lock().await.clone();
        if let Some(app) = maybe_app {
            let _ = app.emit(event, payload);
            if focus_window {
                crate::deep_link::focus_main_window(&app);
            }
        }
    }
    #[cfg(not(feature = "desktop"))]
    let _ = focus_window;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn test_app() -> Router {
        let state = Arc::new(AppState::new(crate::config::AppConfig::default()));
        router(state)
    }

    fn set_test_token(token: &str) {
        let mut s = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        s.token = token.to_string();
    }

    struct RawHttpResponse {
        status: u16,
        headers: HashMap<String, String>,
        body: String,
    }

    async fn send_raw(
        addr: std::net::SocketAddr,
        method: &str,
        path: &str,
        host: &str,
        extra_headers: &[(&str, &str)],
    ) -> RawHttpResponse {
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\nConnection: close\r\n"
        );
        for (k, v) in extra_headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");

        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        let raw = String::from_utf8_lossy(&buf);
        let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap();
        let status = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap();
        let mut headers = HashMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        RawHttpResponse {
            status,
            headers,
            body: body.to_string(),
        }
    }

    #[test]
    fn origin_allowlist_accepts_extensions_and_loopback_and_rejects_web() {
        assert!(is_allowed_extension_origin(
            "chrome-extension://abcdefghijklmnopabcdefghijklmnop"
        ));
        assert!(is_allowed_extension_origin(
            "moz-extension://12345678-1234-1234-1234-1234567890ab"
        ));
        assert!(is_allowed_extension_origin("safari-web-extension://abc123"));
        assert!(is_allowed_extension_origin("http://127.0.0.1:3200"));
        assert!(is_allowed_extension_origin("http://localhost:1420"));
        assert!(is_allowed_extension_origin("http://[::1]:3200"));

        assert!(!is_allowed_extension_origin("https://example.com"));
        assert!(!is_allowed_extension_origin("http://192.168.1.10:3200"));
        assert!(!is_allowed_extension_origin("chrome-extension://"));
        assert!(!is_allowed_extension_origin("chrome-extension://abc/evil"));
        assert!(!is_allowed_extension_origin(""));
    }

    #[tokio::test]
    async fn security_layer_enforces_cors_host_and_bearer_auth() {
        set_test_token("secret-token-123");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let app = test_app();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await;
        });

        // Preflight from a Chrome extension succeeds without token and sets CORS headers.
        let resp = send_raw(
            addr,
            "OPTIONS",
            "/api/v1/status",
            &addr.to_string(),
            &[("Origin", "chrome-extension://abcdef")],
        )
        .await;
        assert_eq!(resp.status, 204);
        assert_eq!(
            resp.headers
                .get("access-control-allow-origin")
                .map(String::as_str),
            Some("chrome-extension://abcdef")
        );

        // Random website origin is rejected with 403.
        let resp = send_raw(
            addr,
            "GET",
            "/api/v1/status",
            &addr.to_string(),
            &[
                ("Origin", "https://evil.example"),
                ("Authorization", "Bearer secret-token-123"),
            ],
        )
        .await;
        assert_eq!(resp.status, 403);

        // Non-local Host header (DNS rebinding) is rejected with 403.
        let resp = send_raw(
            addr,
            "GET",
            "/api/v1/status",
            "evil.example:3220",
            &[("Authorization", "Bearer secret-token-123")],
        )
        .await;
        assert_eq!(resp.status, 403);

        // Missing or wrong bearer token gets 401 with CORS headers preserved.
        let resp = send_raw(
            addr,
            "GET",
            "/api/v1/status",
            &addr.to_string(),
            &[
                ("Origin", "moz-extension://xyz"),
                ("Authorization", "Bearer wrong"),
            ],
        )
        .await;
        assert_eq!(resp.status, 401);
        assert_eq!(
            resp.headers
                .get("access-control-allow-origin")
                .map(String::as_str),
            Some("moz-extension://xyz")
        );

        // Valid token succeeds.
        let resp = send_raw(
            addr,
            "GET",
            "/api/v1/status",
            &addr.to_string(),
            &[
                ("Origin", "chrome-extension://abcdef"),
                ("Authorization", "Bearer secret-token-123"),
            ],
        )
        .await;
        assert_eq!(resp.status, 200);
        let json: Value = serde_json::from_str(&resp.body).unwrap();
        assert_eq!(json["ok"], true);
        assert_eq!(json["app"], "MooshieUI");

        let _ = tx.send(());
        let _ = handle.await;
    }

    #[test]
    fn settings_round_trip_uses_test_data_dir() {
        let orig = ExtensionBridgeSettings {
            enabled: true,
            port: 4220,
            token: "abc123".to_string(),
        };
        save_settings(&orig).unwrap();
        let loaded = load_settings();
        assert_eq!(loaded, orig);
        if let Some(p) = settings_path() {
            let _ = std::fs::remove_file(p);
        }
    }
}
