use std::path::{Path, PathBuf};
use std::sync::Arc;

use std::process::Stdio;
use tauri::{AppHandle, Emitter, Manager};

use crate::comfyui_version::{
    comfyui_archive_url, comfyui_source_ref, comfyui_target_label, comfyui_version_info,
    comfyui_zip_dirname, ComfyUiVersionInfo,
};
use crate::config;
use crate::error::AppError;
use crate::state::AppState;

static SETUP_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Foreground operations (user-triggered setup, update, rollback) serialize on
/// this lock so a second foreground trigger returns an immediate error, while a
/// single foreground trigger patiently waits if background `refresh_python_tooling`
/// holds `SETUP_LOCK`.
static FOREGROUND_SETUP_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct ForegroundSetupGuard {
    _fg: tokio::sync::MutexGuard<'static, ()>,
    _setup: tokio::sync::MutexGuard<'static, ()>,
}

async fn acquire_foreground_setup_lock(
    app: Option<&AppHandle>,
) -> Result<ForegroundSetupGuard, &'static str> {
    let fg = FOREGROUND_SETUP_LOCK
        .try_lock()
        .map_err(|_| "A ComfyUI setup or update is already running")?;
    let setup = match SETUP_LOCK.try_lock() {
        Ok(guard) => guard,
        Err(_) => {
            if let Some(app) = app {
                emit(
                    app,
                    "deps",
                    "Waiting for Python tooling check to finish...",
                    2,
                );
            }
            SETUP_LOCK.lock().await
        }
    };
    Ok(ForegroundSetupGuard {
        _fg: fg,
        _setup: setup,
    })
}

#[derive(Clone, serde::Serialize)]
struct SetupProgress {
    step: String,
    message: String,
    percent: u32,
}

#[derive(Clone, serde::Serialize)]
pub struct DownloadProgress {
    pub filename: String,
    pub downloaded: u64,
    pub total: u64,
    pub done: bool,
}

/// Escapes a path for interpolation into a single-quoted PowerShell string
/// literal by doubling embedded single quotes (PowerShell's own escape
/// convention). Needed because Windows usernames/folders can contain an
/// apostrophe (e.g. `C:\Users\Cole's Computer\...`), which would otherwise
/// terminate the quoted string early and corrupt the command. PowerShell also
/// treats the typographic quotes U+2018, U+2019, U+201A and U+201B as single
/// quotes (a name typed as "Cole’s" on a phone or in Word), so those are
/// doubled too; doubling keeps the original character in the literal.
///
/// Quoting only protects the string: pass the result to `-LiteralPath`, since
/// `-Path` would still read `[` and `]` in the path as wildcards.
#[cfg(any(target_os = "windows", test))]
fn ps_quote(path: &Path) -> String {
    let raw = path.display().to_string();
    let mut quoted = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(ch, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            quoted.push(ch);
        }
        quoted.push(ch);
    }
    quoted
}

fn emit(app: &AppHandle, step: &str, msg: &str, pct: u32) {
    app.emit(
        "setup:progress",
        SetupProgress {
            step: step.into(),
            message: msg.into(),
            percent: pct,
        },
    )
    .ok();
}

#[derive(Clone, serde::Serialize)]
struct SetupLogPayload {
    text: String,
    is_update: bool,
}

fn emit_log(app: &AppHandle, line: &str) {
    if !line.trim().is_empty() {
        log::info!("[setup] {}", line);
    }
    app.emit(
        "setup:log",
        SetupLogPayload {
            text: line.to_string(),
            is_update: false,
        },
    )
    .ok();
}

fn emit_log_update(app: &AppHandle, line: &str) {
    app.emit(
        "setup:log",
        SetupLogPayload {
            text: line.to_string(),
            is_update: true,
        },
    )
    .ok();
}

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    // Use the same 3-tier resolution as config::app_data_dir():
    // env var > bootstrap pointer > platform default
    if let Some(dir) = config::app_data_dir() {
        return Ok(dir);
    }
    app.path()
        .app_data_dir()
        .map_err(|e| format!("Failed to get app data dir: {}", e))
}

fn uv_bin(base: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        base.join("bin").join("uv.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        base.join("bin").join("uv")
    }
}

fn venv_python(base: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        base.join("venv").join("Scripts").join("python.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        base.join("venv").join("bin").join("python")
    }
}

/// uv release the setup bootstraps. Pinned instead of `releases/latest` so the
/// archive can be checksum-verified before it is extracted and run; bump it
/// deliberately together with [`UV_ASSETS`]. Existing installs are moved up to
/// it by [`refresh_python_tooling`] (uv verifies PyPI and GitHub against its own
/// bundled root certificates, so an old uv keeps trusting a distrusted CA).
/// 0.13.4 is the first release without the compromised eMudhra emSign ECC Root
/// CA - G3.
const UV_VERSION: &str = "0.13.4";

/// Lowest certifi the ComfyUI venv may keep. `requests` and `huggingface_hub`
/// trust certifi's bundle, not the OS store; 2026.10.19 drops the compromised
/// emSign ECC Root CA - G3.
const CERTIFI_REQUIREMENT: &str = "certifi>=2026.10.19";
const CERTIFI_MIN: (u32, u32, u32) = (2026, 10, 19);

/// (release asset, SHA-256) for every platform setup supports, copied from the
/// `sha256.sum` published with the uv release above (each also matches the
/// asset's own `.sha256` file).
const UV_ASSETS: &[(&str, &str)] = &[
    (
        "uv-x86_64-unknown-linux-gnu.tar.gz",
        "2b428396f12572d4429cf210ca234dd599a33b3af0958a4d5ed569d63e3f344f",
    ),
    (
        "uv-aarch64-unknown-linux-gnu.tar.gz",
        "1ae72b4718729e2ccc4f1ae2c6d1e531ca8467800e0546e9130b3886023a60ab",
    ),
    (
        "uv-x86_64-apple-darwin.tar.gz",
        "7be2dcd316122f4b3e5a0a7889f6248266c14425374e105ff7dc9779184603a6",
    ),
    (
        "uv-aarch64-apple-darwin.tar.gz",
        "e0b1d4743ce64c55d9f0f4a444afa6b81125680070ee04e853fcd0f6c1ebf8f1",
    ),
    (
        "uv-x86_64-pc-windows-msvc.zip",
        "ccec7508a07d9933d7cb1261880633efcf1f30d6e6eddab21823f1dae6f23225",
    ),
];

fn uv_asset_name() -> &'static str {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "uv-x86_64-unknown-linux-gnu.tar.gz"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "uv-aarch64-unknown-linux-gnu.tar.gz"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "uv-x86_64-apple-darwin.tar.gz"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "uv-aarch64-apple-darwin.tar.gz"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "uv-x86_64-pc-windows-msvc.zip"
    }
}

/// Download URL and expected SHA-256 of the pinned uv archive for `asset`.
fn uv_download(asset: &str) -> Option<(String, &'static str)> {
    UV_ASSETS
        .iter()
        .find(|(name, _)| *name == asset)
        .map(|(name, sha256)| {
            (
                format!("https://github.com/astral-sh/uv/releases/download/{UV_VERSION}/{name}"),
                *sha256,
            )
        })
}

// ─── Helpers ────────────────────────────────────────────────────────────────

struct SetupNetworkOpts {
    network_proxy: Option<String>,
    pip_index_url: Option<String>,
}

impl SetupNetworkOpts {
    fn from_options(network_proxy: Option<String>, pip_index_url: Option<String>) -> Self {
        Self {
            network_proxy: network_proxy
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            pip_index_url: pip_index_url
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        }
    }
}

/// Apply CREATE_NO_WINDOW flag on Windows to prevent console popups.
#[cfg(target_os = "windows")]
fn hide_window(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    crate::comfyui::git::apply_child_env(cmd.as_std_mut());
    #[allow(unused_imports)]
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x08000000) // CREATE_NO_WINDOW
}

// On Linux, spawned setup tooling (`uv`, the venv's `python`, `nvidia-smi`, ...)
// must not inherit the AppImage's bundled `LD_LIBRARY_PATH`/`LD_PRELOAD` — see
// `crate::comfyui::process::strip_appimage_env` for why that breaks symbol
// resolution against the system's native libraries.
#[cfg(target_os = "linux")]
fn hide_window(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    crate::comfyui::process::strip_appimage_env(cmd);
    cmd
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn hide_window(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    cmd // no-op on macOS
}

/// Run a short-lived probe command hidden and kill-on-drop with a hard timeout.
async fn run_probe_output(
    cmd: &mut tokio::process::Command,
    timeout_secs: u64,
) -> Option<std::process::Output> {
    hide_window(cmd);
    cmd.kill_on_drop(true);
    tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), cmd.output())
        .await
        .ok()
        .and_then(|res| res.ok())
}

const COMMAND_TAIL_MAX_LINES: usize = 10;
const COMMAND_TAIL_LINE_CHARS: usize = 240;
const COMMAND_FAILURE_DETAIL_CHARS: usize = 600;

fn record_tail_line(
    tail: &mut std::collections::VecDeque<String>,
    raw: &str,
    is_update: bool,
    last_was_update: &mut bool,
) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let capped: String = trimmed.chars().take(COMMAND_TAIL_LINE_CHARS).collect();
    if is_update && *last_was_update {
        if let Some(last) = tail.back_mut() {
            *last = capped;
            return;
        }
    }
    if tail.len() >= COMMAND_TAIL_MAX_LINES {
        tail.pop_front();
    }
    tail.push_back(capped);
    *last_was_update = is_update;
}

fn format_command_failure(
    program: &str,
    status_text: &str,
    err_lines: &[String],
    out_lines: &[String],
) -> String {
    let chosen = if err_lines.is_empty() {
        out_lines
    } else {
        err_lines
    };
    let joined = chosen.join("\n");
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        return format!("{program} exited with status {status_text}");
    }
    let char_count = trimmed.chars().count();
    let detail: String = if char_count > COMMAND_FAILURE_DETAIL_CHARS {
        trimmed
            .chars()
            .skip(char_count - COMMAND_FAILURE_DETAIL_CHARS)
            .collect()
    } else {
        trimmed.to_string()
    };
    format!("{program} exited with status {status_text}: {detail}")
}

/// Called with every line a setup child prints, after it is logged.
type LineObserver = Arc<dyn Fn(&str) + Send + Sync>;

/// Failures recognised in a setup child's output, each with a hint on what to
/// do about it shown under the child's own error.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct OutputFlags {
    lock_timeout: bool,
    network_error: bool,
    disk_full: bool,
}

impl OutputFlags {
    fn note(&mut self, line: &str) {
        self.lock_timeout |= is_uv_lock_timeout(line);
        self.network_error |= is_network_failure(line);
        self.disk_full |= is_disk_full(line);
    }

    fn merge(self, other: Self) -> Self {
        Self {
            lock_timeout: self.lock_timeout | other.lock_timeout,
            network_error: self.network_error | other.network_error,
            disk_full: self.disk_full | other.disk_full,
        }
    }
}

/// Stream each line of a child's output to the frontend via `setup:log`, and
/// report the failures recognised in it along with the last few non-empty lines.
async fn read_stream_logged<R: tokio::io::AsyncRead + Unpin>(
    app: AppHandle,
    stream: R,
    observer: Option<LineObserver>,
) -> (OutputFlags, Vec<String>) {
    use tokio::io::AsyncReadExt;
    let mut reader = stream;
    let mut buf = [0u8; 1024];
    let mut line_buf = Vec::new();
    let mut last_was_cr = false;
    let mut last_was_update = false;
    let mut flags = OutputFlags::default();
    let mut tail = std::collections::VecDeque::new();
    let mut seen = |line: &str| {
        flags.note(line);
        if let Some(observer) = &observer {
            observer(line);
        }
    };

    loop {
        match reader.read(&mut buf).await {
            Ok(0) => {
                if !line_buf.is_empty() {
                    let s = String::from_utf8_lossy(&line_buf);
                    let trimmed = s.trim_end_matches(&['\r', '\n'][..]);
                    seen(trimmed);
                    if !trimmed.is_empty() {
                        record_tail_line(&mut tail, trimmed, last_was_cr, &mut last_was_update);
                        if last_was_cr {
                            emit_log_update(&app, trimmed);
                        } else {
                            emit_log(&app, trimmed);
                        }
                    }
                }
                break;
            }
            Ok(n) => {
                for i in 0..n {
                    let b = buf[i];
                    if b == b'\n' {
                        if !(last_was_cr && line_buf.is_empty()) {
                            let s = String::from_utf8_lossy(&line_buf);
                            let trimmed = s.trim_end_matches(&['\r', '\n'][..]);
                            seen(trimmed);
                            record_tail_line(&mut tail, trimmed, last_was_cr, &mut last_was_update);
                            if last_was_cr {
                                emit_log_update(&app, trimmed);
                            } else {
                                emit_log(&app, trimmed);
                            }
                        }
                        line_buf.clear();
                        last_was_cr = false;
                    } else if b == b'\r' {
                        let s = String::from_utf8_lossy(&line_buf);
                        let trimmed = s.trim_end_matches(&['\r', '\n'][..]);
                        seen(trimmed);
                        if !trimmed.is_empty() {
                            record_tail_line(&mut tail, trimmed, last_was_cr, &mut last_was_update);
                            if last_was_cr {
                                emit_log_update(&app, trimmed);
                            } else {
                                emit_log(&app, trimmed);
                            }
                        }
                        line_buf.clear();
                        last_was_cr = true;
                    } else {
                        line_buf.push(b);
                    }
                }
            }
            Err(e) => {
                log::warn!("Error reading stream: {}", e);
                break;
            }
        }
    }
    (flags, tail.into_iter().collect())
}

/// How long setup's uv waits for a cache lock, in seconds. uv's own default
/// is 300, which is shorter than the multi-GB CUDA torch wheel takes to
/// download on a slow link. Whoever holds the lock meanwhile (another task in
/// the same uv run, a setup left running by a window closed mid-install, or
/// another app installing torch) is making progress, and uv's own HTTP timeouts
/// catch a stalled transfer, so a long wait costs nothing and lets this run
/// reuse the wheel once it is cached. A `UV_LOCK_TIMEOUT` the user set
/// themselves wins.
const UV_LOCK_TIMEOUT_SECS: &str = "14400";

/// Shown under uv's own error when it gave up waiting for a cache lock.
const UV_LOCK_TIMEOUT_HINT: &str = "uv timed out waiting for a lock on its package cache. Another \
     process was still using it: an earlier MooshieUI setup still running in the background, or another app \
     (ComfyUI Desktop, Stability Matrix, Pinokio, ...) installing packages at the same time. Close those, or \
     end any leftover uv process (uv.exe in Task Manager on Windows) or restart the computer, then run setup \
     again. If it keeps happening, set the UV_LOCK_TIMEOUT environment variable to a larger number of seconds.";

/// True when `line` is uv reporting that it gave up waiting for a cache lock.
fn is_uv_lock_timeout(line: &str) -> bool {
    line.contains("Failed to acquire lock")
        || (line.contains("Timeout") && line.contains("when waiting for lock"))
}

/// uv's HTTP read timeout for setup, in seconds. uv's default of 30 gives up
/// on a stall that a slow or congested link to download.pytorch.org recovers
/// from, and each give-up restarts the 2 GB CUDA torch wheel from zero (uv does
/// not resume a partial download). A `UV_HTTP_TIMEOUT` (or `HTTP_TIMEOUT`) the
/// user set themselves wins.
const UV_HTTP_TIMEOUT_SECS: &str = "120";

/// How many times setup's uv retries a failed download. uv's default is 3.
const UV_HTTP_RETRIES: &str = "6";

/// Shown under uv's own error when downloads kept failing.
const NETWORK_FAILURE_HINT: &str = "The download from the package server kept failing or timing out. \
     This is usually a slow or unstable connection, or a VPN, proxy, firewall or antivirus getting in the \
     way of download.pytorch.org or pypi.org. Click Retry: packages that already finished downloading are \
     reused. Behind a proxy, enter it in the connection options on the setup screen.";

/// Shown under a child's own error when the disk filled up.
const DISK_FULL_HINT: &str = "The disk ran out of space. PyTorch for a GPU takes several GB on the drive \
     MooshieUI installs to, and uv keeps a copy in its package cache too (on Windows that is \
     %LOCALAPPDATA%\\uv\\cache on the C: drive, wherever MooshieUI is installed). Free up space on both, \
     then click Retry.";

/// True when `line` is uv (or reqwest underneath it) reporting a download that
/// failed or stalled on the network.
fn is_network_failure(line: &str) -> bool {
    const MARKERS: &[&str] = &[
        "network timeout",
        "operation timed out",
        "error sending request",
        "error decoding response body",
        "request or response body error",
        "connection closed before message completed",
        "forcibly closed by the remote host",
        "Connection reset by peer",
        "dns error",
    ];
    MARKERS.iter().any(|marker| line.contains(marker))
}

/// True when `line` reports a full disk (Linux/macOS os error 28, Windows 112).
fn is_disk_full(line: &str) -> bool {
    line.contains("No space left on device")
        || line.contains("not enough space on the disk")
        || line.contains("(os error 112)")
}

/// True when `program` is a uv executable (`uv`, `uv.exe`, or a path to one).
fn is_uv_program(program: &std::ffi::OsStr) -> bool {
    Path::new(program)
        .file_stem()
        .is_some_and(|stem| stem.eq_ignore_ascii_case("uv"))
}

/// Run a setup child with a hidden window, streaming stdout/stderr line by line
/// to the frontend via `setup:log`.
///
/// The child dies with MooshieUI: `kill_on_drop` covers a normal exit, and on
/// Windows the kill-on-exit job covers a crash or "End task". An orphaned uv
/// keeps downloading torch invisibly and holds the cache lock on its wheel, so
/// the next setup attempt would time out waiting for it.
async fn run_command_logged(app: &AppHandle, cmd: tokio::process::Command) -> Result<(), String> {
    run_command_observed(app, cmd, None).await
}

/// [`run_command_logged`] that also hands every output line to `observer`.
async fn run_command_observed(
    app: &AppHandle,
    mut cmd: tokio::process::Command,
    observer: Option<LineObserver>,
) -> Result<(), String> {
    let program = cmd.as_std().get_program().to_string_lossy().to_string();
    if is_uv_program(cmd.as_std().get_program()) {
        apply_uv_setup_env(&mut cmd);
    }
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    hide_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn {}: {}", program, e))?;
    #[cfg(windows)]
    if let Some(handle) = child.raw_handle() {
        crate::comfyui::kill_on_exit::assign(handle);
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let app_out = app.clone();
    let app_err = app.clone();
    let observer_out = observer.clone();

    let out_task = tokio::spawn(async move {
        match stdout {
            Some(out) => read_stream_logged(app_out, out, observer_out).await,
            None => (OutputFlags::default(), Vec::new()),
        }
    });

    let err_task = tokio::spawn(async move {
        match stderr {
            Some(err) => read_stream_logged(app_err, err, observer).await,
            None => (OutputFlags::default(), Vec::new()),
        }
    });

    let status = child
        .wait()
        .await
        .map_err(|e| format!("{} wait failed: {}", program, e))?;

    let (out_flags, out_tail) = out_task.await.unwrap_or_default();
    let (err_flags, err_tail) = err_task.await.unwrap_or_default();
    let flags = out_flags.merge(err_flags);

    if !status.success() {
        if flags.lock_timeout {
            emit_log(app, UV_LOCK_TIMEOUT_HINT);
        } else if flags.network_error {
            emit_log(app, NETWORK_FAILURE_HINT);
        }
        if flags.disk_full {
            emit_log(app, DISK_FULL_HINT);
        }
        return Err(format_command_failure(
            &program,
            &status.to_string(),
            &err_tail,
            &out_tail,
        ));
    }
    Ok(())
}

/// The env every setup uv call runs with: longer lock and HTTP timeouts and
/// more retries than uv's defaults, each unless the user set it themselves.
fn apply_uv_setup_env(cmd: &mut tokio::process::Command) {
    for (key, value, also_set_by) in uv_setup_env_defaults() {
        let user_set = std::iter::once(key)
            .chain(also_set_by.iter().copied())
            .any(|name| std::env::var_os(name).is_some());
        if !user_set {
            cmd.env(key, value);
        }
    }
}

/// `(variable, value, other variables uv reads for the same setting)`.
fn uv_setup_env_defaults() -> [(&'static str, &'static str, &'static [&'static str]); 3] {
    [
        ("UV_LOCK_TIMEOUT", UV_LOCK_TIMEOUT_SECS, &[]),
        (
            "UV_HTTP_TIMEOUT",
            UV_HTTP_TIMEOUT_SECS,
            &["UV_REQUEST_TIMEOUT", "HTTP_TIMEOUT"],
        ),
        ("UV_HTTP_RETRIES", UV_HTTP_RETRIES, &[]),
    ]
}

/// [`run_command_logged`] for a program, its arguments and extra env vars.
async fn run_logged(
    app: &AppHandle,
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    run_command_logged(app, cmd).await
}

/// Longest wait for response headers, and for each body chunk, before a
/// download is declared stalled. reqwest's default client has no read timeout,
/// and setup holds `SETUP_LOCK` for the whole transfer, so a silent stall would
/// otherwise wedge setup (and every retry) forever. Mirrors
/// `download_model_file` in comfyui/client.rs.
const DOWNLOAD_STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const DOWNLOAD_RESPONSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// How to treat the response to a GET that may have carried `Range: bytes={resume_from}-`.
#[derive(Debug, PartialEq, Eq)]
enum ResumeCheck {
    /// The server sent exactly the missing tail: append it to the `.part`.
    Append,
    /// Fresh transfer (nothing to resume, or the server ignored the Range and
    /// sent the whole file): write the `.part` from scratch.
    Restart,
    /// The `.part` cannot be trusted (416, or a 206 for some other range):
    /// discard it and request the whole file again.
    Discard,
}

/// Start offset of a `Content-Range: bytes <start>-<end>/<total>` value.
fn content_range_start(value: &str) -> Option<u64> {
    let range = value.trim().strip_prefix("bytes ")?;
    let (span, _total) = range.split_once('/')?;
    let (start, _end) = span.split_once('-')?;
    start.trim().parse().ok()
}

fn check_resume(status: u16, resume_from: u64, content_range: Option<&str>) -> ResumeCheck {
    if resume_from == 0 {
        return ResumeCheck::Restart;
    }
    match status {
        // A 206 is only safe to append when it starts exactly where the
        // `.part` ends; anything else would splice mismatched bytes together.
        206 if content_range.and_then(content_range_start) == Some(resume_from) => {
            ResumeCheck::Append
        }
        206 => ResumeCheck::Discard,
        // 416 says the range is past the end of the current file. That does not
        // prove the `.part` is that file (it may be a stale partial of an older
        // or larger one), so never promote it to complete.
        416 => ResumeCheck::Discard,
        _ => ResumeCheck::Restart,
    }
}

/// Lowercase hex SHA-256 of a file, hashed off the async runtime.
async fn file_sha256(path: &Path) -> Result<String, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        crate::comfyui::client::sha256_file(&path).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Hash task failed: {e}"))?
}

/// Download a file with streaming progress events. With `expected_sha256`, the
/// finished file must match it or it is deleted and the download fails.
async fn download_file(
    app: &AppHandle,
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    label: &str,
    expected_sha256: Option<&str>,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    // Stream into a sibling `.part` file and only rename into place once the
    // transfer completes, so an interrupted download never leaves a truncated
    // file that later code mistakes for a finished one. If a `.part` already
    // exists, try to resume from where it left off via a Range request.
    let part = dest.with_extension(match dest.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{}.part", ext),
        None => "part".to_string(),
    });
    let mut resume_from = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);

    // At most two requests: a resume attempt, then (only if the server's answer
    // shows the `.part` cannot be trusted) one full download without a Range.
    let (resp, resuming) = loop {
        let mut req = client.get(url);
        if resume_from > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={}-", resume_from));
        }
        let resp = tokio::time::timeout(DOWNLOAD_RESPONSE_TIMEOUT, req.send())
            .await
            .map_err(|_| {
                format!(
                    "Download of {label} timed out: no response within {} seconds",
                    DOWNLOAD_RESPONSE_TIMEOUT.as_secs()
                )
            })?
            .map_err(|e| format!("Download failed: {}", e))?;
        let content_range = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok());
        match check_resume(resp.status().as_u16(), resume_from, content_range) {
            ResumeCheck::Append => break (resp, true),
            ResumeCheck::Restart => break (resp, false),
            ResumeCheck::Discard => {
                log::warn!(
                    "Discarding unusable partial download of {label} ({} after {resume_from} bytes)",
                    resp.status()
                );
                std::fs::remove_file(&part)
                    .map_err(|e| format!("Failed to discard partial download: {}", e))?;
                resume_from = 0;
            }
        }
    };

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("Download returned status {}", status));
    }

    use std::io::Write;
    // The server honored the Range request (206 at the right offset) → append;
    // a plain 200 ignores it (or there was nothing to resume) → start over.
    let mut downloaded: u64 = if resuming { resume_from } else { 0 };
    let total = resp.content_length().unwrap_or(0) + downloaded;
    let mut file = if resuming {
        std::fs::OpenOptions::new()
            .append(true)
            .open(&part)
            .map_err(|e| format!("Failed to open partial file: {}", e))?
    } else {
        std::fs::File::create(&part).map_err(|e| format!("Failed to create file: {}", e))?
    };

    // Emit initial progress
    app.emit(
        "download:progress",
        DownloadProgress {
            filename: label.to_string(),
            downloaded,
            total,
            done: false,
        },
    )
    .ok();

    // Stream chunks. A stall keeps the `.part` so the next attempt can resume.
    let mut last_emit: u64 = downloaded;
    let mut resp = resp;
    while let Some(chunk) = tokio::time::timeout(DOWNLOAD_STALL_TIMEOUT, resp.chunk())
        .await
        .map_err(|_| {
            format!(
                "Download of {label} stalled: no data received for {} seconds",
                DOWNLOAD_STALL_TIMEOUT.as_secs()
            )
        })?
        .map_err(|e| format!("Download read error: {}", e))?
    {
        file.write_all(&chunk)
            .map_err(|e| format!("Write error: {}", e))?;
        downloaded += chunk.len() as u64;

        // Throttle progress events to ~every 256KB
        if downloaded - last_emit > 256 * 1024 || downloaded == total {
            last_emit = downloaded;
            app.emit(
                "download:progress",
                DownloadProgress {
                    filename: label.to_string(),
                    downloaded,
                    total,
                    done: false,
                },
            )
            .ok();
        }
    }

    // Flush, verify, and atomically move the completed file into place.
    file.flush().map_err(|e| format!("Flush error: {}", e))?;
    drop(file);
    if let Some(expected) = expected_sha256 {
        let actual = file_sha256(&part).await?;
        if !actual.eq_ignore_ascii_case(expected) {
            // Never keep (or later resume) bytes that failed verification.
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "{label} download failed checksum verification (expected {expected}, got {actual}). Please retry."
            ));
        }
    }
    std::fs::rename(&part, dest).map_err(|e| format!("Failed to finalize download: {}", e))?;

    app.emit(
        "download:progress",
        DownloadProgress {
            filename: label.to_string(),
            downloaded,
            total,
            done: true,
        },
    )
    .ok();

    Ok(())
}

// ─── Step helpers ───────────────────────────────────────────────────────────

async fn step_download_uv(
    app: &AppHandle,
    base: &Path,
    client: &reqwest::Client,
) -> Result<(), String> {
    let uv = uv_bin(base);
    if !uv.exists() {
        return install_pinned_uv(app, base, client).await;
    }
    if uv_is_current(&uv).await {
        return Ok(());
    }
    // An older uv still works, so a failed upgrade is not worth failing setup.
    emit_log(app, &format!("Updating uv to {UV_VERSION}..."));
    if let Err(e) = install_pinned_uv(app, base, client).await {
        emit_log(
            app,
            &format!("Warning: could not update uv ({e}). Continuing with the installed one."),
        );
    }
    Ok(())
}

/// `(major, minor, patch)` from `uv --version` output such as
/// `uv 0.13.4 (x86_64-unknown-linux-gnu)` or a bare `0.13.4`.
fn parse_uv_version(text: &str) -> Option<(u32, u32, u32)> {
    let word = text
        .split_whitespace()
        .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    let mut parts = word.split('.');
    let mut next = || -> Option<u32> {
        let part = parts.next()?;
        let digits = part.split(|c: char| !c.is_ascii_digit()).next()?;
        digits.parse().ok()
    };
    Some((next()?, next()?, next().unwrap_or(0)))
}

/// True when the uv at `uv` is at least [`UV_VERSION`]. A uv that cannot be run
/// or whose version cannot be read counts as outdated, so it gets replaced.
async fn uv_is_current(uv: &Path) -> bool {
    let Some(pinned) = parse_uv_version(UV_VERSION) else {
        return true;
    };
    let mut cmd = tokio::process::Command::new(uv);
    cmd.arg("--version");
    match run_probe_output(&mut cmd, 15).await {
        Some(out) if out.status.success() => {
            parse_uv_version(&String::from_utf8_lossy(&out.stdout)).is_some_and(|v| v >= pinned)
        }
        _ => false,
    }
}

/// Download the pinned uv (checksum-verified) and move it into `bin/`. The
/// archive is unpacked into a staging folder and each binary is renamed over the
/// old one, so an upgrade never leaves a half-written uv behind. Unix replaces a
/// running uv safely; on Windows the rename fails instead and the old uv stays.
async fn install_pinned_uv(
    app: &AppHandle,
    base: &Path,
    client: &reqwest::Client,
) -> Result<(), String> {
    let bin_dir = base.join("bin");
    std::fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;

    let asset = uv_asset_name();
    let (url, sha256) = uv_download(asset)
        .ok_or_else(|| format!("No pinned uv {UV_VERSION} download for {asset}"))?;
    let url = url.as_str();

    let staging = base.join("_uv_extract");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;

    #[cfg(not(target_os = "windows"))]
    {
        let archive = base.join("_uv.tar.gz");
        download_file(app, client, url, &archive, "uv", Some(sha256)).await?;
        run_logged(
            app,
            "tar",
            &[
                "xzf",
                archive.to_str().unwrap(),
                "--strip-components=1",
                "-C",
                staging.to_str().unwrap(),
            ],
            &[],
        )
        .await
        .map_err(|_| "Failed to extract uv archive".to_string())?;
        std::fs::remove_file(&archive).ok();
    }

    #[cfg(target_os = "windows")]
    {
        let archive = base.join("_uv.zip");
        download_file(app, client, url, &archive, "uv", Some(sha256)).await?;
        let ps_cmd = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            ps_quote(&archive),
            ps_quote(&staging),
        );
        run_logged(app, "powershell", &["-NoProfile", "-Command", &ps_cmd], &[])
            .await
            .map_err(|_| "Failed to extract uv archive".to_string())?;
        std::fs::remove_file(&archive).ok();
    }

    let placed = place_uv_binaries(&staging, &bin_dir);
    std::fs::remove_dir_all(&staging).ok();
    placed?;

    // Verify uv was actually extracted
    let uv = uv_bin(base);
    if !uv.exists() {
        return Err(format!(
            "uv binary not found at {} after extraction. The download may have failed or the archive structure changed.",
            uv.display()
        ));
    }
    Ok(())
}

/// Move `uv` (required) and `uvx` (optional) from an unpacked release in
/// `staging` into `bin_dir`, replacing older copies.
fn place_uv_binaries(staging: &Path, bin_dir: &Path) -> Result<(), String> {
    for (name, required) in [("uv", true), ("uvx", false)] {
        let file_name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let Some(src) = find_file_named(staging, &file_name, 3) else {
            if required {
                return Err(format!("{file_name} is missing from the uv archive"));
            }
            continue;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o755)).ok();
        }
        std::fs::rename(&src, bin_dir.join(&file_name))
            .map_err(|e| format!("Cannot replace {file_name}: {e}"))?;
    }
    Ok(())
}

/// First regular file called `name` in `dir`, searching at most `depth` levels.
fn find_file_named(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let mut subdirs = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
        } else if entry.file_name() == name {
            return Some(path);
        }
    }
    if depth == 0 {
        return None;
    }
    subdirs
        .iter()
        .find_map(|sub| find_file_named(sub, name, depth - 1))
}

/// Version of the certifi installed in the venv at `venv_dir`, read from its
/// `certifi-<version>.dist-info` folder. `None` when certifi is not installed.
fn venv_certifi_version(venv_dir: &Path) -> Option<(u32, u32, u32)> {
    let site_packages: Vec<PathBuf> = if cfg!(target_os = "windows") {
        vec![venv_dir.join("Lib").join("site-packages")]
    } else {
        std::fs::read_dir(venv_dir.join("lib"))
            .ok()?
            .flatten()
            .map(|e| e.path().join("site-packages"))
            .collect()
    };
    site_packages.iter().find_map(|dir| {
        std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            let version = name.strip_prefix("certifi-")?.strip_suffix(".dist-info")?;
            parse_uv_version(version)
        })
    })
}

/// Bring an existing install's uv, and the CA bundle in its ComfyUI venv, up to
/// [`UV_VERSION`] and [`CERTIFI_REQUIREMENT`]. Setup downloads uv only once, so
/// without this an install keeps the uv it was created with, and that release's
/// bundled root certificates, forever. Runs in the background at launch and
/// skips while setup or a ComfyUI update holds the setup lock; failures are
/// logged and retried on the next launch.
pub async fn refresh_python_tooling(app: AppHandle, state: Arc<AppState>) {
    let Ok(base) = data_dir(&app) else {
        return;
    };
    let uv = uv_bin(&base);
    // Not set up yet: setup installs the pinned uv itself.
    if !uv.exists() {
        return;
    }
    let Ok(_setup) = SETUP_LOCK.try_lock() else {
        return;
    };
    if !uv_is_current(&uv).await {
        log::info!("Updating the managed uv to {UV_VERSION}");
        match tokio::time::timeout(
            std::time::Duration::from_secs(180),
            install_pinned_uv(&app, &base, &state.http_client),
        )
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                log::warn!("Could not update uv to {UV_VERSION}: {e}");
                return;
            }
            Err(_) => {
                log::warn!("Timed out updating uv to {UV_VERSION}");
                return;
            }
        }
    }

    let venv_dir = base.join("venv");
    let outdated = venv_certifi_version(&venv_dir).is_some_and(|v| v < CERTIFI_MIN);
    if !outdated || !venv_python(&base).exists() {
        return;
    }
    let net = {
        let config = state.config.read().await;
        SetupNetworkOpts::from_options(config.network_proxy.clone(), config.pip_index_url.clone())
    };
    log::info!("Updating certifi in the ComfyUI venv ({CERTIFI_REQUIREMENT})");
    match tokio::time::timeout(
        std::time::Duration::from_secs(120),
        uv_pip(&app, &base, &[CERTIFI_REQUIREMENT], &net, true),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            log::warn!("Could not update certifi in the ComfyUI venv: {e}");
        }
        Err(_) => {
            log::warn!("Timed out updating certifi in the ComfyUI venv");
        }
    }
}

async fn step_install_python(
    app: &AppHandle,
    base: &Path,
    python_version: &str,
) -> Result<(), String> {
    let uv = uv_bin(base);
    let python_dir = base.join("python");
    std::fs::create_dir_all(&python_dir).map_err(|e| e.to_string())?;

    // Detect and purge partial installs from a previous interrupted run.
    // uv extracts the CPython standalone into `python/cpython-3.11.x-<triple>/`
    // and then stamps `Lib/EXTERNALLY-MANAGED` at the end.  If the previous run
    // was killed between extraction and stamping — or if AV quarantined files
    // mid-extract — the top-level dir can exist without a proper `Lib/`,
    // causing the next run to fail with "ERROR_PATH_NOT_FOUND" on that stamp.
    // A partial install is detected by the absence of either `python.exe`
    // (Windows) / `bin/python3` (Unix) or `Lib/` / `lib/`.
    if let Ok(entries) = std::fs::read_dir(&python_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("cpython-") {
                continue;
            }
            #[cfg(target_os = "windows")]
            let complete = path.join("python.exe").exists() && path.join("Lib").is_dir();
            #[cfg(not(target_os = "windows"))]
            let complete = path.join("bin").join("python3").exists() && path.join("lib").is_dir();
            if !complete {
                emit_log(
                    app,
                    &format!("Removing incomplete Python install at {}", path.display()),
                );
                let _ = std::fs::remove_dir_all(&path);
            }
        }
    }

    let python_dir_str = python_dir.to_string_lossy().to_string();
    let args = ["python", "install", python_version];
    let env = [("UV_PYTHON_INSTALL_DIR", python_dir_str.as_str())];

    // Try once; on failure, fall back to `--reinstall` which forces uv to
    // purge and re-extract the CPython archive (handles the rarer case where
    // our heuristic above didn't match but the install dir is still broken).
    if run_logged(app, uv.to_str().unwrap(), &args, &env)
        .await
        .is_ok()
    {
        return Ok(());
    }
    emit_log(app, "Python install failed; retrying with --reinstall...");
    run_logged(
        app,
        uv.to_str().unwrap(),
        &["python", "install", "--reinstall", python_version],
        &env,
    )
    .await
    .map_err(|_| format!("Failed to install Python {}", python_version))
}

async fn step_download_comfyui(
    app: &AppHandle,
    base: &Path,
    client: &reqwest::Client,
    net: &SetupNetworkOpts,
) -> Result<(), String> {
    let comfyui_dir = base.join("comfyui");
    if comfyui_dir.join("main.py").exists() {
        return Ok(());
    }

    // The managed source may be an immutable commit between releases. Fetch
    // the exact ref: `git clone --branch` cannot check out a commit SHA.
    std::fs::create_dir_all(&comfyui_dir).map_err(|e| e.to_string())?;
    let git = crate::comfyui::git::resolve_program("git".as_ref());
    let git_result = crate::comfyui::git::prepare_checkout(
        &git,
        &comfyui_dir,
        "https://github.com/Comfy-Org/ComfyUI.git",
        comfyui_source_ref(),
        net.network_proxy.as_deref(),
    )
    .await;

    match git_result {
        Ok(checkout) => return checkout.apply().await,
        Err(error) => log::warn!("Git setup failed; trying the ComfyUI archive: {error}"),
    }

    // The same immutable source is used for the no-git fallback.
    emit_log(app, "Git clone failed, falling back to zip download...");
    let zip_url = comfyui_archive_url();
    let zip_path = base.join("_comfyui.zip");
    download_file(app, client, &zip_url, &zip_path, "ComfyUI", None).await?;

    #[cfg(not(target_os = "windows"))]
    {
        run_logged(
            app,
            "unzip",
            &[
                "-q",
                zip_path.to_str().unwrap(),
                "-d",
                base.to_str().unwrap(),
            ],
            &[],
        )
        .await
        .map_err(|_| "Failed to extract ComfyUI".to_string())?;
    }
    #[cfg(target_os = "windows")]
    {
        let ps = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            ps_quote(&zip_path),
            ps_quote(base)
        );
        run_logged(app, "powershell", &["-Command", &ps], &[])
            .await
            .map_err(|_| "Failed to extract ComfyUI".to_string())?;
    }

    // A failed git attempt can leave a directory containing user models or
    // outputs. Overlay only source archive entries; never clear that directory.
    let extracted = base.join(comfyui_zip_dirname());
    copy_comfyui_source(&extracted, &comfyui_dir)
        .map_err(|e| format!("Failed to install ComfyUI source: {e}"))?;
    std::fs::remove_dir_all(&extracted).ok();
    std::fs::remove_file(&zip_path).ok();
    Ok(())
}

fn copy_comfyui_source(source: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destination)?;
    let mut entries = std::fs::read_dir(source)?.collect::<Result<Vec<_>, _>>()?;
    // main.py is the setup-complete source sentinel: write it last so an
    // interrupted copy is retried on the next setup attempt.
    entries.sort_by_key(|entry| entry.file_name() == "main.py");
    for entry in entries {
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_comfyui_source(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

async fn step_create_venv(
    app: &AppHandle,
    base: &Path,
    python_version: &str,
) -> Result<(), String> {
    let uv = uv_bin(base);
    let venv_dir = base.join("venv");
    let python_dir = base.join("python");

    let python_dir_str = python_dir.to_string_lossy().to_string();
    run_logged(
        app,
        uv.to_str().unwrap(),
        &[
            "venv",
            venv_dir.to_str().unwrap(),
            "--python",
            python_version,
            "--allow-existing",
        ],
        &[("UV_PYTHON_INSTALL_DIR", &python_dir_str)],
    )
    .await
    .map_err(|_| {
        // The most common cause on Windows is a Python process still holding
        // `venv\Scripts\python.exe` open, which uv reports as "Access is denied.
        // (os error 5)". Setup stops its own ComfyUI first, so a survivor here is
        // either a keep_alive process or one started outside MooshieUI.
        "Failed to create virtual environment. If the log above says \"Access is denied\", \
         a Python process is still using the environment — close any running ComfyUI \
         (including one left running by the keep-alive setting) and run setup again."
            .to_string()
    })
}

async fn detect_gpu_type() -> String {
    #[cfg(target_os = "macos")]
    {
        // Platform eligibility only; verify the installed Python after setup.
        return if cfg!(target_arch = "aarch64") {
            "mps"
        } else {
            "cpu"
        }
        .to_string();
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Try nvidia-smi from PATH first
        let nvidia_result = {
            let mut cmd = tokio::process::Command::new("nvidia-smi");
            hide_window(&mut cmd);
            cmd.output().await
        };
        match &nvidia_result {
            Ok(output) if output.status.success() => {
                log::info!("GPU detection: NVIDIA GPU found via nvidia-smi");
                return "nvidia".to_string();
            }
            Ok(output) => {
                log::info!("GPU detection: nvidia-smi exited with {}", output.status);
            }
            Err(e) => {
                log::info!("GPU detection: nvidia-smi not found in PATH: {}", e);
            }
        }

        // Windows: nvidia-smi may not be in PATH but exists at a known location.
        // Also try WMI as a secondary check for NVIDIA GPUs.
        #[cfg(target_os = "windows")]
        {
            // Try common nvidia-smi locations
            let nvidia_paths = [
                r"C:\Windows\System32\nvidia-smi.exe",
                r"C:\Program Files\NVIDIA Corporation\NVSMI\nvidia-smi.exe",
            ];
            for path in &nvidia_paths {
                if std::path::Path::new(path).exists() {
                    let mut cmd = tokio::process::Command::new(path);
                    hide_window(&mut cmd);
                    if let Ok(output) = cmd.output().await {
                        if output.status.success() {
                            log::info!("GPU detection: NVIDIA GPU found via {}", path);
                            return "nvidia".to_string();
                        }
                    }
                }
            }

            // WMI fallback: check video controller names for NVIDIA GPUs
            let mut cmd = tokio::process::Command::new("powershell");
            cmd.args([
                "-NoProfile",
                "-Command",
                "Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name",
            ]);
            hide_window(&mut cmd);
            if let Ok(output) = cmd.output().await {
                let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
                log::info!("GPU detection: WMI video controllers: {}", text.trim());
                if text.contains("nvidia")
                    || text.contains("geforce")
                    || text.contains("rtx")
                    || text.contains("gtx")
                    || text.contains("quadro")
                {
                    log::info!("GPU detection: NVIDIA GPU found via WMI");
                    return "nvidia".to_string();
                }
                // Only match discrete AMD GPUs (RX series) — not integrated Radeon on Ryzen APUs.
                // Integrated GPUs report as "AMD Radeon Graphics" or "AMD Radeon Vega X Graphics"
                // and don't support ROCm. Discrete GPUs have "RX" in the name (RX 7900, RX 6800, etc.)
                // "radeon ai pro" catches the R9700, whose product name doesn't contain "rx" or
                // "pro w" (it's ROCm-on-Windows-eligible -- see amd_windows_rocm_model_supported).
                if text.contains("radeon rx")
                    || text.contains("radeon pro w")
                    || text.contains("radeon ai pro")
                {
                    log::info!("GPU detection: AMD discrete GPU found via WMI");
                    return "amd".to_string();
                }
                // Intel Arc discrete GPUs (A770, A750, B580, etc.)
                if text.contains("intel arc") || text.contains("arc a") || text.contains("arc b") {
                    log::info!("GPU detection: Intel Arc GPU found via WMI");
                    return "intel".to_string();
                }
            }
        }

        let rocm_result = {
            let mut cmd = tokio::process::Command::new("rocm-smi");
            hide_window(&mut cmd);
            cmd.output().await
        };
        if let Ok(output) = rocm_result {
            if output.status.success() {
                log::info!("GPU detection: AMD GPU found via rocm-smi");
                return "amd".to_string();
            }
        }

        #[cfg(target_os = "linux")]
        if Path::new("/opt/rocm").exists() {
            log::info!("GPU detection: AMD GPU found via /opt/rocm");
            return "amd".to_string();
        }
        // Linux: detect discrete AMD GPUs via sysfs even when ROCm tooling isn't
        // installed. Arch-based distros (e.g. Garuda) ship amdgpu + Mesa but not ROCm,
        // so rocm-smi / /opt/rocm are absent and the GPU would otherwise be misdetected
        // as CPU. detect_amd_gpu_arch() reads /sys/class/drm and is multi-GPU aware: it
        // identifies a discrete RDNA 2/3/4 (or newer) card by GC version / device ID,
        // gated on dedicated VRAM size, and ignores integrated Radeon graphics, so this
        // won't false-positive on a Ryzen APU's iGPU.
        #[cfg(target_os = "linux")]
        if let Some(arch) = detect_amd_gpu_arch().await {
            log::info!("GPU detection: AMD GPU found via sysfs (arch {})", arch);
            return "amd".to_string();
        }
        // Linux: check for Intel Arc discrete GPU via sysfs
        #[cfg(target_os = "linux")]
        {
            if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
                for entry in entries.flatten() {
                    let vendor_path = entry.path().join("device/vendor");
                    if let Ok(vendor) = std::fs::read_to_string(&vendor_path) {
                        // Intel PCI vendor ID is 0x8086
                        if vendor.trim() == "0x8086" {
                            // Check if it's a VGA-class device (0x0300). Every Intel CPU
                            // since ~2011 has an integrated GPU that also reports vendor
                            // 0x8086 / class 0x0300, so this alone can't distinguish a
                            // discrete Arc card from a CPU's iGPU.
                            let class_path = entry.path().join("device/class");
                            let is_vga = std::fs::read_to_string(&class_path)
                                .is_ok_and(|c| c.trim().starts_with("0x0300"));
                            if !is_vga {
                                continue;
                            }
                            // Gate on dedicated VRAM, like the AMD discrete check above.
                            // Only cards with local memory (Arc's i915 DG2 path or the
                            // newer xe driver) expose these sysfs files at all -- an
                            // integrated GPU has neither, so this excludes it rather
                            // than reading a real "0".
                            let device_dir = entry.path().join("device");
                            if device_vram_bytes(&device_dir).unwrap_or(0) > 0 {
                                log::info!("GPU detection: Intel Arc GPU found via sysfs");
                                return "intel".to_string();
                            }
                        }
                    }
                }
            }
        }
        log::warn!("GPU detection: No discrete GPU detected, falling back to CPU");
        "cpu".to_string()
    }
}

/// AMD's ROCm-on-Windows PyTorch preview (7.2.1) supports only an explicit
/// hardware allowlist -- unlike Linux ROCm, it isn't "any RDNA3/4 card".
/// See: https://rocm.docs.amd.com/projects/radeon-ryzen/en/docs-7.2.1/docs/compatibility/compatibilityryz/native_windows/windows_compatibility.html
/// RX 7700 XT is explicitly NOT supported even though plain RX 7700 is, so
/// the XT variant is checked first to keep the shorter "rx 7700" substring
/// from false-matching it.
#[cfg(any(target_os = "windows", test))]
fn amd_windows_rocm_model_supported(name_lower: &str) -> bool {
    if name_lower.contains("rx 7700 xt") {
        return false;
    }
    const SUPPORTED_MARKERS: [&str; 6] = [
        "rx 9070",             // covers "RX 9070" and "RX 9070 XT"
        "rx 9060 xt",          // RX 9060 XT
        "radeon ai pro r9700", // Radeon AI PRO R9700
        "rx 7900 xtx",         // RX 7900 XTX
        "pro w7900",           // covers "PRO W7900" and "PRO W7900 Dual Slot"
        "rx 7700",             // RX 7700 (not XT, excluded above)
    ];
    SUPPORTED_MARKERS.iter().any(|m| name_lower.contains(m))
}

/// Windows-only: query WMI for the GPU name and check it against AMD's ROCm
/// preview allowlist. Only meaningful when `detect_gpu_type()` already
/// returned "amd" -- this narrows that down to models the Windows preview
/// actually supports (see `amd_windows_rocm_model_supported`).
#[cfg(target_os = "windows")]
async fn detect_amd_windows_rocm_supported() -> bool {
    let mut cmd = tokio::process::Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-Command",
        "Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name",
    ]);
    hide_window(&mut cmd);
    let Ok(output) = cmd.output().await else {
        return false;
    };
    let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
    let eligible = amd_windows_rocm_model_supported(&text);
    if eligible {
        log::info!("GPU detection: AMD GPU is eligible for the ROCm-on-Windows PyTorch preview");
    } else {
        log::info!(
            "GPU detection: AMD GPU is not on the ROCm-on-Windows preview allowlist \u{2014} CPU fallback"
        );
    }
    eligible
}

// AMD's ROCm-on-Windows PyTorch preview ships as direct wheel/tarball
// downloads from repo.radeon.com rather than a pip index, and the SDK and
// PyTorch wheels are versioned in lockstep. These URLs are pinned to ROCm
// 7.2.1 / torch 2.9.1 / torchvision 0.24.1 and WILL go stale as AMD ships
// new releases -- check
// https://rocm.docs.amd.com/projects/radeon-ryzen/en/latest/docs/install/installryz/windows/install-pytorch.html
// for the current version before bumping.
#[cfg(target_os = "windows")]
const AMD_ROCM_WINDOWS_SDK_WHEELS: [&str; 4] = [
    "https://repo.radeon.com/rocm/windows/rocm-rel-7.2.1/rocm_sdk_core-7.2.1-py3-none-win_amd64.whl",
    "https://repo.radeon.com/rocm/windows/rocm-rel-7.2.1/rocm_sdk_devel-7.2.1-py3-none-win_amd64.whl",
    "https://repo.radeon.com/rocm/windows/rocm-rel-7.2.1/rocm_sdk_libraries_custom-7.2.1-py3-none-win_amd64.whl",
    "https://repo.radeon.com/rocm/windows/rocm-rel-7.2.1/rocm-7.2.1.tar.gz",
];
#[cfg(target_os = "windows")]
const AMD_ROCM_WINDOWS_TORCH_WHEELS: [&str; 3] = [
    "https://repo.radeon.com/rocm/windows/rocm-rel-7.2.1/torch-2.9.1%2Brocm7.2.1-cp312-cp312-win_amd64.whl",
    "https://repo.radeon.com/rocm/windows/rocm-rel-7.2.1/torchaudio-2.9.1%2Brocm7.2.1-cp312-cp312-win_amd64.whl",
    "https://repo.radeon.com/rocm/windows/rocm-rel-7.2.1/torchvision-0.24.1%2Brocm7.2.1-cp312-cp312-win_amd64.whl",
];

/// Install AMD's ROCm-on-Windows PyTorch preview: the SDK components and the
/// torch/torchvision/torchaudio wheels in one uv resolve. Requires a Python
/// 3.12 venv (the wheels are cp312-only) and a model on
/// `amd_windows_rocm_model_supported`'s allowlist -- callers must check both
/// before calling this.
///
/// AMD documents this as two pip installs, but it can't be split under uv:
/// torch depends on `rocm[libraries]==7.2.1`, which exists only as the
/// repo.radeon.com tarball, and `--reinstall` makes uv ignore the copy the
/// first stage installed, so a separate torch stage fails with "no version of
/// rocm[libraries]==7.2.1". Listing every URL in one command lets the
/// resolver satisfy torch's dependency from the tarball.
#[cfg(target_os = "windows")]
async fn install_amd_windows_rocm_pytorch(
    app: &AppHandle,
    base: &Path,
    net: &SetupNetworkOpts,
) -> Result<(), String> {
    emit_log(
        app,
        "Installing AMD ROCm 7.2.1 SDK and PyTorch wheels (Windows preview)...",
    );
    uv_pip(app, base, &amd_rocm_windows_install_args(), net, false).await
}

#[cfg(target_os = "windows")]
fn amd_rocm_windows_install_args() -> Vec<&'static str> {
    let mut args: Vec<&str> = AMD_ROCM_WINDOWS_SDK_WHEELS.to_vec();
    args.extend(AMD_ROCM_WINDOWS_TORCH_WHEELS);
    args.push("--reinstall");
    args
}

#[cfg(not(target_os = "windows"))]
async fn install_amd_windows_rocm_pytorch(
    _app: &AppHandle,
    _base: &Path,
    _net: &SetupNetworkOpts,
) -> Result<(), String> {
    Err("AMD ROCm Windows preview install invoked on a non-Windows platform".to_string())
}

/// Read the Python major.minor a venv was created with, from its
/// `pyvenv.cfg` (`version = 3.12.7` or `version_info = 3.12.7`). `None` if
/// the venv or file is missing or unparseable.
fn venv_python_version(venv_dir: &Path) -> Option<String> {
    let cfg = std::fs::read_to_string(venv_dir.join("pyvenv.cfg")).ok()?;
    for line in cfg.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == "version" || key.trim() == "version_info" {
            let mut parts = value.trim().splitn(3, '.');
            if let (Some(major), Some(minor)) = (parts.next(), parts.next()) {
                return Some(format!("{}.{}", major, minor));
            }
        }
    }
    None
}

async fn uv_pip(
    app: &AppHandle,
    base: &Path,
    args: &[&str],
    net: &SetupNetworkOpts,
    apply_pip_mirror: bool,
) -> Result<(), String> {
    uv_pip_observed(app, base, args, net, apply_pip_mirror, None).await
}

/// [`uv_pip`] that hands every line uv prints to `observer`.
async fn uv_pip_observed(
    app: &AppHandle,
    base: &Path,
    args: &[&str],
    net: &SetupNetworkOpts,
    apply_pip_mirror: bool,
    observer: Option<LineObserver>,
) -> Result<(), String> {
    let uv = uv_bin(base);
    let python = venv_python(base);
    let python_dir = base.join("python");

    let python_str = python.to_string_lossy().to_string();
    let python_dir_str = python_dir.to_string_lossy().to_string();

    let mut cmd = tokio::process::Command::new(uv);
    cmd.arg("pip")
        .arg("install")
        .arg("--python")
        .arg(&python_str)
        .args(args)
        .env("UV_PYTHON_INSTALL_DIR", &python_dir_str);

    if apply_pip_mirror {
        crate::comfyui::nodes::apply_pip_install_options(
            &mut cmd,
            true,
            net.network_proxy.as_deref(),
            net.pip_index_url.as_deref(),
        )?;
    } else {
        crate::comfyui::runtime::apply_constraints(&mut cmd)?;
        crate::comfyui::nodes::apply_network_proxy(&mut cmd, net.network_proxy.as_deref());
    }

    run_command_observed(app, cmd, observer)
        .await
        .map_err(|e| format!("pip install failed for {}: {e}", args.join(" ")))
}

/// Map an amdgpu Graphics Core (GC) IP major version (read from
/// `/sys/.../device/ip_discovery/die/0/GC/0/major`) to a representative gfx
/// architecture string. Covers the discrete AMD GPU families MooshieUI installs
/// ROCm PyTorch for — RDNA 4/3/2 and GCN5/CDNA. Returns None for unknown majors.
#[cfg(target_os = "linux")]
fn gfx_arch_from_gc_major(major: &str) -> Option<&'static str> {
    match major.trim() {
        "12" => Some("gfx1200"), // RDNA 4  (RX 9000 series)
        "11" => Some("gfx1100"), // RDNA 3  (RX 7000 series)
        "10" => Some("gfx1030"), // RDNA 2  (RX 6000 series)
        "9" => Some("gfx900"),   // GCN 5 / Vega, CDNA
        _ => None,
    }
}

/// Detect the AMD GPU architecture string (e.g. "gfx1100", "gfx1201") by reading
/// sysfs on Linux. When multiple AMD GPUs are present (e.g. integrated + discrete),
/// prefers the highest / most capable architecture. Returns None if detection fails
/// or no AMD GPU is found. Integrated Ryzen APU iGPUs are excluded via a dedicated
/// VRAM gate so they aren't misclassified as ROCm-capable discrete cards.
#[cfg(target_os = "linux")]
async fn detect_amd_gpu_arch() -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();

    // Try rocm-smi first (most reliable if ROCm is installed).
    // Collect ALL gfx versions — multi-GPU systems list several.
    let mut cmd = tokio::process::Command::new("rocm-smi");
    cmd.args(["--showproductname"]);
    hide_window(&mut cmd);
    if let Ok(output) = cmd.output().await {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
            for word in text.split_whitespace() {
                if word.starts_with("gfx") && !candidates.contains(&word.to_string()) {
                    candidates.push(word.to_string());
                }
            }
        }
    }

    // Fallback: read the GPU firmware version from sysfs to determine architecture.
    // Iterate ALL drm cards and collect every architecture we find.
    if candidates.is_empty() {
        if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
            for entry in entries.flatten() {
                let vendor_path = entry.path().join("device/vendor");

                // Verify this is an AMD GPU (vendor 0x1002)
                if let Ok(vendor) = std::fs::read_to_string(&vendor_path) {
                    if !vendor.trim().contains("0x1002") {
                        continue;
                    }
                } else {
                    continue;
                }

                // Skip integrated APU iGPUs. A Ryzen APU's integrated Radeon
                // shares vendor 0x1002 and reports a GC major (10/11) just like a
                // discrete RDNA card, but it has almost no dedicated VRAM and is
                // not ROCm-supported. Only cards with substantial dedicated VRAM
                // are treated as discrete ROCm candidates: discrete GPUs ship with
                // GBs of VRAM (>= 4 GB even on entry models) while APU carveouts
                // default to a few hundred MB.
                let vram_mb =
                    std::fs::read_to_string(entry.path().join("device/mem_info_vram_total"))
                        .ok()
                        .and_then(|s| s.trim().parse::<u64>().ok())
                        .map(|bytes| bytes / (1024 * 1024))
                        .unwrap_or(0);
                if vram_mb < 3072 {
                    continue;
                }

                // Try ip_discovery first — it gives the GC major version directly,
                // which maps cleanly to a gfx architecture across RDNA generations.
                let ip_path = entry.path().join("device/ip_discovery/die/0/GC/0/major");
                if let Ok(major) = std::fs::read_to_string(&ip_path) {
                    if let Some(arch) = gfx_arch_from_gc_major(&major) {
                        let arch = arch.to_string();
                        if !candidates.contains(&arch) {
                            candidates.push(arch);
                        }
                        continue;
                    }
                }

                // Fallback: infer architecture from the device ID when
                // ip_discovery is unavailable (older kernels).
                let device_path = entry.path().join("device/device");
                if let Ok(device_id) = std::fs::read_to_string(&device_path) {
                    let device_id = device_id.trim().to_lowercase();
                    // RDNA 4 (RX 9070 series) device IDs start with 0x75xx
                    if device_id.starts_with("0x75") {
                        let arch = "gfx1201".to_string();
                        if !candidates.contains(&arch) {
                            candidates.push(arch);
                        }
                    }
                }
            }
        }
    }

    if candidates.is_empty() {
        return None;
    }

    // Prefer the most capable architecture: gfx120X (RDNA 4) takes priority
    if let Some(rdna4) = candidates.iter().find(|a| a.starts_with("gfx120")) {
        return Some(rdna4.clone());
    }

    // Otherwise return the first candidate
    Some(candidates.remove(0))
}

/// Check if the AMD GPU requires nightly ROCm builds (gfx120X = RDNA 4).
/// Returns the appropriate PyTorch index URL for AMD GPUs.
#[cfg(target_os = "linux")]
async fn amd_pytorch_index_url() -> &'static str {
    if let Some(arch) = detect_amd_gpu_arch().await {
        if arch.starts_with("gfx120") {
            log::info!(
                "Detected AMD {} (RDNA 4) — using ROCm nightly index for gfx120X",
                arch
            );
            return "https://rocm.nightlies.amd.com/v2/gfx120X-all/";
        }
        log::info!("Detected AMD {} — using stable ROCm 6.2 index", arch);
    }
    "https://download.pytorch.org/whl/rocm6.2"
}

#[cfg(target_os = "windows")]
async fn amd_pytorch_index_url() -> &'static str {
    // ROCm wheels are Linux-only. On Windows there are no AMD GPU-accelerated
    // PyTorch wheels, so we fall back to the CPU index.
    log::warn!(
        "AMD ROCm is not available on Windows — PyTorch will be installed without GPU acceleration"
    );
    "https://download.pytorch.org/whl/cpu"
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
async fn amd_pytorch_index_url() -> &'static str {
    // ROCm wheels are Linux-only.
    log::warn!("AMD ROCm is not available on this platform — PyTorch will be installed without GPU acceleration");
    "https://download.pytorch.org/whl/cpu"
}

/// "8.9" → (8, 9). `None` for anything that is not a numeric major.minor pair.
fn parse_major_minor(s: &str) -> Option<(u32, u32)> {
    let (major, minor) = s.trim().split_once('.')?;
    Some((major.trim().parse().ok()?, minor.trim().parse().ok()?))
}

/// Pick the correct PyTorch CUDA wheel index for NVIDIA GPUs.
///
/// cu130 is the default for every GPU CUDA 13 still supports, and not only for
/// Blackwell. `comfy-kitchen` — which provides the int4/int8 convrot kernels —
/// enables its optimized CUDA and Triton backends only on a torch built against
/// CUDA 13.0 or newer. On an older build it logs "You need pytorch with cu130 or
/// higher to use optimized CUDA operations", marks both backends disabled, and
/// leaves only eager, where a quantized checkpoint generates *slower* than its
/// unquantized base.
///
/// CUDA 13 dropped Maxwell, Pascal and Volta, so compute capability below 7.5
/// stays on cu128.
async fn nvidia_pytorch_index_url() -> &'static str {
    const CU130: &str = "https://download.pytorch.org/whl/cu130";
    const CU128: &str = "https://download.pytorch.org/whl/cu128";

    let output = {
        let mut cmd = tokio::process::Command::new("nvidia-smi");
        cmd.args(["--query-gpu=compute_cap", "--format=csv,noheader,nounits"]);
        hide_window(&mut cmd);
        cmd.output().await
    };

    if let Ok(o) = output {
        if o.status.success() {
            let stdout = String::from_utf8_lossy(&o.stdout);
            // One venv serves every worker, so the oldest card decides.
            let oldest = stdout.lines().filter_map(parse_major_minor).min();
            if let Some(cap) = oldest {
                if cap < (7, 5) {
                    log::info!(
                        "Compute capability {}.{} predates CUDA 13 — using cu128 PyTorch index",
                        cap.0,
                        cap.1
                    );
                    return CU128;
                }
                log::info!(
                    "Compute capability {}.{} — using cu130 PyTorch index",
                    cap.0,
                    cap.1
                );
                return CU130;
            }
        }
    }
    // Without a compute capability to check, cu128 is the safer default: it
    // supports strictly more hardware than cu130.
    log::warn!("Could not read compute capability from nvidia-smi — using cu128 PyTorch index");
    CU128
}

// ─── PyTorch install progress and disk space ─────────────────────────────────

/// What uv has said so far about the packages it is fetching.
#[derive(Default)]
struct UvDownloadWatch {
    /// Sum of the sizes uv announced in "Downloading <package> (<size>)".
    announced_bytes: std::sync::atomic::AtomicU64,
    started: std::sync::atomic::AtomicU32,
    finished: std::sync::atomic::AtomicU32,
    /// uv printed "Prepared N packages": every download is done and it is
    /// linking or copying files into the venv.
    prepared: std::sync::atomic::AtomicBool,
}

impl UvDownloadWatch {
    fn observe(&self, line: &str) {
        use std::sync::atomic::Ordering::Relaxed;
        let line = line.trim();
        if let Some(size) = uv_download_announcement(line) {
            self.started.fetch_add(1, Relaxed);
            self.announced_bytes.fetch_add(size, Relaxed);
        } else if line.starts_with("Downloaded ") {
            self.finished.fetch_add(1, Relaxed);
        } else if line.starts_with("Prepared ") {
            self.prepared.store(true, Relaxed);
        }
    }

    /// True while a download uv announced has not finished. Without any
    /// announcement (a uv that prints none) assume one is running.
    fn downloading(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        let started = self.started.load(Relaxed);
        !self.prepared.load(Relaxed) && (started == 0 || started > self.finished.load(Relaxed))
    }
}

/// The size in bytes from uv's "Downloading torch (1.9GiB)" line.
fn uv_download_announcement(line: &str) -> Option<u64> {
    let rest = line.strip_prefix("Downloading ")?;
    let size = rest.rsplit_once('(')?.1.strip_suffix(')')?;
    parse_uv_size(size)
}

/// Parse uv's human-readable sizes: `512B`, `40.5KiB`, `199.8MiB`, `1.9GiB`.
fn parse_uv_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, unit) = text.split_at(split);
    let number: f64 = number.trim().parse().ok()?;
    let multiplier = match unit {
        "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    (number.is_finite() && number >= 0.0).then_some((number * multiplier) as u64)
}

/// Bytes as GB or MB (decimal), e.g. `1.24 GB`, `640 MB`.
fn format_bytes(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes >= 1e9 {
        format!("{:.2} GB", bytes / 1e9)
    } else {
        format!("{:.0} MB", bytes / 1e6)
    }
}

/// The setup progress for PyTorch while uv downloads: the step runs from 50%
/// to 75%, and an unpacked wheel is about 1.5 times its download size.
fn pytorch_download_percent(written: u64, announced: u64) -> u32 {
    if announced == 0 {
        return 50;
    }
    let expected = announced as f64 * 1.5;
    let fraction = (written as f64 / expected).clamp(0.0, 1.0);
    50 + (fraction * 22.0) as u32
}

/// uv's package cache folder, where it unpacks wheels while downloading them.
async fn uv_cache_dir(uv: &Path) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("UV_CACHE_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let mut cmd = tokio::process::Command::new(uv);
    cmd.args(["cache", "dir"]);
    hide_window(&mut cmd);
    let out = cmd.output().await.ok()?;
    let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !dir.is_empty()).then(|| PathBuf::from(dir))
}

/// Total size of the files under `path` (a file's own size for a file).
fn tree_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path)
        .map(|entries| entries.flatten().map(|e| tree_size(&e.path())).sum())
        .unwrap_or(0)
}

/// Bytes uv has written to the temporary folders it unpacks downloads into
/// (`<cache>/.tmpXXXX`), counting each folder's largest size seen so one that
/// was finished and moved into the cache still counts. Folders in `baseline`
/// were there before this install started.
fn uv_written_bytes(
    cache_root: &Path,
    baseline: &std::collections::HashSet<std::ffi::OsString>,
    seen: &mut std::collections::HashMap<std::ffi::OsString, u64>,
) -> u64 {
    if let Ok(entries) = std::fs::read_dir(cache_root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with(".tmp") || baseline.contains(&name) {
                continue;
            }
            let size = tree_size(&entry.path());
            let best = seen.entry(name).or_insert(0);
            *best = (*best).max(size);
        }
    }
    seen.values().sum()
}

/// How long without new data before the PyTorch step says so.
const PYTORCH_STALL_NOTICE: std::time::Duration = std::time::Duration::from_secs(90);

/// Keep the PyTorch step's status line moving while uv downloads: data
/// written so far and the rate, a note when nothing has arrived for a while,
/// and a heartbeat in the log every 30 s.
async fn watch_pytorch_install(
    app: AppHandle,
    cache_root: Option<PathBuf>,
    label: String,
    watch: Arc<UvDownloadWatch>,
) {
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};

    let baseline: Arc<std::collections::HashSet<std::ffi::OsString>> = Arc::new(
        cache_root
            .as_deref()
            .and_then(|root| std::fs::read_dir(root).ok())
            .map(|entries| entries.flatten().map(|e| e.file_name()).collect())
            .unwrap_or_default(),
    );
    let mut seen = std::collections::HashMap::new();
    let started = Instant::now();
    let mut last_bytes = 0u64;
    let mut last_change = Instant::now();
    let mut samples: std::collections::VecDeque<(Instant, u64)> = Default::default();
    let mut last_heartbeat = Instant::now();
    let mut stall_logged = false;
    let mut percent = 50u32;

    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let now = Instant::now();

        let written = match cache_root.clone() {
            Some(root) => {
                let baseline = baseline.clone();
                let mut state = std::mem::take(&mut seen);
                let (bytes, state) = tokio::task::spawn_blocking(move || {
                    let bytes = uv_written_bytes(&root, &baseline, &mut state);
                    (bytes, state)
                })
                .await
                .unwrap_or_default();
                seen = state;
                bytes
            }
            None => 0,
        };
        if written > last_bytes {
            last_bytes = written;
            last_change = now;
            stall_logged = false;
        }
        samples.push_back((now, written));
        while samples.len() > 2 && now.duration_since(samples[0].0) > Duration::from_secs(10) {
            samples.pop_front();
        }
        let rate = samples.front().and_then(|(t, b)| {
            let secs = now.duration_since(*t).as_secs_f64();
            (secs >= 1.0).then(|| (written.saturating_sub(*b)) as f64 / secs)
        });

        let idle = now.duration_since(last_change);
        let message = if watch.prepared.load(Relaxed) {
            percent = percent.max(73);
            format!("Installing PyTorch ({label}): copying files into the environment...")
        } else if watch.downloading() && idle >= PYTORCH_STALL_NOTICE {
            let minutes = idle.as_secs() / 60;
            let waited = if minutes >= 1 {
                format!("{minutes} min")
            } else {
                format!("{} s", idle.as_secs())
            };
            if !stall_logged {
                stall_logged = true;
                emit_log(
                    &app,
                    "No new PyTorch data for a while. uv keeps waiting and retries on its own. \
                     A slow connection, or a VPN, proxy, firewall or antivirus between this PC \
                     and download.pytorch.org, can cause this.",
                );
            }
            format!(
                "Installing PyTorch ({label}): no new data for {waited}, still waiting ({} so far)",
                format_bytes(written)
            )
        } else if written > 0 {
            percent = percent.max(pytorch_download_percent(
                written,
                watch.announced_bytes.load(Relaxed),
            ));
            match rate {
                Some(rate) if rate >= 1.0 => format!(
                    "Installing PyTorch ({label}): {} downloaded and unpacked, {}/s",
                    format_bytes(written),
                    format_bytes(rate as u64)
                ),
                _ => format!(
                    "Installing PyTorch ({label}): {} downloaded and unpacked",
                    format_bytes(written)
                ),
            }
        } else {
            continue_heartbeat(&app, started, &mut last_heartbeat, written);
            continue;
        };
        emit(&app, "pytorch", &message, percent);
        continue_heartbeat(&app, started, &mut last_heartbeat, written);
    }
}

/// Log a "still working" line every 30 s, so the log shows time passing.
fn continue_heartbeat(
    app: &AppHandle,
    started: std::time::Instant,
    last: &mut std::time::Instant,
    written: u64,
) {
    if last.elapsed() < std::time::Duration::from_secs(30) {
        return;
    }
    *last = std::time::Instant::now();
    let elapsed = started.elapsed().as_secs();
    let progress = if written > 0 {
        format!(", {} so far", format_bytes(written))
    } else {
        String::new()
    };
    emit_log(
        app,
        &format!(
            "[{}m {:02}s] Still working on PyTorch{progress}...",
            elapsed / 60,
            elapsed % 60
        ),
    );
}

/// True when the venv already has a torch package (re-running setup).
fn venv_has_torch(base: &Path) -> bool {
    let venv = base.join("venv");
    if cfg!(windows) {
        return venv
            .join("Lib")
            .join("site-packages")
            .join("torch")
            .is_dir();
    }
    std::fs::read_dir(venv.join("lib"))
        .map(|dirs| {
            dirs.flatten()
                .any(|d| d.path().join("site-packages").join("torch").is_dir())
        })
        .unwrap_or(false)
}

/// Free space a fresh PyTorch install needs on each drive it writes to. A
/// floor that only catches installs that cannot fit: the Windows CUDA torch
/// wheel alone unpacks to about 3 GB, ROCm wheels to much more.
fn pytorch_space_needed(gpu: &str) -> u64 {
    match gpu {
        "cpu" | "mps" => 2_000_000_000,
        _ => 6_000_000_000,
    }
}

/// The free space of the mount that holds `path`: the longest mount point
/// `path` starts with. Windows paths compare case-insensitively.
fn free_space_on(path: &Path, mounts: &[(PathBuf, u64)]) -> Option<(PathBuf, u64)> {
    let normalise = |p: &Path| {
        let text = p.to_string_lossy().replace('\\', "/");
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text
        }
    };
    let target = normalise(path);
    mounts
        .iter()
        .filter(|(mount, _)| {
            let mount = normalise(mount);
            let mount = mount.trim_end_matches('/');
            mount.is_empty() || target == mount || target.starts_with(&format!("{mount}/"))
        })
        .max_by_key(|(mount, _)| mount.as_os_str().len())
        .cloned()
}

/// Stop before a multi-GB download that cannot fit: the install drive holds
/// the venv, and uv's cache (on C: by default, wherever MooshieUI installs)
/// holds an unpacked copy of every wheel.
fn check_pytorch_disk_space(
    app: &AppHandle,
    base: &Path,
    cache_root: Option<&Path>,
    gpu: &str,
) -> Result<(), String> {
    let disks = match sysinfo::Disks::new_with_refreshed_list() {
        Ok(disks) => disks,
        Err(e) => {
            log::warn!("Skipping PyTorch disk space check: {e}");
            return Ok(());
        }
    };
    let mounts: Vec<(PathBuf, u64)> = disks
        .iter()
        .map(|d| (d.mount_point().to_path_buf(), d.available_space()))
        .collect();
    let needed = pytorch_space_needed(gpu);
    let mut targets = vec![("the install folder", base.to_path_buf())];
    if let Some(cache) = cache_root {
        targets.push(("uv's package cache", cache.to_path_buf()));
    }
    let mut checked: Vec<PathBuf> = Vec::new();
    for (what, path) in targets {
        let Some((mount, free)) = free_space_on(&path, &mounts) else {
            continue;
        };
        emit_log(
            app,
            &format!(
                "Free space for {what} ({}): {} on {}",
                path.display(),
                format_bytes(free),
                mount.display()
            ),
        );
        if checked.contains(&mount) {
            continue;
        }
        checked.push(mount.clone());
        if free < needed {
            return Err(format!(
                "Not enough disk space to install PyTorch: {} has {} free, and {what} ({}) needs at least {}. \
                 Free up space on that drive, then click Retry.",
                mount.display(),
                format_bytes(free),
                path.display(),
                format_bytes(needed)
            ));
        }
    }
    Ok(())
}

/// Build `uv pip install` arguments for PyTorch wheels hosted on a dedicated
/// backend index (ROCm, Intel XPU, CPU) with PyPI as a lower-priority fallback
/// for pure-Python dependencies.
///
/// In `uv`, `--index` (and legacy `--extra-index-url`) takes precedence over
/// `--default-index` (and legacy `--index-url`) under the default `first-index`
/// strategy. Passing the backend wheel index as `--index-url` and PyPI as
/// `--extra-index-url` caused `uv` to search PyPI first and install generic
/// CUDA PyTorch instead of ROCm, XPU, or CPU wheels.
fn pytorch_index_pip_args(index_url: &str) -> [&str; 7] {
    [
        "torch",
        "torchvision",
        "torchaudio",
        "--index",
        index_url,
        "--default-index",
        "https://pypi.org/simple/",
    ]
}

async fn step_install_pytorch(
    app: &AppHandle,
    base: &Path,
    gpu: &str,
    label: &str,
    amd_windows_rocm: bool,
    net: &SetupNetworkOpts,
) -> Result<(), String> {
    let cache_root = uv_cache_dir(&uv_bin(base)).await;
    if !venv_has_torch(base) {
        check_pytorch_disk_space(app, base, cache_root.as_deref(), gpu)?;
    }

    // uv prints one "Downloading torch (1.9GiB)" line and then nothing until
    // the multi-GB wheel is done, so without this the step looks frozen.
    let watch = Arc::new(UvDownloadWatch::default());
    let observer: LineObserver = {
        let watch = watch.clone();
        Arc::new(move |line: &str| watch.observe(line))
    };
    let monitor = tokio::spawn(watch_pytorch_install(
        app.clone(),
        cache_root,
        label.to_string(),
        watch,
    ));
    let observer = Some(observer);

    let result = match gpu {
        "nvidia" => {
            let index_url = nvidia_pytorch_index_url().await;
            emit_log(app, &format!("Using PyTorch index: {}", index_url));
            uv_pip_observed(
                app,
                base,
                &[
                    "torch",
                    "torchvision",
                    "torchaudio",
                    "--index-url",
                    index_url,
                ],
                net,
                false,
                observer.clone(),
            )
            .await
        }
        "amd" if amd_windows_rocm => {
            emit_log(app, "Using AMD's ROCm-on-Windows PyTorch preview (7.2.1)");
            install_amd_windows_rocm_pytorch(app, base, net).await
        }
        "amd" => {
            let index_url = amd_pytorch_index_url().await;
            emit_log(app, &format!("Using PyTorch index: {}", index_url));
            // Linux always gets real ROCm wheels from amd_pytorch_index_url() above,
            // so this CPU-only warning only applies where that function's cfg-gated
            // Windows/other-platform variants fall back to the CPU index — i.e. here,
            // on Windows, only when the GPU isn't on the ROCm preview's allowlist
            // (amd_windows_rocm is false, see amd_windows_rocm_model_supported).
            #[cfg(not(target_os = "linux"))]
            emit_log(
                app,
                "⚠ WARNING: this AMD GPU doesn't support GPU acceleration here. \
                 PyTorch will be installed in CPU-only mode. AMD ROCm works on Linux \
                 for most discrete cards, or on Windows via AMD's ROCm preview for a \
                 narrow set of RDNA3/4 models.",
            );
            let args = pytorch_index_pip_args(index_url);
            uv_pip_observed(app, base, &args, net, false, observer.clone()).await
        }
        "intel" => {
            let args = pytorch_index_pip_args("https://download.pytorch.org/whl/xpu");
            uv_pip_observed(app, base, &args, net, false, observer.clone()).await
        }
        "mps" => {
            uv_pip_observed(
                app,
                base,
                &["torch", "torchvision", "torchaudio"],
                net,
                true,
                observer.clone(),
            )
            .await
        }
        "cpu" if cfg!(target_os = "macos") => {
            // CPU execution uses the same native PyPI wheels as MPS on macOS.
            uv_pip_observed(
                app,
                base,
                &["torch", "torchvision", "torchaudio"],
                net,
                true,
                observer.clone(),
            )
            .await
        }
        _ => {
            let args = pytorch_index_pip_args("https://download.pytorch.org/whl/cpu");
            uv_pip_observed(app, base, &args, net, false, observer.clone()).await
        }
    };

    monitor.abort();
    result
}

async fn step_install_deps(
    app: &AppHandle,
    base: &Path,
    net: &SetupNetworkOpts,
) -> Result<(), String> {
    let requirements = base.join("comfyui").join("requirements.txt");
    let uv = uv_bin(base);
    let python = venv_python(base);
    let python_dir = base.join("python");

    let python_str = python.to_string_lossy().to_string();
    let python_dir_str = python_dir.to_string_lossy().to_string();
    let req_str = requirements.to_string_lossy().to_string();

    let mut cmd = tokio::process::Command::new(uv);
    cmd.arg("pip")
        .arg("install")
        .arg("--python")
        .arg(&python_str)
        .arg("-r")
        .arg(&req_str)
        // ComfyUI leaves certifi unpinned, so an existing venv keeps an old one.
        .arg(CERTIFI_REQUIREMENT)
        .env("UV_PYTHON_INSTALL_DIR", &python_dir_str);
    crate::comfyui::nodes::apply_pip_install_options(
        &mut cmd,
        true,
        net.network_proxy.as_deref(),
        net.pip_index_url.as_deref(),
    )?;

    // Keep the underlying cause: the common failures here (a corrupted
    // site-packages path, a proxy rejection, a full disk) are only actionable if
    // the user can see which one it was.
    run_command_logged(app, cmd)
        .await
        .map_err(|e| format!("Failed to install ComfyUI dependencies: {e}"))
}

/// True when the venv's torch is a CUDA build (`torch.version.cuda` is set).
/// Used to decide whether `triton-windows` is worth installing — no GPU vendor is
/// persisted in config, so the venv itself is the source of truth on update runs.
async fn venv_torch_is_cuda(base: &Path) -> bool {
    let mut cmd = tokio::process::Command::new(venv_python(base));
    cmd.arg("-c")
        .arg("import torch,sys; sys.exit(0 if torch.version.cuda else 1)");
    matches!(run_probe_output(&mut cmd, 30).await, Some(out) if out.status.success())
}

/// The CUDA version the venv's torch was built against, e.g. `(13, 0)`.
/// `None` when torch is missing, broken, or a CPU build.
async fn venv_torch_cuda_version(base: &Path) -> Option<(u32, u32)> {
    let mut cmd = tokio::process::Command::new(venv_python(base));
    cmd.arg("-c")
        .arg("import torch; print(torch.version.cuda or '')");
    let out = run_probe_output(&mut cmd, 30).await?;
    if !out.status.success() {
        return None;
    }
    parse_major_minor(&String::from_utf8_lossy(&out.stdout))
}

/// Ensure `triton-windows` is present on Windows + CUDA installs.
///
/// The convrot quantization kernels in `comfy-kitchen` (pinned by ComfyUI's own
/// requirements.txt) pick a backend in the order hip → cuda → triton → eager.
/// When the prebuilt CUDA kernels can't load, triton is the last fast path; without
/// it comfy-kitchen silently degrades to pure-PyTorch eager and a quantized model
/// generates *slower* than its unquantized base. Linux CUDA torch wheels bundle
/// triton; Windows torch does not, and upstream triton publishes no Windows wheels.
///
/// Non-fatal by design: eager still produces correct images, so a failure here is a
/// speed warning, never a blocked install.
async fn ensure_quant_kernel_backend(app: &AppHandle, base: &Path, net: &SetupNetworkOpts) {
    if !cfg!(target_os = "windows") {
        return;
    }
    if !venv_torch_is_cuda(base).await {
        return;
    }
    emit_log(app, "Ensuring Triton (fast quantization kernels)...");
    if let Err(e) = uv_pip(app, base, &["triton-windows"], net, true).await {
        emit_log(
            app,
            &format!(
                "Warning: could not install triton-windows ({}). Quantized (convrot) models will still work but run slower.",
                e
            ),
        );
    }
}

/// Verify the quantization kernel package imports in the venv.
///
/// `comfy-kitchen` is pinned by ComfyUI's requirements.txt and provides the
/// int4/int8 convrot kernels. If it is missing or broken, quantized checkpoints fail
/// at generate time with an opaque `convrot_w4a4` error; surfacing it here points at
/// the real cause. Non-fatal: unquantized models don't need it.
async fn verify_quant_stack(app: &AppHandle, base: &Path) {
    let mut cmd = tokio::process::Command::new(venv_python(base));
    cmd.arg("-c").arg("import comfy_kitchen");
    match run_probe_output(&mut cmd, 30).await {
        Some(out) if out.status.success() => {}
        Some(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            emit_log(
                app,
                &format!(
                    "Warning: comfy_kitchen could not be imported ({}). Quantized (convrot) models will not load.",
                    stderr.trim()
                ),
            );
        }
        None => emit_log(
            app,
            "Warning: could not check the quantization kernels (probe failed or timed out).",
        ),
    }

    // comfy-kitchen enables its optimized CUDA and Triton backends only on a torch
    // built against CUDA 13.0 or newer, and drops to eager below that — where a
    // quantized checkpoint is slower than its unquantized base. New installs get
    // cu130 (see `nvidia_pytorch_index_url`), but an existing venv keeps whatever
    // build it was created with until PyTorch is reinstalled. Only advise re-running
    // setup when setup would actually pick a newer build for this GPU; on hardware
    // CUDA 13 dropped, cu128 is the best available and the advice would be a loop.
    let cuda_version = venv_torch_cuda_version(base).await;
    if let Some((major, minor)) = cuda_version {
        if major < 13 && nvidia_pytorch_index_url().await.ends_with("cu130") {
            emit_log(
                app,
                &format!(
                    "Warning: this environment's PyTorch is built against CUDA {}.{}. Quantized \
                     (convrot) models will still generate correctly, but comfy-kitchen needs CUDA \
                     13.0 or newer for its fast kernels and falls back to slow eager ones below \
                     that. Re-run setup to rebuild the environment on the CUDA 13 build.",
                    major, minor
                ),
            );
        }
    }

    // Installing triton-windows is not enough on its own: its JIT needs a
    // C compiler at runtime, so a package that pip-installed cleanly can still
    // fail to import. Check the import, not just the install.
    if cfg!(target_os = "windows") && cuda_version.is_some() {
        let mut cmd = tokio::process::Command::new(venv_python(base));
        cmd.arg("-c").arg("import triton");
        if !matches!(run_probe_output(&mut cmd, 30).await, Some(out) if out.status.success()) {
            emit_log(
                app,
                "Warning: Triton could not be imported. Quantized (convrot) models will still \
                 generate correctly, but fall back to slow eager kernels and can be slower than \
                 the unquantized model.",
            );
        }
    }
}

fn step_install_custom_nodes(base: &Path) -> Result<(), String> {
    let comfyui = base.join("comfyui");
    // Install into custom_nodes/ — ComfyUI auto-discovers all .py files here
    // and supports the comfy_entrypoint extension API used by our node.
    let custom_nodes = comfyui.join("custom_nodes");
    let blueprints = comfyui.join("blueprints");
    std::fs::create_dir_all(&custom_nodes).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&blueprints).map_err(|e| e.to_string())?;

    // Embedded at compile time from comfyui-nodes/ directory
    let node_py = include_str!("../../comfyui-nodes/nodes_tiled_diffusion.py");
    let blueprint = include_str!("../../comfyui-nodes/Image Tiled Upscale (img2img).json");

    std::fs::write(custom_nodes.join("nodes_tiled_diffusion.py"), node_py)
        .map_err(|e| format!("Failed to write node: {}", e))?;
    std::fs::write(
        blueprints.join("Image Tiled Upscale (img2img).json"),
        blueprint,
    )
    .map_err(|e| format!("Failed to write blueprint: {}", e))?;

    Ok(())
}

/// Verify that a freshly-installed attention backend can actually be imported.
/// A pip "success" that can't `import` (missing triton, CUDA mismatch) must be
/// treated as a failure so the caller can fall back to the default backend.
async fn verify_attention_import(base: &Path, import_name: &str) -> Result<(), String> {
    let python = venv_python(base);
    let mut cmd = tokio::process::Command::new(python);
    cmd.arg("-c").arg(format!("import {}", import_name));
    hide_window(&mut cmd);
    let output = cmd
        .output()
        .await
        .map_err(|e| format!("failed to run python: {}", e))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "could not import {} after install: {}",
            import_name,
            stderr.trim()
        ))
    }
}

/// Install an optional attention backend package into the venv, then verify it
/// imports. On Windows the SageAttention backends also install `triton-windows`
/// (Windows torch doesn't bundle triton and official triton has no Windows wheels).
async fn step_install_attention_backend(
    app: &AppHandle,
    base: &Path,
    backend: &str,
    net: &SetupNetworkOpts,
    http: &reqwest::Client,
) -> Result<(), String> {
    let is_windows = cfg!(target_os = "windows");
    match backend {
        "comfy_kitchen" => {
            emit_log(app, "Verifying Comfy Kitchen INT8 attention...");
            if crate::attention::comfy_kitchen_int8_attention_available(&venv_python(base)).await {
                Ok(())
            } else {
                Err(
                    "Comfy Kitchen INT8 attention is not available on this GPU or PyTorch build"
                        .into(),
                )
            }
        }
        "sage_v1" => {
            emit_log(app, "Installing SageAttention v1...");
            let mut pkgs = vec!["sageattention==1.0.6"];
            if is_windows {
                pkgs.push("triton-windows");
            }
            uv_pip(app, base, &pkgs, net, true).await?;
            verify_attention_import(base, "sageattention").await
        }
        "sage_v2" => {
            // SageAttention 2.x is not on PyPI: Windows installs a prebuilt
            // wheel matched to the venv's torch/CUDA/Python build, Linux
            // compiles the pinned upstream source.
            if is_windows {
                emit_log(app, "Detecting the venv's PyTorch build...");
                let build = crate::attention::probe_torch_build(&venv_python(base))
                    .await
                    .map_err(|e| format!("cannot install sage_v2: {}", e))?;
                emit_log(
                    app,
                    &format!(
                        "Looking up a prebuilt SageAttention v2 wheel for {}...",
                        build.describe()
                    ),
                );
                let wheel = crate::attention::resolve_sage2_windows_wheel(http, &build)
                    .await
                    .map_err(|e| format!("cannot install sage_v2: {}", e))?;
                emit_log(app, &format!("Installing {}...", wheel.file_name));
                uv_pip(
                    app,
                    base,
                    &[wheel.url.as_str(), "triton-windows"],
                    net,
                    true,
                )
                .await?;
            } else {
                emit_log(
                    app,
                    "Building SageAttention v2 from source (CUDA kernels)...",
                );
                uv_pip(
                    app,
                    base,
                    &[
                        crate::attention::SAGE2_LINUX_GIT_SPEC,
                        "--no-build-isolation",
                    ],
                    net,
                    true,
                )
                .await?;
            }
            verify_attention_import(base, "sageattention").await
        }
        "flash_v1" => {
            emit_log(app, "Installing FlashAttention v1...");
            uv_pip(
                app,
                base,
                &["flash-attn<2.0", "--no-build-isolation"],
                net,
                true,
            )
            .await?;
            verify_attention_import(base, "flash_attn").await
        }
        "flash_v2" => {
            emit_log(app, "Installing FlashAttention v2...");
            uv_pip(
                app,
                base,
                &["flash-attn", "--no-build-isolation"],
                net,
                true,
            )
            .await?;
            verify_attention_import(base, "flash_attn").await
        }
        _ => Ok(()),
    }
}

/// Max VRAM in MB reported under a `/sys/class/drm`-shaped root, across all
/// `card*/device` entries. Checks `mem_info_vram_total` (i915, and AMD's
/// `amdgpu`) first, falling back to `tile0/vram0/total_bytes` (Intel's newer
/// `xe` driver, default for Battlemage and increasingly used for Alchemist).
/// No vendor filtering -- both paths only exist for dedicated VRAM in
/// practice, matching the pre-existing (also unfiltered) behavior here.
/// Dedicated VRAM in bytes for a single `.../cardN/device` sysfs dir, or
/// `None` if neither path exists. Both `mem_info_vram_total` (i915, amdgpu)
/// and `tile0/vram0/total_bytes` (Intel's `xe` driver) are only ever present
/// for cards with local memory -- an integrated GPU has neither file, which
/// is what lets callers use presence (not just value) to tell discrete and
/// integrated GPUs apart.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn device_vram_bytes(device_dir: &std::path::Path) -> Option<u64> {
    std::fs::read_to_string(device_dir.join("mem_info_vram_total"))
        .ok()
        .or_else(|| std::fs::read_to_string(device_dir.join("tile0/vram0/total_bytes")).ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

// Only called from the #[cfg(target_os = "linux")] block; tests exercise it
// cross-platform, so the function is ungated but unused on non-Linux.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_vram_from_drm_root(root: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    let mut max_vram: u64 = 0;
    for entry in entries.flatten() {
        let device_dir = entry.path().join("device");
        if let Some(bytes) = device_vram_bytes(&device_dir) {
            max_vram = max_vram.max(bytes / (1024 * 1024));
        }
    }
    max_vram
}

/// Detect total GPU VRAM in megabytes. Returns 0 if detection fails.
async fn detect_vram_mb() -> u64 {
    // NVIDIA: nvidia-smi reports MiB
    let nvidia_result = {
        let mut cmd = tokio::process::Command::new("nvidia-smi");
        cmd.args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"]);
        hide_window(&mut cmd);
        cmd.output().await
    };
    if let Ok(output) = nvidia_result {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(max) = text
                .lines()
                .filter_map(|l| l.trim().parse::<u64>().ok())
                .max()
            {
                return max;
            }
        }
    }

    // AMD (mem_info_vram_total) and Intel Arc (i915: mem_info_vram_total,
    // xe: tile0/vram0/total_bytes) both expose VRAM via sysfs (Linux only).
    #[cfg(target_os = "linux")]
    {
        let max_vram = parse_vram_from_drm_root(std::path::Path::new("/sys/class/drm"));
        if max_vram > 0 {
            return max_vram;
        }
    }

    // Windows: query GPU VRAM via WMI (covers AMD, Intel, etc.)
    #[cfg(target_os = "windows")]
    {
        let mut cmd = tokio::process::Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-Command",
            "Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty AdapterRAM",
        ]);
        hide_window(&mut cmd);
        if let Ok(output) = cmd.output().await {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                if let Some(max) = text
                    .lines()
                    .filter_map(|l| l.trim().parse::<u64>().ok())
                    .max()
                {
                    let mb = max / (1024 * 1024);
                    if mb > 0 {
                        return mb;
                    }
                }
            }
        }
    }

    // Apple Silicon has unified memory, not dedicated VRAM. Report it in
    // diagnostics while leaving ComfyUI in its shared-memory default mode.
    #[cfg(target_os = "macos")]
    {
        if let Ok(system) = sysinfo::System::new_all() {
            log::info!(
                "Apple unified memory: {} MiB (shared with macOS)",
                system.total_memory() / (1024 * 1024)
            );
        }
    }

    0
}

/// Choose the best VRAM mode based on detected VRAM.
fn recommended_vram_mode(vram_mb: u64) -> &'static str {
    if vram_mb >= 24000 {
        "high" // 24 GB+ — --highvram keeps everything resident; only safe with headroom
    } else if vram_mb >= 4000 {
        "normal" // 4-24 GB — load fully for sampling, offload between gens
    } else if vram_mb > 0 {
        "low" // < 4 GB
    } else {
        "normal" // unknown — safe default
    }
}

// ─── Tauri commands ─────────────────────────────────────────────────────────

/// Evaluate whether first-run setup is genuinely complete.
///
/// Remote mode trusts `.setup_complete` (or `cfg.setup_complete`) when a
/// server URL is set. Local mode requires a runnable `comfyui/main.py` at
/// `cfg.comfyui_path` or `<dir>/comfyui`: if the user deleted/broke their
/// `comfyui` folder while `.setup_complete` remained on disk, remove the stale
/// marker so the Setup Wizard opens cleanly instead of leaving the app stuck.
fn resolve_setup_complete(dir: &Path, cfg: &config::AppConfig) -> bool {
    let marker = dir.join(".setup_complete");
    let is_remote =
        matches!(cfg.server_mode, config::ServerMode::Remote) && !cfg.server_url.trim().is_empty();
    if is_remote {
        if marker.exists() {
            return true;
        }
        if cfg.setup_complete {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(&marker, "");
            log::info!(
                "Recovered setup state for remote ComfyUI at {}",
                cfg.server_url
            );
            return true;
        }
        return false;
    }

    let configured_main = !cfg.comfyui_path.trim().is_empty()
        && Path::new(&cfg.comfyui_path).join("main.py").exists();
    let default_main = dir.join("comfyui").join("main.py").exists();
    if configured_main || default_main {
        if !marker.exists() {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(&marker, "");
            log::info!(
                "Recovered setup state: ComfyUI found at {}",
                if configured_main {
                    cfg.comfyui_path.as_str()
                } else {
                    "default data directory"
                }
            );
        }
        return true;
    }

    if marker.exists() {
        log::warn!(
            "Setup marker found at {} but ComfyUI main.py is missing; reopening setup",
            marker.display()
        );
        let _ = std::fs::remove_file(&marker);
    }

    false
}

#[tauri::command]
pub async fn check_setup(app: AppHandle) -> Result<bool, AppError> {
    let dir = data_dir(&app)?;
    let cfg = config::load_persisted_config();
    Ok(resolve_setup_complete(&dir, &cfg))
}

#[tauri::command]
pub async fn detect_gpu() -> Result<String, AppError> {
    Ok(detect_gpu_type().await)
}

/// Return the current resolved data directory path so the frontend can show it.
#[tauri::command]
pub async fn get_install_path(app: AppHandle) -> Result<String, AppError> {
    let dir = data_dir(&app)?;
    Ok(dir.to_string_lossy().to_string())
}

/// Scan common locations for existing AI tool model directories.
/// Returns a list of detected paths with metadata about which tool they belong to.
#[tauri::command]
pub async fn detect_model_directories() -> Result<Vec<DetectedModelDir>, AppError> {
    Ok(scan_model_directories())
}

#[derive(Clone, serde::Serialize)]
pub struct DetectedModelDir {
    pub path: String,
    pub tool: String,
    pub has_checkpoints: bool,
    pub has_loras: bool,
    pub has_vae: bool,
}

/// Public alias so webserver.rs can call this without the `desktop` feature gate.
pub fn scan_model_directories_pub() -> Vec<DetectedModelDir> {
    scan_model_directories()
}

fn scan_model_directories() -> Vec<DetectedModelDir> {
    let mut results = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // Collect candidate directories based on platform
    let mut candidates: Vec<(PathBuf, &str)> = Vec::new();

    if let Some(home) = dirs::home_dir() {
        // ComfyUI common locations
        for name in &["ComfyUI", "comfyui"] {
            candidates.push((home.join(name).join("models"), "ComfyUI"));
            candidates.push((home.join("Desktop").join(name).join("models"), "ComfyUI"));
            candidates.push((home.join("Documents").join(name).join("models"), "ComfyUI"));
        }

        // A1111 / Forge
        for name in &[
            "stable-diffusion-webui",
            "stable-diffusion-webui-forge",
            "sd-webui-forge",
        ] {
            candidates.push((home.join(name).join("models"), "A1111/Forge"));
            candidates.push((
                home.join("Desktop").join(name).join("models"),
                "A1111/Forge",
            ));
        }

        // SwarmUI
        candidates.push((home.join("SwarmUI").join("Models"), "SwarmUI"));
        candidates.push((home.join("StableSwarmUI").join("Models"), "SwarmUI"));

        // StabilityMatrix
        candidates.push((
            home.join("StabilityMatrix").join("Models"),
            "StabilityMatrix",
        ));
        candidates.push((
            home.join(".stabilitymatrix").join("Models"),
            "StabilityMatrix",
        ));
        candidates.push((
            home.join("AppData")
                .join("Roaming")
                .join("StabilityMatrix")
                .join("Models"),
            "StabilityMatrix",
        ));
    }

    // Windows: check common drive roots
    #[cfg(target_os = "windows")]
    {
        for drive in &["C:", "D:", "E:", "F:", "G:"] {
            let root = PathBuf::from(drive).join("\\");
            for name in &["ComfyUI", "comfyui"] {
                candidates.push((root.join(name).join("models"), "ComfyUI"));
            }
            for name in &["stable-diffusion-webui", "stable-diffusion-webui-forge"] {
                candidates.push((root.join(name).join("models"), "A1111/Forge"));
            }
            candidates.push((root.join("SwarmUI").join("Models"), "SwarmUI"));
            candidates.push((
                root.join("StabilityMatrix").join("Models"),
                "StabilityMatrix",
            ));
        }
    }

    // Linux: check /opt and common locations
    #[cfg(target_os = "linux")]
    {
        let opt = PathBuf::from("/opt");
        candidates.push((opt.join("ComfyUI").join("models"), "ComfyUI"));
        candidates.push((
            opt.join("stable-diffusion-webui").join("models"),
            "A1111/Forge",
        ));
    }

    for (path, tool) in candidates {
        if !path.exists() || !path.is_dir() {
            continue;
        }

        // Canonicalize to avoid duplicates
        let canonical = match path.canonicalize() {
            Ok(p) => p.to_string_lossy().to_string(),
            Err(_) => path.to_string_lossy().to_string(),
        };
        if !seen.insert(canonical.clone()) {
            continue;
        }

        // Check what model types exist in this directory
        let has_checkpoints = path.join("checkpoints").is_dir()
            || path.join("Stable-diffusion").is_dir()
            || path.join("Stable-Diffusion").is_dir()
            || path.join("StableDiffusion").is_dir();
        let has_loras = path.join("loras").is_dir()
            || path.join("Lora").is_dir()
            || path.join("LyCORIS").is_dir();
        let has_vae = path.join("vae").is_dir() || path.join("VAE").is_dir();

        // Only include if it has at least one recognizable model directory
        if has_checkpoints || has_loras || has_vae {
            results.push(DetectedModelDir {
                path: path.to_string_lossy().to_string(),
                tool: tool.to_string(),
                has_checkpoints,
                has_loras,
                has_vae,
            });
        }
    }

    results
}

/// Move the entire MooshieUI installation to a new directory.
/// Copies all data, updates the bootstrap pointer, and rewrites config paths.
#[tauri::command]
pub async fn move_installation(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    new_path: String,
) -> Result<(), AppError> {
    let new_path = new_path.trim().to_string();
    if new_path.is_empty() {
        return Err("New path cannot be empty".into());
    }

    let current = data_dir(&app)?;
    let dest = PathBuf::from(&new_path);

    if current == dest {
        return Err("New path is the same as the current location".into());
    }

    // Prevent recursive nesting: ensure neither path is inside the other.
    // Canonicalize existing paths; for the destination (which may not exist yet)
    // canonicalize the nearest existing ancestor.
    let current_canon = current.canonicalize().unwrap_or_else(|_| current.clone());
    let dest_canon = {
        let mut ancestor = dest.clone();
        loop {
            if ancestor.exists() {
                break ancestor
                    .canonicalize()
                    .unwrap_or_else(|_| ancestor.clone())
                    .join(dest.strip_prefix(&ancestor).unwrap_or(Path::new("")));
            }
            if !ancestor.pop() {
                break dest.clone();
            }
        }
    };
    if dest_canon.starts_with(&current_canon) {
        return Err(format!(
            "Cannot move into a subdirectory of the current installation. \
             '{}' is inside '{}'. Choose a location outside the current install folder.",
            dest.display(),
            current.display()
        )
        .into());
    }
    if current_canon.starts_with(&dest_canon) && current_canon != dest_canon {
        return Err(format!(
            "Cannot move to a parent of the current installation. \
             '{}' contains '{}'. Choose a different location.",
            dest.display(),
            current.display()
        )
        .into());
    }

    // Verify current installation exists
    if !current.exists() {
        return Err(format!(
            "Current data directory does not exist: {}",
            current.display()
        )
        .into());
    }

    // Create destination parent if needed
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create destination parent: {}", e))?;
    }

    // Check destination doesn't already have stuff (unless empty)
    if dest.exists() && dest.is_dir() {
        let is_empty = dest
            .read_dir()
            .map(|mut d| d.next().is_none())
            .unwrap_or(false);
        if !is_empty {
            return Err(format!(
                "Destination already exists and is not empty: {}. Choose an empty folder or a new path.",
                dest.display()
            )
            .into());
        }
    }

    emit(&app, "move", "Stopping ComfyUI...", 5);

    // Stop ComfyUI if running
    if let Err(e) = crate::comfyui::process::stop_comfyui_process(&state).await {
        log::warn!("Could not stop ComfyUI before move: {}", e);
    }

    // Determine the current gallery location *before* copying.
    // If gallery_path is already custom (outside the data dir), it stays as-is.
    // If it's the default ({data_dir}/gallery), we keep it in place and set
    // gallery_path to the old absolute path so images are NOT copied (could be 400GB+).
    let old_gallery = {
        let cfg = state.config.read().await;
        if let Some(ref custom) = cfg.gallery_path {
            let p = PathBuf::from(custom.trim());
            if !p.as_os_str().is_empty() {
                Some(p) // Already custom — won't be inside `current`
            } else {
                None
            }
        } else {
            None
        }
    };
    let default_gallery = current.join("gallery");
    let gallery_is_default = old_gallery.is_none();
    let preserved_gallery_path = if gallery_is_default && default_gallery.exists() {
        // Gallery lives inside the data dir — skip copying it and point to the old location
        Some(default_gallery.clone())
    } else {
        old_gallery
    };

    emit(
        &app,
        "move",
        "Copying files to new location... This may take a few minutes.",
        15,
    );

    // Copy the entire directory tree, but skip the gallery if it's the default location
    // (it can be enormous — hundreds of GB of images).
    if gallery_is_default && default_gallery.exists() {
        copy_dir_recursive_skip(&current, &dest, "gallery")
            .map_err(|e| format!("Failed to copy data: {}", e))?;
    } else {
        copy_dir_recursive(&current, &dest).map_err(|e| format!("Failed to copy data: {}", e))?;
    }

    emit(&app, "move", "Updating configuration...", 85);

    // Update config paths to point to new location
    {
        let mut cfg = state.config.write().await;
        // Replace the old base path with the new one in comfyui_path and venv_path
        // Compare by path components, not string prefix: `/x/Mooshie` must
        // not match `/x/Mooshie-old/comfyui`.
        cfg.comfyui_path = match Path::new(&cfg.comfyui_path).strip_prefix(&current) {
            Ok(rest) => dest.join(rest).to_string_lossy().to_string(),
            // Default layout
            Err(_) => dest.join("comfyui").to_string_lossy().to_string(),
        };
        cfg.venv_path = match Path::new(&cfg.venv_path).strip_prefix(&current) {
            Ok(rest) => dest.join(rest).to_string_lossy().to_string(),
            Err(_) => dest.join("venv").to_string_lossy().to_string(),
        };

        // Preserve gallery at its current location instead of copying it
        if let Some(ref gp) = preserved_gallery_path {
            cfg.gallery_path = Some(gp.to_string_lossy().to_string());
        }

        // Save config to new location
        let config_json = serde_json::to_string_pretty(&*cfg).map_err(|e| e.to_string())?;
        std::fs::write(dest.join("config.json"), config_json)
            .map_err(|e| format!("Failed to write config to new location: {}", e))?;
    }

    // Update bootstrap pointer
    config::save_custom_data_dir(&new_path)?;

    // Recreate the venv so that pyvenv.cfg and uv trampoline executables
    // point to the new Python location.  Without this, `uv` / `python.exe`
    // inside the venv still reference the old absolute path and will fail
    // with "entity not found" on Windows (os error 2).
    let uv = uv_bin(&dest);
    let venv_dir = dest.join("venv");
    let python_dir = dest.join("python");
    if uv.exists() && venv_dir.exists() {
        emit(&app, "move", "Updating virtual environment paths...", 88);
        let python_dir_str = python_dir.to_string_lossy().to_string();
        let venv_dir_str = venv_dir.to_string_lossy().to_string();
        let uv_str = uv.to_string_lossy().to_string();
        // Read the copied venv's own pyvenv.cfg rather than assuming 3.11 —
        // an AMD ROCm-on-Windows-preview install created it with 3.12, and
        // hardcoding 3.11 here would silently downgrade/corrupt that venv.
        let python_version = venv_python_version(&venv_dir).unwrap_or_else(|| "3.11".to_string());
        let mut cmd = tokio::process::Command::new(&uv_str);
        cmd.args([
            "venv",
            &venv_dir_str,
            "--python",
            &python_version,
            "--allow-existing",
        ])
        .env("UV_PYTHON_INSTALL_DIR", &python_dir_str)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
        hide_window(&mut cmd);
        match cmd.status().await {
            Ok(s) if s.success() => {
                log::info!("Venv re-created at new location successfully");
            }
            Ok(s) => {
                log::warn!("uv venv --allow-existing exited with {}", s);
            }
            Err(e) => {
                log::warn!("Failed to re-create venv after move: {}", e);
            }
        }
    }

    // Copy .setup_complete marker
    if current.join(".setup_complete").exists() && !dest.join(".setup_complete").exists() {
        let _ = std::fs::write(dest.join(".setup_complete"), "1");
    }

    emit(&app, "move", "Cleaning up old location...", 90);

    // Remove the old install, but keep the gallery the config now points at
    // (a default gallery stays in place rather than being copied) and the
    // bootstrap pointer written above (it lives here when this was the
    // platform default data dir). Removing the whole tree deleted both.
    let keep: Vec<PathBuf> = preserved_gallery_path
        .iter()
        .cloned()
        .chain(std::iter::once(current.join("data_dir.txt")))
        .collect();
    if let Err(e) = remove_dir_contents_except(&current, &keep) {
        log::warn!(
            "Could not fully remove old data directory {}: {}. You may want to delete it manually.",
            current.display(),
            e
        );
    }

    emit(
        &app,
        "done",
        &format!("Installation moved to {}", dest.display()),
        100,
    );
    Ok(())
}

/// Maximum directory nesting depth for recursive copy — a safety net
/// to prevent infinite recursion if source/destination overlap detection
/// is somehow bypassed.
const MAX_COPY_DEPTH: u32 = 64;

/// Delete everything inside `dir` except the `keep` paths and the folders
/// leading to them, then remove `dir` itself if nothing was kept. Symlinks
/// are removed, never followed.
fn remove_dir_contents_except(dir: &Path, keep: &[PathBuf]) -> std::io::Result<()> {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let keep: Vec<PathBuf> = keep.iter().map(|k| canon(k)).collect();
    remove_dir_contents_except_inner(&canon(dir), &keep)
}

fn remove_dir_contents_except_inner(dir: &Path, keep: &[PathBuf]) -> std::io::Result<()> {
    let mut kept_any = false;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if keep.iter().any(|k| *k == path) {
            kept_any = true;
            continue;
        }
        let file_type = std::fs::symlink_metadata(&path)?.file_type();
        if file_type.is_dir() && keep.iter().any(|k| k.starts_with(&path)) {
            remove_dir_contents_except_inner(&path, keep)?;
            kept_any = true;
        } else if file_type.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    if !kept_any {
        std::fs::remove_dir(dir)?;
    }
    Ok(())
}

/// Recursively copy a directory and all its contents.
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    copy_dir_recursive_inner(src, dst, 0, None)
}

/// Recursively copy a directory, skipping one top-level subdirectory by name.
fn copy_dir_recursive_skip(src: &Path, dst: &Path, skip_dir_name: &str) -> std::io::Result<()> {
    copy_dir_recursive_inner(src, dst, 0, Some(skip_dir_name))
}

fn copy_dir_recursive_inner(
    src: &Path,
    dst: &Path,
    depth: u32,
    skip_top_level: Option<&str>,
) -> std::io::Result<()> {
    if depth > MAX_COPY_DEPTH {
        return Err(std::io::Error::other(format!(
            "Directory nesting exceeded {} levels — aborting to prevent infinite recursion. \
                 Source '{}' may overlap with destination '{}'.",
            MAX_COPY_DEPTH,
            src.display(),
            dst.display()
        )));
    }
    std::fs::create_dir_all(dst)?;

    // Skip the destination directory if it appears inside the source tree
    let dst_canon = dst.canonicalize().ok();
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());

        // If this source entry IS the destination folder, skip it to avoid recursion
        if file_type.is_dir() {
            if let Some(ref dc) = dst_canon {
                if let Ok(sp) = src_path.canonicalize() {
                    if sp == *dc {
                        continue;
                    }
                }
            }
        }

        // At the top level (depth 0), skip the named directory if requested
        if depth == 0 && file_type.is_dir() {
            if let Some(skip_name) = skip_top_level {
                if entry.file_name().to_string_lossy() == skip_name {
                    log::info!(
                        "Skipping '{}' directory during move (gallery preserved in place)",
                        skip_name
                    );
                    continue;
                }
            }
        }

        if file_type.is_dir() {
            copy_dir_recursive_inner(&src_path, &dst_path, depth + 1, None)?;
        } else if file_type.is_symlink() {
            // Try to preserve symlinks; fall back to copying content on Windows
            // where symlink creation requires admin privileges (error 1314)
            let target = std::fs::read_link(&src_path)?;
            let symlink_created = {
                #[cfg(unix)]
                {
                    std::os::unix::fs::symlink(&target, &dst_path).is_ok()
                }
                #[cfg(windows)]
                {
                    if target.is_dir() {
                        std::os::windows::fs::symlink_dir(&target, &dst_path).is_ok()
                    } else {
                        std::os::windows::fs::symlink_file(&target, &dst_path).is_ok()
                    }
                }
            };
            if !symlink_created {
                // Symlink failed — copy the actual content instead
                let real_path = std::fs::canonicalize(&src_path)?;
                if real_path.is_dir() {
                    copy_dir_recursive_inner(&real_path, &dst_path, depth + 1, None)?;
                } else {
                    std::fs::copy(&real_path, &dst_path)?;
                }
            }
        } else {
            std::fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn run_setup(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    gpu_type: Option<String>,
    install_path: Option<String>,
    attention_backend: Option<String>,
    network_proxy: Option<String>,
    pip_index_url: Option<String>,
) -> Result<(), AppError> {
    let _setup = acquire_foreground_setup_lock(Some(&app)).await?;
    #[cfg(target_os = "macos")]
    crate::comfyui::runtime::validate_host()?;
    let net = SetupNetworkOpts::from_options(network_proxy.clone(), pip_index_url.clone());
    // If user chose a custom install path, save it as the bootstrap pointer
    // before anything else so all subsequent path resolution uses it.
    if let Some(ref path) = install_path {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            config::save_custom_data_dir(trimmed)?;
        }
    }
    let base = data_dir(&app)?;
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    #[cfg(windows)]
    {
        emit(&app, "git", "Checking Git for ComfyUI...", 1);
        crate::comfyui::git::ensure_available(
            &base,
            &state.http_client,
            net.network_proxy.as_deref(),
        )
        .await?;
    }

    // 0. Stop ComfyUI first. Re-running setup over an existing install rewrites
    //    the venv, and on Windows an executable that is currently running cannot
    //    be replaced — a live ComfyUI holds `venv\Scripts\python.exe` open and
    //    `uv venv` fails with "Access is denied. (os error 5)". Same reason
    //    `update_comfyui` stops the server before touching the working tree.
    crate::comfyui::process::stop_comfyui_process(&state)
        .await
        .ok();

    // 1. Download uv
    emit(&app, "uv", "Downloading uv package manager...", 5);
    step_download_uv(&app, &base, &state.http_client).await?;

    // 1b. Use user-selected GPU type, or auto-detect if not provided. Done before
    // Python/venv creation because an AMD GPU eligible for the ROCm-on-Windows
    // preview needs a Python 3.12 venv (the preview's wheels are cp312-only) —
    // every other case still uses 3.11.
    let gpu = match gpu_type {
        Some(ref g) if !g.is_empty() => g.clone(),
        _ => detect_gpu_type().await,
    };
    #[cfg(target_os = "macos")]
    if !matches!(gpu.as_str(), "mps" | "cpu") {
        return Err(AppError::Other(
            "Apple Silicon supports Apple Metal or CPU. Select one of those backends in setup."
                .into(),
        ));
    }
    #[cfg(target_os = "windows")]
    let amd_windows_rocm = gpu == "amd" && detect_amd_windows_rocm_supported().await;
    #[cfg(not(target_os = "windows"))]
    let amd_windows_rocm = false;
    let python_version = if cfg!(target_os = "macos") {
        crate::comfyui::runtime::MACOS_PYTHON.trim()
    } else if amd_windows_rocm {
        "3.12"
    } else {
        "3.11"
    };

    // 2. Install Python
    emit(
        &app,
        "python",
        &format!(
            "Installing Python {} (this may take a minute)...",
            python_version
        ),
        15,
    );
    step_install_python(&app, &base, python_version).await?;

    // 3. Download ComfyUI
    emit(&app, "comfyui", "Downloading ComfyUI...", 30);
    step_download_comfyui(&app, &base, &state.http_client, &net).await?;

    // 4. Create venv
    emit(&app, "venv", "Creating virtual environment...", 40);
    step_create_venv(&app, &base, python_version).await?;

    // 5. Install PyTorch for the detected/selected GPU
    let label = match gpu.as_str() {
        "nvidia" => "NVIDIA CUDA",
        "amd" if amd_windows_rocm => "AMD ROCm (Windows preview)",
        #[cfg(target_os = "linux")]
        "amd" => "AMD ROCm",
        #[cfg(not(target_os = "linux"))]
        "amd" => "AMD (CPU-only — GPU not on the ROCm-on-Windows preview allowlist)",
        "intel" => "Intel XPU",
        "mps" => "Apple Metal",
        _ => "CPU",
    };
    emit(
        &app,
        "pytorch",
        &format!(
            "Installing PyTorch ({})... This may take several minutes.",
            label
        ),
        50,
    );
    step_install_pytorch(&app, &base, &gpu, label, amd_windows_rocm, &net).await?;

    // 6. Install ComfyUI deps
    emit(&app, "deps", "Installing ComfyUI dependencies...", 75);
    step_install_deps(&app, &base, &net).await?;

    #[cfg(target_os = "macos")]
    {
        let report =
            crate::comfyui::runtime::verify_python(&venv_python(&base), gpu == "mps").await?;
        emit_log(&app, &format!("Apple Silicon runtime verified: {report}"));
    }

    // 6b. Quantization (convrot) kernels: comfy-kitchen ships with the deps above,
    // but needs Triton for its fast path on Windows. Both steps are non-fatal.
    ensure_quant_kernel_backend(&app, &base, &net).await;
    verify_quant_stack(&app, &base).await;

    // 7. Custom nodes
    emit(&app, "nodes", "Installing MooshieUI custom nodes...", 85);
    step_install_custom_nodes(&base)?;

    // 7b. Optional attention backend (NVIDIA CUDA, or Linux AMD ROCm for comfy_kitchen)
    let mut attention = attention_backend
        .as_deref()
        .unwrap_or("default")
        .to_string();
    let attention_gpu_ok = gpu == "nvidia"
        || (attention == "comfy_kitchen" && gpu == "amd" && cfg!(target_os = "linux"));
    if !attention_gpu_ok && attention != "default" {
        emit_log(
            &app,
            if attention == "comfy_kitchen" {
                "Using default attention: Comfy Kitchen INT8 requires NVIDIA CUDA or Linux AMD ROCm."
            } else {
                "Using default attention: optional Sage/Flash backends require NVIDIA CUDA."
            },
        );
        attention = "default".to_string();
    }
    if attention != "default" {
        emit(
            &app,
            "attention",
            &format!("Installing attention backend ({})...", attention),
            88,
        );
        if let Err(e) =
            step_install_attention_backend(&app, &base, &attention, &net, &state.http_client).await
        {
            // Non-fatal, but reset to "default" so we never persist a backend whose
            // package isn't actually installed (which would crash ComfyUI at launch).
            log::warn!(
                "Attention backend install failed, falling back to default: {}",
                e
            );
            emit_log(
                &app,
                &format!("⚠ Attention backend install failed: {}. Using default.", e),
            );
            attention = "default".to_string();
        }
    }

    // 8. Detect VRAM and persist config
    emit(
        &app,
        "config",
        "Detecting VRAM and saving configuration...",
        95,
    );
    let vram_mb = detect_vram_mb().await;
    // ComfyUI manages Apple shared memory. Total system RAM is not free VRAM.
    let vram_mode = if cfg!(target_os = "macos") {
        "normal"
    } else {
        recommended_vram_mode(vram_mb)
    };
    log::info!(
        "Detected {}MB VRAM, setting vram_mode={}",
        vram_mb,
        vram_mode
    );
    {
        let mut cfg = state.config.write().await;
        cfg.comfyui_path = base.join("comfyui").to_string_lossy().to_string();
        cfg.venv_path = base.join("venv").to_string_lossy().to_string();
        #[cfg(target_os = "macos")]
        crate::comfyui::runtime::set_macos_cpu_mode(&mut cfg.extra_args, gpu == "cpu");
        cfg.vram_mode = vram_mode.to_string();
        cfg.attention_backend = attention;
        cfg.network_proxy = net.network_proxy.clone();
        cfg.pip_index_url = net.pip_index_url.clone();
        cfg.setup_complete = true;
        config::save_config(&cfg)?;
    }

    std::fs::write(base.join(".setup_complete"), "1").map_err(|e| e.to_string())?;
    emit(&app, "done", "Setup complete! Starting ComfyUI...", 100);
    Ok(())
}

// ─── In-app ComfyUI updater ──────────────────────────────────────────────────

/// Report the installed ComfyUI version against the pinned target so the
/// Settings UI can offer an update.
#[tauri::command]
pub async fn get_comfyui_version(app: AppHandle) -> Result<ComfyUiVersionInfo, AppError> {
    let base = data_dir(&app)?;
    Ok(comfyui_version_info(&base.join("comfyui")))
}

#[derive(Clone, serde::Serialize)]
pub struct ComfyUiUpdateResult {
    pub updated: bool,
    /// Display label for the managed source installed.
    pub target_ref: String,
    /// "git-fetch" for an existing git checkout, "git-init" when a zip install
    /// was converted to a managed checkout.
    pub method: String,
}

/// Update the installed ComfyUI to [`comfyui_source_ref`]: stop the server,
/// move the working tree onto the tag, reinstall ComfyUI's Python deps, and
/// redeploy the bundled MooshieUI custom nodes. ComfyUI is left stopped; the
/// caller restarts it (via `start_comfyui`) so the full websocket wiring runs.
#[tauri::command]
pub async fn update_comfyui(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<ComfyUiUpdateResult, AppError> {
    let _setup = acquire_foreground_setup_lock(Some(&app)).await?;
    let base = data_dir(&app)?;
    let comfyui_dir = base.join("comfyui");
    if !comfyui_dir.join("main.py").exists() {
        return Err("ComfyUI is not installed yet. Run setup first.".into());
    }
    {
        let config = state.config.read().await;
        if config.server_mode == config::ServerMode::Remote {
            return Err(
                "Update ComfyUI on the remote host. This updater manages the local installation."
                    .into(),
            );
        }
        let configured = std::fs::canonicalize(&config.comfyui_path)?;
        if configured != std::fs::canonicalize(&comfyui_dir)? {
            return Err("This updater manages the ComfyUI installation in MooshieUI's data folder. Update the configured external installation separately.".into());
        }
    }

    let net = {
        let config = state.config.read().await;
        SetupNetworkOpts::from_options(config.network_proxy.clone(), config.pip_index_url.clone())
    };
    // Git discovery/download and fetching do not change the working source or
    // Python environment. Fail here while the existing server is still usable.
    emit(&app, "git", "Checking Git for the ComfyUI update...", 5);
    let git = crate::comfyui::git::ensure_available(
        &base,
        &state.http_client,
        net.network_proxy.as_deref(),
    )
    .await?;
    emit(
        &app,
        "comfyui",
        &format!("Fetching ComfyUI {}...", comfyui_target_label()),
        10,
    );
    let checkout = crate::comfyui::git::prepare_checkout(
        &git,
        &comfyui_dir,
        "https://github.com/Comfy-Org/ComfyUI.git",
        comfyui_source_ref(),
        net.network_proxy.as_deref(),
    )
    .await
    .map_err(|error| {
        log::error!("ComfyUI update preparation failed: {error}");
        error
    })?;

    emit(&app, "snapshot", "Saving pre-update snapshot...", 20);
    if let Err(err) = crate::comfyui_snapshot::capture_snapshot(
        &base,
        &comfyui_dir,
        &git,
        &venv_python(&base),
        &uv_bin(&base),
        comfyui_source_ref(),
    )
    .await
    {
        log::warn!("Pre-update ComfyUI snapshot skipped: {err}");
    }

    // 1. Stop ComfyUI so the working tree is not locked (Windows) and the new
    //    version is picked up on the next start.
    emit(
        &app,
        "comfyui",
        &format!(
            "Stopping ComfyUI to update to {}...",
            comfyui_target_label()
        ),
        20,
    );
    crate::comfyui::process::stop_comfyui_process(&state).await?;

    // 2. Move the working tree onto the pinned tag. The marker goes down first:
    //    from here until every step below has succeeded the install is
    //    half-applied (new source, dependencies still from the old release), and
    //    the version report must say so rather than reading the checkout as
    //    "up to date" and hiding the retry.
    let marker = comfyui_dir.join(crate::comfyui_version::UPDATE_PENDING_MARKER);
    std::fs::write(&marker, comfyui_source_ref())
        .map_err(|e| format!("Cannot mark ComfyUI update pending: {e}"))?;
    emit(
        &app,
        "comfyui",
        &format!("Updating ComfyUI to {}...", comfyui_target_label()),
        30,
    );
    checkout.apply().await?;

    // 3. Reinstall ComfyUI's Python deps (a new release may add/upgrade them).
    emit(&app, "deps", "Updating ComfyUI dependencies...", 55);
    step_install_deps(&app, &base, &net).await?;

    // 3b. Re-ensure the quantization kernel backend: a new ComfyUI release can bump
    // comfy-kitchen, and an attention-backend switch may have happened since setup.
    emit(&app, "deps", "Checking quantization kernels...", 75);
    ensure_quant_kernel_backend(&app, &base, &net).await;
    verify_quant_stack(&app, &base).await;

    // 4. Redeploy bundled MooshieUI custom nodes (content-hash gated internally).
    emit(&app, "nodes", "Redeploying MooshieUI custom nodes...", 85);
    let comfy_str = comfyui_dir.to_string_lossy().to_string();
    crate::comfyui::nodes::ensure_mooshie_nodes(&comfy_str)?;
    step_install_custom_nodes(&base)?;

    // 5. Every step landed, so the install is coherent again.
    std::fs::remove_file(&marker).ok();

    emit(
        &app,
        "done",
        &format!("ComfyUI updated to {}.", comfyui_target_label()),
        100,
    );
    Ok(ComfyUiUpdateResult {
        updated: true,
        target_ref: comfyui_target_label().to_string(),
        method: checkout.method.to_string(),
    })
}

/// Return saved pre-update ComfyUI snapshots, newest first.
#[tauri::command]
pub async fn get_comfyui_snapshots(
    app: AppHandle,
) -> Result<Vec<crate::comfyui_snapshot::ComfyUiSnapshotSummary>, AppError> {
    let base = data_dir(&app)?;
    Ok(crate::comfyui_snapshot::list_snapshots(&base))
}

async fn restore_frozen_deps(
    app: &AppHandle,
    base: &Path,
    net: &SetupNetworkOpts,
    frozen_packages: &str,
) -> Result<(), String> {
    if frozen_packages.trim().is_empty() {
        return Err("Snapshot contains no recorded Python packages".into());
    }
    let uv = uv_bin(base);
    if !uv.is_file() {
        return Err("uv package manager not found for frozen restore".into());
    }
    let req_path = base.join(format!(
        ".comfyui-rollback-{}.txt",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::write(&req_path, frozen_packages)
        .map_err(|e| format!("Failed to write temporary rollback requirements: {e}"))?;

    let python = venv_python(base);
    let python_dir = base.join("python");
    let mut cmd = tokio::process::Command::new(uv);
    cmd.arg("pip")
        .arg("install")
        .arg("--python")
        .arg(python.to_string_lossy().as_ref())
        .arg("-r")
        .arg(req_path.to_string_lossy().as_ref())
        .env(
            "UV_PYTHON_INSTALL_DIR",
            python_dir.to_string_lossy().as_ref(),
        );
    let apply_res = crate::comfyui::nodes::apply_pip_install_options(
        &mut cmd,
        true,
        net.network_proxy.as_deref(),
        net.pip_index_url.as_deref(),
    );
    let result = match apply_res {
        Ok(()) => run_command_logged(app, cmd).await,
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&req_path);
    result
}

/// Roll back the managed ComfyUI checkout and Python dependencies to a saved
/// pre-update snapshot. Leaves ComfyUI stopped; the caller restarts it via `start_comfyui`.
#[tauri::command]
pub async fn rollback_comfyui(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    snapshot_id: String,
) -> Result<ComfyUiUpdateResult, AppError> {
    let _setup = acquire_foreground_setup_lock(Some(&app)).await?;
    let base = data_dir(&app)?;
    let comfyui_dir = base.join("comfyui");
    if !comfyui_dir.join("main.py").exists() {
        return Err("ComfyUI is not installed yet. Run setup first.".into());
    }
    {
        let config = state.config.read().await;
        if config.server_mode == config::ServerMode::Remote {
            return Err(
                "Roll back ComfyUI on the remote host. This tool manages the local installation."
                    .into(),
            );
        }
        let configured = std::fs::canonicalize(&config.comfyui_path)?;
        if configured != std::fs::canonicalize(&comfyui_dir)? {
            return Err("Rollback manages the ComfyUI installation in MooshieUI's data folder. Manage the configured external installation separately.".into());
        }
    }

    let snapshot = crate::comfyui_snapshot::load_snapshot(&base, &snapshot_id)?;
    let net = {
        let config = state.config.read().await;
        SetupNetworkOpts::from_options(config.network_proxy.clone(), config.pip_index_url.clone())
    };

    emit(&app, "git", "Checking Git for ComfyUI rollback...", 5);
    let git = crate::comfyui::git::ensure_available(
        &base,
        &state.http_client,
        net.network_proxy.as_deref(),
    )
    .await?;

    let comfy_str = comfyui_dir.to_string_lossy().to_string();
    let verify_arg = format!("{}^0", snapshot.comfyui_commit);
    let local_ok = crate::comfyui::git::run_git(
        &git,
        &["-C", &comfy_str, "rev-parse", "--verify", &verify_arg],
        None,
    )
    .await
    .map(|rev| rev.eq_ignore_ascii_case(&snapshot.comfyui_commit))
    .unwrap_or(false);

    let prepared_checkout = if local_ok {
        None
    } else {
        emit(&app, "comfyui", "Fetching snapshot ComfyUI revision...", 15);
        Some(
            crate::comfyui::git::prepare_checkout(
                &git,
                &comfyui_dir,
                "https://github.com/Comfy-Org/ComfyUI.git",
                &snapshot.comfyui_commit,
                net.network_proxy.as_deref(),
            )
            .await?,
        )
    };

    emit(&app, "stopping", "Stopping ComfyUI for rollback...", 25);
    crate::comfyui::process::stop_comfyui_process(&state).await?;

    let marker = comfyui_dir.join(crate::comfyui_version::UPDATE_PENDING_MARKER);
    std::fs::write(&marker, &snapshot.comfyui_commit)
        .map_err(|e| format!("Cannot mark ComfyUI rollback pending: {e}"))?;

    let label = snapshot
        .comfyui_version
        .clone()
        .unwrap_or_else(|| snapshot.comfyui_commit[..8].to_string());
    emit(
        &app,
        "comfyui",
        &format!("Restoring ComfyUI {label}..."),
        35,
    );
    if let Some(checkout) = prepared_checkout {
        checkout.apply().await?;
    } else {
        crate::comfyui::git::run_git(
            &git,
            &[
                "-C",
                &comfy_str,
                "reset",
                "--hard",
                &snapshot.comfyui_commit,
            ],
            None,
        )
        .await
        .map_err(|e| format!("Failed to restore ComfyUI commit: {e}"))?;
    }

    emit(&app, "deps", "Restoring Python dependencies...", 55);
    if let Err(err) = restore_frozen_deps(&app, &base, &net, &snapshot.python_packages).await {
        log::warn!(
            "Frozen package restore failed ({err}); falling back to requirements.txt for {label}"
        );
        step_install_deps(&app, &base, &net).await?;
    }
    ensure_quant_kernel_backend(&app, &base, &net).await;
    verify_quant_stack(&app, &base).await;

    emit(&app, "nodes", "Restoring custom node revisions...", 80);
    let custom_nodes_dir = comfyui_dir.join("custom_nodes");
    for node in &snapshot.custom_nodes {
        if !crate::comfyui_snapshot::validate_node_dirname(&node.name)
            || !crate::comfyui_snapshot::is_valid_commit_sha(&node.revision)
        {
            continue;
        }
        let node_dir = custom_nodes_dir.join(&node.name);
        if !node_dir.is_dir() || !node_dir.join(".git").exists() {
            continue;
        }
        let node_str = node_dir.to_string_lossy().to_string();
        if let Err(err) = crate::comfyui::git::run_git(
            &git,
            &["-C", &node_str, "reset", "--hard", &node.revision],
            None,
        )
        .await
        {
            log::warn!(
                "Could not restore custom node '{}' to {}: {err}",
                node.name,
                &node.revision[..8]
            );
        }
    }

    crate::comfyui::nodes::ensure_mooshie_nodes(&comfy_str)?;
    step_install_custom_nodes(&base)?;
    std::fs::remove_file(&marker).ok();

    emit(
        &app,
        "done",
        &format!("ComfyUI rolled back to {label}."),
        100,
    );
    Ok(ComfyUiUpdateResult {
        updated: true,
        target_ref: label,
        method: "snapshot-rollback".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        amd_windows_rocm_model_supported, check_resume, content_range_start, device_vram_bytes,
        find_file_named, format_bytes, free_space_on, is_disk_full, is_network_failure,
        is_uv_lock_timeout, is_uv_program, parse_uv_size, parse_uv_version,
        parse_vram_from_drm_root, place_uv_binaries, pytorch_download_percent,
        remove_dir_contents_except, resolve_setup_complete, uv_asset_name, uv_download,
        uv_download_announcement, uv_setup_env_defaults, uv_written_bytes, venv_certifi_version,
        venv_python_version, OutputFlags, ResumeCheck, UvDownloadWatch, CERTIFI_MIN,
        CERTIFI_REQUIREMENT, UV_ASSETS, UV_VERSION,
    };
    use std::fs;

    #[test]
    fn uv_lock_timeouts_are_recognised() {
        // uv 0.13's own wording, as a Windows user hit it installing CUDA torch.
        assert!(is_uv_lock_timeout(
            "error: Failed to acquire lock on the client cache"
        ));
        assert!(is_uv_lock_timeout(
            "  Caused by: Timeout (300s) when waiting for lock on `C:\\Users\\u\\AppData\\Local\\uv\\cache\\wheels-v7\\index\\09e0bc338403d139\\torch\\2.14.1+cu130-cp311-cp311-win_amd64.lock` at `C:\\Users\\u\\AppData\\Local\\uv\\cache\\wheels-v7\\index\\09e0bc338403d139\\torch\\2.14.1+cu130-cp311-cp311-win_amd64.lock`, is another uv process running? You can set `UV_LOCK_TIMEOUT` to increase the timeout."
        ));
        assert!(!is_uv_lock_timeout("Resolved 42 packages in 1.2s"));
        assert!(!is_uv_lock_timeout(
            "error: Request failed after 3 retries: Timeout"
        ));
    }

    #[test]
    fn uv_download_sizes_are_parsed() {
        assert_eq!(parse_uv_size("512B"), Some(512));
        assert_eq!(parse_uv_size("2.0MiB"), Some(2 * 1024 * 1024));
        assert_eq!(
            parse_uv_size("1.9GiB"),
            Some((1.9 * 1024.0 * 1024.0 * 1024.0) as u64)
        );
        assert_eq!(parse_uv_size("MiB"), None);
        assert_eq!(parse_uv_size("12 parsecs"), None);
        // uv 0.13's own lines, captured from a torch install.
        assert_eq!(
            uv_download_announcement("Downloading torch (199.8MiB)"),
            Some((199.8 * 1024.0 * 1024.0) as u64)
        );
        assert_eq!(uv_download_announcement(" Downloaded torch"), None);
        assert_eq!(uv_download_announcement("Downloading cpython-3.11"), None);
    }

    #[test]
    fn uv_download_watch_follows_uv_output() {
        let watch = UvDownloadWatch::default();
        assert!(
            watch.downloading(),
            "no announcement yet counts as downloading"
        );
        for line in [
            "Resolved 10 packages in 1.42s",
            "Downloading networkx (2.0MiB)",
            "Downloading torch (1.9GiB)",
            " Downloaded networkx",
        ] {
            watch.observe(line);
        }
        assert!(watch.downloading());
        watch.observe(" Downloaded torch");
        assert!(!watch.downloading());
        watch.observe("Prepared 10 packages in 8.35s");
        assert!(watch.prepared.load(std::sync::atomic::Ordering::Relaxed));
        let announced = watch
            .announced_bytes
            .load(std::sync::atomic::Ordering::Relaxed);
        assert!(announced > 2_000_000_000 && announced < 2_100_000_000);
    }

    #[test]
    fn pytorch_percent_stays_inside_its_step() {
        assert_eq!(pytorch_download_percent(5_000, 0), 50);
        assert_eq!(pytorch_download_percent(0, 1_000), 50);
        let half = pytorch_download_percent(750, 1_000);
        assert!(half > 50 && half < 72, "{half}");
        assert_eq!(pytorch_download_percent(10_000, 1_000), 72);
    }

    #[test]
    fn bytes_are_shown_in_decimal_units() {
        assert_eq!(format_bytes(1_240_000_000), "1.24 GB");
        assert_eq!(format_bytes(640_000_000), "640 MB");
        assert_eq!(format_bytes(6_100_000), "6 MB");
    }

    #[test]
    fn network_and_disk_failures_are_recognised() {
        assert!(is_network_failure(
            "  Caused by: Failed to download distribution due to network timeout. Try increasing UV_HTTP_TIMEOUT (current value: 30s)."
        ));
        assert!(is_network_failure(
            "  Caused by: request or response body error: operation timed out"
        ));
        assert!(!is_network_failure(
            "  Caused by: Timeout (300s) when waiting for lock on `C:\\uv\\cache\\torch.lock`"
        ));
        assert!(!is_network_failure("Resolved 42 packages in 1.2s"));
        assert!(is_disk_full("error: No space left on device (os error 28)"));
        assert!(is_disk_full(
            "error: There is not enough space on the disk. (os error 112)"
        ));
        assert!(!is_disk_full("Installed 10 packages in 143ms"));

        let mut flags = OutputFlags::default();
        flags.note("error: There is not enough space on the disk. (os error 112)");
        let merged = flags.merge(OutputFlags {
            lock_timeout: true,
            ..Default::default()
        });
        assert!(merged.disk_full && merged.lock_timeout && !merged.network_error);
    }

    #[test]
    fn setup_uv_env_raises_timeouts_and_retries() {
        let defaults = uv_setup_env_defaults();
        let get = |key: &str| defaults.iter().find(|(k, _, _)| *k == key).unwrap();
        assert_eq!(get("UV_LOCK_TIMEOUT").1, "14400");
        let (_, http_timeout, aliases) = get("UV_HTTP_TIMEOUT");
        assert!(
            http_timeout.parse::<u32>().unwrap() > 30,
            "uv's own default is 30 s"
        );
        assert!(aliases.contains(&"HTTP_TIMEOUT"));
        assert!(get("UV_HTTP_RETRIES").1.parse::<u32>().unwrap() > 3);
    }

    #[test]
    fn free_space_comes_from_the_deepest_mount() {
        let mounts = vec![
            (std::path::PathBuf::from("/"), 100),
            (std::path::PathBuf::from("/mnt/data"), 7),
            (std::path::PathBuf::from("/mnt/dat"), 3),
        ];
        let on = |p: &str| free_space_on(std::path::Path::new(p), &mounts).map(|(_, f)| f);
        assert_eq!(on("/home/u/.cache/uv"), Some(100));
        assert_eq!(on("/mnt/data/MooshieUI"), Some(7));
        assert_eq!(on("/mnt/data"), Some(7));
        assert_eq!(
            on("/mnt/database"),
            Some(100),
            "a name prefix is not a mount"
        );
        assert_eq!(free_space_on(std::path::Path::new("/x"), &[]), None);
    }

    #[test]
    fn written_bytes_count_only_new_uv_temp_folders() {
        let root = unique_temp_dir("uv-written");
        std::fs::create_dir_all(root.join(".tmpOld")).unwrap();
        std::fs::write(root.join(".tmpOld/a"), vec![0u8; 50]).unwrap();
        let baseline: std::collections::HashSet<_> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        std::fs::create_dir_all(root.join(".tmpNew/torch/lib")).unwrap();
        std::fs::write(root.join(".tmpNew/torch/lib/x.dll"), vec![0u8; 300]).unwrap();
        std::fs::create_dir_all(root.join("archive-v0")).unwrap();
        std::fs::write(root.join("archive-v0/old"), vec![0u8; 999]).unwrap();
        let mut seen = std::collections::HashMap::new();
        assert_eq!(uv_written_bytes(&root, &baseline, &mut seen), 300);
        // uv moves the finished folder into the cache: it still counts.
        std::fs::rename(root.join(".tmpNew"), root.join("archive-v0/done")).unwrap();
        std::fs::write(root.join(".tmpNext"), vec![0u8; 20]).unwrap();
        assert_eq!(uv_written_bytes(&root, &baseline, &mut seen), 320);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn only_uv_gets_the_uv_lock_timeout() {
        assert!(is_uv_program("uv".as_ref()));
        assert!(is_uv_program("uv.exe".as_ref()));
        assert!(is_uv_program("C:/MooshieUI/bin/UV.EXE".as_ref()));
        assert!(is_uv_program(
            "/home/u/.local/share/mooshieui/bin/uv".as_ref()
        ));
        assert!(!is_uv_program("powershell".as_ref()));
        assert!(!is_uv_program("unzip".as_ref()));
        assert!(!is_uv_program("/opt/uvx".as_ref()));
    }

    #[test]
    fn moving_an_install_keeps_the_in_place_gallery_and_pointer() {
        let current = unique_temp_dir("move-cleanup");
        fs::create_dir_all(current.join("gallery/users/bob")).unwrap();
        fs::write(current.join("gallery/a.jxl"), b"img").unwrap();
        fs::write(current.join("gallery/users/bob/b.jxl"), b"img").unwrap();
        fs::write(current.join("gallery/index.sqlite"), b"db").unwrap();
        fs::create_dir_all(current.join("comfyui/models")).unwrap();
        fs::write(current.join("comfyui/models/m.safetensors"), b"m").unwrap();
        fs::write(current.join("config.json"), b"{}").unwrap();
        fs::write(current.join("data_dir.txt"), b"/new").unwrap();

        let keep = vec![current.join("gallery"), current.join("data_dir.txt")];
        remove_dir_contents_except(&current, &keep).unwrap();

        assert!(current.join("gallery/a.jxl").is_file());
        assert!(current.join("gallery/users/bob/b.jxl").is_file());
        assert!(current.join("gallery/index.sqlite").is_file());
        assert!(current.join("data_dir.txt").is_file());
        assert!(!current.join("comfyui").exists());
        assert!(!current.join("config.json").exists());
        let _ = fs::remove_dir_all(&current);
    }

    #[test]
    fn move_cleanup_keeps_nested_paths_and_removes_empty_dirs() {
        let current = unique_temp_dir("move-cleanup-nested");
        fs::create_dir_all(current.join("data/pics")).unwrap();
        fs::write(current.join("data/pics/a.jxl"), b"img").unwrap();
        fs::write(current.join("data/other.txt"), b"x").unwrap();
        remove_dir_contents_except(&current, &[current.join("data/pics")]).unwrap();
        assert!(current.join("data/pics/a.jxl").is_file());
        assert!(!current.join("data/other.txt").exists());

        let empty = unique_temp_dir("move-cleanup-empty");
        fs::create_dir_all(empty.join("sub")).unwrap();
        remove_dir_contents_except(&empty, &[empty.join("data_dir.txt")]).unwrap();
        assert!(!empty.exists());
        let _ = fs::remove_dir_all(&current);
    }

    #[test]
    fn uv_download_is_pinned_and_hashed_for_this_platform() {
        let (url, sha256) = uv_download(uv_asset_name()).expect("platform asset is pinned");
        assert!(url.contains(&format!("/releases/download/{UV_VERSION}/")));
        assert!(!url.contains("latest"));
        assert!(url.ends_with(uv_asset_name()));
        assert_eq!(sha256.len(), 64);
        for (asset, sha256) in UV_ASSETS {
            assert!(asset.starts_with("uv-"), "{asset}");
            assert_eq!(sha256.len(), 64, "{asset}");
            assert!(sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{asset}");
        }
        assert!(uv_download("uv-unknown.tar.gz").is_none());
    }

    #[test]
    fn uv_version_parses_cli_output_and_compares() {
        assert_eq!(
            parse_uv_version("uv 0.13.4 (x86_64-unknown-linux-gnu)"),
            Some((0, 13, 4))
        );
        assert_eq!(
            parse_uv_version("uv 0.12.19 (abc1234 2026-09-24)\n"),
            Some((0, 12, 19))
        );
        assert_eq!(parse_uv_version("0.9.0"), Some((0, 9, 0)));
        assert_eq!(parse_uv_version("uv 0.5.0-rc.1"), Some((0, 5, 0)));
        assert_eq!(parse_uv_version("uv"), None);
        assert_eq!(parse_uv_version(""), None);
        let pinned = parse_uv_version(UV_VERSION).expect("pinned version parses");
        assert!(parse_uv_version("uv 0.12.19").unwrap() < pinned);
        assert!(parse_uv_version("uv 0.13.10").unwrap() > pinned);
    }

    #[test]
    fn certifi_floor_matches_its_requirement() {
        let floor = format!(
            "certifi>={}.{}.{}",
            CERTIFI_MIN.0, CERTIFI_MIN.1, CERTIFI_MIN.2
        );
        assert_eq!(CERTIFI_REQUIREMENT, floor);
    }

    #[test]
    fn venv_certifi_version_reads_the_dist_info() {
        let venv = unique_temp_dir("certifi-venv");
        let site = if cfg!(target_os = "windows") {
            venv.join("Lib").join("site-packages")
        } else {
            venv.join("lib").join("python3.11").join("site-packages")
        };
        fs::create_dir_all(site.join("certifi")).unwrap();
        assert_eq!(venv_certifi_version(&venv), None);
        fs::create_dir_all(site.join("certifi-2026.7.22.dist-info")).unwrap();
        assert_eq!(venv_certifi_version(&venv), Some((2026, 7, 22)));
        assert!(venv_certifi_version(&venv).unwrap() < CERTIFI_MIN);
        let _ = fs::remove_dir_all(&venv);
    }

    #[test]
    fn uv_binaries_replace_the_old_ones() {
        let root = unique_temp_dir("uv-place");
        let exe = std::env::consts::EXE_SUFFIX;
        let staging = root.join("staging").join("uv-x86_64-unknown-linux-gnu");
        let bin = root.join("bin");
        fs::create_dir_all(&staging).unwrap();
        fs::create_dir_all(&bin).unwrap();
        fs::write(staging.join(format!("uv{exe}")), b"new uv").unwrap();
        fs::write(staging.join(format!("uvx{exe}")), b"new uvx").unwrap();
        fs::write(bin.join(format!("uv{exe}")), b"old uv").unwrap();

        assert!(find_file_named(&root.join("staging"), &format!("uv{exe}"), 0).is_none());
        place_uv_binaries(&root.join("staging"), &bin).unwrap();
        assert_eq!(fs::read(bin.join(format!("uv{exe}"))).unwrap(), b"new uv");
        assert_eq!(fs::read(bin.join(format!("uvx{exe}"))).unwrap(), b"new uvx");

        // uv itself is required; a missing uvx is not.
        assert!(place_uv_binaries(&root.join("staging"), &bin).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn content_range_start_parses_byte_ranges() {
        assert_eq!(content_range_start("bytes 100-199/200"), Some(100));
        assert_eq!(content_range_start("bytes 0-9/*"), Some(0));
        assert_eq!(content_range_start("bytes */200"), None);
        assert_eq!(content_range_start("items 1-2/3"), None);
    }

    #[test]
    fn resume_only_appends_a_matching_partial_response() {
        assert_eq!(check_resume(200, 0, None), ResumeCheck::Restart);
        assert_eq!(
            check_resume(206, 100, Some("bytes 100-199/200")),
            ResumeCheck::Append
        );
        // Wrong offset or no Content-Range: splicing would corrupt the file.
        assert_eq!(
            check_resume(206, 100, Some("bytes 0-199/200")),
            ResumeCheck::Discard
        );
        assert_eq!(check_resume(206, 100, None), ResumeCheck::Discard);
        // Server ignored the Range and sent the whole file.
        assert_eq!(check_resume(200, 100, None), ResumeCheck::Restart);
    }

    #[test]
    fn range_not_satisfiable_never_marks_a_partial_complete() {
        assert_eq!(
            check_resume(416, 100, Some("bytes */50")),
            ResumeCheck::Discard
        );
        assert_eq!(check_resume(416, 100, None), ResumeCheck::Discard);
    }

    fn unique_temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-test-{}-{}",
            name,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn archive_overlay_preserves_models_and_only_marks_complete_after_copy() {
        let root = unique_temp_dir("comfy-source-overlay");
        let source = root.join("source");
        let destination = root.join("comfyui");
        fs::create_dir_all(source.join("comfy")).unwrap();
        fs::create_dir_all(destination.join("models")).unwrap();
        fs::write(source.join("main.py"), "new entrypoint").unwrap();
        fs::write(source.join("comfy/sd.py"), "new loader").unwrap();
        fs::write(destination.join("models/user-model.bin"), "keep this model").unwrap();
        fs::write(destination.join("comfy"), "simulate interrupted install").unwrap();
        assert!(super::copy_comfyui_source(&source, &destination).is_err());
        assert!(!destination.join("main.py").exists());
        fs::remove_file(destination.join("comfy")).unwrap();
        super::copy_comfyui_source(&source, &destination).unwrap();
        assert_eq!(
            fs::read_to_string(destination.join("models/user-model.bin")).unwrap(),
            "keep this model"
        );
        assert_eq!(
            fs::read_to_string(destination.join("comfy/sd.py")).unwrap(),
            "new loader"
        );
        assert!(destination.join("main.py").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_i915_mem_info_vram_total_path() {
        let root = unique_temp_dir("i915");
        let device_dir = root.join("card0").join("device");
        fs::create_dir_all(&device_dir).unwrap();
        fs::write(device_dir.join("mem_info_vram_total"), "17179869184").unwrap(); // 16 GiB
        assert_eq!(parse_vram_from_drm_root(&root), 16384);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn parses_xe_tile0_vram0_total_bytes_path_when_mem_info_absent() {
        let root = unique_temp_dir("xe");
        let device_dir = root.join("card0").join("device");
        let tile_dir = device_dir.join("tile0").join("vram0");
        fs::create_dir_all(&tile_dir).unwrap();
        fs::write(tile_dir.join("total_bytes"), "17179869184").unwrap(); // 16 GiB
        assert_eq!(parse_vram_from_drm_root(&root), 16384);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn prefers_mem_info_vram_total_when_both_paths_present() {
        let root = unique_temp_dir("both");
        let device_dir = root.join("card0").join("device");
        let tile_dir = device_dir.join("tile0").join("vram0");
        fs::create_dir_all(&tile_dir).unwrap();
        fs::write(device_dir.join("mem_info_vram_total"), "8589934592").unwrap(); // 8 GiB
        fs::write(tile_dir.join("total_bytes"), "17179869184").unwrap(); // 16 GiB
        assert_eq!(parse_vram_from_drm_root(&root), 8192);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn takes_max_across_multiple_cards() {
        let root = unique_temp_dir("multi");
        let card0 = root.join("card0").join("device");
        let card1 = root.join("card1").join("device");
        fs::create_dir_all(&card0).unwrap();
        fs::create_dir_all(&card1).unwrap();
        fs::write(card0.join("mem_info_vram_total"), "8589934592").unwrap(); // 8 GiB
        fs::write(card1.join("mem_info_vram_total"), "17179869184").unwrap(); // 16 GiB
        assert_eq!(parse_vram_from_drm_root(&root), 16384);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn returns_zero_when_no_vram_files_present() {
        let root = unique_temp_dir("empty");
        fs::create_dir_all(root.join("card0").join("device")).unwrap();
        assert_eq!(parse_vram_from_drm_root(&root), 0);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn returns_zero_when_root_does_not_exist() {
        let root = std::env::temp_dir().join("mooshieui-test-nonexistent-drm-root");
        assert_eq!(parse_vram_from_drm_root(&root), 0);
    }

    // device_vram_bytes() is what gates the Linux Intel Arc sysfs detection
    // (setup.rs, detect_gpu_type) against misfiring on integrated GPUs: every
    // Intel CPU exposes a vendor=0x8086/class=0x0300 DRM device just like a
    // discrete Arc card, but only a card with local memory has either of
    // these sysfs files at all.
    #[test]
    fn device_vram_bytes_is_none_for_integrated_gpu_with_no_vram_files() {
        let root = unique_temp_dir("igpu");
        let device_dir = root.join("card0").join("device");
        fs::create_dir_all(&device_dir).unwrap();
        assert_eq!(device_vram_bytes(&device_dir), None);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn device_vram_bytes_is_some_for_discrete_gpu_with_vram_file() {
        let root = unique_temp_dir("dgpu");
        let device_dir = root.join("card0").join("device");
        fs::create_dir_all(&device_dir).unwrap();
        fs::write(device_dir.join("mem_info_vram_total"), "8589934592").unwrap(); // 8 GiB
        assert_eq!(device_vram_bytes(&device_dir), Some(8589934592));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn amd_windows_rocm_model_supported_matches_every_allowlisted_model() {
        let names = [
            "amd radeon rx 9070",
            "amd radeon rx 9070 xt",
            "amd radeon rx 9060 xt",
            "amd radeon ai pro r9700",
            "amd radeon rx 7900 xtx",
            "amd radeon pro w7900",
            "amd radeon pro w7900 dual slot",
            "amd radeon rx 7700",
        ];
        for name in names {
            assert!(
                amd_windows_rocm_model_supported(name),
                "expected {name:?} to be supported"
            );
        }
    }

    #[test]
    fn amd_windows_rocm_model_supported_excludes_rx_7700_xt() {
        assert!(!amd_windows_rocm_model_supported("amd radeon rx 7700 xt"));
    }

    #[test]
    fn amd_windows_rocm_model_supported_excludes_unrelated_models() {
        assert!(!amd_windows_rocm_model_supported("amd radeon rx 6800"));
        assert!(!amd_windows_rocm_model_supported("amd radeon graphics"));
        assert!(!amd_windows_rocm_model_supported("amd radeon rx 5600"));
    }

    #[test]
    fn venv_python_version_parses_version_key() {
        let root = unique_temp_dir("venv-version-key");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("pyvenv.cfg"),
            "home = /usr/bin\nversion = 3.12.7\n",
        )
        .unwrap();
        assert_eq!(venv_python_version(&root), Some("3.12".to_string()));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn venv_python_version_parses_version_info_key() {
        let root = unique_temp_dir("venv-version-info-key");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("pyvenv.cfg"), "version_info = 3.11.9\n").unwrap();
        assert_eq!(venv_python_version(&root), Some("3.11".to_string()));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn venv_python_version_none_when_cfg_missing() {
        let root = unique_temp_dir("venv-missing-cfg");
        fs::create_dir_all(&root).unwrap();
        assert_eq!(venv_python_version(&root), None);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn venv_python_version_none_when_key_missing() {
        let root = unique_temp_dir("venv-missing-key");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
        assert_eq!(venv_python_version(&root), None);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn resolve_setup_complete_clears_stale_marker_when_local_comfyui_missing() {
        let root = unique_temp_dir("setup-stale-marker");
        let marker = root.join(".setup_complete");
        fs::write(&marker, "1").unwrap();

        let cfg = crate::config::AppConfig {
            server_mode: crate::config::ServerMode::AutoLaunch,
            setup_complete: true,
            comfyui_path: root.join("missing_comfyui").to_string_lossy().to_string(),
            ..Default::default()
        };

        assert!(!resolve_setup_complete(&root, &cfg));
        assert!(!marker.exists());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn resolve_setup_complete_accepts_existing_local_comfyui_and_recovers_marker() {
        let root = unique_temp_dir("setup-local-present");
        let comfy = root.join("comfyui");
        fs::create_dir_all(&comfy).unwrap();
        fs::write(comfy.join("main.py"), "# entry\n").unwrap();

        let cfg = crate::config::AppConfig::default();
        assert!(resolve_setup_complete(&root, &cfg));
        assert!(root.join(".setup_complete").exists());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn resolve_setup_complete_trusts_remote_mode_without_local_comfyui() {
        let root = unique_temp_dir("setup-remote-mode");
        let cfg = crate::config::AppConfig {
            server_mode: crate::config::ServerMode::Remote,
            server_url: "http://192.168.1.50:8188".into(),
            setup_complete: true,
            ..Default::default()
        };

        assert!(resolve_setup_complete(&root, &cfg));
        assert!(root.join(".setup_complete").exists());
        fs::remove_dir_all(&root).ok();
    }

    #[tokio::test]
    async fn foreground_setup_lock_waits_for_background_tooling_and_rejects_second_foreground() {
        let bg = super::SETUP_LOCK.lock().await;
        let waiting = tokio::spawn(async { super::acquire_foreground_setup_lock(None).await });
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(!waiting.is_finished());
        drop(bg);

        let guard = waiting
            .await
            .expect("join succeeds")
            .expect("foreground acquires after background finishes");
        let second = super::acquire_foreground_setup_lock(None).await;
        assert_eq!(
            second.err(),
            Some("A ComfyUI setup or update is already running")
        );
        drop(guard);
    }

    #[test]
    fn format_command_failure_prefers_stderr_and_caps_detail_tail() {
        let err = vec!["first warning".to_string(), "error: disk full".to_string()];
        let out = vec!["stdout noise".to_string()];
        assert_eq!(
            super::format_command_failure("uv.exe", "exit code: 1", &err, &out),
            "uv.exe exited with status exit code: 1: first warning\nerror: disk full"
        );
        assert_eq!(
            super::format_command_failure("uv.exe", "exit code: 1", &[], &out),
            "uv.exe exited with status exit code: 1: stdout noise"
        );
        assert_eq!(
            super::format_command_failure("uv.exe", "exit code: 1", &[], &[]),
            "uv.exe exited with status exit code: 1"
        );

        let long_tail = vec!["a".repeat(500), format!("{}tail-cause", "b".repeat(400))];
        let formatted = super::format_command_failure("uv.exe", "exit code: 2", &long_tail, &[]);
        assert!(formatted.ends_with("tail-cause"));
        let detail = formatted
            .strip_prefix("uv.exe exited with status exit code: 2: ")
            .unwrap();
        assert_eq!(detail.chars().count(), super::COMMAND_FAILURE_DETAIL_CHARS);
    }

    #[test]
    fn pytorch_index_pip_args_prioritizes_backend_index_over_pypi() {
        let rocm = "https://download.pytorch.org/whl/rocm6.2";
        let args = super::pytorch_index_pip_args(rocm);
        assert_eq!(
            args,
            [
                "torch",
                "torchvision",
                "torchaudio",
                "--index",
                rocm,
                "--default-index",
                "https://pypi.org/simple/",
            ]
        );
        // Guard against the uv precedence pitfall where --extra-index-url PyPI
        // outranks --index-url and pulls generic CUDA torch from PyPI (#1230).
        assert!(!args.contains(&"--extra-index-url"));
    }
}

#[cfg(test)]
mod ps_quote_tests {
    use super::ps_quote;
    use std::path::Path;

    #[test]
    fn every_powershell_single_quote_is_doubled() {
        assert_eq!(ps_quote(Path::new("C:/Users/Ann/x")), "C:/Users/Ann/x");
        assert_eq!(
            ps_quote(Path::new("C:/Users/Cole's PC/x")),
            "C:/Users/Cole''s PC/x"
        );
        // U+2018, U+2019, U+201A and U+201B also end a single-quoted literal.
        assert_eq!(
            ps_quote(Path::new("a\u{2018}b\u{2019}c\u{201A}d\u{201B}e")),
            "a\u{2018}\u{2018}b\u{2019}\u{2019}c\u{201A}\u{201A}d\u{201B}\u{201B}e"
        );
        // Brackets are left to -LiteralPath, not escaped here.
        assert_eq!(ps_quote(Path::new("C:/m[1]")), "C:/m[1]");
    }
}
