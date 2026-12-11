//! Headless MooshieUI server — no Tauri, no GUI.
//!
//! Serves the Svelte frontend via axum, manages ComfyUI as a child process,
//! and relays WebSocket events to SSE clients. Designed for Docker / K8s.

use std::sync::Arc;

use comfyui_desktop_lib::auth::AuthState;
use comfyui_desktop_lib::comfyui::{nodes, process, websocket};
use comfyui_desktop_lib::config::load_persisted_config;
use comfyui_desktop_lib::state::AppState;
use comfyui_desktop_lib::{temp_images, webserver};

#[tokio::main]
async fn main() {
    comfyui_desktop_lib::log_buffer::init();

    log::info!("MooshieUI Server starting...");

    let config = load_persisted_config();
    let port = config.ui_server_port;
    let auto_start = config.auto_start;
    let state = Arc::new(AppState::new(config));

    // Seed admin account from env vars if provided and not already created.
    // Usage: MOOSHIEUI_ADMIN_USER=blob MOOSHIEUI_ADMIN_PASS=secret
    let admin_user = std::env::var("MOOSHIEUI_ADMIN_USER").ok();
    let admin_pass = std::env::var("MOOSHIEUI_ADMIN_PASS").ok();

    match (&admin_user, &admin_pass) {
        (Some(user), Some(pass)) if !user.trim().is_empty() && pass.len() >= 4 => {
            // Refuse the placeholder passwords the shipped docker-compose.yml
            // and deploy/k8s/secret.yaml carry: they must not be accepted even with a
            // forced-change flag because the account would be reachable with a
            // known credential the moment it is created.
            if is_placeholder_password(pass) {
                log::error!("============================================================");
                log::error!(
                    "  MOOSHIEUI_ADMIN_PASS is set to the placeholder '{}'.",
                    pass
                );
                log::error!("  This default password is not accepted for security reasons.");
                log::error!("  Set a strong unique password in your .env / Kubernetes secret");
                log::error!("  and restart the server. No admin account was created.");
                log::error!("============================================================");
            } else {
                let auth = AuthState::new();
                match auth.create_account_ex(user, pass, false) {
                    Ok(()) => {
                        // Promote to admin so they have full access remotely.
                        let _ = auth.set_account_role(user, "admin");
                        log::info!("Created admin account '{}' from environment", user);
                    }
                    Err(e) if e.contains("already exists") => {
                        log::debug!("Admin account '{}' already exists, skipping", user);
                    }
                    Err(e) => {
                        log::error!("Failed to create admin account: {}", e);
                    }
                }
            }
        }
        (Some(_), Some(pass)) if pass.len() < 4 => {
            log::error!(
                "MOOSHIEUI_ADMIN_PASS is set but too short ({} chars, minimum 4). \
                 No admin account was created — you will be locked out!",
                pass.len()
            );
            std::process::exit(1);
        }
        (Some(_), None) | (None, Some(_)) => {
            log::error!(
                "Both MOOSHIEUI_ADMIN_USER and MOOSHIEUI_ADMIN_PASS must be set together. \
                 No admin account was created — you will be locked out!"
            );
            std::process::exit(1);
        }
        _ => {
            // Neither env var set — desktop mode or pre-existing accounts.
            log::debug!("No admin env vars set, skipping admin seeding");
        }
    }

    // Clean up and create temp image directory
    temp_images::init();
    comfyui_desktop_lib::media_tools::start(state.clone());
    comfyui_desktop_lib::comfyui::idle_unload::spawn(state.clone());
    // Opt-in local MCP server; a no-op unless mcp.json enables it.
    comfyui_desktop_lib::mcp::sync(state.clone()).await;
    // Opt-in local browser extension bridge; a no-op unless extension_bridge.json enables it.
    comfyui_desktop_lib::extension_bridge::sync(state.clone()).await;

    // Start the web server (always LAN-enabled in server mode)
    let server_state = state.clone();
    let (actual_port, server_handle) = webserver::start_server(server_state, port, true).await;

    log::info!("Web server listening on 0.0.0.0:{}", actual_port);

    // Auto-start ComfyUI if configured
    if auto_start {
        let configured_worker_mode = {
            let config = state.config.read().await;
            process::uses_configured_gpu_workers(&config)
        };

        if configured_worker_mode {
            // Explicit GPU worker mode: start all configured workers, even one.
            log::info!(
                "Auto-starting ComfyUI on {} configured GPU worker(s)...",
                state.gpu_manager.workers_snapshot().len()
            );
            let results = process::start_all_workers(&state).await;
            for (wid, res) in &results {
                if let Err(e) = res {
                    log::error!("Worker {} failed to start: {}", wid, e);
                }
            }

            // Wait for all workers to become ready (in parallel)
            process::wait_all_workers_ready(&state, 120).await;

            // Connect WebSocket for each ready worker
            let mut ready_any = false;
            for worker in state.gpu_manager.workers_snapshot() {
                let status = *worker.status.read().await;
                if status == comfyui_desktop_lib::comfyui::gpu_manager::WorkerStatus::Idle {
                    ready_any = true;
                    let event_tx = state.event_tx.clone();
                    if let Err(e) =
                        websocket::connect_websocket_for_worker(&state, &worker, event_tx).await
                    {
                        log::error!("Worker {} WebSocket failed: {}", worker.id, e);
                    }
                }
            }

            if ready_any {
                state.broadcast("comfyui:server_ready", serde_json::json!(null));
            } else {
                let err_str = "No configured GPU workers became ready".to_string();
                log::error!("{}", err_str);
                let port = state.config.read().await.server_port;
                state.broadcast(
                    "comfyui:server_error",
                    nodes::server_error_payload(&err_str, port),
                );
            }
        } else {
            // Single-worker mode (backward compat)
            log::info!("Auto-starting ComfyUI...");
            match process::start_comfyui_process_with_generation(&state).await {
                Ok((result, launch_gen)) => {
                    log::info!("ComfyUI start result: {:?}", result);

                    // Wait for ComfyUI to become ready
                    match process::wait_for_ready_for_generation(&state, 120, launch_gen).await {
                        Ok(process::WaitReadyOutcome::Ready) => {
                            log::info!("ComfyUI server is ready");
                            let event_tx = state.event_tx.clone();
                            if let Err(e) =
                                websocket::connect_websocket_headless(&state, event_tx).await
                            {
                                log::error!("Failed to connect WebSocket: {}", e);
                            }
                            state.broadcast("comfyui:server_ready", serde_json::json!(null));
                        }
                        Ok(process::WaitReadyOutcome::Superseded) => {}
                        Err(e) => {
                            log::error!("ComfyUI failed to become ready: {}", e);
                            let port = state.config.read().await.server_port;
                            state.broadcast(
                                "comfyui:server_error",
                                nodes::server_error_payload(&e.to_string(), port),
                            );
                        }
                    }
                }
                Err(e) => {
                    log::error!("Failed to start ComfyUI: {}", e);
                    let err_str = e.to_string();
                    let port = state.config.read().await.server_port;
                    state.broadcast(
                        "comfyui:server_error",
                        nodes::server_error_payload(&err_str, port),
                    );
                }
            }
        }
    }

    // Wait for shutdown signal
    shutdown_signal().await;
    log::info!("Shutdown signal received, cleaning up...");
    comfyui_desktop_lib::media_tools::shutdown(&state).await;
    comfyui_desktop_lib::mcp::shutdown().await;
    comfyui_desktop_lib::prompt_assistant::companion::shutdown().await;
    comfyui_desktop_lib::commands::music_link::shutdown(&state).await;
    comfyui_desktop_lib::commands::music_audio_style::shutdown(&state).await;
    state.output_owners.flush();

    // Use the same ownership checks and process-tree cleanup as desktop mode.
    if let Err(err) = process::stop_comfyui_process(&state).await {
        log::error!("Could not stop managed ComfyUI: {err}");
    }

    server_handle.abort();
    log::info!("MooshieUI Server stopped.");
}

/// Resolve on Ctrl-C, or on SIGTERM where it exists. Docker and Kubernetes
/// stop a container with SIGTERM (the entrypoint `exec`s this binary, so it
/// is PID 1 and receives it); without this the shutdown cleanup below, which
/// stops ComfyUI and saves the output owner map, never ran on a normal stop.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    result = tokio::signal::ctrl_c() => {
                        result.expect("Failed to listen for ctrl-c");
                    }
                    _ = term.recv() => {}
                }
                return;
            }
            Err(e) => log::warn!("Could not listen for SIGTERM ({e}); only Ctrl-C stops cleanly"),
        }
    }
    tokio::signal::ctrl_c()
        .await
        .expect("Failed to listen for ctrl-c");
}

/// Placeholder admin passwords shipped in `docker-compose.yml` and
/// `deploy/k8s/secret.yaml`. Anyone who read those files knows them.
fn is_placeholder_password(pass: &str) -> bool {
    ["changeme", "replace_me"]
        .iter()
        .any(|placeholder| pass.trim().eq_ignore_ascii_case(placeholder))
}

#[cfg(test)]
mod tests {
    use super::is_placeholder_password;

    #[test]
    fn shipped_placeholder_passwords_are_refused() {
        for pass in ["changeme", "REPLACE_ME", "replace_me", " ChangeMe "] {
            assert!(is_placeholder_password(pass), "{pass}");
        }
        assert!(!is_placeholder_password("correct horse battery staple"));
    }
}
