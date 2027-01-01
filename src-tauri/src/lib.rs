pub mod architectures;
pub mod attention;
pub mod auth;
pub mod backup;
pub mod cloud;
pub mod comfyui;
#[cfg(any(feature = "desktop", feature = "server"))]
pub mod comfyui_snapshot;
#[cfg(any(feature = "desktop", feature = "server"))]
pub mod comfyui_version;
pub mod commands;
pub mod config;
#[cfg(any(feature = "desktop", test))]
pub mod deep_link;
pub mod download;
pub mod eagle;
pub mod error;
pub mod extension_bridge;
pub mod gallery_index;
pub mod http_error;
pub mod http_range;
#[cfg(any(feature = "desktop", feature = "server"))]
pub mod interrogator;
#[cfg(any(feature = "desktop", feature = "server"))]
pub mod interrogator_families;
#[cfg(any(feature = "desktop", feature = "server"))]
pub mod interrogator_ops;
#[cfg(any(feature = "desktop", feature = "server"))]
pub mod interrogator_py;
pub mod jxl;
#[cfg(any(feature = "desktop", feature = "server"))]
pub mod kaloscope;
pub mod key_source;
pub mod lan_discovery;
pub mod lan_firewall;
pub mod lan_upnp;
#[cfg(any(feature = "desktop", test))]
pub mod linked_folders;
pub mod local_media;
pub mod log_buffer;
pub mod mcp;
pub mod media_tools;
pub mod metadata;
pub mod model_hash_cache;
pub mod model_requests;
pub mod notifications;
pub mod novelai;
pub mod novelai_keys;
pub mod output_owners;
#[cfg(any(feature = "desktop", test))]
pub mod package_manager;
#[cfg(any(feature = "desktop", feature = "server"))]
pub mod prompt_assistant;
pub mod related_tags;
#[cfg(any(feature = "desktop", feature = "server"))]
pub mod semantic_search;
#[cfg(feature = "desktop")]
pub mod setup;
pub mod state;
pub mod temp_images;
pub mod templates;
pub mod thumbnail_cache;
pub mod user_prefs;
pub mod user_secrets;
pub mod watermark;
pub mod webserver;
#[cfg(feature = "desktop")]
pub mod webview_rest;

use std::sync::Arc;

use config::load_persisted_config;
use state::AppState;

#[cfg(any(all(feature = "desktop", target_os = "linux"), test))]
fn appimage_gstreamer_registry_path(
    xdg_cache_home: Option<&str>,
    home: Option<&str>,
) -> Option<std::path::PathBuf> {
    let base = xdg_cache_home
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            home.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|h| std::path::PathBuf::from(h).join(".cache"))
        })?;
    Some(
        base.join("mooshieui")
            .join("gstreamer-1.0")
            .join("registry.bin"),
    )
}

/// Isolate GStreamer's plugin registry cache when running inside an AppImage.
///
/// An AppImage built on Ubuntu 22.04 ships GStreamer 1.20 plugins, while newer
/// host distros (Arch, Fedora, Ubuntu 24.04+) have GStreamer 1.24-1.28. Sharing
/// `~/.cache/gstreamer-1.0/registry.x86_64.bin` makes the AppImage read stale host
/// plugin metadata or overwrite the host's registry cache.
#[cfg(all(feature = "desktop", target_os = "linux"))]
fn isolate_appimage_gstreamer_registry() {
    if std::env::var_os("APPIMAGE").is_none() || std::env::var_os("GST_REGISTRY_1_0").is_some() {
        return;
    }
    let xdg = std::env::var("XDG_CACHE_HOME").ok();
    let home = std::env::var("HOME").ok();
    let Some(path) = appimage_gstreamer_registry_path(xdg.as_deref(), home.as_deref()) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::env::set_var("GST_REGISTRY_1_0", &path);
}

/// Fix Wayland rendering in AppImage builds.
///
/// The linuxdeploy GTK plugin sets `GDK_BACKEND=x11` and bundles its own
/// library stubs. On Wayland compositors (especially Arch-based distros like
/// CachyOS), WebKitGTK shows a white screen because the bundled libs don't
/// include `libwayland-client`. We fix this by:
///   1. Removing `GDK_BACKEND=x11` so GTK picks the native Wayland backend.
///   2. Setting `LD_PRELOAD` to the system `libwayland-client.so.0`.
///   3. Re-executing the process with the corrected environment.
///
/// A sentinel env var `_MOOSHIEUI_WAYLAND_FIXED` prevents infinite re-exec.
#[cfg(all(feature = "desktop", target_os = "linux"))]
fn fix_wayland_appimage_env() {
    // Only relevant inside an AppImage on a Wayland session, and only once.
    if std::env::var("APPIMAGE").is_err()
        || std::env::var("WAYLAND_DISPLAY").is_err()
        || std::env::var("_MOOSHIEUI_WAYLAND_FIXED").is_ok()
    {
        return;
    }

    // Search common library paths for the versioned libwayland-client.
    // Arch/CachyOS uses /usr/lib/, Debian/Ubuntu uses the multiarch path,
    // Fedora/RHEL/Nobara uses /usr/lib64/ for the real 64-bit libs and
    // /usr/lib/ for 32-bit multilib compat stubs — check /usr/lib64/ first
    // so Fedora-family systems don't pick up a wrong-ELF-class 32-bit lib.
    let search_paths = [
        "/usr/lib64/libwayland-client.so.0",
        "/usr/lib/x86_64-linux-gnu/libwayland-client.so.0",
        "/usr/lib/libwayland-client.so.0",
        // Unversioned fallback
        "/usr/lib64/libwayland-client.so",
        "/usr/lib/x86_64-linux-gnu/libwayland-client.so",
        "/usr/lib/libwayland-client.so",
    ];

    let wayland_lib = match search_paths
        .iter()
        .find(|p| std::path::Path::new(p).exists())
    {
        Some(path) => *path,
        None => return, // No libwayland-client found; nothing we can do
    };

    // Remove the forced X11 backend so GTK uses native Wayland
    std::env::remove_var("GDK_BACKEND");

    // Prepend to any existing LD_PRELOAD
    let preload = match std::env::var("LD_PRELOAD") {
        Ok(existing) if !existing.is_empty() => format!("{}:{}", wayland_lib, existing),
        _ => wayland_lib.to_string(),
    };
    std::env::set_var("LD_PRELOAD", &preload);
    std::env::set_var("_MOOSHIEUI_WAYLAND_FIXED", "1");

    // Re-exec ourselves with the corrected environment
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return,
    };
    let args: Vec<String> = std::env::args().skip(1).collect();

    use std::os::unix::process::CommandExt;
    let err = std::process::Command::new(&exe).args(&args).exec();
    // exec() only returns on error
    eprintln!("Failed to re-exec for Wayland fix: {}", err);
}

/// A fixed set of worker threads for `thumbnail://` decodes.
///
/// Each thumbnail request is a full image decode plus a WebP encode, and the
/// gallery grid requests hundreds at once. A thread per request made that
/// hundreds of concurrent decodes; this caps it at a few, and the rest wait in
/// the queue.
#[cfg(any(feature = "desktop", test))]
mod thumbnail_pool {
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    type Job = Box<dyn FnOnce() + Send + 'static>;

    /// Workers for the shared pool: one per core, at least 2 and at most 6.
    fn worker_count() -> usize {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 6)
    }

    pub(crate) struct Pool {
        sender: mpsc::Sender<Job>,
    }

    impl Pool {
        pub(crate) fn new(workers: usize) -> Self {
            let (sender, receiver) = mpsc::channel::<Job>();
            let receiver = Arc::new(Mutex::new(receiver));
            for i in 0..workers.max(1) {
                let receiver = Arc::clone(&receiver);
                let spawned = std::thread::Builder::new()
                    .name(format!("thumbnail-{i}"))
                    .spawn(move || loop {
                        // Hold the lock only to take a job, never to run one.
                        let job = match receiver.lock() {
                            Ok(guard) => guard.recv(),
                            Err(poisoned) => poisoned.into_inner().recv(),
                        };
                        let Ok(job) = job else {
                            return;
                        };
                        // A panicking job must not take its worker with it.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    });
                if let Err(e) = spawned {
                    log::warn!("thumbnail worker {i} failed to start: {e}");
                }
            }
            Self { sender }
        }

        pub(crate) fn execute(&self, job: impl FnOnce() + Send + 'static) {
            if let Err(mpsc::SendError(job)) = self.sender.send(Box::new(job)) {
                // No worker could be started at all: fall back to running it
                // on a thread of its own rather than never answering.
                std::thread::spawn(job);
            }
        }
    }

    /// Queue a job on the shared thumbnail pool.
    #[cfg(feature = "desktop")]
    pub(crate) fn submit(job: impl FnOnce() + Send + 'static) {
        static POOL: std::sync::OnceLock<Pool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| Pool::new(worker_count())).execute(job);
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        #[test]
        fn never_runs_more_jobs_at_once_than_it_has_workers() {
            let pool = Pool::new(3);
            let active = Arc::new(AtomicUsize::new(0));
            let peak = Arc::new(AtomicUsize::new(0));
            let (done_tx, done_rx) = mpsc::channel();
            for _ in 0..24 {
                let (active, peak, done_tx) = (active.clone(), peak.clone(), done_tx.clone());
                pool.execute(move || {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(5));
                    active.fetch_sub(1, Ordering::SeqCst);
                    done_tx.send(()).unwrap();
                });
            }
            for _ in 0..24 {
                done_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            let peak = peak.load(Ordering::SeqCst);
            assert!(peak <= 3, "peak concurrency {peak}");
            assert!(peak >= 1);
        }

        #[test]
        fn a_panicking_job_does_not_shrink_the_pool() {
            let pool = Pool::new(1);
            pool.execute(|| panic!("decode blew up"));
            let (tx, rx) = mpsc::channel();
            pool.execute(move || tx.send(42).unwrap());
            assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), 42);
        }

        #[test]
        fn worker_count_is_bounded() {
            assert!((2..=6).contains(&worker_count()));
        }
    }
}

#[cfg(feature = "desktop")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    use tauri::{Manager, RunEvent};
    use tauri_plugin_deep_link::DeepLinkExt;

    // Enable Rust log output in desktop mode. A ring-buffer logger is used
    // (instead of plain env_logger) so the diagnostics export can include
    // recent Rust-side logs even when the user has no dev console access.
    log_buffer::init();

    // Fix WebKitGTK scroll jank and rendering glitches on NVIDIA + Wayland.
    // The DMA-BUF renderer is broken with NVIDIA proprietary drivers.
    #[cfg(target_os = "linux")]
    {
        if std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").is_err() {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
        isolate_appimage_gstreamer_registry();
        fix_wayland_appimage_env();
    }

    let config = load_persisted_config();
    let browser_mode = config.browser_mode;
    let ui_server_port = config.ui_server_port;
    let lan_enabled = config.lan_enabled;

    let app_state = Arc::new(AppState::new(config));

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            deep_link::focus_main_window(app);
            deep_link::handle_incoming_urls(app, argv.iter().skip(1));
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .manage(app_state)
        .manage(deep_link::PendingDeepLink::new())
        .setup(move |_app| {
            // Last session's export temp files are dead weight.
            commands::video_export::sweep_export_temp_dir();

            // Clean up and create temp image directory
            temp_images::init();

            // Start the shared cleanup reactors unconditionally so workers
            // get released after each prompt completes, even in pure Tauri
            // desktop mode where the embedded web server is not started.
            {
                let shared_state: Arc<AppState> = _app.state::<Arc<AppState>>().inner().clone();
                webserver::spawn_prompt_cleanup_reactor(shared_state.clone());
                webserver::spawn_stuck_worker_watchdog(shared_state.clone());
                comfyui::idle_unload::spawn(shared_state);
            }

            // Store the AppHandle so the web server can show/hide the window later.
            {
                let shared_state: Arc<AppState> = _app.state::<Arc<AppState>>().inner().clone();
                let handle = _app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    media_tools::start(shared_state.clone());
                    *shared_state.app_handle.lock().await = Some(handle);
                    // Opt-in local MCP server; a no-op unless Settings turned it on.
                    mcp::sync(shared_state.clone()).await;
                    // Opt-in local browser extension bridge; a no-op unless Settings turned it on.
                    extension_bridge::sync(shared_state).await;
                });
            }

            // Move an existing install's uv and venv CA bundle up to the pinned
            // versions (setup itself only ever downloads uv once).
            {
                let shared_state: Arc<AppState> = _app.state::<Arc<AppState>>().inner().clone();
                tauri::async_runtime::spawn(setup::refresh_python_tooling(
                    _app.handle().clone(),
                    shared_state,
                ));
            }

            // In browser mode: hide the window, start web server, open browser
            if browser_mode {
                use tauri::Manager;
                if let Some(main_window) = _app.get_webview_window("main") {
                    let _ = main_window.hide();
                }

                // Share the same AppState between Tauri and the web server
                let shared_state: Arc<AppState> = _app.state::<Arc<AppState>>().inner().clone();

                let state_for_server = shared_state.clone();
                // Bind synchronously so we know the actual port (it may have
                // fallen back from `ui_server_port` if that port was in use).
                let actual_port = tauri::async_runtime::block_on(async move {
                    let (p, _handle) =
                        webserver::start_server(state_for_server, ui_server_port, lan_enabled)
                            .await;
                    p
                });
                // Only start heartbeat watchdog in single-user browser mode.
                // With LAN access enabled, multiple users may connect and we
                // must NOT shut down when one browser tab closes.
                if !lan_enabled {
                    let state_for_watchdog = shared_state.clone();
                    tauri::async_runtime::spawn(async move {
                        // 120s: browsers throttle background setInterval to ~1 min;
                        // we need a timeout well above that to avoid killing the
                        // process while generation is running in a background tab.
                        webserver::start_heartbeat_watchdog(state_for_watchdog, 120);
                    });
                }

                // Open the default browser
                let url = format!("http://127.0.0.1:{}", actual_port);
                log::info!("Opening browser at {}", url);
                let _ = open::that(&url);
            } else {
                // App mode with LAN access on: serve the browser UI to other
                // devices while the owner keeps using this window. No
                // heartbeat watchdog (the window, not a tab, owns the process)
                // and no browser tab is opened.
                if lan_enabled {
                    let shared_state: Arc<AppState> = _app.state::<Arc<AppState>>().inner().clone();
                    shared_state
                        .app_mode_active
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    tauri::async_runtime::spawn(async move {
                        let (port, _handle) =
                            webserver::start_server(shared_state, ui_server_port, true).await;
                        log::info!("LAN web server started in app mode on port {}", port);
                    });
                }

                // Normal app mode — configure WebView
                #[cfg(target_os = "linux")]
                {
                    use tauri::Manager;
                    if let Some(main_window) = _app.get_webview_window("main") {
                        let _ = main_window.with_webview(|webview| {
                            use webkit2gtk::WebViewExt;
                            if let Some(settings) = webview.inner().settings() {
                                use webkit2gtk::SettingsExt;
                                settings.set_enable_smooth_scrolling(true);
                                settings.set_enable_page_cache(true);
                                settings.set_hardware_acceleration_policy(
                                    webkit2gtk::HardwareAccelerationPolicy::Always,
                                );
                                settings.set_enable_developer_extras(true);
                            }
                        });
                    }
                }
            }

            #[cfg(any(target_os = "linux", all(debug_assertions, windows)))]
            {
                if let Err(e) = _app.deep_link().register_all() {
                    log::warn!("[deep-link] Failed to register URI schemes: {e}");
                }
            }

            {
                let handle = _app.handle().clone();
                _app.deep_link().on_open_url(move |event| {
                    let urls: Vec<String> =
                        event.urls().into_iter().map(|u| u.to_string()).collect();
                    deep_link::handle_incoming_urls(&handle, urls);
                });
            }

            {
                let mut cold_urls: Vec<String> = _app
                    .deep_link()
                    .get_current()
                    .ok()
                    .flatten()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|u| u.to_string())
                    .collect();
                if cold_urls.is_empty() {
                    cold_urls.extend(std::env::args().skip(1));
                }
                deep_link::handle_incoming_urls(_app.handle(), cold_urls);
            }

            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("thumbnail", |ctx, request, responder| {
            let _app_handle = ctx.app_handle().clone();
            // Decoded on a small fixed pool, not a thread per request: opening
            // a large gallery fires hundreds of these at once, each a full
            // image decode. Requests queue and are answered as workers free up.
            thumbnail_pool::submit(move || {
                let uri = request.uri().to_string();
                // URL format varies by platform:
                //   macOS/Linux: thumbnail://localhost/{filename}?size={max_size}
                //   Windows:     https://thumbnail.localhost/{filename}?size={max_size}
                let path = uri
                    .strip_prefix("https://thumbnail.localhost/")
                    .or_else(|| uri.strip_prefix("http://thumbnail.localhost/"))
                    .or_else(|| uri.strip_prefix("thumbnail://localhost/"))
                    .or_else(|| uri.strip_prefix("thumbnail:///"))
                    .unwrap_or("");
                let (filename_encoded, query) = path.split_once('?').unwrap_or((path, ""));
                let filename = percent_encoding::percent_decode_str(filename_encoded)
                    .decode_utf8()
                    .map(|s| s.into_owned())
                    .unwrap_or_else(|_| filename_encoded.to_string());
                let max_size: u32 = query
                    .split('&')
                    .find_map(|p| p.strip_prefix("size="))
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(256);

                let gallery_dir = match config::gallery_dir() {
                    Some(d) => d,
                    None => {
                        responder.respond(
                            tauri::http::Response::builder()
                                .status(500)
                                .body(b"No app data dir".to_vec())
                                .unwrap(),
                        );
                        return;
                    }
                };

                let thumbnail = if linked_folders::is_token(&filename) {
                    commands::api::resolve_desktop_gallery_path(&gallery_dir, &filename)
                        .map_err(|e| format!("Read failed: {}", e))
                        .and_then(|path| commands::api::generate_thumbnail_at(&path, max_size))
                } else {
                    commands::api::generate_thumbnail(&gallery_dir, &filename, max_size)
                };
                match thumbnail {
                    Ok(data) => {
                        responder.respond(
                            tauri::http::Response::builder()
                                .status(200)
                                .header("Content-Type", "image/webp")
                                .header(
                                    "Cache-Control",
                                    thumbnail_cache::cache_control_for_query(query),
                                )
                                .body(data)
                                .unwrap(),
                        );
                    }
                    Err(e) => {
                        log::warn!("Thumbnail generation failed for '{}': {}", filename, e);
                        responder.respond(
                            tauri::http::Response::builder()
                                .status(404)
                                .body(format!("Thumbnail error: {}", e).into_bytes())
                                .unwrap(),
                        );
                    }
                }
            });
        })
        .register_asynchronous_uri_scheme_protocol("gallery", |ctx, request, responder| {
            let _app_handle = ctx.app_handle().clone();
            let range_header = request
                .headers()
                .get("range")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            std::thread::spawn(move || {
                let uri = request.uri().to_string();
                // URL format varies by platform:
                //   macOS/Linux: gallery://localhost/{filename}
                //   Windows:     https://gallery.localhost/{filename}
                let path = uri
                    .strip_prefix("https://gallery.localhost/")
                    .or_else(|| uri.strip_prefix("http://gallery.localhost/"))
                    .or_else(|| uri.strip_prefix("gallery://localhost/"))
                    .or_else(|| uri.strip_prefix("gallery:///"))
                    .unwrap_or("");
                let (filename_encoded, _query) = path.split_once('?').unwrap_or((path, ""));
                let filename = percent_encoding::percent_decode_str(filename_encoded)
                    .decode_utf8()
                    .map(|s| s.into_owned())
                    .unwrap_or_else(|_| filename_encoded.to_string());

                if !commands::api::is_single_safe_filename(&filename) {
                    responder.respond(
                        tauri::http::Response::builder()
                            .status(400)
                            .body(b"Invalid filename".to_vec())
                            .unwrap(),
                    );
                    return;
                }

                let gallery_dir = match config::gallery_dir() {
                    Some(d) => d,
                    None => {
                        responder.respond(
                            tauri::http::Response::builder()
                                .status(500)
                                .body(b"No gallery dir".to_vec())
                                .unwrap(),
                        );
                        return;
                    }
                };

                let file_path =
                    match commands::api::resolve_desktop_gallery_path(&gallery_dir, &filename) {
                        Ok(p) => p,
                        Err(e) => {
                            log::warn!("Gallery image read failed for '{}': {}", filename, e);
                            responder.respond(
                                tauri::http::Response::builder()
                                    .status(404)
                                    .body(b"Not found".to_vec())
                                    .unwrap(),
                            );
                            return;
                        }
                    };
                if filename.to_ascii_lowercase().ends_with(".mp4") {
                    let mut file = match std::fs::File::open(&file_path) {
                        Ok(f) => f,
                        Err(_) => {
                            responder.respond(
                                tauri::http::Response::builder()
                                    .status(404)
                                    .body(Vec::new())
                                    .unwrap(),
                            );
                            return;
                        }
                    };
                    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
                    match range_header
                        .as_deref()
                        .and_then(|h| crate::http_range::parse(h, len))
                    {
                        Some((start, end)) => {
                            use std::io::{Read, Seek, SeekFrom};
                            let mut buf = vec![0u8; (end - start + 1) as usize];
                            let ok = file.seek(SeekFrom::Start(start)).is_ok()
                                && file.read_exact(&mut buf).is_ok();
                            if !ok {
                                responder.respond(
                                    tauri::http::Response::builder()
                                        .status(500)
                                        .body(Vec::new())
                                        .unwrap(),
                                );
                                return;
                            }
                            responder.respond(
                                tauri::http::Response::builder()
                                    .status(206)
                                    .header("Content-Type", "video/mp4")
                                    .header("Accept-Ranges", "bytes")
                                    .header("Content-Range", format!("bytes {start}-{end}/{len}"))
                                    .header("Content-Length", (end - start + 1).to_string())
                                    .header("Cache-Control", "no-cache")
                                    .body(buf)
                                    .unwrap(),
                            );
                        }
                        None => {
                            // No Range header: hand back a bounded first chunk,
                            // not the whole file. The Tauri custom-protocol
                            // responder takes an owned Vec<u8> and cannot
                            // stream, and a 15 s H3 mp4 can be hundreds of MB.
                            // Players follow the 206 with real Range requests,
                            // which the arm above serves.
                            use std::io::Read;
                            if len == 0 {
                                responder.respond(
                                    tauri::http::Response::builder()
                                        .status(200)
                                        .header("Content-Type", "video/mp4")
                                        .header("Accept-Ranges", "bytes")
                                        .header("Content-Length", "0")
                                        .header("Cache-Control", "no-cache")
                                        .body(Vec::new())
                                        .unwrap(),
                                );
                                return;
                            }
                            let end = (crate::http_range::OPEN_END_CHUNK - 1).min(len - 1);
                            let mut buf = vec![0u8; (end + 1) as usize];
                            if file.read_exact(&mut buf).is_err() {
                                responder.respond(
                                    tauri::http::Response::builder()
                                        .status(500)
                                        .body(Vec::new())
                                        .unwrap(),
                                );
                                return;
                            }
                            let partial = end + 1 < len;
                            let mut builder = tauri::http::Response::builder()
                                .status(if partial { 206 } else { 200 })
                                .header("Content-Type", "video/mp4")
                                .header("Accept-Ranges", "bytes")
                                .header("Content-Length", (end + 1).to_string())
                                .header("Cache-Control", "no-cache");
                            if partial {
                                builder =
                                    builder.header("Content-Range", format!("bytes 0-{end}/{len}"));
                            }
                            responder.respond(builder.body(buf).unwrap());
                        }
                    }
                    return;
                }
                match std::fs::read(&file_path) {
                    Ok(data) => {
                        // Detect content type from extension
                        let content_type = if filename.ends_with(".webp") {
                            "image/webp"
                        } else if filename.ends_with(".jpg") || filename.ends_with(".jpeg") {
                            "image/jpeg"
                        } else {
                            "image/png"
                        };
                        responder.respond(
                            tauri::http::Response::builder()
                                .status(200)
                                .header("Content-Type", content_type)
                                .header("Cache-Control", "no-cache")
                                .body(data)
                                .unwrap(),
                        );
                    }
                    Err(e) => {
                        log::warn!("Gallery image read failed for '{}': {}", filename, e);
                        responder.respond(
                            tauri::http::Response::builder()
                                .status(404)
                                .body(format!("Not found: {}", e).into_bytes())
                                .unwrap(),
                        );
                    }
                }
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::server::start_comfyui,
            commands::server::stop_comfyui,
            commands::server::kill_port_process,
            commands::server::check_server_health,
            commands::api::get_models,
            commands::api::list_model_architectures,
            commands::api::get_samplers,
            commands::api::get_embeddings,
            commands::api::get_gpu_workers,
            commands::api::test_remote_worker,
            commands::colab::parse_colab_pairing,
            commands::colab::get_colab_worker_status,
            commands::colab::set_colab_idle_timeout,
            commands::colab::stop_colab_worker,
            commands::api::reconnect_gpu_worker,
            commands::api::get_queue,
            commands::api::get_history,
            commands::api::recover_prompt_outputs,
            commands::api::interrupt_generation,
            commands::api::clear_all_queues,
            commands::api::delete_queue_item,
            commands::api::reorder_queue_item,
            commands::api::upload_image,
            commands::api::upload_image_bytes,
            commands::api::get_output_image,
            commands::api::get_client_id,
            commands::api::download_model,
            commands::api::resolve_download_filename,
            commands::api::cancel_download,
            commands::api::get_model_install_dirs,
            commands::api::list_model_files,
            commands::api::list_model_folders,
            commands::api::create_model_folder,
            commands::api::delete_model_file,
            commands::api::move_model_file,
            commands::api::open_directory,
            commands::api::save_image_file,
            commands::api::save_text_file,
            commands::api::embed_image_metadata_bytes,
            commands::api::save_to_gallery,
            commands::api::related_tags,
            commands::api::eagle_status,
            commands::api::send_to_eagle,
            commands::api::save_to_gallery_bytes,
            commands::api::save_to_gallery_temp,
            commands::api::list_gallery_images,
            commands::api::list_gallery_image_entries,
            commands::api::find_gallery_visual_duplicates,
            commands::api::copy_gallery_file_to,
            commands::api::load_gallery_image,
            commands::api::load_gallery_image_display,
            commands::api::load_gallery_image_png,
            commands::api::read_temp_image,
            commands::api::get_gallery_image_path,
            commands::api::delete_gallery_image,
            commands::api::rename_gallery_image,
            commands::api::copy_image_to_clipboard,
            commands::api::copy_bytes_to_clipboard,
            commands::api::copy_gallery_image_to_clipboard,
            commands::api::find_model_by_hash,
            commands::api::hash_model_file,
            commands::api::civitai_lookup_hash,
            commands::api::civitai_lookup_image,
            commands::api::save_model_sidecar_thumbnail,
            commands::api::cdn_proxy_fetch,
            commands::api::cdn_proxy_fetch_bytes,
            commands::api::animadex_proxy_fetch,
            commands::api::civitai_search_models,
            commands::api::civitai_get_model,
            commands::api::civitai_list_architectures,
            commands::huggingface::search_huggingface_models,
            commands::huggingface::list_huggingface_repo_files,
            commands::huggingface::set_hf_token,
            commands::huggingface::has_hf_token,
            commands::api::read_modelspec,
            commands::api::detect_model_kind,
            commands::api::detect_h3_video_loras,
            commands::api::get_lora_civitai_info,
            commands::api::get_checkpoint_civitai_info,
            commands::api::read_image_metadata,
            commands::api::read_image_metadata_bytes,
            commands::api::read_image_metadata_path,
            commands::api::fetch_release_notes,
            commands::api::import_image_directory,
            commands::api::export_logs,
            commands::api::get_logs,
            commands::api::check_node_available,
            commands::api::is_custom_node_installed,
            commands::api::install_custom_node,
            commands::api::is_rife_installed,
            commands::api::install_rife,
            commands::api::is_h3_turbo_installed,
            commands::api::install_h3_turbo,
            commands::api::is_h3_teacache_installed,
            commands::api::install_h3_teacache,
            commands::api::get_h3_vdn_status,
            commands::api::install_h3_vdn,
            commands::api::install_pip_package,
            commands::api::check_python_import,
            commands::websocket::connect_ws,
            commands::websocket::disconnect_ws,
            commands::workflow::generate,
            commands::workflow::generate_controlnet_preprocessor_preview,
            commands::novelai::novelai_augment,
            commands::novelai::novelai_generate,
            commands::novelai::novelai_subscription,
            commands::novelai::novelai_cutout_reference,
            commands::novelai::novelai_stitch_character_prs,
            commands::novelai::novelai_cancel_stitch_pr,
            commands::novelai::novelai_take_stitch_pr_result,
            commands::novelai::set_novelai_api_key,
            commands::novelai::list_novelai_keys,
            commands::novelai::save_novelai_key,
            commands::novelai::delete_novelai_key,
            commands::novelai::use_novelai_key,
            commands::cloud::set_cloud_api_key,
            commands::cloud::cloud_key_status,
            commands::config::api_key_env_status,
            commands::cloud::elevenlabs_subscription,
            commands::cloud::elevenlabs_list_voices,
            commands::cloud::elevenlabs_design_voice,
            commands::cloud::elevenlabs_save_voice,
            commands::cloud::elevenlabs_delete_voice,
            commands::cloud::scene_estimate_takes,
            commands::cloud::scene_render_take,
            commands::cloud::scene_load_take,
            commands::cloud::scene_video_capabilities,
            commands::cloud::scene_plan,
            commands::cloud::scene_generate,
            commands::cloud::scene_resume_jobs,
            commands::cloud::scene_keyframe,
            commands::cloud::scene_estimate_alignment,
            commands::cloud::scene_align_takes,
            commands::cloud::scene_clip_info,
            commands::cloud::scene_upgrade_draft,
            commands::cloud::scene_exact_voice,
            commands::cloud::scene_generate_sfx,
            commands::cloud::scene_list_sfx,
            commands::cloud::scene_load_sfx,
            commands::cloud::scene_delete_sfx,
            commands::cloud::check_comfy_credits_status,
            commands::cloud::comfy_video_generate,
            commands::cloud::comfy_image_generate,
            commands::config::get_config,
            commands::config::app_package_manager,
            commands::config::update_config,
            commands::mcp::get_mcp_status,
            commands::watermark::get_watermark_status,
            commands::watermark::prepare_watermark,
            commands::mcp::set_mcp_settings,
            commands::mcp::regenerate_mcp_token,
            commands::extension_bridge::get_extension_bridge_status,
            commands::extension_bridge::set_extension_bridge_settings,
            commands::extension_bridge::regenerate_extension_bridge_token,
            commands::config::get_user_prefs,
            commands::config::save_user_prefs,
            commands::backup::export_backup_zip,
            commands::backup::inspect_backup_zip,
            commands::backup::apply_backup_admin_data,
            commands::config::get_gallery_path,
            commands::config::set_gallery_path,
            commands::config::switch_to_browser_mode,
            commands::config::lan_admin,
            commands::interrogator::interrogate_image,
            commands::interrogator::interrogate_image_path,
            commands::interrogator::interrogate_gallery_image,
            commands::interrogator::interrogate_clipboard,
            commands::interrogator::list_interrogator_models,
            commands::interrogator::delete_interrogator_model,
            commands::interrogator::add_custom_interrogator_model,
            commands::interrogator::remove_custom_interrogator_model,
            commands::interrogator::tagger_interrogate,
            commands::interrogator::tagger_detect_artists,
            commands::interrogator::tagger_download_model,
            commands::interrogator::tagger_unload_models,
            commands::interrogator::tagger_python_status,
            commands::interrogator::tagger_export_batch_zip,
            commands::interrogator::tagger_booru_artist_info,
            commands::interrogator::tagger_booru_artist_preview,
            commands::semantic::semantic_status,
            commands::semantic::semantic_download_model,
            commands::semantic::semantic_start_index,
            commands::semantic::semantic_cancel_index,
            commands::semantic::semantic_search_text,
            commands::semantic::semantic_search_image,
            commands::semantic::semantic_image_map,
            commands::prompt_assistant::detect_llm_hardware,
            commands::prompt_assistant::list_llm_catalog,
            commands::prompt_assistant::llm_status,
            commands::prompt_assistant::lookup_prompt_rag,
            commands::prompt_assistant::download_llm_model,
            commands::prompt_assistant::delete_llm_model,
            commands::prompt_assistant::unload_llm,
            commands::prompt_assistant::enhance_prompt,
            commands::prompt_assistant::compose_prompt,
            commands::prompt_assistant::get_llm_provider,
            commands::prompt_assistant::set_llm_provider,
            commands::prompt_assistant::set_llm_api_key,
            commands::prompt_assistant::set_llm_model,
            commands::prompt_assistant::set_llm_fallback_models,
            commands::prompt_assistant::set_llm_base_url,
            commands::prompt_assistant::list_external_llm_models,
            commands::prompt_assistant::connect_llm_oauth,
            commands::prompt_assistant::cancel_llm_oauth,
            commands::prompt_assistant::set_llm_xai_client,
            commands::prompt_assistant::get_llm_presets,
            commands::prompt_assistant::apply_openrouter_preset,
            commands::prompt_assistant::check_openrouter_key_status,
            commands::prompt_assistant::set_llm_external_enabled,
            commands::prompt_assistant::call_external_llm,
            commands::prompt_assistant::cancel_llm_request,
            commands::prompt_assistant::describe_image,
            commands::api::fetch_cached_image,
            commands::api::read_clipboard_image,
            commands::api::upload_audio_bytes,
            commands::api::get_gpu_stats,
            commands::api::check_attention_backend,
            commands::api::get_compute_capability,
            commands::api::install_attention_backend,
            setup::check_setup,
            setup::detect_gpu,
            setup::run_setup,
            setup::get_install_path,
            setup::detect_model_directories,
            setup::move_installation,
            setup::get_comfyui_version,
            setup::update_comfyui,
            setup::get_comfyui_snapshots,
            setup::rollback_comfyui,
            commands::video_export::export_video_animation,
            commands::video_export::probe_video_export,
            commands::video_export::extract_video_frame,
            commands::video_export::concat_gallery_videos,
            commands::video_export::copy_file_to_clipboard,
            commands::video_export::copy_file_to,
            commands::video_interpolate::interpolate_video,
            commands::video_deflicker::deflicker_video,
            commands::video_drafts::get_h3_upscaler_status,
            commands::video_drafts::install_h3_upscaler,
            commands::video_drafts::get_video_draft_status,
            commands::video_drafts::refine_video_draft,
            commands::video_drafts::retake_video_draft,
            commands::video_drafts::delete_video_draft,
            commands::music::get_music_capabilities,
            commands::music_review::get_music_review_capabilities,
            commands::music_review::transcribe_music_review,
            commands::music_review::hash_music_review_audio,
            commands::music_cover::get_cover_capabilities,
            commands::music_cover::transcribe_music_cover,
            commands::music_cover::get_cover_transcription,
            commands::music_link::get_music_link_capabilities,
            commands::music_link::prepare_music_link_tools,
            commands::music_link::import_music_link,
            commands::music_link::get_music_link_import,
            commands::music_reference::search_music_reference,
            commands::music_audio_style::get_music_audio_style_capabilities,
            commands::music_audio_style::analyze_music_audio_style,
            commands::music_audio_style::get_music_audio_style,
            commands::music_audio_style::measure_music_loudness,
            commands::music_reference::get_music_reference,
            commands::music::generate_music,
            commands::music::transcribe_music_native,
            commands::music::get_music_status,
            commands::music::load_music_audio,
            commands::music::upload_music_audio,
            commands::music::save_music_audio,
            commands::wildcards::list_wildcards,
            commands::wildcards::save_wildcard,
            commands::wildcards::delete_wildcard,
            commands::splat::get_splat_capabilities,
            commands::splat::generate_splat,
            commands::splat::get_splat_status,
            commands::splat::load_splat_ply,
            commands::splat::save_splat_file,
            commands::mesh3d::get_mesh_capabilities,
            commands::mesh3d::generate_mesh,
            commands::mesh3d::get_mesh_status,
            commands::mesh3d::load_mesh_glb,
            commands::mesh3d::save_mesh_file,
            commands::sam3::sam3_segment_image,
            commands::bg_removal::get_bg_removal_status,
            commands::bg_removal::remove_background_image,
            commands::music::save_music_file,
            commands::api::save_video_to_gallery_manual,
            commands::api::civitai_bulk_scan,
            commands::api::civitai_bulk_scan_cancel,
            webview_rest::set_ui_resting,
            deep_link::take_pending_deep_link,
            local_media::get_local_video_server,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| {
        if let RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Resized(_),
            ..
        } = &event
        {
            if let Some(window) = app_handle.get_webview_window(label) {
                webview_rest::sync_minimized(&window);
            }
        }
        if let RunEvent::ExitRequested { .. } = event {
            let state = app_handle.state::<Arc<AppState>>();
            let _ = tauri::async_runtime::block_on(tokio::time::timeout(
                std::time::Duration::from_secs(5),
                async {
                    tokio::join!(
                        media_tools::shutdown(&state),
                        mcp::shutdown(),
                        extension_bridge::shutdown(),
                        local_media::shutdown(),
                        prompt_assistant::companion::shutdown(),
                        commands::music_link::shutdown(&state),
                        commands::music_audio_style::shutdown(&state),
                        lan_upnp::shutdown(),
                        // Always stop the prompt-assistant llama-server on exit — it is never
                        // meant to outlive the app, regardless of keep_alive.
                        state.prompt_assistant.server.unload(),
                    );
                },
            ));
            state.output_owners.flush();
            let keep_alive = state
                .config
                .try_read()
                .map(|config| config.keep_alive)
                .unwrap_or(false);
            if !keep_alive {
                crate::comfyui::process::stop_comfyui_process_blocking(&state);
            } else {
                log::info!("Keeping ComfyUI running (keep_alive=true)");
            }
        }
    });
}

#[cfg(test)]
mod appimage_tests {
    use super::appimage_gstreamer_registry_path;
    use std::path::PathBuf;

    #[test]
    fn appimage_gstreamer_registry_path_prefers_xdg_cache_then_home() {
        assert_eq!(
            appimage_gstreamer_registry_path(Some("/tmp/xdg-cache"), Some("/home/alice")),
            Some(PathBuf::from(
                "/tmp/xdg-cache/mooshieui/gstreamer-1.0/registry.bin"
            ))
        );
        assert_eq!(
            appimage_gstreamer_registry_path(Some("   "), Some("/home/alice")),
            Some(PathBuf::from(
                "/home/alice/.cache/mooshieui/gstreamer-1.0/registry.bin"
            ))
        );
        assert_eq!(
            appimage_gstreamer_registry_path(None, Some("/home/alice")),
            Some(PathBuf::from(
                "/home/alice/.cache/mooshieui/gstreamer-1.0/registry.bin"
            ))
        );
        assert_eq!(appimage_gstreamer_registry_path(None, None), None);
        assert_eq!(appimage_gstreamer_registry_path(Some(""), Some("")), None);
    }
}
