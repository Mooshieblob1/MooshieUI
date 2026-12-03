use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::process::Child;

use crate::comfyui::process::tokio_command_no_window;
use crate::error::AppError;

/// Pinned llama.cpp release. Update this constant to roll the binary forward.
/// b12500 loads the `qwen35` / `qwen35moe` architectures (Qwen3.5 to 3.8),
/// which the previous pin (b7100) could not. Since b7300 the Linux and macOS
/// assets are `.tar.gz` (Windows stays `.zip`); [`extract_all_into`] takes both.
const LLAMA_RELEASE: &str = "b12500";
const LLAMA_BASE_URL: &str = "https://github.com/ggml-org/llama.cpp/releases/download";

/// Context window the bundled llama-server is started with. llama.cpp's
/// default is 4096, which the NAI V5 system prompt alone exceeds and which
/// leaves no room for a persistent enhancer session. The frontend's
/// `LOCAL_CONTEXT_TOKENS` in `enhancerSession.ts` must match.
pub const LOCAL_CONTEXT_TOKENS: u32 = 16384;

/// Temperature every chat request is sent with unless the caller asks for
/// another through [`with_sampling`].
pub const DEFAULT_TEMPERATURE: f64 = 0.7;

/// Sampling a caller can ask for on one request, for jobs that should copy
/// rather than create (pulling characters out of a prompt, say), where the
/// usual 0.7 lets a small model drop and invent details.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sampling {
    /// Overrides [`DEFAULT_TEMPERATURE`], clamped to 0..=2.
    pub temperature: Option<f64>,
    /// Constrain the bundled llama-server to a JSON object. Only the bundled
    /// server gets it: external OpenAI-compatible servers differ in which
    /// `response_format` they accept, and some reject the request outright.
    pub json: bool,
}

tokio::task_local! {
    static SAMPLING: Sampling;
    static SYSTEM_CACHE_PREFIX: Option<String>;
}

/// Run `work` with `sampling` applied to every chat request it sends. A
/// task-local rather than one more argument on every chat function between
/// the command and the wire, since only a few callers ever set it.
pub async fn with_sampling<F: std::future::Future>(sampling: Sampling, work: F) -> F::Output {
    SAMPLING.scope(sampling, work).await
}

/// Run `work` with a static system-prompt prefix marked for prompt caching on
/// providers that support it (Anthropic and OpenRouter Anthropic models).
pub async fn with_system_cache_prefix<F: std::future::Future>(
    prefix: Option<String>,
    work: F,
) -> F::Output {
    SYSTEM_CACHE_PREFIX.scope(prefix, work).await
}

/// The sampling in force for the current request.
fn sampling() -> Sampling {
    SAMPLING.try_with(|s| *s).unwrap_or_default()
}

/// The static cacheable prefix of the current system prompt, if any.
fn system_cache_prefix() -> Option<String> {
    SYSTEM_CACHE_PREFIX.try_with(|p| p.clone()).ok().flatten()
}

/// The temperature to send, rounded to two places so an f32 from IPC does not
/// show up as 0.20000000298.
fn temperature() -> f64 {
    match sampling().temperature {
        Some(t) if t.is_finite() => (t.clamp(0.0, 2.0) * 100.0).round() / 100.0,
        _ => DEFAULT_TEMPERATURE,
    }
}

/// SHA-256 of every `LLAMA_RELEASE` asset [`assets_for`] can pick. The binary
/// is executed, so a download that does not match is never extracted. Bumping
/// `LLAMA_RELEASE` means replacing every entry; an asset missing from here is
/// refused rather than installed unverified.
const LLAMA_ASSET_SHA256: &[(&str, &str)] = &[
    (
        "llama-b12500-bin-win-vulkan-x64.zip",
        "61ca034bacfdc93f1504d4e8b7eaad7faae87fd0dd85f0b9fdb58660402cb282",
    ),
    (
        "llama-b12500-bin-win-cpu-x64.zip",
        "d6ba4bf776d22ad9c8eca1ad1217addf9654321e3fe8e23113096b4dd8f31ddb",
    ),
    (
        "llama-b12500-bin-ubuntu-x64.tar.gz",
        "decd26836af2cb9e0925e3bd5c79f7aa3740df9f2dbe88bbc57b1b4249cfd7ea",
    ),
    (
        "llama-b12500-bin-macos-arm64.tar.gz",
        "afe4188c1ffab52b9b39ea688c8fa49f1012b826282b5c11eee5e9b9c757e1aa",
    ),
    (
        "llama-b12500-bin-macos-x64.tar.gz",
        "480a5ab691ccd1eb41c7a982852fd7b499789f32608e18a2d6efcb6ce49bb4e6",
    ),
];

/// The pinned digest for a release asset, if there is one.
fn pinned_sha256(asset: &str) -> Option<&'static str> {
    LLAMA_ASSET_SHA256
        .iter()
        .find(|(name, _)| *name == asset)
        .map(|(_, digest)| *digest)
}

/// Most a remote provider may send back for one completion or model list.
/// Model lists are the big ones (a few MB at most for the aggregators).
pub(super) const RESPONSE_LIMIT: usize = 16 * 1024 * 1024;

/// How much of an error body is read. Only its first 300 characters are ever
/// shown, so there is no reason to buffer more of it.
const ERROR_BODY_LIMIT: usize = 16 * 1024;

/// How long a model switch waits for requests already sent to the old server
/// to finish before stopping it anyway. Just over `LlamaServer::chat`'s own
/// request timeout, so a switch never cuts off a request that could still
/// succeed.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(125);

/// Acceleration backend for the downloaded binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Vulkan,
    Metal,
    Cpu,
}

/// Pick the default backend for this platform (GPU-accelerated where possible).
pub fn default_backend() -> Backend {
    if cfg!(target_os = "macos") {
        Backend::Metal
    } else if cfg!(any(target_os = "windows", target_os = "linux")) {
        Backend::Vulkan
    } else {
        Backend::Cpu
    }
}

/// Archive asset name for a backend on this platform.
fn assets_for(backend: Backend) -> String {
    let t = LLAMA_RELEASE;
    #[cfg(target_os = "windows")]
    {
        match backend {
            Backend::Vulkan => format!("llama-{t}-bin-win-vulkan-x64.zip"),
            _ => format!("llama-{t}-bin-win-cpu-x64.zip"),
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = backend;
        format!("llama-{t}-bin-ubuntu-x64.tar.gz")
    }
    #[cfg(target_os = "macos")]
    {
        let _ = backend;
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        format!("llama-{t}-bin-macos-{arch}.tar.gz")
    }
}

#[cfg(target_os = "windows")]
const SERVER_BIN: &str = "llama-server.exe";
#[cfg(not(target_os = "windows"))]
const SERVER_BIN: &str = "llama-server";

/// Manages a single llama-server child process and its idle lifetime.
pub struct LlamaServer {
    bin_dir: PathBuf,
    /// When true, `bin_dir` holds a binary provisioned out-of-band (e.g. baked
    /// into the Docker image) rather than one this struct downloads. The GitHub
    /// release only ships a CPU build for Linux, so a GPU-accelerated server
    /// deployment supplies its own CUDA `llama-server` and we must not clobber
    /// it with the CPU download.
    external_binary: bool,
    child: tokio::sync::Mutex<Option<Child>>,
    port: std::sync::atomic::AtomicU16,
    active_model: std::sync::Mutex<Option<String>>,
    last_used: std::sync::Mutex<Instant>,
    watchdog_started: std::sync::atomic::AtomicBool,
    /// Number of chat requests currently in flight. The idle watchdog must not
    /// unload the server while this is non-zero, otherwise a slow CPU generation
    /// (longer than the idle timeout) gets killed mid-request.
    inflight: std::sync::atomic::AtomicU32,
    /// Serialises `ensure_running`, so two first requests cannot each spawn a
    /// server (the second replacing the first's child, whose health loop then
    /// kills the survivor) and a model switch cannot interleave with a start.
    start_lock: tokio::sync::Mutex<()>,
    /// Serialises `ensure_binary`: concurrent first uses would otherwise
    /// download and extract over the same archive path at once.
    binary_lock: tokio::sync::Mutex<()>,
    /// Random bearer key of the running server, fresh for every launch.
    /// llama-server listens on loopback with permissive CORS, so without one
    /// any local process, or any website probing localhost ports, could use
    /// the model and read `/slots`.
    api_key: std::sync::Mutex<String>,
}

impl LlamaServer {
    pub fn new(bin_dir: PathBuf, external_binary: bool) -> Self {
        Self {
            bin_dir,
            external_binary,
            child: tokio::sync::Mutex::new(None),
            port: std::sync::atomic::AtomicU16::new(0),
            active_model: std::sync::Mutex::new(None),
            last_used: std::sync::Mutex::new(Instant::now()),
            watchdog_started: std::sync::atomic::AtomicBool::new(false),
            inflight: std::sync::atomic::AtomicU32::new(0),
            start_lock: tokio::sync::Mutex::new(()),
            binary_lock: tokio::sync::Mutex::new(()),
            api_key: std::sync::Mutex::new(String::new()),
        }
    }

    pub fn server_path(&self) -> PathBuf {
        self.bin_dir.join(SERVER_BIN)
    }

    pub fn is_binary_present(&self) -> bool {
        self.server_path().exists()
    }

    /// Marker file recording which `LLAMA_RELEASE` the on-disk binary came from.
    fn version_marker(&self) -> PathBuf {
        self.bin_dir.join(".llama-release")
    }

    /// True only when the installed binary matches the currently pinned release.
    /// A missing or mismatched marker forces a re-download, so bumping
    /// `LLAMA_RELEASE` rolls existing installs forward instead of silently
    /// reusing a stale (e.g. qwen3-incapable) binary.
    fn is_binary_current(&self) -> bool {
        self.server_path().exists()
            && std::fs::read_to_string(self.version_marker())
                .map(|s| s.trim() == LLAMA_RELEASE)
                .unwrap_or(false)
    }

    /// Path to the captured llama-server stderr log (latest spawn only).
    fn log_path(&self) -> PathBuf {
        self.bin_dir.join("llama-server.log")
    }

    /// Full contents of the captured llama-server stderr log, if it exists.
    /// Used by the diagnostics export so prompt-assistant load failures are
    /// visible to remote/server-mode users who can't reach the host filesystem.
    pub fn read_server_log(&self) -> Option<String> {
        std::fs::read_to_string(self.log_path()).ok()
    }

    /// Returns the child's exit status if it has already terminated.
    async fn child_exit_status(&self) -> Option<std::process::ExitStatus> {
        let mut guard = self.child.lock().await;
        match guard.as_mut() {
            Some(child) => child.try_wait().ok().flatten(),
            None => None,
        }
    }

    /// Whether a server has passed its health check and is serving requests.
    /// A server that is still loading does not count: its port is only
    /// published once `/health` answers.
    pub fn is_running(&self) -> bool {
        self.port.load(std::sync::atomic::Ordering::SeqCst) != 0
    }

    /// Why the child spawned by `ensure_running` is no longer usable: it
    /// exited, or someone unloaded it while it was still loading. `None`
    /// while it is alive.
    async fn child_gone(&self) -> Option<String> {
        let mut guard = self.child.lock().await;
        match guard.as_mut() {
            None => Some("was stopped while the model was loading".to_string()),
            Some(child) => child
                .try_wait()
                .ok()
                .flatten()
                .map(|status| format!("exited ({status}) before becoming ready")),
        }
    }

    /// Stop the current server for a model switch without cutting off
    /// requests already sent to it.
    ///
    /// Clearing the port first makes every `chat` that has not yet counted
    /// itself in flight fail fast instead of reaching a server about to die;
    /// the ones that already did are waited for (bounded by `DRAIN_TIMEOUT`).
    /// `chat` increments `inflight` before it re-checks the port, and both
    /// sides use `SeqCst`, so no request can slip between the two.
    async fn retire(&self) {
        self.port.store(0, std::sync::atomic::Ordering::SeqCst);
        let deadline = Instant::now() + DRAIN_TIMEOUT;
        while self.inflight.load(std::sync::atomic::Ordering::SeqCst) > 0
            && Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.unload().await;
    }

    pub fn active_model(&self) -> Option<String> {
        self.active_model.lock().unwrap().clone()
    }

    fn touch(&self) {
        *self.last_used.lock().unwrap() = Instant::now();
    }

    /// Download + extract the llama-server binary for the given backend if absent.
    pub async fn ensure_binary(
        &self,
        client: &reqwest::Client,
        backend: Backend,
        progress: &(dyn Fn(&str, u64, u64, bool) + Sync),
    ) -> Result<(), AppError> {
        // A pre-provisioned (e.g. CUDA) binary is used as-is; never download over
        // it. The release download only offers a CPU build for Linux, which would
        // silently undo GPU acceleration on a server deployment.
        if self.external_binary {
            return if self.is_binary_present() {
                Ok(())
            } else {
                Err(AppError::LlmError(format!(
                    "llama-server binary not found at {} (MOOSHIEUI_LLAMA_BIN_DIR is set but the \
                     binary is missing)",
                    self.server_path().display()
                )))
            };
        }
        if self.is_binary_current() {
            return Ok(());
        }
        // Re-checked under the lock: whoever held it may just have installed
        // the binary, and downloading again would extract over files a
        // freshly started server is executing.
        let _installing = self.binary_lock.lock().await;
        if self.is_binary_current() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.bin_dir)?;
        let asset = assets_for(backend);
        let expected = pinned_sha256(&asset).ok_or_else(|| {
            AppError::LlmError(format!(
                "No pinned checksum for {asset}; refusing to install an unverified llama-server."
            ))
        })?;
        let url = format!("{LLAMA_BASE_URL}/{LLAMA_RELEASE}/{asset}");
        let archive = self.bin_dir.join(&asset);
        let digest = download_with_progress(client, &url, &archive, &asset, progress).await?;
        if !digest.eq_ignore_ascii_case(expected) {
            std::fs::remove_file(&archive).ok();
            return Err(AppError::LlmError(format!(
                "Downloaded {asset} failed checksum verification (expected {expected}, got {digest}); \
                 not installing it."
            )));
        }
        extract_all_into(&archive, &self.bin_dir)?;
        std::fs::remove_file(&archive).ok();
        if !self.is_binary_present() {
            return Err(AppError::LlmError(format!(
                "llama-server not found after extracting {}",
                self.bin_dir.display()
            )));
        }
        // Record the installed release so a future LLAMA_RELEASE bump re-downloads.
        std::fs::write(self.version_marker(), LLAMA_RELEASE).ok();
        Ok(())
    }

    /// Ensure the server is running with `model_path` loaded. Spawns + health-polls
    /// on first use or after an idle unload / model switch.
    pub async fn ensure_running(
        &self,
        client: &reqwest::Client,
        model_path: &Path,
        mmproj_path: Option<&Path>,
        model_id: &str,
        n_gpu_layers: i32,
        cpu_moe: bool,
    ) -> Result<u16, AppError> {
        // One start at a time; see `start_lock`. A second caller waits here and
        // then finds the server the first one started.
        let _starting = self.start_lock.lock().await;
        // Already running with the right model?
        if self.is_running() && self.active_model().as_deref() == Some(model_id) {
            self.touch();
            return Ok(self.port.load(std::sync::atomic::Ordering::SeqCst));
        }
        // Switching models: stop the old server once its requests are done.
        if self.is_running() {
            self.retire().await;
        } else if self.child.lock().await.is_some() {
            // A child with no published port is left over from a start whose
            // caller went away mid-load; nothing can be using it.
            self.unload().await;
        }

        let api_key = random_api_key();
        *self.api_key.lock().unwrap() = api_key.clone();
        let port = pick_free_port()?;
        // Capture llama-server stderr (where it logs model-load diagnostics such as
        // "unknown model architecture") to a file so failures are debuggable instead
        // of vanishing into a null sink.
        let log_path = self.log_path();
        let log_file = std::fs::File::create(&log_path)
            .map_err(|e| AppError::LlmError(format!("Failed to create llama-server log: {e}")))?;
        let mut cmd = tokio_command_no_window(self.server_path());
        cmd.arg("-m")
            .arg(model_path)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("-ngl")
            .arg(n_gpu_layers.to_string())
            .arg("--no-webui")
            .arg("-c")
            .arg(LOCAL_CONTEXT_TOKENS.to_string());
        if cpu_moe {
            // Expert weights stay in system RAM; attention and the KV cache
            // still run on the GPU.
            cmd.arg("--cpu-moe");
        }
        if let Some(mmproj) = mmproj_path {
            cmd.arg("--mmproj").arg(mmproj);
            // On CPU the projector follows the weights, or a busy GPU this
            // was kept off would still get the vision encoder.
            if n_gpu_layers == 0 {
                cmd.arg("--no-mmproj-offload");
            }
        }
        cmd
            // Passed through the environment rather than `--api-key`: another
            // local account can read a process's command line, but not its
            // environment. llama-server reads `LLAMA_API_KEY` as `--api-key`.
            .env("LLAMA_API_KEY", &api_key)
            .stdout(Stdio::null())
            .stderr(Stdio::from(log_file))
            // Ensure the child dies with the app even if unload() is skipped.
            .kill_on_drop(true);
        let child = cmd
            .spawn()
            .map_err(|e| AppError::LlmError(format!("Failed to spawn llama-server: {e}")))?;

        *self.child.lock().await = Some(child);

        // Health poll (up to ~180s — large models can be slow to load), but bail out
        // immediately if the child exits (e.g. an unsupported model architecture),
        // surfacing the tail of its captured stderr instead of waiting out the full
        // deadline on a process that is already dead.
        //
        // The port stays unpublished until this passes, so `is_running` is false
        // and no request is sent to a server that is still loading.
        let health = format!("http://127.0.0.1:{port}/health");
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            if let Some(reason) = self.child_gone().await {
                self.unload().await;
                return Err(AppError::LlmError(format!(
                    "llama-server {reason}{}",
                    read_log_tail(&log_path)
                )));
            }
            if Instant::now() > deadline {
                self.unload().await;
                return Err(AppError::LlmError("llama-server health timeout".into()));
            }
            // Per-request timeout: the shared http_client has no default, so a
            // stalled /health connection would otherwise block this GET forever
            // and the deadline above could never fire (the enhance hangs).
            if let Ok(resp) = client
                .get(&health)
                .bearer_auth(&api_key)
                .timeout(Duration::from_secs(5))
                .send()
                .await
            {
                if resp.status().is_success() {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }

        // Publish under the child lock: an `unload` that took the child since
        // the last check above must not be followed by a port for a server that
        // no longer exists.
        let child = self.child.lock().await;
        if child.is_none() {
            return Err(AppError::LlmError(
                "llama-server was stopped while the model was loading".into(),
            ));
        }
        *self.active_model.lock().unwrap() = Some(model_id.to_string());
        self.touch();
        self.port.store(port, std::sync::atomic::Ordering::SeqCst);
        drop(child);
        Ok(port)
    }

    /// POST a single chat completion and return the assistant message content.
    // The external `chat_*` functions take the same turn fields.
    #[allow(clippy::too_many_arguments)]
    pub async fn chat(
        &self,
        client: &reqwest::Client,
        port: u16,
        system: &str,
        history: &[super::history::ChatMessage],
        user: &str,
        max_tokens: u32,
        images: &[super::vision::VisionImage],
    ) -> Result<String, AppError> {
        // Mark a request in flight so the idle watchdog leaves the server alone
        // until generation finishes. CPU inference of a 7B model routinely runs
        // longer than the idle timeout, and `last_used` is only refreshed at the
        // start and end of this call; without the guard the watchdog unloads
        // llama-server mid-generation and the request drops with a bare
        // "error sending request". The guard decrements on every return path.
        self.inflight
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _inflight = InflightGuard(&self.inflight);
        // Counted in flight *before* this check (see `retire`): a server that
        // was switched or unloaded since `ensure_running` handed out `port` is
        // not sent anything, and one that is still current cannot be retired
        // until this request finishes.
        if self.port.load(std::sync::atomic::Ordering::SeqCst) != port {
            return Err(AppError::LlmError(
                "The local model was stopped or switched by another request. Please retry.".into(),
            ));
        }
        let api_key = self.api_key.lock().unwrap().clone();
        self.touch();
        let url = format!("http://127.0.0.1:{port}/v1/chat/completions");
        // Callers pass images only to a model loaded with its projector.
        let mut body = json!({
            "messages": super::history::openai_messages(system, history, openai_user_content(user, images)),
            "temperature": temperature(),
            "max_tokens": max_tokens,
            "stream": false,
            // Qwen3.5 and later think by default, which would spend the
            // small budgets these requests ask for before answering. Models
            // whose template has no thinking switch ignore it.
            "chat_template_kwargs": { "enable_thinking": false }
        });
        if sampling().json {
            // llama-server turns this into a grammar, so a small model cannot
            // wander off into prose or leave the object unclosed.
            body["response_format"] = json!({ "type": "json_object" });
        }
        let mut resp = match client
            .post(&url)
            .bearer_auth(&api_key)
            .json(&body)
            .timeout(chat_timeout(!images.is_empty(), false))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                // The request never completed. If the child has died the
                // connection is simply refused and we get a bare "error sending
                // request". A crash during inference is almost always an OOM kill
                // (model + KV cache exceed the container/host RAM limit, signal 9)
                // or an illegal instruction on a CPU missing a SIMD feature the
                // prebuilt binary was compiled for (signal 4). Surface the exit
                // status and the tail of the captured stderr so the cause is
                // visible instead of an opaque connection error.
                if let Some(status) = self.child_exit_status().await {
                    let log_path = self.log_path();
                    self.unload().await;
                    return Err(AppError::LlmError(format!(
                        "llama-server died during inference ({status}){}",
                        read_log_tail(&log_path)
                    )));
                }
                return Err(AppError::LlmError(format!(
                    "llama-server request failed: {e}"
                )));
            }
        };
        if !resp.status().is_success() {
            // Our own child on loopback, so its body is always safe to quote,
            // and it is the only place the reason is given: "the request
            // exceeds the available context size" reads very differently
            // from a bare 400.
            let status = resp.status();
            let body = read_limited(&mut resp, ERROR_BODY_LIMIT)
                .await
                .map(|(bytes, _)| bytes)
                .unwrap_or_default();
            return Err(AppError::LlmError(local_status_error(
                status.as_u16(),
                &String::from_utf8_lossy(&body),
            )));
        }
        let v = bounded_json(resp, RESPONSE_LIMIT, "llama-server response").await?;
        let content = completion_content(&v, "The local model")?;
        self.touch();
        Ok(content)
    }

    /// Terminate the server and clear running state.
    pub async fn unload(&self) {
        // Unpublish together with taking the child, under its lock, so this
        // can never interleave with `ensure_running` publishing a new server.
        let child = {
            let mut guard = self.child.lock().await;
            self.port.store(0, std::sync::atomic::Ordering::SeqCst);
            *self.active_model.lock().unwrap() = None;
            guard.take()
        };
        if let Some(mut child) = child {
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
    }
}

/// Decrements the in-flight request counter when a chat call returns, including
/// on early error returns, so the idle watchdog can resume unloading the server
/// once no request is active.
struct InflightGuard<'a>(&'a std::sync::atomic::AtomicU32);

impl Drop for InflightGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Build the candidate chat-completions URLs for a user-configured base URL.
///
/// The primary candidate is `{base}/chat/completions` (or the base itself when
/// the user pasted the full endpoint URL). Bases without a trailing version
/// segment (e.g. a bare Ollama `http://host:11434`) serve the OpenAI-compatible
/// API under `/v1`, so `{base}/v1/chat/completions` is offered as a 404 fallback.
fn external_chat_urls(base_url: &str) -> Vec<String> {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        return vec![base.to_string()];
    }
    versioned_candidates(base, "chat/completions")
}

/// `{base}/{path}`, plus `{base}/v1/{path}` as a 404 fallback when the base
/// carries no trailing version segment.
fn versioned_candidates(base: &str, path: &str) -> Vec<String> {
    let mut urls = vec![format!("{base}/{path}")];
    let last_segment = base.rsplit('/').next().unwrap_or("");
    let versioned = last_segment.len() >= 2
        && last_segment.starts_with('v')
        && last_segment[1..].chars().all(|c| c.is_ascii_digit());
    if !versioned {
        urls.push(format!("{base}/v1/{path}"));
    }
    urls
}

/// Candidate model-list URLs. Users who pasted a full chat-completions endpoint
/// as their base URL still get a working `/models` lookup.
fn external_models_urls(base_url: &str) -> Vec<String> {
    let base = base_url.trim().trim_end_matches('/');
    let base = base.strip_suffix("/chat/completions").unwrap_or(base);
    if base.ends_with("/models") {
        return vec![base.to_string()];
    }
    versioned_candidates(base, "models")
}

/// Per-request ceiling for a remote chat completion.
///
/// A vision turn ships up to four ~1 MP JPEGs and asks for a long answer, and
/// hosted models routinely take well over two minutes on that; a text-only
/// turn that has not answered in two minutes is not going to, unless the
/// model reasons first. xAI's own guidance is to allow reasoning calls far
/// longer than two minutes, and one cut off early is reported as the model
/// being unavailable, which hands the turn to a fallback for no reason.
fn chat_timeout(has_images: bool, reasons: bool) -> Duration {
    if has_images || reasons {
        Duration::from_secs(300)
    } else {
        Duration::from_secs(120)
    }
}

/// The message for a non-success answer from the bundled llama-server.
fn local_status_error(status: u16, body: &str) -> String {
    format!(
        "llama-server returned {status}{}",
        crate::http_error::detail_suffix(status, body)
    )
}

/// The whole cause chain of an error, outermost first.
///
/// reqwest's `Display` prints only its own kind and the URL ("error sending
/// request for url (...)"), hiding the TLS, DNS or timeout detail underneath
/// that is the only part worth reading in a log.
fn error_chain(err: &dyn std::error::Error) -> String {
    let mut out = err.to_string();
    let mut cur = err.source();
    while let Some(src) = cur {
        let text = src.to_string();
        if !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        cur = src.source();
    }
    out
}

/// Human-readable reason a request never produced a response.
///
/// A timeout is named as such (with the budget it blew) instead of being
/// buried under reqwest's generic "error sending request" wording.
fn describe_request_error(err: &reqwest::Error, timeout: Duration) -> String {
    if err.is_timeout() {
        return format!(
            "timed out after {}s waiting for the model to answer",
            timeout.as_secs()
        );
    }
    error_chain(err)
}

async fn send_external_chat(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    body: &serde_json::Value,
    timeout: Duration,
) -> Result<reqwest::Response, AppError> {
    let mut req = client.post(url).json(body).timeout(timeout);
    if !api_key.is_empty() {
        if super::comfy::is_comfy_endpoint("", url) {
            req = super::comfy::attach_comfy_headers(req, api_key);
        } else {
            req = req.bearer_auth(api_key);
        }
    }
    req.send().await.map_err(|e| {
        AppError::LlmUnavailable(format!(
            "External LLM request failed: {}",
            describe_request_error(&e, timeout)
        ))
    })
}

/// Whether an HTTP status means the provider is down or busy rather than that
/// it refused this request: 408 and 429, any 5xx, and Cloudflare's 52x and
/// Anthropic's 529 overload (both in the 5xx range). A 4xx refusal (bad key,
/// unknown model, a policy block) is the same on the next model, so it ends
/// the fallback chain instead of being retried.
fn status_is_unavailable(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 429) || status.is_server_error()
}

/// The error for a non-success status, typed by [`status_is_unavailable`].
fn status_error(status: reqwest::StatusCode, message: String) -> AppError {
    if status_is_unavailable(status) {
        AppError::LlmUnavailable(message)
    } else {
        AppError::LlmError(message)
    }
}

/// Whether an OpenAI-compatible provider/model supports Anthropic-style
/// `cache_control` content blocks in the system message.
pub fn supports_openai_system_cache(provider_id: &str, model: &str) -> bool {
    matches!(provider_id, "openrouter" | "comfy")
        && model.trim().to_ascii_lowercase().starts_with("anthropic/")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CustomBodyShape {
    /// Default OpenAI-compatible request (no extra thinking/reasoning fields).
    Bare,
    /// Thinking-off: send all common switches (`enable_thinking`, `think`,
    /// `chat_template_kwargs`, `reasoning_effort: "none"`).
    ThinkingOffAll,
    /// Thinking-off: `chat_template_kwargs: { "enable_thinking": false }` only.
    ThinkingOffTemplateKwargs,
    /// Thinking-off: top-level `enable_thinking: false` only.
    ThinkingOffFlag,
    /// Thinking-off: `reasoning_effort: "none"` only.
    ThinkingOffEffortNone,
    /// Explicit `reasoning_effort` (`Medium` / `High` or hosted provider effort).
    ReasoningEffort,
}

const CUSTOM_SHAPE_CACHE_MAX: usize = 256;
type CustomShapeKey = (String, String, bool);
static CUSTOM_SHAPE_CACHE: std::sync::Mutex<
    Option<std::collections::HashMap<CustomShapeKey, CustomBodyShape>>,
> = std::sync::Mutex::new(None);

fn custom_shape_key(base_url: &str, model: &str, is_off: bool) -> CustomShapeKey {
    (
        base_url.trim().trim_end_matches('/').to_ascii_lowercase(),
        model.trim().to_ascii_lowercase(),
        is_off,
    )
}

fn cached_custom_shape(base_url: &str, model: &str, is_off: bool) -> Option<CustomBodyShape> {
    let guard = CUSTOM_SHAPE_CACHE.lock().ok()?;
    guard
        .as_ref()?
        .get(&custom_shape_key(base_url, model, is_off))
        .copied()
}

fn record_custom_shape(base_url: &str, model: &str, tuning: &Tuning, shape: CustomBodyShape) {
    use super::reasoning::CustomThinking;
    let is_off = match tuning.custom_thinking {
        CustomThinking::Untouched => return,
        CustomThinking::Off => true,
        CustomThinking::Effort => false,
    };
    if let Ok(mut guard) = CUSTOM_SHAPE_CACHE.lock() {
        let map = guard.get_or_insert_with(std::collections::HashMap::new);
        if map.len() >= CUSTOM_SHAPE_CACHE_MAX {
            map.clear();
        }
        map.insert(custom_shape_key(base_url, model, is_off), shape);
    }
}

fn custom_shapes_for(base_url: &str, model: &str, tuning: &Tuning) -> Vec<CustomBodyShape> {
    use super::reasoning::CustomThinking;
    match tuning.custom_thinking {
        CustomThinking::Untouched => vec![if tuning.effort.is_some() {
            CustomBodyShape::ReasoningEffort
        } else {
            CustomBodyShape::Bare
        }],
        CustomThinking::Off => {
            const ORDER: &[CustomBodyShape] = &[
                CustomBodyShape::ThinkingOffAll,
                CustomBodyShape::ThinkingOffTemplateKwargs,
                CustomBodyShape::ThinkingOffFlag,
                CustomBodyShape::ThinkingOffEffortNone,
                CustomBodyShape::Bare,
            ];
            let start = cached_custom_shape(base_url, model, true)
                .and_then(|s| ORDER.iter().position(|&c| c == s))
                .unwrap_or(0);
            ORDER[start..].to_vec()
        }
        CustomThinking::Effort => {
            if cached_custom_shape(base_url, model, false) == Some(CustomBodyShape::Bare) {
                vec![CustomBodyShape::Bare]
            } else {
                vec![CustomBodyShape::ReasoningEffort, CustomBodyShape::Bare]
            }
        }
    }
}

const JSON_MODE_CACHE_MAX: usize = 256;
type JsonModeKey = (String, String);
static JSON_MODE_UNSUPPORTED: std::sync::Mutex<Option<std::collections::HashSet<JsonModeKey>>> =
    std::sync::Mutex::new(None);

fn json_mode_key(base_url: &str, model: &str) -> JsonModeKey {
    (
        base_url.trim().trim_end_matches('/').to_ascii_lowercase(),
        model.trim().to_ascii_lowercase(),
    )
}

fn is_json_mode_unsupported(base_url: &str, model: &str) -> bool {
    let Ok(guard) = JSON_MODE_UNSUPPORTED.lock() else {
        return false;
    };
    guard
        .as_ref()
        .is_some_and(|set| set.contains(&json_mode_key(base_url, model)))
}

fn record_json_mode_unsupported(base_url: &str, model: &str) {
    if let Ok(mut guard) = JSON_MODE_UNSUPPORTED.lock() {
        let set = guard.get_or_insert_with(std::collections::HashSet::new);
        if set.len() >= JSON_MODE_CACHE_MAX {
            set.clear();
        }
        set.insert(json_mode_key(base_url, model));
    }
}

fn allow_json_response_format(base_url: &str, model: &str) -> bool {
    sampling().json && !is_json_mode_unsupported(base_url, model)
}

fn with_json_response_format(mut body: serde_json::Value, include_json: bool) -> serde_json::Value {
    if include_json {
        body["response_format"] = json!({ "type": "json_object" });
    }
    body
}

/// Send a chat completion to an external OpenAI-compatible endpoint (LM Studio,
/// OpenAI, OpenRouter, Ollama, ...) instead of the bundled local llama-server.
/// `base_url` is the API root (e.g. `http://localhost:1234/v1` or
/// `https://api.openai.com/v1`); `/chat/completions` is appended. Base URLs
/// entered without the `/v1` segment are retried at `/v1/chat/completions` on
/// 404. Bearer auth is added when `api_key` is non-empty.
///
/// With `images`, the user turn becomes a content-block array carrying one
/// `data:` URI per image alongside the text, in the order given. Endpoints that
/// ignore images still see the text block, so the worst case is a text-only
/// answer rather than an error.
// One argument over the lint's threshold, and the caller already passes them
// individually; a struct would only move the same fields somewhere else.
#[allow(clippy::too_many_arguments)]
pub async fn chat_external(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    system: &str,
    history: &[super::history::ChatMessage],
    user: &str,
    max_tokens: u32,
    images: &[super::vision::VisionImage],
    tuning: &Tuning,
) -> Result<String, AppError> {
    let user_content = if !images.is_empty()
        && super::comfy::is_comfy_endpoint("", base_url)
        && !api_key.trim().is_empty()
    {
        comfy_user_content(client, api_key, user, images).await
    } else {
        openai_user_content(user, images)
    };
    let retry_user_content =
        super::comfy::is_comfy_endpoint("", base_url).then(|| user_content.clone());
    let cache_prefix = if tuning.cache_system {
        system_cache_prefix()
    } else {
        None
    };
    let messages = super::history::openai_messages_with_cache(
        system,
        cache_prefix.as_deref(),
        history,
        user_content,
    );
    let shapes = custom_shapes_for(base_url, model, tuning);
    let urls = external_chat_urls(base_url);
    let timeout = chat_timeout(!images.is_empty(), tuning.reasons);
    let use_json_format = allow_json_response_format(base_url, model);
    let first_body = with_json_response_format(
        openai_body_with_shape(model, &messages, max_tokens, tuning, shapes[0]),
        use_json_format,
    );
    let mut active_url = &urls[0];
    let mut resp = send_external_chat(client, active_url, api_key, &first_body, timeout).await?;
    if resp.status().as_u16() == 404 && urls.len() > 1 {
        // A user-entered base URL can carry credentials (`user:pass@`) or a
        // `?key=` query, and this log ends up in exported diagnostics.
        log::info!(
            "[prompt-assistant] {} returned 404, retrying at {}",
            crate::commands::api::redact_url_secrets(&urls[0]),
            crate::commands::api::redact_url_secrets(&urls[1])
        );
        active_url = &urls[1];
        resp = send_external_chat(client, active_url, api_key, &first_body, timeout).await?;
    }
    let mut used_shape = shapes[0];
    if shapes.len() > 1 && matches!(resp.status().as_u16(), 400 | 422) {
        for &next_shape in &shapes[1..] {
            let body = with_json_response_format(
                openai_body_with_shape(model, &messages, max_tokens, tuning, next_shape),
                use_json_format,
            );
            used_shape = next_shape;
            resp = send_external_chat(client, active_url, api_key, &body, timeout).await?;
            if !matches!(resp.status().as_u16(), 400 | 422) {
                break;
            }
        }
    }
    // Some OpenAI-compatible servers reject `response_format` outright even on
    // bare bodies; drop it once and remember per `(base_url, model)`.
    if use_json_format && matches!(resp.status().as_u16(), 400 | 422) {
        record_json_mode_unsupported(base_url, model);
        let fallback_body =
            openai_body_with_shape(model, &messages, max_tokens, tuning, used_shape);
        resp = send_external_chat(client, active_url, api_key, &fallback_body, timeout).await?;
    }
    // Comfy's OpenRouter Pydantic model (`OpenRouterChatRequest`) rejects
    // undeclared fields like `max_tokens`/`temperature` or `cache_control`
    // blocks if strict validation is active; retry once with minimal body.
    if let Some(plain_user_content) =
        retry_user_content.filter(|_| matches!(resp.status().as_u16(), 400 | 422))
    {
        let plain_messages =
            super::history::openai_messages_with_cache(system, None, history, plain_user_content);
        let mut minimal_body = json!({
            "model": model,
            "messages": plain_messages,
            "stream": false
        });
        if tuning.nested {
            if let Some(effort) = &tuning.effort {
                minimal_body["reasoning"] = if tuning.exclude_reasoning {
                    json!({ "effort": effort, "exclude": true })
                } else {
                    json!({ "effort": effort })
                };
            }
        }
        resp = send_external_chat(client, active_url, api_key, &minimal_body, timeout).await?;
    }
    if !resp.status().is_success() {
        let status = resp.status();
        let detail = error_detail(resp).await;
        if let Some(mapped) =
            super::openrouter::map_http_error("", base_url, status, model, &detail)
        {
            return Err(mapped);
        }
        if let Some(mapped) = super::comfy::map_http_error("", base_url, status, &detail) {
            return Err(mapped);
        }
        let hint = if status.as_u16() == 404 {
            " (check that the base URL is an OpenAI-compatible API root, e.g. http://localhost:11434/v1)"
        } else {
            ""
        };
        return Err(status_error(
            status,
            format!("External LLM returned {status}{detail}{hint}"),
        ));
    }
    record_custom_shape(base_url, model, tuning, used_shape);
    if super::comfy::is_comfy_endpoint("", base_url) {
        if let Some(header_val) = resp
            .headers()
            .get(super::comfy::PRICE_CREDITS_HEADER)
            .and_then(|v| v.to_str().ok())
        {
            log::info!("[prompt-assistant] Comfy credits used: {header_val}");
        }
    }
    let v = bounded_json(resp, RESPONSE_LIMIT, "external LLM response").await?;
    if super::comfy::is_comfy_endpoint("", base_url) {
        if let Some(cost) = v["usage"]["cost"].as_f64().filter(|c| c.is_finite()) {
            log::info!("[prompt-assistant] Comfy OpenRouter usage cost USD: {cost:.6}");
        }
    }
    completion_content(&v, "The external model")
}

/// Per-model adjustments to an OpenAI-style chat request for a model that
/// reasons. The default leaves the request exactly as it always was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tuning {
    /// The effort to ask for, if any.
    pub effort: Option<String>,
    /// OpenRouter's `reasoning: {effort}` rather than the top-level
    /// `reasoning_effort` xAI and OpenAI take.
    pub nested: bool,
    /// An OpenAI reasoning model: `max_completion_tokens` instead of
    /// `max_tokens`, and no `temperature`, both of which it rejects.
    pub openai_reasoning: bool,
    /// Tokens added to `max_tokens` so thinking does not eat the answer.
    pub headroom: u32,
    /// The model reasons, so it gets the longer timeout.
    pub reasons: bool,
    /// How a custom OpenAI-compatible server handles thinking/reasoning, with
    /// safe fallback when unknown fields are rejected.
    pub custom_thinking: super::reasoning::CustomThinking,
    /// Whether this `(provider, model)` accepts Anthropic-style `cache_control`
    /// blocks on the system message (OpenRouter Anthropic models).
    pub cache_system: bool,
    /// When `nested` is true, emit `reasoning.exclude: true` so reasoning traces
    /// stay internal and don't trigger trace leakage (matching Comfy's OpenRouter node).
    pub exclude_reasoning: bool,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            effort: None,
            nested: false,
            openai_reasoning: false,
            headroom: 0,
            reasons: false,
            custom_thinking: super::reasoning::CustomThinking::Untouched,
            cache_system: false,
            exclude_reasoning: false,
        }
    }
}

fn is_nous_reasoning_model(model: &str) -> bool {
    let m = model.trim().to_ascii_lowercase();
    [
        "deepseek-r1",
        "qwq",
        "kimi",
        "thinking",
        "reasoner",
        "o1",
        "o3",
        "o4",
        "gpt-5",
        "gpt-6",
        "grok-4",
        "grok-5",
        "claude-sonnet-5",
        "claude-opus-5",
        "hermes-4",
    ]
    .iter()
    .any(|k| m.contains(k))
}

/// The tuning for `model` on `provider_id`. See [`super::reasoning`].
pub async fn tuning_for(
    client: &reqwest::Client,
    provider_id: &str,
    base: &str,
    model: &str,
    setting: super::reasoning::Setting,
) -> Tuning {
    use super::reasoning as r;
    if super::providers::is_custom_endpoint(provider_id) {
        let custom_thinking = r::custom(setting);
        let (effort, headroom) = match custom_thinking {
            r::CustomThinking::Effort => {
                let level = match setting {
                    r::Setting::Medium => "medium",
                    r::Setting::High => "high",
                    _ => "low",
                };
                (Some(level.to_string()), r::headroom(Some(level)))
            }
            r::CustomThinking::Off | r::CustomThinking::Untouched => (None, 0),
        };
        return Tuning {
            reasons: true,
            effort,
            headroom,
            custom_thinking,
            ..Tuning::default()
        };
    }
    match provider_id {
        // xAI does not count reasoning against `max_tokens` (Grok 4.5 has
        // been answering inside a 96-token budget at its default `high`), so
        // no headroom; only the effort and the timeout change.
        "xai" | "xai-oauth" => {
            let efforts = r::xai(model);
            Tuning {
                effort: efforts.as_ref().and_then(|e| r::pick(setting, e)),
                reasons: r::xai_reasons(model),
                ..Tuning::default()
            }
        }
        "openai" => match r::openai(model) {
            Some(efforts) => {
                let effort = r::pick(setting, &efforts);
                let level = r::effective(effort.as_deref(), &efforts).unwrap_or("medium");
                Tuning {
                    headroom: r::headroom(Some(level)),
                    effort,
                    openai_reasoning: true,
                    reasons: true,
                    ..Tuning::default()
                }
            }
            None => Tuning::default(),
        },
        "openrouter" => {
            let cache_system = supports_openai_system_cache(provider_id, model);
            match r::openrouter(client, base, model).await {
                Some(m) if m.on_by_default => {
                    let effort = r::pick(setting, &m.efforts);
                    let level = r::effective(effort.as_deref(), &m.efforts).unwrap_or("medium");
                    Tuning {
                        headroom: r::headroom(Some(level)),
                        effort,
                        nested: true,
                        reasons: true,
                        cache_system,
                        ..Tuning::default()
                    }
                }
                _ => Tuning {
                    cache_system,
                    ..Tuning::default()
                },
            }
        }
        "comfy" => {
            let cache_system = supports_openai_system_cache(provider_id, model);
            match super::comfy::reasoning_profile(model) {
                Some((supported, always_on))
                    if always_on || setting != r::Setting::ModelDefault =>
                {
                    let efforts = r::ModelEfforts {
                        supported: supported.iter().map(|s| s.to_string()).collect(),
                        default: always_on.then(|| "high".to_string()),
                    };
                    let effort = r::pick(setting, &efforts);
                    let level = r::effective(effort.as_deref(), &efforts).unwrap_or("medium");
                    Tuning {
                        headroom: r::headroom(Some(level)),
                        effort,
                        nested: true,
                        reasons: true,
                        cache_system,
                        exclude_reasoning: true,
                        ..Tuning::default()
                    }
                }
                _ => Tuning {
                    cache_system,
                    ..Tuning::default()
                },
            }
        }
        "nous" => {
            if !is_nous_reasoning_model(model) {
                return Tuning::default();
            }
            match setting {
                r::Setting::ModelDefault => Tuning {
                    reasons: true,
                    headroom: r::headroom(Some("medium")),
                    ..Tuning::default()
                },
                r::Setting::Low | r::Setting::Medium | r::Setting::High => {
                    let level = match setting {
                        r::Setting::Medium => "medium",
                        r::Setting::High => "high",
                        _ => "low",
                    };
                    Tuning {
                        reasons: true,
                        effort: Some(level.to_string()),
                        headroom: r::headroom(Some(level)),
                        custom_thinking: r::CustomThinking::Effort,
                        ..Tuning::default()
                    }
                }
            }
        }
        _ => Tuning::default(),
    }
}

/// The JSON body of an OpenAI-style chat completion.
#[cfg_attr(not(test), allow(dead_code))]
fn openai_body(
    model: &str,
    messages: serde_json::Value,
    max_tokens: u32,
    tuning: &Tuning,
) -> serde_json::Value {
    let shape = match tuning.custom_thinking {
        super::reasoning::CustomThinking::Off => CustomBodyShape::ThinkingOffAll,
        super::reasoning::CustomThinking::Effort | super::reasoning::CustomThinking::Untouched => {
            if tuning.effort.is_some() {
                CustomBodyShape::ReasoningEffort
            } else {
                CustomBodyShape::Bare
            }
        }
    };
    openai_body_with_shape(model, &messages, max_tokens, tuning, shape)
}

fn openai_body_with_shape(
    model: &str,
    messages: &serde_json::Value,
    max_tokens: u32,
    tuning: &Tuning,
    shape: CustomBodyShape,
) -> serde_json::Value {
    let mut body = json!({
        "model": model,
        "messages": messages,
        "stream": false
    });
    let limit = max_tokens.saturating_add(tuning.headroom);
    if tuning.openai_reasoning {
        body["max_completion_tokens"] = json!(limit);
    } else {
        body["temperature"] = json!(temperature());
        body["max_tokens"] = json!(limit);
    }
    match shape {
        CustomBodyShape::Bare => {}
        CustomBodyShape::ThinkingOffAll => {
            body["enable_thinking"] = json!(false);
            body["think"] = json!(false);
            body["chat_template_kwargs"] = json!({ "enable_thinking": false });
            body["reasoning_effort"] = json!("none");
        }
        CustomBodyShape::ThinkingOffTemplateKwargs => {
            body["chat_template_kwargs"] = json!({ "enable_thinking": false });
        }
        CustomBodyShape::ThinkingOffFlag => {
            body["enable_thinking"] = json!(false);
        }
        CustomBodyShape::ThinkingOffEffortNone => {
            body["reasoning_effort"] = json!("none");
        }
        CustomBodyShape::ReasoningEffort => {
            if let Some(effort) = &tuning.effort {
                if tuning.nested {
                    body["reasoning"] = if tuning.exclude_reasoning {
                        json!({ "effort": effort, "exclude": true })
                    } else {
                        json!({ "effort": effort })
                    };
                } else {
                    body["reasoning_effort"] = json!(effort);
                }
            }
        }
    }
    body
}

/// The user turn of an OpenAI-style chat request, with any images inlined.
///
/// A bare string when there is nothing to look at: the array form is legal
/// either way, but some OpenAI-compatible servers only accept the string.
fn openai_user_content(user: &str, images: &[super::vision::VisionImage]) -> serde_json::Value {
    if images.is_empty() {
        return json!(user);
    }
    // Text first, then the images in the order the caller listed them --
    // the user turn refers to them by position ("image 2"), so the order
    // here is part of the contract rather than an implementation detail.
    let mut parts = vec![json!({ "type": "text", "text": user })];
    parts.extend(images.iter().map(|img| {
        json!({
            "type": "image_url",
            "image_url": {
                "url": format!("data:{};base64,{}", img.media_type, img.base64)
            }
        })
    }));
    json!(parts)
}

async fn comfy_user_content(
    client: &reqwest::Client,
    api_key: &str,
    user: &str,
    images: &[super::vision::VisionImage],
) -> serde_json::Value {
    let mut parts = Vec::with_capacity(images.len() + 1);
    parts.push(json!({ "type": "text", "text": user }));
    for img in images {
        let url = match super::comfy::upload_image(client, api_key, img).await {
            Ok(download_url) => download_url,
            Err(e) => {
                log::warn!(
                    "[prompt-assistant] Comfy storage upload failed, falling back to data URI: {e}"
                );
                format!("data:{};base64,{}", img.media_type, img.base64)
            }
        };
        parts.push(json!({
            "type": "image_url",
            "image_url": { "url": url }
        }));
    }
    json!(parts)
}

/// Pull the assistant text out of a chat completion, naming why it can be missing.
///
/// A reasoning model streams its thinking into a separate `reasoning` (Ollama)
/// or `reasoning_content` (DeepSeek, vLLM) field that is billed against the
/// same `max_tokens` budget as the answer. Give one a budget too small and it
/// returns HTTP 200 carrying thousands of tokens of thinking and an empty
/// `content`. Returning that empty string as success pushed the failure
/// downstream, where every caller had to guess at it: the prompt assistant
/// cached "" as this model's considered answer and later callers saw an
/// unexplained blank rather than a limit that wants raising.
fn completion_content(v: &serde_json::Value, source: &str) -> Result<String, AppError> {
    if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
        let code = err["code"]
            .as_i64()
            .map(|c| c.to_string())
            .or_else(|| err["code"].as_u64().map(|c| c.to_string()))
            .or_else(|| err["code"].as_str().map(str::to_string))
            .unwrap_or_else(|| "unknown".to_string());
        let msg = err["message"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("no message");
        if code == "429" {
            return Err(AppError::LlmUnavailable(format!(
                "{source} rate limit reached ({code}): {msg}"
            )));
        }
        return Err(AppError::LlmError(format!(
            "{source} error ({code}): {msg}"
        )));
    }
    let choice = &v["choices"][0];
    let content = choice["message"]["content"].as_str().unwrap_or("");
    if !content.trim().is_empty() {
        return Ok(content.to_string());
    }
    if let Some(refusal) = choice["message"]["refusal"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Err(AppError::LlmError(format!(
            "{source} refused to respond: {refusal}"
        )));
    }
    let reasoned = ["reasoning", "reasoning_content"].iter().any(|k| {
        !choice["message"][*k]
            .as_str()
            .unwrap_or("")
            .trim()
            .is_empty()
    });
    if reasoned && choice["finish_reason"].as_str() == Some("length") {
        return Err(AppError::LlmError(format!(
            "{source} spent its entire token budget on reasoning and returned no answer. Raise the token limit or choose a model that does not reason."
        )));
    }
    Err(AppError::LlmError(format!(
        "{source} returned an empty response."
    )))
}

/// `anthropic-version` header required on every Messages API request.
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Anthropic's API root, used when the config carries no base URL.
const ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com/v1";

fn anthropic_url(base_url: &str, path: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let base = if base.is_empty() {
        ANTHROPIC_BASE_URL
    } else {
        base
    };
    format!("{base}/{path}")
}

/// The start of an error response body, formatted to follow the status in a
/// message (`": <first 300 characters>"`), or empty when there is nothing to
/// show or it must not be shown.
///
/// A custom provider's base URL is chosen by a moderator, and quoting whatever
/// answered would turn the error message into a way to read internal HTTP
/// services (routers, cloud metadata, admin panels). So bodies from private
/// and link-local addresses are withheld; the status code still is reported.
/// Loopback stays quotable: that is where self-hosted LLM servers live and
/// their error text is what makes them debuggable.
async fn error_detail(mut resp: reqwest::Response) -> String {
    if !may_quote_body(&resp) {
        return " (response body withheld: the server is on a private network address)".to_string();
    }
    let body = match read_limited(&mut resp, ERROR_BODY_LIMIT).await {
        Ok((bytes, _)) => bytes,
        Err(_) => return String::new(),
    };
    crate::http_error::detail_suffix(resp.status().as_u16(), &String::from_utf8_lossy(&body))
}

/// Whether the body of `resp` may be quoted back in an error message. Checks
/// both the host the final (post-redirect) URL names and, when known, the
/// address actually connected to, so neither a redirect nor a public name
/// that resolves to a private address gets around it.
fn may_quote_body(resp: &reqwest::Response) -> bool {
    host_may_quote(resp.url()) && resp.remote_addr().is_none_or(|a| ip_may_quote(a.ip()))
}

/// Host-name half of [`may_quote_body`]. Names that only resolve inside a
/// network (single-label hosts and private-use suffixes) count as private.
fn host_may_quote(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip_may_quote(std::net::IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => ip_may_quote(std::net::IpAddr::V6(ip)),
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            if name == "localhost" || name.ends_with(".localhost") {
                return true;
            }
            const PRIVATE_SUFFIXES: &[&str] = &[
                ".local",
                ".localdomain",
                ".internal",
                ".intranet",
                ".lan",
                ".home",
                ".home.arpa",
                ".corp",
            ];
            name.contains('.') && !PRIVATE_SUFFIXES.iter().any(|s| name.ends_with(s))
        }
        None => false,
    }
}

/// Address half of [`may_quote_body`]: loopback and public addresses may be
/// quoted; private, link-local, CGNAT and unspecified ones may not.
fn ip_may_quote(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            // 100.64.0.0/10, shared address space (carrier NAT, tailnets).
            let shared = a == 100 && (64..128).contains(&b);
            v4.is_loopback()
                || !(v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || shared)
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return ip_may_quote(std::net::IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            let unique_local = first & 0xfe00 == 0xfc00;
            let link_local = first & 0xffc0 == 0xfe80;
            v6.is_loopback() || !(v6.is_unspecified() || unique_local || link_local)
        }
    }
}

/// Read at most `limit` bytes of a body. The flag reports whether more was
/// left unread. The request's own timeout still bounds how long this takes.
pub(crate) async fn read_limited(
    resp: &mut reqwest::Response,
    limit: usize,
) -> Result<(Vec<u8>, bool), reqwest::Error> {
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        let room = limit - body.len();
        if chunk.len() > room {
            body.extend_from_slice(&chunk[..room]);
            return Ok((body, true));
        }
        body.extend_from_slice(&chunk);
    }
    Ok((body, false))
}

/// Parse a JSON body of at most `limit` bytes. A provider (or whatever a
/// custom base URL points at) can otherwise stream an unbounded body into
/// memory. `what` names the response in error messages.
pub(crate) async fn bounded_json(
    mut resp: reqwest::Response,
    limit: usize,
    what: &str,
) -> Result<serde_json::Value, AppError> {
    let (body, truncated) = read_limited(&mut resp, limit)
        .await
        .map_err(|e| AppError::LlmError(format!("Bad {what}: {e}")))?;
    if truncated {
        return Err(AppError::LlmError(format!(
            "Bad {what}: larger than {} MB",
            limit / (1024 * 1024)
        )));
    }
    serde_json::from_slice(&body).map_err(|e| AppError::LlmError(format!("Bad {what}: {e}")))
}

/// Send a chat completion to Anthropic's Messages API.
///
/// Anthropic is not OpenAI-compatible: the path is `/messages`, auth is the
/// `x-api-key` header rather than a bearer token, `anthropic-version` is
/// mandatory, the system prompt is a top-level field instead of a message, and
/// the answer arrives as a list of content blocks.
///
/// `images` lead the user turn, which is what Anthropic recommends: the model
/// reads the pictures before the instruction that refers to them, and in the
/// order the caller listed them so that "image 2" resolves.
// One argument over the lint's threshold; see `chat_external`.
#[allow(clippy::too_many_arguments)]
pub async fn chat_anthropic(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    system: &str,
    history: &[super::history::ChatMessage],
    user: &str,
    max_tokens: u32,
    images: &[super::vision::VisionImage],
    effort: super::reasoning::Setting,
) -> Result<String, AppError> {
    if api_key.trim().is_empty() {
        return Err(AppError::LlmError(
            "Anthropic requires an API key. Add one in Settings > Prompt Assistant.".into(),
        ));
    }
    let user_content = if images.is_empty() {
        json!(user)
    } else {
        // Images before the text, which is what Anthropic's own guidance asks
        // for, and in the order the caller listed them: the user turn names
        // them by position.
        let mut parts: Vec<serde_json::Value> = images
            .iter()
            .map(|img| {
                json!({
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": img.media_type,
                        "data": img.base64
                    }
                })
            })
            .collect();
        parts.push(json!({ "type": "text", "text": user }));
        json!(parts)
    };
    let claude = super::reasoning::anthropic(model);
    let cache_prefix = system_cache_prefix();
    let body = anthropic_body_cached(
        &claude,
        effort,
        model,
        system,
        cache_prefix.as_deref(),
        super::history::anthropic_messages(history, user_content),
        max_tokens,
    );
    let timeout = chat_timeout(!images.is_empty(), claude.thinks);
    let resp = client
        .post(anthropic_url(base_url, "messages"))
        .header("x-api-key", api_key)
        .header("anthropic-version", ANTHROPIC_VERSION)
        .json(&body)
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| {
            AppError::LlmUnavailable(format!(
                "Anthropic request failed: {}",
                describe_request_error(&e, timeout)
            ))
        })?;
    if !resp.status().is_success() {
        let status = resp.status();
        let detail = error_detail(resp).await;
        return Err(status_error(
            status,
            format!("Anthropic returned {status}{detail}"),
        ));
    }
    let v = bounded_json(resp, RESPONSE_LIMIT, "Anthropic response").await?;
    anthropic_text(&v)
}

/// The JSON body of a Messages API request, shaped for the model.
///
/// Claude models from Opus 4.7 on reject a non-default `temperature`, so it
/// is only sent to the ones that still take it. Models that think unasked
/// (the 5 generation on) get the chosen effort and room in `max_tokens` for
/// the thinking, which Anthropic counts against the same limit as the answer.
#[cfg_attr(not(test), allow(dead_code))]
fn anthropic_body(
    claude: &super::reasoning::Claude,
    effort: super::reasoning::Setting,
    model: &str,
    system: &str,
    messages: serde_json::Value,
    max_tokens: u32,
) -> serde_json::Value {
    anthropic_body_cached(claude, effort, model, system, None, messages, max_tokens)
}

fn anthropic_body_cached(
    claude: &super::reasoning::Claude,
    effort: super::reasoning::Setting,
    model: &str,
    system: &str,
    cache_prefix: Option<&str>,
    messages: serde_json::Value,
    max_tokens: u32,
) -> serde_json::Value {
    use super::history::{split_system, system_cache_blocks, SystemPrompt};
    use super::reasoning as r;
    let system_val = match split_system(system, cache_prefix) {
        SystemPrompt::Plain(s) => json!(s),
        SystemPrompt::Cached { prefix, suffix } => system_cache_blocks(prefix, suffix),
    };
    let mut body = json!({
        "model": model,
        "system": system_val,
        "messages": messages
    });
    let mut limit = max_tokens;
    if claude.sampling {
        body["temperature"] = json!(temperature());
    }
    if claude.thinks {
        let picked = r::pick(effort, &claude.efforts);
        limit = limit.saturating_add(r::headroom(r::effective(
            picked.as_deref(),
            &claude.efforts,
        )));
        if let Some(level) = picked {
            body["output_config"] = json!({ "effort": level });
        }
    }
    body["max_tokens"] = json!(limit);
    body
}

/// Pull the answer out of a Messages API response.
///
/// Every text block is concatenated, since a response can lead with a
/// non-text block. A reply with no text at all is an error, for the same
/// reason [`completion_content`] gives: an empty "answer" returned as success
/// gets cached and shown downstream as if the model had meant it.
fn anthropic_text(v: &serde_json::Value) -> Result<String, AppError> {
    let blocks = v["content"].as_array();
    let text = blocks
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b["type"] == "text")
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    if !text.trim().is_empty() {
        return Ok(text);
    }
    let stop_reason = v["stop_reason"].as_str();
    let thought = blocks.is_some_and(|blocks| {
        blocks
            .iter()
            .any(|b| b["type"] == "thinking" || b["type"] == "redacted_thinking")
    });
    if thought && stop_reason == Some("max_tokens") {
        return Err(AppError::LlmError(
            "Anthropic spent its entire token budget on thinking and returned no answer. \
             Raise the token limit or choose a model without extended thinking."
                .into(),
        ));
    }
    Err(AppError::LlmError(match stop_reason {
        Some(reason) => format!("Anthropic returned an empty response (stop reason: {reason})."),
        None => "Anthropic returned an empty response.".to_string(),
    }))
}

/// Send a chat completion to whichever external provider is configured,
/// picking the wire format from the provider registry.
// One more argument than the per-wire helpers it dispatches to, which are
// themselves at the limit. Bundling them into a struct would only move the
// same fields somewhere else.
#[allow(clippy::too_many_arguments)]
pub async fn chat_provider(
    client: &reqwest::Client,
    provider_id: &str,
    base_url: &str,
    api_key: &str,
    model: &str,
    system: &str,
    history: &[super::history::ChatMessage],
    user: &str,
    max_tokens: u32,
    images: &[super::vision::VisionImage],
    effort: &str,
) -> Result<String, AppError> {
    let effort = super::reasoning::Setting::parse(effort);
    let base = super::providers::effective_base_url(provider_id, base_url);
    match super::providers::wire_for(provider_id) {
        super::providers::Wire::Companion => {
            // One text turn per request, so the session is written into it.
            let user = super::history::single_turn_text(history, user);
            super::companion::chat(provider_id, model, system, &user, images, None, effort).await
        }
        super::providers::Wire::Anthropic => {
            chat_anthropic(
                client, &base, api_key, model, system, history, user, max_tokens, images, effort,
            )
            .await
        }
        super::providers::Wire::OpenAiCompatible => {
            if base.is_empty() {
                return Err(AppError::LlmError(
                    "No API base URL is set for the external LLM (Settings > Prompt Assistant)."
                        .into(),
                ));
            }
            let tuning = tuning_for(client, provider_id, &base, model, effort).await;
            chat_external(
                client, &base, api_key, model, system, history, user, max_tokens, images, &tuning,
            )
            .await
        }
    }
}

/// The models to try in order: the configured one, then each fallback that is
/// not blank and not already listed.
pub fn model_chain(primary: &str, fallbacks: &[String]) -> Vec<String> {
    let mut chain = vec![primary.trim().to_string()];
    for m in fallbacks {
        let m = m.trim();
        if !m.is_empty() && !chain.iter().any(|c| c == m) {
            chain.push(m.to_string());
        }
    }
    chain
}

/// [`chat_provider`] down a chain of models on the same provider.
///
/// `effort` is `AppConfig::llm_reasoning_effort`; see [`super::reasoning`].
///
/// The next model is tried only when the previous one was unavailable (see
/// [`AppError::is_llm_unavailable`]); any other failure is returned at once,
/// since a refused request would be refused again. When every model is
/// unavailable the last error is returned, still typed as unavailable, so the
/// caller can fall back further to the bundled local model.
// Same argument list as `chat_provider`, with the model list in place of one model.
#[allow(clippy::too_many_arguments)]
pub async fn chat_provider_chain(
    client: &reqwest::Client,
    provider_id: &str,
    base_url: &str,
    api_key: &str,
    models: &[String],
    system: &str,
    history: &[super::history::ChatMessage],
    user: &str,
    max_tokens: u32,
    images: &[super::vision::VisionImage],
    effort: &str,
) -> Result<String, AppError> {
    let mut last = None;
    for (i, model) in models.iter().enumerate() {
        if i > 0 {
            log::warn!(
                "[prompt-assistant] {} unavailable, trying fallback model {model}",
                models[i - 1]
            );
        }
        match chat_provider(
            client,
            provider_id,
            base_url,
            api_key,
            model,
            system,
            history,
            user,
            max_tokens,
            images,
            effort,
        )
        .await
        {
            Err(e) if e.is_llm_unavailable() => last = Some(e),
            other => return other,
        }
    }
    Err(last.unwrap_or_else(|| AppError::LlmError("No external LLM model is set.".into())))
}

/// List the model ids a provider exposes.
///
/// Both wire formats answer `GET {root}/models` with `{"data": [{"id": ...}]}`;
/// only the auth headers differ. Doubles as the credential round-trip check in
/// the settings UI: a bad key fails here with the provider's own message.
pub async fn list_models(
    client: &reqwest::Client,
    provider_id: &str,
    base_url: &str,
    api_key: &str,
) -> Result<Vec<String>, AppError> {
    if super::companion::is_companion(provider_id) {
        return super::companion::models(provider_id).await;
    }
    if provider_id == "comfy" {
        return Ok(super::comfy::list_models());
    }
    let anthropic = super::providers::wire_for(provider_id) == super::providers::Wire::Anthropic;
    let base = super::providers::effective_base_url(provider_id, base_url);
    let urls = if anthropic {
        vec![anthropic_url(&base, "models?limit=1000")]
    } else {
        if base.is_empty() {
            return Err(AppError::LlmError(
                "No API base URL is set for the external LLM (Settings > Prompt Assistant).".into(),
            ));
        }
        external_models_urls(&base)
    };
    let send = |url: String| {
        let mut req = client.get(url).timeout(Duration::from_secs(30));
        if anthropic {
            req = req
                .header("x-api-key", api_key)
                .header("anthropic-version", ANTHROPIC_VERSION);
        } else if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }
        req.send()
    };
    let mut resp = send(urls[0].clone()).await.map_err(|e| {
        AppError::LlmError(format!(
            "Model list request failed: {}",
            describe_request_error(&e, Duration::from_secs(30))
        ))
    })?;
    if resp.status().as_u16() == 404 && urls.len() > 1 {
        resp = send(urls[1].clone()).await.map_err(|e| {
            AppError::LlmError(format!(
                "Model list request failed: {}",
                describe_request_error(&e, Duration::from_secs(30))
            ))
        })?;
    }
    if !resp.status().is_success() {
        let status = resp.status();
        let detail = error_detail(resp).await;
        return Err(AppError::LlmError(format!(
            "Model list returned {status}{detail}"
        )));
    }
    let v = bounded_json(resp, RESPONSE_LIMIT, "model list response").await?;
    let mut ids: Vec<String> = v["data"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m["id"].as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids.dedup();
    // Ollama serves this list with no modality information, so a text-only model
    // looks exactly like a VLM here. Its own API does know, and every job the
    // prompt assistant does can involve an image, so narrow the picker to models
    // that can actually see one. Keep the full list when the probe finds nothing:
    // an empty picker reads as a broken request, and the field is free text, so a
    // user who wants a text-only model can still type its id.
    if !anthropic {
        if let Some(vision) = super::vision::ollama_vision_models(client, &base).await {
            let kept: Vec<String> = ids
                .iter()
                .filter(|id| {
                    vision
                        .iter()
                        .any(|name| super::vision::model_id_matches(id, name))
                })
                .cloned()
                .collect();
            if kept.is_empty() {
                log::info!(
                    "[prompt-assistant] Ollama reported no vision-capable models; \
                     keeping the unfiltered list"
                );
            } else {
                log::info!(
                    "[prompt-assistant] Ollama: {} of {} models are vision-capable",
                    kept.len(),
                    ids.len()
                );
                return Ok(kept);
            }
        }
    }
    Ok(ids)
}

/// Idle watchdog implemented as a free function so it can hold an Arc clone.
pub fn start_idle_watchdog(server: std::sync::Arc<LlamaServer>, idle_secs: u64) {
    if server
        .watchdog_started
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return; // already running
    }
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            if !server.is_running() {
                continue;
            }
            // Never unload while a request is in flight (a slow CPU generation can
            // outlast the idle timeout); refresh the idle clock so the countdown
            // restarts only once the request completes.
            if server.inflight.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                server.touch();
                continue;
            }
            let idle = server.last_used.lock().unwrap().elapsed().as_secs();
            if idle >= idle_secs {
                log::info!("[prompt-assistant] idle {idle}s, unloading llama-server");
                server.unload().await;
            }
        }
    });
}

/// Read the last few non-empty lines of the llama-server log, formatted for
/// appending to an error message. Returns an empty string if the log is missing
/// or blank.
fn read_log_tail(path: &Path) -> String {
    match std::fs::read_to_string(path) {
        Ok(s) => {
            let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
            if lines.is_empty() {
                return String::new();
            }
            let start = lines.len().saturating_sub(6);
            format!(":\n{}", lines[start..].join("\n"))
        }
        Err(_) => String::new(),
    }
}

fn pick_free_port() -> Result<u16, AppError> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| AppError::LlmError(format!("No free port: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| AppError::LlmError(e.to_string()))?
        .port();
    Ok(port)
}

/// A fresh bearer key for one llama-server launch: 32 random bytes, hex.
fn random_api_key() -> String {
    use rand::RngExt;
    let mut rng = rand::rng();
    let bytes: [u8; 32] = std::array::from_fn(|_| rng.random::<u8>());
    hex::encode(bytes)
}

/// Stream `url` to `dest` and return the SHA-256 of what was written, as
/// lowercase hex, so the caller can check it before trusting the file.
async fn download_with_progress(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    label: &str,
    progress: &(dyn Fn(&str, u64, u64, bool) + Sync),
) -> Result<String, AppError> {
    let resp = tokio::time::timeout(Duration::from_secs(30), client.get(url).send())
        .await
        .map_err(|_| AppError::LlmError("Download timed out while connecting".into()))?
        .map_err(|e| AppError::LlmError(format!("Download failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::LlmError(format!(
            "Download returned {}",
            resp.status()
        )));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut file = tokio::fs::File::create(dest).await?;
    progress(label, 0, total, false);
    // Stream to disk; on any error remove the partial file so a retry starts clean.
    let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
    let stream_result: Result<u64, AppError> = async {
        let mut downloaded: u64 = 0;
        let mut last_emit = 0u64;
        let mut resp = resp;
        // A stalled connection (no bytes for 60s) errors out rather than hanging
        // forever — the shared http_client has no read timeout of its own.
        loop {
            let chunk = tokio::time::timeout(Duration::from_secs(60), resp.chunk())
                .await
                .map_err(|_| AppError::LlmError("Download stalled (no data for 60s)".into()))?
                .map_err(|e| AppError::LlmError(format!("Download read error: {e}")))?;
            let Some(chunk) = chunk else { break };
            file.write_all(&chunk).await?;
            sha2::Digest::update(&mut hasher, &chunk);
            downloaded += chunk.len() as u64;
            if downloaded - last_emit > 1024 * 1024 || downloaded == total {
                last_emit = downloaded;
                progress(label, downloaded, total, false);
            }
        }
        file.flush().await?;
        Ok(downloaded)
    }
    .await;
    match stream_result {
        Ok(downloaded) => {
            progress(label, downloaded, total, true);
            Ok(hex::encode(sha2::Digest::finalize(hasher)))
        }
        Err(e) => {
            drop(file);
            let _ = tokio::fs::remove_file(dest).await;
            Err(e)
        }
    }
}

/// Extract a release archive flatly into `dir`: `.tar.gz` (Linux and macOS
/// since b7300) or `.zip` (Windows).
fn extract_all_into(archive_path: &Path, dir: &Path) -> Result<(), AppError> {
    let is_tar_gz = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".tar.gz"));
    if is_tar_gz {
        #[cfg(unix)]
        return extract_tar_gz_into(archive_path, dir);
        #[cfg(not(unix))]
        return Err(AppError::LlmError(
            "llama.cpp .tar.gz archives are only used on Linux and macOS".into(),
        ));
    }
    extract_zip_into(archive_path, dir)
}

/// Remove whatever an earlier release left at `path` (a file or a symlink),
/// so writing the new one never follows an old link.
fn clear_path(path: &Path) -> Result<(), AppError> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => std::fs::remove_file(path).map_err(AppError::from),
        Err(_) => Ok(()),
    }
}

/// Extract every file and symlink of a `.tar.gz` flatly into `dir` (strip
/// directories). The Linux and macOS builds ship their shared libraries as
/// version symlinks (`libllama.so.1 -> libllama.so.1.0.0`), which the binary
/// loads by the short name, so links are recreated pointing at their target's
/// file name in the same folder, never anywhere else.
#[cfg(unix)]
fn extract_tar_gz_into(archive_path: &Path, dir: &Path) -> Result<(), AppError> {
    use std::os::unix::fs::PermissionsExt;
    let file = std::fs::File::open(archive_path)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let bad = |e: std::io::Error| AppError::LlmError(format!("Bad tar.gz: {e}"));
    for entry in archive.entries().map_err(bad)? {
        let mut entry = entry.map_err(bad)?;
        let kind = entry.header().entry_type();
        let path = entry.path().map_err(bad)?.into_owned();
        let Some(name) = path.file_name().map(|f| f.to_owned()) else {
            continue;
        };
        let out_path = dir.join(&name);
        if kind.is_symlink() {
            let Some(target) = entry
                .link_name()
                .map_err(bad)?
                .and_then(|t| t.file_name().map(|f| f.to_owned()))
            else {
                continue;
            };
            clear_path(&out_path)?;
            std::os::unix::fs::symlink(target, &out_path)?;
        } else if kind.is_file() {
            clear_path(&out_path)?;
            let mut out = std::fs::File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out)?;
            // Readable by the owner always; executable only where the
            // archive says so, and always for the server itself.
            let mode = if out_path.file_name().and_then(|n| n.to_str()) == Some(SERVER_BIN) {
                0o755
            } else {
                (entry.header().mode().unwrap_or(0o644) | 0o644) & 0o755
            };
            std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}

/// Extract every file from a zip archive flatly into `dir` (strip directories),
/// preserving executable bits on unix.
fn extract_zip_into(archive_path: &Path, dir: &Path) -> Result<(), AppError> {
    let file = std::fs::File::open(archive_path)?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| AppError::LlmError(format!("Bad zip: {e}")))?;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| AppError::LlmError(format!("Zip entry error: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let name = match entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(|f| f.to_owned()))
        {
            Some(n) => n,
            None => continue,
        };
        let out_path = dir.join(name);
        let mut out = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if out_path.file_name().and_then(|n| n.to_str()) == Some(SERVER_BIN) {
                std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(0o755))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{chat_timeout, completion_content, error_chain};
    use serde_json::json;
    use std::time::Duration;

    #[derive(Debug)]
    struct Outer(std::io::Error);

    impl std::fmt::Display for Outer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "error sending request for url (https://api.x.ai/v1)")
        }
    }

    impl std::error::Error for Outer {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }

    #[test]
    fn error_chain_appends_the_hidden_cause() {
        let e = Outer(std::io::Error::new(
            std::io::ErrorKind::ConnectionReset,
            "connection reset by peer",
        ));
        assert_eq!(
            error_chain(&e),
            "error sending request for url (https://api.x.ai/v1): connection reset by peer"
        );
    }

    #[test]
    fn error_chain_without_a_source_is_just_the_message() {
        let e = std::io::Error::other("plain");
        assert_eq!(error_chain(&e), "plain");
    }

    #[test]
    fn a_local_error_quotes_the_servers_reason() {
        let err = super::local_status_error(
            400,
            r#"{"error":{"message":"the request exceeds the available context size"}}"#,
        );
        assert!(err.starts_with("llama-server returned 400"), "{err}");
        assert!(err.contains("exceeds the available context size"), "{err}");
        assert_eq!(
            super::local_status_error(500, ""),
            "llama-server returned 500"
        );
    }

    #[test]
    fn vision_requests_get_a_longer_budget() {
        assert!(chat_timeout(true, false) > chat_timeout(false, false));
        assert_eq!(chat_timeout(false, false), Duration::from_secs(120));
        // A model that reasons first gets the long budget too.
        assert_eq!(chat_timeout(false, true), chat_timeout(true, false));
    }

    #[test]
    fn returns_the_message_content() {
        let v = json!({ "choices": [{ "message": { "content": "BASE: a girl" } }] });
        assert_eq!(completion_content(&v, "The model").unwrap(), "BASE: a girl");
    }

    #[test]
    fn content_wins_even_when_the_model_also_reasoned() {
        let v = json!({
            "choices": [{
                "finish_reason": "stop",
                "message": { "content": "BASE: a girl", "reasoning": "let me think" }
            }]
        });
        assert_eq!(completion_content(&v, "The model").unwrap(), "BASE: a girl");
    }

    #[test]
    fn budget_spent_on_reasoning_names_the_token_limit() {
        let v = json!({
            "choices": [{
                "finish_reason": "length",
                "message": { "content": "", "reasoning": "thinking at length" }
            }]
        });
        let err = completion_content(&v, "The model").unwrap_err().to_string();
        assert!(err.contains("token budget on reasoning"), "{err}");
    }

    #[test]
    fn reasoning_content_is_recognised_too() {
        let v = json!({
            "choices": [{
                "finish_reason": "length",
                "message": { "content": "", "reasoning_content": "thinking at length" }
            }]
        });
        let err = completion_content(&v, "The model").unwrap_err().to_string();
        assert!(err.contains("token budget on reasoning"), "{err}");
    }

    #[test]
    fn empty_without_reasoning_is_a_plain_empty_response() {
        let v = json!({ "choices": [{ "finish_reason": "stop", "message": { "content": "  " } }] });
        let err = completion_content(&v, "The model").unwrap_err().to_string();
        assert!(err.contains("empty response"), "{err}");
    }

    #[test]
    fn a_response_with_no_choices_is_an_error_not_a_panic() {
        let err = completion_content(&json!({}), "The model")
            .unwrap_err()
            .to_string();
        assert!(err.contains("empty response"), "{err}");
    }
}

#[cfg(test)]
mod hardening_tests {
    use super::*;
    use std::net::IpAddr;

    fn response(body: &'static str, url: &str) -> reqwest::Response {
        use reqwest::ResponseBuilderExt;
        let http = axum::http::Response::builder()
            .url(url::Url::parse(url).unwrap())
            .body(body)
            .unwrap();
        reqwest::Response::from(http)
    }

    #[test]
    fn the_asset_for_this_platform_has_a_pinned_checksum() {
        for backend in [Backend::Vulkan, Backend::Metal, Backend::Cpu] {
            let asset = assets_for(backend);
            assert!(pinned_sha256(&asset).is_some(), "{asset} is not pinned");
        }
    }

    #[test]
    fn pinned_checksums_belong_to_the_pinned_release_and_are_sha256() {
        for (asset, digest) in LLAMA_ASSET_SHA256 {
            // A release bump that forgets this table fails here rather than
            // refusing every download at runtime.
            assert!(
                asset.starts_with(&format!("llama-{LLAMA_RELEASE}-")),
                "{asset}"
            );
            assert_eq!(digest.len(), 64, "{asset}");
            assert!(digest.chars().all(|c| c.is_ascii_hexdigit()), "{asset}");
        }
        assert!(pinned_sha256("llama-b12500-bin-evil.zip").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn tar_gz_releases_extract_flat_with_their_library_links() {
        let root = std::env::temp_dir().join(format!("mooshie-llama-tar-{}", random_api_key()));
        let out = root.join("bin");
        std::fs::create_dir_all(&out).unwrap();
        let archive = root.join("llama-test-bin-ubuntu-x64.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(
                std::fs::File::create(&archive).unwrap(),
                flate2::Compression::fast(),
            );
            let mut tar = tar::Builder::new(gz);
            let mut add = |path: &str, body: &[u8], mode: u32| {
                let mut h = tar::Header::new_gnu();
                h.set_size(body.len() as u64);
                h.set_mode(mode);
                h.set_cksum();
                tar.append_data(&mut h, path, body).unwrap();
            };
            add("llama-test/llama-server", b"bin", 0o755);
            add("llama-test/libllama.so.1.0.0", b"lib", 0o644);
            let mut link = tar::Header::new_gnu();
            link.set_entry_type(tar::EntryType::Symlink);
            link.set_size(0);
            link.set_cksum();
            // A link that tries to leave the folder still lands inside it.
            tar.append_link(
                &mut link,
                "llama-test/libllama.so.1",
                "../../libllama.so.1.0.0",
            )
            .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        // An old release left a regular file where the new one has a link.
        std::fs::write(out.join("libllama.so.1"), b"old").unwrap();
        super::extract_all_into(&archive, &out).unwrap();
        assert_eq!(std::fs::read(out.join("llama-server")).unwrap(), b"bin");
        assert_eq!(
            std::fs::read_link(out.join("libllama.so.1")).unwrap(),
            std::path::PathBuf::from("libllama.so.1.0.0")
        );
        assert_eq!(std::fs::read(out.join("libllama.so.1")).unwrap(), b"lib");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn api_keys_are_random_and_long() {
        let a = random_api_key();
        assert_eq!(a.len(), 64);
        assert_ne!(a, random_api_key());
    }

    #[tokio::test]
    async fn a_chat_against_a_retired_port_is_refused_without_a_request() {
        let server = LlamaServer::new(std::env::temp_dir(), true);
        // Nothing is listening and no port is published: the check must fail
        // before any connection is attempted, and release its in-flight slot.
        let err = server
            .chat(&reqwest::Client::new(), 9, "s", &[], "u", 16, &[])
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("stopped or switched"), "{err}");
        assert_eq!(server.inflight.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[test]
    fn private_and_link_local_addresses_are_not_quoted() {
        for ip in [
            "10.0.0.5",
            "172.16.1.1",
            "192.168.1.50",
            "169.254.169.254",
            "100.100.100.100",
            "0.0.0.0",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "::",
        ] {
            let ip: IpAddr = ip.parse().unwrap();
            assert!(!ip_may_quote(ip), "{ip}");
        }
        for ip in ["127.0.0.1", "::1", "8.8.8.8", "2606:4700::1111"] {
            let ip: IpAddr = ip.parse().unwrap();
            assert!(ip_may_quote(ip), "{ip}");
        }
    }

    #[test]
    fn internal_host_names_are_not_quoted() {
        for url in [
            "http://192.168.1.10:11434/v1",
            "http://[fe80::1]:80/",
            "http://metadata.google.internal/computeMetadata/v1/",
            "http://router.lan/",
            "http://nas.local:8080/",
            "http://ollama:11434/v1",
        ] {
            assert!(!host_may_quote(&url::Url::parse(url).unwrap()), "{url}");
        }
        for url in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:1234/v1",
            "http://[::1]:1234/v1",
            "https://api.openai.com/v1",
        ] {
            assert!(host_may_quote(&url::Url::parse(url).unwrap()), "{url}");
        }
    }

    #[tokio::test]
    async fn error_bodies_from_private_targets_are_withheld() {
        let detail = error_detail(response("secret admin page", "http://10.0.0.1/x")).await;
        assert!(!detail.contains("secret"), "{detail}");
        let detail = error_detail(response("model not found", "http://127.0.0.1:1/x")).await;
        assert_eq!(detail, ": model not found");
    }

    #[tokio::test]
    async fn error_detail_reads_only_a_bounded_prefix() {
        let big: &'static str = Box::leak("x".repeat(ERROR_BODY_LIMIT * 4).into_boxed_str());
        let detail = error_detail(response(big, "https://api.example.com/v1")).await;
        assert_eq!(detail.len(), ": ".len() + 300);
    }

    #[tokio::test]
    async fn oversized_json_is_refused() {
        let ok = bounded_json(response(r#"{"a":1}"#, "https://x.example/"), 64, "test")
            .await
            .unwrap();
        assert_eq!(ok["a"], 1);
        let err = bounded_json(
            response(r#"{"a":"0123456789"}"#, "https://x.example/"),
            8,
            "test",
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(err.contains("larger than"), "{err}");
    }

    #[test]
    fn anthropic_text_joins_text_blocks() {
        let v = serde_json::json!({
            "content": [
                { "type": "thinking", "thinking": "hmm" },
                { "type": "text", "text": "BASE: " },
                { "type": "text", "text": "a girl" }
            ]
        });
        assert_eq!(anthropic_text(&v).unwrap(), "BASE: a girl");
    }

    #[test]
    fn anthropic_without_text_is_an_error() {
        let err = anthropic_text(&serde_json::json!({ "content": [], "stop_reason": "refusal" }))
            .unwrap_err()
            .to_string();
        assert!(err.contains("empty response"), "{err}");
        assert!(err.contains("refusal"), "{err}");
        let err = anthropic_text(&serde_json::json!({
            "content": [{ "type": "thinking", "thinking": "long" }],
            "stop_reason": "max_tokens"
        }))
        .unwrap_err()
        .to_string();
        assert!(err.contains("token budget"), "{err}");
        assert!(anthropic_text(&serde_json::json!({})).is_err());
    }

    #[test]
    fn only_busy_or_failing_statuses_are_unavailable() {
        for code in [408u16, 429, 500, 502, 503, 504, 524, 529] {
            let status = reqwest::StatusCode::from_u16(code).unwrap();
            assert!(status_is_unavailable(status), "{code}");
        }
        for code in [400u16, 401, 403, 404, 422] {
            let status = reqwest::StatusCode::from_u16(code).unwrap();
            assert!(!status_is_unavailable(status), "{code}");
        }
    }

    #[test]
    fn the_chain_starts_with_the_primary_and_skips_blanks_and_repeats() {
        let fallbacks = vec![
            " b ".to_string(),
            String::new(),
            "a".to_string(),
            "c".to_string(),
            "b".to_string(),
        ];
        assert_eq!(model_chain(" a ", &fallbacks), ["a", "b", "c"]);
        assert_eq!(model_chain("a", &[]), ["a"]);
    }

    /// An OpenAI-compatible server that answers per model: `busy` with 429,
    /// `refuses` with 400, anything else with its own name.
    async fn chain_server() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(
                |axum::Json(body): axum::Json<serde_json::Value>| async move {
                    use axum::response::IntoResponse;
                    let model = body["model"].as_str().unwrap_or("").to_string();
                    match model.as_str() {
                        "busy" => {
                            (axum::http::StatusCode::TOO_MANY_REQUESTS, "slow down").into_response()
                        }
                        "refuses" => (axum::http::StatusCode::BAD_REQUEST, "no").into_response(),
                        _ => axum::Json(serde_json::json!({
                            "choices": [{ "message": { "content": model } }]
                        }))
                        .into_response(),
                    }
                },
            ),
        );
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{address}/v1")
    }

    async fn run_chain(base: &str, models: &[&str]) -> Result<String, AppError> {
        let models: Vec<String> = models.iter().map(|m| m.to_string()).collect();
        chat_provider_chain(
            &reqwest::Client::new(),
            "custom",
            base,
            "",
            &models,
            "s",
            &[],
            "u",
            16,
            &[],
            "low",
        )
        .await
    }

    #[tokio::test]
    async fn a_busy_model_hands_over_to_the_next_one() {
        let base = chain_server().await;
        assert_eq!(run_chain(&base, &["busy", "spare"]).await.unwrap(), "spare");
        assert_eq!(
            run_chain(&base, &["first", "spare"]).await.unwrap(),
            "first"
        );
    }

    #[tokio::test]
    async fn a_refusal_ends_the_chain() {
        let base = chain_server().await;
        let err = run_chain(&base, &["refuses", "spare"]).await.unwrap_err();
        assert!(!err.is_llm_unavailable(), "{err}");
        assert!(err.to_string().contains("400"), "{err}");
    }

    #[tokio::test]
    async fn an_exhausted_chain_stays_unavailable() {
        let base = chain_server().await;
        let err = run_chain(&base, &["busy", "busy"]).await.unwrap_err();
        assert!(err.is_llm_unavailable(), "{err}");
        // Nothing listening at all counts as unavailable too.
        let err = run_chain("http://127.0.0.1:9/v1", &["any"])
            .await
            .unwrap_err();
        assert!(err.is_llm_unavailable(), "{err}");
    }
}

#[cfg(test)]
mod reasoning_body_tests {
    use super::super::reasoning::{anthropic, Setting};
    use super::{
        anthropic_body, openai_body, tuning_for, with_sampling, Sampling, Tuning,
        DEFAULT_TEMPERATURE,
    };
    use serde_json::json;

    fn tuning(provider: &str, model: &str, setting: Setting) -> Tuning {
        // xAI and OpenAI never touch the network to decide.
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(tuning_for(
                &reqwest::Client::new(),
                provider,
                "",
                model,
                setting,
            ))
    }

    #[test]
    fn a_requested_temperature_applies_only_inside_its_scope() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let t = Tuning::default();
        let low = Sampling {
            temperature: Some(0.2),
            json: true,
        };
        let body = rt.block_on(with_sampling(low, async {
            openai_body("qwen3:8b", json!([]), 96, &t)
        }));
        assert_eq!(body["temperature"], 0.2);
        // External servers never get the JSON constraint.
        assert!(body.get("response_format").is_none());
        let wild = Sampling {
            temperature: Some(9.0),
            json: false,
        };
        let body = rt.block_on(with_sampling(wild, async {
            openai_body("qwen3:8b", json!([]), 96, &t)
        }));
        assert_eq!(body["temperature"], 2.0);
        assert_eq!(
            openai_body("qwen3:8b", json!([]), 96, &t)["temperature"],
            DEFAULT_TEMPERATURE
        );
    }

    #[test]
    fn grok_gets_low_effort_and_the_long_timeout_but_no_extra_tokens() {
        let t = tuning("xai-oauth", "grok-4.7", Setting::Low);
        assert_eq!(t.effort.as_deref(), Some("low"));
        assert!(t.reasons && !t.nested && t.headroom == 0);
        let body = openai_body("grok-4.7", json!([]), 192, &t);
        assert_eq!(body["reasoning_effort"], "low");
        assert_eq!(body["max_tokens"], 192);
        assert_eq!(body["temperature"], 0.7);
        // The model default sends no effort at all.
        let t = tuning("xai", "grok-4.7", Setting::ModelDefault);
        assert!(openai_body("grok-4.7", json!([]), 192, &t)
            .get("reasoning_effort")
            .is_none());
        // A non-reasoning Grok is left as it was.
        assert_eq!(
            tuning("xai", "grok-4.20-non-reasoning", Setting::Low),
            Tuning::default()
        );
    }

    #[test]
    fn openai_reasoning_models_get_the_shape_they_accept() {
        let t = tuning("openai", "gpt-5.5", Setting::Low);
        let body = openai_body("gpt-5.5", json!([]), 192, &t);
        assert_eq!(body["reasoning_effort"], "low");
        assert!(body.get("max_tokens").is_none());
        assert!(body.get("temperature").is_none());
        assert_eq!(body["max_completion_tokens"], 192 + 2048);
        // gpt-4o-mini keeps the request it always had.
        let t = tuning("openai", "gpt-4o-mini", Setting::Low);
        let body = openai_body("gpt-4o-mini", json!([]), 192, &t);
        assert_eq!(body["max_tokens"], 192);
        assert_eq!(body["temperature"], 0.7);
        assert!(body.get("reasoning_effort").is_none());
    }

    #[test]
    fn custom_servers_disable_thinking_by_default_and_leave_model_default_untouched() {
        use super::super::reasoning::CustomThinking;
        let low = tuning("custom", "qwen3:8b", Setting::Low);
        assert_eq!(
            low,
            Tuning {
                reasons: true,
                custom_thinking: CustomThinking::Off,
                ..Tuning::default()
            }
        );
        let body = openai_body("qwen3:8b", json!([]), 96, &low);
        assert_eq!(body["max_tokens"], 96);
        assert_eq!(body["temperature"], 0.7);
        assert_eq!(body["enable_thinking"], false);
        assert_eq!(body["think"], false);
        assert_eq!(
            body["chat_template_kwargs"],
            json!({ "enable_thinking": false })
        );
        assert_eq!(body["reasoning_effort"], "none");

        // ModelDefault leaves the request body untouched.
        let default_mode = tuning("custom", "qwen3:8b", Setting::ModelDefault);
        assert_eq!(
            default_mode,
            Tuning {
                reasons: true,
                custom_thinking: CustomThinking::Untouched,
                ..Tuning::default()
            }
        );
        let bare = openai_body("qwen3:8b", json!([]), 96, &default_mode);
        assert!(bare.get("enable_thinking").is_none());
        assert!(bare.get("chat_template_kwargs").is_none());
        assert!(bare.get("reasoning_effort").is_none());

        assert_eq!(
            tuning("nous", "hermes-3-llama-3.1-70b", Setting::Low),
            Tuning::default()
        );
    }

    #[test]
    fn openrouter_effort_is_nested() {
        let t = Tuning {
            effort: Some("low".into()),
            nested: true,
            headroom: 2048,
            reasons: true,
            ..Tuning::default()
        };
        let body = openai_body("x-ai/grok-4.7", json!([]), 96, &t);
        assert_eq!(body["reasoning"], json!({ "effort": "low" }));
        assert_eq!(body["max_tokens"], 96 + 2048);
    }

    #[test]
    fn prompt_caching_applies_to_anthropic_and_openrouter_anthropic_only() {
        use super::{anthropic_body_cached, supports_openai_system_cache};
        let sonnet5 = anthropic("claude-sonnet-5");
        let body = anthropic_body_cached(
            &sonnet5,
            Setting::Low,
            "claude-sonnet-5",
            "STATIC_SPEC\n\nDYNAMIC_PART",
            Some("STATIC_SPEC"),
            json!([]),
            192,
        );
        assert_eq!(
            body["system"],
            json!([
                {
                    "type": "text",
                    "text": "STATIC_SPEC",
                    "cache_control": { "type": "ephemeral" }
                },
                {
                    "type": "text",
                    "text": "DYNAMIC_PART"
                }
            ])
        );
        assert!(supports_openai_system_cache(
            "openrouter",
            "anthropic/claude-sonnet-4"
        ));
        assert!(supports_openai_system_cache(
            "comfy",
            "anthropic/claude-sonnet-5"
        ));
        assert!(!supports_openai_system_cache(
            "openrouter",
            "openai/gpt-4o-mini"
        ));
        assert!(!supports_openai_system_cache(
            "openai",
            "anthropic/claude-sonnet-4"
        ));
        assert!(!supports_openai_system_cache(
            "custom",
            "anthropic/claude-sonnet-4"
        ));
    }

    #[tokio::test]
    async fn comfy_tuning_sets_nested_reasoning_and_caching() {
        let client = reqwest::Client::new();
        let claude = super::tuning_for(
            &client,
            "comfy",
            super::super::comfy::COMFY_OPENROUTER_BASE_URL,
            "anthropic/claude-sonnet-5",
            Setting::Low,
        )
        .await;
        assert!(claude.cache_system);
        assert!(claude.nested);
        assert!(claude.exclude_reasoning);
        assert!(claude.reasons);
        assert_eq!(claude.effort.as_deref(), Some("low"));
        assert_eq!(claude.headroom, 2048);

        let body = openai_body("anthropic/claude-sonnet-5", json!([]), 96, &claude);
        assert_eq!(
            body["reasoning"],
            json!({ "effort": "low", "exclude": true })
        );

        let claude_default = super::tuning_for(
            &client,
            "comfy",
            super::super::comfy::COMFY_OPENROUTER_BASE_URL,
            "anthropic/claude-sonnet-5",
            Setting::ModelDefault,
        )
        .await;
        assert!(claude_default.cache_system);
        assert_eq!(claude_default.effort, None);
        assert!(!claude_default.exclude_reasoning);

        let muse_default = super::tuning_for(
            &client,
            "comfy",
            super::super::comfy::COMFY_OPENROUTER_BASE_URL,
            "meta/muse-wonder",
            Setting::Low,
        )
        .await;
        assert!(!muse_default.cache_system);
        assert!(muse_default.nested);
        assert!(muse_default.exclude_reasoning);
        assert!(muse_default.reasons);
        assert_eq!(muse_default.effort.as_deref(), Some("low"));
    }

    #[test]
    fn completion_content_surfaces_error_envelopes_and_refusals() {
        let err_200 = super::completion_content(
            &json!({ "error": { "code": 402, "message": "Insufficient balance" } }),
            "Comfy",
        )
        .unwrap_err();
        assert!(err_200.to_string().contains("402"));
        assert!(err_200.to_string().contains("Insufficient balance"));

        let rate_200 = super::completion_content(
            &json!({ "error": { "code": 429, "message": "Slow down" } }),
            "Comfy",
        )
        .unwrap_err();
        assert!(rate_200.is_llm_unavailable());

        let refusal = super::completion_content(
            &json!({ "choices": [{ "message": { "content": "", "refusal": "Policy violation" } }] }),
            "Comfy",
        )
        .unwrap_err();
        assert!(refusal.to_string().contains("Policy violation"));
    }

    #[tokio::test]
    async fn custom_server_thinking_off_falls_back_when_unknown_fields_are_rejected() {
        use std::sync::{Arc, Mutex};
        let seen: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                let seen = Arc::clone(&seen_clone);
                async move {
                    use axum::response::IntoResponse;
                    seen.lock().unwrap().push(body.clone());
                    // Reject top-level `enable_thinking`/`think`/`reasoning_effort`,
                    // accept `chat_template_kwargs` only (like strict vLLM).
                    if body.get("enable_thinking").is_some()
                        || body.get("think").is_some()
                        || body.get("reasoning_effort").is_some()
                    {
                        return (
                            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                            "Extra inputs are not permitted",
                        )
                            .into_response();
                    }
                    axum::Json(serde_json::json!({
                        "choices": [{ "message": { "content": "ok" } }]
                    }))
                    .into_response()
                }
            }),
        );
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = reqwest::Client::new();
        let base = format!("http://{addr}/v1");
        let t = tuning_for(&client, "custom", &base, "qwen3-strict", Setting::Low).await;
        let out = super::chat_external(
            &client,
            &base,
            "",
            "qwen3-strict",
            "sys",
            &[],
            "hi",
            64,
            &[],
            &t,
        )
        .await
        .unwrap();
        assert_eq!(out, "ok");

        // Second call reuses the cached winning shape (no wasted 422).
        let out2 = super::chat_external(
            &client,
            &base,
            "",
            "qwen3-strict",
            "sys",
            &[],
            "hi2",
            64,
            &[],
            &t,
        )
        .await
        .unwrap();
        assert_eq!(out2, "ok");
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[0].get("enable_thinking").is_some());
        assert_eq!(
            reqs[1]["chat_template_kwargs"],
            json!({ "enable_thinking": false })
        );
        assert!(reqs[1].get("enable_thinking").is_none());
        assert_eq!(
            reqs[2]["chat_template_kwargs"],
            json!({ "enable_thinking": false })
        );
    }

    #[tokio::test]
    async fn custom_server_falls_back_all_the_way_to_bare_body() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(
                |axum::Json(body): axum::Json<serde_json::Value>| async move {
                    use axum::response::IntoResponse;
                    if body.get("enable_thinking").is_some()
                        || body.get("think").is_some()
                        || body.get("chat_template_kwargs").is_some()
                        || body.get("reasoning_effort").is_some()
                    {
                        return (axum::http::StatusCode::BAD_REQUEST, "unknown field")
                            .into_response();
                    }
                    axum::Json(serde_json::json!({
                        "choices": [{ "message": { "content": "bare-ok" } }]
                    }))
                    .into_response()
                },
            ),
        );
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = reqwest::Client::new();
        let base = format!("http://{addr}/v1");
        let t = tuning_for(&client, "custom", &base, "strict-proxy", Setting::Low).await;
        let out = super::chat_external(
            &client,
            &base,
            "",
            "strict-proxy",
            "sys",
            &[],
            "hi",
            64,
            &[],
            &t,
        )
        .await
        .unwrap();
        assert_eq!(out, "bare-ok");
    }

    #[test]
    fn claude_bodies_follow_the_model() {
        let sonnet5 = anthropic("claude-sonnet-5");
        let body = anthropic_body(
            &sonnet5,
            Setting::Low,
            "claude-sonnet-5",
            "s",
            json!([]),
            192,
        );
        assert!(body.get("temperature").is_none());
        assert_eq!(body["output_config"], json!({ "effort": "low" }));
        assert_eq!(body["max_tokens"], 192 + 2048);
        // Model default: no effort, but room for its default `high` thinking.
        let body = anthropic_body(
            &sonnet5,
            Setting::ModelDefault,
            "claude-sonnet-5",
            "s",
            json!([]),
            192,
        );
        assert!(body.get("output_config").is_none());
        assert_eq!(body["max_tokens"], 192 + 16384);
        // Opus 4.7: no temperature, no thinking, budget unchanged.
        let opus47 = anthropic("claude-opus-4-7");
        let body = anthropic_body(
            &opus47,
            Setting::Low,
            "claude-opus-4-7",
            "s",
            json!([]),
            192,
        );
        assert!(body.get("temperature").is_none() && body.get("output_config").is_none());
        assert_eq!(body["max_tokens"], 192);
        // Sonnet 4.6 keeps the request it always had.
        let sonnet46 = anthropic("claude-sonnet-4-6");
        let body = anthropic_body(
            &sonnet46,
            Setting::Low,
            "claude-sonnet-4-6",
            "s",
            json!([]),
            192,
        );
        assert_eq!(body["temperature"], 0.7);
        assert_eq!(body["max_tokens"], 192);
    }

    #[tokio::test]
    async fn nous_tuning_handles_reasoning_and_standard_models() {
        let client = reqwest::Client::new();
        let reasoning = tuning_for(
            &client,
            "nous",
            "https://inference-api.nousresearch.com/v1",
            "nousresearch/hermes-4-405b",
            Setting::Low,
        )
        .await;
        assert!(reasoning.reasons);
        assert_eq!(reasoning.effort.as_deref(), Some("low"));
        assert_eq!(reasoning.headroom, 2048);

        let plain = tuning_for(
            &client,
            "nous",
            "https://inference-api.nousresearch.com/v1",
            "meta-llama/llama-3.3-70b",
            Setting::Low,
        )
        .await;
        assert!(!plain.reasons);
        assert!(plain.effort.is_none());
        assert_eq!(plain.headroom, 0);
    }

    #[tokio::test]
    async fn external_json_mode_sends_response_format_and_falls_back_on_400() {
        use std::sync::{Arc, Mutex};
        let seen: Arc<Mutex<Vec<Option<serde_json::Value>>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                let seen_clone = Arc::clone(&seen_clone);
                async move {
                    use axum::response::IntoResponse;
                    seen_clone
                        .lock()
                        .unwrap()
                        .push(body.get("response_format").cloned());
                    if body.get("response_format").is_some() {
                        return (
                            axum::http::StatusCode::BAD_REQUEST,
                            "unsupported response_format",
                        )
                            .into_response();
                    }
                    axum::Json(serde_json::json!({
                        "choices": [{ "message": { "content": "{\"base\":\"ok\"}" } }]
                    }))
                    .into_response()
                }
            }),
        );
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = reqwest::Client::new();
        let base = format!("http://{addr}/v1");
        let sampling = super::Sampling {
            temperature: Some(0.2),
            json: true,
        };
        let first = super::with_sampling(
            sampling,
            super::chat_external(
                &client,
                &base,
                "",
                "test-no-json",
                "sys",
                &[],
                "hi",
                64,
                &[],
                &Tuning::default(),
            ),
        )
        .await
        .unwrap();
        assert_eq!(first, "{\"base\":\"ok\"}");

        let second = super::with_sampling(
            sampling,
            super::chat_external(
                &client,
                &base,
                "",
                "test-no-json",
                "sys",
                &[],
                "hi",
                64,
                &[],
                &Tuning::default(),
            ),
        )
        .await
        .unwrap();
        assert_eq!(second, "{\"base\":\"ok\"}");

        let recorded = seen.lock().unwrap();
        assert_eq!(recorded.len(), 3);
        assert_eq!(
            recorded[0],
            Some(serde_json::json!({ "type": "json_object" }))
        );
        assert_eq!(recorded[1], None);
        assert_eq!(recorded[2], None);
    }
}
