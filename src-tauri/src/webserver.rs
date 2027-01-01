//! Embedded HTTP server for browser mode.
//!
//! Serves the Svelte frontend as static files, proxies IPC commands as REST
//! endpoints, streams events via SSE, and handles heartbeat keep-alive.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::{future::Future, pin::Pin};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State as AxumState};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use serde::Deserialize;

use crate::auth::AuthState;
use crate::commands;
use crate::commands::api::is_single_safe_filename;
use crate::config;
use crate::state::AppState;

/// Frontend assets embedded at compile time from `../dist/`. Used as a
/// fallback when the on-disk dist directory isn't found (e.g. installed
/// production builds where the dist folder isn't unpacked next to the exe).
/// In dev builds rust-embed reads from disk at runtime, so `npm run dev`
/// output is picked up without rebuilding the Rust binary.
#[derive(rust_embed::Embed)]
#[folder = "$CARGO_MANIFEST_DIR/../dist/"]
struct FrontendAssets;

/// Shared state for axum handlers.
pub struct WebState {
    pub app: Arc<AppState>,
    pub auth: Arc<AuthState>,
    pub lan_enabled: bool,
    /// Set only for requests the desktop window makes in-process (see
    /// [`desktop_lan_admin`]). The window is the machine owner, so it gets the
    /// admin rights a trusted localhost browser has, without HTTP headers.
    pub desktop_owner: bool,
}

pub type SharedState = Arc<WebState>;

type BackgroundTask = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;
const TEMP_EVENT_CACHE_TTL: Duration = Duration::from_secs(10 * 60);

#[cfg(feature = "desktop")]
fn spawn_background(task: BackgroundTask) {
    tauri::async_runtime::spawn(task);
}

#[cfg(not(feature = "desktop"))]
fn spawn_background(task: BackgroundTask) {
    tokio::spawn(task);
}

fn schedule_temp_event_cache_cleanup(state: Arc<AppState>, prompt_ids: Vec<String>) {
    if prompt_ids.is_empty() {
        return;
    }

    spawn_background(Box::pin(async move {
        tokio::time::sleep(TEMP_EVENT_CACHE_TTL).await;
        let mut outputs = state.output_image_cache.write().unwrap();
        let mut previews = state.last_preview_by_prompt.write().unwrap();
        for prompt_id in prompt_ids {
            outputs.remove(&prompt_id);
            previews.remove(&prompt_id);
        }
    }));
}

// ---------------------------------------------------------------------------
// Auth helpers — role-based access for LAN vs localhost
// ---------------------------------------------------------------------------

/// User role derived from auth context.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UserRole {
    /// Full access — localhost or the machine owner.
    Admin,
    /// Moderator — full settings access except mode switching, LAN config, and filesystem paths.
    Moderator,
    /// Authenticated LAN user — can generate, browse gallery, but not change settings.
    User,
    /// Not authenticated.
    Anonymous,
}

/// Check if a socket address is localhost.
fn is_localhost(addr: &SocketAddr) -> bool {
    let ip = addr.ip();
    ip.is_loopback()
}

/// Strip the port from a `Host` header value, keeping IPv6 literals intact.
fn host_without_port(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

/// Whether the `Host` header names this machine by a name no website can
/// point at it: `localhost`, a `*.localhost` name, or an IP literal. DNS
/// rebinding needs an attacker-controlled domain name, so it never passes.
/// A missing header (non-browser clients) is accepted.
pub(crate) fn host_header_is_local(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(axum::http::header::HOST) else {
        return true;
    };
    let Ok(host) = host.to_str() else {
        return false;
    };
    let name = host_without_port(host.trim()).to_ascii_lowercase();
    name == "localhost" || name.ends_with(".localhost") || name.parse::<std::net::IpAddr>().is_ok()
}

/// Whether a browser request came from a page served by this server. Browsers
/// send `Origin` on every cross-origin request and on all POSTs, and
/// `Sec-Fetch-Site` on every request, so a cross-site page cannot pass this.
/// Requests without either header (curl, scripts) are accepted.
fn request_is_same_origin(headers: &HeaderMap) -> bool {
    if headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("cross-site"))
    {
        return false;
    }
    let Some(origin) = headers.get(axum::http::header::ORIGIN) else {
        return true;
    };
    let Some(host) = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    origin
        .to_str()
        .ok()
        .and_then(|o| {
            o.strip_prefix("http://")
                .or_else(|| o.strip_prefix("https://"))
        })
        .is_some_and(|authority| authority.eq_ignore_ascii_case(host.trim()))
}

/// Headers a reverse proxy or tunnel adds to say who the real client is.
/// Browsers never send them, so their presence means the request was relayed.
const FORWARDING_HEADERS: &[&str] = &[
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-real-ip",
    "cf-connecting-ip",
    "true-client-ip",
];

/// Whether a proxy relayed this request on behalf of another client.
fn request_was_forwarded(headers: &HeaderMap) -> bool {
    FORWARDING_HEADERS
        .iter()
        .any(|name| headers.contains_key(*name))
}

/// The per-request half of the local trust check. `from_this_machine` is a
/// loopback connection, or any connection in localhost-only mode.
fn local_request_is_trusted(from_this_machine: bool, headers: &HeaderMap) -> bool {
    from_this_machine
        && host_header_is_local(headers)
        && request_is_same_origin(headers)
        && !request_was_forwarded(headers)
}

/// Whether implicit local admin applies at all. It stays on while no admin
/// account exists even when the setting is off, so turning it off can never
/// leave a server nobody can administer from a browser.
fn local_trust_active(enabled: bool, has_admin_account: impl FnOnce() -> bool) -> bool {
    enabled || !has_admin_account()
}

/// Whether a request gets the implicit owner trust that localhost (and
/// localhost-only mode) grants without a token. Being on loopback is not
/// enough on its own: a website the owner visits can reach 127.0.0.1 (CSRF),
/// DNS rebinding makes a foreign domain resolve to it, and a same-host reverse
/// proxy or tunnel sidecar makes every internet request arrive from loopback.
/// Those callers fall through to token auth instead. A proxy that rewrites
/// `Host` to the upstream address and adds no forwarding headers is
/// indistinguishable from a local client, which is what the `trust_localhost`
/// setting is for.
fn is_trusted_local_request(state: &WebState, headers: &HeaderMap, remote: &SocketAddr) -> bool {
    if state.desktop_owner {
        return true;
    }
    local_request_is_trusted(is_localhost(remote) || !state.lan_enabled, headers)
        && local_trust_active(
            state
                .app
                .trust_localhost
                .load(std::sync::atomic::Ordering::SeqCst),
            || state.auth.has_admin_account(),
        )
}

#[cfg(test)]
mod local_trust_tests {
    use super::{
        host_header_is_local, host_without_port, is_safe_static_path, local_request_is_trusted,
        local_trust_active, request_is_same_origin, request_was_forwarded,
    };
    use axum::http::HeaderMap;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, value.parse().unwrap());
        }
        map
    }

    #[test]
    fn host_port_is_stripped() {
        assert_eq!(host_without_port("localhost:3200"), "localhost");
        assert_eq!(host_without_port("[::1]:3200"), "::1");
        assert_eq!(host_without_port("127.0.0.1"), "127.0.0.1");
        assert_eq!(host_without_port("example.com"), "example.com");
    }

    #[test]
    fn only_loopback_names_and_ip_literals_are_local_hosts() {
        for host in [
            "localhost:3200",
            "LOCALHOST",
            "127.0.0.1:3200",
            "[::1]:3200",
            "app.localhost:3200",
            "192.168.1.5:3200",
        ] {
            assert!(host_header_is_local(&headers(&[("host", host)])), "{host}");
        }
        for host in [
            "attacker.example:3200",
            "localhost.attacker.example",
            "mooshie.example.com",
        ] {
            assert!(!host_header_is_local(&headers(&[("host", host)])), "{host}");
        }
        assert!(host_header_is_local(&HeaderMap::new()));
    }

    #[test]
    fn cross_site_requests_are_not_same_origin() {
        let host = ("host", "localhost:3200");
        assert!(request_is_same_origin(&headers(&[host])));
        assert!(request_is_same_origin(&headers(&[
            host,
            ("origin", "http://localhost:3200")
        ])));
        assert!(request_is_same_origin(&headers(&[
            host,
            ("origin", "http://localhost:3200"),
            ("sec-fetch-site", "same-origin"),
        ])));
        assert!(!request_is_same_origin(&headers(&[
            host,
            ("origin", "https://evil.example")
        ])));
        assert!(!request_is_same_origin(&headers(&[
            host,
            ("origin", "http://localhost:8080")
        ])));
        assert!(!request_is_same_origin(&headers(&[
            host,
            ("origin", "null")
        ])));
        assert!(!request_is_same_origin(&headers(&[
            host,
            ("sec-fetch-site", "cross-site")
        ])));
    }

    #[test]
    fn static_paths_cannot_leave_dist() {
        for ok in ["index.html", "assets/app-1a2b.js", "icons/icon.png"] {
            assert!(is_safe_static_path(ok), "{ok}");
        }
        for bad in [
            "../secret.txt",
            "assets/../../etc/passwd",
            "C:/Windows/win.ini",
            "..\\x",
            "a\\b",
            "./index.html",
        ] {
            assert!(!is_safe_static_path(bad), "{bad}");
        }
    }

    /// What a browser on the server's own computer sends for the app's own page.
    const LOCAL_BROWSER: &[(&str, &str)] = &[
        ("host", "127.0.0.1:3200"),
        ("origin", "http://127.0.0.1:3200"),
        ("sec-fetch-site", "same-origin"),
    ];

    #[test]
    fn a_plain_local_browser_request_stays_trusted() {
        assert!(!request_was_forwarded(&headers(LOCAL_BROWSER)));
        assert!(local_request_is_trusted(true, &headers(LOCAL_BROWSER)));
        // Scripts on the same computer send no browser headers at all.
        assert!(local_request_is_trusted(
            true,
            &headers(&[("host", "localhost:3200")])
        ));
    }

    #[test]
    fn forwarded_loopback_requests_are_not_trusted() {
        // A proxy that rewrites Host to the upstream address (nginx's
        // `proxy_pass http://127.0.0.1:3200;`) looks local; a forwarding
        // header is what gives it away.
        for (name, value) in [
            ("forwarded", "for=203.0.113.7"),
            ("x-forwarded-for", "203.0.113.7"),
            ("x-forwarded-host", "mooshie.example.com"),
            ("x-real-ip", "203.0.113.7"),
            ("cf-connecting-ip", "203.0.113.7"),
            ("true-client-ip", "203.0.113.7"),
        ] {
            let mut pairs = LOCAL_BROWSER.to_vec();
            pairs.push((name, value));
            assert!(request_was_forwarded(&headers(&pairs)), "{name}");
            assert!(!local_request_is_trusted(true, &headers(&pairs)), "{name}");
        }
        // Without a browser: curl through that proxy.
        assert!(!local_request_is_trusted(
            true,
            &headers(&[("host", "127.0.0.1:3200"), ("x-real-ip", "203.0.113.7")])
        ));
    }

    #[test]
    fn remote_connections_are_never_trusted() {
        assert!(!local_request_is_trusted(false, &headers(LOCAL_BROWSER)));
    }

    #[test]
    fn turning_local_trust_off_needs_an_admin_account() {
        assert!(local_trust_active(true, || false));
        assert!(local_trust_active(true, || true));
        assert!(!local_trust_active(false, || true));
        // No admin to sign in as: keep trusting this computer.
        assert!(local_trust_active(false, || false));
    }
}

/// Extract the bearer token from request headers.
fn extract_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.to_string())
}

/// Determine the user's role from the request context.
fn resolve_role(state: &WebState, headers: &HeaderMap, remote: &SocketAddr) -> UserRole {
    // The machine owner (localhost, or anyone in localhost-only mode) gets
    // admin, unless the request looks cross-site or DNS-rebound.
    if is_trusted_local_request(state, headers, remote) {
        return UserRole::Admin;
    }
    // Check bearer token — all remote users must authenticate
    if let Some(token) = extract_token(headers) {
        if let Some(username) = state.auth.validate_token(&token) {
            if let Some(role) = state.auth.get_account_role(&username) {
                if role == "admin" {
                    return UserRole::Admin;
                }
                if role == "moderator" {
                    return UserRole::Moderator;
                }
            }
            return UserRole::User;
        }
    }
    UserRole::Anonymous
}

/// Resolve the username for the current request.
/// Returns None for localhost/admin (they use the shared gallery root).
fn resolve_username(state: &WebState, headers: &HeaderMap, remote: &SocketAddr) -> Option<String> {
    if is_trusted_local_request(state, headers, remote) {
        return None; // admin — uses root gallery
    }
    if let Some(token) = extract_token(headers) {
        if let Some(username) = state.auth.validate_token(&token) {
            // Authenticated admin accounts use the shared gallery, same as localhost
            if state.auth.get_account_role(&username).as_deref() == Some("admin") {
                return None;
            }
            return Some(username);
        }
    }
    None
}

/// Blank the instance owner's NovelAI key out of a config payload and replace
/// the "configured" flag with this account's own answer.
///
/// Split out and pure so the redaction is unit-testable. The redacted config
/// already reports whether the *host* has a key; a named account has to be
/// told about its own instead.
fn scrub_nai_key_for_user(value: &mut serde_json::Value, has_key: bool) {
    if let Some(obj) = value.as_object_mut() {
        obj.insert("novelai_api_key".to_string(), serde_json::Value::Null);
        obj.insert(
            "novelai_api_key_configured".to_string(),
            serde_json::json!(has_key),
        );
    }
}

/// A moderator can edit shared settings, but cannot replace the owner's
/// NovelAI credential through a full-config payload, and the operator
/// secrets `get_config` blanked for them come back blank without clearing
/// the stored values.
fn preserve_config_secrets_for_role(
    incoming: &mut config::AppConfig,
    current: &config::AppConfig,
    role: UserRole,
) {
    config::preserve_secrets(incoming, current);
    if role != UserRole::Admin {
        config::preserve_redacted_secrets(incoming, current);
        incoming
            .novelai_api_key
            .clone_from(&current.novelai_api_key);
        // Settings that decide what the host executes, which of its folders
        // the app reads and writes, or how the server is exposed. A moderator
        // changing them could run code as the host user (venv, launch args,
        // pip index) or aim downloads and gallery writes at any folder.
        incoming.comfyui_path.clone_from(&current.comfyui_path);
        incoming.venv_path.clone_from(&current.venv_path);
        incoming.extra_args.clone_from(&current.extra_args);
        incoming
            .extra_model_paths
            .clone_from(&current.extra_model_paths);
        incoming.gallery_path.clone_from(&current.gallery_path);
        incoming.pip_index_url.clone_from(&current.pip_index_url);
        incoming
            .interrogator_custom_models
            .clone_from(&current.interrogator_custom_models);
        incoming.tls_cert_path.clone_from(&current.tls_cert_path);
        incoming.tls_key_path.clone_from(&current.tls_key_path);
        incoming
            .report_endpoint
            .clone_from(&current.report_endpoint);
        incoming.lan_enabled = current.lan_enabled;
        incoming.upnp_enabled = current.upnp_enabled;
        incoming.trust_localhost = current.trust_localhost;
        incoming.browser_mode = current.browser_mode;
        incoming.ui_server_port = current.ui_server_port;
    }
}

fn query_param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    let prefix = format!("{}=", name);
    query.split('&').find_map(|p| p.strip_prefix(&prefix))
}

fn username_for_token(state: &WebState, token: &str) -> Option<Option<String>> {
    let username = state.auth.validate_token(token)?;
    if state.auth.get_account_role(&username).as_deref() == Some("admin") {
        Some(None)
    } else {
        Some(Some(username))
    }
}

/// Resolve a LAN gallery/temp-image user from either Authorization or ?token=.
/// Missing or invalid remote LAN credentials must fail closed; `None` is only
/// valid for localhost/non-LAN mode or an authenticated admin account.
fn resolve_username_with_query_token(
    state: &WebState,
    headers: &HeaderMap,
    remote: &SocketAddr,
    query: &str,
) -> Option<Option<String>> {
    if is_trusted_local_request(state, headers, remote) {
        return Some(None);
    }

    if resolve_role(state, headers, remote) != UserRole::Anonymous {
        return Some(resolve_username(state, headers, remote));
    }

    if let Some(token) = query_param(query, "token") {
        if let Some(username) = username_for_token(state, token) {
            return Some(username);
        }
    }

    None
}

/// Whether a download URL already carries a `token` query parameter.
pub(crate) fn url_has_token_param(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| u.query_pairs().any(|(k, _)| k == "token"))
}

/// A query string with any `token` parameter (the session token `<img>`-style
/// callers pass) removed, for forwarding to an external host.
fn query_without_token(query: &str) -> String {
    query
        .split('&')
        .filter(|p| !p.is_empty() && *p != "token" && !p.starts_with("token="))
        .collect::<Vec<_>>()
        .join("&")
}

/// Authentication gate for the read-only external proxies (cdn/animadex).
/// These serve `<img>`-style requests that cannot set an Authorization header,
/// so a `?token=` query param is also accepted. Localhost / non-LAN callers are
/// always allowed; remote LAN clients must present valid credentials.
fn proxy_request_authed(
    state: &WebState,
    headers: &HeaderMap,
    remote: &SocketAddr,
    query: &str,
) -> bool {
    if is_trusted_local_request(state, headers, remote) {
        return true;
    }
    if resolve_role(state, headers, remote) != UserRole::Anonymous {
        return true;
    }
    query_param(query, "token")
        .and_then(|t| state.auth.validate_token(t))
        .is_some()
}

/// Progress/log events emitted only by admin/moderator operations (setup,
/// model downloads, package/backend installs). Regular LAN users must not
/// receive these on their SSE stream.
fn is_staff_only_event(event: &str) -> bool {
    event.starts_with("setup:")
        || event.starts_with("download:")
        || event.starts_with("install:")
        || event.starts_with("attention:")
        || event.starts_with("comfyui:civitai_scan")
        || event == "custom_node:installed"
        || event == "semantic:download_progress"
        || event == "mooshieui:extension-action"
}

/// Which gallery files the browser-mode endpoints list, quota-count, and
/// expire. Delegates to the canonical filter next to the save pipeline.
fn is_gallery_image_filename(name: &str) -> bool {
    crate::commands::api::is_listable_gallery_file(name)
}

/// Commands that moderators (and admins) can execute.
/// Moderators have operational access; commands that touch arbitrary host
/// paths or run arbitrary code are in `ADMIN_COMMANDS` instead.
const MODERATOR_COMMANDS: &[&str] = &[
    // server / config control
    "update_config",
    "set_hf_token",
    "stop_comfyui",
    "kill_port_process",
    "export_logs",
    "get_logs",
    "install_pip_package",
    "install_attention_backend",
    "clear_all_queues",
    // the ComfyUI socket is shared by every user, so dropping or replacing it
    // interrupts everyone's progress/results stream
    "connect_ws",
    "disconnect_ws",
    // external LLM provider settings: these mutate config and spend the
    // instance's API key, so they follow `update_config` rather than the
    // enhance/compose commands every user may run
    "get_llm_provider",
    "set_llm_provider",
    "set_llm_api_key",
    "set_llm_model",
    "set_llm_fallback_models",
    "set_llm_base_url",
    "set_llm_xai_client",
    "connect_llm_oauth",
    "cancel_llm_oauth",
    "list_external_llm_models",
    "get_llm_presets",
    "apply_openrouter_preset",
    "check_openrouter_key_status",
    "set_llm_external_enabled",
    // node installs; `install_custom_node` is further limited to the packs
    // the UI offers (see STAFF_INSTALLABLE_NODE_PACKS)
    "install_custom_node",
    "install_rife",
    "install_h3_turbo",
    "install_h3_teacache",
    "install_h3_vdn",
    "install_h3_upscaler",
    "delete_model_file",
    "move_model_file",
    "create_model_folder",
    "civitai_bulk_scan",
    "civitai_bulk_scan_cancel",
    // absolute host paths; only the admin/moderator settings UI shows them
    "get_gallery_path",
    "get_install_path",
    "detect_model_directories",
    // absolute host path of one gallery file; the browser UI never asks for
    // it (its clipboard copy goes by gallery URL), so a regular account has
    // no use for the host layout it reveals
    "get_gallery_image_path",
    // the local LLM is one shared host process: downloading a model (multi-GB,
    // and it rewrites the configured model), deleting one, or unloading it
    // (killing every user's in-flight generation) is server management
    "download_llm_model",
    "delete_llm_model",
    "unload_llm",
    // writes `{stem}.png` next to a shared model file, which every account sees
    "save_model_sidecar_thumbnail",
    // downloads the shared watermark models (about 65 MB) onto the host
    "prepare_watermark",
    // explicit tagger downloads and unloading affect host disk / VRAM
    "tagger_download_model",
    "tagger_unload_models",
    "semantic_download_model",
];

/// Commands only an admin may run. Each one reads or writes an arbitrary host
/// path, changes how the server itself runs, or is a desktop-only GUI action,
/// so granting it to a moderator would hand them the host account.
const ADMIN_COMMANDS: &[&str] = &[
    "switch_to_app_mode",
    // one shared folder on the host; other accounts can read it, not change it
    "save_wildcard",
    "delete_wildcard",
    "set_gallery_path",
    "import_image_directory",
    "open_directory",
    "move_installation",
    "read_image_metadata_path",
    "save_image_file",
    "save_text_file",
    "upload_image",
    "test_remote_worker",
    "parse_colab_pairing",
    "get_colab_worker_status",
    "set_colab_idle_timeout",
    "stop_colab_worker",
    // the MCP token is a key to the owner's queue and gallery
    "get_mcp_status",
    "set_mcp_settings",
    "regenerate_mcp_token",
    // the browser extension bridge token controls imports, downloads, and gallery access
    "get_extension_bridge_status",
    "set_extension_bridge_settings",
    "regenerate_extension_bridge_token",
    // the owner's saved NovelAI keys (named accounts are refused in the arm too)
    "list_novelai_keys",
    "save_novelai_key",
    "delete_novelai_key",
    "use_novelai_key",
    // Eagle runs on the host: only the owner's library, only the owner's gallery
    "eagle_status",
    "send_to_eagle",
    // ComfyUI snapshots / rollback manage host installation
    "get_comfyui_snapshots",
    "rollback_comfyui",
];

/// Node packs the UI offers to install on demand (IP-Adapter, ControlNet aux,
/// style transfer). Moderators may install only these: any other repo
/// runs its own code, and its pip requirements, on the host.
const STAFF_INSTALLABLE_NODE_PACKS: &[(&str, &str)] = &[
    (
        "https://github.com/cubiq/ComfyUI_IPAdapter_plus.git",
        "ComfyUI_IPAdapter_plus",
    ),
    (
        "https://github.com/Fannovel16/comfyui_controlnet_aux.git",
        "comfyui_controlnet_aux",
    ),
    (
        "https://github.com/BigStationW/ComfyUi-Untwisting-RoPE.git",
        "ComfyUi-Untwisting-RoPE",
    ),
    (
        "https://github.com/BigStationW/ComfyUi-Scale-Image-to-Total-Pixels-Advanced.git",
        "ComfyUi-Scale-Image-to-Total-Pixels-Advanced",
    ),
];

/// Pip specs the UI installs on demand; the only ones a moderator may install.
const STAFF_INSTALLABLE_PIP_PACKAGES: &[&str] = &["ultralytics==8.4.34", "timm"];

/// Model Hub commands that require explicit per-user access for regular users.
const MODELHUB_COMMANDS: &[&str] = &[
    "civitai_search_models",
    "civitai_get_model",
    "civitai_list_architectures",
    "civitai_lookup_hash",
    "search_huggingface_models",
    "list_huggingface_repo_files",
    "has_hf_token",
    "download_model",
    "resolve_download_filename",
    "cancel_download",
    "get_model_install_dirs",
];

fn is_modelhub_command(command: &str) -> bool {
    MODELHUB_COMMANDS.contains(&command)
}

/// Check command permission level.
/// Returns the minimum role required to execute the command.
fn min_role_for_command(command: &str) -> UserRole {
    if ADMIN_COMMANDS.contains(&command) {
        UserRole::Admin
    } else if MODERATOR_COMMANDS.contains(&command) {
        UserRole::Moderator
    } else {
        UserRole::User
    }
}

fn unauthorized_response(msg: &str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": msg })),
    )
        .into_response()
}

fn forbidden_response(msg: &str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({ "error": msg })),
    )
        .into_response()
}

/// Remote LAN clients must authenticate; localhost and non-LAN mode stay open.
#[allow(dead_code)]
fn require_remote_lan_auth(
    state: &WebState,
    headers: &HeaderMap,
    remote: &SocketAddr,
) -> Option<Response> {
    if !is_trusted_local_request(state, headers, remote) {
        let role = resolve_role(state, headers, remote);
        if role == UserRole::Anonymous {
            return Some(unauthorized_response("Authentication required"));
        }
    }
    None
}

async fn resolve_tls_config(
    state: &Arc<AppState>,
) -> Option<axum_server::tls_rustls::RustlsConfig> {
    let (cert_path, key_path) = {
        let cfg = state.config.read().await;
        (cfg.tls_cert_path.clone(), cfg.tls_key_path.clone())
    };
    let cert_path = cert_path
        .or_else(|| std::env::var("MOOSHIEUI_TLS_CERT_PATH").ok())
        .filter(|s| !s.trim().is_empty());
    let key_path = key_path
        .or_else(|| std::env::var("MOOSHIEUI_TLS_KEY_PATH").ok())
        .filter(|s| !s.trim().is_empty());

    match (cert_path, key_path) {
        (Some(cert), Some(key)) => {
            match axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key).await {
                Ok(cfg) => {
                    log::info!("TLS enabled for UI web server");
                    Some(cfg)
                }
                Err(e) => {
                    log::error!("Failed to load TLS certificate: {}", e);
                    None
                }
            }
        }
        (Some(_), None) | (None, Some(_)) => {
            log::warn!(
                "TLS cert/key pair incomplete — set both tls_cert_path and tls_key_path (or MOOSHIEUI_TLS_CERT_PATH / MOOSHIEUI_TLS_KEY_PATH)"
            );
            None
        }
        _ => None,
    }
}

/// The first 8 characters of a prompt id, for log lines.
///
/// Prompt ids come back from ComfyUI, which may be remote, so they are not
/// guaranteed to be ASCII UUIDs. Cutting by characters rather than bytes keeps
/// a multibyte id from panicking (and permanently killing) the cleanup reactor.
fn short_id(id: &str) -> &str {
    id.char_indices().nth(8).map_or(id, |(end, _)| &id[..end])
}

/// Start the embedded web server.
///
/// Attempts to bind to `port`; if that port is already in use, tries the
/// next 9 sequential ports (e.g. 3200 → 3201 → … → 3209).  Returns a tuple
/// of `(actual_bound_port, JoinHandle)` so callers can open the correct
/// browser URL even when fallback ports were used.
///
/// Panics if none of the candidate ports can be bound.
/// Spawn the prompt-queue cleanup reactor.  Listens on the shared broadcast
/// channel for ComfyUI completion/error events and:
///   * releases the GPU worker that handled the prompt
///   * removes the prompt from the fair queue
///   * notifies the held-prompt drain reactor
///
/// Idempotent — calling this more than once is a no-op.  Must be started in
/// both desktop and browser modes, otherwise workers stay reserved forever
/// after the first successful prompt and subsequent `submit_prompt` calls
/// block for the full 300s timeout.
pub fn spawn_prompt_cleanup_reactor(state: Arc<AppState>) {
    if state
        .cleanup_reactors_started
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }

    // The reactor is what records output ownership, so the saved map is
    // loaded before it starts.
    start_output_owner_persistence(&state);

    let cleanup_state = state;
    let mut cleanup_rx = cleanup_state.event_tx.subscribe();
    spawn_background(Box::pin(async move {
        loop {
            match cleanup_rx.recv().await {
                Ok(evt) => {
                    let prompt_id = evt
                        .payload
                        .get("prompt_id")
                        .and_then(|v| v.as_str())
                        .map(|s| cleanup_state.prompt_queue.resolve_alias(s));

                    match evt.event.as_str() {
                        "comfyui:executed" => {
                            if let Some(raw_pid) =
                                evt.payload.get("prompt_id").and_then(|v| v.as_str())
                            {
                                record_output_owners(&cleanup_state, raw_pid, &evt.payload);
                            }
                        }
                        "comfyui:executing" => {
                            if evt.payload.get("node").is_some_and(|n| n.is_null()) {
                                if let Some(pid) = prompt_id {
                                    let temp_cache_ids =
                                        cleanup_state.prompt_queue.related_ids(&pid);
                                    let owner = cleanup_state.prompt_queue.owner_of(&pid);
                                    log::info!(
                                        "[gen] completed prompt={} user={}",
                                        short_id(&pid),
                                        owner.as_deref().unwrap_or("admin"),
                                    );
                                    let finished = cleanup_state.prompt_queue.finish(&pid);
                                    if finished.is_none() {
                                        if let Some(raw_pid) =
                                            evt.payload.get("prompt_id").and_then(|v| v.as_str())
                                        {
                                            cleanup_state
                                                .prompt_queue
                                                .park_deferred_finish(raw_pid);
                                        }
                                    }
                                    if let Some(wid) = finished {
                                        cleanup_state.gpu_manager.mark_worker_idle(wid).await;
                                    }
                                    let alias_pid = pid.clone();
                                    let alias_state = cleanup_state.clone();
                                    tokio::spawn(async move {
                                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                                        alias_state.prompt_queue.cleanup_alias(&alias_pid);
                                    });
                                    cleanup_state.broadcast_queue_positions();
                                    cleanup_state.prompt_queue.drain_notify.notify_one();
                                    schedule_temp_event_cache_cleanup(
                                        cleanup_state.clone(),
                                        temp_cache_ids,
                                    );
                                }
                            }
                        }
                        "comfyui:execution_error" => {
                            if let Some(pid) = prompt_id {
                                let temp_cache_ids = cleanup_state.prompt_queue.related_ids(&pid);
                                let owner = cleanup_state.prompt_queue.owner_of(&pid);
                                log::warn!(
                                    "[gen] error prompt={} user={}",
                                    short_id(&pid),
                                    owner.as_deref().unwrap_or("admin"),
                                );
                                if let Some(wid) = cleanup_state.prompt_queue.finish(&pid) {
                                    cleanup_state
                                        .gpu_manager
                                        .mark_worker_error_then_idle(wid)
                                        .await;
                                }
                                let alias_pid = pid.clone();
                                let alias_state = cleanup_state.clone();
                                tokio::spawn(async move {
                                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                                    alias_state.prompt_queue.cleanup_alias(&alias_pid);
                                });
                                cleanup_state.broadcast_queue_positions();
                                cleanup_state.prompt_queue.drain_notify.notify_one();
                                schedule_temp_event_cache_cleanup(
                                    cleanup_state.clone(),
                                    temp_cache_ids,
                                );
                            }
                        }
                        _ => {}
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    log::warn!("Queue cleanup reactor lagged by {} events", n);
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    }));
}

/// Load the saved output-ownership map and keep saving it, at most every
/// [`OUTPUT_OWNER_SAVE_INTERVAL`](crate::output_owners::OUTPUT_OWNER_SAVE_INTERVAL),
/// so an account can still fetch its earlier outputs after a restart. The
/// shutdown paths flush it once more.
fn start_output_owner_persistence(state: &Arc<AppState>) {
    let Some(path) = crate::output_owners::persist_path() else {
        log::warn!("No app data directory; output ownership will not survive a restart");
        return;
    };
    state.output_owners.enable_persistence(path);
    let saver_state = state.clone();
    spawn_background(Box::pin(async move {
        let mut interval = tokio::time::interval(crate::output_owners::OUTPUT_OWNER_SAVE_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            let flush_state = saver_state.clone();
            let _ = tokio::task::spawn_blocking(move || flush_state.output_owners.flush()).await;
        }
    }));
}

/// Remember which prompt (and account) produced the output files listed in a
/// ComfyUI `executed` event, for [`ensure_output_owned`].
fn record_output_owners(state: &AppState, raw_prompt_id: &str, payload: &serde_json::Value) {
    let files = crate::output_owners::executed_output_files(payload);
    if files.is_empty() {
        return;
    }
    let resolved = state.prompt_queue.resolve_alias(raw_prompt_id);
    let owner = state
        .prompt_queue
        .owner_of(&resolved)
        .or_else(|| state.prompt_queue.owner_of(raw_prompt_id));
    let worker_id = state.prompt_queue.recent_worker_of(raw_prompt_id);
    for (subfolder, filename) in files {
        state.output_owners.record_with_worker(
            &subfolder,
            &filename,
            raw_prompt_id,
            owner.clone(),
            worker_id,
        );
    }
}

/// Refuse a named account an output file its own prompts did not produce.
/// `username` is `None` for the admin (localhost owner or admin account).
fn ensure_output_owned(
    state: &AppState,
    filename: &str,
    subfolder: &str,
    username: Option<&str>,
) -> Result<(), String> {
    let record = state.output_owners.lookup(subfolder, filename);
    let caller = username.map(str::to_string);
    let allowed = crate::output_owners::caller_may_read(record.as_ref(), username, |pid| {
        state.prompt_queue.is_owned_by(pid, &caller)
            || state
                .prompt_queue
                .is_owned_by(&state.prompt_queue.resolve_alias(pid), &caller)
    });
    if allowed {
        Ok(())
    } else {
        Err("Output does not belong to the current user".to_string())
    }
}

/// Spawn the stuck-worker watchdog.  Every 60s, checks for workers that have
/// been reserved for longer than 10 minutes without a corresponding queue
/// entry and force-releases them.  Catches cases where the WebSocket
/// completion event was missed.
///
/// This uses the same idempotency flag as the cleanup reactor; call
/// [`spawn_prompt_cleanup_reactor`] first (or rely on [`start_server`] /
/// app init which calls both).
pub fn spawn_stuck_worker_watchdog(state: Arc<AppState>) {
    let watchdog_state = state;
    spawn_background(Box::pin(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        let max_stuck_secs = 600u64;
        loop {
            interval.tick().await;
            for worker in watchdog_state.gpu_manager.workers_snapshot() {
                let status = *worker.status.read().await;
                let reserved = worker.reserved.load(std::sync::atomic::Ordering::Acquire);
                if status == crate::comfyui::gpu_manager::WorkerStatus::Running && reserved {
                    let has_active_prompt = {
                        let wmap = watchdog_state.prompt_queue.worker_map_snapshot();
                        wmap.values().any(|&wid| wid == worker.id)
                    };
                    if !has_active_prompt {
                        // Measure reservation age from when the worker was
                        // reserved, NOT from `last_released`. The old code used
                        // `now_ms / 1000` (epoch seconds, ~1.7e9) whenever
                        // `last_released == 0`, which is always > 600, so a
                        // freshly-started worker running its very first job got
                        // force-released the instant the watchdog observed it in
                        // the brief window before the dispatcher records its
                        // prompt in the worker map.
                        let reserved_at = worker
                            .reserved_at
                            .load(std::sync::atomic::Ordering::Acquire);
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as u64;
                        // reserved_at == 0 means the current reservation predates
                        // this field (or we observed the tiny race between the
                        // reserve CAS and the timestamp store) — treat as not-yet-
                        // stuck rather than releasing an in-flight job.
                        let stuck_secs = if reserved_at == 0 {
                            0
                        } else {
                            (now_ms.saturating_sub(reserved_at)) / 1000
                        };
                        if stuck_secs > max_stuck_secs {
                            log::warn!(
                                "[watchdog] Releasing stuck worker {} (GPU {}, stuck {}s, no queue entry)",
                                worker.id,
                                worker.gpu_index,
                                stuck_secs,
                            );
                            watchdog_state.gpu_manager.mark_worker_idle(worker.id).await;
                        }
                    }
                }
            }
        }
    }));
}

pub async fn start_server(
    state: Arc<AppState>,
    port: u16,
    lan_enabled: bool,
) -> (u16, tokio::task::JoinHandle<()>) {
    let dist_dir = resolve_dist_dir();

    // Mark web server as running before moving state into the router
    state
        .web_server_running
        .store(true, std::sync::atomic::Ordering::SeqCst);

    let web_state = Arc::new(WebState {
        app: state.clone(),
        auth: state.web_auth(),
        lan_enabled,
        desktop_owner: false,
    });
    web_state
        .auth
        .try_emit_legacy_password_announcement(&web_state.app.notifications);

    let app = Router::new()
        // Auth endpoints (always accessible)
        .route("/internal-api/_auth/login", post(auth_login_handler))
        .route("/internal-api/_auth/register", post(auth_register_handler))
        .route("/internal-api/_auth/status", get(auth_status_handler))
        .route(
            "/internal-api/_auth/accounts",
            get(auth_list_accounts_handler),
        )
        .route(
            "/internal-api/_auth/delete",
            post(auth_delete_account_handler),
        )
        .route(
            "/internal-api/_auth/change_password",
            post(auth_change_password_handler),
        )
        .route(
            "/internal-api/_auth/upgrade_password_encryption",
            post(auth_upgrade_password_encryption_handler),
        )
        .route(
            "/internal-api/_auth/reset_password",
            post(auth_reset_password_handler),
        )
        .route("/internal-api/_auth/set_role", post(auth_set_role_handler))
        .route(
            "/internal-api/_auth/set_modelhub_access",
            post(auth_set_modelhub_access_handler),
        )
        .route("/internal-api/_auth/logout", post(auth_logout_handler))
        .route("/internal-api/_auth/lan_info", get(auth_lan_info_handler))
        .route(
            "/internal-api/_auth/lan_firewall",
            get(auth_lan_firewall_status_handler).post(auth_lan_firewall_allow_handler),
        )
        // Per-user preference sync (cross-device prefs in browser/LAN mode)
        .route(
            "/internal-api/_user/prefs",
            get(user_prefs_get_handler).put(user_prefs_put_handler),
        )
        // Single-ZIP backup & restore
        .route("/internal-api/_backup/export", post(backup_export_handler))
        .route(
            "/internal-api/_backup/inspect",
            post(backup_inspect_handler),
        )
        .route(
            "/internal-api/_backup/apply_admin",
            post(backup_apply_admin_handler),
        )
        // Storage management
        .route("/internal-api/_storage/info", get(storage_info_handler))
        .route(
            "/internal-api/_storage/set_limit",
            post(storage_set_limit_handler),
        )
        // Model request queue
        .route(
            "/internal-api/_model_requests",
            get(model_requests_list_handler),
        )
        .route(
            "/internal-api/_model_requests/add",
            post(model_requests_add_handler),
        )
        .route(
            "/internal-api/_model_requests/approve",
            post(model_requests_approve_handler),
        )
        .route(
            "/internal-api/_model_requests/deny",
            post(model_requests_deny_handler),
        )
        // Notifications
        .route(
            "/internal-api/_notifications",
            get(notifications_list_handler),
        )
        .route(
            "/internal-api/_notifications/unread_count",
            get(notifications_unread_count_handler),
        )
        .route(
            "/internal-api/_notifications/mark_read",
            post(notifications_mark_read_handler),
        )
        .route(
            "/internal-api/_notifications/mark_all_read",
            post(notifications_mark_all_read_handler),
        )
        .route(
            "/internal-api/_notifications/dismiss",
            post(notifications_dismiss_handler),
        )
        .route(
            "/internal-api/_notifications/clear",
            post(notifications_clear_handler),
        )
        // Health check (unauthenticated, for K8s probes)
        .route("/health", get(health_handler))
        // Update check (admin/moderator only)
        .route("/internal-api/_check_update", get(check_update_handler))
        // SSE event stream
        .route("/internal-api/_events", get(sse_handler))
        // Heartbeat endpoints
        .route("/internal-api/_heartbeat", post(heartbeat_handler))
        .route(
            "/internal-api/_heartbeat_stop",
            post(heartbeat_stop_handler),
        )
        // Thumbnail endpoint
        .route(
            "/internal-api/_thumbnail/{filename}",
            get(thumbnail_handler),
        )
        // Full gallery image endpoint (serves original PNG/JPEG with metadata)
        .route(
            "/internal-api/_gallery/{filename}",
            get(gallery_image_handler),
        )
        // Export download endpoint (serves encoded animation files from export temp dir)
        .route(
            "/internal-api/_export/{filename}",
            get(export_download_handler),
        )
        // Temp image endpoint (ephemeral images from WS for SSE clients)
        .route(
            "/internal-api/_temp_image/{filename}",
            get(temp_image_handler),
        )
        // Embed metadata into a temp image and return a new temp URL
        .route(
            "/internal-api/_embed_temp_metadata",
            post(embed_temp_metadata_handler),
        )
        // GPU stats — available to all authenticated users
        .route("/internal-api/_gpu_stats", get(gpu_stats_handler))
        // CDN proxy — serves assets from cdn.mooshieblob.com to avoid CORS issues
        .route("/internal-api/_cdn/{*path}", get(cdn_proxy_handler))
        // Animadex characters API proxy (read-only, api/characters/* only)
        .route(
            "/internal-api/_animadex/{*path}",
            get(animadex_proxy_handler),
        )
        // Generic IPC command proxy
        .route("/internal-api/{command}", post(command_handler))
        // Static file serving (frontend). In debug builds, prefer the Vite dev
        // server (port 1420) when it is running so browser mode works during
        // `pnpm tauri dev` instead of serving a stale `dist/` bundle.
        .fallback(get({
            let dist = dist_dir.clone();
            let http_client = web_state.app.http_client.clone();
            let vite_dev_proxy =
                cfg!(debug_assertions) && is_vite_dev_server_running(&http_client).await;
            if vite_dev_proxy {
                log::info!(
                    "Browser mode UI: proxying to Vite dev server at {}",
                    dev_vite_origin()
                );
            }
            move |req: axum::extract::Request| {
                let dist = dist.clone();
                let http_client = http_client.clone();
                async move { serve_static_or_dev(dist, http_client, vite_dev_proxy, req).await }
            }
        }))
        // Images sent as JSON arrays of numbers inflate ~4x, so allow large bodies
        .layer(axum::extract::DefaultBodyLimit::max(256 * 1024 * 1024))
        .with_state(web_state.clone());

    let host: [u8; 4] = if lan_enabled {
        [0, 0, 0, 0]
    } else {
        [127, 0, 0, 1]
    };

    // Probe upward from the configured port until we find a free one.  This
    // keeps development smooth when 3200 is held by a crashed webview or
    // another tool — we just move to 3201, 3202, ... automatically.
    const MAX_PORT_ATTEMPTS: u16 = 10;
    let mut listener: Option<tokio::net::TcpListener> = None;
    let mut bound_addr: Option<SocketAddr> = None;
    for offset in 0..MAX_PORT_ATTEMPTS {
        let candidate = SocketAddr::from((host, port.saturating_add(offset)));
        match tokio::net::TcpListener::bind(candidate).await {
            Ok(l) => {
                if offset > 0 {
                    log::warn!(
                        "UI web server port {} in use; falling back to {}",
                        port,
                        candidate.port(),
                    );
                }
                listener = Some(l);
                bound_addr = Some(candidate);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                log::debug!("Port {} in use, trying next", candidate.port());
                continue;
            }
            Err(e) => {
                panic!("Failed to bind UI web server on {}: {}", candidate, e);
            }
        }
    }

    let listener = listener.unwrap_or_else(|| {
        panic!(
            "Failed to bind UI web server: no free port in range {}..{}",
            port,
            port.saturating_add(MAX_PORT_ATTEMPTS),
        )
    });
    let bind_addr = bound_addr.expect("bound_addr set when listener is Some");

    log::info!("Starting UI web server on {}", bind_addr);

    // Start the shared prompt cleanup reactor + stuck-worker watchdog.
    // These are idempotent (guarded by web_state.app.cleanup_reactors_started)
    // so calling start_server multiple times (or from both desktop and browser
    // modes) won't spawn duplicates.
    spawn_prompt_cleanup_reactor(web_state.app.clone());
    spawn_stuck_worker_watchdog(web_state.app.clone());

    // Spawn held-prompt drain reactor — when a prompt finishes, submits the next
    // held prompt to ComfyUI (one per user at a time, round-robin fair).
    {
        let drain_state = web_state.app.clone();
        tokio::spawn(async move {
            loop {
                drain_state.prompt_queue.drain_notify.notified().await;
                // Submit one held prompt per completion signal.
                if let Some(hp) = drain_state.prompt_queue.take_next_held() {
                    let timeout = std::time::Duration::from_secs(300);
                    let res = drain_state
                        .gpu_manager
                        .submit_prompt_preferring(
                            hp.target_worker,
                            hp.workflow,
                            &drain_state.client_id,
                            timeout,
                        )
                        .await;
                    match res {
                        Ok((worker_id, response)) => {
                            // Bind alias immediately to prevent race with WebSocket events
                            let was_deferred = drain_state
                                .bind_prompt_alias(&hp.placeholder_id, &response.prompt_id);
                            if was_deferred {
                                // Completion/error arrived before bind_alias; release worker.
                                drain_state
                                    .gpu_manager
                                    .mark_worker_error_then_idle(worker_id)
                                    .await;
                                *hp.result.lock().await =
                                    Some(Err("execution completed before alias bind".to_string()));
                                drain_state.prompt_queue.drain_notify.notify_one();
                            } else {
                                drain_state
                                    .prompt_queue
                                    .set_worker(&hp.placeholder_id, worker_id);
                                *hp.result.lock().await = Some(Ok((response.prompt_id, worker_id)));
                            }
                        }
                        Err(e) => {
                            *hp.result.lock().await =
                                Some(Err(format!("Queue prompt failed: {}", e)));
                        }
                    }
                    hp.submitted.notify_one();
                }
            }
        });
    }

    // Periodic flush of last_online timestamps to disk (every 60s).
    {
        let flush_auth = web_state.auth.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                interval.tick().await;
                flush_auth.flush_last_online();
            }
        });
    }

    // Stuck-worker watchdog is spawned by spawn_stuck_worker_watchdog() at
    // the top of this function.

    // Periodic image expiry cleanup — delete images older than 7 days (every 30 min).
    // Skipped entirely when `gallery_never_expire` is set (checked each cycle so
    // toggling the setting takes effect without a restart).
    {
        let expiry_auth = web_state.auth.clone();
        let expiry_app = web_state.app.clone();
        tokio::spawn(async move {
            // Run once at startup after a short delay, then every 30 minutes
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(30 * 60));
            loop {
                interval.tick().await;
                let never_expire = expiry_app.config.read().await.gallery_never_expire;
                if !never_expire {
                    cleanup_expired_images(&expiry_auth);
                }
            }
        });
    }

    let tls_config = resolve_tls_config(&web_state.app).await;
    let actual_port = bind_addr.port();
    crate::lan_discovery::server_started(crate::lan_discovery::ServerEndpoint {
        port: actual_port,
        https: tls_config.is_some(),
        lan: lan_enabled,
    });
    crate::lan_upnp::sync(web_state.app.config.read().await.upnp_enabled);
    let handle = if let Some(tls_config) = tls_config {
        std::mem::drop(listener);
        tokio::spawn(async move {
            axum_server::bind_rustls(bind_addr, tls_config)
                .serve(app.into_make_service_with_connect_info::<SocketAddr>())
                .await
                .expect("UI web server crashed");
        })
    } else {
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .expect("UI web server crashed");
        })
    };
    (actual_port, handle)
}

/// Resolve the path to the frontend dist directory.
fn resolve_dist_dir() -> PathBuf {
    // In a Tauri app, the dist files are bundled. We need to find them.
    // During development, they're at ../dist relative to the Cargo project.
    // In production, they're bundled inside the binary. For browser mode,
    // we need them on disk, so we'll check a few locations.
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()));

    // Check several candidate locations
    let candidates = [
        // Development: relative to Cargo project root
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dist"),
        // Production: next to the executable
        exe_dir.as_ref().map(|d| d.join("dist")).unwrap_or_default(),
        // Production: in a resources subdirectory
        exe_dir
            .as_ref()
            .map(|d| d.join("resources/dist"))
            .unwrap_or_default(),
        // AppImage: relative to APPDIR
        std::env::var("APPDIR")
            .ok()
            .map(|d| PathBuf::from(d).join("usr/share/dist"))
            .unwrap_or_default(),
    ];

    for candidate in &candidates {
        if candidate.join("index.html").exists() {
            log::info!("Serving frontend from: {}", candidate.display());
            return candidate.clone();
        }
    }

    // No on-disk dist found — production builds rely on the compile-time
    // embedded FrontendAssets instead, so this is not necessarily an error.
    log::info!(
        "No on-disk frontend dist directory; using embedded assets. Searched: {:?}",
        candidates
    );
    candidates[0].clone()
}

/// Whether a URL path (leading `/` stripped) names a file inside the dist
/// directory. The path is not percent-decoded, so `..`, backslashes and
/// Windows drive prefixes arrive literally; any of them would let
/// `dist_dir.join` escape the directory (a drive prefix replaces it outright).
fn is_safe_static_path(rel_path: &str) -> bool {
    !rel_path.contains(['\\', ':', '\0'])
        && std::path::Path::new(rel_path)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Serve static files from the dist directory, falling back to assets
/// embedded into the binary at compile time.
///
/// Lookup order:
///   1. File on disk under `dist_dir` (prefers freshly-built `npm run dev`
///      / `npm run build` output for dev workflows).
///   2. Embedded asset at the same relative path.
///   3. Embedded `index.html` (SPA fallback).
///
/// Production installs typically hit path 2/3 because the Tauri bundle
/// embeds the frontend into the binary via the asset protocol and does
/// not copy `dist/` next to the exe. Before this fallback existed, every
/// browser-mode request in a production install returned 404 ("Not Found").
async fn serve_static(dist_dir: PathBuf, req: axum::extract::Request) -> Response {
    let raw_path = req.uri().path().trim_start_matches('/');
    let rel_path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if !is_safe_static_path(rel_path) {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    }

    // 1. On-disk first so hot-reloaded dev builds override any stale
    //    compile-time embed.
    let disk_path = dist_dir.join(rel_path);
    if disk_path.is_file() {
        if let Ok(contents) = tokio::fs::read(&disk_path).await {
            return build_asset_response(rel_path, contents);
        }
    }

    // 2. Embedded fallback.
    if let Some(file) = FrontendAssets::get(rel_path) {
        return build_asset_response(rel_path, file.data.into_owned());
    }

    // 3. SPA fallback — serve index.html for unknown client-side routes.
    let index_disk = dist_dir.join("index.html");
    if index_disk.is_file() {
        if let Ok(contents) = tokio::fs::read(&index_disk).await {
            return build_asset_response("index.html", contents);
        }
    }
    if let Some(file) = FrontendAssets::get("index.html") {
        return build_asset_response("index.html", file.data.into_owned());
    }

    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

#[cfg(debug_assertions)]
fn dev_vite_origin() -> &'static str {
    "http://127.0.0.1:1420"
}

#[cfg(not(debug_assertions))]
fn dev_vite_origin() -> &'static str {
    ""
}

/// True when `pnpm tauri dev` has Vite listening on port 1420.
async fn is_vite_dev_server_running(client: &reqwest::Client) -> bool {
    #[cfg(not(debug_assertions))]
    {
        let _ = client;
        return false;
    }
    #[cfg(debug_assertions)]
    {
        client
            .get(format!("{}/", dev_vite_origin()))
            .timeout(Duration::from_millis(800))
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false)
    }
}

async fn serve_static_or_dev(
    dist_dir: PathBuf,
    http_client: reqwest::Client,
    vite_dev_proxy: bool,
    req: axum::extract::Request,
) -> Response {
    if vite_dev_proxy {
        let fallback_uri = req.uri().clone();
        if let Some(resp) = proxy_vite_dev_request(&http_client, req).await {
            return resp;
        }
        log::warn!("Vite dev proxy failed; falling back to on-disk dist");
        let fallback_req = axum::http::Request::builder()
            .uri(fallback_uri)
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| axum::extract::Request::new(axum::body::Body::empty()));
        return serve_static(dist_dir, fallback_req).await;
    }
    serve_static(dist_dir, req).await
}

#[cfg(debug_assertions)]
async fn proxy_vite_dev_request(
    client: &reqwest::Client,
    req: axum::extract::Request,
) -> Option<Response> {
    use axum::body::Body;

    let (parts, body) = req.into_parts();
    let path_and_query = parts
        .uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let url = format!("{}{}", dev_vite_origin(), path_and_query);

    let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes()).ok()?;
    let body_bytes = axum::body::to_bytes(body, usize::MAX).await.ok()?;

    let mut builder = client
        .request(method, &url)
        .timeout(Duration::from_secs(30));
    for (name, value) in parts.headers.iter() {
        let name_str = name.as_str();
        if matches!(
            name_str,
            "host" | "connection" | "transfer-encoding" | "content-length"
        ) {
            continue;
        }
        if let Ok(v) = value.to_str() {
            builder = builder.header(name_str, v);
        }
    }
    if !body_bytes.is_empty() {
        builder = builder.body(body_bytes.to_vec());
    }

    let upstream = builder.send().await.ok()?;
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut response = Response::builder().status(status);

    let mut content_type = None;
    for (name, value) in upstream.headers().iter() {
        let name_str = name.as_str();
        if matches!(
            name_str,
            "connection" | "transfer-encoding" | "content-length"
        ) {
            continue;
        }
        if name_str.eq_ignore_ascii_case("content-type") {
            content_type = value.to_str().ok().map(|s| s.to_string());
        }
        if let Ok(v) = value.to_str() {
            response = response.header(name_str, v);
        }
    }

    let bytes = upstream.bytes().await.ok()?;
    let is_html = content_type
        .as_deref()
        .map(|ct| ct.to_ascii_lowercase().starts_with("text/html"))
        .unwrap_or(false);
    let body = if is_html {
        inject_browser_mode_flag(&String::from_utf8_lossy(&bytes)).into_bytes()
    } else {
        bytes.to_vec()
    };

    response.body(Body::from(body)).ok()
}

#[cfg(not(debug_assertions))]
async fn proxy_vite_dev_request(
    _client: &reqwest::Client,
    _req: axum::extract::Request,
) -> Option<Response> {
    None
}

fn inject_browser_mode_flag(html: &str) -> String {
    html.replacen(
        "<head>",
        "<head><script>window.__MOOSHIE_BROWSER_MODE__=true;</script>",
        1,
    )
}

/// Build an HTTP response for a static asset. Injects the browser-mode flag
/// into HTML payloads so the frontend IPC layer routes through HTTP instead
/// of Tauri.
fn build_asset_response(rel_path: &str, contents: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(rel_path)
        .first_or_octet_stream()
        .to_string();

    let contents = if mime == "text/html" {
        inject_browser_mode_flag(&String::from_utf8_lossy(&contents)).into_bytes()
    } else {
        contents
    };

    (
        StatusCode::OK,
        [
            ("content-type", mime),
            ("cache-control", "no-cache".to_string()),
        ],
        contents,
    )
        .into_response()
}

/// Health check endpoint for K8s liveness/readiness probes.
/// No authentication required.
async fn health_handler(AxumState(state): AxumState<SharedState>) -> Json<serde_json::Value> {
    let comfyui_running = state.app.comfyui_process.lock().await.is_some();
    Json(serde_json::json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "comfyui_running": comfyui_running,
    }))
}

/// GET /internal-api/_check_update — check GitHub for a newer release.
/// Returns `{ "update_available": bool, "latest_version": "x.y.z", "current_version": "x.y.z" }`.
/// Only accessible to admin/moderator; regular users get 403.
async fn check_update_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can check for updates.");
    }

    let current = env!("CARGO_PKG_VERSION");
    let url = "https://api.github.com/repos/Mooshieblob1/MooshieUI/releases/latest";

    let resp = state
        .app
        .http_client
        .get(url)
        .header("User-Agent", format!("MooshieUI/{}", current))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await;

    match resp {
        Ok(r) if r.status().is_success() => match r.json::<serde_json::Value>().await {
            Ok(release) => {
                let tag = release["tag_name"]
                    .as_str()
                    .unwrap_or("")
                    .trim_start_matches('v');
                let update_available = version_newer_than(tag, current);
                (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "update_available": update_available,
                        "latest_version": tag,
                        "current_version": current,
                    })),
                )
                    .into_response()
            }
            Err(e) => {
                log::warn!("Failed to parse GitHub release response: {}", e);
                (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "update_available": false,
                        "latest_version": current,
                        "current_version": current,
                        "error": "Failed to parse release info",
                    })),
                )
                    .into_response()
            }
        },
        Ok(r) => {
            log::warn!("GitHub release check returned HTTP {}", r.status());
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "update_available": false,
                    "latest_version": current,
                    "current_version": current,
                    "error": format!("GitHub API returned {}", r.status()),
                })),
            )
                .into_response()
        }
        Err(e) => {
            log::warn!("Failed to check for updates: {}", e);
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "update_available": false,
                    "latest_version": current,
                    "current_version": current,
                    "error": "Network error checking for updates",
                })),
            )
                .into_response()
        }
    }
}

/// Compare two semver-like version strings. Returns true if `latest` > `current`.
fn version_newer_than(latest: &str, current: &str) -> bool {
    let parse =
        |s: &str| -> Vec<u32> { s.split('.').filter_map(|p| p.parse::<u32>().ok()).collect() };
    let l = parse(latest);
    let c = parse(current);
    for i in 0..l.len().max(c.len()) {
        let lv = l.get(i).copied().unwrap_or(0);
        let cv = c.get(i).copied().unwrap_or(0);
        if lv > cv {
            return true;
        }
        if lv < cv {
            return false;
        }
    }
    false
}

/// SSE endpoint — streams backend events to browser clients.
/// Events are filtered per-user: each user only receives events for their own
/// prompts, plus system-level events (connection status, queue updates).
async fn sse_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    // Auth check — SSE uses query param since EventSource can't set headers
    let mut hdrs = headers.clone();
    if let Some(token) = query.get("token") {
        // A token with bytes a header cannot carry can never be a real session
        // token, so it is skipped (the request stays anonymous) instead of
        // panicking the handler.
        if let Ok(value) = axum::http::HeaderValue::from_str(&format!("Bearer {token}")) {
            hdrs.insert(axum::http::header::AUTHORIZATION, value);
        }
    }
    let role = resolve_role(&state, &hdrs, &remote);
    if role == UserRole::Anonymous {
        return unauthorized_response("Authentication required");
    }
    // Only admins/moderators receive setup/download/install progress events.
    let is_staff = matches!(role, UserRole::Admin | UserRole::Moderator);

    // Resolve the username for this SSE connection (None = admin)
    let sse_username = resolve_username(&state, &hdrs, &remote);
    let prompt_queue = state.app.clone();

    // Build the initial burst — queue positions + last preview frame for any
    // prompt this user already has in flight (handles page refresh mid-gen).
    let initial_events: Vec<Result<Event, std::convert::Infallible>> = {
        let app = state.app.clone();
        let queue = app.prompt_queue.queue.read().unwrap();
        let total = queue.len();
        let mut evts = Vec::new();
        for (pos, (pid, _owner)) in queue.iter().enumerate() {
            if app.prompt_queue.is_owned_by(pid, &sse_username) {
                let json = serde_json::json!({
                    "event": "mooshie:queue_update",
                    "payload": {
                        "prompt_id": pid, "position": pos, "total": total,
                        "kind": app.prompt_queue.kind(pid),
                    }
                });
                evts.push(Ok(Event::default().data(json.to_string())));

                // Re-send last preview frame so the user sees the latest frame
                // immediately without waiting for the next ComfyUI preview tick.
                if let Some(temp_fn) = app
                    .last_preview_by_prompt
                    .read()
                    .unwrap()
                    .get(pid.as_str())
                    .cloned()
                {
                    let preview_json = serde_json::json!({
                        "event": "comfyui:preview",
                        "payload": { "temp_filename": temp_fn, "format": "jpeg", "prompt_id": pid }
                    });
                    evts.push(Ok(Event::default().data(preview_json.to_string())));
                }
            }
        }
        evts
    };

    let rx = state.app.event_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(move |result| {
        let sse_username = sse_username.clone();
        let prompt_queue = prompt_queue.clone();
        match result {
            Ok(evt) => {
                // Admin-only operation progress must not leak to regular users.
                if !is_staff && is_staff_only_event(&evt.event) {
                    return None;
                }
                // User-targeted events (e.g. llm:result / llm:error) must reach
                // only the requesting user, never every connected client.
                // `_target_user` is null for the admin connection.
                if let Some(target) = evt.payload.get("_target_user") {
                    let delivers = match target {
                        serde_json::Value::Null => sse_username.is_none(),
                        serde_json::Value::String(u) => Some(u.as_str()) == sse_username.as_deref(),
                        _ => false,
                    };
                    if !delivers {
                        return None;
                    }
                }
                // Resolve alias: translate ComfyUI's real prompt_id to our placeholder
                let raw_prompt_id = evt
                    .payload
                    .get("prompt_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let resolved_id = raw_prompt_id
                    .as_deref()
                    .map(|pid| prompt_queue.prompt_queue.resolve_alias(pid));

                // Filter by ownership using the resolved (placeholder) id
                if let Some(ref pid) = resolved_id {
                    if !prompt_queue.prompt_queue.is_owned_by(pid, &sse_username) {
                        return None; // Not this user's prompt — skip
                    }
                }

                // Replace prompt_id in payload with resolved placeholder so the
                // frontend sees the same ID it received from the generate response.
                let payload =
                    if let (Some(ref resolved), Some(ref raw)) = (&resolved_id, &raw_prompt_id) {
                        if resolved != raw {
                            let mut p = evt.payload.clone();
                            p["prompt_id"] = serde_json::Value::String(resolved.clone());
                            p
                        } else {
                            evt.payload
                        }
                    } else {
                        evt.payload
                    };

                // Strip the routing marker so it never reaches the client.
                let payload = {
                    let mut payload = payload;
                    if let Some(obj) = payload.as_object_mut() {
                        obj.remove("_target_user");
                    }
                    payload
                };

                let json = serde_json::json!({
                    "event": evt.event,
                    "payload": payload,
                });
                Some(Ok::<_, std::convert::Infallible>(
                    Event::default().data(json.to_string()),
                ))
            }
            Err(e) => {
                log::warn!(
                    "SSE stream lagged for user={}: {:?}",
                    sse_username.as_deref().unwrap_or("admin"),
                    e,
                );
                None
            }
        }
    });

    Sse::new(tokio_stream::iter(initial_events).chain(stream))
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("ping"),
        )
        .into_response()
}

/// Heartbeat — browser pings this to keep the backend alive.
/// Requires authentication so an unauthenticated LAN client cannot keep the
/// embedded server awake against the idle watchdog.
async fn heartbeat_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> StatusCode {
    if resolve_role(&state, &headers, &remote) == UserRole::Anonymous {
        return StatusCode::UNAUTHORIZED;
    }
    let mut hb = state.app.last_heartbeat.lock().await;
    *hb = std::time::Instant::now();
    StatusCode::OK
}

/// Heartbeat stop — browser sends this via sendBeacon on page unload.
async fn heartbeat_stop_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    req: axum::extract::Request,
) -> Response {
    let query = req.uri().query().unwrap_or("");
    let username = match resolve_username_with_query_token(&state, &headers, &remote, query) {
        Some(username) => username,
        None => return unauthorized_response("Authentication required"),
    };

    // If we've already switched to app mode, ignore the stop signal.
    if state
        .app
        .app_mode_active
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return StatusCode::OK.into_response();
    }

    // Cancel in-progress generation. Remote LAN users must only stop their own
    // prompts; localhost keeps the legacy browser-mode "stop everything" behavior.
    if !is_trusted_local_request(&state, &headers, &remote) {
        let _ = state.app.interrupt_user_prompts(username.as_deref()).await;
    } else {
        let _ = state.app.gpu_manager.interrupt(None).await;
    }
    StatusCode::OK.into_response()
}

/// Gallery thumbnail endpoint.
async fn thumbnail_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Path(filename): Path<String>,
    headers: HeaderMap,
    req: axum::extract::Request,
) -> Response {
    let filename = percent_encoding::percent_decode_str(&filename)
        .decode_utf8()
        .map(|s| s.into_owned())
        .unwrap_or(filename);

    if !is_single_safe_filename(&filename) {
        return (StatusCode::BAD_REQUEST, "Invalid filename").into_response();
    }

    // Parse optional ?size= and ?token= query params
    let query = req.uri().query().unwrap_or("");
    let max_size: u32 = query
        .split('&')
        .find_map(|p| p.strip_prefix("size="))
        .and_then(|s| s.parse().ok())
        .unwrap_or(256);

    // Try auth from headers first, then from ?token= query param (for <img> tags).
    let username = match resolve_username_with_query_token(&state, &headers, &remote, query) {
        Some(username) => username,
        None => return unauthorized_response("Authentication required"),
    };
    let gallery_dir = match user_gallery_dir(username.as_deref()) {
        Some(d) => d,
        None => {
            return (StatusCode::INTERNAL_SERVER_ERROR, "No gallery dir").into_response();
        }
    };

    let cache_control = crate::thumbnail_cache::cache_control_for_query(query);

    // Decoding a JXL and encoding WebP is CPU-bound. Run it off the async
    // runtime, like the full-image route, so a gallery page requesting dozens of
    // uncached thumbnails at once can't stall every other request on the server.
    let thumbnail = tokio::task::spawn_blocking(move || {
        commands::api::generate_thumbnail(&gallery_dir, &filename, max_size)
    })
    .await;
    match thumbnail {
        Ok(Ok(data)) => (
            StatusCode::OK,
            [
                ("content-type", "image/webp".to_string()),
                ("cache-control", cache_control.to_string()),
            ],
            data,
        )
            .into_response(),
        Ok(Err(e)) => (StatusCode::NOT_FOUND, format!("Thumbnail error: {}", e)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Thumbnail task failed: {}", e),
        )
            .into_response(),
    }
}

/// Serve a full-resolution gallery image (original PNG/JPEG with metadata intact).
async fn gallery_image_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Path(filename): Path<String>,
    headers: HeaderMap,
    req: axum::extract::Request,
) -> Response {
    let filename = percent_encoding::percent_decode_str(&filename)
        .decode_utf8()
        .map(|s| s.into_owned())
        .unwrap_or(filename);

    if !is_single_safe_filename(&filename) {
        return (StatusCode::BAD_REQUEST, "Invalid filename").into_response();
    }

    let query = req.uri().query().unwrap_or("");

    // Auth: try headers first, then ?token= query param.
    let username = match resolve_username_with_query_token(&state, &headers, &remote, query) {
        Some(username) => username,
        None => return unauthorized_response("Authentication required"),
    };
    let gallery_dir = match user_gallery_dir(username.as_deref()) {
        Some(d) => d,
        None => {
            return (StatusCode::INTERNAL_SERVER_ERROR, "No gallery dir").into_response();
        }
    };

    let file_path = gallery_dir.join(&filename);
    if filename.to_ascii_lowercase().ends_with(".mp4") {
        return crate::local_media::serve_video_file(
            &file_path,
            headers.get(axum::http::header::RANGE),
        )
        .await;
    }
    match tokio::fs::read(&file_path).await {
        Ok(data) => {
            let lower = filename.to_ascii_lowercase();
            // JXL: decode and transcode to lossless WebP so WebView2 / Chromium
            // (which don't ship with a JXL decoder) can still render the image.
            // The canonical `.jxl` file on disk is untouched.
            if lower.ends_with(".jxl") {
                // Suggest a `.webp` filename when the browser saves the image
                // (right-click → "Save Image As"). Without this, Edge silently
                // saves the file with the URL's `.jxl` extension even though
                // the bytes are WebP.
                let webp_filename = {
                    let stem = filename
                        .rsplit_once('.')
                        .map(|(s, _)| s)
                        .unwrap_or(&filename);
                    format!("{}.webp", stem)
                };
                let transcode = tokio::task::spawn_blocking(move || {
                    commands::api::transcode_jxl_to_webp(&data)
                })
                .await;
                return match transcode {
                    Ok(Ok(webp)) => (
                        StatusCode::OK,
                        [
                            ("content-type", "image/webp".to_string()),
                            ("cache-control", "no-cache".to_string()),
                            (
                                "content-disposition",
                                format!("inline; filename=\"{}\"", webp_filename),
                            ),
                        ],
                        webp,
                    )
                        .into_response(),
                    Ok(Err(e)) => (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("JXL transcode failed: {}", e),
                    )
                        .into_response(),
                    Err(e) => (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("JXL transcode task panicked: {}", e),
                    )
                        .into_response(),
                };
            }

            let content_type = if lower.ends_with(".webp") {
                "image/webp"
            } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
                "image/jpeg"
            } else {
                "image/png"
            };
            (
                StatusCode::OK,
                [
                    ("content-type", content_type.to_string()),
                    ("cache-control", "no-cache".to_string()),
                ],
                data,
            )
                .into_response()
        }
        Err(_) => (StatusCode::NOT_FOUND, "Image not found").into_response(),
    }
}

/// Serve a produced export by basename out of the export temp dir.
///
/// Browser mode runs the encode on the server, so Download has to fetch the
/// bytes back. Basename only, and only from that one directory - a path with
/// any separator in it is rejected outright rather than normalised.
async fn export_download_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Path(filename): Path<String>,
    headers: HeaderMap,
    req: axum::extract::Request,
) -> Response {
    if !is_single_safe_filename(&filename) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    // Same gate as the gallery endpoints: this is a plain `<a href>` download,
    // so a `?token=` query param is accepted alongside the Authorization header.
    let query = req.uri().query().unwrap_or("");
    let username = match resolve_username_with_query_token(&state, &headers, &remote, query) {
        Some(username) => username,
        None => return unauthorized_response("Authentication required"),
    };
    // Each LAN user only ever sees their own exports.
    let Some(dir) = crate::commands::video_export::export_dir_for(username.as_deref()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let path = dir.join(&filename);
    // Vet the directory the way the export writer does: the root sits in the
    // shared temp dir under a fixed name, so another local account could have
    // pre-created it (or a level under it) as a symlink or a directory it owns.
    // The file itself must be a regular file, never a symlink.
    let vetted = tokio::task::spawn_blocking({
        let dir = dir.clone();
        let path = path.clone();
        move || {
            let root = crate::commands::video_export::export_temp_dir();
            crate::commands::video_export::ensure_private_export_dir(&root, &dir)?;
            std::fs::symlink_metadata(&path).map(|meta| meta.file_type().is_file())
        }
    })
    .await;
    if !matches!(vetted, Ok(Ok(true))) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = if filename.ends_with(".gif") {
        "image/gif"
    } else if filename.ends_with(".webp") {
        "image/webp"
    } else if filename.ends_with(".mp4") {
        "video/mp4"
    } else {
        // AVIF is the fallback arm for the same reason run_export's is: it is the
        // recommended format, so an unexpected extension lands on it.
        "image/avif"
    };
    (
        StatusCode::OK,
        [
            (axum::http::header::CONTENT_TYPE, mime.to_string()),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        bytes,
    )
        .into_response()
}

/// Serve an ephemeral temp image (written by the WS handler for SSE delivery).
/// After serving, the temp file is deleted to free space.
async fn temp_image_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Path(filename): Path<String>,
    headers: HeaderMap,
    req: axum::extract::Request,
) -> Response {
    // Auth check (same as thumbnail handler)
    let query = req.uri().query().unwrap_or("");
    if resolve_username_with_query_token(&state, &headers, &remote, query).is_none() {
        return unauthorized_response("Authentication required");
    }

    match crate::temp_images::load(&filename) {
        Some(data) => {
            let lower = filename.to_ascii_lowercase();
            let want_webp = query.split('&').any(|p| p == "format=webp");
            let want_raw = query.split('&').any(|p| p == "raw=true");

            // JXL has no native browser support on WebView2 / Chromium. Transcode
            // on request (or unconditionally for JXL in all current browsers).
            // Skip transcoding when ?raw=true is requested (for gallery save).
            if !want_raw && (lower.ends_with(".jxl") || want_webp) {
                let needs_transcode =
                    lower.ends_with(".jxl") || (want_webp && !lower.ends_with(".webp"));
                if needs_transcode {
                    let transcode = tokio::task::spawn_blocking(move || {
                        commands::api::transcode_jxl_to_webp(&data)
                    })
                    .await;
                    return match transcode {
                        Ok(Ok(webp)) => (
                            StatusCode::OK,
                            [
                                ("content-type", "image/webp".to_string()),
                                ("cache-control", "no-store".to_string()),
                            ],
                            webp,
                        )
                            .into_response(),
                        Ok(Err(e)) => (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("JXL transcode failed: {}", e),
                        )
                            .into_response(),
                        Err(e) => (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("JXL transcode task panicked: {}", e),
                        )
                            .into_response(),
                    };
                }
            }

            let content_type = if lower.ends_with(".png") {
                "image/png"
            } else if lower.ends_with(".webp") {
                "image/webp"
            } else if lower.ends_with(".jxl") {
                "image/jxl"
            } else {
                "image/jpeg"
            };
            // Don't delete immediately — the image may be needed later for
            // save_to_gallery_temp.  Periodic cleanup handles expiry.
            (
                StatusCode::OK,
                [
                    ("content-type", content_type.to_string()),
                    ("cache-control", "no-store".to_string()),
                ],
                data,
            )
                .into_response()
        }
        None => (StatusCode::NOT_FOUND, "Temp image not found").into_response(),
    }
}

/// Embed metadata into an existing temp image and return a new temp filename.
/// Avoids the slow JSON number-array round-trip: the image bytes stay on the
/// server side; only the compact metadata JSON crosses the wire.
async fn embed_temp_metadata_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return unauthorized_response("Authentication required");
    }

    let args: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return (StatusCode::BAD_REQUEST, "Invalid JSON").into_response(),
    };

    let temp_filename = match args["tempFilename"].as_str() {
        Some(f) => f,
        None => return (StatusCode::BAD_REQUEST, "Missing tempFilename").into_response(),
    };

    let metadata: std::collections::HashMap<String, String> =
        match serde_json::from_value(args["metadata"].clone()) {
            Ok(m) => m,
            Err(_) => return (StatusCode::BAD_REQUEST, "Invalid metadata").into_response(),
        };

    let _ = args.get("metadataMode");

    let bytes = match crate::temp_images::load(temp_filename) {
        Some(b) => b,
        None => return (StatusCode::NOT_FOUND, "Temp image not found").into_response(),
    };

    let embed_mode = crate::metadata::MetadataMode::Both;
    let detected_format = crate::metadata::detect_format(&bytes);

    // A NovelAI PNG is never re-encoded. This endpoint exists so a browser
    // right-click "Copy Image" carries our metadata, but NovelAI's own chunks
    // and stealth alpha are worth more here: they are what its site reads, and
    // the app reads them back too. Re-encoding would lose both, so the image
    // only gains the MooshieUI marker chunk, and an already marked one is
    // handed back as-is.
    if matches!(detected_format, crate::metadata::ImageFormat::Png)
        && crate::metadata::png_carries_novelai_metadata(&bytes)
    {
        let marked = crate::metadata::mark_novelai_png(&bytes, &metadata);
        if marked == bytes {
            log::info!("embed_temp_metadata: NovelAI PNG already marked, keeping it");
            let json = serde_json::json!({ "tempFilename": temp_filename });
            return axum::Json(json).into_response();
        }
        log::info!(
            "embed_temp_metadata: keeping NovelAI PNG bytes, adding only the MooshieUI marker"
        );
        return match crate::temp_images::save(&marked, "png") {
            Some(new_filename) => {
                axum::Json(serde_json::json!({ "tempFilename": new_filename })).into_response()
            }
            None => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to save embedded image",
            )
                .into_response(),
        };
    }

    let (embedded, out_ext) = match detected_format {
        crate::metadata::ImageFormat::Jxl => {
            match crate::metadata::embed_jxl_metadata(&bytes, &metadata) {
                Ok(b) => (b, "jxl"),
                Err(e) => {
                    log::warn!("embed_temp_metadata (JXL) failed: {}", e);
                    return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
                }
            }
        }
        crate::metadata::ImageFormat::WebP => {
            match crate::metadata::embed_webp_metadata(&bytes, &metadata, embed_mode) {
                Ok(b) => (b, "webp"),
                Err(e) => {
                    log::warn!("embed_temp_metadata (WebP) failed: {}", e);
                    return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
                }
            }
        }
        _ => match crate::metadata::embed_png_metadata(&bytes, &metadata, embed_mode) {
            Ok(b) => (b, "png"),
            Err(e) => {
                log::warn!("embed_temp_metadata (PNG) failed: {}", e);
                return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
            }
        },
    };

    match crate::temp_images::save(&embedded, out_ext) {
        Some(new_filename) => {
            let json = serde_json::json!({ "tempFilename": new_filename });
            axum::Json(json).into_response()
        }
        None => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to save embedded image",
        )
            .into_response(),
    }
}

/// GPU stats handler — returns nvidia-smi data merged with worker statuses.
async fn gpu_stats_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return unauthorized_response("Authentication required");
    }

    match crate::commands::api::get_gpu_stats_inner(&state.app).await {
        Ok(mut stats) => {
            if role != UserRole::Admin {
                for gpu in &mut stats {
                    if let Some(ref mut w) = gpu.worker {
                        w.remote_url = None;
                    }
                }
            }
            axum::Json(stats).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to get GPU stats: {}", e),
        )
            .into_response(),
    }
}

/// Animadex API proxy — characters search/facets only.
async fn animadex_proxy_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(path): Path<String>,
    uri: axum::http::Uri,
) -> Response {
    if !proxy_request_authed(&state, &headers, &remote, uri.query().unwrap_or("")) {
        return unauthorized_response("Authentication required");
    }
    // The session token rides in `?token=` for `<img>`-style callers; it must
    // not be forwarded to the third-party host.
    let query = uri.query().map(query_without_token);
    let Some(target_url) = commands::api::animadex_proxy_url(&path, query.as_deref()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match state.app.http_client.get(target_url).send().await {
        Ok(resp) => {
            let status = resp.status();
            let content_type = resp
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .cloned();
            let body = match resp.bytes().await {
                Ok(b) => b,
                Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
            };
            let mut response = (status, body).into_response();
            response.headers_mut().insert(
                axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
                "*".parse().unwrap(),
            );
            if let Some(ct) = content_type {
                response
                    .headers_mut()
                    .insert(axum::http::header::CONTENT_TYPE, ct);
            }
            response
        }
        Err(_) => StatusCode::BAD_GATEWAY.into_response(),
    }
}

/// CDN proxy handler — fetches assets from cdn.mooshieblob.com and forwards
/// them to the browser with CORS headers so in-browser mode works correctly.
/// Only proxies from the hardcoded CDN origin; this is NOT an open proxy.
async fn cdn_proxy_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(path): Path<String>,
    uri: axum::http::Uri,
) -> Response {
    if !proxy_request_authed(&state, &headers, &remote, uri.query().unwrap_or("")) {
        return unauthorized_response("Authentication required");
    }
    let mut target_url = format!("https://cdn.mooshieblob.com/{}", path);
    if let Some(query) = uri.query().map(query_without_token) {
        if !query.is_empty() {
            target_url.push('?');
            target_url.push_str(&query);
        }
    }
    match state.app.http_client.get(&target_url).send().await {
        Ok(resp) => {
            let status = resp.status();
            let content_type = resp
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .cloned();
            let body = match resp.bytes().await {
                Ok(b) => b,
                Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
            };
            let mut response = (status, body).into_response();
            response.headers_mut().insert(
                axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
                "*".parse().unwrap(),
            );
            if let Some(ct) = content_type {
                response
                    .headers_mut()
                    .insert(axum::http::header::CONTENT_TYPE, ct);
            }
            response
        }
        Err(_) => StatusCode::BAD_GATEWAY.into_response(),
    }
}

/// Generic command handler — proxies IPC commands via HTTP POST.
///
/// The frontend sends `POST /internal-api/{command}` with a JSON body
/// containing the command arguments. We deserialize them and dispatch
/// to the same underlying functions the Tauri commands use.
async fn command_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Path(command): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let args: serde_json::Value = if body.is_empty() {
        serde_json::json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => {
                return (StatusCode::BAD_REQUEST, format!("Invalid JSON: {}", e)).into_response();
            }
        }
    };

    // Auth enforcement
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return unauthorized_response("Authentication required. Please log in.");
    }
    let required = min_role_for_command(&command);
    let allowed = match required {
        UserRole::Admin => role == UserRole::Admin,
        UserRole::Moderator => role == UserRole::Admin || role == UserRole::Moderator,
        _ => true,
    };
    if !allowed {
        return forbidden_response("You do not have permission for this action.");
    }

    // Model Hub commands require explicit access for regular users
    if is_modelhub_command(&command) && role == UserRole::User {
        let has_access = extract_token(&headers)
            .and_then(|t| state.auth.validate_token(&t))
            .and_then(|u| state.auth.get_modelhub_access(&u))
            .unwrap_or(false);
        if !has_access {
            return forbidden_response("You do not have access to the Model Hub. Ask an admin or moderator to enable it for your account.");
        }
    }

    // Resolve username for per-user gallery isolation
    let username = resolve_username(&state, &headers, &remote);

    // Track last-activity for online/offline status
    if let Some(ref u) = username {
        state.auth.touch_activity(u);
    }

    // A GUI action (opening a file explorer) only makes sense when the browser
    // client is on the same machine as the server: localhost-only web mode, or a
    // localhost request on a LAN-enabled server. A remote LAN client must never
    // pop a window on the operator's screen.
    let caller_is_local = is_trusted_local_request(&state, &headers, &remote);

    match dispatch_command(
        state.app.clone(),
        &state.auth,
        &command,
        &args,
        username.as_deref(),
        role,
        caller_is_local,
    )
    .await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

/// Dispatch a command by name to the appropriate handler function.
///
/// This is the central routing table that maps command names to their
/// implementations. Each command extracts its arguments from the JSON body.
///
/// `username` is `Some("bob")` for authenticated LAN users, `None` for admin/localhost.
/// Gallery commands use this to isolate per-user image storage.
fn ensure_prompt_owned(
    state: &AppState,
    prompt_id: &str,
    username: Option<&str>,
) -> Result<(), String> {
    let caller = username.map(str::to_string);
    if state.prompt_queue.is_owned_by(prompt_id, &caller) {
        Ok(())
    } else {
        Err("Prompt does not belong to the current user".to_string())
    }
}

/// Admin commands that take a raw host path from the client. The browser UI
/// never sends one (they follow a native file dialog, which only the desktop
/// window has), so only a caller on this PC may use them: an admin password
/// stolen over LAN or the internet must not turn into arbitrary file access.
/// An empty `set_gallery_path` (reset to the default folder) stays allowed.
fn takes_host_path(command: &str, args: &serde_json::Value) -> bool {
    match command {
        "save_text_file"
        | "save_image_file"
        | "upload_image"
        | "read_image_metadata_path"
        | "import_image_directory" => true,
        "set_gallery_path" => !args["path"].as_str().unwrap_or("").trim().is_empty(),
        _ => false,
    }
}

async fn dispatch_command(
    state: Arc<AppState>,
    auth: &Arc<AuthState>,
    command: &str,
    args: &serde_json::Value,
    username: Option<&str>,
    caller_role: UserRole,
    caller_is_local: bool,
) -> Result<serde_json::Value, String> {
    if !caller_is_local && takes_host_path(command, args) {
        return Err("This action only works on the PC running MooshieUI.".to_string());
    }
    match command {
        // --- Config ---
        "get_config" => {
            let mut value = {
                let config = state.config.read().await;
                // Operator secrets are for the instance admin only; moderators
                // get the same redacted view as every other account.
                let include_secrets = caller_role == UserRole::Admin;
                crate::config::config_to_client_json(&config, include_secrets)
                    .map_err(|e| e.to_string())?
            };
            // A named account uses its own NovelAI key, so it must be told
            // about its own key and never about the host's.
            if let Some(user) = username {
                scrub_nai_key_for_user(&mut value, crate::user_secrets::has_nai_key(user));
            }
            Ok(value)
        }
        "update_config" => {
            let mut new_config: crate::config::AppConfig =
                serde_json::from_value(args["config"].clone())
                    .map_err(|e| format!("Invalid config: {}", e))?;
            config::normalize_config_fields(&mut new_config);
            config::validate_gpu_workers(&new_config.gpu_workers)?;
            let mut current = state.config.write().await;
            preserve_config_secrets_for_role(&mut new_config, &current, caller_role);
            config::validate_civitai_proxy(new_config.civitai_proxy.as_deref())?;
            config::save_config(&new_config)?;
            state.trust_localhost.store(
                config::local_trust_enabled(new_config.trust_localhost),
                std::sync::atomic::Ordering::SeqCst,
            );
            let upnp_enabled = new_config.upnp_enabled;
            let saved_config = new_config.clone();
            *current = new_config;
            drop(current);
            crate::comfyui::process::sync_gpu_workers_after_config_update(&state, &saved_config)
                .await;
            crate::lan_upnp::sync(upnp_enabled);
            Ok(serde_json::json!(null))
        }
        "check_attention_backend" => {
            let status = crate::commands::api::check_attention_backend_core(&state)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(&status).map_err(|e| e.to_string())
        }
        "get_compute_capability" => {
            let cc = crate::commands::api::detect_compute_capability_pub().await;
            serde_json::to_value(cc).map_err(|e| e.to_string())
        }
        "install_attention_backend" => {
            let backend = args["backend"]
                .as_str()
                .ok_or("Missing backend")?
                .to_string();
            let bcast = state.clone();
            crate::commands::api::install_attention_backend_core(&state, backend, move |msg| {
                bcast.broadcast("attention:install_progress", serde_json::json!(msg));
            })
            .await
            .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "switch_to_app_mode" => {
            #[cfg(not(feature = "desktop"))]
            {
                return Err("switch_to_app_mode is only available in desktop mode".into());
            }
            #[cfg(feature = "desktop")]
            {
                // Step 1: Save config while still holding the write lock. Saving
                // a snapshot after dropping it lets a concurrent `update_config`
                // land in between and then be overwritten on disk by this
                // older copy.
                {
                    let mut cfg = state.config.write().await;
                    cfg.browser_mode = false;
                    config::save_config(&cfg)?;
                }

                // Step 2: Disarm heartbeat watchdog
                state
                    .app_mode_active
                    .store(true, std::sync::atomic::Ordering::SeqCst);

                // Step 2b: Drop the WebSocket tasks browser mode started. They
                // are headless (SSE broadcast only), and a live task makes the
                // desktop connect (start_comfyui after the reload) return early,
                // so the app window would never receive generation events.
                crate::comfyui::websocket::disconnect_websocket(&state)
                    .await
                    .map_err(|e| e.to_string())?;
                for worker in state.gpu_manager.workers_snapshot() {
                    if let Some(h) = worker.ws_handle.lock().await.take() {
                        h.abort();
                    }
                }

                // Step 3: Show the existing hidden Tauri window.
                let handle_guard = state.app_handle.lock().await;
                if let Some(ref app_handle) = *handle_guard {
                    use tauri::Manager;
                    if let Some(win) = app_handle.get_webview_window("main") {
                        let _ = win.eval("location.reload()");
                        let _ = win.show();
                        let _ = win.unminimize();
                        let _ = win.set_focus();
                        log::info!("switch_to_app_mode: reloaded and showed existing window");
                    } else {
                        log::error!("switch_to_app_mode: no 'main' window found");
                        return Err("No app window found — please restart the application".into());
                    }
                } else {
                    log::error!("switch_to_app_mode: AppHandle not available");
                    return Err("AppHandle not available — please restart the application".into());
                }

                Ok(serde_json::json!(null))
            }
        }
        "get_gallery_path" => {
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            Ok(serde_json::json!(dir.to_string_lossy()))
        }

        // --- Server ---
        "check_setup" => {
            let cfg = state.config.read().await;
            Ok(serde_json::json!(cfg.setup_complete))
        }
        "get_install_path" => {
            // Read-only: return the host's resolved data directory.
            let dir = config::app_data_dir()
                .ok_or_else(|| "Cannot determine install path".to_string())?;
            Ok(serde_json::json!(dir.to_string_lossy()))
        }
        "detect_model_directories" => {
            // Read-only: scan the host filesystem for existing AI model dirs.
            #[cfg(feature = "desktop")]
            {
                let dirs = crate::setup::scan_model_directories_pub();
                return serde_json::to_value(dirs).map_err(|e| e.to_string());
            }
            #[cfg(not(feature = "desktop"))]
            // Server-only build: setup scanning is a desktop facility; return empty.
            Ok(serde_json::json!([]))
        }
        "check_server_health" => {
            let stats = state
                .get_system_stats_info()
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(stats).map_err(|e| e.to_string())
        }
        "start_comfyui" => {
            use crate::comfyui::process::{self, StartResult, WaitReadyOutcome};
            use crate::comfyui::websocket;
            let (result, launch_gen) = process::start_comfyui_process_with_generation(&state)
                .await
                .map_err(|e| e.to_string())?;
            let event_tx = state.event_tx.clone();
            match result {
                StartResult::AlreadyRunning => {
                    // Connect websocket so progress events flow to SSE
                    if let Err(e) = websocket::connect_websocket_headless(&state, event_tx).await {
                        log::error!("Failed to connect WebSocket (headless): {}", e);
                    }
                    state.broadcast("comfyui:server_ready", serde_json::json!(null));
                    Ok(serde_json::json!("already_running"))
                }
                StartResult::Spawned => {
                    let state_clone = state.clone();
                    tokio::spawn(async move {
                        let configured_worker_mode = {
                            let config = state_clone.config.read().await;
                            process::uses_configured_gpu_workers(&config)
                        };
                        if configured_worker_mode {
                            process::wait_all_workers_ready(&state_clone, 120).await;

                            let mut ready_any = false;
                            for worker in state_clone.gpu_manager.workers_snapshot() {
                                let status = *worker.status.read().await;
                                if status != crate::comfyui::gpu_manager::WorkerStatus::Idle {
                                    continue;
                                }
                                ready_any = true;
                                if let Err(e) = websocket::connect_websocket_for_worker(
                                    &state_clone,
                                    &worker,
                                    event_tx.clone(),
                                )
                                .await
                                {
                                    log::error!("Worker {} WebSocket failed: {}", worker.id, e);
                                }
                            }

                            if ready_any {
                                let _ = event_tx.send(crate::state::BroadcastEvent {
                                    event: "comfyui:server_ready".to_string(),
                                    payload: serde_json::json!(null),
                                });
                            } else {
                                let err_str = "No configured GPU workers became ready".to_string();
                                log::error!("{}", err_str);
                                let port = state_clone.config.read().await.server_port;
                                let _ = event_tx.send(crate::state::BroadcastEvent {
                                    event: "comfyui:server_error".to_string(),
                                    payload: crate::comfyui::nodes::server_error_payload(
                                        &err_str, port,
                                    ),
                                });
                            }
                            return;
                        }
                        match process::wait_for_ready_for_generation(&state_clone, 120, launch_gen)
                            .await
                        {
                            Ok(WaitReadyOutcome::Ready) => {
                                log::info!("ComfyUI server is ready (browser mode)");
                                // Connect websocket so progress events flow to SSE
                                if let Err(e) = websocket::connect_websocket_headless(
                                    &state_clone,
                                    event_tx.clone(),
                                )
                                .await
                                {
                                    log::error!("Failed to connect WebSocket (headless): {}", e);
                                }
                                let _ = event_tx.send(crate::state::BroadcastEvent {
                                    event: "comfyui:server_ready".to_string(),
                                    payload: serde_json::json!(null),
                                });
                            }
                            Ok(WaitReadyOutcome::Superseded) => {}
                            Err(e) => {
                                let err_str = e.to_string();
                                log::error!("ComfyUI failed to become ready: {}", err_str);
                                let port = state_clone.config.read().await.server_port;
                                let _ = event_tx.send(crate::state::BroadcastEvent {
                                    event: "comfyui:server_error".to_string(),
                                    payload: crate::comfyui::nodes::server_error_payload(
                                        &err_str, port,
                                    ),
                                });
                            }
                        }
                    });
                    Ok(serde_json::json!("spawned"))
                }
                StartResult::Skipped => {
                    // Remote mode — connect websocket directly
                    if let Err(e) = websocket::connect_websocket_headless(&state, event_tx).await {
                        log::error!("Failed to connect WebSocket (headless): {}", e);
                    }
                    state.broadcast("comfyui:server_ready", serde_json::json!(null));
                    Ok(serde_json::json!("skipped"))
                }
            }
        }
        "stop_comfyui" => {
            crate::comfyui::process::stop_comfyui_process(&state)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "kill_port_process" => {
            let port = state.config.read().await.server_port;
            crate::comfyui::process::stop_comfyui_process(&state)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(port))
        }
        "connect_ws" => {
            use crate::comfyui::websocket;
            let event_tx = state.event_tx.clone();
            websocket::connect_websocket_headless(&state, event_tx)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "disconnect_ws" => {
            crate::comfyui::websocket::disconnect_websocket(&state)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }

        // --- API proxy commands (forwarded to ComfyUI backend) ---
        "get_models" => {
            let category = args["category"].as_str().unwrap_or("checkpoints");
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let result = state
                .get_models_list_for_worker(category, worker_id)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(result))
        }
        "list_model_architectures" => Ok(serde_json::json!(crate::architectures::list())),
        "get_samplers" => {
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let result = state
                .get_samplers_and_schedulers_for_worker(worker_id)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "get_embeddings" => {
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let result = state
                .get_embeddings_list_for_worker(worker_id)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(result))
        }
        "get_gpu_workers" => {
            let include_remote_url = caller_role == UserRole::Admin;
            let workers =
                crate::commands::api::get_gpu_workers_inner(&state, include_remote_url).await;
            serde_json::to_value(workers).map_err(|e| e.to_string())
        }
        "test_remote_worker" => {
            let url = args["url"].as_str().ok_or("Missing url")?;
            let auth_token = args
                .get("authToken")
                .or_else(|| args.get("auth_token"))
                .and_then(|v| v.as_str());
            let result = crate::commands::api::test_remote_worker_inner(&state, url, auth_token)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "parse_colab_pairing" => {
            let raw = args["raw"].as_str().ok_or("Missing raw")?;
            let result = crate::commands::colab::parse_colab_pairing_input(raw)
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "get_colab_worker_status" => {
            let worker_id = args
                .get("workerId")
                .or_else(|| args.get("worker_id"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32)
                .ok_or("Missing workerId")?;
            let result = crate::commands::colab::get_colab_worker_status_inner(&state, worker_id)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "set_colab_idle_timeout" => {
            let worker_id = args
                .get("workerId")
                .or_else(|| args.get("worker_id"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32)
                .ok_or("Missing workerId")?;
            let idle_shutdown_minutes = args
                .get("idleShutdownMinutes")
                .or_else(|| args.get("idle_shutdown_minutes"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32)
                .ok_or("Missing idleShutdownMinutes")?;
            let result = crate::commands::colab::set_colab_idle_timeout_inner(
                &state,
                worker_id,
                idle_shutdown_minutes,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "stop_colab_worker" => {
            let worker_id = args
                .get("workerId")
                .or_else(|| args.get("worker_id"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32)
                .ok_or("Missing workerId")?;
            crate::commands::colab::stop_colab_worker_inner(&state, worker_id)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::Value::Null)
        }
        "reconnect_gpu_worker" => {
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32)
                .ok_or("Missing workerId")?;
            let mut result = crate::commands::api::reconnect_gpu_worker_inner(&state, worker_id)
                .await
                .map_err(|e| e.to_string())?;
            if caller_role != UserRole::Admin {
                result.remote_url = None;
            }
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "get_queue" => {
            // Aggregate queues from ready GPU workers so the frontend reconciler
            // can see prompts regardless of which worker is executing them.
            use crate::comfyui::gpu_manager::WorkerStatus;
            let mut running: Vec<serde_json::Value> = Vec::new();
            let mut pending: Vec<serde_json::Value> = Vec::new();
            for worker in state.gpu_manager.workers_snapshot() {
                let status = *worker.status.read().await;
                if !matches!(status, WorkerStatus::Idle | WorkerStatus::Running) {
                    continue;
                }
                let url = format!("{}/queue", worker.base_url());
                if let Ok(resp) = worker
                    .apply_auth(
                        state
                            .http_client
                            .get(&url)
                            .timeout(std::time::Duration::from_secs(3)),
                    )
                    .send()
                    .await
                {
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        if let Some(arr) = val.get("queue_running").and_then(|v| v.as_array()) {
                            running.extend(arr.iter().cloned());
                        }
                        if let Some(arr) = val.get("queue_pending").and_then(|v| v.as_array()) {
                            pending.extend(arr.iter().cloned());
                        }
                    }
                }
            }
            // Resolve aliases: replace real ComfyUI prompt IDs with the
            // placeholder gen-* IDs the frontend knows about.
            let resolve = |entries: &mut Vec<serde_json::Value>| {
                for entry in entries.iter_mut() {
                    // ComfyUI queue entries are arrays: [index, prompt_id, ...]
                    if let Some(arr) = entry.as_array_mut() {
                        if let Some(pid) = arr.get(1).and_then(|v| v.as_str()) {
                            let resolved = state.prompt_queue.resolve_alias(pid);
                            if resolved != pid {
                                arr[1] = serde_json::Value::String(resolved);
                            }
                        }
                    }
                }
            };
            resolve(&mut running);
            resolve(&mut pending);

            // Regular LAN users must not see other users' prompt ids from the
            // shared ComfyUI queue. Admins/moderators keep the global view.
            let caller = username.map(str::to_string);
            let is_privileged = match username {
                None => true,
                Some(u) => matches!(
                    auth.get_account_role(u).as_deref(),
                    Some("admin") | Some("moderator")
                ),
            };
            if !is_privileged {
                running.retain(|entry| {
                    entry
                        .as_array()
                        .and_then(|a| a.get(1))
                        .and_then(|v| v.as_str())
                        .is_some_and(|pid| state.prompt_queue.is_owned_by(pid, &caller))
                });
                pending.retain(|entry| {
                    entry
                        .as_array()
                        .and_then(|a| a.get(1))
                        .and_then(|v| v.as_str())
                        .is_some_and(|pid| state.prompt_queue.is_owned_by(pid, &caller))
                });
            }

            // Include tracked placeholders that haven't been submitted to a
            // ComfyUI worker yet (background submission in flight, or held in
            // the fair queue). Without this, the frontend reconciler falsely
            // concludes these prompts have vanished and clears them
            // immediately after the user clicks generate.
            let known: std::collections::HashSet<String> = running
                .iter()
                .chain(pending.iter())
                .filter_map(|e| {
                    e.as_array()
                        .and_then(|a| a.get(1))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                })
                .collect();
            let tracked: Vec<String> = {
                let q = state.prompt_queue.queue.read().unwrap();
                q.iter()
                    .filter(|(_, owner)| is_privileged || *owner == caller)
                    .map(|(pid, _)| pid.clone())
                    .collect()
            };
            const SUBMISSION_SHIELD_SECS: u64 = 120;
            for pid in tracked {
                if !known.contains(&pid) {
                    // Shield unreconciled placeholders only while submission is
                    // still in flight. If submit_prompt hangs past this window,
                    // drop the synthetic entry so the frontend reconciler can
                    // surface "generation lost" instead of staying on Preparing.
                    if pid.starts_with("gen-")
                        && !state.prompt_queue.is_placeholder_bound(&pid)
                        && state
                            .prompt_queue
                            .insert_age_secs(&pid)
                            .is_some_and(|age| age > SUBMISSION_SHIELD_SECS)
                    {
                        continue;
                    }
                    pending.push(serde_json::json!([0, pid, {}, {}, []]));
                }
            }

            // Build ordered queue positions from our internal fair-queue tracker.
            // This is separate from ComfyUI's queue and reflects round-robin ordering.
            let queue_positions: Vec<serde_json::Value> = {
                let queue = state.prompt_queue.queue.read().unwrap();
                queue
                    .iter()
                    .enumerate()
                    .filter(|(_, (id, _))| {
                        is_privileged || state.prompt_queue.is_owned_by(id, &caller)
                    })
                    .map(|(pos, (id, owner))| {
                        if is_privileged {
                            serde_json::json!({
                                "prompt_id": id,
                                "position": pos,
                                "username": owner,
                            })
                        } else {
                            serde_json::json!({
                                "prompt_id": id,
                                "position": pos,
                            })
                        }
                    })
                    .collect()
            };
            Ok(serde_json::json!({
                "queue_running": running,
                "queue_pending": pending,
                "queue_positions": queue_positions,
            }))
        }
        "get_history" => {
            let prompt_id = args["promptId"].as_str().ok_or("Missing promptId")?;
            ensure_prompt_owned(&state, prompt_id, username)?;
            let result = state
                .get_history_for(prompt_id)
                .await
                .map_err(|e| e.to_string())?;
            Ok(result)
        }
        "recover_prompt_outputs" => {
            // Return cached output temp filenames for a prompt whose SSE events
            // were dropped (e.g. during a client reconnect).  The cleanup reactor
            // populates output_image_cache whenever it sees a comfyui:output_image
            // broadcast — so even if the SSE client missed the event, the image
            // temp file was already saved.
            let prompt_id = args["promptId"].as_str().ok_or("Missing promptId")?;
            ensure_prompt_owned(&state, prompt_id, username)?;
            let ids = state.prompt_queue.related_ids(prompt_id);
            let mut cached = Vec::new();
            {
                // Read without removing so a later reconcile pass can retry
                // recovery if the client's image fetch fails. The entries are
                // cleaned up by the TEMP_EVENT_CACHE_TTL reactor, so leaving
                // them in place does not leak.
                let outputs = state.output_image_cache.read().unwrap();
                for id in &ids {
                    if let Some(files) = outputs.get(id) {
                        cached.extend(files.iter().cloned());
                    }
                }
            }
            let mut seen = std::collections::HashSet::new();
            cached.retain(|f| seen.insert(f.clone()));
            // Return every cached output. Recovery only runs when the client
            // received zero images, so a Hires Fix prompt (pre-upscale +
            // refined) must yield both here rather than only the last.
            let images: Vec<serde_json::Value> = cached
                .into_iter()
                .map(|f| serde_json::json!({ "temp_filename": f }))
                .collect();
            Ok(serde_json::json!({ "images": images }))
        }
        "interrupt_generation" => {
            if let Some(prompt_id) = args["promptId"].as_str() {
                ensure_prompt_owned(&state, prompt_id, username)?;
                state
                    .interrupt_prompt(Some(prompt_id))
                    .await
                    .map_err(|e| e.to_string())?;
            } else {
                state
                    .interrupt_user_prompts(username)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Ok(serde_json::json!(null))
        }
        "clear_all_queues" => {
            // 1. Drain held prompts and cancel them so their background tasks exit cleanly
            let held_prompts: Vec<crate::state::HeldPrompt> = {
                let mut held = state.prompt_queue.held.lock().unwrap();
                held.drain(..).collect()
            };
            for hp in held_prompts {
                let mut result = hp.result.lock().await;
                *result = Some(Err("Queue cleared by admin".to_string()));
                hp.submitted.notify_one();
            }

            // 2. Interrupt all currently running workers
            let _ = state.gpu_manager.interrupt(None).await;

            // 3. Delete all pending items from each eligible ComfyUI worker queue
            //    (skip sleeping on-demand workers so queue clearing never wakes them).
            for worker in state.gpu_manager.workers_snapshot() {
                let status = *worker.status.read().await;
                if worker.is_on_demand()
                    && status != crate::comfyui::gpu_manager::WorkerStatus::Running
                {
                    continue;
                }
                let queue_url = format!("{}/queue", worker.base_url());
                if let Ok(resp) = worker
                    .apply_auth(state.http_client.get(&queue_url))
                    .send()
                    .await
                {
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        let mut pending_ids: Vec<String> = Vec::new();
                        if let Some(arr) = val.get("queue_pending").and_then(|v| v.as_array()) {
                            for item in arr {
                                if let Some(pid) = item
                                    .as_array()
                                    .and_then(|a| a.get(1))
                                    .and_then(|v| v.as_str())
                                {
                                    pending_ids.push(pid.to_string());
                                }
                            }
                        }
                        if !pending_ids.is_empty() {
                            let _ = worker
                                .apply_auth(
                                    state
                                        .http_client
                                        .post(format!("{}/queue", worker.base_url()))
                                        .json(&serde_json::json!({ "delete": pending_ids })),
                                )
                                .send()
                                .await;
                        }
                    }
                }
            }

            // 4. Clear the internal queue tracking
            state.prompt_queue.clear_all();

            // 5. Wake the drain reactor so it sees the empty held list
            state.prompt_queue.drain_notify.notify_one();

            // 6. Broadcast empty queue state and a clear event to all clients
            state.broadcast_queue_positions();
            state.broadcast("mooshie:queue_cleared", serde_json::json!({}));

            Ok(serde_json::json!(null))
        }
        "get_client_id" => Ok(serde_json::json!(state.client_id)),

        // --- Gallery (per-user isolated in LAN mode) ---
        "list_gallery_images" => {
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            if !dir.exists() {
                return Ok(serde_json::json!([]));
            }
            let mut files: Vec<_> = std::fs::read_dir(&dir)
                .map_err(|e| e.to_string())?
                .filter_map(|entry| {
                    let entry = entry.ok()?;
                    // Skip the "users" subdirectory
                    if entry.file_type().ok()?.is_dir() {
                        return None;
                    }
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if is_gallery_image_filename(&name) {
                        Some((entry.metadata().ok()?.modified().ok()?, name))
                    } else {
                        None
                    }
                })
                .collect();
            files.sort_by(|a, b| b.0.cmp(&a.0));
            Ok(serde_json::json!(files
                .into_iter()
                .map(|(_, n)| n)
                .collect::<Vec<_>>()))
        }
        "list_gallery_image_entries" => {
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            if !dir.exists() {
                return Ok(serde_json::json!([]));
            }
            // One query for the whole video table, not one per directory entry.
            let meta = crate::gallery_index::video_meta(&dir);
            let mut files: Vec<_> = std::fs::read_dir(&dir)
                .map_err(|e| e.to_string())?
                .filter_map(|entry| {
                    let entry = entry.ok()?;
                    if entry.file_type().ok()?.is_dir() {
                        return None;
                    }
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !is_gallery_image_filename(&name) {
                        return None;
                    }
                    let metadata = entry.metadata().ok()?;
                    let modified = metadata.modified().ok()?;
                    let modified_ms = modified
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()?
                        .as_millis() as u64;
                    let entry_meta = meta.get(&name);
                    Some(serde_json::json!({
                        "filename": name,
                        "size_bytes": metadata.len(),
                        "modified_ms": modified_ms,
                        "duration_seconds": entry_meta.map(|m| m.duration_seconds),
                        "fps": entry_meta.and_then(|m| m.fps),
                    }))
                })
                .collect();
            files.sort_by(|a, b| {
                let am = a["modified_ms"].as_u64().unwrap_or(0);
                let bm = b["modified_ms"].as_u64().unwrap_or(0);
                bm.cmp(&am)
            });
            Ok(serde_json::json!(files))
        }
        "find_gallery_visual_duplicates" => {
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            let max_distance = args["max_distance"]
                .as_u64()
                .map(|v| v.min(32) as u32)
                .unwrap_or(crate::watermark::fingerprint::MATCH_DISTANCE);
            let groups = tokio::task::spawn_blocking(move || {
                crate::gallery_index::find_visual_duplicates(&dir, max_distance)
            })
            .await
            .map_err(|e| format!("Task panicked: {e}"))?;
            Ok(serde_json::json!(groups))
        }
        "load_gallery_image" => {
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            if !is_single_safe_filename(&filename) {
                return Err("Invalid filename".into());
            }
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            let path = dir.join(&filename);
            let bytes = tokio::fs::read(&path).await.map_err(|e| e.to_string())?;
            Ok(serde_json::json!(bytes))
        }
        "load_gallery_image_display" => {
            // JXL → WebP transcode so non-JXL browsers (Firefox, Edge, Chrome)
            // can render the image. Other formats are returned as-is.
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            if !is_single_safe_filename(&filename) {
                return Err("Invalid filename".into());
            }
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            let path = dir.join(&filename);
            let bytes = tokio::fs::read(&path).await.map_err(|e| e.to_string())?;
            let out = if filename.to_ascii_lowercase().ends_with(".jxl") {
                tokio::task::spawn_blocking(move || commands::api::transcode_jxl_to_webp(&bytes))
                    .await
                    .map_err(|e| format!("Task panicked: {}", e))?
                    .map_err(|e| e.to_string())?
            } else {
                bytes
            };
            Ok(serde_json::json!(out))
        }
        "load_gallery_image_png" => {
            // JXL/WebP → PNG transcode for downloading / clipboard. PNG keeps
            // metadata intact and is supported everywhere.
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            if !is_single_safe_filename(&filename) {
                return Err("Invalid filename".into());
            }
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            let path = dir.join(&filename);
            let bytes = tokio::fs::read(&path).await.map_err(|e| e.to_string())?;
            let lower = filename.to_ascii_lowercase();
            let out = if lower.ends_with(".jxl") || lower.ends_with(".webp") {
                tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
                    let img = commands::api::decode_gallery_image(&bytes)?;
                    let mut buf = std::io::Cursor::new(Vec::new());
                    img.write_to(&mut buf, image::ImageFormat::Png)
                        .map_err(|e| format!("PNG encode failed: {}", e))?;
                    let png = buf.into_inner();
                    // Re-embed the source file's generation metadata (JXL box or
                    // WebP EXIF chunk) as a PNG text chunk so the export is
                    // metadata-complete, matching the desktop path.
                    match crate::metadata::read_image_metadata(&bytes) {
                        Ok(Some(meta)) => Ok(crate::metadata::embed_png_metadata(
                            &png,
                            &meta,
                            crate::metadata::MetadataMode::Both,
                        )
                        .unwrap_or_else(|_| crate::metadata::ensure_iptc_ai_disclosure(&png))),
                        _ => Ok(crate::metadata::ensure_iptc_ai_disclosure(&png)),
                    }
                })
                .await
                .map_err(|e| format!("Task panicked: {}", e))?
                .map_err(|e| e.to_string())?
            } else {
                bytes
            };
            Ok(serde_json::json!(out))
        }
        "get_gallery_image_path" => {
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            if !is_single_safe_filename(&filename) {
                return Err("Invalid filename".into());
            }
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            let path = dir.join(&filename);
            Ok(serde_json::json!(path.to_string_lossy()))
        }
        "get_output_image" => {
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let subfolder = args["subfolder"].as_str().unwrap_or("").to_string();
            let prompt_id = args
                .get("promptId")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            ensure_output_owned(&state, &filename, &subfolder, username)?;
            let result = state
                .get_output_image_bytes_for_prompt(&filename, &subfolder, prompt_id.as_deref())
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(result))
        }

        // --- Generation ---
        "generate" => {
            let mut params: crate::comfyui::types::GenerationParams =
                serde_json::from_value(args["params"].clone())
                    .map_err(|e| format!("Invalid params: {}", e))?;
            // Browser mode reaches ComfyUI through this route rather than the
            // Tauri command, so it needs the same NovelAI -> local model swap.
            crate::templates::upscale_standalone::rewrite_novelai_request(&mut params)?;
            crate::templates::validate_generation_params(&params)?;
            let preferred_worker = params
                .target_worker
                .or_else(|| params.resume_stages.last().and_then(|s| s.worker_id));
            let target_is_remote =
                preferred_worker.is_some_and(|wid| state.gpu_manager.is_remote_worker(wid));
            if !target_is_remote {
                crate::comfyui::process::mark_legacy_worker_idle(&state).await;
            }
            let (target_base_url, target_auth) = state
                .endpoint_for_worker(preferred_worker)
                .await
                .map_err(|e| e.to_string())?;
            crate::comfyui::nodes::verify_snapref_for_generation(
                &state.http_client,
                &target_base_url,
                target_auth.as_deref(),
                &params,
            )
            .await?;
            crate::comfyui::nodes::verify_role_ref_kv_for_generation(
                &state.http_client,
                &target_base_url,
                target_auth.as_deref(),
                &params,
            )
            .await?;
            crate::comfyui::nodes::verify_architecture_nodes_for_generation(
                &state.http_client,
                &target_base_url,
                target_auth.as_deref(),
                &params,
            )
            .await?;
            crate::comfyui::nodes::verify_controlnet_nodes_for_generation(
                &state.http_client,
                &target_base_url,
                target_auth.as_deref(),
                &params,
            )
            .await?;
            crate::comfyui::nodes::verify_kandinsky_sr_for_generation(
                &state,
                preferred_worker,
                &mut params,
            )
            .await?;
            {
                // Skipped for a remote ComfyUI or remote worker, whose LoRAs live on that server.
                let config = state.config.read().await;
                let active_loras = if params.mode == "video" {
                    &params.video_loras
                } else {
                    &params.loras
                };
                crate::commands::api::validate_generation_loras_for_worker(
                    &config,
                    &state.gpu_manager,
                    preferred_worker,
                    active_loras,
                )
                .map_err(|e| e.to_string())?;
                if params.mode == "video"
                    && crate::templates::video::engine(&params) == "wan22"
                    && crate::templates::video_wan::is_dual_expert(&params)
                {
                    crate::commands::api::validate_generation_loras_for_worker(
                        &config,
                        &state.gpu_manager,
                        preferred_worker,
                        &params.video_low_noise_loras,
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            // The MCP server acts as the owner, so only the owner's runs
            // become setups it can reuse.
            if username.is_none() {
                crate::mcp::setups::remember(&params);
            }
            // Mirrors the same check in the Tauri `generate` command: catches a
            // missing MiniMax H3 node before submission instead of surfacing
            // ComfyUI's raw `missing_node_type` prompt-validation error.
            if params.mode == "video" {
                crate::comfyui::nodes::verify_required_h3_nodes_for_generation(
                    &state.http_client,
                    &target_base_url,
                    target_auth.as_deref(),
                    &params,
                )
                .await?;
            }
            let seed = if params.seed < 0 {
                (rand::random::<u64>() >> 1) as i64
            } else {
                params.seed
            };
            let video_metadata_supported = if params.mode == "video" {
                crate::comfyui::nodes::node_declares_input(
                    &state.http_client,
                    &target_base_url,
                    target_auth.as_deref(),
                    "MooshieSaveVideo",
                    "metadata_json",
                )
                .await
            } else {
                false
            };
            let workflow =
                crate::templates::build_workflow(&params, seed, video_metadata_supported);
            let user = username.map(|s| s.to_string());

            log::info!(
                "[gen] user={} seed={} steps={} mode={}",
                user.as_deref().unwrap_or("admin"),
                seed,
                params.steps,
                params.mode,
            );
            if !crate::templates::controlnet::active_controlnets(&params).is_empty()
                || params.facefix_enabled
                || !params.loras.is_empty()
            {
                log::info!(
                    "Workflow JSON: {}",
                    serde_json::to_string_pretty(&workflow).unwrap_or_default()
                );
            }

            // Check needs_hold BEFORE inserting the placeholder
            let needs_hold = user.is_some() && state.prompt_queue.active_count_for_user(&user) > 0;

            // Generate a placeholder prompt_id and insert it immediately.
            // This allows us to return to the client right away (avoids Cloudflare 524 timeouts).
            let placeholder_id = format!("gen-{}", uuid::Uuid::new_v4());
            state.prompt_queue.insert(&placeholder_id, user.clone());
            state.broadcast_queue_positions();

            let queue_pos = state.prompt_queue.len().saturating_sub(1);
            let queue_total = state.prompt_queue.len();

            // Spawn background task to do the actual ComfyUI submission.
            let bg_state = Arc::clone(&state);
            let bg_placeholder = placeholder_id.clone();
            tokio::spawn(async move {
                // Release the prompt-assistant LLM's VRAM so it doesn't starve
                // local diffusion models during generation.
                if !target_is_remote {
                    bg_state.free_llm_vram_for_generation().await;
                }
                if target_is_remote {
                    if let Some(w) = preferred_worker.and_then(|id| bg_state.gpu_manager.worker(id))
                    {
                        let ws_missing = w
                            .ws_handle
                            .lock()
                            .await
                            .as_ref()
                            .is_none_or(|h| h.is_finished());
                        let not_ready = matches!(
                            *w.status.read().await,
                            crate::comfyui::gpu_manager::WorkerStatus::Stopped
                                | crate::comfyui::gpu_manager::WorkerStatus::Error
                        );
                        if ws_missing || not_ready {
                            let _ = crate::comfyui::process::probe_and_attach_remote_worker(
                                &bg_state, &w,
                            )
                            .await;
                        }
                    }
                }
                if needs_hold {
                    // Fair queue: hold this prompt until a slot opens for this user.
                    let submitted = Arc::new(tokio::sync::Notify::new());
                    let result_slot: crate::state::HeldPromptResult =
                        Arc::new(tokio::sync::Mutex::new(None));

                    let held = crate::state::HeldPrompt {
                        workflow,
                        username: user.clone(),
                        placeholder_id: bg_placeholder.clone(),
                        target_worker: preferred_worker,
                        submitted: submitted.clone(),
                        result: result_slot.clone(),
                    };

                    {
                        let mut held_queue = bg_state.prompt_queue.held.lock().unwrap();
                        held_queue.push(held);
                    }
                    bg_state.broadcast_queue_positions();

                    // Wait until the drain reactor submits this prompt
                    submitted.notified().await;

                    // Retrieve the result — alias is already bound by the drain reactor
                    let res = result_slot
                        .lock()
                        .await
                        .take()
                        .unwrap_or_else(|| Err("Held prompt was never submitted".into()));

                    match res {
                        Ok(_) => {
                            bg_state.broadcast_queue_positions();
                        }
                        Err(e) => {
                            log::error!(
                                "[gen] held submission failed for {}: {}",
                                bg_placeholder,
                                e
                            );
                            bg_state.prompt_queue.finish(&bg_placeholder);
                            bg_state.prompt_queue.cleanup_alias(&bg_placeholder);
                            bg_state.broadcast_queue_positions();
                            let _ = bg_state.event_tx.send(crate::state::BroadcastEvent {
                                event: "comfyui:execution_error".to_string(),
                                payload: serde_json::json!({
                                    "prompt_id": bg_placeholder,
                                    "error": e,
                                }),
                            });
                        }
                    }
                } else {
                    // Direct submission (admin or user's first prompt)
                    log::info!(
                        "[gen] submitting placeholder={}",
                        &bg_placeholder[..bg_placeholder.len().min(12)]
                    );
                    let timeout = std::time::Duration::from_secs(300);
                    match bg_state
                        .gpu_manager
                        .submit_prompt_preferring(
                            preferred_worker,
                            workflow,
                            &bg_state.client_id,
                            timeout,
                        )
                        .await
                    {
                        Ok((worker_id, response)) => {
                            let was_deferred =
                                bg_state.bind_prompt_alias(&bg_placeholder, &response.prompt_id);
                            if was_deferred {
                                // Completion/error arrived in the window before bind_alias.
                                // Placeholder is already removed from the queue; release worker.
                                log::warn!(
                                    "[gen] deferred cleanup on bind: placeholder={}",
                                    &bg_placeholder[..8.min(bg_placeholder.len())],
                                );
                                bg_state
                                    .gpu_manager
                                    .mark_worker_error_then_idle(worker_id)
                                    .await;
                                bg_state
                                    .output_image_cache
                                    .write()
                                    .unwrap()
                                    .remove(&bg_placeholder);
                                let alias_state = bg_state.clone();
                                let alias_pid = bg_placeholder.clone();
                                tokio::spawn(async move {
                                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                                    alias_state.prompt_queue.cleanup_alias(&alias_pid);
                                });
                                bg_state.broadcast_queue_positions();
                                bg_state.prompt_queue.drain_notify.notify_one();
                            } else {
                                bg_state.prompt_queue.set_worker(&bg_placeholder, worker_id);
                                bg_state.broadcast_queue_positions();
                            }
                        }
                        Err(e) => {
                            log::error!("[gen] submission failed for {}: {}", bg_placeholder, e);
                            bg_state.prompt_queue.finish(&bg_placeholder);
                            bg_state.broadcast_queue_positions();
                            let _ = bg_state.event_tx.send(crate::state::BroadcastEvent {
                                event: "comfyui:execution_error".to_string(),
                                payload: serde_json::json!({
                                    "prompt_id": bg_placeholder,
                                    "error": e.to_string(),
                                }),
                            });
                        }
                    }
                }
            });

            // Return immediately — the frontend tracks progress via SSE/WebSocket events.
            // Seed as a string: 63-bit values exceed JS's 2^53 safe-integer range.
            Ok(serde_json::json!({
                "prompt_id": placeholder_id,
                "seed": seed.to_string(),
                "queue_position": queue_pos,
                "queue_total": queue_total,
            }))
        }
        "get_mcp_status" => {
            serde_json::to_value(crate::mcp::status().await).map_err(|e| e.to_string())
        }
        "get_watermark_status" => Ok(serde_json::json!(crate::watermark::is_ready())),
        "prepare_watermark" => {
            crate::watermark::prepare(&state.http_client)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(crate::watermark::is_ready()))
        }
        "set_mcp_settings" => {
            let enabled = args["enabled"].as_bool().ok_or("Missing enabled")?;
            let port = args["port"]
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .ok_or("Missing or invalid port")?;
            let update = crate::mcp::SettingsUpdate {
                enabled,
                port,
                tunnel: args["tunnel"].as_bool(),
                public_url: args["publicUrl"].as_str().map(str::to_string),
            };
            let status = crate::mcp::set_settings(state.clone(), update).await?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "regenerate_mcp_token" => {
            let status = crate::mcp::regenerate_token().await?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "get_extension_bridge_status" => {
            serde_json::to_value(crate::extension_bridge::status().await).map_err(|e| e.to_string())
        }
        "set_extension_bridge_settings" => {
            let enabled = args["enabled"].as_bool().ok_or("Missing enabled")?;
            let port = args["port"]
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .ok_or("Missing or invalid port")?;
            let status =
                crate::extension_bridge::set_settings(state.clone(), enabled, port).await?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "regenerate_extension_bridge_token" => {
            let status = crate::extension_bridge::regenerate_token().await?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "novelai_generate" => {
            crate::temp_images::cleanup(300);

            let mut params: crate::comfyui::types::GenerationParams =
                serde_json::from_value(args["params"].clone())
                    .map_err(|e| format!("Invalid params: {}", e))?;
            params.seed = crate::novelai::resolve_seed(params.seed);

            // Checked before the id is minted so a bad request fails this HTTP
            // call instead of arriving later as an execution_error.
            crate::novelai::preflight(&params).map_err(|e| e.to_string())?;

            // Whose key pays. Resolved before the id is minted and before the
            // queue insert, so an account with no key of its own gets an inline
            // error rather than a queued prompt that can only fail.
            let credential =
                crate::novelai::resolve_credential_for_params(&state, username, &params)
                    .await
                    .map_err(|e| e.to_string())?;
            // The MCP server acts as the owner, so only the owner's runs
            // become setups it can reuse.
            if username.is_none() {
                crate::mcp::setups::remember(&params);
            }

            let prompt_id = crate::novelai::new_prompt_id();
            let seed = params.seed;
            let user = username.map(|s| s.to_string());

            log::info!(
                "[nai] user={} seed={} steps={} model={}",
                user.as_deref().unwrap_or("admin"),
                seed,
                params.steps,
                params.checkpoint,
            );

            // NovelAI runs off-box and takes no local GPU slot, so it skips the
            // fair-queue hold entirely; it is still tracked so cancellation and
            // the queue readout see it.
            state.prompt_queue.insert(&prompt_id, user);
            state.broadcast_queue_positions();

            let bg_state = Arc::clone(&state);
            let bg_prompt_id = prompt_id.clone();
            tokio::spawn(async move {
                let sink = crate::novelai::EventSink::new(
                    Arc::clone(&bg_state),
                    #[cfg(feature = "desktop")]
                    None,
                );
                let result = crate::novelai::run(
                    Arc::clone(&bg_state),
                    sink,
                    bg_prompt_id.clone(),
                    params,
                    credential,
                )
                .await;
                if let Err(err) = &result {
                    log::error!("[nai] generation {bg_prompt_id} failed: {err}");
                }
                // A handed-off generation is still running as a local ComfyUI
                // prompt under this same id; the websocket finishes and
                // removes it.
                if !matches!(result, Ok(crate::novelai::RunOutcome::HandedOff)) {
                    bg_state.prompt_queue.cancel_and_remove(&bg_prompt_id);
                    bg_state.broadcast_queue_positions();
                }
            });

            // Seed as a string: 63-bit values exceed JS's 2^53 safe-integer range.
            Ok(serde_json::json!({
                "prompt_id": prompt_id,
                "seed": seed.to_string(),
            }))
        }
        "novelai_augment" => {
            crate::temp_images::cleanup(300);

            let params: crate::novelai::augment::AugmentParams =
                serde_json::from_value(args["params"].clone())
                    .map_err(|e| format!("Invalid params: {}", e))?;
            let tool = params.tool.clone();
            // Validated before the id is minted so a bad tool name or an
            // unreadable image fails this HTTP call rather than arriving later
            // as an execution_error.
            let prepared = crate::novelai::augment::PreparedAugment::prepare(params)
                .map_err(|e| e.to_string())?;

            let credential = crate::novelai::resolve_credential(&state, username)
                .await
                .map_err(|e| e.to_string())?;

            let prompt_id = crate::novelai::new_prompt_id();
            let user = username.map(|s| s.to_string());
            log::info!(
                "[nai] director tools user={} tool={}",
                user.as_deref().unwrap_or("admin"),
                tool,
            );

            state.prompt_queue.insert(&prompt_id, user);
            state.broadcast_queue_positions();

            let bg_state = Arc::clone(&state);
            let bg_prompt_id = prompt_id.clone();
            tokio::spawn(async move {
                let sink = crate::novelai::EventSink::new(
                    Arc::clone(&bg_state),
                    #[cfg(feature = "desktop")]
                    None,
                );
                let result = crate::novelai::augment::run(
                    Arc::clone(&bg_state),
                    sink,
                    bg_prompt_id.clone(),
                    prepared,
                    credential,
                )
                .await;
                if let Err(err) = &result {
                    log::error!("[nai] director tools {bg_prompt_id} failed: {err}");
                }
                bg_state.prompt_queue.cancel_and_remove(&bg_prompt_id);
                bg_state.broadcast_queue_positions();
            });

            Ok(serde_json::json!({ "prompt_id": prompt_id }))
        }
        "novelai_subscription" => {
            let credential = crate::novelai::resolve_credential(&state, username)
                .await
                .map_err(|e| e.to_string())?;
            let sub = crate::novelai::fetch_subscription(&state, &credential)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(sub).map_err(|e| e.to_string())
        }
        "novelai_cutout_reference" => {
            let image = args["image"].as_str().unwrap_or("");
            let detector = args["detectorModel"]
                .as_str()
                .or_else(|| args["detector_model"].as_str())
                .unwrap_or("");
            let res = crate::novelai::char_pr::cutout_reference_bg(&state, image, detector)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "novelai_stitch_character_prs" => {
            let request: crate::novelai::stitch_pr::StitchCharacterPrRequest =
                serde_json::from_value(args["request"].clone())
                    .map_err(|e| format!("Invalid stitch request: {}", e))?;
            let model =
                crate::novelai::stitch_pr::validate_request(&request).map_err(|e| e.to_string())?;
            let credential = if crate::novelai::stitch_pr::needs_generation(&request) {
                Some(
                    crate::novelai::resolve_credential(&state, username)
                        .await
                        .map_err(|e| e.to_string())?,
                )
            } else {
                None
            };
            let stitch_id = request.stitch_id.trim().to_string();

            let bg_state = Arc::clone(&state);
            tokio::spawn(async move {
                let sink = crate::novelai::EventSink::new(
                    Arc::clone(&bg_state),
                    #[cfg(feature = "desktop")]
                    None,
                );
                crate::novelai::stitch_pr::run_stitch(bg_state, sink, request, model, credential)
                    .await;
            });

            serde_json::to_value(crate::novelai::stitch_pr::StitchPrStartResponse { stitch_id })
                .map_err(|e| e.to_string())
        }
        "novelai_cancel_stitch_pr" => {
            let stitch_id = args["stitchId"]
                .as_str()
                .or_else(|| args["stitch_id"].as_str())
                .unwrap_or("");
            crate::novelai::stitch_pr::cancel(stitch_id);
            Ok(serde_json::json!(null))
        }
        "novelai_take_stitch_pr_result" => {
            let stitch_id = args["stitchId"]
                .as_str()
                .or_else(|| args["stitch_id"].as_str())
                .unwrap_or("");
            let res = crate::novelai::stitch_pr::take_result(stitch_id.trim())
                .ok_or_else(|| "Stitched Precise Reference result was not found.".to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        // Cloud voice and video keys follow the NovelAI rule: a named
        // account manages only its own, so these are open to every account.
        "set_cloud_api_key" => {
            let provider =
                crate::cloud::CloudProvider::parse(args["provider"].as_str().unwrap_or(""))
                    .map_err(|e| e.to_string())?;
            let api_key = args["apiKey"].as_str().unwrap_or("");
            let configured = crate::cloud::set_api_key(&state, username, provider, api_key)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(configured))
        }
        // Open to every account, but only the owner (`username` is `None`
        // for the desktop, localhost and admin) is told any variable names.
        "api_key_env_status" => {
            let status = match username {
                None => crate::key_source::owner_status(&*state.config.read().await),
                Some(_) => crate::key_source::KeyEnvStatus::default(),
            };
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "cloud_key_status" => {
            let status = crate::cloud::key_status(&state, username).await;
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "check_comfy_credits_status" => {
            let key = crate::cloud::resolve_comfy_api_key(&state, username).await;
            let status = crate::prompt_assistant::comfy::fetch_credits_status(
                &state.http_client,
                key.as_deref(),
            )
            .await;
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        // Scene voice steps. Each account pays with its own ElevenLabs key
        // and keeps its own takes, so these are open to every account.
        "elevenlabs_subscription" => {
            let sub = crate::cloud::voice::subscription(&state, username)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(sub).map_err(|e| e.to_string())
        }
        "elevenlabs_list_voices" => {
            let voices = crate::cloud::voice::list_voices(&state, username)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(voices).map_err(|e| e.to_string())
        }
        "elevenlabs_design_voice" => {
            let request: crate::cloud::voice::DesignRequest =
                serde_json::from_value(args["request"].clone())
                    .map_err(|e| format!("Invalid request: {e}"))?;
            let response = crate::cloud::voice::design(&state, username, request)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(response).map_err(|e| e.to_string())
        }
        "elevenlabs_save_voice" => {
            let voice = crate::cloud::voice::save_voice(
                &state,
                username,
                args["name"].as_str().unwrap_or(""),
                args["description"].as_str().unwrap_or(""),
                args["generatedVoiceId"].as_str().unwrap_or(""),
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(voice).map_err(|e| e.to_string())
        }
        "elevenlabs_delete_voice" => {
            crate::cloud::voice::delete_voice(
                &state,
                username,
                args["voiceId"].as_str().unwrap_or(""),
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(serde_json::Value::Null)
        }
        "scene_estimate_takes" => {
            let requests: Vec<crate::cloud::voice::TakeRequest> =
                serde_json::from_value(args["requests"].clone())
                    .map_err(|e| format!("Invalid request: {e}"))?;
            let estimate = crate::cloud::voice::estimate_takes(username, &requests)
                .map_err(|e| e.to_string())?;
            serde_json::to_value(estimate).map_err(|e| e.to_string())
        }
        "scene_render_take" => {
            let request: crate::cloud::voice::TakeRequest =
                serde_json::from_value(args["request"].clone())
                    .map_err(|e| format!("Invalid request: {e}"))?;
            let take = crate::cloud::voice::render_take(&state, username, request)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(take).map_err(|e| e.to_string())
        }
        "scene_load_take" => {
            let take =
                crate::cloud::voice::load_take(username, args["takeId"].as_str().unwrap_or(""))
                    .map_err(|e| e.to_string())?;
            serde_json::to_value(take).map_err(|e| e.to_string())
        }
        "scene_generate_sfx" => {
            let request: crate::cloud::sfx::SfxRequest =
                serde_json::from_value(args["request"].clone())
                    .map_err(|e| format!("Invalid request: {e}"))?;
            let clip = crate::cloud::sfx::generate(&state, username, request)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(clip).map_err(|e| e.to_string())
        }
        "scene_list_sfx" => {
            let clips = crate::cloud::sfx::list(username).map_err(|e| e.to_string())?;
            serde_json::to_value(clips).map_err(|e| e.to_string())
        }
        "scene_load_sfx" => {
            let clip = crate::cloud::sfx::load(username, args["clipId"].as_str().unwrap_or(""))
                .map_err(|e| e.to_string())?;
            serde_json::to_value(clip).map_err(|e| e.to_string())
        }
        "scene_delete_sfx" => {
            crate::cloud::sfx::delete(username, args["clipId"].as_str().unwrap_or(""))
                .map_err(|e| e.to_string())?;
            Ok(serde_json::Value::Null)
        }
        "scene_video_capabilities" => {
            serde_json::to_value(crate::cloud::scene::job::capabilities())
                .map_err(|e| e.to_string())
        }
        "scene_plan" => {
            let request: crate::cloud::scene::job::SceneRequest =
                serde_json::from_value(args["request"].clone())
                    .map_err(|e| format!("Invalid request: {e}"))?;
            let plan = crate::cloud::scene::job::plan(&state, username, &request)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(plan).map_err(|e| e.to_string())
        }
        "scene_generate" => {
            let request: crate::cloud::scene::job::SceneRequest =
                serde_json::from_value(args["request"].clone())
                    .map_err(|e| format!("Invalid request: {e}"))?;
            let sink = crate::novelai::EventSink::new(
                Arc::clone(&state),
                #[cfg(feature = "desktop")]
                None,
            );
            let prompt_id = crate::cloud::scene::job::start(&state, username, &request, sink)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(prompt_id))
        }
        "comfy_video_generate" => {
            let params: crate::comfyui::types::GenerationParams =
                serde_json::from_value(args["params"].clone())
                    .map_err(|e| format!("Invalid params: {e}"))?;
            let sink = crate::novelai::EventSink::new(
                Arc::clone(&state),
                #[cfg(feature = "desktop")]
                None,
            );
            let resp = crate::cloud::video::comfy_h3::start(&state, username, params, sink)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(resp).map_err(|e| e.to_string())
        }
        "comfy_image_generate" => {
            let params: crate::comfyui::types::GenerationParams =
                serde_json::from_value(args["params"].clone())
                    .map_err(|e| format!("Invalid params: {e}"))?;
            let sink = crate::novelai::EventSink::new(
                Arc::clone(&state),
                #[cfg(feature = "desktop")]
                None,
            );
            let resp = crate::cloud::comfy_image::start(&state, username, params, sink)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(resp).map_err(|e| e.to_string())
        }
        "scene_keyframe" => {
            let request: crate::cloud::scene::keyframe::KeyframeRequest =
                serde_json::from_value(args["request"].clone())
                    .map_err(|e| format!("Invalid request: {e}"))?;
            let sink = crate::novelai::EventSink::new(
                Arc::clone(&state),
                #[cfg(feature = "desktop")]
                None,
            );
            let prompt_id = crate::cloud::scene::keyframe::start(&state, username, &request, sink)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(prompt_id))
        }
        "scene_estimate_alignment" => {
            let take_ids: Vec<String> = serde_json::from_value(args["takeIds"].clone())
                .map_err(|e| format!("Invalid request: {e}"))?;
            let estimate = crate::cloud::voice::estimate_alignment(&state, username, &take_ids)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(estimate).map_err(|e| e.to_string())
        }
        "scene_align_takes" => {
            let take_ids: Vec<String> = serde_json::from_value(args["takeIds"].clone())
                .map_err(|e| format!("Invalid request: {e}"))?;
            let measured = crate::cloud::voice::align_takes(&state, username, &take_ids)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(measured))
        }
        "scene_clip_info" => {
            let info = crate::cloud::scene::job::clip_info(
                username,
                args["filename"].as_str().unwrap_or(""),
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(info).map_err(|e| e.to_string())
        }
        "scene_upgrade_draft" => {
            let sink = crate::novelai::EventSink::new(
                Arc::clone(&state),
                #[cfg(feature = "desktop")]
                None,
            );
            let prompt_id = crate::cloud::scene::job::start_upgrade(
                &state,
                username,
                args["filename"].as_str().unwrap_or(""),
                sink,
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(prompt_id))
        }
        "scene_exact_voice" => crate::cloud::scene::job::exact_voice(
            &state,
            username,
            args["filename"].as_str().unwrap_or(""),
        )
        .await
        .map_err(|e| e.to_string()),
        "scene_resume_jobs" => {
            let shared = Arc::clone(&state);
            let ids = crate::cloud::scene::job::resume(&state, username, || {
                crate::novelai::EventSink::new(
                    Arc::clone(&shared),
                    #[cfg(feature = "desktop")]
                    None,
                )
            })
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(ids).map_err(|e| e.to_string())
        }
        "list_novelai_keys" | "save_novelai_key" | "delete_novelai_key" | "use_novelai_key" => {
            if username.is_some() {
                return Err("Saved NovelAI keys belong to the instance owner".to_string());
            }
            let label = args["label"].as_str().unwrap_or("");
            let current = state.config.read().await.novelai_api_key.clone();
            let list = match command {
                "list_novelai_keys" => crate::novelai_keys::list(current.as_deref()),
                "save_novelai_key" => crate::novelai_keys::save(
                    label,
                    args["apiKey"].as_str().unwrap_or(""),
                    current.as_deref(),
                ),
                "delete_novelai_key" => crate::novelai_keys::delete(label, current.as_deref()),
                _ => crate::novelai_keys::switch(&state, label).await,
            }?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "set_novelai_api_key" => {
            let api_key = args["apiKey"].as_str().unwrap_or("").trim().to_string();
            crate::key_source::check(&api_key)?;
            let configured = !api_key.is_empty();
            match username {
                // A named account writes only its own encrypted store. It can
                // never reach config, so no guest can read, clobber or clear
                // the host's key.
                Some(user) => {
                    crate::user_secrets::save_nai_key(
                        user,
                        if configured {
                            Some(api_key.as_str())
                        } else {
                            None
                        },
                    )?;
                }
                // Desktop, localhost, admin: the instance owner's key, as before.
                None => {
                    let snapshot = {
                        let mut config = state.config.write().await;
                        config.novelai_api_key = if configured { Some(api_key) } else { None };
                        config.clone()
                    };
                    crate::config::save_config(&snapshot)?;
                }
            }
            Ok(serde_json::json!(configured))
        }
        "generate_controlnet_preprocessor_preview" => {
            crate::temp_images::cleanup(300);

            let image = args["image"]
                .as_str()
                .ok_or("Missing image")?
                .trim()
                .to_string();
            let preprocessor = args["preprocessor"]
                .as_str()
                .ok_or("Missing preprocessor")?
                .trim()
                .to_string();
            let target_worker = args
                .get("targetWorker")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);

            if image.is_empty() {
                return Err("ControlNet preprocessor preview needs a control image.".into());
            }
            if preprocessor.is_empty() {
                return Err("ControlNet preprocessor preview needs a preprocessor.".into());
            }

            if let Some(wid) = target_worker {
                if let Some(w) = state.gpu_manager.worker(wid) {
                    if w.is_remote() {
                        let ws_missing = w
                            .ws_handle
                            .lock()
                            .await
                            .as_ref()
                            .is_none_or(|h| h.is_finished());
                        let not_ready = matches!(
                            *w.status.read().await,
                            crate::comfyui::gpu_manager::WorkerStatus::Stopped
                                | crate::comfyui::gpu_manager::WorkerStatus::Error
                        );
                        if ws_missing || not_ready {
                            let _ =
                                crate::comfyui::process::probe_and_attach_remote_worker(&state, &w)
                                    .await;
                        }
                    }
                }
            }

            let workflow = crate::templates::controlnet::build_preprocessor_preview_workflow(
                &image,
                &preprocessor,
            );
            let timeout = std::time::Duration::from_secs(120);
            let (worker_id, response) = state
                .gpu_manager
                .submit_prompt_preferring(target_worker, workflow, &state.client_id, timeout)
                .await
                .map_err(|e| e.to_string())?;

            state
                .prompt_queue
                .insert(&response.prompt_id, username.map(|s| s.to_string()));
            state
                .prompt_queue
                .set_worker(&response.prompt_id, worker_id);
            state.broadcast_queue_positions();

            Ok(serde_json::json!({
                "prompt_id": response.prompt_id,
            }))
        }
        "delete_queue_item" => {
            let prompt_id = args["promptId"].as_str().ok_or("Missing promptId")?;
            ensure_prompt_owned(&state, prompt_id, username)?;
            state
                .delete_queue_items(vec![prompt_id.to_string()])
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "reorder_queue_item" => {
            let prompt_id = args["promptId"].as_str().ok_or("Missing promptId")?;
            ensure_prompt_owned(&state, prompt_id, username)?;
            let new_position = args["newPosition"]
                .as_u64()
                .ok_or("Missing or invalid newPosition")? as usize;
            let user_opt: Option<String> = username.map(str::to_string);

            // Case 1: still held locally.
            if state
                .prompt_queue
                .reorder_held_prompt(prompt_id, new_position, &user_opt)
            {
                state.broadcast_queue_positions();
                return Ok(serde_json::json!(null));
            }

            // Case 2: already submitted to ComfyUI.
            let real_id = state
                .prompt_queue
                .real_id_for_placeholder(prompt_id)
                .unwrap_or_else(|| prompt_id.to_string());

            let queue_info = state.get_queue_info().await.map_err(|e| e.to_string())?;

            let is_running = queue_info.queue_running.iter().any(|entry| {
                entry
                    .as_array()
                    .and_then(|a| a.get(1))
                    .and_then(|v| v.as_str())
                    .map(|id| id == real_id)
                    .unwrap_or(false)
            });
            if is_running {
                return Err("queue_item_already_running".to_string());
            }

            let workflow = queue_info
                .queue_pending
                .iter()
                .find(|entry| {
                    entry
                        .as_array()
                        .and_then(|a| a.get(1))
                        .and_then(|v| v.as_str())
                        .map(|id| id == real_id)
                        .unwrap_or(false)
                })
                .and_then(|entry| entry.as_array())
                .and_then(|a| a.get(2))
                .cloned()
                .ok_or("queue_item_not_found_in_comfyui")?;

            let target_wid = state.prompt_queue.recent_worker_of(prompt_id);
            for worker in state.gpu_manager.workers_snapshot() {
                let is_running = *worker.status.read().await
                    == crate::comfyui::gpu_manager::WorkerStatus::Running;
                if worker.is_on_demand() && target_wid != Some(worker.id) && !is_running {
                    continue;
                }
                let _ = worker
                    .apply_auth(
                        state
                            .http_client
                            .post(format!("{}/queue", worker.base_url()))
                            .json(&serde_json::json!({ "delete": [real_id] })),
                    )
                    .send()
                    .await;
            }

            state.prompt_queue.re_hold_for_reorder(
                prompt_id,
                &real_id,
                workflow,
                new_position,
                user_opt,
            );
            state.prompt_queue.drain_notify.notify_one();
            state.broadcast_queue_positions();
            Ok(serde_json::json!(null))
        }
        "upload_image_bytes" => {
            let image_bytes: Vec<u8> = serde_json::from_value(args["imageBytes"].clone())
                .map_err(|e| format!("Invalid imageBytes: {}", e))?;
            let filename = args["filename"]
                .as_str()
                .unwrap_or("upload.png")
                .to_string();
            let allow_local_fallback = args["allowLocalFallback"].as_bool().unwrap_or(false);
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let result = state
                .upload_image_from_bytes_with_fallback_for_worker(
                    image_bytes,
                    filename,
                    allow_local_fallback,
                    worker_id,
                )
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "upload_audio_bytes" => {
            let audio_bytes: Vec<u8> = serde_json::from_value(args["audioBytes"].clone())
                .map_err(|e| format!("Invalid audioBytes: {}", e))?;
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let result = crate::commands::api::upload_audio_bytes_for_worker(
                &state,
                audio_bytes,
                filename,
                worker_id,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        // --- Gallery write operations (per-user isolated in LAN mode) ---
        "related_tags" => {
            let tag = args["tag"].as_str().unwrap_or("");
            let dir = user_gallery_dir(username);
            let related =
                crate::related_tags::lookup(&state.http_client, tag, dir.as_deref()).await?;
            serde_json::to_value(related).map_err(|e| e.to_string())
        }
        "eagle_status" => crate::eagle::status(&state.http_client)
            .await
            .map(|v| serde_json::json!(v))
            .map_err(|e| e.to_string()),
        "send_to_eagle" => {
            let filenames: Vec<String> = serde_json::from_value(args["filenames"].clone())
                .map_err(|e| format!("Invalid filenames: {}", e))?;
            let folder = state.config.read().await.eagle_folder_id.clone();
            crate::eagle::send_gallery_files(&state.http_client, &filenames, folder.as_deref())
                .await
                .map(|n| serde_json::json!(n))
                .map_err(|e| e.to_string())
        }
        "save_to_gallery" => {
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let subfolder = args["subfolder"].as_str().unwrap_or("").to_string();
            let prompt_id = args["promptId"].as_str().unwrap_or("").to_string();
            let mode = args
                .get("mode")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let metadata: Option<std::collections::HashMap<String, String>> = args
                .get("metadata")
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let metadata_mode = args
                .get("metadataMode")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            ensure_output_owned(&state, &filename, &subfolder, username)?;
            let bytes = state
                .get_output_image_bytes_for_prompt(
                    &filename,
                    &subfolder,
                    if prompt_id.is_empty() {
                        None
                    } else {
                        Some(prompt_id.as_str())
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            // Enforce storage limit for non-admin users
            if let Some(name) = username {
                let limit = auth.get_storage_limit(name);
                if limit > 0 {
                    let usage = dir_usage_bytes(&dir);
                    if usage + bytes.len() as u64 > limit {
                        return Err(format!(
                            "Storage limit exceeded ({:.1} MB / {:.1} MB). Download your images and free space, or ask an admin to increase your limit.",
                            usage as f64 / 1_048_576.0,
                            limit as f64 / 1_048_576.0,
                        ));
                    }
                }
            }
            let output_template = state.config.read().await.output_filename_template.clone();
            let result = save_to_gallery_in_dir(
                &dir,
                &bytes,
                &filename,
                &prompt_id,
                mode.as_deref(),
                metadata.as_ref(),
                metadata_mode.as_deref(),
                output_template.as_deref(),
                watermark_choice(args, username),
            )?;
            let payload = serde_json::json!({
                "filename": result.clone(),
                "prompt_id": prompt_id,
                "mode": mode,
                "source_filename": filename,
                "metadata": metadata,
            });
            state.broadcast("mooshie:image_saved", payload.clone());
            let _ = state.dispatch_webhook_event("image_saved", payload).await;
            Ok(serde_json::json!(result))
        }
        "save_to_gallery_bytes" => {
            let image_bytes: Vec<u8> = serde_json::from_value(args["imageBytes"].clone())
                .map_err(|e| format!("Invalid imageBytes: {}", e))?;
            let filename = args["filename"].as_str().unwrap_or("image.png").to_string();
            let prompt_id = args["promptId"].as_str().unwrap_or("").to_string();
            let mode = args
                .get("mode")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let metadata: Option<std::collections::HashMap<String, String>> = args
                .get("metadata")
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let metadata_mode = args
                .get("metadataMode")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            // Enforce storage limit for non-admin users
            if let Some(name) = username {
                let limit = auth.get_storage_limit(name);
                if limit > 0 {
                    let usage = dir_usage_bytes(&dir);
                    if usage + image_bytes.len() as u64 > limit {
                        return Err(format!(
                            "Storage limit exceeded ({:.1} MB / {:.1} MB). Download your images and free space, or ask an admin to increase your limit.",
                            usage as f64 / 1_048_576.0,
                            limit as f64 / 1_048_576.0,
                        ));
                    }
                }
            }
            let output_template = state.config.read().await.output_filename_template.clone();
            let result = save_to_gallery_in_dir(
                &dir,
                &image_bytes,
                &filename,
                &prompt_id,
                mode.as_deref(),
                metadata.as_ref(),
                metadata_mode.as_deref(),
                output_template.as_deref(),
                watermark_choice(args, username),
            )?;
            let payload = serde_json::json!({
                "filename": result.clone(),
                "prompt_id": prompt_id,
                "mode": mode,
                "source_filename": filename,
                "metadata": metadata,
            });
            state.broadcast("mooshie:image_saved", payload.clone());
            let _ = state.dispatch_webhook_event("image_saved", payload).await;
            Ok(serde_json::json!(result))
        }
        "save_to_gallery_temp" => {
            // Save from a temp image file (browser mode: image was already received
            // via WebSocket and stored as a temp file on the server).
            let temp_filename = args["tempFilename"]
                .as_str()
                .ok_or("Missing tempFilename")?
                .to_string();
            let filename = args["filename"].as_str().unwrap_or("image.png").to_string();
            let prompt_id = args["promptId"].as_str().unwrap_or("").to_string();
            let mode = args
                .get("mode")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let metadata: Option<std::collections::HashMap<String, String>> = args
                .get("metadata")
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let metadata_mode = args
                .get("metadataMode")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let bytes = crate::temp_images::load(&temp_filename)
                .ok_or_else(|| format!("Temp image '{}' not found or expired", temp_filename))?;
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            // Enforce storage limit for non-admin users
            if let Some(name) = username {
                let limit = auth.get_storage_limit(name);
                if limit > 0 {
                    let usage = dir_usage_bytes(&dir);
                    if usage + bytes.len() as u64 > limit {
                        return Err(format!(
                            "Storage limit exceeded ({:.1} MB / {:.1} MB). Download your images and free space, or ask an admin to increase your limit.",
                            usage as f64 / 1_048_576.0,
                            limit as f64 / 1_048_576.0,
                        ));
                    }
                }
            }
            let output_template = state.config.read().await.output_filename_template.clone();
            let result = save_to_gallery_in_dir(
                &dir,
                &bytes,
                &filename,
                &prompt_id,
                mode.as_deref(),
                metadata.as_ref(),
                metadata_mode.as_deref(),
                output_template.as_deref(),
                watermark_choice(args, username),
            )?;
            let payload = serde_json::json!({
                "filename": result.clone(),
                "prompt_id": prompt_id,
                "mode": mode,
                "source_filename": filename,
                "metadata": metadata,
            });
            state.broadcast("mooshie:image_saved", payload.clone());
            let _ = state.dispatch_webhook_event("image_saved", payload).await;
            // Keep the temp file available briefly for clients that still hold
            // the temp URL or race a manual save against gallery persistence.
            // Periodic cleanup handles expiry.
            Ok(serde_json::json!(result))
        }
        "delete_gallery_image" => {
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            if !is_single_safe_filename(&filename) {
                return Err("Invalid filename".into());
            }
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            let path = dir.join(&filename);
            // Same path as the desktop command: recycle bin, index rows, and
            // a video's poster sidecar.
            commands::api::delete_gallery_file(&state, &dir, &filename, &path)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "rename_gallery_image" => {
            let old = args["oldFilename"]
                .as_str()
                .ok_or("Missing oldFilename")?
                .to_string();
            let new_name = args["newFilename"]
                .as_str()
                .ok_or("Missing newFilename")?
                .to_string();
            if !is_single_safe_filename(&old) || !is_single_safe_filename(&new_name) {
                return Err("Invalid filename".into());
            }
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            let old_path = dir.join(&old);
            let new_path = dir.join(&new_name);
            std::fs::rename(&old_path, &new_path).map_err(|e| e.to_string())?;
            commands::video_drafts::move_record(&old_path, &new_path).map_err(|e| e.to_string())?;
            crate::gallery_index::rename(&old_path, &new_path);
            Ok(serde_json::json!(new_name))
        }
        "import_image_directory" => {
            Err("import_image_directory not yet available in browser mode".to_string())
        }

        // --- Metadata (per-user gallery aware) ---
        "read_image_metadata" => {
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            if !is_single_safe_filename(&filename) {
                return Err("Invalid filename".into());
            }
            let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
            let path = dir.join(&filename);
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            let result = crate::metadata::read_image_metadata(&bytes).map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "read_image_metadata_bytes" => {
            let image_bytes: Vec<u8> = serde_json::from_value(args["imageBytes"].clone())
                .map_err(|e| format!("Invalid imageBytes: {}", e))?;
            let dir = user_gallery_dir(username);
            let result = tokio::task::spawn_blocking(move || {
                crate::watermark::read_or_recover(&image_bytes, dir.as_deref())
            })
            .await
            .map_err(|e| e.to_string())??;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "read_image_metadata_path" => {
            let path = args["path"].as_str().ok_or("Missing path")?.to_string();
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            let dir = user_gallery_dir(username);
            let result = tokio::task::spawn_blocking(move || {
                crate::watermark::read_or_recover(&bytes, dir.as_deref())
            })
            .await
            .map_err(|e| e.to_string())??;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "embed_image_metadata_bytes" => {
            let image_bytes: Vec<u8> = serde_json::from_value(args["imageBytes"].clone())
                .map_err(|e| format!("Invalid imageBytes: {}", e))?;
            let metadata: std::collections::HashMap<String, String> =
                serde_json::from_value(args["metadata"].clone())
                    .map_err(|e| format!("Invalid metadata: {}", e))?;
            let _ = args.get("metadataMode");
            let mode = crate::metadata::MetadataMode::Both;
            let result = crate::metadata::embed_image_metadata(&image_bytes, &metadata, mode)
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(result))
        }

        // --- Custom node / pip install ---
        "install_custom_node" => {
            let git_url = args["gitUrl"].as_str().ok_or("Missing gitUrl")?.to_string();
            let node_name = args["nodeName"]
                .as_str()
                .ok_or("Missing nodeName")?
                .to_string();
            if !crate::commands::api::is_safe_path_component(&node_name) {
                return Err("Invalid node folder name".into());
            }
            if git_url.starts_with('-') {
                return Err("Invalid git URL".into());
            }
            if caller_role != UserRole::Admin
                && !STAFF_INSTALLABLE_NODE_PACKS.contains(&(git_url.as_str(), node_name.as_str()))
            {
                return Err("Only an admin can install node packs the app does not offer".into());
            }

            let config = state.config.read().await;
            let custom_nodes_dir = std::path::Path::new(&config.comfyui_path).join("custom_nodes");
            let target_dir = custom_nodes_dir.join(&node_name);
            let venv_path = config.venv_path.clone();
            let network_proxy = config.network_proxy.clone();
            let pip_index_url = config.pip_index_url.clone();
            drop(config);
            let network_proxy = network_proxy.as_deref();
            let pip_index_url = pip_index_url.as_deref();

            let emit = |step: &str, message: &str, done: bool| {
                state.broadcast(
                    "install:progress",
                    serde_json::json!({
                        "node_name": node_name,
                        "step": step,
                        "message": message,
                        "done": done,
                    }),
                );
            };

            if target_dir.exists() {
                emit("done", "Already installed", true);
                return Ok(serde_json::json!(null));
            }

            emit("clone", &format!("Cloning {}...", node_name), false);

            let mut git_cmd = crate::comfyui::process::tokio_command_no_window("git");
            git_cmd
                .args([
                    "clone",
                    "--progress",
                    &git_url,
                    &target_dir.to_string_lossy(),
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            crate::comfyui::nodes::apply_network_proxy(&mut git_cmd, network_proxy);
            let status = git_cmd
                .status()
                .await
                .map_err(|e| format!("git clone failed to start: {}", e))?;

            if !status.success() {
                emit("error", "git clone failed", true);
                return Err("git clone failed".to_string());
            }

            let req_file = target_dir.join("requirements.txt");
            if req_file.exists() {
                emit("pip", "Installing Python dependencies...", false);
                let uv_path = crate::commands::api::resolve_uv_bin_pub(&venv_path);
                let pip_status = if uv_path.exists() {
                    let mut cmd = crate::comfyui::process::tokio_command_no_window(&uv_path);
                    cmd.args(["pip", "install", "-r", &req_file.to_string_lossy()])
                        .env("VIRTUAL_ENV", &venv_path);
                    crate::comfyui::nodes::apply_pip_install_options(
                        &mut cmd,
                        true,
                        network_proxy,
                        pip_index_url,
                    )?;
                    cmd.status()
                        .await
                        .map_err(|e| format!("uv pip install failed: {}", e))?
                } else {
                    let venv_base = std::path::Path::new(&venv_path);
                    #[cfg(target_os = "windows")]
                    let pip_path = venv_base.join("Scripts").join("pip.exe");
                    #[cfg(not(target_os = "windows"))]
                    let pip_path = venv_base.join("bin").join("pip");
                    let mut cmd = crate::comfyui::process::tokio_command_no_window(&pip_path);
                    cmd.args(["install", "-r", &req_file.to_string_lossy()]);
                    crate::comfyui::nodes::apply_pip_install_options(
                        &mut cmd,
                        false,
                        network_proxy,
                        pip_index_url,
                    )?;
                    cmd.status()
                        .await
                        .map_err(|e| format!("pip install failed: {}", e))?
                };
                if !pip_status.success() {
                    emit(
                        "error",
                        "pip install failed (some features may not work)",
                        false,
                    );
                }
            }

            emit(
                "done",
                &format!("{} installed successfully", node_name),
                true,
            );
            state.broadcast("custom_node:installed", serde_json::json!(node_name));
            Ok(serde_json::json!(null))
        }
        "install_pip_package" => {
            let package = args["package"]
                .as_str()
                .ok_or("Missing package")?
                .to_string();
            // A leading `-` would be read as a pip option (`-e git+...`,
            // `--index-url ...`) rather than a package name.
            if package.trim().is_empty() || package.starts_with('-') {
                return Err("Invalid package name".into());
            }
            if caller_role != UserRole::Admin
                && !STAFF_INSTALLABLE_PIP_PACKAGES.contains(&package.as_str())
            {
                return Err("Only an admin can install packages the app does not offer".into());
            }
            let config = state.config.read().await;
            let venv_path = config.venv_path.clone();
            let network_proxy = config.network_proxy.clone();
            let pip_index_url = config.pip_index_url.clone();
            drop(config);
            let network_proxy = network_proxy.as_deref();
            let pip_index_url = pip_index_url.as_deref();

            let uv_path = crate::commands::api::resolve_uv_bin_pub(&venv_path);

            let output = if uv_path.exists() {
                let mut cmd = crate::comfyui::process::tokio_command_no_window(&uv_path);
                cmd.args(["pip", "install", &package])
                    .env("VIRTUAL_ENV", &venv_path);
                crate::comfyui::nodes::apply_pip_install_options(
                    &mut cmd,
                    true,
                    network_proxy,
                    pip_index_url,
                )?;
                cmd.output()
                    .await
                    .map_err(|e| format!("uv pip install failed to start: {}", e))?
            } else {
                let venv_base = std::path::Path::new(&venv_path);
                #[cfg(target_os = "windows")]
                let pip_path = venv_base.join("Scripts").join("pip.exe");
                #[cfg(not(target_os = "windows"))]
                let pip_path = venv_base.join("bin").join("pip");
                let mut cmd = crate::comfyui::process::tokio_command_no_window(&pip_path);
                cmd.args(["install", &package]);
                crate::comfyui::nodes::apply_pip_install_options(
                    &mut cmd,
                    false,
                    network_proxy,
                    pip_index_url,
                )?;
                cmd.output()
                    .await
                    .map_err(|e| format!("pip install failed to start: {}", e))?
            };

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(format!("pip install {} failed: {}", package, stderr));
            }
            log::info!("Installed pip package (browser mode): {}", package);
            Ok(serde_json::json!(null))
        }
        "check_python_import" => {
            let module = args["module"]
                .as_str()
                .ok_or("Missing module")?
                .trim()
                .to_string();
            if !crate::commands::api::is_valid_python_module_name(&module) {
                return Err("Invalid module name".into());
            }
            let config = state.config.read().await;
            let venv_path = config.venv_path.clone();
            drop(config);

            let python_path = crate::commands::api::resolve_venv_python_bin(&venv_path);
            let output = crate::comfyui::process::tokio_command_no_window(&python_path)
                .args(["-c", &format!("import {}", module)])
                .output()
                .await
                .map_err(|e| format!("python import check failed to start: {}", e))?;

            Ok(serde_json::json!(output.status.success()))
        }

        // --- Model info (server has filesystem access to models) ---
        "get_model_install_dirs" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let config = state.config.read().await;
            let comfyui_path = config.comfyui_path.clone();
            let extra_model_paths = config.extra_model_paths.clone();
            drop(config);

            let result = crate::commands::api::model_install_dirs_for_config(
                &comfyui_path,
                extra_model_paths.as_deref(),
                &category,
            )
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "list_model_files" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let config = state.config.read().await;
            let comfyui_path = config.comfyui_path.clone();
            let extra_model_paths = config.extra_model_paths.clone();
            drop(config);

            let result = tokio::task::spawn_blocking(move || {
                crate::commands::api::list_model_files_for_config(
                    &comfyui_path,
                    extra_model_paths.as_deref(),
                    &category,
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "list_model_folders" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let config = state.config.read().await;
            let comfyui_path = config.comfyui_path.clone();
            let extra_model_paths = config.extra_model_paths.clone();
            drop(config);

            let result = tokio::task::spawn_blocking(move || {
                crate::commands::api::list_model_folders_for_config(
                    &comfyui_path,
                    extra_model_paths.as_deref(),
                    &category,
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "create_model_folder" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let directory = args["directory"]
                .as_str()
                .ok_or("Missing directory")?
                .to_string();
            let folder_path = args["folderPath"]
                .as_str()
                .ok_or("Missing folderPath")?
                .to_string();
            let config = state.config.read().await;
            let comfyui_path = config.comfyui_path.clone();
            let extra_model_paths = config.extra_model_paths.clone();
            drop(config);

            tokio::task::spawn_blocking(move || {
                crate::commands::api::create_model_folder_for_config(
                    &comfyui_path,
                    extra_model_paths.as_deref(),
                    &category,
                    &directory,
                    &folder_path,
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "delete_model_file" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let directory = args["directory"]
                .as_str()
                .ok_or("Missing directory")?
                .to_string();
            let config = state.config.read().await;
            let comfyui_path = config.comfyui_path.clone();
            let extra_model_paths = config.extra_model_paths.clone();
            drop(config);

            tokio::task::spawn_blocking(move || {
                crate::commands::api::delete_model_file_for_config(
                    &comfyui_path,
                    extra_model_paths.as_deref(),
                    &category,
                    &filename,
                    &directory,
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "move_model_file" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let source_directory = args["sourceDirectory"]
                .as_str()
                .ok_or("Missing sourceDirectory")?
                .to_string();
            let target_directory = args["targetDirectory"]
                .as_str()
                .ok_or("Missing targetDirectory")?
                .to_string();
            let target_filename = args["targetFilename"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| filename.clone());
            let target_category = args["targetCategory"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| category.clone());
            let config = state.config.read().await;
            let comfyui_path = config.comfyui_path.clone();
            let extra_model_paths = config.extra_model_paths.clone();
            drop(config);

            tokio::task::spawn_blocking(move || {
                crate::commands::api::move_model_file_for_config(
                    &comfyui_path,
                    extra_model_paths.as_deref(),
                    &category,
                    &target_category,
                    &filename,
                    &source_directory,
                    &target_directory,
                    &target_filename,
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "find_model_by_hash" => {
            let hash = args["hash"].as_str().ok_or("Missing hash")?.to_string();
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            if !crate::commands::api::is_safe_path_component(&category) {
                return Err("Invalid model category".into());
            }

            let config = state.config.read().await;
            if config.comfyui_path.is_empty() {
                return Err("ComfyUI path not configured".into());
            }
            let models_dir = std::path::Path::new(&config.comfyui_path)
                .join("models")
                .join(&category);
            drop(config);

            if !models_dir.exists() {
                return Ok(serde_json::json!(null));
            }
            let needle = hash.to_uppercase();
            let is_autov2 = needle.len() == 10;
            let result = tokio::task::spawn_blocking(move || {
                let entries = std::fs::read_dir(&models_dir).map_err(|e| e.to_string())?;
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_file() {
                        continue;
                    }
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    if !(name.ends_with(".safetensors") || name.ends_with(".ckpt")) {
                        continue;
                    }
                    if let Ok(h) = crate::commands::api::full_sha256(&path) {
                        let matches = if is_autov2 {
                            crate::commands::api::autov2_hash(&h) == needle
                        } else {
                            h == needle
                        };
                        if matches {
                            return Ok(Some(name));
                        }
                    }
                }
                Ok::<_, String>(None)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e: String| e)?;
            Ok(serde_json::json!(result))
        }
        "hash_model_file" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            if !crate::commands::api::is_safe_path_component(&category) {
                return Err("Invalid model category".into());
            }
            if !crate::commands::api::is_safe_relative_model_path(&filename) {
                return Err("Invalid model filename".into());
            }

            let config = state.config.read().await;
            if config.comfyui_path.is_empty() {
                return Err("ComfyUI path not configured".into());
            }
            let path = std::path::Path::new(&config.comfyui_path)
                .join("models")
                .join(&category)
                .join(&filename);
            drop(config);

            if !path.is_file() {
                return Err(format!("File not found: {}", filename));
            }
            let result = tokio::task::spawn_blocking(move || {
                let sha256 = crate::commands::api::full_sha256(&path).map_err(|e| e.to_string())?;
                let autov2 = crate::commands::api::autov2_hash(&sha256);
                Ok::<_, String>(serde_json::json!({ "sha256": sha256, "autov2": autov2 }))
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e: String| e)?;
            Ok(result)
        }
        "read_modelspec" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let result =
                crate::commands::api::read_modelspec_internal(&state, &category, &filename)
                    .await
                    .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "detect_model_kind" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let result =
                crate::commands::api::detect_model_kind_internal(&state, &category, &filename)
                    .await
                    .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "detect_h3_video_loras" => {
            let filenames: Vec<String> = serde_json::from_value(args["filenames"].clone())
                .map_err(|e| format!("Invalid filenames: {}", e))?;
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let result =
                crate::commands::api::h3_video_loras_internal(&state, filenames, worker_id)
                    .await
                    .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        // --- CivitAI ---
        "civitai_search_models" => {
            let params: crate::commands::api::CivitaiSearchParams =
                serde_json::from_value(args["params"].clone())
                    .map_err(|e| format!("Invalid params: {}", e))?;
            crate::commands::api::civitai_search_models_internal(&state, params)
                .await
                .map_err(|e| e.to_string())
        }
        "civitai_get_model" => {
            let model_id = args
                .get("modelId")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing or invalid modelId".to_string())?;
            let api_key = args
                .get("apiKey")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            crate::commands::api::civitai_get_model_internal(&state, model_id, api_key)
                .await
                .map_err(|e| e.to_string())
        }
        "civitai_list_architectures" => {
            let api_key = args
                .get("apiKey")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let api_key = commands::api::civitai_key_with_fallback(&state, api_key).await;
            // Return the hardcoded common architectures (matching the Tauri command)
            let mut architectures: Vec<String> = vec![
                "SD 1.4",
                "SD 1.5",
                "SD 1.5 LCM",
                "SD 1.5 Hyper",
                "SD 2.0",
                "SD 2.0 768",
                "SD 2.1",
                "SD 2.1 768",
                "SD 2.1 Unclip",
                "SD 3",
                "SD 3.5",
                "SD 3.5 Large",
                "SD 3.5 Large Turbo",
                "SD 3.5 Medium",
                "SDXL 0.9",
                "SDXL 1.0",
                "SDXL 1.0 LCM",
                "SDXL Distilled",
                "SDXL Turbo",
                "SDXL Lightning",
                "SDXL Hyper",
                "Illustrious",
                "NoobAI",
                "Pony",
                "Flux.1 S",
                "Flux.1 D",
                "Flux.1 S Turbo",
                "AuraFlow",
                "Hunyuan 1",
                "HunyuanDiT",
                "Hunyuan Video",
                "Lumina",
                "Kolors",
                "PixArt-a",
                "PixArt-E",
                "Stable Cascade",
                "SVD",
                "SVD XT",
                "PlaygroundV2.5",
                "CogVideoX",
            ]
            .into_iter()
            .map(|s| s.to_string())
            .collect();

            // Try to fetch more from CivitAI API
            let civitai_client = state
                .civitai_http_client()
                .await
                .map_err(|e| e.to_string())?;
            let mut req = civitai_client
                .get("https://civitai.com/api/v1/models?limit=1")
                .header("User-Agent", "MooshieUI/0.3.9");
            if let Some(ref key) = api_key {
                req = req.bearer_auth(key);
            }
            // Best-effort — don't fail if CivitAI is unreachable
            if let Ok(resp) = req.send().await {
                if let Ok(data) = resp.json::<serde_json::Value>().await {
                    if let Some(items) = data.get("items").and_then(|i| i.as_array()) {
                        for item in items {
                            if let Some(versions) =
                                item.get("modelVersions").and_then(|v| v.as_array())
                            {
                                for version in versions {
                                    if let Some(bm) =
                                        version.get("baseModel").and_then(|b| b.as_str())
                                    {
                                        let s = bm.to_string();
                                        if !architectures.contains(&s) {
                                            architectures.push(s);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            architectures.sort();
            architectures.dedup();
            serde_json::to_value(architectures).map_err(|e| e.to_string())
        }
        "civitai_lookup_hash" => {
            let hash = args["hash"].as_str().ok_or("Missing hash")?.to_string();
            if !commands::api::is_valid_civitai_hash(&hash) {
                return Err("Invalid model hash".to_string());
            }
            let api_key = state.config.read().await.civitai_key();
            let url = format!("https://civitai.com/api/v1/model-versions/by-hash/{}", hash);
            let civitai_client = state
                .civitai_http_client()
                .await
                .map_err(|e| e.to_string())?;
            let mut req = civitai_client.get(&url);
            if let Some(ref key) = api_key {
                req = req.header("Authorization", format!("Bearer {}", key));
            }
            let resp = req.send().await.map_err(|e| e.without_url().to_string())?;
            let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            Ok(val)
        }

        // --- Hugging Face ---
        "set_hf_token" => {
            let token = args["token"].as_str().unwrap_or("");
            let allow_env_ref = caller_role == UserRole::Admin;
            let configured =
                commands::huggingface::set_hf_token_internal(&state, token, allow_env_ref)
                    .await
                    .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(configured))
        }
        "has_hf_token" => {
            let has = commands::huggingface::has_hf_token_internal(&state).await;
            Ok(serde_json::json!(has))
        }
        "search_huggingface_models" => {
            let query = args["query"].as_str().unwrap_or("").to_string();
            let sort = args["sort"].as_str().unwrap_or("downloads").to_string();
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .map(|n| n.min(u32::MAX as u64) as u32);
            let models = commands::huggingface::search_huggingface_models_internal(
                &state, query, sort, limit,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(models).map_err(|e| e.to_string())
        }
        "list_huggingface_repo_files" => {
            let repo_input = args
                .get("repoInput")
                .or_else(|| args.get("repo_input"))
                .and_then(|v| v.as_str())
                .ok_or("Missing repoInput")?
                .to_string();
            let revision = args
                .get("revision")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let tree = commands::huggingface::list_huggingface_repo_files_internal(
                &state, repo_input, revision,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(tree).map_err(|e| e.to_string())
        }
        "civitai_lookup_image" => {
            let image_ref = args["imageRef"]
                .as_str()
                .or_else(|| args["image_ref"].as_str())
                .ok_or("Missing imageRef")?
                .to_string();
            let image_id =
                commands::api::parse_civitai_image_id_pub(&image_ref).map_err(|e| e.to_string())?;
            let api_key = state.config.read().await.civitai_key();
            let url = format!(
                "https://civitai.com/api/v1/images?imageId={}&withMeta=true",
                image_id
            );
            let civitai_client = state
                .civitai_http_client()
                .await
                .map_err(|e| e.to_string())?;
            let mut req = civitai_client.get(&url);
            if let Some(ref key) = api_key {
                req = req.header("Authorization", format!("Bearer {}", key));
            }
            let resp = req.send().await.map_err(|e| e.without_url().to_string())?;
            let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            Ok(val)
        }
        "save_model_sidecar_thumbnail" => {
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let image_url = args
                .get("imageUrl")
                .or_else(|| args.get("image_url"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let gallery_filename = args
                .get("galleryFilename")
                .or_else(|| args.get("gallery_filename"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let gallery_dir = if gallery_filename.as_deref().is_some_and(|s| !s.is_empty()) {
                Some(user_gallery_dir(username).ok_or("Cannot find gallery directory")?)
            } else {
                None
            };
            commands::api::save_model_sidecar_thumbnail_inner(
                state.as_ref(),
                &category,
                &filename,
                image_url.as_deref(),
                gallery_filename.as_deref(),
                gallery_dir.as_deref(),
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "get_lora_civitai_info" | "get_checkpoint_civitai_info" => {
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let (comfyui_path, extra_model_paths, civitai_api_key) = {
                let config = state.config.read().await;
                if config.comfyui_path.is_empty() {
                    return Err("ComfyUI path not configured".into());
                }
                (
                    config.comfyui_path.clone(),
                    config.extra_model_paths.clone(),
                    config.civitai_key(),
                )
            };
            let category = if command == "get_lora_civitai_info" {
                "loras"
            } else {
                "checkpoints"
            };
            let path = crate::commands::api::resolve_model_path(
                &comfyui_path,
                extra_model_paths.as_deref(),
                category,
                &filename,
            )
            .ok_or_else(|| format!("Model file not found: {}", filename))?;

            // Read modelspec (safetensors only)
            let modelspec = if filename.ends_with(".safetensors") {
                let p = path.clone();
                tokio::task::spawn_blocking(move || {
                    crate::commands::api::read_safetensors_modelspec(&p)
                        .ok()
                        .flatten()
                })
                .await
                .unwrap_or(None)
            } else {
                None
            };

            // Hash in blocking task
            let path_clone = path.clone();
            let sha256 =
                tokio::task::spawn_blocking(move || crate::commands::api::full_sha256(&path_clone))
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
            let autov2 = crate::commands::api::autov2_hash(&sha256);

            // CivitAI lookup by hash
            let civitai_url = format!(
                "https://civitai.com/api/v1/model-versions/by-hash/{}",
                autov2
            );
            let civitai_client = state
                .civitai_http_client()
                .await
                .map_err(|e| e.to_string())?;
            let mut civitai_req = civitai_client
                .get(&civitai_url)
                .header("User-Agent", "MooshieUI/0.7");
            if let Some(key) = civitai_api_key.filter(|v| !v.trim().is_empty()) {
                civitai_req = civitai_req.bearer_auth(key);
            }
            let civitai_data = match civitai_req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    resp.json::<serde_json::Value>().await.ok()
                }
                _ => None,
            };

            // Build result
            let mut result = serde_json::json!({
                "filename": filename,
                "hash": autov2,
                "modelspec_title": modelspec.as_ref().and_then(|m| m.get("title")),
                "modelspec_author": modelspec.as_ref().and_then(|m| m.get("author")),
                "modelspec_architecture": modelspec.as_ref().and_then(|m| m.get("architecture")),
                "modelspec_description": modelspec.as_ref().and_then(|m| m.get("description")),
                "modelspec_tags": modelspec.as_ref().and_then(|m| m.get("tags")),
            });

            if command == "get_lora_civitai_info" {
                result["modelspec_trigger_phrase"] =
                    serde_json::json!(modelspec.as_ref().and_then(|m| m.get("trigger_phrase")));
            }

            // Sidecar thumbnail (`{stem}.png` beside the model file)
            if let Some(sidecar) = crate::commands::api::read_model_sidecar_thumbnail_pub(&path) {
                result["thumbnail_url"] = serde_json::json!(sidecar);
            }
            if command == "get_checkpoint_civitai_info" {
                result["display_name"] =
                    serde_json::json!(modelspec.as_ref().and_then(|m| m.get("title")));
                result["base_model"] =
                    serde_json::json!(modelspec.as_ref().and_then(|m| m.get("architecture")));
            }

            // Merge CivitAI data
            if let Some(data) = civitai_data {
                result["civitai_version_id"] =
                    serde_json::json!(data.get("id").and_then(|v| v.as_u64()));
                result["civitai_model_id"] =
                    serde_json::json!(data.get("modelId").and_then(|v| v.as_u64()));
                result["civitai_nsfw"] =
                    serde_json::json!(crate::commands::api::civitai_version_is_mature(&data));
                if let Some(bm) = data.get("baseModel").and_then(|v| v.as_str()) {
                    if command == "get_checkpoint_civitai_info" {
                        result["base_model"] = serde_json::json!(bm);
                    }
                    result["civitai_base_model"] = serde_json::json!(bm);
                }
                if let Some(model) = data.get("model") {
                    if command == "get_checkpoint_civitai_info"
                        && result
                            .get("display_name")
                            .and_then(|v| v.as_str())
                            .is_none()
                    {
                        result["display_name"] =
                            serde_json::json!(model.get("name").and_then(|v| v.as_str()));
                    }
                    result["civitai_name"] =
                        serde_json::json!(model.get("name").and_then(|v| v.as_str()));
                    result["civitai_description"] =
                        serde_json::json!(model.get("description").and_then(|v| v.as_str()));
                    result["civitai_creator"] = serde_json::json!(model
                        .get("creator")
                        .and_then(|c| c.get("username"))
                        .or_else(|| model.get("user").and_then(|u| u.get("username")))
                        .and_then(|v| v.as_str()));
                }
                if let Some(stats) = data.get("stats") {
                    result["civitai_download_count"] =
                        serde_json::json!(stats.get("downloadCount").and_then(|v| v.as_u64()));
                    result["civitai_thumbs_up_count"] =
                        serde_json::json!(stats.get("thumbsUpCount").and_then(|v| v.as_u64()));
                }
                if command == "get_lora_civitai_info" {
                    if let Some(tw) = data.get("trainedWords").and_then(|v| v.as_array()) {
                        result["civitai_trigger_words"] = serde_json::json!(tw
                            .iter()
                            .filter_map(|w| w.as_str())
                            .collect::<Vec<_>>());
                    }
                }
                if let Some(images) = data.get("images").and_then(|v| v.as_array()) {
                    let imgs: Vec<serde_json::Value> = images.iter().filter_map(|img| {
                        img.get("url").and_then(|u| u.as_str()).map(|url| {
                            serde_json::json!({
                                "url": url,
                                "width": img.get("width").and_then(|w| w.as_u64()),
                                "height": img.get("height").and_then(|h| h.as_u64()),
                                "nsfw": img.get("nsfwLevel").and_then(|n| n.as_u64()).map(|n| if n <= 1 { "None" } else { "Level" }),
                            })
                        })
                    }).collect();
                    result["civitai_images"] = serde_json::json!(imgs);
                    if command == "get_checkpoint_civitai_info"
                        && result.get("thumbnail_url").is_none()
                    {
                        result["thumbnail_url"] =
                            serde_json::json!(imgs.first().and_then(|i| i.get("url")));
                    }
                }
            }

            Ok(result)
        }
        "fetch_cached_image" => {
            let url = args["url"].as_str().ok_or("Missing url")?.to_string();
            let bytes = commands::api::fetch_civitai_image_bytes(state.as_ref(), &url)
                .await
                .map_err(|e| e.to_string())?;
            use base64::{engine::general_purpose::STANDARD, Engine};
            let mime = commands::api::detect_image_mime(&bytes);
            Ok(serde_json::json!(format!(
                "data:{};base64,{}",
                mime,
                STANDARD.encode(&bytes)
            )))
        }

        // --- ComfyUI node checks ---
        "check_node_available" => {
            let node_class = args["nodeClass"]
                .as_str()
                .ok_or("Missing nodeClass")?
                .to_string();
            let required_inputs: Option<Vec<String>> = args["requiredInputs"].as_array().map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            });
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            match state
                .api_get_for_worker(worker_id, &format!("/object_info/{}", node_class))
                .await
            {
                Ok(val) => Ok(serde_json::json!(crate::commands::api::node_info_matches(
                    &val,
                    &node_class,
                    required_inputs.as_deref()
                ))),
                Err(_) => Ok(serde_json::json!(false)),
            }
        }
        "is_custom_node_installed" => {
            let node_name = args["nodeName"]
                .as_str()
                .ok_or("Missing nodeName")?
                .to_string();
            // One plain directory name: otherwise this is an existence oracle
            // for any path on the host.
            if !commands::api::is_safe_path_component(&node_name) {
                return Err("Invalid custom node name".to_string());
            }
            let config = state.config.read().await;
            let target_dir = std::path::Path::new(&config.comfyui_path)
                .join("custom_nodes")
                .join(&node_name);
            Ok(serde_json::json!(target_dir.exists()))
        }
        "is_rife_installed" => {
            let comfyui_path = state.config.read().await.comfyui_path.clone();
            Ok(serde_json::json!(crate::comfyui::nodes::is_rife_installed(
                &comfyui_path
            )))
        }
        "install_rife" => {
            let (comfyui_path, venv_path, network_proxy, pip_index_url) = {
                let config = state.config.read().await;
                (
                    config.comfyui_path.clone(),
                    config.venv_path.clone(),
                    config.network_proxy.clone(),
                    config.pip_index_url.clone(),
                )
            };

            let emit = |step: &str, message: &str, done: bool| {
                state.broadcast(
                    "install:progress",
                    serde_json::json!({
                        "node_name": "ComfyUI-Frame-Interpolation",
                        "step": step,
                        "message": message,
                        "done": done,
                    }),
                );
            };

            let result = crate::comfyui::nodes::install_rife(
                &state.http_client,
                &comfyui_path,
                &venv_path,
                network_proxy.as_deref(),
                pip_index_url.as_deref(),
                &emit,
            )
            .await;

            if let Err(e) = &result {
                emit("error", e, true);
            }
            result.map(|_| serde_json::json!(null))
        }
        "is_h3_turbo_installed" => {
            let comfyui_path = state.config.read().await.comfyui_path.clone();
            Ok(serde_json::json!(
                crate::comfyui::nodes::is_h3_turbo_installed(&comfyui_path)
            ))
        }
        "install_h3_turbo" => {
            let (comfyui_path, venv_path, network_proxy, pip_index_url) = {
                let config = state.config.read().await;
                (
                    config.comfyui_path.clone(),
                    config.venv_path.clone(),
                    config.network_proxy.clone(),
                    config.pip_index_url.clone(),
                )
            };

            let emit = |step: &str, message: &str, done: bool| {
                state.broadcast(
                    "install:progress",
                    serde_json::json!({
                        "node_name": "ComfyUI-MiniMax-H3-Turbo",
                        "step": step,
                        "message": message,
                        "done": done,
                    }),
                );
            };

            let result = crate::comfyui::nodes::install_h3_turbo(
                &comfyui_path,
                &venv_path,
                network_proxy.as_deref(),
                pip_index_url.as_deref(),
                &emit,
            )
            .await;

            if let Err(e) = &result {
                emit("error", e, true);
            }
            result.map(|_| serde_json::json!(null))
        }
        "is_h3_teacache_installed" => {
            let comfyui_path = state.config.read().await.comfyui_path.clone();
            Ok(serde_json::json!(
                crate::comfyui::nodes::is_h3_teacache_installed(&comfyui_path)
            ))
        }
        "get_h3_vdn_status" => {
            let precision = serde_json::from_value::<Option<crate::comfyui::h3_vdn::VdnPrecision>>(
                args["precision"].clone(),
            )
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
            Ok(serde_json::json!(state.h3_vdn_status(precision).await))
        }
        "install_h3_vdn" => {
            let precision = serde_json::from_value::<Option<crate::comfyui::h3_vdn::VdnPrecision>>(
                args["precision"].clone(),
            )
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
            let emit = |step: &str, message: &str, done: bool| {
                state.broadcast("install:progress", serde_json::json!({
                    "node_name": crate::comfyui::h3_vdn::PACKAGE, "step": step, "message": message, "done": done
                }));
            };
            let result = state.install_h3_vdn(precision, &emit).await;
            if let Err(error) = &result {
                emit("error", error, true);
            }
            result.map(|_| serde_json::json!(null))
        }
        "install_h3_teacache" => {
            let (comfyui_path, venv_path, network_proxy, pip_index_url) = {
                let config = state.config.read().await;
                (
                    config.comfyui_path.clone(),
                    config.venv_path.clone(),
                    config.network_proxy.clone(),
                    config.pip_index_url.clone(),
                )
            };

            let emit = |step: &str, message: &str, done: bool| {
                state.broadcast(
                    "install:progress",
                    serde_json::json!({
                        "node_name": "ComfyUI-MiniMaxH3-TeaCache",
                        "step": step,
                        "message": message,
                        "done": done,
                    }),
                );
            };

            let result = crate::comfyui::nodes::install_h3_teacache(
                &comfyui_path,
                &venv_path,
                network_proxy.as_deref(),
                pip_index_url.as_deref(),
                &emit,
            )
            .await;

            if let Err(e) = &result {
                emit("error", e, true);
            }
            result.map(|_| serde_json::json!(null))
        }

        // --- Config extras ---
        "set_gallery_path" => {
            let path = args["path"].as_str().unwrap_or("").to_string();
            let trimmed = path.trim().to_string();
            let resolved = if trimmed.is_empty() {
                let cfg = {
                    let mut cfg = state.config.write().await;
                    cfg.gallery_path = None;
                    cfg.clone()
                };
                config::save_config(&cfg)?;
                let dir = config::app_data_dir()
                    .ok_or("Cannot find app data directory")?
                    .join("gallery");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                dir.to_string_lossy().into_owned()
            } else {
                let p = std::path::Path::new(&trimmed);
                std::fs::create_dir_all(p)
                    .map_err(|e| format!("Cannot create gallery directory: {}", e))?;
                let cfg = {
                    let mut cfg = state.config.write().await;
                    cfg.gallery_path = Some(trimmed.clone());
                    cfg.clone()
                };
                config::save_config(&cfg)?;
                trimmed
            };
            Ok(serde_json::json!(resolved))
        }

        // --- Misc ---
        "get_comfyui_version" => {
            let config = state.config.read().await;
            let comfyui_dir = std::path::Path::new(&config.comfyui_path).to_path_buf();
            drop(config);
            let info = crate::comfyui_version::comfyui_version_info(&comfyui_dir);
            Ok(serde_json::to_value(info).map_err(|e| e.to_string())?)
        }
        "get_comfyui_snapshots" => {
            let base = crate::config::app_data_dir()
                .ok_or_else(|| "Cannot determine app data directory".to_string())?;
            let list = crate::comfyui_snapshot::list_snapshots(&base);
            Ok(serde_json::to_value(list).map_err(|e| e.to_string())?)
        }
        "rollback_comfyui" => {
            Err("ComfyUI rollback must be triggered from the desktop application.".to_string())
        }
        "fetch_release_notes" => {
            let resp = state
                .http_client
                .get("https://api.github.com/repos/Mooshieblob1/MooshieUI/releases")
                .query(&[("per_page", "20")])
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "MooshieUI-Desktop")
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("GitHub API returned {}", resp.status()));
            }
            let releases: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            // Map to the same { version, body, published_at } shape the desktop
            // command (commands::api::fetch_release_notes) returns, so the
            // browser-mode client sees a defined `version` instead of raw GitHub
            // release objects (which carry `tag_name`, not `version`).
            let notes: Vec<serde_json::Value> = releases
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|r| {
                            let tag = r.get("tag_name")?.as_str()?;
                            Some(serde_json::json!({
                                "version": tag,
                                "body": r.get("body").and_then(|b| b.as_str()).unwrap_or(""),
                                "published_at": r
                                    .get("published_at")
                                    .and_then(|p| p.as_str())
                                    .unwrap_or(""),
                            }))
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(serde_json::json!(notes))
        }
        "export_logs" => {
            // In server/browser mode there is no meaningful host filesystem path
            // for a remote browser, so build the full diagnostic log (same
            // content as the desktop command, including the llama-server log) and
            // return it as a string for the client to download.
            let frontend_logs = args
                .get("frontendLogs")
                .and_then(|v| v.as_array())
                .map(|lines| {
                    lines
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect::<Vec<String>>()
                });
            let content = crate::commands::api::build_diagnostic_log(&state, frontend_logs).await;
            Ok(serde_json::json!({ "content": content }))
        }
        "get_logs" => {
            let source = args.get("source").and_then(|v| v.as_str()).unwrap_or("");
            let lines = args
                .get("lines")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);
            let out = crate::commands::api::get_logs_internal(&state, source, lines).await;
            Ok(serde_json::json!(out))
        }

        "cancel_download" => {
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let worker_id = args
                .get("workerId")
                .or_else(|| args.get("worker_id"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            state.request_download_cancel(&filename);
            if let Some(wid) = worker_id {
                if state.gpu_manager.is_remote_worker(wid) {
                    commands::colab::cancel_remote_worker_download(&state, wid, &filename)
                        .await
                        .map_err(|e| e.to_string())?;
                }
            }
            Ok(serde_json::Value::Null)
        }
        "resolve_download_filename" => {
            let url = args["url"].as_str().ok_or("Missing url")?.to_string();
            let name = state
                .resolve_download_filename(&url)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(name))
        }
        "download_model" => {
            let url = args["url"].as_str().ok_or("Missing url")?.to_string();
            let category = args["category"]
                .as_str()
                .ok_or("Missing category")?
                .to_string();
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let install_dir = args["installDir"].as_str().map(|s| s.to_string());
            let expected_sha256 = args["expectedSha256"].as_str().map(|s| s.to_string());
            let worker_id = args
                .get("workerId")
                .or_else(|| args.get("worker_id"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);

            if let Some(wid) = worker_id {
                if state.gpu_manager.is_remote_worker(wid) {
                    let event_tx = state.event_tx.clone();
                    commands::colab::download_model_to_remote_worker(
                        &state,
                        wid,
                        &url,
                        &category,
                        &filename,
                        expected_sha256.as_deref(),
                        move |p| {
                            let _ = event_tx.send(crate::state::BroadcastEvent {
                                event: "download:progress".to_string(),
                                payload: serde_json::json!({
                                    "filename": p.filename,
                                    "downloaded": p.downloaded,
                                    "total": p.total,
                                    "done": p.done,
                                }),
                            });
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    return serde_json::to_value(commands::api::DownloadModelResult {
                        status: "downloaded".to_string(),
                        deduplicated: false,
                        filename,
                        existing_path: None,
                    })
                    .map_err(|e| e.to_string());
                }
                if state.gpu_manager.worker(wid).is_none() {
                    return Err(format!("GPU worker {wid} not found"));
                }
            }

            let (comfyui_path_cfg, extra_model_paths, hf_token) = {
                let cfg = state.config.read().await;
                commands::api::validate_model_download_target(
                    &cfg.comfyui_path,
                    cfg.extra_model_paths.as_deref(),
                    &category,
                    &filename,
                    install_dir.as_deref(),
                )
                .map_err(|e| e.to_string())?;
                (
                    cfg.comfyui_path.clone(),
                    cfg.extra_model_paths.clone(),
                    crate::comfyui::client::resolve_hf_token(Some(&cfg)),
                )
            };

            let progress_event =
                |tx: &tokio::sync::broadcast::Sender<crate::state::BroadcastEvent>,
                 fname: &str,
                 dl: u64,
                 tot: u64,
                 done: bool| {
                    let _ = tx.send(crate::state::BroadcastEvent {
                        event: "download:progress".to_string(),
                        payload: serde_json::json!({
                            "filename": fname,
                            "downloaded": dl,
                            "total": tot,
                            "done": done,
                        }),
                    });
                };

            if let Some(ref expected_sha) = expected_sha256 {
                if let Some(matched) = commands::api::find_existing_model_by_sha256_for_category(
                    &comfyui_path_cfg,
                    extra_model_paths.as_deref(),
                    &category,
                    install_dir.as_deref(),
                    expected_sha,
                )
                .await
                .map_err(|e| e.to_string())?
                {
                    log::info!(
                        "Skipping download of '{}' ({}): SHA-256 already matched '{}'",
                        filename,
                        category,
                        matched.relative_filename
                    );
                    progress_event(
                        &state.event_tx,
                        &filename,
                        matched.size_bytes,
                        matched.size_bytes,
                        true,
                    );
                    return serde_json::to_value(commands::api::DownloadModelResult {
                        status: "deduplicated".to_string(),
                        deduplicated: true,
                        filename: matched.relative_filename.clone(),
                        existing_path: Some(format!("{}/{}", category, matched.relative_filename)),
                    })
                    .map_err(|e| e.to_string());
                }
            }

            // Resolve destination directory
            let models_dir = if let Some(ref dir) = install_dir {
                std::path::PathBuf::from(dir)
            } else {
                let comfyui_path = if comfyui_path_cfg.is_empty() {
                    ".".to_string()
                } else {
                    comfyui_path_cfg
                };
                std::path::Path::new(&comfyui_path)
                    .join("models")
                    .join(&category)
            };
            tokio::fs::create_dir_all(&models_dir)
                .await
                .map_err(|e| e.to_string())?;
            let dest = models_dir.join(&filename);

            // Skip if the file on disk is complete and matches the expected hash.
            let dl_client = state
                .http_client_for_url(&url)
                .await
                .map_err(|e| e.to_string())?;
            if crate::comfyui::client::reuse_existing_model_download_with_hf(
                &dl_client,
                Some(&state.http_client_no_redirect),
                hf_token.as_deref(),
                &url,
                &dest,
                &filename,
                expected_sha256.as_deref(),
            )
            .await
            .map_err(|e| e.to_string())?
            {
                progress_event(&state.event_tx, &filename, 1, 1, true);
                return serde_json::to_value(commands::api::DownloadModelResult {
                    status: "reused".to_string(),
                    deduplicated: true,
                    filename: filename.clone(),
                    existing_path: Some(format!("{category}/{filename}")),
                })
                .map_err(|e| e.to_string());
            }

            // Download with progress broadcast and HTTP Range resume.
            let event_tx = state.event_tx.clone();
            let dl_client = state
                .http_client_for_url(&url)
                .await
                .map_err(|e| e.to_string())?;
            let civitai_key =
                if crate::comfyui::client::is_civitai_url(&url) && !url_has_token_param(&url) {
                    // Browser clients below admin no longer hold the instance's
                    // CivitAI key to append as `?token=`, so the server adds it.
                    commands::api::civitai_key_with_fallback(&state, None).await
                } else {
                    None
                };
            let part = crate::comfyui::client::partial_download_path(&dest);
            let url_key = crate::comfyui::client::redact_url_for_display(&url);

            state.clear_download_cancel(&filename);
            let dl_result = crate::download::download_resumable(
                &part,
                &url_key,
                &filename,
                crate::download::STALL_TIMEOUT,
                crate::download::RESPONSE_TIMEOUT,
                crate::download::MAX_TRANSIENT_RETRIES,
                |resume| {
                    let dl_client = dl_client.clone();
                    let no_redirect_client = state.http_client_no_redirect.clone();
                    let url = url.clone();
                    let hf_token = hf_token.clone();
                    let civitai_key = civitai_key.clone();
                    async move {
                        crate::comfyui::client::send_model_download_request(
                            &dl_client,
                            &no_redirect_client,
                            &url,
                            hf_token.as_deref(),
                            civitai_key.as_deref(),
                            Some("MooshieUI/1.3.0"),
                            resume,
                        )
                        .await
                    }
                },
                |resp| {
                    if !resp.status().is_success() {
                        let status = resp.status();
                        return Err(crate::error::AppError::Other(
                            crate::comfyui::client::download_status_error_message(&url, status),
                        ));
                    }
                    let content_type = resp
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_lowercase();
                    crate::comfyui::client::reject_non_model_download_content_type(
                        &url,
                        &content_type,
                    )
                },
                |downloaded, total| {
                    progress_event(&event_tx, &filename, downloaded, total, false);
                },
                || state.is_download_cancelled(&filename),
            )
            .await;

            let res = match dl_result {
                Ok(res) => res,
                Err(e) => {
                    if state.is_download_cancelled(&filename) {
                        state.clear_download_cancel(&filename);
                    }
                    progress_event(&event_tx, &filename, 0, 0, true);
                    return Err(e.to_string());
                }
            };
            progress_event(
                &event_tx,
                &filename,
                res.downloaded,
                res.expected_len.unwrap_or(0),
                true,
            );

            // Length, SHA256 (if provided) and format checks, then rename into place.
            crate::comfyui::client::finalize_partial_download(
                &part,
                &dest,
                &filename,
                res.downloaded,
                res.expected_len,
                expected_sha256.as_deref(),
            )
            .await
            .map_err(|e| e.to_string())?;

            serde_json::to_value(commands::api::DownloadModelResult {
                status: "downloaded".to_string(),
                deduplicated: false,
                filename,
                existing_path: None,
            })
            .map_err(|e| e.to_string())
        }

        // --- Interrogator (ONNX Runtime + model files) ---
        "interrogate_image" | "interrogate_image_path" | "interrogate_gallery_image" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Interrogation is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let image_bytes: Vec<u8> = match command {
                    "interrogate_image" => {
                        let image_base64 = args["imageBase64"]
                            .as_str()
                            .ok_or("Missing imageBase64")?
                            .to_string();
                        use base64::Engine;
                        base64::engine::general_purpose::STANDARD
                            .decode(&image_base64)
                            .map_err(|e| format!("Invalid base64: {}", e))?
                    }
                    "interrogate_image_path" => {
                        // Reading an arbitrary on-disk path is a desktop-only action.
                        // Allowing it for remote LAN clients is an arbitrary file read.
                        if !caller_is_local {
                            return Err(
                                "Reading arbitrary file paths is not available in browser mode."
                                    .to_string(),
                            );
                        }
                        let path = args["path"].as_str().ok_or("Missing path")?.to_string();
                        std::fs::read(&path).map_err(|e| format!("Failed to read image: {}", e))?
                    }
                    "interrogate_gallery_image" => {
                        let filename = args["filename"]
                            .as_str()
                            .ok_or("Missing filename")?
                            .to_string();
                        if !is_single_safe_filename(&filename) {
                            return Err("Invalid filename".to_string());
                        }
                        // Resolve within the caller's own gallery directory so a LAN
                        // user cannot read another user's (or the admin's) images.
                        let dir =
                            user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
                        let path = dir.join(&filename);
                        std::fs::read(&path).map_err(|e| e.to_string())?
                    }
                    _ => unreachable!(),
                };
                let image_bytes = Arc::new(image_bytes);
                let mut result = run_interrogation_headless(&state, image_bytes.clone()).await?;
                result.image_token = Some(
                    state
                        .interrogate_frames
                        .insert(crate::prompt_assistant::vision::Frame::Bytes(image_bytes)),
                );
                serde_json::to_value(result).map_err(|e| e.to_string())
            }
        }
        "interrogate_clipboard" => Err(
            "interrogate_clipboard not available in browser mode (no clipboard access)".to_string(),
        ),
        "list_interrogator_models" => {
            let (root_dir, custom_models) = {
                let interrogator = state.interrogator.read().await;
                let config = state.config.read().await;
                (
                    interrogator.root_dir(),
                    config.interrogator_custom_models.clone(),
                )
            };
            serde_json::to_value(crate::interrogator::model_statuses_with_custom(
                &root_dir,
                &custom_models,
            ))
            .map_err(|e| e.to_string())
        }
        "delete_interrogator_model" => {
            let model_id = args["modelId"]
                .as_str()
                .ok_or("Missing modelId")?
                .to_string();
            let (root_dir, custom_models) = {
                let interrogator = state.interrogator.read().await;
                let config = state.config.read().await;
                (
                    interrogator.root_dir(),
                    config.interrogator_custom_models.clone(),
                )
            };
            let is_python = crate::interrogator::find_model(&model_id)
                .map(|m| m.family.is_python())
                .unwrap_or(false);
            if is_python {
                if let Ok(mut py_guard) = state.python_tagger.lock() {
                    py_guard.unload();
                }
            }
            crate::interrogator::delete_model_files_at(&root_dir, &model_id, &custom_models)
                .map_err(|e| e.to_string())?;
            state
                .interrogator
                .write()
                .await
                .forget_deleted_model(&model_id);
            Ok(serde_json::Value::Null)
        }
        "tagger_interrogate" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Interrogation is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let model_id = args["modelId"]
                    .as_str()
                    .ok_or("Missing modelId")?
                    .to_string();
                let image_bytes = resolve_webserver_image_bytes(args, caller_is_local, username)?;
                let floor = args["floorThreshold"]
                    .as_f64()
                    .map(|v| v as f32)
                    .unwrap_or(0.03)
                    .clamp(0.01, 0.99);
                let thresholds = crate::interrogator::CategoryThresholds::floor(floor);
                let detect_artists = args["detectArtists"].as_bool().unwrap_or(false);
                let artist_top_k = args["artistTopK"]
                    .as_u64()
                    .map(|v| v as usize)
                    .unwrap_or(10)
                    .clamp(1, 25);

                let (venv_path, custom_models, artist_threshold) = {
                    let config = state.config.read().await;
                    (
                        config.venv_path.clone(),
                        config.interrogator_custom_models.clone(),
                        detect_artists.then_some(0.001_f32),
                    )
                };
                let root_dir = { state.interrogator.read().await.root_dir() };
                let model_dir =
                    crate::interrogator::resolve_model_dir(&model_id, &root_dir, &custom_models)
                        .map_err(|e| e.to_string())?;
                let is_custom = custom_models.iter().any(|m| m.id == model_id);
                ensure_model_and_runtime_headless(
                    &state,
                    &model_id,
                    &model_dir,
                    is_custom,
                    detect_artists,
                )
                .await?;

                let image_bytes = Arc::new(image_bytes);
                let bytes = image_bytes.clone();
                let state2 = Arc::clone(&state);
                let mut result = tokio::task::spawn_blocking(move || {
                    let needs_load = {
                        let mut guard = state2.interrogator.blocking_write();
                        guard.set_model(&model_id, model_dir.clone());
                        guard.needs_load(detect_artists)
                    };
                    if needs_load {
                        let _ = state2.event_tx.send(crate::state::BroadcastEvent {
                            event: "interrogator:stage".to_string(),
                            payload: serde_json::json!("loading_model"),
                        });
                    }
                    let _ = state2.event_tx.send(crate::state::BroadcastEvent {
                        event: "interrogator:stage".to_string(),
                        payload: serde_json::json!("running_inference"),
                    });
                    crate::interrogator_ops::run_hybrid_interrogation_blocking(
                        &state2,
                        &venv_path,
                        &model_id,
                        model_dir,
                        &bytes,
                        thresholds,
                        artist_threshold,
                        artist_top_k,
                    )
                    .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| format!("Inference task failed: {}", e))??;

                result.image_token = Some(
                    state
                        .interrogate_frames
                        .insert(crate::prompt_assistant::vision::Frame::Bytes(image_bytes)),
                );
                serde_json::to_value(result).map_err(|e| e.to_string())
            }
        }
        "tagger_detect_artists" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Artist detection is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let image_bytes = resolve_webserver_image_bytes(args, caller_is_local, username)?;
                let top_k = args["topK"]
                    .as_u64()
                    .map(|v| v as usize)
                    .unwrap_or(10)
                    .clamp(1, 25);
                let root_dir = { state.interrogator.read().await.root_dir() };
                if !crate::kaloscope::is_downloaded_at(&root_dir) {
                    crate::kaloscope::ensure_downloaded_headless_at(&state.http_client, &root_dir)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                if !crate::interrogator::is_ort_library_present_at(&root_dir) {
                    crate::interrogator::ensure_ort_library_headless_at(
                        &state.http_client,
                        &root_dir,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                }
                let state2 = Arc::clone(&state);
                let hits = tokio::task::spawn_blocking(move || {
                    let _ = state2.event_tx.send(crate::state::BroadcastEvent {
                        event: "interrogator:stage".to_string(),
                        payload: serde_json::json!("running_inference"),
                    });
                    let mut guard = state2.interrogator.blocking_write();
                    guard
                        .detect_artists_only(&image_bytes, top_k, 0.001)
                        .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| format!("Artist detection failed: {}", e))??;
                serde_json::to_value(hits).map_err(|e| e.to_string())
            }
        }
        "tagger_download_model" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Interrogator download is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let model_id = args["modelId"]
                    .as_str()
                    .ok_or("Missing modelId")?
                    .to_string();
                let custom_models =
                    { state.config.read().await.interrogator_custom_models.clone() };
                if custom_models.iter().any(|m| m.id == model_id) {
                    return Ok(serde_json::Value::Null);
                }
                let root_dir = { state.interrogator.read().await.root_dir() };
                let model_dir = if model_id == crate::kaloscope::MODEL_ID {
                    crate::kaloscope::model_dir(&root_dir)
                } else {
                    crate::interrogator::resolve_model_dir(&model_id, &root_dir, &custom_models)
                        .map_err(|e| e.to_string())?
                };
                ensure_model_and_runtime_headless(&state, &model_id, &model_dir, false, false)
                    .await?;
                Ok(serde_json::Value::Null)
            }
        }
        "tagger_unload_models" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let state2 = Arc::clone(&state);
                tokio::task::spawn_blocking(move || {
                    crate::interrogator_ops::unload_all_blocking(&state2);
                })
                .await
                .map_err(|e| format!("Unload failed: {}", e))?;
                Ok(serde_json::Value::Null)
            }
        }
        "tagger_python_status" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let venv_path = { state.config.read().await.venv_path.clone() };
                let status = crate::interrogator_py::check_python_status(&venv_path).await;
                serde_json::to_value(status).map_err(|e| e.to_string())
            }
        }
        "tagger_export_batch_zip" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let entries: Vec<crate::interrogator_ops::BatchZipEntry> =
                    serde_json::from_value(args["entries"].clone())
                        .map_err(|e| format!("Invalid entries payload: {}", e))?;
                let b64 = tokio::task::spawn_blocking(move || {
                    crate::interrogator_ops::build_batch_txt_zip(entries).map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| format!("ZIP task failed: {}", e))??;
                Ok(serde_json::Value::String(b64))
            }
        }
        "tagger_booru_artist_info" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let names: Vec<String> = serde_json::from_value(args["names"].clone())
                    .map_err(|e| format!("Invalid names array: {}", e))?;
                let safebooru = args["safebooru"].as_bool().unwrap_or(true);
                let map = crate::interrogator_ops::fetch_booru_artist_counts(
                    &state.http_client,
                    &names,
                    safebooru,
                )
                .await
                .map_err(|e| e.to_string())?;
                serde_json::to_value(map).map_err(|e| e.to_string())
            }
        }
        "tagger_booru_artist_preview" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let artist = args["artist"].as_str().ok_or("Missing artist")?.to_string();
                let safebooru = args["safebooru"].as_bool().unwrap_or(true);
                let data_uri = crate::interrogator_ops::fetch_booru_artist_preview(
                    &state.http_client,
                    &artist,
                    safebooru,
                )
                .await
                .map_err(|e| e.to_string())?;
                serde_json::to_value(data_uri).map_err(|e| e.to_string())
            }
        }
        "semantic_status" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Semantic search is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
                let status = state.semantic.status_for_dir(&dir);
                serde_json::to_value(status).map_err(|e| e.to_string())
            }
        }
        "semantic_download_model" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Semantic search is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let state2 = Arc::clone(&state);
                state
                    .semantic
                    .download_model(&state.http_client, move |progress| {
                        if let Ok(val) = serde_json::to_value(&progress) {
                            crate::semantic_search::broadcast_sse_event(
                                &state2,
                                "semantic:download_progress",
                                val,
                                None,
                            );
                        }
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(serde_json::Value::Null)
            }
        }
        "semantic_start_index" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Semantic search is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
                let state2 = Arc::clone(&state);
                let target_user = username.map(str::to_string);
                state
                    .semantic
                    .start_index_for_dir(dir, move |progress| {
                        if let Ok(val) = serde_json::to_value(&progress) {
                            crate::semantic_search::broadcast_sse_event(
                                &state2,
                                "semantic:index_progress",
                                val,
                                Some(target_user.as_deref()),
                            );
                        }
                    })
                    .map_err(|e| e.to_string())?;
                Ok(serde_json::Value::Null)
            }
        }
        "semantic_cancel_index" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Semantic search is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
                state.semantic.cancel_index_for_dir(&dir);
                Ok(serde_json::Value::Null)
            }
        }
        "semantic_search_text" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Semantic search is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let query = args["query"].as_str().unwrap_or_default().to_string();
                let limit = args["limit"].as_u64().map(|v| v as u32);
                let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
                let hits = state
                    .semantic
                    .search_text(&dir, &query, limit)
                    .await
                    .map_err(|e| e.to_string())?;
                serde_json::to_value(hits).map_err(|e| e.to_string())
            }
        }
        "semantic_search_image" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Semantic search is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
                let gallery_path = args["galleryPath"]
                    .as_str()
                    .or_else(|| args["gallery_path"].as_str());
                let image_base64 = args["imageBase64"]
                    .as_str()
                    .or_else(|| args["image_base64"].as_str());
                let limit = args["limit"].as_u64().map(|v| v as u32);
                let (resolved_path, image_bytes) = match (gallery_path, image_base64) {
                    (Some(p), None) => (
                        Some(
                            crate::semantic_search::resolve_query_gallery_path(
                                &dir,
                                p,
                                caller_is_local && username.is_none(),
                            )
                            .map_err(|e| e.to_string())?,
                        ),
                        None,
                    ),
                    (None, Some(b64)) => (
                        None,
                        Some(
                            crate::semantic_search::decode_base64_image(b64)
                                .map_err(|e| e.to_string())?,
                        ),
                    ),
                    _ => {
                        return Err("Provide exactly one of galleryPath or imageBase64.".to_string())
                    }
                };
                let hits = state
                    .semantic
                    .search_image(&dir, resolved_path, image_bytes, limit)
                    .await
                    .map_err(|e| e.to_string())?;
                serde_json::to_value(hits).map_err(|e| e.to_string())
            }
        }
        "semantic_image_map" => {
            #[cfg(not(any(feature = "desktop", feature = "server")))]
            {
                return Err("Semantic search is not available in this build".to_string());
            }
            #[cfg(any(feature = "desktop", feature = "server"))]
            {
                let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
                let map = state
                    .semantic
                    .image_map(&dir)
                    .await
                    .map_err(|e| e.to_string())?;
                serde_json::to_value(map).map_err(|e| e.to_string())
            }
        }
        "add_custom_interrogator_model" => {
            let path = args["path"].as_str().ok_or("Missing path")?.to_string();
            let dir = std::path::PathBuf::from(&path);
            // Resolve symlinks and remove `..` traversal before any I/O.
            let dir = dir
                .canonicalize()
                .map_err(|e| format!("Cannot access '{}': {}", path, e))?;
            // In server mode, restrict the path to the interrogator-managed models root
            // to prevent a remote caller from registering arbitrary filesystem paths.
            {
                let interrogator = state.interrogator.read().await;
                let root = interrogator.root_dir();
                if let Ok(allowed) = root.canonicalize() {
                    if !dir.starts_with(&allowed) {
                        return Err(format!(
                            "Custom tagger model path must be inside the interrogator \
                             models directory ('{}').",
                            allowed.display()
                        ));
                    }
                }
            }
            let path = dir.to_string_lossy().to_string();
            if !dir.join(crate::interrogator::MODEL_FILENAME).exists() {
                return Err(format!(
                    "Folder '{}' does not contain model.onnx.",
                    dir.display()
                ));
            }
            if !dir.join(crate::interrogator::TAGS_FILENAME).exists() {
                return Err(format!(
                    "Folder '{}' does not contain selected_tags.csv.",
                    dir.display()
                ));
            }
            let folder_name = dir
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "custom".to_string());
            let id = format!("custom-{}", folder_name);
            let label = folder_name.clone();
            let mut config = state.config.write().await;
            if config.interrogator_custom_models.iter().any(|m| m.id == id) {
                return Err(format!(
                    "A custom model with id '{}' is already registered.",
                    id
                ));
            }
            config
                .interrogator_custom_models
                .push(crate::config::CustomInterrogatorModel { id, label, path });
            crate::config::save_config(&config).map_err(|e| e.to_string())?;
            Ok(serde_json::Value::Null)
        }
        "remove_custom_interrogator_model" => {
            let id = args["id"].as_str().ok_or("Missing id")?.to_string();
            let mut config = state.config.write().await;
            let before = config.interrogator_custom_models.len();
            config.interrogator_custom_models.retain(|m| m.id != id);
            if config.interrogator_custom_models.len() == before {
                return Err(format!("No custom model with id '{}' found in config.", id));
            }
            if config.interrogator_model == id {
                config.interrogator_model =
                    crate::interrogator::DEFAULT_INTERROGATOR_MODEL.to_string();
            }
            crate::config::save_config(&config).map_err(|e| e.to_string())?;
            Ok(serde_json::Value::Null)
        }

        // --- Prompt assistant ---
        #[cfg(any(feature = "desktop", feature = "server"))]
        "detect_llm_hardware" => {
            let hw = tokio::task::spawn_blocking(crate::prompt_assistant::hardware::detect)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(hw).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "list_llm_catalog" => serde_json::to_value(crate::prompt_assistant::catalog::catalog())
            .map_err(|e| e.to_string()),
        #[cfg(any(feature = "desktop", feature = "server"))]
        "llm_status" => {
            let pa = &state.prompt_assistant;
            // `external_enabled` decides whether the frontend offers the
            // assistant at all: with an external provider configured it is
            // usable with no local model installed.
            let (external_enabled, external_vision, local_model_id, model_tier, online_rag_enabled) = {
                let cfg = state.config.read().await;
                let ext_vision = if cfg.llm_external_enabled {
                    crate::prompt_assistant::vision::cached_external_vision_support(
                        &cfg.llm_provider,
                        &cfg.llm_external_base_url,
                        &cfg.llm_external_model,
                    )
                } else {
                    None
                };
                (
                    cfg.llm_external_enabled,
                    ext_vision,
                    cfg.prompt_assistant_model_id.clone(),
                    cfg.llm_model_tier.clone(),
                    cfg.llm_online_rag_enabled,
                )
            };
            Ok(serde_json::json!({
                "installed_models": pa.installed_models(),
                "active_model": pa.server.active_model(),
                "server_running": pa.server.is_running(),
                "external_enabled": external_enabled,
                "external_vision": external_vision,
                "describe_model": pa.vision_model(local_model_id.as_deref()),
                "model_tier": model_tier,
                "online_rag_enabled": online_rag_enabled,
            }))
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "lookup_prompt_rag" => {
            let query: crate::prompt_assistant::rag::RagQuery =
                serde_json::from_value(args["query"].clone()).map_err(|e| e.to_string())?;
            let online_enabled = state.config.read().await.llm_online_rag_enabled;
            let res =
                crate::prompt_assistant::rag::lookup(&state.http_client, &query, online_enabled)
                    .await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "unload_llm" => {
            state.prompt_assistant.server.unload().await;
            Ok(serde_json::Value::Null)
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "enhance_prompt" | "compose_prompt" => {
            let input = if command == "enhance_prompt" {
                args["prompt"].as_str().unwrap_or("").to_string()
            } else {
                args["description"].as_str().unwrap_or("").to_string()
            };
            let family = args["family"].as_str().unwrap_or("unknown").to_string();
            let mode = if command == "enhance_prompt" {
                crate::prompt_assistant::grounding::GenMode::Enhance
            } else {
                crate::prompt_assistant::grounding::GenMode::Compose
            };
            let length = args["opts"]["length"].as_str().map(|s| s.to_string());
            let include_artists = args["opts"]["include_artists"].as_bool().unwrap_or(false);
            let instruction = args["opts"]["instruction"]
                .as_str()
                .unwrap_or("")
                .to_string();
            let labels: Vec<String> = args["opts"]["reference_labels"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|v| v.as_str().unwrap_or("").to_string())
                        .collect()
                })
                .unwrap_or_default();
            let character_notes = args["opts"]["character_notes"]
                .as_str()
                .unwrap_or("")
                .to_string();
            let recipes = args["opts"]["recipes"].as_str().unwrap_or("").to_string();
            let live_prompt = args["opts"]["live_prompt"]
                .as_str()
                .unwrap_or("")
                .to_string();
            let chat = args["opts"]["chat"].as_bool().unwrap_or(false);
            let image_data: Option<Vec<String>> = args["imageData"].as_array().map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            });
            let history = crate::prompt_assistant::history::history_from_args(&args["history"]);

            match args["requestId"].as_str() {
                // Browser mode delivers the result asynchronously over SSE.
                // Loading the LLM and generating can outlast the reverse proxy's
                // ~100s limit, which turns a blocking POST into a Cloudflare 524.
                // The POST returns immediately and the result/error is broadcast
                // back to the requesting user via `llm:result` / `llm:error`.
                Some(request_id) => {
                    let request_id = request_id.to_string();
                    let owner = username.map(|s| s.to_string());
                    let state = state.clone();
                    tokio::spawn(async move {
                        let (event, payload) = match crate::prompt_assistant::cancel::run(
                            Some(&request_id),
                            owner.as_deref(),
                            run_prompt_assistant_headless(
                                &state,
                                &input,
                                &history,
                                &family,
                                mode,
                                length.as_deref(),
                                include_artists,
                                &instruction,
                                &labels,
                                &character_notes,
                                &recipes,
                                &live_prompt,
                                chat,
                                image_data,
                            ),
                        )
                        .await
                        .unwrap_or_else(|| Err(crate::prompt_assistant::cancel::CANCELLED.into()))
                        {
                            Ok(text) => (
                                "llm:result",
                                serde_json::json!({
                                    "request_id": request_id,
                                    "result": text,
                                    "_target_user": owner,
                                }),
                            ),
                            Err(e) => (
                                "llm:error",
                                serde_json::json!({
                                    "request_id": request_id,
                                    "error": e,
                                    "_target_user": owner,
                                }),
                            ),
                        };
                        state.broadcast(event, payload);
                    });
                    Ok(serde_json::json!({ "queued": true }))
                }
                // Synchronous fallback for callers that don't supply a request id.
                None => {
                    let result = run_prompt_assistant_headless(
                        &state,
                        &input,
                        &history,
                        &family,
                        mode,
                        length.as_deref(),
                        include_artists,
                        &instruction,
                        &labels,
                        &character_notes,
                        &recipes,
                        &live_prompt,
                        chat,
                        image_data,
                    )
                    .await?;
                    Ok(serde_json::Value::String(result))
                }
            }
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "download_llm_model" => {
            let id = args["id"].as_str().unwrap_or("").to_string();
            let variant = args["variant"].as_str().unwrap_or("").to_string();
            let state_for_progress = state.clone();
            let progress = move |filename: &str, downloaded: u64, total: u64, done: bool| {
                state_for_progress.broadcast(
                    "llm:download_progress",
                    serde_json::json!({
                        "filename": filename,
                        "downloaded": downloaded,
                        "total": total,
                        "done": done,
                    }),
                );
            };
            state
                .prompt_assistant
                .download_model(&state.http_client, &id, &variant, &progress)
                .await
                .map_err(|e| e.to_string())?;
            // Persist selected model id + mark setup done, under the same rule
            // as the desktop command: never a captioner, and not when the
            // download was only to describe images.
            let select = args["select"].as_bool().unwrap_or(true);
            if select
                && crate::prompt_assistant::catalog::entry(&id)
                    .is_some_and(|e| e.purpose != "captioner")
            {
                let mut cfg = state.config.write().await;
                cfg.prompt_assistant_model_id = Some(id.clone());
                cfg.prompt_assistant_setup_done = true;
                let _ = crate::config::save_config(&cfg);
            }
            Ok(serde_json::Value::Null)
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "delete_llm_model" => {
            let id = args["id"].as_str().unwrap_or("").to_string();
            state
                .prompt_assistant
                .delete_model(&id)
                .map_err(|e| e.to_string())?;
            let mut cfg = state.config.write().await;
            if cfg.prompt_assistant_model_id.as_deref() == Some(id.as_str())
                || cfg
                    .prompt_assistant_model_id
                    .as_deref()
                    .is_some_and(|m| !state.prompt_assistant.is_model_installed(m))
            {
                let next = state.prompt_assistant.resolve_assistant_model(None);
                cfg.prompt_assistant_setup_done = next.is_some();
                cfg.prompt_assistant_model_id = next;
                let _ = crate::config::save_config(&cfg);
            }
            Ok(serde_json::Value::Null)
        }
        // --- External LLM provider settings ---
        // Every arm returns the same key-free projection the desktop commands
        // return, so the settings UI is identical in both modes. `connect_llm_oauth`
        // is the exception: only the xAI device grant works here, because the
        // OpenRouter and Portal flows redirect to a loopback port owned by this
        // process, which a browser on another machine cannot reach. Users of those
        // two paste an API key instead.
        #[cfg(any(feature = "desktop", feature = "server"))]
        "get_llm_provider" => {
            let s = crate::prompt_assistant::providers::read_state(&state.config).await;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "set_llm_provider" => {
            let provider = args["provider"].as_str().unwrap_or("").to_string();
            let s = crate::prompt_assistant::providers::select(&state.config, &provider)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "set_llm_api_key" => {
            let api_key = args["apiKey"].as_str().unwrap_or("").to_string();
            // Moderators may set this key, and also the base URL it is sent
            // to, so naming a variable would let them send any of the host's
            // environment to a server they run.
            if crate::key_source::is_env_ref(&api_key) && caller_role != UserRole::Admin {
                return Err(
                    "Only the instance owner can read keys from environment variables.".into(),
                );
            }
            let s = crate::prompt_assistant::providers::store_key(&state.config, &api_key)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "set_llm_model" => {
            let model = args["model"].as_str().unwrap_or("").to_string();
            let s = crate::prompt_assistant::providers::set_model(&state.config, &model)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "set_llm_fallback_models" => {
            let models: Vec<String> = args["models"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|m| m.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let s = crate::prompt_assistant::providers::set_fallback_models(&state.config, &models)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "set_llm_base_url" => {
            let base_url = args["baseUrl"].as_str().unwrap_or("").to_string();
            let s = crate::prompt_assistant::providers::set_base_url(&state.config, &base_url)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "set_llm_xai_client" => {
            let client_id = args["clientId"].as_str().unwrap_or("").to_string();
            let scope = args["scope"].as_str().unwrap_or("").to_string();
            let s = crate::prompt_assistant::providers::set_xai_client(
                &state.config,
                &client_id,
                &scope,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "connect_llm_oauth" => {
            // The device code reaches the caller over SSE, not in this response,
            // which stays open until they approve or the code expires.
            let provider = args["provider"].as_str().unwrap_or("").to_string();
            if provider != "xai-oauth" {
                return Err(
                    "This sign-in only works in the desktop app. Paste an API key instead."
                        .to_string(),
                );
            }
            // Only the caller sees the code: whoever approves it first binds
            // the instance's session to their own xAI account.
            let s = crate::prompt_assistant::providers::connect_xai_session(&state, username)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        // Stops the caller's own request only: the id is checked against the
        // account that started it.
        #[cfg(any(feature = "desktop", feature = "server"))]
        "cancel_llm_request" => {
            let request_id = args["requestId"].as_str().unwrap_or("");
            crate::prompt_assistant::cancel::cancel(request_id, username);
            Ok(serde_json::Value::Null)
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "cancel_llm_oauth" => {
            crate::prompt_assistant::companion::cancel_login();
            Ok(serde_json::Value::Null)
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "list_external_llm_models" => {
            let models = crate::prompt_assistant::providers::list_available_models(
                &state.http_client,
                &state.config,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(models).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "get_llm_presets" => {
            let force_refresh = args["forceRefresh"].as_bool().unwrap_or(false);
            let manifest =
                crate::prompt_assistant::presets::get_manifest(&state.http_client, force_refresh)
                    .await;
            serde_json::to_value(manifest).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "apply_openrouter_preset" => {
            let preset_id = args["presetId"].as_str().unwrap_or("").to_string();
            let s = crate::prompt_assistant::providers::apply_openrouter_preset(
                &state.http_client,
                &state.config,
                &preset_id,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "check_openrouter_key_status" => {
            let status = crate::prompt_assistant::openrouter::fetch_key_status(
                &state.http_client,
                &state.config,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "set_llm_external_enabled" => {
            let enabled = args["enabled"].as_bool().unwrap_or(false);
            let s = crate::prompt_assistant::providers::set_enabled(&state.config, enabled)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "describe_image" => {
            use crate::prompt_assistant::describe;
            let token = args["imageToken"].as_str().unwrap_or("").to_string();
            let frame = state
                .interrogate_frames
                .get(&token)
                .ok_or_else(|| "prompt_assistant.describe_expired".to_string())?;
            let image = frame.encode().await.map_err(|e| e.to_string())?;
            let length = describe::Length::parse(args["length"].as_str());
            let run = {
                let state = state.clone();
                move || async move { describe_image_headless(&state, &[image], length).await }
            };
            match args["requestId"].as_str() {
                // Same SSE hand-off as `call_external_llm`: loading a vision
                // model and reading the image can outlast the proxy's limit.
                Some(request_id) => {
                    let request_id = request_id.to_string();
                    let owner = username.map(|s| s.to_string());
                    let state = state.clone();
                    tokio::spawn(async move {
                        let (event, payload) = match run().await {
                            Ok(text) => (
                                "llm:result",
                                serde_json::json!({
                                    "request_id": request_id,
                                    "result": text,
                                    "_target_user": owner,
                                }),
                            ),
                            Err(e) => (
                                "llm:error",
                                serde_json::json!({
                                    "request_id": request_id,
                                    "error": e,
                                    "_target_user": owner,
                                }),
                            ),
                        };
                        state.broadcast(event, payload);
                    });
                    Ok(serde_json::json!({ "queued": true }))
                }
                None => Ok(serde_json::Value::String(run().await?)),
            }
        }
        #[cfg(any(feature = "desktop", feature = "server"))]
        "call_external_llm" => {
            let system = args["system"].as_str().unwrap_or("").to_string();
            let prompt = args["prompt"].as_str().unwrap_or("").to_string();
            let max_tokens = args["maxTokens"]
                .as_u64()
                .map(|v| v as u32)
                .unwrap_or(1024)
                .clamp(64, 16384);
            // Resolved before the SSE hand-off so a browser client sees the same
            // vision behaviour as the desktop app, including the silent fallback
            // to a text-only turn when the frame cannot be read.
            let images = crate::prompt_assistant::vision::collect_images(
                &state,
                args["imageFilename"].as_str().map(str::to_string),
                args["imageData"].as_array().map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                }),
            )
            .await;
            let history = crate::prompt_assistant::history::history_from_args(&args["history"]);
            let sampling = crate::prompt_assistant::server::Sampling {
                temperature: args["temperature"].as_f64(),
                json: args["json"].as_bool().unwrap_or(false),
            };
            let system_cache_prefix = args["systemCachePrefix"].as_str().map(str::to_string);

            match args["requestId"].as_str() {
                // Same SSE hand-off as enhance/compose: a long rewrite would
                // otherwise outlast the reverse proxy's ~100s limit and come back
                // as a 524 instead of an answer.
                Some(request_id) => {
                    let request_id = request_id.to_string();
                    let owner = username.map(|s| s.to_string());
                    let state = state.clone();
                    tokio::spawn(async move {
                        let (event, payload) = match crate::prompt_assistant::cancel::run(
                            Some(&request_id),
                            owner.as_deref(),
                            crate::prompt_assistant::server::with_sampling(
                                sampling,
                                crate::prompt_assistant::server::with_system_cache_prefix(
                                    system_cache_prefix,
                                    chat_any_headless(
                                        &state,
                                        &system,
                                        &history,
                                        &prompt,
                                        max_tokens,
                                        &images,
                                        crate::prompt_assistant::LocalPick::Assistant,
                                    ),
                                ),
                            ),
                        )
                        .await
                        .unwrap_or_else(|| Err(crate::prompt_assistant::cancel::CANCELLED.into()))
                        {
                            Ok(text) => (
                                "llm:result",
                                serde_json::json!({
                                    "request_id": request_id,
                                    "result": text,
                                    "_target_user": owner,
                                }),
                            ),
                            Err(e) => (
                                "llm:error",
                                serde_json::json!({
                                    "request_id": request_id,
                                    "error": e,
                                    "_target_user": owner,
                                }),
                            ),
                        };
                        state.broadcast(event, payload);
                    });
                    Ok(serde_json::json!({ "queued": true }))
                }
                None => {
                    let text = crate::prompt_assistant::server::with_sampling(
                        sampling,
                        crate::prompt_assistant::server::with_system_cache_prefix(
                            system_cache_prefix,
                            chat_any_headless(
                                &state,
                                &system,
                                &history,
                                &prompt,
                                max_tokens,
                                &images,
                                crate::prompt_assistant::LocalPick::Assistant,
                            ),
                        ),
                    )
                    .await?;
                    Ok(serde_json::Value::String(text))
                }
            }
        }

        // --- File operations ---
        "save_image_file" => {
            let image_bytes: Vec<u8> = serde_json::from_value(args["imageBytes"].clone())
                .map_err(|e| format!("Invalid imageBytes: {}", e))?;
            let path = args["path"].as_str().ok_or("Missing path")?.to_string();
            tokio::fs::write(&path, &image_bytes)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "export_video_animation" => {
            let filename = args["filename"].as_str().ok_or("Missing filename")?;
            let name = std::path::Path::new(filename)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .ok_or("Invalid filename")?;
            if !crate::commands::api::is_listable_gallery_file(&name) {
                return Err("Not a gallery file".into());
            }
            // Browser callers get their own gallery directory, not the root one.
            let dir = user_gallery_dir(username).ok_or("Gallery unavailable")?;
            let result = crate::commands::video_export::run_export(
                #[cfg(feature = "desktop")]
                None,
                &state,
                username,
                &dir.join(&name),
                args["format"].as_str().unwrap_or("avif"),
                args["fps"].as_u64().unwrap_or(24) as u32,
                args["width"].as_u64().unwrap_or(640) as u32,
                args["quality"].as_u64().unwrap_or(63) as u32,
                args["loopCount"].as_u64().unwrap_or(0) as u32,
                args["loopMode"].as_str().unwrap_or("auto"),
                args["crossfadeFrames"].as_u64().unwrap_or(4) as u32,
                args["keepAudio"].as_bool().unwrap_or(false),
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "get_music_capabilities" => {
            let result = commands::music::capabilities(&state)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "get_music_review_capabilities" => Ok(serde_json::json!(
            commands::music_review::capabilities(&state).await
        )),
        "hash_music_review_audio" => commands::music_review::audio_hash(
            args["audioBase64"].as_str().ok_or("Missing audioBase64")?,
        )
        .map(|hash| serde_json::json!(hash))
        .map_err(|e| e.to_string()),
        "transcribe_music_review" => {
            let result = commands::music_review::transcribe(
                &state,
                args["audioBase64"].as_str().ok_or("Missing audioBase64")?,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "get_cover_capabilities" => Ok(commands::music_cover::capabilities(&state, username).await),
        "search_music_reference" => commands::music_reference::search(
            &state,
            args["query"].as_str().ok_or("Missing query")?,
        )
        .await
        .map(|songs| serde_json::json!(songs))
        .map_err(|e| e.to_string()),
        "get_music_reference" => commands::music_reference::context(
            &state,
            args["songId"].as_u64().ok_or("Missing songId")?,
        )
        .await
        .map(|context| serde_json::json!(context))
        .map_err(|e| e.to_string()),
        "get_music_link_capabilities" => Ok(state.media_tools.status()),
        "get_music_audio_style_capabilities" => {
            Ok(commands::music_audio_style::capabilities(&state).await)
        }
        "measure_music_loudness" => commands::music_audio_style::start_measurement(
            state.clone(),
            args["audioBase64"].as_str().ok_or("Missing audioBase64")?,
            username.map(str::to_string),
        )
        .await
        .map(|id| serde_json::json!(id))
        .map_err(|e| e.to_string()),
        "analyze_music_audio_style" => commands::music_audio_style::start(
            state.clone(),
            args["audioBase64"].as_str().ok_or("Missing audioBase64")?,
            serde_json::from_value(args["target"].clone()).map_err(|e| e.to_string())?,
            args["backendId"].as_str().ok_or("Missing backendId")?,
            username.map(str::to_string),
        )
        .await
        .map(|id| serde_json::json!(id))
        .map_err(|e| e.to_string()),
        "get_music_audio_style" => commands::music_audio_style::status(
            &state,
            args["jobId"].as_str().ok_or("Missing jobId")?,
            username,
            args["cancel"].as_bool().unwrap_or(false),
        )
        .await
        .map_err(|e| e.to_string()),
        "prepare_music_link_tools" => {
            crate::media_tools::start(state.clone());
            Ok(state.media_tools.status())
        }
        "import_music_link" => commands::music_link::start(
            state.clone(),
            args["url"].as_str().ok_or("Missing url")?,
            args["query"].as_str().unwrap_or(""),
            username.map(str::to_string),
        )
        .await
        .map(|id| serde_json::json!(id))
        .map_err(|e| e.to_string()),
        "get_music_link_import" => commands::music_link::status(
            &state,
            args["jobId"].as_str().ok_or("Missing jobId")?,
            username,
            args["cancel"].as_bool().unwrap_or(false),
        )
        .await
        .map_err(|e| e.to_string()),
        "transcribe_music_cover" => commands::music_cover::start(
            state.clone(),
            args["audioBase64"].as_str().ok_or("Missing audioBase64")?,
            args["filename"].as_str().ok_or("Missing filename")?,
            username.map(str::to_string),
        )
        .await
        .map(|id| serde_json::json!(id))
        .map_err(|e| e.to_string()),
        "get_cover_transcription" => commands::music_cover::status(
            &state,
            args["jobId"].as_str().ok_or("Missing jobId")?,
            username,
            args["cancel"].as_bool().unwrap_or(false),
        )
        .await
        .map_err(|e| e.to_string()),
        "transcribe_music_native" => {
            let request = serde_json::from_value(args["request"].clone())
                .map_err(|e| format!("Invalid transcription request: {e}"))?;
            commands::music::transcribe_native(&state, request, username.map(str::to_string))
                .await
                .map_err(|e| e.to_string())
        }
        "upload_music_audio" => {
            let audio_base64 = args["audioBase64"]
                .as_str()
                .or_else(|| args["audio_base64"].as_str())
                .ok_or_else(|| "Missing audioBase64".to_string())?;
            let filename = args["filename"]
                .as_str()
                .ok_or_else(|| "Missing filename".to_string())?;
            let worker_id = args["workerId"]
                .as_u64()
                .or_else(|| args["worker_id"].as_u64())
                .and_then(|v| u32::try_from(v).ok());
            commands::music::upload_audio(&state, audio_base64, filename, worker_id)
                .await
                .map_err(|e| e.to_string())
        }
        "generate_music" => {
            let params = serde_json::from_value(args["params"].clone())
                .map_err(|e| format!("Invalid music params: {e}"))?;
            commands::music::submit(&state, params, username.map(str::to_string))
                .await
                .map_err(|e| e.to_string())
        }
        "get_music_status" | "load_music_audio" => {
            let prompt_id = args["promptId"].as_str().ok_or("Missing promptId")?;
            let worker_id = args["workerId"]
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .ok_or("Invalid workerId")?;
            ensure_prompt_owned(&state, prompt_id, username)?;
            if command == "get_music_status" {
                commands::music::status(&state, prompt_id, worker_id)
                    .await
                    .map_err(|e| e.to_string())
            } else {
                commands::music::audio(&state, prompt_id, worker_id)
                    .await
                    .map(|audio| serde_json::json!(audio))
                    .map_err(|e| e.to_string())
            }
        }
        "get_splat_capabilities" => {
            let result = commands::splat::capabilities(&state)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "generate_splat" => {
            let params = serde_json::from_value(args["params"].clone())
                .map_err(|e| format!("Invalid 3D params: {e}"))?;
            let image = args["imageBase64"].as_str().ok_or("Missing imageBase64")?;
            commands::splat::submit(&state, params, image, username.map(str::to_string))
                .await
                .map_err(|e| e.to_string())
        }
        "get_splat_status" | "load_splat_ply" => {
            let prompt_id = args["promptId"].as_str().ok_or("Missing promptId")?;
            let worker_id = args["workerId"]
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .ok_or("Invalid workerId")?;
            ensure_prompt_owned(&state, prompt_id, username)?;
            if command == "get_splat_status" {
                commands::splat::status(&state, prompt_id, worker_id)
                    .await
                    .map_err(|e| e.to_string())
            } else {
                commands::splat::ply(&state, prompt_id, worker_id)
                    .await
                    .map(|ply| serde_json::json!(ply))
                    .map_err(|e| e.to_string())
            }
        }
        "get_mesh_capabilities" => {
            let result = commands::mesh3d::capabilities(&state)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "generate_mesh" => {
            let params = serde_json::from_value(args["params"].clone())
                .map_err(|e| format!("Invalid 3D params: {e}"))?;
            let image = args["imageBase64"].as_str().ok_or("Missing imageBase64")?;
            commands::mesh3d::submit(&state, params, image, username.map(str::to_string))
                .await
                .map_err(|e| e.to_string())
        }
        "get_mesh_status" | "load_mesh_glb" => {
            let prompt_id = args["promptId"].as_str().ok_or("Missing promptId")?;
            let worker_id = args["workerId"]
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .ok_or("Invalid workerId")?;
            ensure_prompt_owned(&state, prompt_id, username)?;
            if command == "get_mesh_status" {
                commands::mesh3d::status(&state, prompt_id, worker_id)
                    .await
                    .map_err(|e| e.to_string())
            } else {
                commands::mesh3d::glb(&state, prompt_id, worker_id)
                    .await
                    .map(|glb| serde_json::json!(glb))
                    .map_err(|e| e.to_string())
            }
        }
        "list_wildcards" => {
            let listing = tokio::task::spawn_blocking(commands::wildcards::list)
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
            serde_json::to_value(listing).map_err(|e| e.to_string())
        }
        "save_wildcard" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or("Missing path")?;
            let content = args
                .get("content")
                .and_then(|v| v.as_str())
                .ok_or("Missing content")?;
            commands::wildcards::save(path, content).map_err(|e| e.to_string())?;
            Ok(serde_json::Value::Null)
        }
        "delete_wildcard" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or("Missing path")?;
            commands::wildcards::delete(path).map_err(|e| e.to_string())?;
            Ok(serde_json::Value::Null)
        }
        "get_h3_upscaler_status" => Ok(commands::video_drafts::upscaler_status(&state).await),
        "install_h3_upscaler" => commands::video_drafts::install_upscaler(&state)
            .await
            .map_err(|e| e.to_string()),
        "retake_video_draft" => {
            let filename = args["filename"].as_str().ok_or("Missing filename")?;
            let dir = user_gallery_dir(username).ok_or("Gallery unavailable")?;
            let frame = |key: &str| -> Result<u32, String> {
                u32::try_from(args[key].as_u64().ok_or(format!("Missing {key}"))?)
                    .map_err(|_| format!("Invalid {key}"))
            };
            commands::video_drafts::retake_draft(
                &state,
                &dir,
                filename,
                frame("startFrame")?,
                frame("endFrame")?,
                frame("steps")?,
                username.map(str::to_string),
            )
            .await
            .map_err(|e| e.to_string())
        }
        "get_video_draft_status" | "delete_video_draft" | "refine_video_draft" => {
            let filename = args["filename"].as_str().ok_or("Missing filename")?;
            let dir = user_gallery_dir(username).ok_or("Gallery unavailable")?;
            match command {
                "get_video_draft_status" => {
                    commands::video_drafts::draft_status(&state, &dir, filename).await
                }
                "delete_video_draft" => {
                    commands::video_drafts::delete_draft(&state, &dir, filename).await
                }
                _ => {
                    commands::video_drafts::refine_draft(
                        &state,
                        &dir,
                        filename,
                        u32::try_from(args["steps"].as_u64().ok_or("Missing steps")?)
                            .map_err(|_| "Invalid steps")?,
                        args["sigma"].as_f64().ok_or("Missing strength")?,
                        username.map(str::to_string),
                    )
                    .await
                }
            }
            .map_err(|e| e.to_string())
        }
        "interpolate_video" => {
            let filename = args["filename"].as_str().ok_or("Missing filename")?;
            let dir = user_gallery_dir(username).ok_or("Gallery unavailable")?;
            let source = crate::commands::video_interpolate::resolve_gallery_video(&dir, filename)
                .map_err(|e| e.to_string())?;
            let settings = crate::templates::rife::RifeSettings::sanitized(
                args["multiplier"].as_u64().unwrap_or(2) as u32,
                args["scaleFactor"].as_f64().unwrap_or(1.0),
                args["fastMode"].as_bool().unwrap_or(true),
                args["ensemble"].as_bool().unwrap_or(true),
            )
            .with_engine(crate::templates::rife::InterpEngine::parse(
                args["engine"].as_str().unwrap_or("rife"),
            ));
            let prompt_id = crate::commands::video_interpolate::submit_interpolation(
                &state,
                &source,
                settings,
                username.map(|u| u.to_string()),
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(serde_json::json!({ "prompt_id": prompt_id }))
        }
        "extract_video_frame" => {
            let filename = args["filename"].as_str().ok_or("Missing filename")?;
            let position = args["position"].as_str().ok_or("Missing position")?;
            let dir = user_gallery_dir(username).ok_or("Gallery unavailable")?;
            let result = crate::commands::video_export::extract_video_frame_inner(
                &state, username, &dir, filename, position,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "concat_gallery_videos" => {
            let filenames: Vec<String> = serde_json::from_value(args["filenames"].clone())
                .map_err(|e| format!("Invalid filenames: {}", e))?;
            let dir = user_gallery_dir(username).ok_or("Gallery unavailable")?;
            let result = crate::commands::video_export::concat_gallery_videos_inner(
                #[cfg(feature = "desktop")]
                None,
                &state,
                username,
                &dir,
                filenames,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "deflicker_video" => {
            let filename = args["filename"].as_str().ok_or("Missing filename")?;
            let dir = user_gallery_dir(username).ok_or("Gallery unavailable")?;
            let source = crate::commands::video_interpolate::resolve_gallery_video(&dir, filename)
                .map_err(|e| e.to_string())?;
            let settings = crate::templates::video_deflicker::DeflickerSettings::sanitized(
                args["strength"].as_f64().unwrap_or(1.0),
                args["direction"].as_str().unwrap_or("bidirectional"),
                args["threshold"].as_f64().unwrap_or(0.1),
            );
            let optical_flow_model = args["opticalFlowModel"].as_str();
            let prompt_id = crate::commands::video_deflicker::submit_deflicker(
                &state,
                &source,
                optical_flow_model,
                settings,
                username.map(|u| u.to_string()),
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(serde_json::json!({ "prompt_id": prompt_id }))
        }
        "sam3_segment_image" => {
            let image_base64 = args["imageBase64"]
                .as_str()
                .ok_or("Missing imageBase64")?
                .to_string();
            let positive_points = serde_json::from_value(
                args.get("positivePoints")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([])),
            )
            .map_err(|e| format!("Invalid positivePoints: {e}"))?;
            let negative_points = serde_json::from_value(
                args.get("negativePoints")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([])),
            )
            .map_err(|e| format!("Invalid negativePoints: {e}"))?;
            let text_prompt = args
                .get("textPrompt")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let threshold = args.get("threshold").and_then(|v| v.as_f64());
            let model_name = args
                .get("modelName")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .and_then(|id| u32::try_from(id).ok());
            let result = crate::commands::sam3::segment_image(
                &state,
                image_base64,
                positive_points,
                negative_points,
                text_prompt,
                threshold,
                model_name,
                worker_id,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "get_bg_removal_status" => {
            let result = commands::bg_removal::status(&state)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "remove_background_image" => {
            let gallery_filename = args
                .get("galleryFilename")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let input_base64 = args
                .get("inputBase64")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let model = args
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let resolution = args
                .get("resolution")
                .and_then(|v| v.as_u64())
                .and_then(|n| u32::try_from(n).ok());
            let save_to_gallery = args
                .get("saveToGallery")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let result = commands::bg_removal::remove_background(
                &state,
                gallery_filename,
                input_base64,
                model,
                resolution,
                save_to_gallery,
                username,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "probe_video_export" => {
            let cap = crate::commands::video_export::probe_export_inner(&state).await;
            serde_json::to_value(cap).map_err(|e| e.to_string())
        }
        "save_video_to_gallery_manual" => {
            let video_path = args["videoPath"]
                .as_str()
                .ok_or("Missing videoPath")?
                .to_string();
            let prompt_id = args["promptId"].as_str().unwrap_or("").to_string();
            let fps = args["fps"].as_f64().unwrap_or(0.0);
            let frame_count = args["frameCount"].as_u64().unwrap_or(0);
            let width = args["width"].as_u64().unwrap_or(0) as u32;
            let height = args["height"].as_u64().unwrap_or(0) as u32;
            let roots = crate::commands::api::manual_save_video_roots(&*state.config.read().await);
            let filename = crate::commands::api::save_video_to_gallery_manual_inner(
                username,
                &roots,
                video_path,
                prompt_id,
                fps,
                frame_count,
                width,
                height,
            )
            .await
            .map_err(|e| e.to_string())?;
            serde_json::to_value(filename).map_err(|e| e.to_string())
        }
        "copy_file_to_clipboard" => {
            // The server's clipboard is not the browser user's clipboard.
            // The frontend uses Download in browser mode and never calls this;
            // refusing loudly beats silently copying onto the operator's machine.
            Err("Clipboard copy is not available in browser mode".to_string())
        }
        "save_text_file" => {
            let content = args["content"]
                .as_str()
                .ok_or("Missing content")?
                .to_string();
            let path = args["path"].as_str().ok_or("Missing path")?.to_string();
            tokio::fs::write(&path, content)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "upload_image" => {
            let image_path = args["imagePath"]
                .as_str()
                .ok_or("Missing imagePath")?
                .to_string();
            let allow_local_fallback = args["allowLocalFallback"].as_bool().unwrap_or(false);
            let worker_id = args
                .get("workerId")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let result = state
                .upload_image_file_with_fallback_for_worker(
                    &image_path,
                    allow_local_fallback,
                    worker_id,
                )
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "open_directory" => {
            // Opening a file explorer is only meaningful when the caller shares the
            // server's desktop. For a remote client this would pop a window on the
            // operator's screen, so we no-op rather than spawn a GUI the caller
            // can't see, and touch no host path on its behalf.
            let path = args["path"].as_str().ok_or("Missing path")?.to_string();
            if !caller_is_local {
                return Ok(serde_json::json!(null));
            }
            std::fs::create_dir_all(&path).ok();
            #[cfg(target_os = "windows")]
            {
                let _ = tokio::process::Command::new("explorer.exe")
                    .arg(&path)
                    .spawn();
            }
            #[cfg(target_os = "macos")]
            {
                let _ = tokio::process::Command::new("open").arg(&path).spawn();
            }
            #[cfg(target_os = "linux")]
            {
                let _ = tokio::process::Command::new("xdg-open").arg(&path).spawn();
            }
            Ok(serde_json::json!(null))
        }
        "read_temp_image" => {
            let filename = args["filename"]
                .as_str()
                .ok_or("Missing filename")?
                .to_string();
            let bytes = crate::temp_images::load(&filename)
                .ok_or_else(|| format!("Temp image not found: {}", filename))?;
            Ok(serde_json::json!(bytes))
        }
        "move_installation" => {
            // Relocating the on-disk installation depends on the desktop app's
            // data-dir resolution and a running file picker; it is a desktop-only
            // maintenance action with no meaningful browser-mode equivalent.
            Err("Moving the installation is only available in the desktop app.".to_string())
        }

        // --- Clipboard ---
        // The clipboard physically belongs to the machine running the server, not
        // the remote LAN client. Restrict every clipboard command to local callers
        // so a LAN user can neither write to nor read the operator's clipboard.
        "copy_image_to_clipboard" | "copy_bytes_to_clipboard" | "read_clipboard_image"
            if !caller_is_local =>
        {
            Err("Clipboard access is only available on the local machine.".to_string())
        }
        "copy_image_to_clipboard" => {
            let file_path = args["filePath"]
                .as_str()
                .ok_or("Missing filePath")?
                .to_string();
            let path = std::path::Path::new(&file_path);
            if !path.exists() {
                return Err(format!("File not found: {}", file_path));
            }
            let bytes = std::fs::read(path).map_err(|e| format!("Read failed: {}", e))?;
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            let mime = crate::commands::api::infer_image_mime_pub(&bytes, ext.as_deref());
            crate::commands::api::native_clipboard_write_pub(&bytes, mime)
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "copy_bytes_to_clipboard" => {
            let bytes: Vec<u8> = serde_json::from_value(args["bytes"].clone())
                .map_err(|e| format!("Invalid bytes: {}", e))?;
            let ext = args["ext"].as_str().ok_or("Missing ext")?.to_string();
            let mime = crate::commands::api::infer_image_mime_pub(&bytes, Some(&ext));
            crate::commands::api::native_clipboard_write_pub(&bytes, mime)
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!(null))
        }
        "read_clipboard_image" => {
            let bytes =
                crate::commands::api::native_clipboard_read_pub().map_err(|e| e.to_string())?;
            let encoded: Vec<serde_json::Value> =
                bytes.iter().map(|b| serde_json::json!(*b)).collect();
            Ok(serde_json::Value::Array(encoded))
        }

        "civitai_bulk_scan" => {
            let force = args["force"].as_bool().unwrap_or(false);
            let state_for_emit = state.clone();
            let state_for_scan = state.clone();
            // Spawn in the background -- the scan can take many minutes.
            // Progress is delivered via comfyui:civitai_scan SSE events.
            tokio::spawn(async move {
                let emit = move |payload: serde_json::Value| {
                    state_for_emit.broadcast("comfyui:civitai_scan", payload);
                };
                crate::commands::api::civitai_bulk_scan_core(&state_for_scan, force, emit).await;
            });
            Ok(serde_json::json!(null))
        }

        "civitai_bulk_scan_cancel" => {
            state
                .civitai_scan_cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(serde_json::json!(null))
        }

        // For commands not yet mapped, return an error
        _ => Err(format!(
            "Command '{}' not implemented in browser mode",
            command
        )),
    }
}

// ---------------------------------------------------------------------------
// Interrogation helper (headless — no AppHandle)
// ---------------------------------------------------------------------------

#[cfg(any(feature = "desktop", feature = "server"))]
fn resolve_webserver_image_bytes(
    args: &serde_json::Value,
    caller_is_local: bool,
    username: Option<&str>,
) -> Result<Vec<u8>, String> {
    let image_b64 = args["imageBase64"].as_str();
    let gallery_filename = args["galleryFilename"].as_str();
    let file_path = args["filePath"].as_str();
    let count =
        image_b64.is_some() as u8 + gallery_filename.is_some() as u8 + file_path.is_some() as u8;
    if count != 1 {
        return Err(
            "Provide exactly one image source (imageBase64, galleryFilename, or filePath).".into(),
        );
    }
    if let Some(b64) = image_b64 {
        use base64::Engine;
        return base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("Invalid base64: {}", e));
    }
    if let Some(filename) = gallery_filename {
        if !is_single_safe_filename(filename) {
            return Err("Invalid filename".to_string());
        }
        let dir = user_gallery_dir(username).ok_or("Cannot find gallery directory")?;
        return std::fs::read(dir.join(filename)).map_err(|e| e.to_string());
    }
    if !caller_is_local {
        return Err("Reading arbitrary file paths is not available in browser mode.".to_string());
    }
    let path = file_path.unwrap_or_default();
    std::fs::read(path).map_err(|e| format!("Failed to read image: {}", e))
}

#[cfg(any(feature = "desktop", feature = "server"))]
async fn ensure_model_and_runtime_headless(
    state: &Arc<AppState>,
    model_id: &str,
    model_dir: &std::path::Path,
    is_custom: bool,
    needs_kaloscope: bool,
) -> Result<(), String> {
    let root_dir = { state.interrogator.read().await.root_dir() };
    let needs_ort = needs_kaloscope
        || is_custom
        || crate::interrogator::find_model(model_id)
            .map(|m| !m.family.is_python())
            .unwrap_or(true);

    if !is_custom {
        if model_id == crate::kaloscope::MODEL_ID {
            if !crate::kaloscope::is_downloaded_at(&root_dir) {
                crate::kaloscope::ensure_downloaded_headless_at(&state.http_client, &root_dir)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        } else if !crate::interrogator::is_model_id_downloaded_at(model_id, model_dir) {
            crate::interrogator::ensure_model_downloaded_headless_at(
                &state.http_client,
                model_dir,
                model_id,
            )
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    if needs_ort && !crate::interrogator::is_ort_library_present_at(&root_dir) {
        crate::interrogator::ensure_ort_library_headless_at(&state.http_client, &root_dir)
            .await
            .map_err(|e| e.to_string())?;
    }
    if needs_kaloscope && !crate::kaloscope::is_downloaded_at(&root_dir) {
        crate::kaloscope::ensure_downloaded_headless_at(&state.http_client, &root_dir)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Run interrogation without AppHandle (browser mode and extension bridge).
/// Emits progress via the broadcast channel instead of Tauri events.
#[cfg(any(feature = "desktop", feature = "server"))]
pub(crate) async fn run_interrogation_headless_ex(
    state: &Arc<AppState>,
    image_bytes: Arc<Vec<u8>>,
    detect_artists_override: Option<bool>,
) -> Result<crate::interrogator::InterrogationResult, String> {
    let (
        model_id,
        venv_path,
        custom_models,
        general_threshold,
        character_threshold,
        artist_threshold,
    ) = {
        let config = state.config.read().await;
        let detect_artists = detect_artists_override.unwrap_or(config.interrogator_detect_artists);
        (
            config.interrogator_model.clone(),
            config.venv_path.clone(),
            config.interrogator_custom_models.clone(),
            config.interrogator_general_threshold,
            config.interrogator_character_threshold,
            detect_artists.then_some(config.interrogator_artist_threshold),
        )
    };

    let root_dir = { state.interrogator.read().await.root_dir() };
    let model_dir = crate::interrogator::resolve_model_dir(&model_id, &root_dir, &custom_models)
        .map_err(|e| e.to_string())?;
    let is_custom = custom_models.iter().any(|m| m.id == model_id);

    ensure_model_and_runtime_headless(
        state,
        &model_id,
        &model_dir,
        is_custom,
        artist_threshold.is_some(),
    )
    .await?;

    let state2 = Arc::clone(state);
    let thresholds = crate::interrogator::CategoryThresholds {
        general: general_threshold,
        character: character_threshold,
        copyright: 0.5,
        artist: 0.5,
        meta: general_threshold,
        rating: 0.0,
    };
    tokio::task::spawn_blocking(move || {
        let needs_load = {
            let mut guard = state2.interrogator.blocking_write();
            guard.set_model(&model_id, model_dir.clone());
            guard.needs_load(artist_threshold.is_some())
        };
        if needs_load {
            let _ = state2.event_tx.send(crate::state::BroadcastEvent {
                event: "interrogator:stage".to_string(),
                payload: serde_json::json!("loading_model"),
            });
        }
        let _ = state2.event_tx.send(crate::state::BroadcastEvent {
            event: "interrogator:stage".to_string(),
            payload: serde_json::json!("running_inference"),
        });
        crate::interrogator_ops::run_hybrid_interrogation_blocking(
            &state2,
            &venv_path,
            &model_id,
            model_dir,
            &image_bytes,
            thresholds,
            artist_threshold,
            crate::kaloscope::MAX_ARTISTS,
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Inference task failed: {}", e))?
}

/// Run interrogation without AppHandle using configured artist-detection preference.
#[cfg(any(feature = "desktop", feature = "server"))]
async fn run_interrogation_headless(
    state: &Arc<AppState>,
    image_bytes: Arc<Vec<u8>>,
) -> Result<crate::interrogator::InterrogationResult, String> {
    run_interrogation_headless_ex(state, image_bytes, None).await
}

/// Browser-mode twin of the desktop `chat_any`: route one system+user turn to
/// the configured external provider, else to the bundled local llama-server.
///
/// Stage updates go out over SSE instead of a Tauri emit, and there is no
/// download-progress callback because the browser model-download path has its
/// own dispatch arm.
///
/// `images` only reach the external path; the bundled llama-server runs
/// text-only models and answers from the prompt alone.
#[cfg(any(feature = "desktop", feature = "server"))]
pub async fn chat_any_headless(
    state: &Arc<AppState>,
    system: &str,
    history: &[crate::prompt_assistant::history::ChatMessage],
    user: &str,
    max_tokens: u32,
    images: &[crate::prompt_assistant::vision::VisionImage],
    pick: crate::prompt_assistant::LocalPick,
) -> Result<String, String> {
    let history = crate::prompt_assistant::history::sanitize(history);

    // Same reason as the desktop path: an OAuth provider parks its access token
    // in the API-key field, so it has to be renewed before the read below
    // copies it out.
    crate::prompt_assistant::providers::ensure_fresh_token(&state.http_client, &state.config).await;

    let (
        model_id,
        idle_secs,
        ext_enabled,
        provider,
        ext_base,
        ext_key,
        ext_models,
        fallback_local,
        reasoning_effort,
    ) = {
        let cfg = state.config.read().await;
        (
            cfg.prompt_assistant_model_id.clone(),
            cfg.prompt_assistant_idle_timeout_secs,
            cfg.llm_external_enabled,
            cfg.llm_provider.clone(),
            cfg.llm_external_base_url.clone(),
            cfg.llm_api_key(),
            crate::prompt_assistant::server::model_chain(
                &cfg.llm_external_model,
                &cfg.llm_fallback_models,
            ),
            cfg.llm_fallback_local,
            cfg.llm_reasoning_effort.clone(),
        )
    };

    let resolved_model_id = if ext_enabled {
        crate::prompt_assistant::local_llm::wake_local_server(&state.http_client, &ext_base).await;
        state.broadcast("llm:stage", serde_json::json!("generating"));
        let answer = crate::prompt_assistant::server::chat_provider_chain(
            &state.http_client,
            &provider,
            &ext_base,
            &ext_key,
            &ext_models,
            system,
            &history,
            user,
            max_tokens,
            images,
            &reasoning_effort,
        )
        .await;
        // Same stand-in as the desktop path: down or busy, and the owner asked
        // for the bundled model, so carry on to the local path below.
        match answer {
            Err(e) if fallback_local && e.is_llm_unavailable() => {
                let Some(local) = state.prompt_assistant.stand_in(model_id.as_deref(), pick) else {
                    return Err(e.to_string());
                };
                log::warn!("[prompt-assistant] external LLM unavailable ({e}); answering with local model {local}");
                local
            }
            other => return other.map_err(|e| e.to_string()),
        }
    } else if pick == crate::prompt_assistant::LocalPick::Vision {
        state
            .prompt_assistant
            .vision_model(model_id.as_deref())
            .ok_or_else(|| "prompt_assistant.no_vision_model".to_string())?
    } else {
        // Fall back to whatever model is already on disk when config.json carries no
        // explicit selection or names a deleted model. This is also the only path that
        // works on read-only-config deployments (e.g. a Kubernetes ConfigMap mounted
        // at config.json), where the UI's model pick can never be persisted back.
        state
            .prompt_assistant
            .resolve_assistant_model(model_id.as_deref())
            .ok_or_else(|| "prompt_assistant.no_model".to_string())?
    };

    run_local_chat_headless(
        state,
        &resolved_model_id,
        idle_secs,
        system,
        &history,
        user,
        max_tokens,
        images,
    )
    .await
}

#[cfg(any(feature = "desktop", feature = "server"))]
#[allow(clippy::too_many_arguments)]
async fn run_local_chat_headless(
    state: &Arc<AppState>,
    model_id: &str,
    idle_secs: u64,
    system: &str,
    history: &[crate::prompt_assistant::history::ChatMessage],
    user: &str,
    max_tokens: u32,
    images: &[crate::prompt_assistant::vision::VisionImage],
) -> Result<String, String> {
    use crate::prompt_assistant::hardware;
    let hw = tokio::task::spawn_blocking(hardware::detect)
        .await
        .map_err(|e| e.to_string())?;
    // Reclaim VRAM from idle ComfyUI workers so the LLM can load on the GPU.
    // Without this, a compose/enhance right after a generation falls back to CPU
    // (ComfyUI's model is still resident), and a 7B model on CPU overruns
    // Cloudflare's 100s proxy timeout with a 524 on the hosted deployment.
    state.free_comfyui_vram_for_llm().await;
    state.broadcast("llm:stage", serde_json::json!("loading_model"));
    let noop = |_: &str, _: u64, _: u64, _: bool| {};
    let port = state
        .prompt_assistant
        .ensure_running(
            &state.http_client,
            model_id,
            hw.total_vram_mb,
            idle_secs,
            &noop,
        )
        .await
        .map_err(|e| e.to_string())?;
    state.broadcast("llm:stage", serde_json::json!("generating"));
    let images = crate::prompt_assistant::images_for(model_id, images);
    state
        .prompt_assistant
        .server
        .chat(
            &state.http_client,
            port,
            system,
            history,
            user,
            max_tokens,
            images,
        )
        .await
        .map_err(|e| e.to_string())
}

/// Browser-mode twin of `describe_image_inline`: route `Describe image` to an
/// installed bundled vision model (preferring JoyCaption) when the external
/// provider is disabled or its active model is text-only.
#[cfg(any(feature = "desktop", feature = "server"))]
async fn describe_image_headless(
    state: &Arc<AppState>,
    images: &[crate::prompt_assistant::vision::VisionImage],
    length: crate::prompt_assistant::describe::Length,
) -> Result<String, String> {
    use crate::prompt_assistant::{describe, vision};
    crate::prompt_assistant::providers::ensure_fresh_token(&state.http_client, &state.config).await;

    let (
        model_id,
        idle_secs,
        ext_enabled,
        provider,
        ext_base,
        ext_key,
        ext_models,
        fallback_local,
        reasoning_effort,
    ) = {
        let cfg = state.config.read().await;
        (
            cfg.prompt_assistant_model_id.clone(),
            cfg.prompt_assistant_idle_timeout_secs,
            cfg.llm_external_enabled,
            cfg.llm_provider.clone(),
            cfg.llm_external_base_url.clone(),
            cfg.llm_api_key(),
            crate::prompt_assistant::server::model_chain(
                &cfg.llm_external_model,
                &cfg.llm_fallback_models,
            ),
            cfg.llm_fallback_local,
            cfg.llm_reasoning_effort.clone(),
        )
    };

    let local_vision = state.prompt_assistant.vision_model(model_id.as_deref());
    let vision_support = if ext_enabled {
        vision::probe_external_vision_support(
            &state.http_client,
            &provider,
            &ext_base,
            &ext_models[0],
        )
        .await
    } else {
        vision::VisionSupport::Unknown
    };

    let route = describe::plan_route(ext_enabled, vision_support, local_vision)
        .map_err(|e| e.to_string())?;
    let raw = match route {
        describe::DescribeRoute::Local(local_model) => {
            if ext_enabled {
                log::info!(
                    "[prompt-assistant] external model is text-only; describing image with local model {local_model}"
                );
            }
            run_local_chat_headless(
                state,
                &local_model,
                idle_secs,
                describe::SYSTEM,
                &[],
                describe::instruction(length),
                length.max_tokens(),
                images,
            )
            .await?
        }
        describe::DescribeRoute::External {
            fallback_local_vision,
        } => {
            crate::prompt_assistant::local_llm::wake_local_server(&state.http_client, &ext_base)
                .await;
            state.broadcast("llm:stage", serde_json::json!("generating"));
            let answer = crate::prompt_assistant::server::chat_provider_chain(
                &state.http_client,
                &provider,
                &ext_base,
                &ext_key,
                &ext_models,
                describe::SYSTEM,
                &[],
                describe::instruction(length),
                length.max_tokens(),
                images,
                &reasoning_effort,
            )
            .await;
            match answer {
                Ok(text) if !describe::saw_no_image(&text) => text,
                Ok(_) => {
                    vision::record_external_vision(
                        &ext_base,
                        &ext_models[0],
                        vision::VisionSupport::Unsupported,
                    );
                    if let Some(local_model) = fallback_local_vision {
                        log::info!(
                            "[prompt-assistant] external model reported NO_IMAGE; falling back to local model {local_model}"
                        );
                        run_local_chat_headless(
                            state,
                            &local_model,
                            idle_secs,
                            describe::SYSTEM,
                            &[],
                            describe::instruction(length),
                            length.max_tokens(),
                            images,
                        )
                        .await?
                    } else {
                        return Err("prompt_assistant.provider_no_vision".to_string());
                    }
                }
                Err(e) if vision::is_vision_rejection(&e) => {
                    vision::record_external_vision(
                        &ext_base,
                        &ext_models[0],
                        vision::VisionSupport::Unsupported,
                    );
                    if let Some(local_model) = fallback_local_vision {
                        log::info!(
                            "[prompt-assistant] external model rejected image ({e}); falling back to local model {local_model}"
                        );
                        run_local_chat_headless(
                            state,
                            &local_model,
                            idle_secs,
                            describe::SYSTEM,
                            &[],
                            describe::instruction(length),
                            length.max_tokens(),
                            images,
                        )
                        .await?
                    } else {
                        return Err("prompt_assistant.provider_no_vision".to_string());
                    }
                }
                Err(e) if fallback_local && e.is_llm_unavailable() => {
                    if let Some(local_model) = fallback_local_vision {
                        log::warn!(
                            "[prompt-assistant] external LLM unavailable ({e}); describing with local model {local_model}"
                        );
                        run_local_chat_headless(
                            state,
                            &local_model,
                            idle_secs,
                            describe::SYSTEM,
                            &[],
                            describe::instruction(length),
                            length.max_tokens(),
                            images,
                        )
                        .await?
                    } else {
                        return Err(e.to_string());
                    }
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    };

    if describe::saw_no_image(&raw) {
        return Err("prompt_assistant.provider_no_vision".to_string());
    }
    Ok(describe::clean(&raw))
}

#[cfg(any(feature = "desktop", feature = "server"))]
// One argument per field of the request the route parsed; bundling them would
// only move the same list into a struct used in one place.
#[allow(clippy::too_many_arguments)]
pub async fn run_prompt_assistant_headless(
    state: &Arc<AppState>,
    input: &str,
    history: &[crate::prompt_assistant::history::ChatMessage],
    family: &str,
    mode: crate::prompt_assistant::grounding::GenMode,
    length: Option<&str>,
    include_artists: bool,
    instruction: &str,
    reference_labels: &[String],
    character_notes: &str,
    recipes: &str,
    live_prompt: &str,
    chat: bool,
    image_data: Option<Vec<String>>,
) -> Result<String, String> {
    use crate::prompt_assistant::grounding;
    // No active-generation guard here: `prompt_queue` is shared across every user
    // of a server/browser-mode instance, so blocking on it meant one person
    // generating locked Enhance/Compose for everyone. Contention is instead handled
    // by the free-VRAM check in `ensure_running`, which loads the LLM on CPU when a
    // GPU is already busy with ComfyUI's model rather than evicting it.
    //
    // Resolve the model purpose (drives tag-only grounding) the same way the
    // desktop path does: an external endpoint is a general-purpose chat model, so
    // it needs no local catalog entry and no installed model.
    let (model_id, ext_enabled) = {
        let cfg = state.config.read().await;
        (
            cfg.prompt_assistant_model_id.clone(),
            cfg.llm_external_enabled,
        )
    };
    // Images go to an external provider or a bundled model that can see them.
    let resolved_model_id = if ext_enabled {
        model_id
    } else {
        state
            .prompt_assistant
            .resolve_assistant_model(model_id.as_deref())
    };
    let sees_images = ext_enabled
        || resolved_model_id
            .as_deref()
            .and_then(crate::prompt_assistant::catalog::entry)
            .is_some_and(|e| e.has_vision());
    // A purpose-built tag upsampler is always tag-only regardless of family.
    let purpose = if ext_enabled {
        "natural_language".to_string()
    } else {
        resolved_model_id
            .as_deref()
            .and_then(crate::prompt_assistant::catalog::entry)
            .map(|e| e.purpose)
            .unwrap_or_else(|| "natural_language".to_string())
    };
    // Same mode, image and turn handling as the desktop `run_generation`.
    let instruction = instruction.trim();
    let mode = if mode == grounding::GenMode::Enhance && !instruction.is_empty() {
        grounding::GenMode::Edit
    } else {
        mode
    };
    let images = if sees_images {
        crate::prompt_assistant::vision::collect_images(state, None, image_data).await
    } else {
        Vec::new()
    };
    let labels: Vec<String> = (0..images.len())
        .map(|i| reference_labels.get(i).cloned().unwrap_or_default())
        .collect();
    let style = grounding::prompt_style(&purpose, family);
    let candidates = grounding::candidates_for(style, &format!("{input} {instruction}"));
    let notes = if purpose == "natural_language" {
        let budget = grounding::character_notes_budget(ext_enabled, resolved_model_id.as_deref());
        grounding::character_notes_with_limit(character_notes, budget)
    } else {
        String::new()
    };
    let live_block = grounding::live_prompt_block(live_prompt, mode, chat, &purpose);
    let has_live = !live_block.is_empty();
    let system = grounding::system_prompt(style, mode, &candidates, include_artists)
        + &grounding::reference_rules(images.len())
        + &notes
        + &grounding::recipes_block(recipes)
        + &live_block
        + grounding::chat_rules(chat, &purpose);
    let history = crate::prompt_assistant::history::sanitize(
        crate::prompt_assistant::history::for_purpose(&purpose, history),
    );
    let is_chat_nl = chat && purpose == "natural_language";
    // Mirror the desktop token budget so browser Enhance honors the user's
    // length pick instead of always generating at the medium default.
    let max_tokens = grounding::max_tokens_for_turn(mode, length, is_chat_nl, !history.is_empty())
        + grounding::chat_reply_tokens(chat);
    let user = grounding::user_turn(mode, input, instruction, &labels);
    let system = if is_chat_nl {
        crate::prompt_assistant::history::with_chat_session_clause(
            &system,
            &history,
            mode == grounding::GenMode::Edit,
            has_live,
        )
    } else {
        crate::prompt_assistant::history::with_session_clause(&system, &history)
    };
    let raw = chat_any_headless(
        state,
        &system,
        &history,
        &user,
        max_tokens,
        &images,
        crate::prompt_assistant::LocalPick::Assistant,
    )
    .await?;
    // Enhance is additive: keep every user tag and don't let the model swap a
    // pinned attribute. No-op for Compose and for prose families. The desktop path
    // runs this too; omitting it here made browser Enhance silently drop user tags.
    // Memory facts and the chat's `<reply>` block are split off around it.
    Ok(grounding::finish_answer(
        input,
        raw,
        mode,
        style,
        !notes.is_empty(),
        chat && purpose == "natural_language",
    ))
}

// ---------------------------------------------------------------------------
// Auth endpoints
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct AuthRequest {
    username: String,
    password: String,
}

/// Run an `AuthState` call that hashes or verifies a password (Argon2) on a
/// blocking thread, so a burst of logins cannot stall the async workers that
/// serve every other request.
async fn run_auth_blocking<T, F>(auth: &Arc<AuthState>, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&AuthState) -> Result<T, String> + Send + 'static,
{
    let auth = Arc::clone(auth);
    tokio::task::spawn_blocking(move || f(&auth))
        .await
        .unwrap_or_else(|e| Err(format!("Authentication task failed: {e}")))
}

/// POST /internal-api/_auth/logout — invalidate the current session token.
async fn auth_logout_handler(
    AxumState(state): AxumState<SharedState>,
    headers: HeaderMap,
) -> Response {
    if let Some(token) = extract_token(&headers) {
        state.auth.logout(&token);
    }
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
}

/// POST /internal-api/_auth/login — authenticate and return a session token.
async fn auth_login_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Json(req): Json<AuthRequest>,
) -> Response {
    // Per-address first, so one client guessing across many usernames is
    // stopped even though unknown names are not counted per username.
    if let Err(e) = state
        .auth
        .check_ip_login_allowed(remote.ip())
        .and_then(|()| state.auth.check_login_allowed(&req.username))
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    let (username, password) = (req.username.clone(), req.password.clone());
    let login = run_auth_blocking(&state.auth, move |auth| auth.login(&username, &password)).await;
    match login {
        Ok((token, must_change)) => {
            // The per-address count is left to decay on its own: clearing it
            // here would let a client with one valid account reset its budget.
            state.auth.clear_login_attempts(&req.username);
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "token": token,
                    "must_change_password": must_change,
                })),
            )
                .into_response()
        }
        Err(e) => {
            state.auth.record_failed_login_ip(remote.ip());
            state.auth.record_failed_login(&req.username);
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    }
}

/// POST /internal-api/_auth/register — create a new account. Admin only.
async fn auth_register_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<AuthRequest>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can create accounts.");
    }
    if req.username.trim().is_empty() || req.password.len() < 4 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Username required, password must be at least 4 characters" })),
        )
            .into_response();
    }
    if !crate::auth::is_valid_new_username(&req.username) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": crate::auth::invalid_new_username_error() })),
        )
            .into_response();
    }
    let (username, password) = (req.username.clone(), req.password.clone());
    let created = run_auth_blocking(&state.auth, move |auth| {
        auth.create_account(&username, &password)
    })
    .await;
    match created {
        Ok(()) => {
            // Auto-login after registration
            let (username, password) = (req.username.clone(), req.password.clone());
            let login =
                run_auth_blocking(&state.auth, move |auth| auth.login(&username, &password)).await;
            match login {
                Ok((token, _)) => {
                    (StatusCode::OK, Json(serde_json::json!({ "token": token }))).into_response()
                }
                Err(e) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response(),
            }
        }
        Err(e) => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// GET /internal-api/_auth/status — check if auth is required, accounts exist, and caller's role.
async fn auth_status_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Json<serde_json::Value> {
    let role = resolve_role(&state, &headers, &remote);
    let role_str = match role {
        UserRole::Admin => "admin",
        UserRole::Moderator => "moderator",
        UserRole::User => "user",
        UserRole::Anonymous => "anonymous",
    };
    // Admins/mods always have modelhub access; for users check the account flag
    let can_use_modelhub = match role {
        UserRole::Admin | UserRole::Moderator => true,
        _ => {
            if let Some(token) = extract_token(&headers) {
                state
                    .auth
                    .validate_token(&token)
                    .and_then(|u| state.auth.get_modelhub_access(&u))
                    .unwrap_or(false)
            } else {
                false
            }
        }
    };
    let mut payload = serde_json::json!({
        "auth_required": state.lan_enabled,
        "has_accounts": state.auth.has_accounts(),
        "role": role_str,
        "lan_enabled": state.lan_enabled,
        "server_mode": !cfg!(feature = "desktop"),
        "can_use_modelhub": can_use_modelhub,
        "legacy_password_deadline": state.auth.legacy_password_deadline(),
    });

    if let Some(token) = extract_token(&headers) {
        if let Some(username) = state.auth.validate_token(&token) {
            let uses_legacy = state.auth.account_uses_legacy_password(&username);
            payload["uses_legacy_password"] = serde_json::json!(uses_legacy);
            payload["legacy_password_expired"] =
                serde_json::json!(uses_legacy && state.auth.is_legacy_password_grace_expired());
        }
    }

    Json(payload)
}

/// GET /internal-api/_auth/accounts — list all accounts with roles and online status. Admin/Moderator.
async fn auth_list_accounts_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can list accounts.");
    }
    let online_threshold = std::time::Duration::from_secs(30);
    let accounts: Vec<serde_json::Value> = state
        .auth
        .list_users_status(online_threshold)
        .into_iter()
        .map(
            |(
                username,
                role,
                online,
                created_at,
                last_online,
                storage_limit_bytes,
                can_use_modelhub,
            )| {
                serde_json::json!({
                    "username": username,
                    "role": role,
                    "online": online,
                    "created_at": created_at,
                    "last_online": last_online,
                    "storage_limit_bytes": storage_limit_bytes,
                    "can_use_modelhub": can_use_modelhub,
                })
            },
        )
        .collect();
    (
        StatusCode::OK,
        Json(serde_json::json!({ "accounts": accounts })),
    )
        .into_response()
}

/// POST /internal-api/_auth/delete — delete an account by username. Admin/Moderator.
/// Accepts optional `keep_data` boolean (default false). When false, the user's
/// gallery directory is also removed. When true, data is preserved and will be
/// restored if an account with the same username is re-created.
async fn auth_delete_account_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can delete accounts.");
    }
    let username = match req.get("username").and_then(|v| v.as_str()) {
        Some(u) => u,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing username" })),
            )
                .into_response();
        }
    };
    let keep_data = req
        .get("keep_data")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Moderators cannot delete admin or other moderator accounts
    if role == UserRole::Moderator {
        if let Some(target_role) = state.auth.get_account_role(username) {
            if target_role == "admin" || target_role == "moderator" {
                return forbidden_response("Moderators can only manage regular user accounts.");
            }
        }
    }

    match state.auth.delete_account(username) {
        Ok(()) => {
            // Unconditional, unlike the gallery below: `keep_data` preserves a
            // deleted user's images so re-creating the account restores them,
            // but a stranded NovelAI token is a credential nobody owns.
            if let Err(e) = crate::user_secrets::delete_all(username) {
                log::warn!("Failed to delete stored secrets for '{}': {}", username, e);
            }
            if !keep_data {
                // Remove the user's gallery directory
                if let Some(dir) = user_gallery_dir(Some(username)) {
                    if dir.exists() {
                        log::info!("Deleting gallery data for user '{}': {:?}", username, dir);
                        let _ = std::fs::remove_dir_all(&dir);
                    }
                }
            } else {
                log::info!(
                    "Keeping gallery data for deleted user '{}' (re-create to restore)",
                    username
                );
            }
            (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
        }
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// POST /internal-api/_auth/upgrade_password_encryption — migrate a legacy SHA-256
/// hash to Argon2id using the current password (password text unchanged).
/// Accepts `{ password }` when authenticated, or `{ username, password }` on the login gate.
async fn auth_upgrade_password_encryption_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let (username, password, authenticated) = if let Some(token) = extract_token(&headers) {
        match state.auth.validate_token(&token) {
            Some(username) => {
                let password = match req.get("password").and_then(|v| v.as_str()) {
                    Some(p) => p.to_string(),
                    None => {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(serde_json::json!({ "error": "Missing password" })),
                        )
                            .into_response();
                    }
                };
                (username, password, true)
            }
            None => {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "error": "Not authenticated" })),
                )
                    .into_response();
            }
        }
    } else {
        let username = match req.get("username").and_then(|v| v.as_str()) {
            Some(u) => u.to_string(),
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "Missing username" })),
                )
                    .into_response();
            }
        };
        let password = match req.get("password").and_then(|v| v.as_str()) {
            Some(p) => p.to_string(),
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "Missing password" })),
                )
                    .into_response();
            }
        };
        (username, password, false)
    };

    if let Err(e) = state
        .auth
        .check_ip_login_allowed(remote.ip())
        .and_then(|()| state.auth.check_login_allowed(&username))
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }

    let upgraded = {
        let (username, password) = (username.clone(), password.clone());
        run_auth_blocking(&state.auth, move |auth| {
            auth.upgrade_password_encryption(&username, &password)
        })
        .await
    };
    match upgraded {
        Ok(true) => {
            if authenticated {
                return (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response();
            }
            let login = {
                let (username, password) = (username.clone(), password.clone());
                run_auth_blocking(&state.auth, move |auth| auth.login(&username, &password)).await
            };
            match login {
                Ok((token, must_change)) => (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "ok": true,
                        "token": token,
                        "must_change_password": must_change,
                    })),
                )
                    .into_response(),
                Err(e) => (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "ok": true,
                        "login_error": e,
                    })),
                )
                    .into_response(),
            }
        }
        Ok(false) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Password already uses the modern encryption format"
            })),
        )
            .into_response(),
        Err(e) => {
            state.auth.record_failed_login_ip(remote.ip());
            state.auth.record_failed_login(&username);
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    }
}

/// POST /internal-api/_auth/change_password — user changes their own password.
/// Requires valid session token + current password.
async fn auth_change_password_handler(
    AxumState(state): AxumState<SharedState>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    // Must be authenticated
    let token = extract_token(&headers);
    let username = match token.as_deref().and_then(|t| state.auth.validate_token(t)) {
        Some(u) => u,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Not authenticated" })),
            )
                .into_response();
        }
    };

    let current = match req.get("current_password").and_then(|v| v.as_str()) {
        Some(p) => p.to_string(),
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing current_password" })),
            )
                .into_response();
        }
    };
    let new_pass = match req.get("new_password").and_then(|v| v.as_str()) {
        Some(p) => p.to_string(),
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing new_password" })),
            )
                .into_response();
        }
    };

    // Every other session of the account is signed out; this one stays.
    let changed = run_auth_blocking(&state.auth, move |auth| {
        auth.change_password(&username, &current, &new_pass, token.as_deref())
    })
    .await;
    match changed {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// POST /internal-api/_auth/reset_password — admin sets a temporary password.
/// The user will be forced to choose a new password on next login.
async fn auth_reset_password_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can reset passwords.");
    }

    let username = match req.get("username").and_then(|v| v.as_str()) {
        Some(u) => u,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing username" })),
            )
                .into_response();
        }
    };

    // Moderators cannot reset passwords for admin or other moderator accounts
    if role == UserRole::Moderator {
        if let Some(target_role) = state.auth.get_account_role(username) {
            if target_role == "admin" || target_role == "moderator" {
                return forbidden_response("Moderators can only manage regular user accounts.");
            }
        }
    }

    let temp_pass = match req.get("temp_password").and_then(|v| v.as_str()) {
        Some(p) => p,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing temp_password" })),
            )
                .into_response();
        }
    };

    let (username, temp_pass) = (username.to_string(), temp_pass.to_string());
    let reset = run_auth_blocking(&state.auth, move |auth| {
        auth.reset_password(&username, &temp_pass)
    })
    .await;
    match reset {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// POST /internal-api/_auth/set_role — admin/moderator sets the role of an account.
async fn auth_set_role_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can change user roles.");
    }
    let username = match req.get("username").and_then(|v| v.as_str()) {
        Some(u) => u,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing username" })),
            )
                .into_response();
        }
    };
    let new_role = match req.get("role").and_then(|v| v.as_str()) {
        Some(r) => r,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing role" })),
            )
                .into_response();
        }
    };
    if role == UserRole::Moderator {
        if let Some(target_role) = state.auth.get_account_role(username) {
            if target_role == "admin" || target_role == "moderator" {
                return forbidden_response("Moderators can only manage regular user accounts.");
            }
        }
        if new_role == "admin" || new_role == "moderator" {
            return forbidden_response("Only admins can grant elevated roles.");
        }
    }
    // A remote admin account must not demote itself: on a headless server it
    // may be the only admin, and there is no localhost fallback to recover.
    if let Some(caller) = extract_token(&headers).and_then(|t| state.auth.validate_token(&t)) {
        if caller.eq_ignore_ascii_case(username) && new_role != "admin" {
            return forbidden_response("You cannot change your own role.");
        }
    }
    match state.auth.set_account_role(username, new_role) {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// POST /internal-api/_auth/set_modelhub_access — admin/moderator toggles Model Hub access for a user.
async fn auth_set_modelhub_access_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can change Model Hub access.");
    }
    let username = match req.get("username").and_then(|v| v.as_str()) {
        Some(u) => u,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing username" })),
            )
                .into_response();
        }
    };
    let allowed = req
        .get("allowed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    match state.auth.set_modelhub_access(username, allowed) {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// GET /internal-api/_auth/lan_info — the URLs other devices on the network
/// can open: the mDNS name (desktop builds) and the PC's LAN IPs. Admin only.
async fn auth_lan_info_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin {
        return forbidden_response("Only the admin (localhost) can view LAN info.");
    }
    let (endpoint, hostname) = crate::lan_discovery::snapshot();
    let endpoint = match endpoint {
        Some(ep) => ep,
        None => crate::lan_discovery::ServerEndpoint {
            port: state.app.config.read().await.ui_server_port,
            https: false,
            lan: state.lan_enabled,
        },
    };
    let addresses: Vec<String> = crate::lan_discovery::lan_ipv4_addrs()
        .iter()
        .map(|ip| crate::lan_discovery::url_for(&ip.to_string(), &endpoint))
        .collect();
    // Before the restart that puts the server on the LAN, show the name it
    // will advertise, so the list doesn't look like it lost the .local entry.
    let hostname = hostname.or_else(|| {
        (cfg!(feature = "desktop") && !endpoint.lan)
            .then(|| format!("{}.local", crate::lan_discovery::MDNS_HOST_LABEL))
    });
    let hostname_url = hostname.map(|h| crate::lan_discovery::url_for(&h, &endpoint));
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "addresses": addresses,
            "hostname_url": hostname_url,
            "port": endpoint.port,
            // False until a restart after LAN access is switched on: the
            // listener is still bound to 127.0.0.1, so the URLs don't work yet.
            "listening": endpoint.lan,
            "upnp": crate::lan_upnp::status(),
        })),
    )
        .into_response()
}

/// GET /internal-api/_auth/lan_firewall — whether Windows Firewall lets other
/// devices reach this app on private networks. Admin only. `can_fix` is true
/// for a request made on this PC, since the fix shows a UAC prompt there.
async fn auth_lan_firewall_status_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if resolve_role(&state, &headers, &remote) != UserRole::Admin {
        return forbidden_response("Only the admin can view firewall status.");
    }
    let status = crate::lan_firewall::status().await;
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "state": status.state,
            "public_network": status.public_network,
            "can_fix": is_localhost(&remote),
        })),
    )
        .into_response()
}

/// POST /internal-api/_auth/lan_firewall — add the Windows Firewall allow rule
/// for LAN mode. Only from this PC: the UAC prompt it raises appears here,
/// where a remote admin could neither see nor answer it.
async fn auth_lan_firewall_allow_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if resolve_role(&state, &headers, &remote) != UserRole::Admin || !is_localhost(&remote) {
        return forbidden_response("Firewall changes can only be made on this PC.");
    }
    match crate::lan_firewall::allow().await {
        Ok(status) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "state": status.state,
                "public_network": status.public_network,
                "can_fix": true,
            })),
        )
            .into_response(),
        Err(e) => {
            let code = match e {
                crate::lan_firewall::AllowError::Cancelled => "cancelled",
                crate::lan_firewall::AllowError::Unsupported => "unsupported",
                crate::lan_firewall::AllowError::Failed(_) => "failed",
            };
            log::warn!("lan_firewall: {e}");
            (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": e.to_string(), "code": code })),
            )
                .into_response()
        }
    }
}

/// Run one of the LAN settings endpoints for the desktop window, which talks to
/// the backend over Tauri IPC rather than HTTP. It goes through the same
/// handlers as the browser, so validation and side effects stay in one place;
/// the window is the machine owner and gets the admin rights of a trusted
/// localhost browser. Returns the HTTP status and the JSON body.
#[cfg(feature = "desktop")]
pub(crate) async fn desktop_lan_admin(
    app: Arc<AppState>,
    action: &str,
    body: serde_json::Value,
) -> (u16, serde_json::Value) {
    // Mirror the running server, if any: before it is on the LAN, `lan_info`
    // reports `listening: false` so Settings can ask for a restart.
    let lan_enabled = crate::lan_discovery::snapshot()
        .0
        .is_some_and(|endpoint| endpoint.lan);
    let state: SharedState = Arc::new(WebState {
        auth: app.web_auth(),
        app,
        lan_enabled,
        desktop_owner: true,
    });
    let remote = ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0)));
    let headers = HeaderMap::new();
    let st = AxumState(state);
    let response = match action {
        "accounts" => auth_list_accounts_handler(st, remote, headers).await,
        "lan_info" => auth_lan_info_handler(st, remote, headers).await,
        "lan_firewall" => auth_lan_firewall_status_handler(st, remote, headers).await,
        "lan_firewall_allow" => auth_lan_firewall_allow_handler(st, remote, headers).await,
        "register" => match serde_json::from_value::<AuthRequest>(body) {
            Ok(req) => auth_register_handler(st, remote, headers, Json(req)).await,
            Err(e) => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response(),
        },
        "delete" => auth_delete_account_handler(st, remote, headers, Json(body)).await,
        "reset_password" => auth_reset_password_handler(st, remote, headers, Json(body)).await,
        "set_role" => auth_set_role_handler(st, remote, headers, Json(body)).await,
        "set_modelhub_access" => {
            auth_set_modelhub_access_handler(st, remote, headers, Json(body)).await
        }
        "set_storage_limit" => storage_set_limit_handler(st, remote, headers, Json(body)).await,
        _ => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": format!("Unknown LAN action: {action}") })),
        )
            .into_response(),
    };
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap_or_default();
    let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (status, json)
}

/// Resolve the gallery directory for a given user.
/// Admin/localhost (username=None) uses the root gallery dir.
/// LAN users get a per-user subdirectory: `gallery/users/{username}/`.
pub(crate) fn user_gallery_dir(username: Option<&str>) -> Option<std::path::PathBuf> {
    let base = config::gallery_dir()?;
    match username {
        Some(name) => Some(base.join("users").join(user_gallery_subdir(name)?)),
        None => Some(base),
    }
}

/// The per-user gallery subdirectory name for `username`, or `None` when the
/// name cannot safely become one path component.
fn user_gallery_subdir(username: &str) -> Option<String> {
    // Sanitise the username to prevent path traversal
    let safe = username.to_ascii_lowercase().replace(['/', '\\', '.'], "_");
    // The replace above leaves `:` alone, and `D:x` makes `PathBuf::join`
    // escape the gallery on Windows. Refuse anything that is still not one
    // plain path component.
    is_single_safe_filename(&safe).then_some(safe)
}

/// The `watermark` flag of a save request. The owner's (no signed-in user)
/// choice is also remembered for saves MCP makes on their behalf.
fn watermark_choice(args: &serde_json::Value, username: Option<&str>) -> bool {
    let enabled = args
        .get("watermark")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if username.is_none() {
        crate::watermark::remember_owner_choice(enabled);
    }
    enabled
}

/// Save image bytes to a specific gallery directory with metadata embedding.
/// This is a per-directory variant of `commands::api::save_to_gallery_inner`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn save_to_gallery_in_dir(
    dir: &std::path::Path,
    bytes: &[u8],
    filename: &str,
    prompt_id: &str,
    mode: Option<&str>,
    metadata: Option<&std::collections::HashMap<String, String>>,
    metadata_mode: Option<&str>,
    output_template: Option<&str>,
    watermark: bool,
) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;

    // Sanitize client-controlled values to prevent path traversal
    let safe_filename = std::path::Path::new(filename)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let safe_prompt_id = prompt_id.replace(['/', '\\', '.'], "_");

    if safe_filename.is_empty() {
        return Err("Invalid filename".to_string());
    }

    let normalized_mode = match mode {
        Some("txt2img") => "txt2img",
        Some("img2img") => "img2img",
        Some("inpainting") => "inpainting",
        Some("image_edit") => "image_edit",
        _ => "unknown",
    };

    fn sanitize_component(value: &str) -> String {
        value
            .trim()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>()
            .replace("..", "_")
            .trim_matches('_')
            .to_string()
    }

    fn parse_index(base: &str) -> String {
        let mut digits = String::new();
        for ch in base.chars().rev() {
            if ch.is_ascii_digit() {
                digits.insert(0, ch);
            } else {
                break;
            }
        }
        if digits.is_empty() {
            "0".to_string()
        } else {
            digits
        }
    }

    fn token_value(
        key: &str,
        prompt_id: &str,
        mode: &str,
        base: &str,
        metadata: Option<&std::collections::HashMap<String, String>>,
    ) -> String {
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        match key {
            "prompt_id" => prompt_id.to_string(),
            "mode" => mode.to_string(),
            "index" => parse_index(base),
            "date" => now_secs.to_string(),
            "time" => now_secs.to_string(),
            "model" => metadata
                .and_then(|m| {
                    m.get("checkpoint")
                        .or_else(|| m.get("model"))
                        .or_else(|| m.get("model_name"))
                })
                .cloned()
                .unwrap_or_else(|| "unknown-model".to_string()),
            "seed" => metadata
                .and_then(|m| m.get("seed"))
                .cloned()
                .unwrap_or_else(|| "0".to_string()),
            _ => String::new(),
        }
    }

    let base = std::path::Path::new(&safe_filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let mut rendered_base = String::new();
    if let Some(tpl) = output_template.map(str::trim).filter(|s| !s.is_empty()) {
        rendered_base = tpl.to_string();
        for key in [
            "prompt_id",
            "mode",
            "index",
            "date",
            "time",
            "model",
            "seed",
        ] {
            let token = format!("{{{}}}", key);
            let value = sanitize_component(&token_value(
                key,
                &safe_prompt_id,
                normalized_mode,
                base,
                metadata,
            ));
            rendered_base = rendered_base.replace(&token, &value);
        }
        rendered_base = sanitize_component(&rendered_base);
    }
    if rendered_base.is_empty() {
        rendered_base = sanitize_component(&format!(
            "{}__{}__{}",
            safe_prompt_id, normalized_mode, base
        ));
    }
    let detected_format = crate::metadata::detect_format(bytes);
    let ext = match detected_format {
        crate::metadata::ImageFormat::Jxl => "jxl",
        crate::metadata::ImageFormat::WebP => "webp",
        _ => "png",
    };

    let _ = metadata_mode;
    let embed_mode = crate::metadata::MetadataMode::Both;

    // Watermark first (it rewrites the pixels), then embed the metadata.
    let protected = crate::watermark::protect_for_save(bytes, watermark);
    let bytes = protected.bytes.as_slice();

    let final_bytes = if let Some(meta) = metadata {
        match detected_format {
            // Counterpart of the guard in `save_to_gallery_inner`: a PNG that
            // still carries NovelAI's own metadata is never re-encoded, because
            // that would strip its chunks and overwrite the alpha bits its
            // stealth payload lives in. It only gains the MooshieUI marker.
            crate::metadata::ImageFormat::Png
                if crate::metadata::png_carries_novelai_metadata(bytes) =>
            {
                log::info!(
                    "save_to_gallery_in_dir: keeping NovelAI PNG bytes, adding only the MooshieUI marker"
                );
                crate::metadata::mark_novelai_png(bytes, meta)
            }
            crate::metadata::ImageFormat::Png => {
                crate::metadata::embed_png_metadata(bytes, meta, embed_mode)
                    .unwrap_or_else(|_| bytes.to_vec())
            }
            crate::metadata::ImageFormat::Jxl => {
                crate::metadata::embed_jxl_metadata(bytes, meta).unwrap_or_else(|_| bytes.to_vec())
            }
            crate::metadata::ImageFormat::WebP => {
                crate::metadata::embed_webp_metadata(bytes, meta, embed_mode)
                    .unwrap_or_else(|_| bytes.to_vec())
            }
            crate::metadata::ImageFormat::Mp4 => bytes.to_vec(),
            crate::metadata::ImageFormat::Avif => bytes.to_vec(),
            crate::metadata::ImageFormat::Gif => bytes.to_vec(),
            crate::metadata::ImageFormat::Unknown => bytes.to_vec(),
        }
    } else {
        crate::metadata::ensure_iptc_ai_disclosure(bytes)
    };

    // Never overwrite: the template can render one name for distinct images.
    let (gallery_filename, path) =
        commands::api::write_new_gallery_file(dir, &rendered_base, ext, &final_bytes)
            .map_err(|e| e.to_string())?;
    crate::gallery_index::upsert(&path, final_bytes.len() as u64, detected_format, metadata);
    crate::watermark::index_saved(&path, &final_bytes, &protected);
    Ok(gallery_filename)
}

// ---------------------------------------------------------------------------
// Storage management — usage info, limits, and image expiry
// ---------------------------------------------------------------------------

/// Compute total size of files in a directory (non-recursive, images only).
pub(crate) fn dir_usage_bytes(dir: &std::path::Path) -> u64 {
    if !dir.exists() {
        return 0;
    }
    std::fs::read_dir(dir)
        .ok()
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().ok().is_some_and(|ft| ft.is_file()))
                .filter_map(|e| e.metadata().ok().map(|m| m.len()))
                .sum()
        })
        .unwrap_or(0)
}

/// GET /internal-api/_user/prefs — fetch the current user's saved preferences.
/// Returns 204 when the user has no saved prefs yet. The machine owner
/// (localhost, or an admin account) shares [`crate::user_prefs::OWNER_KEY`]
/// with the desktop app.
async fn user_prefs_get_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if resolve_role(&state, &headers, &remote) == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }
    let username = resolve_username(&state, &headers, &remote)
        .unwrap_or_else(|| crate::user_prefs::OWNER_KEY.to_string());
    match crate::user_prefs::load(&username).await {
        Some(prefs) => (StatusCode::OK, Json(prefs)).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

/// PUT /internal-api/_user/prefs — update the current user's saved
/// preferences. Categories the body leaves out are kept. Returns the new
/// `updated_at`, which is set server-side, ignoring any client value.
async fn user_prefs_put_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(prefs): Json<crate::user_prefs::UserPrefs>,
) -> Response {
    if resolve_role(&state, &headers, &remote) == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }
    let username = resolve_username(&state, &headers, &remote)
        .unwrap_or_else(|| crate::user_prefs::OWNER_KEY.to_string());
    match crate::user_prefs::update(&username, prefs).await {
        Ok(updated_at) => (
            StatusCode::OK,
            Json(serde_json::json!({ "updated_at": updated_at })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct BackupExportRequest {
    bundle: crate::backup::BackupBundleInput,
    include_admin_data: bool,
}

fn resolve_display_username(state: &WebState, headers: &HeaderMap, remote: &SocketAddr) -> String {
    if let Some(user) = resolve_username(state, headers, remote) {
        return user;
    }
    if let Some(token) = extract_token(headers) {
        if let Some(user) = state.auth.validate_token(&token) {
            return user;
        }
    }
    "admin".to_string()
}

/// POST /internal-api/_backup/export — stream a single-ZIP backup for the current account.
/// Attaches sanitized `app_config.json` and `wildcards/` only when `UserRole::Admin` requests it.
async fn backup_export_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<BackupExportRequest>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return unauthorized_response("Authentication required.");
    }

    let allow_admin = role == UserRole::Admin && req.include_admin_data;
    let username = resolve_display_username(&state, &headers, &remote);
    let app_config = if allow_admin {
        Some(state.app.config.read().await.clone())
    } else {
        None
    };

    let built = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let wildcards = if allow_admin {
            commands::wildcards::list()
                .map_err(|e| e.to_string())?
                .files
        } else {
            Vec::new()
        };
        let (bytes, _) =
            crate::backup::build_backup_zip_with_manifest(crate::backup::BackupBuildParams {
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                username,
                bundle: req.bundle,
                app_config,
                wildcards,
            })?;
        Ok(bytes)
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);

    match built {
        Ok(bytes) => {
            let date = chrono::Utc::now().format("%Y-%m-%d");
            let disposition = format!("attachment; filename=\"mooshieui-backup-{date}.zip\"");
            (
                StatusCode::OK,
                [
                    (
                        axum::http::header::CONTENT_TYPE,
                        "application/zip".to_string(),
                    ),
                    (axum::http::header::CONTENT_DISPOSITION, disposition),
                    (axum::http::header::CACHE_CONTROL, "no-store".to_string()),
                ],
                bytes,
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// POST /internal-api/_backup/inspect — accept a `.zip` upload (up to 64 MB) and return
/// its manifest, parsed payloads, and item counts.
async fn backup_inspect_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if resolve_role(&state, &headers, &remote) == UserRole::Anonymous {
        return unauthorized_response("Authentication required.");
    }
    if body.len() > crate::backup::MAX_ZIP_UPLOAD_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({ "error": "Backup archive exceeds 64 MB upload limit." })),
        )
            .into_response();
    }

    let bytes = body.to_vec();
    let inspected =
        tokio::task::spawn_blocking(move || crate::backup::inspect_backup_zip_bytes(&bytes))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);

    match inspected {
        Ok(data) => (StatusCode::OK, Json(data)).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// POST /internal-api/_backup/apply_admin — admin-only endpoint to apply `app_config.json`
/// and/or `wildcards/` from an uploaded `.zip` backup while preserving existing secrets.
async fn backup_apply_admin_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(opts): Query<crate::backup::ApplyBackupAdminOptions>,
    body: Bytes,
) -> Response {
    if resolve_role(&state, &headers, &remote) != UserRole::Admin {
        return forbidden_response("Admin access required.");
    }
    if body.len() > crate::backup::MAX_ZIP_UPLOAD_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({ "error": "Backup archive exceeds 64 MB upload limit." })),
        )
            .into_response();
    }

    match crate::backup::apply_backup_admin_data_bytes(&state.app, &body, &opts).await {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// GET /internal-api/_storage/info — returns current user's storage usage,
/// limit, and per-image expiry information.
async fn storage_info_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }

    let username = resolve_username(&state, &headers, &remote);
    let gallery_dir = match user_gallery_dir(username.as_deref()) {
        Some(d) => d,
        None => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Cannot resolve gallery directory" })),
            )
                .into_response();
        }
    };

    let usage_bytes = dir_usage_bytes(&gallery_dir);

    // For admins (localhost), storage is unlimited
    let (limit_bytes, expiry_secs) = if role == UserRole::Admin && username.is_none() {
        (0_u64, 0_u64) // 0 means unlimited
    } else {
        let name = username.as_deref().unwrap_or("admin");
        let never_expire = state.app.config.read().await.gallery_never_expire;
        let expiry = if never_expire {
            0 // 0 means never expires, same convention as the unlimited-storage case above
        } else {
            crate::auth::DEFAULT_EXPIRY_SECS
        };
        (state.auth.get_storage_limit(name), expiry)
    };

    // Collect per-image age info (oldest first)
    let now = std::time::SystemTime::now();
    let mut images: Vec<serde_json::Value> = Vec::new();
    if gallery_dir.exists() {
        if let Ok(entries) = std::fs::read_dir(&gallery_dir) {
            for entry in entries.flatten() {
                if entry.file_type().ok().is_none_or(|ft| !ft.is_file()) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if !is_gallery_image_filename(&name) {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    let modified = meta.modified().ok();
                    let age_secs = modified
                        .and_then(|m| now.duration_since(m).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let size = meta.len();
                    images.push(serde_json::json!({
                        "filename": name,
                        "size_bytes": size,
                        "age_secs": age_secs,
                        "expires_in_secs": if expiry_secs > 0 { expiry_secs.saturating_sub(age_secs) } else { 0 },
                    }));
                }
            }
        }
    }
    images.sort_by(|a, b| {
        let aa = a["age_secs"].as_u64().unwrap_or(0);
        let ba = b["age_secs"].as_u64().unwrap_or(0);
        ba.cmp(&aa) // oldest first
    });

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "usage_bytes": usage_bytes,
            "limit_bytes": limit_bytes,
            "expiry_secs": expiry_secs,
            "image_count": images.len(),
            "images": images,
        })),
    )
        .into_response()
}

/// POST /internal-api/_storage/set_limit — admin/mod sets a user's storage limit.
/// Body: `{ "username": "...", "limit_bytes": 4294967296 }`
async fn storage_set_limit_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can change storage limits.");
    }

    let username = match req.get("username").and_then(|v| v.as_str()) {
        Some(u) => u,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing username" })),
            )
                .into_response();
        }
    };

    // Moderators may only manage regular user accounts, consistent with the
    // delete / reset-password / set-role / modelhub handlers.
    if role == UserRole::Moderator {
        if let Some(target_role) = state.auth.get_account_role(username) {
            if target_role == "admin" || target_role == "moderator" {
                return forbidden_response("Moderators can only manage regular user accounts.");
            }
        }
    }

    let limit_bytes = match req.get("limit_bytes").and_then(|v| v.as_u64()) {
        Some(l) => l,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing or invalid limit_bytes" })),
            )
                .into_response();
        }
    };

    match state.auth.set_storage_limit(username, limit_bytes) {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// Clean up expired images for all users. Images older than DEFAULT_EXPIRY_SECS
/// are deleted. Admin (root gallery) images are never expired.
fn cleanup_expired_images(auth: &AuthState) {
    let base = match config::gallery_dir() {
        Some(d) => d,
        None => return,
    };
    let users_dir = base.join("users");
    if !users_dir.exists() {
        return;
    }

    let expiry = std::time::Duration::from_secs(crate::auth::DEFAULT_EXPIRY_SECS);
    let now = std::time::SystemTime::now();
    let _ = auth; // auth is available for future per-user expiry overrides

    let user_dirs = match std::fs::read_dir(&users_dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };

    for dir_entry in user_dirs.flatten() {
        if !dir_entry.file_type().ok().is_some_and(|ft| ft.is_dir()) {
            continue;
        }
        let user_dir = dir_entry.path();
        let files = match std::fs::read_dir(&user_dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };

        let mut expired_count = 0_u64;
        let mut expired_bytes = 0_u64;
        for file_entry in files.flatten() {
            if file_entry.file_type().ok().is_none_or(|ft| !ft.is_file()) {
                continue;
            }
            let name = file_entry.file_name().to_string_lossy().into_owned();
            if !is_gallery_image_filename(&name) {
                continue;
            }
            if let Ok(meta) = file_entry.metadata() {
                if let Ok(modified) = meta.modified() {
                    if let Ok(age) = now.duration_since(modified) {
                        if age > expiry {
                            let size = meta.len();
                            let path = file_entry.path();
                            if std::fs::remove_file(&path).is_ok() {
                                expired_count += 1;
                                expired_bytes += size;
                                crate::gallery_index::remove(&path);
                                // Videos own a poster sidecar that listings
                                // never surface; expire it with its mp4.
                                if let Some(stem) = name.strip_suffix(".mp4") {
                                    let poster = user_dir.join(format!("{stem}_poster.webp"));
                                    if poster.is_file() {
                                        let _ = std::fs::remove_file(&poster);
                                        crate::gallery_index::remove(&poster);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if expired_count > 0 {
            log::info!(
                "[storage] Cleaned up {} expired image(s) ({:.1} MB) from {}",
                expired_count,
                expired_bytes as f64 / 1_048_576.0,
                user_dir.display(),
            );
        }
    }
}

/// What a single watchdog tick concluded. Split out from the loop so the
/// decision is pure and unit-testable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchdogTick {
    /// App mode took over; the watchdog should stop.
    Stop,
    /// The opt-out is active; keep looping but never shut down.
    OptedOut,
    /// Restart the heartbeat clock (host resumed from suspend, or the opt-out
    /// was just switched back on) and re-check on the next tick.
    ResetClock,
    /// Heartbeats are current; nothing to do.
    Idle,
    /// The tab has been silent past the timeout; shut down.
    Shutdown,
}

/// Decide what a watchdog tick should do.
///
/// `tick_gap` is how long the tick actually took: a value far above
/// `WATCHDOG_TICK` means the host was suspended rather than the tab going
/// quiet, so the heartbeat clock is restarted instead of held against the tab.
fn watchdog_decision(
    app_mode_active: bool,
    auto_shutdown: bool,
    was_opted_out: bool,
    tick_gap: Duration,
    since_heartbeat: Duration,
    timeout: Duration,
) -> WatchdogTick {
    if app_mode_active {
        return WatchdogTick::Stop;
    }
    if !auto_shutdown {
        return WatchdogTick::OptedOut;
    }
    // Coming back from the opt-out, the stored timestamp is arbitrarily old and
    // would fire immediately.
    if was_opted_out {
        return WatchdogTick::ResetClock;
    }
    if tick_gap > WATCHDOG_TICK + WATCHDOG_RESUME_JUMP {
        return WatchdogTick::ResetClock;
    }
    if since_heartbeat > timeout {
        return WatchdogTick::Shutdown;
    }
    WatchdogTick::Idle
}

/// How long one watchdog tick is meant to take.
const WATCHDOG_TICK: Duration = Duration::from_secs(2);

/// A tick that overshoots `WATCHDOG_TICK` by more than this is read as a resume
/// from host suspend rather than a quiet browser tab. 20s is far above any
/// scheduler jitter and far below the shutdown timeout.
const WATCHDOG_RESUME_JUMP: Duration = Duration::from_secs(20);

/// Start the heartbeat watchdog that shuts down the app when the browser
/// tab closes (no heartbeat for N seconds).
///
/// Two things keep this from firing on a host that was merely asleep:
///
/// * Suspend detection. If a single tick took far longer than it should have,
///   the host was suspended (lid closed, display sleep, VM paused) and the tab
///   had no chance to ping, so the heartbeat clock is reset rather than counted
///   against the tab.
/// * The `browser_auto_shutdown` opt-out, re-read every tick so the Settings
///   toggle takes effect without a restart. Turning off `trust_localhost`
///   opts out too: every tab must sign in before its heartbeats count, so a
///   server waiting at the login page would otherwise shut itself down.
pub fn start_heartbeat_watchdog(state: Arc<AppState>, timeout_secs: u64) {
    tokio::spawn(async move {
        let timeout = Duration::from_secs(timeout_secs);
        // Wait a bit before starting to check (let the browser load)
        tokio::time::sleep(Duration::from_secs(10)).await;

        let mut prev_mono = std::time::Instant::now();
        let mut prev_wall = std::time::SystemTime::now();
        let mut was_opted_out = false;

        loop {
            tokio::time::sleep(WATCHDOG_TICK).await;

            // Both clocks are sampled because `Instant` is suspend-aware on
            // some platforms and suspend-blind on others (on macOS it does not
            // advance while the machine sleeps, on Linux it does). Whichever
            // one jumped tells us the host was away.
            let now_mono = std::time::Instant::now();
            let now_wall = std::time::SystemTime::now();
            let tick_gap = now_mono
                .duration_since(prev_mono)
                .max(now_wall.duration_since(prev_wall).unwrap_or_default());
            prev_mono = now_mono;
            prev_wall = now_wall;

            let app_mode = state
                .app_mode_active
                .load(std::sync::atomic::Ordering::SeqCst);
            let auto_shutdown = { state.config.read().await.browser_auto_shutdown }
                && state
                    .trust_localhost
                    .load(std::sync::atomic::Ordering::SeqCst);
            let elapsed = {
                let hb = state.last_heartbeat.lock().await;
                hb.elapsed()
            };

            match watchdog_decision(
                app_mode,
                auto_shutdown,
                was_opted_out,
                tick_gap,
                elapsed,
                timeout,
            ) {
                WatchdogTick::Stop => {
                    log::info!("Heartbeat watchdog stopping — app mode is active");
                    break;
                }
                WatchdogTick::OptedOut => {
                    was_opted_out = true;
                }
                WatchdogTick::ResetClock => {
                    if was_opted_out {
                        was_opted_out = false;
                    } else {
                        log::info!(
                            "Heartbeat watchdog: {}s gap between ticks, treating as resume from suspend",
                            tick_gap.as_secs()
                        );
                    }
                    *state.last_heartbeat.lock().await = std::time::Instant::now();
                }
                WatchdogTick::Idle => {}
                WatchdogTick::Shutdown => {
                    log::info!(
                        "No heartbeat for {:?}, shutting down (browser tab likely closed)",
                        elapsed
                    );
                    // Cancel any in-progress generation before exiting so the
                    // ComfyUI queue doesn't keep running after the tab closes.
                    let _ = state.gpu_manager.interrupt(None).await;
                    crate::media_tools::shutdown(&state).await;
                    crate::mcp::shutdown().await;
                    #[cfg(any(feature = "desktop", feature = "server"))]
                    crate::prompt_assistant::companion::shutdown().await;
                    commands::music_link::shutdown(&state).await;
                    commands::music_audio_style::shutdown(&state).await;
                    state.output_owners.flush();
                    std::process::exit(0);
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Model request handlers
// ---------------------------------------------------------------------------

/// GET /internal-api/_model_requests — list all model requests.
/// Query params: ?status=pending|approved|denied (optional filter).
async fn model_requests_list_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }

    let status_filter = params.get("status").and_then(|s| match s.as_str() {
        "pending" => Some(crate::model_requests::RequestStatus::Pending),
        "approved" => Some(crate::model_requests::RequestStatus::Approved),
        "denied" => Some(crate::model_requests::RequestStatus::Denied),
        _ => None,
    });

    // Staff triage every account's requests; a regular user sees only their
    // own, since the list carries other requesters' usernames and picks.
    let viewer = if matches!(role, UserRole::Admin | UserRole::Moderator) {
        None
    } else {
        resolve_username(&state, &headers, &remote)
    };
    if role == UserRole::User && viewer.is_none() {
        return forbidden_response("Authentication required.");
    }
    let requests = state
        .app
        .model_requests
        .visible_requests(status_filter, viewer.as_deref());
    (
        StatusCode::OK,
        Json(serde_json::json!({ "requests": requests })),
    )
        .into_response()
}

/// POST /internal-api/_model_requests/add — submit a new model request.
/// Body: { model_id, model_name, model_type, model_url, file_name, file_url, file_size_kb, category }
async fn model_requests_add_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }

    let username =
        resolve_username(&state, &headers, &remote).unwrap_or_else(|| "admin".to_string());

    let model_id = match req.get("model_id").and_then(|v| v.as_u64()) {
        Some(id) => id,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing model_id" })),
            )
                .into_response();
        }
    };
    let model_name = req
        .get("model_name")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown")
        .to_string();
    let model_type = req
        .get("model_type")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown")
        .to_string();
    let model_url = req
        .get("model_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let file_name = req
        .get("file_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let file_url = req
        .get("file_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let file_size_kb = req
        .get("file_size_kb")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let category = req
        .get("category")
        .and_then(|v| v.as_str())
        .unwrap_or("checkpoints")
        .to_string();

    if file_name.is_empty() || file_url.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing file_name or file_url" })),
        )
            .into_response();
    }

    let request = match state.app.model_requests.add_request(
        &username,
        model_id,
        &model_name,
        &model_type,
        &model_url,
        &file_name,
        &file_url,
        file_size_kb,
        &category,
    ) {
        Ok(request) => request,
        Err(e) => {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response();
        }
    };

    // Notify mods/admins about the new request. A "global" notification would
    // leak the request (and requester's username) to every user, so target each
    // staff account individually. The localhost super-admin reads notifications
    // under the literal "admin" key, so include it explicitly.
    let mut recipients = state.auth.usernames_with_roles(&["admin", "moderator"]);
    if !recipients.iter().any(|u| u.eq_ignore_ascii_case("admin")) {
        recipients.push("admin".to_string());
    }
    for recipient in recipients {
        let _ = state.app.notifications.create_i18n(
            &recipient,
            "notifications.model_request.new_title",
            Some("notifications.model_request.new_body"),
            Some(serde_json::json!({
                "username": username,
                "model_name": model_name,
                "model_type": model_type,
            })),
            "info",
        );
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({ "request": request })),
    )
        .into_response()
}

/// POST /internal-api/_model_requests/approve — approve a request (mod/admin).
/// Body: { request_id }
async fn model_requests_approve_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can approve requests.");
    }

    let handler_username =
        resolve_username(&state, &headers, &remote).unwrap_or_else(|| "admin".to_string());

    let request_id = match req.get("request_id").and_then(|v| v.as_str()) {
        Some(id) => id,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing request_id" })),
            )
                .into_response();
        }
    };

    match state
        .app
        .model_requests
        .approve_request(request_id, &handler_username)
    {
        Ok(request) => {
            // Notify the requester
            let _ = state.app.notifications.create_i18n(
                &request.username,
                "notifications.model_request.approved_title",
                Some("notifications.model_request.approved_body"),
                Some(serde_json::json!({
                    "model_name": request.model_name,
                    "handler": handler_username,
                })),
                "success",
            );

            (
                StatusCode::OK,
                Json(serde_json::json!({ "request": request })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// POST /internal-api/_model_requests/deny — deny a request (mod/admin).
/// Body: { request_id, reason? }
async fn model_requests_deny_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role != UserRole::Admin && role != UserRole::Moderator {
        return forbidden_response("Only admins and moderators can deny requests.");
    }

    let handler_username =
        resolve_username(&state, &headers, &remote).unwrap_or_else(|| "admin".to_string());

    let request_id = match req.get("request_id").and_then(|v| v.as_str()) {
        Some(id) => id,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing request_id" })),
            )
                .into_response();
        }
    };
    let reason = req.get("reason").and_then(|v| v.as_str());

    match state
        .app
        .model_requests
        .deny_request(request_id, &handler_username, reason)
    {
        Ok(request) => {
            // Notify the requester with the reason
            let (body_key, params) = match &request.deny_reason {
                Some(r) => (
                    "notifications.model_request.denied_body_reason",
                    serde_json::json!({
                        "model_name": request.model_name,
                        "handler": handler_username,
                        "reason": r,
                    }),
                ),
                None => (
                    "notifications.model_request.denied_body",
                    serde_json::json!({
                        "model_name": request.model_name,
                        "handler": handler_username,
                    }),
                ),
            };
            let _ = state.app.notifications.create_i18n(
                &request.username,
                "notifications.model_request.denied_title",
                Some(body_key),
                Some(params),
                "warning",
            );

            (
                StatusCode::OK,
                Json(serde_json::json!({ "request": request })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

// ---------------------------------------------------------------------------
// Notification handlers
// ---------------------------------------------------------------------------

/// GET /internal-api/_notifications — list notifications for the current user.
async fn notifications_list_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }

    let username =
        resolve_username(&state, &headers, &remote).unwrap_or_else(|| "admin".to_string());

    let notifications = state.app.notifications.get_for_user(&username);
    (
        StatusCode::OK,
        Json(serde_json::json!({ "notifications": notifications })),
    )
        .into_response()
}

/// GET /internal-api/_notifications/unread_count — get unread notification count.
async fn notifications_unread_count_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }

    let username =
        resolve_username(&state, &headers, &remote).unwrap_or_else(|| "admin".to_string());

    let count = state.app.notifications.unread_count(&username);
    (
        StatusCode::OK,
        Json(serde_json::json!({ "unread_count": count })),
    )
        .into_response()
}

/// POST /internal-api/_notifications/mark_read — mark a notification as read.
/// Body: { notification_id }
async fn notifications_mark_read_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }

    let notification_id = match req.get("notification_id").and_then(|v| v.as_str()) {
        Some(id) => id,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing notification_id" })),
            )
                .into_response();
        }
    };

    let username =
        resolve_username(&state, &headers, &remote).unwrap_or_else(|| "admin".to_string());

    match state
        .app
        .notifications
        .mark_read(&username, notification_id)
    {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// POST /internal-api/_notifications/mark_all_read — mark all notifications as read.
async fn notifications_mark_all_read_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }

    let username =
        resolve_username(&state, &headers, &remote).unwrap_or_else(|| "admin".to_string());

    state.app.notifications.mark_all_read(&username);
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
}

/// POST /internal-api/_notifications/dismiss — dismiss a notification for this user.
/// Body: { notification_id }
async fn notifications_dismiss_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }

    let username =
        resolve_username(&state, &headers, &remote).unwrap_or_else(|| "admin".to_string());

    let notification_id = match req.get("notification_id").and_then(|v| v.as_str()) {
        Some(id) => id,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Missing notification_id" })),
            )
                .into_response();
        }
    };

    match state.app.notifications.dismiss(&username, notification_id) {
        Ok(()) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// POST /internal-api/_notifications/clear — dismiss all notifications for this user.
async fn notifications_clear_handler(
    AxumState(state): AxumState<SharedState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = resolve_role(&state, &headers, &remote);
    if role == UserRole::Anonymous {
        return forbidden_response("Authentication required.");
    }

    let username =
        resolve_username(&state, &headers, &remote).unwrap_or_else(|| "admin".to_string());

    state.app.notifications.clear_all(&username);
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
}

#[cfg(test)]
mod watchdog_tests {
    use super::{watchdog_decision, WatchdogTick, WATCHDOG_RESUME_JUMP, WATCHDOG_TICK};
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(120);
    /// A tick that ran on schedule.
    const ON_TIME: Duration = WATCHDOG_TICK;

    #[test]
    fn shuts_down_when_the_tab_goes_silent() {
        assert_eq!(
            watchdog_decision(
                false,
                true,
                false,
                ON_TIME,
                Duration::from_secs(121),
                TIMEOUT
            ),
            WatchdogTick::Shutdown
        );
    }

    #[test]
    fn stays_idle_while_heartbeats_arrive() {
        assert_eq!(
            watchdog_decision(false, true, false, ON_TIME, Duration::from_secs(3), TIMEOUT),
            WatchdogTick::Idle
        );
    }

    #[test]
    fn resume_from_suspend_resets_instead_of_shutting_down() {
        // Host slept for an hour: the tick overshot massively and the heartbeat
        // is long stale, but the tab never had a chance to ping.
        assert_eq!(
            watchdog_decision(
                false,
                true,
                false,
                Duration::from_secs(3600),
                Duration::from_secs(3600),
                TIMEOUT
            ),
            WatchdogTick::ResetClock
        );
    }

    #[test]
    fn ordinary_scheduler_jitter_is_not_mistaken_for_suspend() {
        // Just under the resume threshold, with a stale heartbeat: still a shutdown.
        let jitter = WATCHDOG_TICK + WATCHDOG_RESUME_JUMP - Duration::from_secs(1);
        assert_eq!(
            watchdog_decision(
                false,
                true,
                false,
                jitter,
                Duration::from_secs(121),
                TIMEOUT
            ),
            WatchdogTick::Shutdown
        );
    }

    #[test]
    fn opt_out_never_shuts_down() {
        assert_eq!(
            watchdog_decision(
                false,
                false,
                false,
                ON_TIME,
                Duration::from_secs(86_400),
                TIMEOUT
            ),
            WatchdogTick::OptedOut
        );
    }

    #[test]
    fn re_enabling_the_opt_out_resets_the_clock_first() {
        // The stored timestamp is stale from the opt-out window, so the first
        // tick back must restart the clock rather than fire.
        assert_eq!(
            watchdog_decision(
                false,
                true,
                true,
                ON_TIME,
                Duration::from_secs(86_400),
                TIMEOUT
            ),
            WatchdogTick::ResetClock
        );
    }

    #[test]
    fn app_mode_stops_the_watchdog_before_anything_else() {
        assert_eq!(
            watchdog_decision(
                true,
                true,
                false,
                ON_TIME,
                Duration::from_secs(999),
                TIMEOUT
            ),
            WatchdogTick::Stop
        );
    }
}

#[cfg(test)]
mod nai_key_tests {
    use super::{
        min_role_for_command, preserve_config_secrets_for_role, scrub_nai_key_for_user, UserRole,
    };
    use crate::config::AppConfig;

    #[test]
    fn moderator_settings_cannot_replace_the_owner_key() {
        let current = AppConfig {
            novelai_api_key: Some("owner-token".into()),
            ..Default::default()
        };
        let mut incoming = AppConfig {
            novelai_api_key: Some("different-token".into()),
            server_port: 9191,
            ..Default::default()
        };
        preserve_config_secrets_for_role(&mut incoming, &current, UserRole::Moderator);
        assert_eq!(incoming.novelai_api_key, current.novelai_api_key);
        assert_eq!(incoming.server_port, 9191);
    }

    #[test]
    fn owner_settings_still_accept_an_owner_key() {
        let current = AppConfig::default();
        let mut incoming = AppConfig {
            novelai_api_key: Some("owner-token".into()),
            ..Default::default()
        };
        preserve_config_secrets_for_role(&mut incoming, &current, UserRole::Admin);
        assert_eq!(incoming.novelai_api_key.as_deref(), Some("owner-token"));
    }

    #[test]
    fn regular_accounts_can_manage_their_own_cloud_keys() {
        for command in [
            "set_cloud_api_key",
            "cloud_key_status",
            "api_key_env_status",
            "elevenlabs_subscription",
            "elevenlabs_list_voices",
            "elevenlabs_design_voice",
            "elevenlabs_save_voice",
            "elevenlabs_delete_voice",
            "scene_estimate_takes",
            "scene_render_take",
            "scene_load_take",
            "scene_video_capabilities",
            "scene_plan",
            "scene_generate",
            "scene_resume_jobs",
            "scene_keyframe",
            "scene_estimate_alignment",
            "scene_align_takes",
            "scene_clip_info",
            "scene_upgrade_draft",
            "scene_exact_voice",
            "scene_generate_sfx",
            "scene_list_sfx",
            "scene_load_sfx",
            "scene_delete_sfx",
            "check_comfy_credits_status",
            "comfy_video_generate",
            "comfy_image_generate",
        ] {
            assert_eq!(min_role_for_command(command), UserRole::User);
        }
    }

    #[test]
    fn regular_accounts_can_use_their_own_novelai_credentials() {
        for command in [
            "set_novelai_api_key",
            "novelai_generate",
            "novelai_augment",
            "novelai_subscription",
            "novelai_cutout_reference",
            "novelai_stitch_character_prs",
            "novelai_cancel_stitch_pr",
            "novelai_take_stitch_pr_result",
        ] {
            assert_eq!(min_role_for_command(command), UserRole::User);
        }
    }

    #[test]
    fn comfyui_snapshots_and_rollback_require_admin() {
        assert_eq!(
            min_role_for_command("get_comfyui_snapshots"),
            UserRole::Admin
        );
        assert_eq!(min_role_for_command("rollback_comfyui"), UserRole::Admin);
    }

    #[test]
    fn a_named_account_never_sees_the_host_novelai_key() {
        // Moderators reach get_config with include_secrets = true, so before
        // per-account keys they received the instance owner's NovelAI token in
        // plaintext. Any named account, whatever its role, must see only a
        // boolean, and that boolean must describe its OWN key.
        let mut value = serde_json::json!({
            "novelai_api_key": "pst-host-owner-token",
            "novelai_api_key_configured": true,
            "server_port": 8188,
        });
        scrub_nai_key_for_user(&mut value, false);

        assert_eq!(value["novelai_api_key"], serde_json::Value::Null);
        assert_eq!(
            value["novelai_api_key_configured"],
            serde_json::json!(false)
        );
        // Untouched fields survive.
        assert_eq!(value["server_port"], serde_json::json!(8188));
    }

    #[test]
    fn a_named_account_with_its_own_key_is_reported_as_configured() {
        let mut value = serde_json::json!({
            "novelai_api_key": "pst-host-owner-token",
            "novelai_api_key_configured": false,
        });
        scrub_nai_key_for_user(&mut value, true);

        assert_eq!(value["novelai_api_key"], serde_json::Value::Null);
        assert_eq!(value["novelai_api_key_configured"], serde_json::json!(true));
    }
}

#[cfg(test)]
mod lan_hardening_tests {
    use super::{min_role_for_command, short_id, user_gallery_subdir, UserRole};

    #[test]
    fn shared_comfyui_socket_commands_need_a_moderator() {
        assert_eq!(min_role_for_command("connect_ws"), UserRole::Moderator);
        assert_eq!(min_role_for_command("disconnect_ws"), UserRole::Moderator);
    }

    #[test]
    fn short_id_cuts_on_char_boundaries() {
        assert_eq!(short_id("0123456789abcdef"), "01234567");
        assert_eq!(short_id("abc"), "abc");
        assert_eq!(short_id(""), "");
        // Each of these is 3 bytes, so a byte slice at 8 would panic.
        assert_eq!(
            short_id("\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}"),
            "\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}"
        );
        assert_eq!(short_id("ab\u{e9}"), "ab\u{e9}");
    }

    #[test]
    fn user_gallery_subdir_keeps_existing_names_and_refuses_unsafe_ones() {
        assert_eq!(user_gallery_subdir("Alice").as_deref(), Some("alice"));
        assert_eq!(user_gallery_subdir("john.doe").as_deref(), Some("john_doe"));
        assert_eq!(user_gallery_subdir("../x").as_deref(), Some("___x"));
        assert_eq!(user_gallery_subdir("D:x"), None);
        assert_eq!(user_gallery_subdir(""), None);
        assert_eq!(user_gallery_subdir("a\0b"), None);
    }
}

#[cfg(test)]
mod lan_access_scope_tests {
    use super::{
        ensure_output_owned, min_role_for_command, query_without_token, record_output_owners,
        takes_host_path, url_has_token_param, UserRole,
    };
    use crate::state::AppState;

    #[test]
    fn raw_host_path_commands_are_flagged_for_the_local_only_check() {
        let none = serde_json::json!({});
        for command in [
            "save_text_file",
            "save_image_file",
            "upload_image",
            "read_image_metadata_path",
            "import_image_directory",
        ] {
            assert!(takes_host_path(command, &none), "{command}");
        }
        assert!(takes_host_path(
            "set_gallery_path",
            &serde_json::json!({ "path": "C:/Windows" })
        ));
        // Resetting to the default folder names no host path.
        assert!(!takes_host_path(
            "set_gallery_path",
            &serde_json::json!({ "path": "  " })
        ));
        assert!(!takes_host_path("read_image_metadata", &none));
    }

    #[test]
    fn host_paths_and_shared_llm_or_model_writes_need_a_moderator() {
        for command in [
            "get_gallery_path",
            "get_install_path",
            "detect_model_directories",
            "download_llm_model",
            "delete_llm_model",
            "unload_llm",
            "get_llm_presets",
            "apply_openrouter_preset",
            "check_openrouter_key_status",
            "set_llm_external_enabled",
            "save_model_sidecar_thumbnail",
        ] {
            assert_eq!(
                min_role_for_command(command),
                UserRole::Moderator,
                "{command}"
            );
        }
        // Using the assistant stays open to every account.
        assert_eq!(min_role_for_command("enhance_prompt"), UserRole::User);
        assert_eq!(min_role_for_command("llm_status"), UserRole::User);
        assert_eq!(min_role_for_command("lookup_prompt_rag"), UserRole::User);
    }

    #[test]
    fn proxied_queries_drop_the_session_token() {
        assert_eq!(
            query_without_token("q=miku&token=abc&page=2"),
            "q=miku&page=2"
        );
        assert_eq!(query_without_token("token=abc"), "");
        assert_eq!(query_without_token("token"), "");
        assert_eq!(
            query_without_token("tokens=1&x=token=2"),
            "tokens=1&x=token=2"
        );
    }

    #[test]
    fn token_param_detection() {
        assert!(url_has_token_param(
            "https://civitai.com/api/download/models/1?type=Model&token=k"
        ));
        assert!(!url_has_token_param(
            "https://civitai.com/api/download/models/1?type=Model"
        ));
        assert!(!url_has_token_param("not a url"));
    }

    fn executed(prompt_id: &str, filename: &str) -> serde_json::Value {
        serde_json::json!({
            "prompt_id": prompt_id,
            "node": "9",
            "output": {"images": [{"filename": filename, "subfolder": "", "type": "output"}]}
        })
    }

    #[test]
    fn outputs_are_readable_only_by_their_owner_or_the_admin() {
        let state = AppState::new(crate::config::AppConfig::default());
        state
            .prompt_queue
            .insert("ph-alice", Some("alice".to_string()));
        state.prompt_queue.bind_alias("ph-alice", "real-alice");
        record_output_owners(&state, "real-alice", &executed("real-alice", "a.png"));

        assert!(ensure_output_owned(&state, "a.png", "", Some("alice")).is_ok());
        assert!(ensure_output_owned(&state, "a.png", "", Some("bob")).is_err());
        assert!(ensure_output_owned(&state, "a.png", "", None).is_ok());
        // Never observed: only the admin may fetch it.
        assert!(
            ensure_output_owned(&state, "mooshie_video_00001_.mp4", "", Some("alice")).is_err()
        );
        assert!(ensure_output_owned(&state, "mooshie_video_00001_.mp4", "", None).is_ok());

        // Admin-owned outputs stay hidden from named accounts.
        state.prompt_queue.insert("ph-admin", None);
        record_output_owners(&state, "ph-admin", &executed("ph-admin", "admin.png"));
        assert!(ensure_output_owned(&state, "admin.png", "", Some("alice")).is_err());
        assert!(ensure_output_owned(&state, "admin.png", "", None).is_ok());
    }

    #[test]
    fn output_ownership_bound_after_the_event_is_honoured() {
        let state = AppState::new(crate::config::AppConfig::default());
        // `executed` observed before the placeholder was bound to the real id.
        record_output_owners(&state, "real-bob", &executed("real-bob", "b.png"));
        assert!(ensure_output_owned(&state, "b.png", "", Some("bob")).is_err());
        state.prompt_queue.insert("ph-bob", Some("bob".to_string()));
        state.prompt_queue.bind_alias("ph-bob", "real-bob");
        assert!(ensure_output_owned(&state, "b.png", "", Some("bob")).is_ok());
        assert!(ensure_output_owned(&state, "b.png", "", Some("carol")).is_err());
    }

    #[test]
    fn output_ownership_survives_a_restart() {
        let dir =
            std::env::temp_dir().join(format!("mooshie-owners-restart-{}", uuid::Uuid::new_v4()));
        let path = dir.join(crate::output_owners::OUTPUT_OWNERS_FILE);

        let state = AppState::new(crate::config::AppConfig::default());
        state.output_owners.enable_persistence(path.clone());
        state
            .prompt_queue
            .insert("ph-alice", Some("alice".to_string()));
        state.prompt_queue.bind_alias("ph-alice", "real-alice");
        record_output_owners(&state, "real-alice", &executed("real-alice", "a.png"));
        state.output_owners.flush();

        // The next process knows nothing about the prompt, only the saved map.
        let restarted = AppState::new(crate::config::AppConfig::default());
        restarted.output_owners.enable_persistence(path);
        assert!(ensure_output_owned(&restarted, "a.png", "", Some("alice")).is_ok());
        assert!(ensure_output_owned(&restarted, "a.png", "", Some("bob")).is_err());
        assert!(ensure_output_owned(&restarted, "a.png", "", None).is_ok());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn output_recorded_before_the_bind_keeps_its_owner_across_a_restart() {
        let dir = std::env::temp_dir().join(format!(
            "mooshie-owners-early-output-{}",
            uuid::Uuid::new_v4()
        ));
        let path = dir.join(crate::output_owners::OUTPUT_OWNERS_FILE);

        let state = AppState::new(crate::config::AppConfig::default());
        state.output_owners.enable_persistence(path.clone());
        state.prompt_queue.insert("ph-bob", Some("bob".to_string()));
        // A cached prompt: `executed` lands before /prompt has returned.
        record_output_owners(&state, "real-bob", &executed("real-bob", "b.png"));
        assert!(!state.bind_prompt_alias("ph-bob", "real-bob"));
        state.output_owners.flush();

        let restarted = AppState::new(crate::config::AppConfig::default());
        restarted.output_owners.enable_persistence(path);
        assert!(ensure_output_owned(&restarted, "b.png", "", Some("bob")).is_ok());
        assert!(ensure_output_owned(&restarted, "b.png", "", Some("carol")).is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn gallery_image_host_paths_are_staff_only() {
        // A regular account must never learn where the gallery lives on the
        // host; the localhost owner resolves to Admin and still gets it.
        assert_eq!(
            min_role_for_command("get_gallery_image_path"),
            UserRole::Moderator
        );
        assert_eq!(
            min_role_for_command("load_gallery_image_png"),
            UserRole::User
        );
        assert_eq!(
            min_role_for_command("get_bg_removal_status"),
            UserRole::User
        );
        assert_eq!(
            min_role_for_command("remove_background_image"),
            UserRole::User
        );
    }

    #[test]
    fn colab_management_commands_require_admin_role() {
        for cmd in [
            "test_remote_worker",
            "parse_colab_pairing",
            "get_colab_worker_status",
            "set_colab_idle_timeout",
            "stop_colab_worker",
        ] {
            assert_eq!(min_role_for_command(cmd), UserRole::Admin, "{cmd}");
        }
    }

    #[test]
    fn hf_token_setting_requires_moderator_and_search_stays_modelhub_scoped() {
        assert_eq!(min_role_for_command("set_hf_token"), UserRole::Moderator);
        assert_eq!(
            min_role_for_command("search_huggingface_models"),
            UserRole::User
        );
        assert_eq!(
            min_role_for_command("list_huggingface_repo_files"),
            UserRole::User
        );
        assert!(super::is_modelhub_command("search_huggingface_models"));
        assert!(super::is_modelhub_command("list_huggingface_repo_files"));
        assert!(super::is_modelhub_command("has_hf_token"));
    }
}

#[cfg(test)]
mod moderator_config_round_trip_tests {
    use super::{preserve_config_secrets_for_role, UserRole};
    use crate::config::{config_to_client_json, AppConfig, GpuWorkerConfig};

    fn owner_config() -> AppConfig {
        AppConfig {
            civitai_api_key: Some("civitai-owner".into()),
            network_proxy: Some("http://u:proxy-pass@10.0.0.2:3128".into()),
            pip_index_url: Some("https://u:pip-pass@pypi.internal/simple".into()),
            webhook_url: Some("https://hooks.example/x?token=hook".into()),
            novelai_api_key: Some("pst-owner".into()),
            llm_external_api_key: "sk-owner".into(),
            llm_oauth_refresh_token: "refresh-owner".into(),
            gpu_workers: vec![GpuWorkerConfig {
                gpu_index: 0,
                enabled: true,
                label: Some("Colab L4".into()),
                remote_url: Some("https://demo.trycloudflare.com".into()),
                on_demand: true,
                auth_token: Some("colab-owner-bearer-token".into()),
                provider: Some("colab".into()),
                idle_shutdown_minutes: Some(15),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_moderator_autosave_of_the_redacted_view_keeps_every_owner_secret() {
        // get_config serves a moderator the non-admin view ...
        let current = owner_config();
        let view = config_to_client_json(&current, false).unwrap();
        for secret in [
            "civitai-owner",
            "proxy-pass",
            "pip-pass",
            "token=hook",
            "sk-owner",
            "colab-owner-bearer-token",
        ] {
            assert!(
                !view.to_string().contains(secret),
                "{secret} reached a moderator"
            );
        }
        // ... and update_config gets that view back with one real edit.
        let mut incoming: AppConfig = serde_json::from_value(view).unwrap();
        incoming.default_steps = 42;
        crate::config::normalize_config_fields(&mut incoming);
        preserve_config_secrets_for_role(&mut incoming, &current, UserRole::Moderator);

        assert_eq!(incoming.default_steps, 42);
        assert_eq!(incoming.civitai_api_key, current.civitai_api_key);
        assert_eq!(incoming.network_proxy, current.network_proxy);
        assert_eq!(incoming.pip_index_url, current.pip_index_url);
        assert_eq!(incoming.webhook_url, current.webhook_url);
        assert_eq!(incoming.novelai_api_key, current.novelai_api_key);
        assert_eq!(incoming.llm_external_api_key, current.llm_external_api_key);
        assert_eq!(
            incoming.llm_oauth_refresh_token,
            current.llm_oauth_refresh_token
        );
        assert_eq!(
            incoming.gpu_workers[0].auth_token,
            current.gpu_workers[0].auth_token
        );
    }

    #[test]
    fn an_admin_clearing_a_field_it_can_see_still_clears_it() {
        let current = owner_config();
        let mut incoming: AppConfig =
            serde_json::from_value(config_to_client_json(&current, true).unwrap()).unwrap();
        incoming.webhook_url = None;
        preserve_config_secrets_for_role(&mut incoming, &current, UserRole::Admin);
        assert_eq!(incoming.webhook_url, None);
        assert_eq!(incoming.llm_external_api_key, current.llm_external_api_key);
    }

    #[test]
    fn only_the_admin_can_point_the_civitai_key_at_the_environment() {
        let current = owner_config();
        let mut incoming = current.clone();
        incoming.civitai_api_key = Some("env:FAL_KEY".into());
        preserve_config_secrets_for_role(&mut incoming, &current, UserRole::Moderator);
        assert_eq!(incoming.civitai_api_key, current.civitai_api_key);

        let mut incoming = current.clone();
        incoming.civitai_api_key = Some("env:CIVITAI_TOKEN".into());
        preserve_config_secrets_for_role(&mut incoming, &current, UserRole::Admin);
        assert_eq!(
            incoming.civitai_api_key.as_deref(),
            Some("env:CIVITAI_TOKEN")
        );
    }
}
