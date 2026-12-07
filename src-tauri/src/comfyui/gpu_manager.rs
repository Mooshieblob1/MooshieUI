//! Multi-GPU worker manager — distributes ComfyUI prompts across N GPU backends.
//!
//! Adapted from SwarmUI's `BackendHandler` pattern:
//! - Each GPU gets its own ComfyUI process on a dedicated port
//! - A dispatch loop assigns queued prompts to idle workers
//! - Workers are reserved atomically (one prompt at a time per GPU)
//! - If a worker errors, it's marked as failed and skipped

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::process::Child;
use tokio::sync::{Mutex, Notify, RwLock};
use tokio::task::JoinHandle;

use crate::config::{AppConfig, GpuWorkerConfig};
use crate::error::AppError;

/// Status of a GPU worker backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkerStatus {
    /// Not started yet.
    Stopped,
    /// Starting up (process spawned, waiting for HTTP ready).
    Starting,
    /// Ready and idle — can accept a prompt.
    Idle,
    /// Currently executing a prompt.
    Running,
    /// Process crashed or failed to start.
    Error,
    /// Administratively disabled.
    Disabled,
}

/// A single GPU worker — owns one ComfyUI process (or connects to a remote ComfyUI URL).
pub struct GpuWorker {
    /// Worker ID (0-indexed, matches gpu_workers config index).
    pub id: u32,
    /// GPU index (CUDA_VISIBLE_DEVICES value).
    pub gpu_index: u32,
    /// Configured local port override (None = auto-assign from base_port).
    pub configured_port: Option<u16>,
    /// Port and base URL this ComfyUI instance listens on.
    endpoint: std::sync::RwLock<(u16, String)>,
    /// Serializes start/stop so a second launch cannot orphan the first child.
    pub lifecycle: Mutex<()>,
    /// Current status.
    pub status: RwLock<WorkerStatus>,
    /// Whether this worker is currently reserved (executing a prompt).
    pub reserved: AtomicBool,
    /// Timestamp (millis since epoch) of the last successful `try_reserve`.
    /// Zero until the worker is reserved for the first time. The stuck-worker
    /// watchdog measures reservation age from this, not `last_released`, so a
    /// freshly-started worker on its first job is never force-released.
    pub reserved_at: AtomicU64,
    /// Timestamp (millis since epoch) of last time this worker was released.
    pub last_released: AtomicU64,
    /// The child process handle (None for remote workers).
    pub process: Mutex<Option<Child>>,
    /// WebSocket task handle for this worker.
    pub ws_handle: Mutex<Option<JoinHandle<()>>>,
    /// Friendly label (e.g. GPU name from nvidia-smi or remote host label).
    label: std::sync::RwLock<String>,
    /// VRAM mode override for this specific worker (falls back to global).
    pub vram_mode: Option<String>,
    /// External ComfyUI base URL when this worker points at a remote backend.
    pub remote_url: Option<String>,
    /// When true, automatic local distribution skips this worker; only explicit
    /// `target_worker` dispatches can use it.
    on_demand: AtomicBool,
    /// Optional Bearer token for authenticated remote workers (e.g. Colab).
    auth_token: std::sync::RwLock<Option<String>>,
    /// Optional remote provider tag (e.g. "colab").
    provider: std::sync::RwLock<Option<String>>,
    /// Configured auto-idle shutdown timeout in minutes (0 = disabled).
    idle_shutdown_minutes: std::sync::RwLock<Option<u32>>,
}

/// Apply `Authorization: Bearer <token>` to an outbound worker request when
/// a non-empty token is provided.
pub(crate) fn apply_bearer_auth(
    req: reqwest::RequestBuilder,
    token: Option<&str>,
) -> reqwest::RequestBuilder {
    match token.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => req.bearer_auth(t),
        None => req,
    }
}

impl GpuWorker {
    pub fn new(id: u32, cfg: &GpuWorkerConfig, base_port: u16) -> Self {
        let remote_url = cfg
            .remote_url
            .as_deref()
            .map(str::trim)
            .map(|s| s.trim_end_matches('/'))
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let (endpoint_port, base_url, default_label) = if let Some(ref url) = remote_url {
            let parsed = reqwest::Url::parse(url).ok();
            let port = parsed
                .as_ref()
                .and_then(|u| u.port_or_known_default())
                .unwrap_or(0);
            let fallback_label = parsed
                .as_ref()
                .and_then(|u| {
                    u.host_str().map(|host| match u.port() {
                        Some(p) => format!("{host}:{p}"),
                        None => host.to_string(),
                    })
                })
                .unwrap_or_else(|| format!("Remote {}", id));
            (port, url.clone(), fallback_label)
        } else {
            let port = cfg.port.unwrap_or(base_port.saturating_add(id as u16));
            (
                port,
                format!("http://127.0.0.1:{}", port),
                format!("GPU {}", cfg.gpu_index),
            )
        };

        let label = cfg
            .label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or(default_label);
        let auth_token = cfg
            .auth_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let provider = cfg
            .provider
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_lowercase());

        Self {
            id,
            gpu_index: cfg.gpu_index,
            configured_port: cfg.port,
            endpoint: std::sync::RwLock::new((endpoint_port, base_url)),
            lifecycle: Mutex::new(()),
            status: RwLock::new(if cfg.enabled {
                WorkerStatus::Stopped
            } else {
                WorkerStatus::Disabled
            }),
            reserved: AtomicBool::new(false),
            reserved_at: AtomicU64::new(0),
            last_released: AtomicU64::new(0),
            process: Mutex::new(None),
            ws_handle: Mutex::new(None),
            label: std::sync::RwLock::new(label),
            vram_mode: cfg.vram_mode.clone(),
            remote_url,
            on_demand: AtomicBool::new(cfg.on_demand),
            auth_token: std::sync::RwLock::new(auth_token),
            provider: std::sync::RwLock::new(provider),
            idle_shutdown_minutes: std::sync::RwLock::new(cfg.idle_shutdown_minutes),
        }
    }

    pub fn auth_token(&self) -> Option<String> {
        self.auth_token
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn has_auth_token(&self) -> bool {
        self.auth_token
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty())
    }

    pub fn provider(&self) -> Option<String> {
        self.provider
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_provider(&self, provider: Option<String>) {
        *self.provider.write().unwrap_or_else(|e| e.into_inner()) = provider;
    }

    pub fn idle_shutdown_minutes(&self) -> Option<u32> {
        *self
            .idle_shutdown_minutes
            .read()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_idle_shutdown_minutes(&self, minutes: Option<u32>) {
        *self
            .idle_shutdown_minutes
            .write()
            .unwrap_or_else(|e| e.into_inner()) = minutes;
    }

    pub fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let token = self.auth_token();
        apply_bearer_auth(req, token.as_deref())
    }

    /// True when this worker targets an external ComfyUI URL rather than a
    /// locally spawned CUDA subprocess.
    pub fn is_remote(&self) -> bool {
        self.remote_url.is_some()
    }

    /// True when this worker is excluded from automatic local prompt distribution.
    pub fn is_on_demand(&self) -> bool {
        self.on_demand.load(Ordering::Acquire)
    }

    pub fn set_on_demand(&self, on_demand: bool) {
        self.on_demand.store(on_demand, Ordering::Release);
    }

    pub fn label(&self) -> String {
        self.label.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_label(&self, label: String) {
        *self.label.write().unwrap_or_else(|e| e.into_inner()) = label;
    }

    pub fn port(&self) -> u16 {
        self.endpoint.read().unwrap_or_else(|e| e.into_inner()).0
    }

    pub fn base_url(&self) -> String {
        self.endpoint
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .1
            .clone()
    }

    pub fn set_endpoint(&self, port: u16, base_url: String) {
        *self.endpoint.write().unwrap_or_else(|e| e.into_inner()) = (port, base_url);
    }

    /// Whether this worker can accept a new prompt right now.
    pub async fn is_available(&self) -> bool {
        let status = *self.status.read().await;
        status == WorkerStatus::Idle && !self.reserved.load(Ordering::Acquire)
    }

    /// Reserve this worker for a prompt. Returns false if already reserved.
    pub fn try_reserve(&self) -> bool {
        let reserved = self
            .reserved
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        if reserved {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            self.reserved_at.store(now, Ordering::Release);
        }
        reserved
    }

    /// Release this worker after prompt completion/error.
    pub fn release(&self) {
        self.reserved.store(false, Ordering::Release);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.last_released.store(now, Ordering::Release);
    }
}

/// Timeout for `POST /prompt` submissions. On-demand remote proxies (e.g. Colab)
/// may allocate, bootstrap, and sync models synchronously inside `/prompt`, so
/// give them a full cold-start window before timing out.
pub(crate) fn prompt_submit_timeout(worker: &GpuWorker) -> Duration {
    if worker.is_remote() && worker.is_on_demand() {
        Duration::from_secs(900)
    } else if worker.is_remote() {
        Duration::from_secs(300)
    } else {
        Duration::from_secs(120)
    }
}

/// Manages N GPU workers and distributes prompts across them.
pub struct GpuManager {
    /// All workers, indexed by worker ID.
    workers: std::sync::RwLock<Vec<Arc<GpuWorker>>>,
    /// Notified when a worker becomes available (prompt finished).
    pub worker_available: Notify,
    /// Shared HTTP client for all workers.
    pub http_client: reqwest::Client,
}

fn build_workers_from_config(config: &AppConfig) -> Vec<Arc<GpuWorker>> {
    if config.gpu_workers.is_empty() {
        // Backward compat: single worker on the existing port/url
        let default_cfg = GpuWorkerConfig {
            gpu_index: 0,
            port: Some(config.server_port),
            enabled: true,
            label: None,
            vram_mode: None,
            remote_url: None,
            on_demand: false,
            ..GpuWorkerConfig::default()
        };
        let worker = Arc::new(GpuWorker::new(0, &default_cfg, config.server_port));
        worker.set_endpoint(config.server_port, config.server_url.clone());
        vec![worker]
    } else {
        config
            .gpu_workers
            .iter()
            .enumerate()
            .map(|(i, cfg)| Arc::new(GpuWorker::new(i as u32, cfg, config.server_port)))
            .collect()
    }
}

impl GpuManager {
    /// Create a new manager from config. If no gpu_workers are configured,
    /// creates a single default worker on the configured port.
    pub fn new(config: &AppConfig, http_client: reqwest::Client) -> Self {
        let workers = build_workers_from_config(config);

        Self {
            workers: std::sync::RwLock::new(workers),
            worker_available: Notify::new(),
            http_client,
        }
    }

    /// Snapshot of all configured workers. Drops the lock immediately so
    /// callers never hold a `std::sync::RwLock` guard across an `.await`.
    pub fn workers_snapshot(&self) -> Vec<Arc<GpuWorker>> {
        self.workers
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Look up one worker by ID.
    pub fn worker(&self, id: u32) -> Option<Arc<GpuWorker>> {
        self.workers
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|w| w.id == id)
            .cloned()
    }

    /// First configured worker (worker 0).
    pub fn first_worker(&self) -> Option<Arc<GpuWorker>> {
        self.workers
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .first()
            .cloned()
    }

    /// True if `id` names an external remote ComfyUI worker.
    pub fn is_remote_worker(&self, id: u32) -> bool {
        self.worker(id).is_some_and(|w| w.is_remote())
    }

    /// Reconcile workers with updated config, preserving existing live workers
    /// where their backend identity is unchanged.
    ///
    /// Returns retired workers that were removed or replaced so callers can
    /// abort any obsolete remote WebSocket tasks.
    pub async fn sync_from_config(&self, config: &AppConfig) -> Vec<Arc<GpuWorker>> {
        let old_workers = self.workers_snapshot();
        let fresh = build_workers_from_config(config);
        let mut next_workers = Vec::with_capacity(fresh.len());
        let mut reused_ids = std::collections::HashSet::new();

        for candidate in fresh {
            let cfg_enabled = config
                .gpu_workers
                .get(candidate.id as usize)
                .map(|c| c.enabled)
                .unwrap_or(true);
            let existing = old_workers.iter().find(|old| {
                if old.id != candidate.id || old.remote_url != candidate.remote_url {
                    return false;
                }
                if old.is_remote() {
                    old.auth_token() == candidate.auth_token()
                } else {
                    old.gpu_index == candidate.gpu_index
                        && old.configured_port == candidate.configured_port
                        && old.vram_mode == candidate.vram_mode
                }
            });

            if let Some(old) = existing {
                reused_ids.insert(old.id);
                old.set_label(candidate.label());
                old.set_on_demand(candidate.is_on_demand());
                old.set_provider(candidate.provider());
                old.set_idle_shutdown_minutes(candidate.idle_shutdown_minutes());
                if !old.is_remote() && config.gpu_workers.is_empty() {
                    old.set_endpoint(config.server_port, config.server_url.clone());
                }
                {
                    let mut st = old.status.write().await;
                    if !cfg_enabled {
                        *st = WorkerStatus::Disabled;
                    } else if *st == WorkerStatus::Disabled {
                        *st = WorkerStatus::Stopped;
                    }
                }
                next_workers.push(Arc::clone(old));
            } else {
                next_workers.push(candidate);
            }
        }

        let retired: Vec<Arc<GpuWorker>> = old_workers
            .into_iter()
            .filter(|old| !reused_ids.contains(&old.id))
            .collect();

        *self.workers.write().unwrap_or_else(|e| e.into_inner()) = next_workers;
        self.worker_available.notify_waiters();
        retired
    }

    /// Get the number of enabled workers.
    pub async fn enabled_count(&self) -> usize {
        let mut count = 0;
        for w in self.workers_snapshot() {
            if *w.status.read().await != WorkerStatus::Disabled {
                count += 1;
            }
        }
        count
    }

    /// True if at least one non-on-demand worker is enabled (Stopped/Starting/Idle/Running/Error).
    async fn has_enabled_auto_worker(&self) -> bool {
        for w in self.workers_snapshot() {
            if w.is_on_demand() {
                continue;
            }
            if *w.status.read().await != WorkerStatus::Disabled {
                return true;
            }
        }
        false
    }

    /// Find the best available worker for automatic local prompt distribution.
    /// Skips `on_demand` workers and breaks ties by least-recently-used.
    pub async fn find_available(&self) -> Option<Arc<GpuWorker>> {
        let mut best: Option<Arc<GpuWorker>> = None;
        let mut best_time: u64 = u64::MAX;

        for worker in self.workers_snapshot() {
            if worker.is_on_demand() {
                continue;
            }
            if !worker.is_available().await {
                continue;
            }
            let released = worker.last_released.load(Ordering::Acquire);
            if released < best_time {
                best_time = released;
                best = Some(Arc::clone(&worker));
            }
        }

        best
    }

    /// Wait for any worker to become available, with timeout.
    /// Returns the worker, or None on timeout.
    ///
    /// Loops on spurious wakeups: `Notify::notified()` may resolve immediately
    /// when a stored permit is consumed (e.g. an earlier `notify_one()` fired
    /// while no waiter existed — common during initial server-ready signaling
    /// and right after a worker is released). Without a loop, the second
    /// back-to-back call to `submit_prompt` would consume that stale permit,
    /// find every worker still `Running`, and return `None` instantly — which
    /// surfaced as a spurious "All GPU workers are busy" red toast when
    /// queueing ordered wildcard runs.
    pub async fn wait_for_available(&self, timeout: Duration) -> Option<Arc<GpuWorker>> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if let Some(w) = self.find_available().await {
                return Some(w);
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            // IMPORTANT: build the future BEFORE awaiting so a notify_one()
            // racing with find_available() is not lost.
            let notified = self.worker_available.notified();
            if tokio::time::timeout(remaining, notified).await.is_err() {
                return None;
            }
            // Loop and re-check: the wakeup may have been a stale permit,
            // or another submit_prompt may have grabbed the freed worker.
        }
    }

    /// Submit a prompt to the best available automatic (non-on-demand) worker.
    /// Blocks until a worker is free (up to timeout).
    /// Returns (worker_id, prompt_response) on success.
    pub async fn submit_prompt(
        &self,
        workflow: serde_json::Value,
        client_id: &str,
        timeout: Duration,
    ) -> Result<(u32, crate::comfyui::types::PromptResponse), AppError> {
        self.submit_prompt_preferring(None, workflow, client_id, timeout)
            .await
    }

    /// Like `submit_prompt`, but tries `preferred` first when it names a
    /// worker.
    ///
    /// - When `preferred` targets an `on_demand` or remote worker, dispatch is
    ///   strict: it accepts `Idle` or `Running`, probes unreachable remote
    ///   workers once with `GET /system_stats`, and returns an explicit error
    ///   instead of silently falling back to a local GPU.
    /// - When `preferred` comes from a non-on-demand local resume preference, an
    ///   errored or stopped worker falls through to normal local distribution.
    pub async fn submit_prompt_preferring(
        &self,
        preferred: Option<u32>,
        workflow: serde_json::Value,
        client_id: &str,
        timeout: Duration,
    ) -> Result<(u32, crate::comfyui::types::PromptResponse), AppError> {
        if let Some(id) = preferred {
            let Some(worker) = self.worker(id) else {
                return Err(AppError::Other(format!(
                    "Selected GPU worker {} was not found.",
                    id
                )));
            };
            let strict = worker.is_on_demand() || worker.is_remote();
            let status = *worker.status.read().await;
            match status {
                WorkerStatus::Disabled => {
                    if strict {
                        return Err(AppError::Other(format!(
                            "Selected GPU worker '{}' is disabled.",
                            worker.label()
                        )));
                    }
                }
                WorkerStatus::Running => {
                    return self
                        .do_submit_to_server_queue(&worker, workflow, client_id)
                        .await;
                }
                WorkerStatus::Idle => {
                    if worker.try_reserve() {
                        return self.do_submit(&worker, workflow, client_id).await;
                    }
                    return self
                        .do_submit_to_server_queue(&worker, workflow, client_id)
                        .await;
                }
                WorkerStatus::Stopped | WorkerStatus::Error if worker.is_remote() => {
                    let health_url = format!("{}/system_stats", worker.base_url());
                    if crate::comfyui::process::comfyui_health_ok_with_auth(
                        &self.http_client,
                        &health_url,
                        worker.auth_token().as_deref(),
                    )
                    .await
                    {
                        {
                            let mut st = worker.status.write().await;
                            if matches!(*st, WorkerStatus::Stopped | WorkerStatus::Error) {
                                *st = WorkerStatus::Idle;
                            }
                        }
                        if worker.try_reserve() {
                            return self.do_submit(&worker, workflow, client_id).await;
                        }
                        return self
                            .do_submit_to_server_queue(&worker, workflow, client_id)
                            .await;
                    }
                    return Err(AppError::ConnectionFailed(format!(
                        "Selected remote GPU worker '{}' ({}) is unreachable. Check that it is running and try again.",
                        worker.label(),
                        worker.base_url()
                    )));
                }
                _ => {
                    if strict {
                        return Err(AppError::ConnectionFailed(format!(
                            "Selected GPU worker '{}' is not ready ({:?}).",
                            worker.label(),
                            status
                        )));
                    }
                    log::info!(
                        "Preferred worker {} is not accepting prompts ({:?}); resuming on any worker",
                        worker.id,
                        status
                    );
                }
            }
        }

        if !self.has_enabled_auto_worker().await {
            return Err(AppError::Other(
                "No automatic GPU worker is available — select a Target GPU or enable a local worker."
                    .into(),
            ));
        }

        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(AppError::Other(
                    "All GPU workers are busy — try again later".into(),
                ));
            }

            // Prefer an idle worker (exclusive reservation until execution completes).
            if let Some(worker) = self.find_available().await {
                if worker.try_reserve() {
                    return self.do_submit(&worker, workflow, client_id).await;
                }
            }

            // ComfyUI accepts multiple prompts per server — queue on a running
            // non-on-demand worker instead of blocking until it finishes.
            for worker in self.workers_snapshot() {
                if worker.is_on_demand() {
                    continue;
                }
                let status = *worker.status.read().await;
                if status == WorkerStatus::Running {
                    return self
                        .do_submit_to_server_queue(&worker, workflow, client_id)
                        .await;
                }
            }

            let worker = self.wait_for_available(remaining).await.ok_or_else(|| {
                AppError::Other("All GPU workers are busy — try again later".into())
            })?;
            if worker.try_reserve() {
                return self.do_submit(&worker, workflow, client_id).await;
            }
            // Lost the reservation race against another submitter — loop and
            // wait for another idle worker (or the same one to free again)
            // instead of failing the user-facing call instantly.
        }
    }

    /// Submit to the exact worker whose models/inputs were checked. Never migrate
    /// a graph containing an uploaded file to a different worker.
    pub(crate) async fn submit_prompt_to_worker(
        &self,
        worker_id: u32,
        workflow: serde_json::Value,
        client_id: &str,
    ) -> Result<(u32, crate::comfyui::types::PromptResponse), AppError> {
        let (wid, resp, _) = self
            .submit_prompt_to_worker_tracked(worker_id, workflow, client_id)
            .await?;
        Ok((wid, resp))
    }

    /// Submit to a specific worker and report whether this call acquired the
    /// exclusive worker reservation (`true`) or queued behind an active run (`false`).
    pub(crate) async fn submit_prompt_to_worker_tracked(
        &self,
        worker_id: u32,
        workflow: serde_json::Value,
        client_id: &str,
    ) -> Result<(u32, crate::comfyui::types::PromptResponse, bool), AppError> {
        let worker = self
            .worker(worker_id)
            .ok_or_else(|| AppError::Other("The selected GPU worker is unavailable.".into()))?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
        loop {
            let status = *worker.status.read().await;
            if status == WorkerStatus::Running {
                let (wid, resp) = self
                    .do_submit_to_server_queue(&worker, workflow, client_id)
                    .await?;
                return Ok((wid, resp, false));
            }
            if status != WorkerStatus::Idle {
                return Err(AppError::Other(
                    "The selected GPU worker stopped. Refresh and retry.".into(),
                ));
            }
            if worker.try_reserve() {
                let (wid, resp) = self.do_submit(&worker, workflow, client_id).await?;
                return Ok((wid, resp, true));
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(AppError::Other(
                    "The selected GPU worker is busy. Try again later.".into(),
                ));
            }
            let _ = tokio::time::timeout(Duration::from_secs(1), self.worker_available.notified())
                .await;
        }
    }

    /// POST a prompt to a worker that is already executing. ComfyUI queues it
    /// server-side; we do not reserve the worker again.
    async fn do_submit_to_server_queue(
        &self,
        worker: &Arc<GpuWorker>,
        workflow: serde_json::Value,
        client_id: &str,
    ) -> Result<(u32, crate::comfyui::types::PromptResponse), AppError> {
        let body = crate::comfyui::client::prompt_request_body(workflow, client_id);

        let url = format!("{}/prompt", worker.base_url());
        let resp = worker
            .apply_auth(self.http_client.post(&url))
            .json(&body)
            .timeout(prompt_submit_timeout(worker))
            .send()
            .await;

        match resp {
            Ok(r) if r.status().is_success() => {
                let prompt_resp: crate::comfyui::types::PromptResponse = r.json().await?;
                Ok((worker.id, prompt_resp))
            }
            Ok(r) => {
                let status_code = r.status().as_u16();
                let body = r.text().await.unwrap_or_default();
                Err(AppError::ApiError {
                    status: status_code,
                    message: crate::http_error::readable_body("ComfyUI", status_code, &body),
                })
            }
            Err(e) => Err(AppError::ConnectionFailed(format!(
                "Worker {} ({}): {}",
                worker.id,
                worker.label(),
                e
            ))),
        }
    }

    /// POST to a worker the caller has already reserved with `try_reserve`.
    /// Private result collectors connect their websocket before this call so
    /// even an immediately completed workflow cannot outrun the listener.
    pub(crate) async fn do_submit(
        &self,
        worker: &Arc<GpuWorker>,
        workflow: serde_json::Value,
        client_id: &str,
    ) -> Result<(u32, crate::comfyui::types::PromptResponse), AppError> {
        {
            let mut status = worker.status.write().await;
            *status = WorkerStatus::Running;
        }

        let body = crate::comfyui::client::prompt_request_body(workflow, client_id);

        let url = format!("{}/prompt", worker.base_url());
        let resp = worker
            .apply_auth(self.http_client.post(&url))
            .json(&body)
            .timeout(prompt_submit_timeout(worker))
            .send()
            .await;

        match resp {
            Ok(r) if r.status().is_success() => {
                let prompt_resp: crate::comfyui::types::PromptResponse = match r.json().await {
                    Ok(response) => response,
                    Err(error) => {
                        self.mark_worker_idle(worker.id).await;
                        return Err(error.into());
                    }
                };
                // Worker stays Running — will be released when execution completes
                // (via WebSocket execution_complete event)
                Ok((worker.id, prompt_resp))
            }
            Ok(r) => {
                worker.release();
                {
                    let mut status = worker.status.write().await;
                    *status = WorkerStatus::Idle;
                }
                self.worker_available.notify_one();
                let status_code = r.status().as_u16();
                let body = r.text().await.unwrap_or_default();
                Err(AppError::ApiError {
                    status: status_code,
                    message: crate::http_error::readable_body("ComfyUI", status_code, &body),
                })
            }
            Err(e) => {
                worker.release();
                {
                    let mut status = worker.status.write().await;
                    *status = WorkerStatus::Error;
                }
                self.worker_available.notify_one();
                Err(AppError::ConnectionFailed(format!(
                    "Worker {} ({}): {}",
                    worker.id,
                    worker.label(),
                    e
                )))
            }
        }
    }

    /// Mark a worker as idle after its prompt finishes (called from WS event handler).
    pub async fn mark_worker_idle(&self, worker_id: u32) {
        if let Some(worker) = self.worker(worker_id) {
            worker.release();
            {
                let mut status = worker.status.write().await;
                if *status == WorkerStatus::Running {
                    *status = WorkerStatus::Idle;
                }
            }
            self.worker_available.notify_one();
        }
    }

    /// Mark a worker as errored (called from WS on execution_error).
    pub async fn mark_worker_error_then_idle(&self, worker_id: u32) {
        if let Some(worker) = self.worker(worker_id) {
            worker.release();
            {
                let mut status = worker.status.write().await;
                // Mark idle so it can try the next prompt — the error is transient
                // (e.g. OOM on one prompt doesn't mean the GPU is dead).
                *status = WorkerStatus::Idle;
            }
            self.worker_available.notify_one();
        }
    }

    /// Find which worker is handling a given prompt by checking each worker's queue.
    pub async fn worker_for_prompt(&self, _prompt_id: &str) -> Option<u32> {
        // The prompt→worker mapping is tracked externally (in PromptQueue).
        // This is a fallback that checks which worker is currently running.
        for worker in self.workers_snapshot() {
            let status = *worker.status.read().await;
            if status == WorkerStatus::Running && worker.reserved.load(Ordering::Acquire) {
                return Some(worker.id);
            }
        }
        None
    }

    /// Get status summary for all workers (for frontend display).
    pub async fn worker_statuses(&self) -> Vec<WorkerStatusInfo> {
        let workers = self.workers_snapshot();
        let mut out = Vec::with_capacity(workers.len());
        for w in &workers {
            out.push(WorkerStatusInfo {
                id: w.id,
                gpu_index: w.gpu_index,
                label: w.label(),
                port: w.port(),
                status: *w.status.read().await,
                reserved: w.reserved.load(Ordering::Acquire),
                is_remote: w.is_remote(),
                remote_url: w.remote_url.clone(),
                on_demand: w.is_on_demand(),
                has_auth_token: w.has_auth_token(),
                provider: w.provider(),
                idle_shutdown_minutes: w.idle_shutdown_minutes(),
            });
        }
        out
    }

    /// Perform an API GET on the first available worker.
    pub async fn api_get(&self, path: &str) -> Result<serde_json::Value, AppError> {
        self.api_get_for_worker(None, path).await
    }

    /// Perform a read-only API GET on a specific worker or the first ready worker.
    ///
    /// Safe for `on_demand` remote workers because read-only GET endpoints
    /// (`/models/*`, `/object_info/*`, `/embeddings`, `/system_stats`, `/queue`)
    /// never wake a lazy-wake proxy.
    pub async fn api_get_for_worker(
        &self,
        worker_id: Option<u32>,
        path: &str,
    ) -> Result<serde_json::Value, AppError> {
        let worker = match worker_id {
            Some(id) => {
                let w = self
                    .worker(id)
                    .ok_or_else(|| AppError::Other(format!("Unknown GPU worker {id}")))?;
                let status = *w.status.read().await;
                if status == WorkerStatus::Disabled {
                    return Err(AppError::ConnectionFailed(format!(
                        "GPU worker '{}' is disabled",
                        w.label()
                    )));
                }
                if !w.is_remote() && !matches!(status, WorkerStatus::Idle | WorkerStatus::Running) {
                    return Err(AppError::ConnectionFailed(format!(
                        "GPU worker '{}' is not ready",
                        w.label()
                    )));
                }
                w
            }
            None => self
                .first_ready_worker()
                .await
                .ok_or_else(|| AppError::ConnectionFailed("No GPU workers are ready".into()))?,
        };
        let url = format!("{}{}", worker.base_url(), path);
        let resp = worker.apply_auth(self.http_client.get(&url)).send().await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::ApiError {
                status,
                message: crate::http_error::readable_body("ComfyUI", status, &body),
            });
        }
        if worker.is_remote() {
            let mut st = worker.status.write().await;
            if matches!(*st, WorkerStatus::Stopped | WorkerStatus::Error) {
                *st = WorkerStatus::Idle;
            }
        }
        Ok(resp.json().await?)
    }

    /// Perform an API POST on the first available non-on-demand worker.
    pub async fn api_post(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, AppError> {
        let worker = self
            .first_ready_post_worker()
            .await
            .ok_or_else(|| AppError::ConnectionFailed("No GPU workers are ready".into()))?;
        let url = format!("{}{}", worker.base_url(), path);
        let resp = worker
            .apply_auth(self.http_client.post(&url))
            .json(body)
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::ApiError {
                status,
                message: crate::http_error::readable_body("ComfyUI", status, &body),
            });
        }
        let text = resp.text().await?;
        if text.trim().is_empty() {
            return Ok(serde_json::Value::Null);
        }
        Ok(serde_json::from_str(&text)?)
    }

    /// Interrupt generation on a specific worker or all running workers.
    pub async fn interrupt(&self, worker_id: Option<u32>) -> Result<(), AppError> {
        match worker_id {
            Some(id) => {
                if let Some(w) = self.worker(id) {
                    let url = format!("{}/interrupt", w.base_url());
                    w.apply_auth(self.http_client.post(&url)).send().await?;
                }
            }
            None => {
                for w in self.workers_snapshot() {
                    let status = *w.status.read().await;
                    if status == WorkerStatus::Running {
                        let url = format!("{}/interrupt", w.base_url());
                        let _ = w.apply_auth(self.http_client.post(&url)).send().await;
                    }
                }
            }
        }
        Ok(())
    }

    /// Get the first worker that is idle or running (for read-only model/sampler queries).
    /// Prefers non-on-demand workers; falls back to a ready on-demand worker only if
    /// no automatic (non-on-demand) worker is enabled. While an automatic worker is still
    /// starting up, return None so callers wait for it instead of querying an on-demand stub.
    pub(crate) async fn first_ready_worker(&self) -> Option<Arc<GpuWorker>> {
        let workers = self.workers_snapshot();
        for w in &workers {
            if w.is_on_demand() {
                continue;
            }
            let status = *w.status.read().await;
            if status == WorkerStatus::Idle || status == WorkerStatus::Running {
                return Some(Arc::clone(w));
            }
        }
        if self.has_enabled_auto_worker().await {
            return None;
        }
        for w in &workers {
            let status = *w.status.read().await;
            if status == WorkerStatus::Idle || status == WorkerStatus::Running {
                return Some(Arc::clone(w));
            }
        }
        None
    }

    /// Get the first ready worker that is NOT marked `on_demand` (for implicit POSTs).
    async fn first_ready_post_worker(&self) -> Option<Arc<GpuWorker>> {
        for w in self.workers_snapshot() {
            if w.is_on_demand() {
                continue;
            }
            let status = *w.status.read().await;
            if status == WorkerStatus::Idle || status == WorkerStatus::Running {
                return Some(w);
            }
        }
        None
    }

    /// Read one prompt's history from the worker that actually ran it.
    ///
    /// [`Self::api_get`] picks the first ready worker, which is fine for the
    /// read-only model and sampler lists but wrong for history: in a multi-GPU
    /// deployment the prompt may have run on a different worker, whose history
    /// the chosen one knows nothing about. Callers that hold the `worker_id`
    /// from [`Self::submit_prompt`] should use this instead.
    pub async fn get_history_from_worker(
        &self,
        worker_id: u32,
        prompt_id: &str,
    ) -> Result<serde_json::Value, AppError> {
        let worker = self
            .worker(worker_id)
            .ok_or_else(|| AppError::Other(format!("Unknown GPU worker {worker_id}")))?;
        let url = format!("{}/history/{}", worker.base_url(), prompt_id);
        let resp = worker.apply_auth(self.http_client.get(&url)).send().await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::ApiError {
                status,
                message: crate::http_error::readable_body("ComfyUI", status, &body),
            });
        }
        Ok(resp.json().await?)
    }

    /// Check if we're in single-worker mode (backward-compat, no gpu_workers configured).
    pub fn is_single_worker(&self) -> bool {
        self.workers_snapshot().len() == 1
    }
}

/// Serializable status info for frontend.
#[derive(Debug, Clone, serde::Serialize)]
pub struct WorkerStatusInfo {
    pub id: u32,
    pub gpu_index: u32,
    pub label: String,
    pub port: u16,
    pub status: WorkerStatus,
    pub reserved: bool,
    pub is_remote: bool,
    pub remote_url: Option<String>,
    pub on_demand: bool,
    pub has_auth_token: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle_shutdown_minutes: Option<u32>,
}

/// Detect available NVIDIA GPUs via nvidia-smi.
/// Returns Vec<(index, name, vram_mb)>.
///
/// Blocking: waits on an `nvidia-smi` subprocess. Call it from
/// `spawn_blocking`, never directly on the async runtime.
pub fn detect_gpus() -> Vec<(u32, String, u64)> {
    let output = crate::comfyui::process::std_command_no_window("nvidia-smi")
        .args([
            "--query-gpu=index,name,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output();

    match output {
        Ok(o) if o.status.success() => {
            let stdout = String::from_utf8_lossy(&o.stdout);
            stdout
                .lines()
                .filter_map(|line| {
                    let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
                    if parts.len() >= 3 {
                        let idx = parts[0].parse::<u32>().ok()?;
                        let name = parts[1].to_string();
                        let vram = parts[2].parse::<u64>().ok()?;
                        Some((idx, name, vram))
                    } else {
                        None
                    }
                })
                .collect()
        }
        _ => vec![],
    }
}

/// Query the largest amount of currently-free VRAM (MB) across NVIDIA GPUs.
///
/// Mirrors `detect_gpus`' use of the biggest card. Returns `None` when
/// nvidia-smi is unavailable (non-NVIDIA hosts) so callers can fall back to
/// total-VRAM heuristics rather than wrongly assuming the GPU is full.
///
/// Blocking: waits on an `nvidia-smi` subprocess. Call it from
/// `spawn_blocking`, never directly on the async runtime.
pub fn detect_free_vram_mb() -> Option<u64> {
    let output = crate::comfyui::process::std_command_no_window("nvidia-smi")
        .args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse::<u64>().ok())
        .max()
}

/// Auto-generate worker configs from detected GPUs.
/// Each GPU gets its own worker with sequential ports starting from base_port.
///
/// Blocking (runs `detect_gpus`); call it from `spawn_blocking`.
pub fn auto_configure_workers(base_port: u16) -> Vec<GpuWorkerConfig> {
    let gpus = detect_gpus();
    if gpus.is_empty() {
        return vec![];
    }
    gpus.iter()
        .map(|(idx, name, vram)| {
            let vram_mode = if *vram >= 40_000 {
                Some("high".to_string())
            } else if *vram >= 8_000 {
                None // Use default
            } else {
                Some("low".to_string())
            };
            GpuWorkerConfig {
                gpu_index: *idx,
                port: Some(base_port + *idx as u16),
                enabled: true,
                label: Some(name.clone()),
                vram_mode,
                remote_url: None,
                on_demand: false,
                ..GpuWorkerConfig::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn spawn_mock_comfy_server() -> (
        String,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::atomic::AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let prompt_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let get_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let p_hits = Arc::clone(&prompt_hits);
        let g_hits = Arc::clone(&get_hits);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let p_hits = Arc::clone(&p_hits);
                let g_hits = Arc::clone(&g_hits);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let body = if first_line.starts_with("POST /prompt") {
                        p_hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        r#"{"prompt_id":"mock-prompt-1","number":1,"node_errors":{}}"#.to_string()
                    } else if first_line.starts_with("GET /system_stats") {
                        g_hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        r#"{"system":{"os":"linux","ram_total":1,"ram_free":1},"devices":[]}"#
                            .to_string()
                    } else if first_line.starts_with("GET /models/") {
                        g_hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        r#"["remote_model.safetensors"]"#.to_string()
                    } else {
                        g_hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        "{}".to_string()
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        (format!("http://{addr}"), prompt_hits, get_hits, handle)
    }

    #[test]
    fn remote_worker_uses_configured_url_and_port() {
        let cfg = GpuWorkerConfig {
            gpu_index: 0,
            port: Some(18288),
            enabled: true,
            label: Some("Colab G4".into()),
            vram_mode: None,
            remote_url: Some("http://127.0.0.1:18188/".into()),
            on_demand: true,
            ..GpuWorkerConfig::default()
        };
        let worker = GpuWorker::new(1, &cfg, 18288);
        assert!(worker.is_remote());
        assert!(worker.is_on_demand());
        assert_eq!(worker.port(), 18188);
        assert_eq!(worker.base_url(), "http://127.0.0.1:18188");
        assert_eq!(worker.label(), "Colab G4");

        let https_cfg = GpuWorkerConfig {
            remote_url: Some("https://gpu.example.com/comfy/".into()),
            label: None,
            ..GpuWorkerConfig::default()
        };
        let https_worker = GpuWorker::new(2, &https_cfg, 18288);
        assert_eq!(https_worker.port(), 443);
        assert_eq!(https_worker.base_url(), "https://gpu.example.com/comfy");
        assert_eq!(https_worker.label(), "gpu.example.com");
    }

    #[tokio::test]
    async fn find_available_skips_on_demand_while_explicit_target_dispatches() {
        let (local_url, local_posts, _, local_task) = spawn_mock_comfy_server().await;
        let (remote_url, remote_posts, _, remote_task) = spawn_mock_comfy_server().await;

        let config = AppConfig {
            gpu_workers: vec![
                GpuWorkerConfig {
                    gpu_index: 0,
                    port: Some(18288),
                    enabled: true,
                    label: Some("Local".into()),
                    vram_mode: None,
                    remote_url: None,
                    on_demand: false,
                    ..GpuWorkerConfig::default()
                },
                GpuWorkerConfig {
                    gpu_index: 0,
                    port: None,
                    enabled: true,
                    label: Some("Colab G4".into()),
                    vram_mode: None,
                    remote_url: Some(remote_url),
                    on_demand: true,
                    ..GpuWorkerConfig::default()
                },
            ],
            ..AppConfig::default()
        };

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let manager = GpuManager::new(&config, client);
        let workers = manager.workers_snapshot();
        let local_port = local_url
            .rsplit(':')
            .next()
            .unwrap()
            .parse::<u16>()
            .unwrap();
        workers[0].set_endpoint(local_port, local_url);

        // Local is busy/running; remote is idle & on-demand.
        *workers[0].status.write().await = WorkerStatus::Running;
        *workers[1].status.write().await = WorkerStatus::Idle;

        // Automatic selection must NEVER pick the on-demand worker.
        assert!(manager.find_available().await.is_none());

        // Automatic submit queues on the running local worker rather than waking on-demand.
        let (wid, _) = manager
            .submit_prompt(
                serde_json::json!({"1": {"class_type": "KSampler", "inputs": {}}}),
                "c1",
                Duration::from_secs(2),
            )
            .await
            .unwrap();
        assert_eq!(wid, 0);
        assert_eq!(local_posts.load(Ordering::SeqCst), 1);
        assert_eq!(remote_posts.load(Ordering::SeqCst), 0);

        // Explicit target_worker=Some(1) dispatches directly to the on-demand worker.
        let (wid, _) = manager
            .submit_prompt_preferring(
                Some(1),
                serde_json::json!({"1": {"class_type": "KSampler", "inputs": {}}}),
                "c1",
                Duration::from_secs(2),
            )
            .await
            .unwrap();
        assert_eq!(wid, 1);
        assert_eq!(remote_posts.load(Ordering::SeqCst), 1);

        // Explicit target_worker=Some(1) also accepts a second prompt while Running.
        let (wid, _) = manager
            .submit_prompt_preferring(
                Some(1),
                serde_json::json!({"1": {"class_type": "KSampler", "inputs": {}}}),
                "c1",
                Duration::from_secs(2),
            )
            .await
            .unwrap();
        assert_eq!(wid, 1);
        assert_eq!(remote_posts.load(Ordering::SeqCst), 2);

        local_task.abort();
        remote_task.abort();
    }

    #[tokio::test]
    async fn explicit_remote_target_does_not_fall_back_to_local_when_offline() {
        let (local_url, local_posts, _, local_task) = spawn_mock_comfy_server().await;
        // Bind then drop to guarantee an unreachable port on loopback.
        let dead_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_port = dead_listener.local_addr().unwrap().port();
        drop(dead_listener);

        let config = AppConfig {
            gpu_workers: vec![
                GpuWorkerConfig {
                    gpu_index: 0,
                    port: Some(18288),
                    enabled: true,
                    label: Some("Local".into()),
                    vram_mode: None,
                    remote_url: None,
                    on_demand: false,
                    ..GpuWorkerConfig::default()
                },
                GpuWorkerConfig {
                    gpu_index: 0,
                    port: None,
                    enabled: true,
                    label: Some("Colab G4".into()),
                    vram_mode: None,
                    remote_url: Some(format!("http://127.0.0.1:{dead_port}")),
                    on_demand: true,
                    ..GpuWorkerConfig::default()
                },
            ],
            ..AppConfig::default()
        };

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let manager = GpuManager::new(&config, client);
        let workers = manager.workers_snapshot();
        let local_port = local_url
            .rsplit(':')
            .next()
            .unwrap()
            .parse::<u16>()
            .unwrap();
        workers[0].set_endpoint(local_port, local_url);
        *workers[0].status.write().await = WorkerStatus::Idle;
        *workers[1].status.write().await = WorkerStatus::Error;

        let err = manager
            .submit_prompt_preferring(
                Some(1),
                serde_json::json!({"1": {"class_type": "KSampler", "inputs": {}}}),
                "c1",
                Duration::from_secs(2),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Colab G4"), "{err}");
        assert_eq!(
            local_posts.load(Ordering::SeqCst),
            0,
            "local worker must never receive a prompt explicitly targeted at an offline remote worker"
        );

        local_task.abort();
    }

    #[tokio::test]
    async fn api_get_for_worker_routes_to_selected_worker() {
        let (local_url, _, _, local_task) = spawn_mock_comfy_server().await;
        let (remote_url, _, remote_gets, remote_task) = spawn_mock_comfy_server().await;

        let config = AppConfig {
            gpu_workers: vec![
                GpuWorkerConfig::default(),
                GpuWorkerConfig {
                    label: Some("Remote".into()),
                    remote_url: Some(remote_url),
                    on_demand: true,
                    ..GpuWorkerConfig::default()
                },
            ],
            ..AppConfig::default()
        };
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let manager = GpuManager::new(&config, client);
        let workers = manager.workers_snapshot();
        let local_port = local_url
            .rsplit(':')
            .next()
            .unwrap()
            .parse::<u16>()
            .unwrap();
        workers[0].set_endpoint(local_port, local_url);
        *workers[0].status.write().await = WorkerStatus::Idle;
        *workers[1].status.write().await = WorkerStatus::Idle;

        let models = manager
            .api_get_for_worker(Some(1), "/models/checkpoints")
            .await
            .unwrap();
        assert_eq!(models, serde_json::json!(["remote_model.safetensors"]));
        assert_eq!(remote_gets.load(Ordering::SeqCst), 1);

        local_task.abort();
        remote_task.abort();
    }

    #[tokio::test]
    async fn authenticated_remote_worker_sends_bearer_token_and_omits_secret_from_status() {
        use axum::{http::HeaderMap, http::StatusCode, routing::get, Json, Router};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let expected_auth = "Bearer colab-secret-123456".to_string();
        let auth_check = expected_auth.clone();
        let router = Router::new().route(
            "/models/checkpoints",
            get(move |headers: HeaderMap| {
                let expected = auth_check.clone();
                async move {
                    if headers.get("authorization").and_then(|v| v.to_str().ok())
                        == Some(expected.as_str())
                    {
                        (
                            StatusCode::OK,
                            Json(serde_json::json!(["colab_model.safetensors"])),
                        )
                    } else {
                        (StatusCode::UNAUTHORIZED, Json(serde_json::json!({})))
                    }
                }
            }),
        );
        let srv = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let config = AppConfig {
            gpu_workers: vec![GpuWorkerConfig {
                label: Some("Colab L4".into()),
                remote_url: Some(format!("http://{addr}")),
                on_demand: true,
                auth_token: Some("colab-secret-123456".into()),
                provider: Some("colab".into()),
                idle_shutdown_minutes: Some(15),
                ..GpuWorkerConfig::default()
            }],
            ..AppConfig::default()
        };
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let manager = GpuManager::new(&config, client);
        let worker = manager.worker(0).unwrap();
        *worker.status.write().await = WorkerStatus::Idle;

        let models = manager
            .api_get_for_worker(Some(0), "/models/checkpoints")
            .await
            .unwrap();
        assert_eq!(models, serde_json::json!(["colab_model.safetensors"]));

        let statuses = manager.worker_statuses().await;
        let serialized = serde_json::to_string(&statuses).unwrap();
        assert!(!serialized.contains("colab-secret-123456"));
        assert!(statuses[0].has_auth_token);
        assert_eq!(statuses[0].provider.as_deref(), Some("colab"));
        assert_eq!(statuses[0].idle_shutdown_minutes, Some(15));

        srv.abort();
    }

    #[test]
    fn prompt_submit_timeout_scales_for_remote_and_on_demand_workers() {
        let local = GpuWorker::new(0, &GpuWorkerConfig::default(), 8188);
        assert_eq!(prompt_submit_timeout(&local), Duration::from_secs(120));

        let remote_always_on = GpuWorker::new(
            1,
            &GpuWorkerConfig {
                remote_url: Some("http://127.0.0.1:8189".into()),
                on_demand: false,
                ..GpuWorkerConfig::default()
            },
            8188,
        );
        assert_eq!(
            prompt_submit_timeout(&remote_always_on),
            Duration::from_secs(300)
        );

        let remote_on_demand = GpuWorker::new(
            2,
            &GpuWorkerConfig {
                remote_url: Some("http://127.0.0.1:18188".into()),
                on_demand: true,
                ..GpuWorkerConfig::default()
            },
            8188,
        );
        assert_eq!(
            prompt_submit_timeout(&remote_on_demand),
            Duration::from_secs(900)
        );
    }

    #[tokio::test]
    async fn first_ready_worker_waits_for_starting_local_worker_instead_of_on_demand() {
        let config = AppConfig {
            gpu_workers: vec![
                GpuWorkerConfig {
                    enabled: true,
                    on_demand: false,
                    ..GpuWorkerConfig::default()
                },
                GpuWorkerConfig {
                    enabled: true,
                    remote_url: Some("http://127.0.0.1:18188".into()),
                    on_demand: true,
                    ..GpuWorkerConfig::default()
                },
            ],
            ..AppConfig::default()
        };
        let manager = GpuManager::new(&config, reqwest::Client::new());
        let workers = manager.workers_snapshot();
        *workers[0].status.write().await = WorkerStatus::Starting;
        *workers[1].status.write().await = WorkerStatus::Idle;

        assert!(manager.first_ready_worker().await.is_none());

        *workers[0].status.write().await = WorkerStatus::Idle;
        assert_eq!(manager.first_ready_worker().await.unwrap().id, 0);
    }

    #[tokio::test]
    async fn first_ready_worker_falls_back_to_on_demand_when_no_auto_worker_enabled() {
        let config = AppConfig {
            gpu_workers: vec![
                GpuWorkerConfig {
                    enabled: false,
                    on_demand: false,
                    ..GpuWorkerConfig::default()
                },
                GpuWorkerConfig {
                    enabled: true,
                    remote_url: Some("http://127.0.0.1:18188".into()),
                    on_demand: true,
                    ..GpuWorkerConfig::default()
                },
            ],
            ..AppConfig::default()
        };
        let manager = GpuManager::new(&config, reqwest::Client::new());
        let workers = manager.workers_snapshot();
        *workers[1].status.write().await = WorkerStatus::Idle;

        assert_eq!(manager.first_ready_worker().await.unwrap().id, 1);
    }
}
