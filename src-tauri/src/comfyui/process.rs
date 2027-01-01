use std::time::Duration;

use super::managed_process::{reserve_port, ManagedProcess};
use crate::config::{AppConfig, ServerMode};
use crate::error::AppError;
use crate::state::AppState;

/// True when ComfyUI's `/system_stats` endpoint responds with HTTP 2xx,
/// optionally attaching a Bearer token.
pub async fn comfyui_health_ok_with_auth(
    http_client: &reqwest::Client,
    health_url: &str,
    auth_token: Option<&str>,
) -> bool {
    let req = super::gpu_manager::apply_bearer_auth(
        http_client.get(health_url).timeout(Duration::from_secs(5)),
        auth_token,
    );
    match req.send().await {
        Ok(resp) => resp.status().is_success(),
        Err(_) => false,
    }
}

/// True when ComfyUI's `/system_stats` endpoint responds with HTTP 2xx.
pub async fn comfyui_health_ok(http_client: &reqwest::Client, health_url: &str) -> bool {
    comfyui_health_ok_with_auth(http_client, health_url, None).await
}

/// Parse a Windows `netstat -ano` line and return the PID when it is a TCP socket, the local port matches exactly, and it is in a listening state (foreign port is 0 or *).
#[cfg(all(target_os = "windows", test))]
pub(crate) fn parse_netstat_listening_pid(line: &str, port: u16) -> Option<u32> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    if !parts[0].eq_ignore_ascii_case("TCP") {
        return None;
    }
    let local_addr = parts[1];
    let port_str = local_addr.rsplit(':').next()?;
    if port_str.parse::<u16>().ok()? != port {
        return None;
    }
    // Verify it is a listening socket by checking that the foreign port is 0 or *
    let foreign_addr = parts[2];
    let foreign_port = foreign_addr.rsplit(':').next()?;
    if foreign_port != "0" && foreign_port != "*" {
        return None;
    }
    parts.last()?.parse().ok()
}

/// `std::process::Command` that does not flash a console window on Windows.
///
/// On Linux, also strips AppImage env leakage — see [`tokio_command_no_window`].
pub(crate) fn std_command_no_window(program: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(super::git::resolve_program(program.as_ref()));
    super::git::apply_child_env(&mut cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    #[cfg(target_os = "linux")]
    strip_appimage_env_std(&mut cmd);
    cmd
}

/// `tokio::process::Command` that does not flash a console window on Windows.
///
/// On Linux, when running inside an AppImage, also strips the AppImage's
/// bundled `LD_LIBRARY_PATH`/`LD_PRELOAD` (and the AppImage-internal `PATH`
/// entries) so spawned tools like `git`, `pip`, and `uv` link against the
/// system's native libraries instead of the bundle's — a mismatch otherwise
/// breaks `git clone` (`git-remote-https` fails to resolve `libssl`/`libcurl`
/// symbols) for every custom-node install.
pub(crate) fn tokio_command_no_window(
    program: impl AsRef<std::ffi::OsStr>,
) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(super::git::resolve_program(program.as_ref()));
    super::git::apply_child_env(cmd.as_std_mut());
    #[cfg(windows)]
    {
        // `tokio::process::Command` exposes `creation_flags` inherently, so the
        // `CommandExt` import is unused on Windows — kept to mirror the std twin.
        #[allow(unused_imports)]
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    #[cfg(target_os = "linux")]
    strip_appimage_env(&mut cmd);
    cmd
}

#[cfg(any(target_os = "linux", test))]
const APPIMAGE_STRIP_ENV_VARS: &[&str] = &[
    "LD_LIBRARY_PATH",
    "LD_PRELOAD",
    "PYTHONHOME",
    "PYTHONPATH",
    "PYTHONDONTWRITEBYTECODE",
    "GDK_BACKEND",
    "GST_PLUGIN_SYSTEM_PATH_1_0",
    "GST_PLUGIN_PATH_1_0",
    "GST_PLUGIN_SCANNER_1_0",
    "GST_PTP_HELPER_1_0",
    "GST_REGISTRY_REUSE_PLUGIN_SCANNER",
    "GST_REGISTRY_1_0",
];

/// Remove AppImage-bundled library/env leakage from a child process's
/// environment. See [`tokio_command_no_window`] for why this matters.
#[cfg(target_os = "linux")]
pub(crate) fn strip_appimage_env(cmd: &mut tokio::process::Command) {
    let Some(filtered_path) = appimage_env_overrides() else {
        return;
    };
    for var in APPIMAGE_STRIP_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd.env("PATH", filtered_path);
}

/// [`strip_appimage_env`] twin for `std::process::Command` — used by blocking
/// spawns like `nvidia-smi`/`rocm-smi` probes.
#[cfg(target_os = "linux")]
fn strip_appimage_env_std(cmd: &mut std::process::Command) {
    let Some(filtered_path) = appimage_env_overrides() else {
        return;
    };
    for var in APPIMAGE_STRIP_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd.env("PATH", filtered_path);
}

/// `None` when not running under an AppImage; otherwise the current `PATH`
/// with AppImage-internal mount entries filtered out.
#[cfg(target_os = "linux")]
fn appimage_env_overrides() -> Option<String> {
    if std::env::var("APPIMAGE").is_err() {
        return None;
    }
    let path = std::env::var("PATH").unwrap_or_default();
    Some(
        path.split(':')
            .filter(|p| !p.contains("/tmp/.mount_"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

/// True when the venv's installed torch build reports a usable GPU accelerator
/// (CUDA, ROCm/HIP — which aliases to `torch.cuda`, Intel XPU, or Apple MPS).
/// Checked fresh at every launch via a quick python probe rather than trusting
/// setup-time GPU detection, since the two can drift (GPU removed/disabled,
/// torch reinstalled manually, etc). ComfyUI's own `get_torch_device()` assumes
/// CUDA is available unless launched with `--cpu`, and crashes with
/// `AssertionError: Torch not compiled with CUDA enabled` instead of falling
/// back gracefully — so MooshieUI must pass `--cpu` explicitly when torch has
/// no accelerator support.
///
/// Async (tokio process): the start paths await this while holding
/// `comfyui_lifecycle`, and a cold `import torch` takes seconds.
async fn torch_has_accelerator(python_path: &str) -> bool {
    let output = tokio_command_no_window(python_path)
        .args([
            "-c",
            "import torch,sys\n\
             a = torch.cuda.is_available()\n\
             a = a or (hasattr(torch, 'xpu') and torch.xpu.is_available())\n\
             a = a or (hasattr(torch.backends, 'mps') and torch.backends.mps.is_available())\n\
             sys.exit(0 if a else 1)",
        ])
        .output()
        .await;
    matches!(output, Ok(o) if o.status.success())
}

/// Detect whether the system has a Blackwell (compute capability 12.x) NVIDIA GPU.
/// Returns `true` if any installed GPU has compute capability >= 12.0.
async fn has_blackwell_gpu() -> bool {
    let output = tokio_command_no_window("nvidia-smi")
        .args(["--query-gpu=compute_cap", "--format=csv,noheader,nounits"])
        .output()
        .await;

    match output {
        Ok(o) if o.status.success() => {
            let stdout = String::from_utf8_lossy(&o.stdout);
            for line in stdout.lines() {
                let trimmed = line.trim();
                if let Some((major_str, _)) = trimmed.split_once('.') {
                    if let Ok(major) = major_str.parse::<u32>() {
                        if major >= 12 {
                            log::info!("Detected Blackwell GPU (compute capability {})", trimmed);
                            return true;
                        }
                    }
                }
            }
            false
        }
        _ => false,
    }
}

/// VRAM a pinned diffusion model has to leave free for activations, the text
/// encoder and the VAE decode before pinning it does more harm than good.
/// Activations scale with the output size, not the card, so this is an absolute
/// amount: about what a 124-frame 1344x768 video pass needs on top of the model,
/// and roughly what an image model's resident text encoder plus a 1-2 MP pass
/// need.
const HIGHVRAM_MIN_HEADROOM_BYTES: u64 = 6 * 1024 * 1024 * 1024;

/// How many directory levels deep to look for a diffusion model. Enough for
/// a `diffusion_models/<vendor>/<file>` layout without walking a whole drive.
const MODEL_SCAN_DEPTH: u32 = 3;

/// Largest total VRAM across installed NVIDIA GPUs, in bytes. `None` when
/// nvidia-smi is absent or unreadable (AMD, Apple, headless CI).
async fn detect_max_vram_bytes() -> Option<u64> {
    let output = tokio_command_no_window("nvidia-smi")
        .args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"])
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let max_mib = stdout
        .lines()
        .filter_map(|line| line.trim().parse::<u64>().ok())
        .max()?;
    if max_mib == 0 {
        None
    } else {
        Some(max_mib * 1024 * 1024)
    }
}

/// Walk `dir` up to `depth` levels, keeping the largest model weight file found.
fn scan_model_weights(
    dir: &std::path::Path,
    depth: u32,
    best_bytes: &mut u64,
    best_name: &mut String,
) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            scan_model_weights(&entry.path(), depth - 1, best_bytes, best_name);
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if !lower.ends_with(".safetensors")
            && !lower.ends_with(".sft")
            && !lower.ends_with(".gguf")
            && !lower.ends_with(".ckpt")
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.len() > *best_bytes {
            *best_bytes = meta.len();
            *best_name = name;
        }
    }
}

/// Filename and size of the largest diffusion model or checkpoint installed,
/// across the primary ComfyUI models directory and every configured extra model
/// path. Any family counts: `--highvram` pins whichever one is loaded.
fn largest_diffusion_model(config: &AppConfig) -> Option<(String, u64)> {
    let mut best_bytes = 0u64;
    let mut best_name = String::new();

    if !config.comfyui_path.is_empty() {
        let models = std::path::Path::new(&config.comfyui_path).join("models");
        // `unet` is ComfyUI's legacy name for `diffusion_models`.
        for subdir in ["diffusion_models", "unet", "checkpoints"] {
            scan_model_weights(
                &models.join(subdir),
                MODEL_SCAN_DEPTH,
                &mut best_bytes,
                &mut best_name,
            );
        }
    }

    if let Some(ref extra) = config.extra_model_paths {
        let subdirs = crate::commands::api::category_subdirs("diffusion_models")
            .iter()
            .chain(crate::commands::api::category_subdirs("checkpoints"));
        for dir in extra.lines().map(str::trim).filter(|d| !d.is_empty()) {
            let base = crate::commands::api::resolve_extra_model_root(std::path::Path::new(dir));
            for subdir in subdirs.clone() {
                scan_model_weights(
                    &base.join(subdir),
                    MODEL_SCAN_DEPTH,
                    &mut best_bytes,
                    &mut best_name,
                );
            }
            // Flat directory: weights sit directly in the root, no category subdir.
            scan_model_weights(&base, 1, &mut best_bytes, &mut best_name);
        }
    }

    if best_bytes == 0 {
        None
    } else {
        Some((best_name, best_bytes))
    }
}

/// An installed model too large for `--highvram` to be survivable on this card.
struct HighVramConflict {
    model: String,
    model_bytes: u64,
    vram_bytes: u64,
}

/// Whether `--highvram` would starve a generation of activation headroom.
///
/// `--highvram` force-loads a model instead of staging it dynamically, so a
/// model that nearly fills the card leaves nothing for activations and every
/// sampler step spills over PCIe. On Windows the driver quietly falls back to
/// system RAM instead of failing, so this shows up as a generation stuck on its
/// first step with the GPU at 100%, not as an out-of-memory error. First seen
/// with MiniMax H3 video (issue 824), then with image models on a 16 GB card
/// (issue 883). Measured on a 12 GB RTX 5070 with the 12.5 GB NVFP4
/// DiT: 176 s/it under `--highvram` against 4.2 s/it with dynamic loading, and
/// no out-of-memory error to explain the difference. A 24 GB RTX 4090 with the
/// 20 GB int8 DiT (4 GB left over) showed the same: no first step after three
/// minutes, or a video decode still running after twelve.
///
/// `None` whenever VRAM cannot be read or no model is installed — this only
/// ever drops the flag on evidence, never on a guess.
fn highvram_conflict(
    vram_bytes: Option<u64>,
    largest_dit: Option<(String, u64)>,
) -> Option<HighVramConflict> {
    let vram_bytes = vram_bytes?;
    let (model, model_bytes) = largest_dit?;
    if vram_bytes.saturating_sub(model_bytes) < HIGHVRAM_MIN_HEADROOM_BYTES {
        Some(HighVramConflict {
            model,
            model_bytes,
            vram_bytes,
        })
    } else {
        None
    }
}

/// Add `--highvram`, unless an installed model leaves too little VRAM beside it.
/// Self-heal in the same shape as the attention-backend fallback below: drop the
/// flag and log why, rather than letting a config setting silently cost an hour
/// per clip.
///
/// nvidia-smi runs as a tokio process and the model-folder walk on the
/// blocking pool, since the start paths hold `comfyui_lifecycle` meanwhile.
async fn apply_highvram_flag(cmd: &mut tokio::process::Command, config: &AppConfig) {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let vram_bytes = detect_max_vram_bytes().await;
    let largest_model = match vram_bytes {
        Some(_) => {
            let config = config.clone();
            tokio::task::spawn_blocking(move || largest_diffusion_model(&config))
                .await
                .ok()
                .flatten()
        }
        None => None,
    };
    match highvram_conflict(vram_bytes, largest_model) {
        Some(conflict) => {
            log::warn!(
                "vram_mode='high' but the installed model '{}' ({:.1} GB) fills {:.0}% of \
                 this GPU's {:.1} GB of VRAM; --highvram would pin it resident with no room \
                 for activations (measured ~40x slower per step, with no out-of-memory error). \
                 Launching ComfyUI without --highvram; VRAM Mode Normal avoids this message.",
                conflict.model,
                conflict.model_bytes as f64 / GB,
                100.0 * conflict.model_bytes as f64 / conflict.vram_bytes as f64,
                conflict.vram_bytes as f64 / GB,
            );
        }
        None => {
            cmd.arg("--highvram");
        }
    }
}

/// The ComfyUI launch flag an `attention_backend` config value asks for, and the
/// venv package that has to be present for it to work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AttentionBackend {
    flag: &'static str,
    package: &'static str,
}

/// Map an `attention_backend` config value to the flag it asks for, or `None` for
/// PyTorch SDPA (the default, which takes no flag). An unrecognized value falls
/// through to `None` rather than being passed to ComfyUI verbatim.
fn attention_backend_flag(backend: &str) -> Option<AttentionBackend> {
    match backend {
        "comfy_kitchen" => Some(AttentionBackend {
            flag: "--use-ck-attention",
            package: "comfy-kitchen",
        }),
        "sage_v1" | "sage_v2" => Some(AttentionBackend {
            flag: "--use-sage-attention",
            package: "sageattention",
        }),
        "flash_v1" | "flash_v2" => Some(AttentionBackend {
            flag: "--use-flash-attention",
            package: "flash-attn",
        }),
        // "default" → PyTorch SDPA, no flag needed
        _ => None,
    }
}

/// Returns true when `extra_args` already specifies one of ComfyUI's mutually
/// exclusive attention flags, so we don't emit a conflicting second one.
fn has_explicit_attention_arg(extra_args: &[String]) -> bool {
    extra_args.iter().any(|arg| {
        let flag = arg.split('=').next().unwrap_or(arg);
        matches!(
            flag,
            "--use-split-cross-attention"
                | "--use-quad-cross-attention"
                | "--use-pytorch-cross-attention"
                | "--use-sage-attention"
                | "--use-flash-attention"
                | "--use-ck-attention"
        )
    })
}

/// Add the attention-backend flag (ComfyUI treats these as mutually exclusive).
/// Self-heal in the same shape as `apply_highvram_flag` above: only pass the flag
/// if the backing package/kernel is actually available, else fall back to default SDPA
/// so a stale or broken config can't crash ComfyUI at startup.
///
/// Shared by the single-process and per-worker spawn paths. The worker path used to
/// omit this entirely, so multi-GPU users rendered at SDPA speed while the settings
/// UI reported sage or flash was on.
async fn apply_attention_flag(
    cmd: &mut tokio::process::Command,
    config: &AppConfig,
    python_path: &std::path::Path,
) {
    if cfg!(target_os = "macos") {
        if config.attention_backend != "default" {
            log::warn!(
                "Using default attention on macOS; Sage/Flash/Comfy Kitchen require CUDA/ROCm."
            );
        }
        return;
    }
    let Some(backend) = attention_backend_flag(config.attention_backend.as_str()) else {
        return;
    };
    if has_explicit_attention_arg(&config.extra_args) {
        log::warn!(
            "attention_backend='{}' ignored because extra_args already sets an attention flag.",
            config.attention_backend
        );
        return;
    }
    if config.attention_backend == "comfy_kitchen" {
        if crate::attention::comfy_kitchen_int8_attention_available(python_path).await {
            cmd.arg(backend.flag);
        } else {
            log::warn!(
                "attention_backend='comfy_kitchen' but comfy_kitchen.int8_attention_is_available() \
                 returned false; launching ComfyUI without --use-ck-attention (default SDPA)."
            );
        }
        return;
    }
    if attention_package_present(&config.venv_path, &config.attention_backend) {
        cmd.arg(backend.flag);
    } else {
        log::warn!(
            "attention_backend='{}' but {} is not installed in the venv; launching ComfyUI \
             without {} (default SDPA).",
            config.attention_backend,
            backend.package,
            backend.flag
        );
    }
}

/// Whether `--enable-triton-backend` should be passed to ComfyUI for comfy-kitchen.
fn should_enable_comfy_kitchen_triton(config: &AppConfig, force_cpu: bool, is_macos: bool) -> bool {
    if !config.comfy_kitchen_triton || force_cpu || is_macos {
        return false;
    }
    !config.extra_args.iter().any(|arg| {
        let flag = arg.split('=').next().unwrap_or(arg);
        matches!(
            flag,
            "--cpu" | "--enable-triton-backend" | "--disable-triton-backend"
        )
    })
}

/// Pass `--enable-triton-backend` when configured and compatible with the target runtime.
fn apply_comfy_kitchen_triton_flag(
    cmd: &mut tokio::process::Command,
    config: &AppConfig,
    force_cpu: bool,
) {
    if should_enable_comfy_kitchen_triton(config, force_cpu, cfg!(target_os = "macos")) {
        cmd.arg("--enable-triton-backend");
    }
}

fn has_extra_flag(extra_args: &[String], flag_name: &str) -> bool {
    extra_args.iter().any(|arg| {
        let flag = arg.split('=').next().unwrap_or(arg).trim();
        flag == flag_name
    })
}

/// Resolve the `--preview-method` value to pass to ComfyUI, or `None` when
/// `extra_args` already sets `--preview-method`.
pub(crate) fn resolved_preview_method(config: &AppConfig) -> Option<&'static str> {
    if has_extra_flag(&config.extra_args, "--preview-method") {
        return None;
    }
    let normalized = config.preview_method.trim().to_ascii_lowercase();
    Some(match normalized.as_str() {
        "latent2rgb" => "latent2rgb",
        "taesd" => "taesd",
        "none" => "none",
        _ => "auto",
    })
}

/// Append `--preview-method <method>` unless `extra_args` already specifies it.
pub(crate) fn apply_preview_method_flag(cmd: &mut tokio::process::Command, config: &AppConfig) {
    if let Some(method) = resolved_preview_method(config) {
        cmd.arg("--preview-method").arg(method);
    }
}

/// Resolve the `--reserve-vram` GB argument when enabled on GPU runs, or `None`
/// when disabled, forcing CPU, or already overridden in `extra_args`.
pub(crate) fn resolved_reserve_vram_arg(config: &AppConfig, force_cpu: bool) -> Option<String> {
    if force_cpu
        || has_extra_flag(&config.extra_args, "--cpu")
        || has_extra_flag(&config.extra_args, "--reserve-vram")
    {
        return None;
    }
    if !config.reserve_vram_gb.is_finite() || config.reserve_vram_gb <= 0.0 {
        return None;
    }
    let clamped = config.reserve_vram_gb.clamp(0.0, 64.0);
    let rounded = (clamped * 100.0).round() / 100.0;
    if rounded <= 0.0 {
        return None;
    }
    Some(format!("{rounded}"))
}

/// Append `--reserve-vram <gb>` when VRAM reservation is active and compatible.
pub(crate) fn apply_reserve_vram_flag(
    cmd: &mut tokio::process::Command,
    config: &AppConfig,
    force_cpu: bool,
) {
    if let Some(gb) = resolved_reserve_vram_arg(config, force_cpu) {
        cmd.arg("--reserve-vram").arg(gb);
    }
}

/// Returns true if the directory has at least one known model-category subdirectory.
/// If false, the directory is flat and needs per-category classification instead.
fn is_structured_model_dir(path: &std::path::Path) -> bool {
    const KNOWN_SUBDIRS: &[&str] = &[
        "checkpoints",
        "Stable-diffusion",
        "Stable-Diffusion",
        "StableDiffusion", // StabilityMatrix
        "loras",
        "lora",
        "Lora",
        "LoRA",
        "LoRAs",
        "LORA",
        "Loras",
        "LyCORIS",
        "lycoris",
        "vae",
        "VAE",
        "upscale_models",
        "latent_upscale_models",
        "ESRGAN",
        "embeddings",
        "controlnet",
        "ControlNet", // StabilityMatrix
        "clip",
        "unet",
        "diffusion_models",
        "DiffusionModels", // StabilityMatrix
        "text_encoders",
        "TextEncoders", // StabilityMatrix
        "audio_encoders",
        "AudioEncoders",
    ];
    KNOWN_SUBDIRS.iter().any(|sub| path.join(sub).is_dir())
}

/// Infer the ComfyUI model category for a flat directory (no known subdirs)
/// by inspecting the directory name. Defaults to "loras" since that is the
/// most common fringe case (users pointing at a standalone LoRA collection).
fn classify_flat_model_dir(path: &std::path::Path) -> &'static str {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();

    if name.contains("lora") || name.contains("lycoris") {
        "loras"
    } else if name.contains("checkpoint")
        || name.contains("ckpt")
        || name.contains("stable-diffusion")
        || name.contains("stablediffusion")
    {
        "checkpoints"
    } else if name.contains("vae") {
        "vae"
    } else if name.contains("latent_upscale") || name.contains("latentupscale") {
        "latent_upscale_models"
    } else if name.contains("upscale") || name.contains("esrgan") {
        "upscale_models"
    } else if name.contains("controlnet") || name.contains("control_net") {
        "controlnet"
    } else if name.contains("embed") || name.contains("textual") {
        "embeddings"
    } else if name.contains("clip") {
        "clip"
    } else if name.contains("unet") || name.contains("diffusion") {
        "diffusion_models"
    } else if name.contains("model_patch") || name.contains("modelpatch") {
        "model_patches"
    } else if name.contains("optical_flow") || name.contains("opticalflow") {
        "optical_flow"
    } else if name.contains("audio_encoder") || name.contains("audioencoder") {
        "audio_encoders"
    } else {
        // Unknown flat directory — default to loras (most common fringe case)
        "loras"
    }
}

/// Build the YAML for ComfyUI's `--extra-model-paths-config` flag from the
/// configured shared model directories (newline-separated). Returns the YAML
/// and the number of directories, or `None` when no directory is configured.
///
/// Two modes per directory:
/// 1. **Structured** — directory has recognizable model subdirectories
///    (e.g. loras/, checkpoints/).  Each category scans named subdirs only.
/// 2. **Flat** — directory contains .safetensors/.ckpt files directly with
///    no recognizable subdirectories.  We infer the category from the
///    directory name and add "." ONLY for that category, preventing cross-
///    contamination that the old blanket "." caused (fixed in v0.3.4).
fn build_extra_model_paths_yaml(model_dirs_str: &str) -> Option<(String, usize)> {
    let dirs: Vec<&str> = model_dirs_str
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if dirs.is_empty() {
        return None;
    }
    let mut yaml_content = String::new();
    for (i, dir) in dirs.iter().enumerate() {
        let dir_path = crate::commands::api::resolve_extra_model_root(std::path::Path::new(dir));
        // Escape YAML values: quote paths that contain spaces, colons,
        // backslashes, or other special characters.
        let quoted_dir = format!(
            "\"{}\"",
            dir_path
                .to_string_lossy()
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
        );

        // Check if this directory looks structured (has known model subdirs)
        let is_structured = is_structured_model_dir(&dir_path);

        if is_structured {
            // Structured directory: scan named subdirectories per category
            yaml_content.push_str(&format!(
                concat!(
                    "mooshieui_{idx}:\n",
                    "  base_path: {dir}\n",
                    "  checkpoints: |\n",
                    "    checkpoints\n",
                    "    Stable-diffusion\n",
                    "    Stable-Diffusion\n",
                    "    StableDiffusion\n",
                    "    models/Stable-diffusion\n",
                    "    Models/Stable-Diffusion\n",
                    "    Models/StableDiffusion\n",
                    "    dlbackend/comfyui/models/checkpoints\n",
                    "  vae: |\n",
                    "    vae\n",
                    "    VAE\n",
                    "    models/VAE\n",
                    "    Models/VAE\n",
                    "    dlbackend/comfyui/models/vae\n",
                    "  loras: |\n",
                    "    loras\n",
                    "    lora\n",
                    "    Lora\n",
                    "    LoRA\n",
                    "    LoRAs\n",
                    "    LORA\n",
                    "    Loras\n",
                    "    LyCORIS\n",
                    "    lycoris\n",
                    "    models/Lora\n",
                    "    models/loras\n",
                    "    models/LyCORIS\n",
                    "    Models/Lora\n",
                    "    Models/loras\n",
                    "    Models/LyCORIS\n",
                    "    dlbackend/comfyui/models/loras\n",
                    "  upscale_models: |\n",
                    "    upscale_models\n",
                    "    ESRGAN\n",
                    "    models/ESRGAN\n",
                    "    models/RealESRGAN\n",
                    "    Models/ESRGAN\n",
                    "    Models/RealESRGAN\n",
                    "    dlbackend/comfyui/models/upscale_models\n",
                    "  embeddings: |\n",
                    "    embeddings\n",
                    "    models/TextualInversion\n",
                    "    Models/TextualInversion\n",
                    "    dlbackend/comfyui/models/embeddings\n",
                    "  controlnet: |\n",
                    "    controlnet\n",
                    "    ControlNet\n",
                    "    models/ControlNet\n",
                    "    Models/ControlNet\n",
                    "    dlbackend/comfyui/models/controlnet\n",
                    "  clip: |\n",
                    "    clip\n",
                    "    models/clip\n",
                    "    Models/clip\n",
                    "    dlbackend/comfyui/models/clip\n",
                    "  unet: |\n",
                    "    unet\n",
                    "    models/unet\n",
                    "    Models/unet\n",
                    "    dlbackend/comfyui/models/unet\n",
                    "  diffusion_models: |\n",
                    "    diffusion_models\n",
                    "    DiffusionModels\n",
                    "    models/diffusion_models\n",
                    "    models/DiffusionModels\n",
                    "    Models/diffusion_models\n",
                    "    Models/DiffusionModels\n",
                    "    dlbackend/comfyui/models/diffusion_models\n",
                    "  text_encoders: |\n",
                    "    text_encoders\n",
                    "    TextEncoders\n",
                    "    models/text_encoders\n",
                    "    models/TextEncoders\n",
                    "    Models/text_encoders\n",
                    "    Models/TextEncoders\n",
                    "    dlbackend/comfyui/models/text_encoders\n",
                    // Anima ControlNet-LLLite weights load through core's
                    // ModelPatchLoader, which reads this folder (not controlnet).
                    "  model_patches: |\n",
                    "    model_patches\n",
                    "    ModelPatches\n",
                    "    models/model_patches\n",
                    "    Models/model_patches\n",
                    "    dlbackend/comfyui/models/model_patches\n",
                    "  optical_flow: |\n",
                    "    optical_flow\n",
                    "    OpticalFlow\n",
                    "    models/optical_flow\n",
                    "    Models/optical_flow\n",
                    "    dlbackend/comfyui/models/optical_flow\n",
                    "  latent_upscale_models: |\n",
                    "    latent_upscale_models\n",
                    "    LatentUpscaleModels\n",
                    "    models/latent_upscale_models\n",
                    "    Models/latent_upscale_models\n",
                    "    dlbackend/comfyui/models/latent_upscale_models\n",
                    "  audio_encoders: |\n",
                    "    audio_encoders\n",
                    "    AudioEncoders\n",
                    "    models/audio_encoders\n",
                    "    Models/audio_encoders\n",
                    "    dlbackend/comfyui/models/audio_encoders\n",
                ),
                idx = i + 1,
                dir = quoted_dir
            ));
        } else {
            // Flat directory: infer category from directory name and only
            // expose "." for that single category to avoid cross-contamination.
            let category = classify_flat_model_dir(&dir_path);
            log::info!(
                "Flat model directory {:?} classified as {:?}",
                dir,
                category
            );
            yaml_content.push_str(&format!(
                "mooshieui_{idx}:\n  base_path: {dir}\n  {cat}: \".\"\n",
                idx = i + 1,
                dir = quoted_dir,
                cat = category,
            ));
        }
    }
    Some((yaml_content, dirs.len()))
}

/// Per-user directory for files MooshieUI generates for the ComfyUI processes
/// it spawns (currently the extra-model-paths YAML).
///
/// This deliberately lives under the app data dir and not the shared system
/// temp dir: a fixed `/tmp` name can be pre-created by another local user, and
/// ComfyUI loads `custom_nodes:` entries from that YAML (code execution).
fn comfyui_runtime_dir() -> Option<std::path::PathBuf> {
    crate::config::app_data_dir().map(|d| d.join("comfyui-runtime"))
}

/// File name of the extra-model-paths YAML for one spawn. Each GPU worker gets
/// its own file so concurrently starting workers never rewrite a config that
/// another ComfyUI process is still reading.
fn extra_model_paths_yaml_name(worker_id: Option<u32>) -> String {
    match worker_id {
        None => "extra_model_paths.yaml".to_string(),
        Some(id) => format!("extra_model_paths-worker{id}.yaml"),
    }
}

/// Regenerate the extra-model-paths YAML for one spawn from the current
/// settings and return its path, or `None` when no shared model directory is
/// configured (or the file could not be written). Every spawn path (single
/// process and each GPU worker) calls this, so a stale file from an earlier
/// launch is never reused: it is overwritten, or removed when nothing is set.
fn write_extra_model_paths_config(
    config: &AppConfig,
    worker_id: Option<u32>,
) -> Option<std::path::PathBuf> {
    let Some(dir) = comfyui_runtime_dir() else {
        if config
            .extra_model_paths
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            log::warn!("No app data directory; skipping extra model paths");
        }
        return None;
    };
    write_extra_model_paths_config_in(&dir, config.extra_model_paths.as_deref(), worker_id)
}

fn write_extra_model_paths_config_in(
    dir: &std::path::Path,
    model_dirs: Option<&str>,
    worker_id: Option<u32>,
) -> Option<std::path::PathBuf> {
    let yaml_path = dir.join(extra_model_paths_yaml_name(worker_id));
    let Some((yaml_content, count)) = model_dirs.and_then(build_extra_model_paths_yaml) else {
        // Nothing configured: drop any file left by an earlier launch.
        let _ = std::fs::remove_file(&yaml_path);
        return None;
    };
    if let Err(e) =
        std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&yaml_path, &yaml_content))
    {
        log::warn!("Failed to write {}: {}", yaml_path.display(), e);
        let _ = std::fs::remove_file(&yaml_path);
        return None;
    }
    log::info!("Using {} extra model path(s)", count);
    Some(yaml_path)
}

/// Where a spawned ComfyUI process writes its stderr: `None` for the
/// single-process instance, `Some(id)` for a GPU worker. Lives under the
/// per-user app data dir (not a fixed, shared temp path).
pub fn comfyui_stderr_log_path(worker_id: Option<u32>) -> Option<std::path::PathBuf> {
    crate::config::app_data_dir().map(|d| d.join("logs").join(stderr_log_name(worker_id)))
}

fn stderr_log_name(worker_id: Option<u32>) -> String {
    match worker_id {
        None => "comfyui-desktop-stderr.log".to_string(),
        Some(id) => format!("comfyui-desktop-worker{id}-stderr.log"),
    }
}

/// Create (truncate) the stderr log file for a spawn. `None` if the app data
/// dir is unknown or the file cannot be created; stderr is then discarded.
fn create_stderr_log(worker_id: Option<u32>) -> Option<(std::path::PathBuf, std::fs::File)> {
    let path = comfyui_stderr_log_path(worker_id)?;
    if let Some(parent) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            log::warn!("Could not create log dir {}: {}", parent.display(), e);
            return None;
        }
    }
    match std::fs::File::create(&path) {
        Ok(f) => Some((path, f)),
        Err(e) => {
            log::warn!("Could not create {}: {}", path.display(), e);
            None
        }
    }
}

/// Relocate Anima ControlNet-LLLite weights from `models/controlnet/` to
/// `models/model_patches/`.
///
/// Releases up to v1.9.0 downloaded these into `models/controlnet/` because the
/// third-party `AnimaLLLiteApply` took a `lllite_name` from that folder. Core
/// ComfyUI now owns that class name and loads the weights through
/// `ModelPatchLoader`, which only lists `models/model_patches/` (#522). Existing
/// installs would otherwise show an empty model dropdown after upgrading.
///
/// Best-effort and non-fatal: a file already present at the destination is left
/// alone (not deleted), and any IO failure is logged and skipped.
fn migrate_anima_lllite_weights(comfyui_path: &str) {
    let models = std::path::Path::new(comfyui_path).join("models");
    let src_dir = models.join("controlnet");
    let dest_dir = models.join("model_patches");

    let entries = match std::fs::read_dir(&src_dir) {
        Ok(entries) => entries,
        // No controlnet dir yet (fresh install) — nothing to migrate.
        Err(_) => return,
    };

    let mut moved = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.to_lowercase().starts_with("anima-lllite-") {
            continue;
        }
        if !entry.path().is_file() {
            continue;
        }
        let dest = dest_dir.join(&name);
        if dest.exists() {
            log::debug!("Anima LLLite weight {} already migrated, skipping", name);
            continue;
        }
        if let Err(e) = std::fs::create_dir_all(&dest_dir) {
            log::warn!("Failed to create {:?}: {}", dest_dir, e);
            return;
        }
        match std::fs::rename(entry.path(), &dest) {
            Ok(()) => moved += 1,
            Err(e) => log::warn!("Failed to move Anima LLLite weight {}: {}", name, e),
        }
    }

    if moved > 0 {
        log::info!(
            "Migrated {} Anima LLLite weight(s) from models/controlnet to models/model_patches",
            moved
        );
    }
}

/// Outcome of waiting for a ComfyUI instance to respond on `/system_stats`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitReadyOutcome {
    Ready,
    Superseded,
}

/// Possible outcomes of starting the ComfyUI process.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StartResult {
    /// Server was already running (external instance).
    AlreadyRunning,
    /// Process was spawned; the caller should poll for readiness.
    Spawned,
    /// Server mode is Remote — nothing to do.
    Skipped,
}

/// A non-empty `gpu_workers` config means the user opted into explicit worker
/// launching, even if only one worker is enabled.
pub fn uses_configured_gpu_workers(config: &AppConfig) -> bool {
    !config.gpu_workers.is_empty()
}

/// Update runtime routing and the config that will be persisted as one operation.
fn apply_managed_endpoint(
    manager: &super::gpu_manager::GpuManager,
    config: &mut AppConfig,
    worker_id: Option<u32>,
    port: u16,
) -> bool {
    let url = format!("http://127.0.0.1:{port}");
    let mut changed = false;
    let update_primary = if let Some(id) = worker_id {
        if let Some(worker) = manager.worker(id) {
            if worker.is_remote() {
                return false;
            }
            worker.set_endpoint(port, url.clone());
        }
        let primary = config
            .gpu_workers
            .iter()
            .position(|worker| worker.enabled && !worker.is_remote());
        if let Some(worker) = config.gpu_workers.get_mut(id as usize) {
            if !worker.is_remote() {
                changed = worker.port != Some(port);
                worker.port = Some(port);
            }
        }
        primary == Some(id as usize)
    } else {
        if let Some(worker) = manager.first_worker() {
            if !worker.is_remote() {
                worker.set_endpoint(port, url.clone());
            }
        }
        true
    };
    if update_primary {
        changed |= config.server_port != port || config.server_url != url;
        config.server_port = port;
        config.server_url = url;
    }
    changed
}

/// Keep every request path in sync with the port selected for the managed server.
async fn set_managed_endpoint(state: &AppState, worker_id: Option<u32>, port: u16) {
    let updated = {
        let mut config = state.config.write().await;
        apply_managed_endpoint(&state.gpu_manager, &mut config, worker_id, port)
            .then(|| config.clone())
    };
    if let Some(config) = updated {
        if let Err(err) = crate::config::save_config(&config) {
            log::warn!("Could not save managed ComfyUI endpoint: {err}");
        }
    }
}

async fn stop_owned_process(
    process: &tokio::sync::Mutex<Option<tokio::process::Child>>,
    config: &AppConfig,
    worker_id: Option<u32>,
) -> Result<(), AppError> {
    let mut handle = process.lock().await;
    let owned = handle
        .as_ref()
        .and_then(|child| child.id())
        .and_then(|pid| ManagedProcess::from_child(pid).ok())
        .or_else(|| {
            (config.server_mode == ServerMode::AutoLaunch)
                .then(|| ManagedProcess::load(config, worker_id))
                .flatten()
        });
    if let Some(owned) = owned {
        tokio::task::spawn_blocking(move || owned.stop())
            .await
            .map_err(|err| AppError::Other(format!("Managed shutdown failed: {err}")))??;
    }
    if let Some(child) = handle.as_mut() {
        // The child handle itself is proof of ownership, even if metadata could
        // not be read. Never fall back to finding a process by its port.
        if child.try_wait()?.is_none() {
            child.kill().await?;
        }
        tokio::time::timeout(Duration::from_secs(5), child.wait())
            .await
            .map_err(|_| {
                AppError::Other("Managed ComfyUI did not stop within 5 seconds".into())
            })??;
    }
    *handle = None;
    Ok(())
}

fn stop_owned_process_blocking(
    process: &tokio::sync::Mutex<Option<tokio::process::Child>>,
    config: &AppConfig,
    worker_id: Option<u32>,
) {
    let Ok(mut handle) = process.try_lock() else {
        log::info!("ComfyUI stop already in progress during exit");
        return;
    };
    let owned = handle
        .as_ref()
        .and_then(|child| child.id())
        .and_then(|pid| ManagedProcess::from_child(pid).ok())
        .or_else(|| {
            (config.server_mode == ServerMode::AutoLaunch)
                .then(|| ManagedProcess::load(config, worker_id))
                .flatten()
        });
    if let Some(owned) = owned {
        if let Err(err) = owned.stop() {
            log::warn!("Managed shutdown failed: {err}");
        }
    }
    if let Some(child) = handle.as_mut() {
        let _ = child.start_kill();
    }
    *handle = None;
}

/// Why a leftover ComfyUI is stopped instead of reused. See [`is_orphaned_leftover`].
const ORPHAN_RESTART_LOG: &str = "Restarting a ComfyUI left running after MooshieUI \
     closed without stopping it (a crash or a forced kill). Keep-alive is off, and it \
     may still be busy with the previous session's job.";

/// A managed ComfyUI that outlived the MooshieUI that spawned it, without
/// keep-alive asking for that. It is still working through whatever it was
/// given (a stuck high-VRAM pass keeps the GPU at 100%), so reusing it queues
/// every new job behind that one and the generation sits on "Preparing".
/// A ComfyUI spawned by this session, or by another running instance, stays.
fn is_orphaned_leftover(owned: &ManagedProcess, config: &AppConfig) -> bool {
    !config.keep_alive && !owned.owner_alive()
}

async fn remember_spawn(
    config: &AppConfig,
    worker_id: Option<u32>,
    port: u16,
    child: &mut tokio::process::Child,
) -> Result<(), AppError> {
    let result = child
        .id()
        .ok_or_else(|| AppError::ProcessSpawnFailed("ComfyUI exited during launch".into()))
        .and_then(|pid| ManagedProcess::capture(config, pid, port))
        .and_then(|owned| owned.save(config, worker_id));
    if let Err(err) = result {
        // Do not leave an untracked keep-alive process behind on a failed launch.
        let _ = child.kill().await;
        let _ = child.wait().await;
        return Err(err);
    }
    // Without keep-alive, ComfyUI must not outlive MooshieUI, including after a
    // crash or a Task Manager kill that skips the shutdown hooks.
    #[cfg(windows)]
    if !config.keep_alive {
        if let Some(handle) = child.raw_handle() {
            super::kill_on_exit::assign(handle);
        }
    }
    Ok(())
}

/// Mark the legacy single-worker (the auto-created default worker when
/// `gpu_workers` is empty, or any local worker whose port matches the legacy
/// `server_port`) as `Idle` so `GpuManager::submit_prompt` can dispatch to
/// it. Safe to call multiple times.
pub async fn mark_legacy_worker_idle(state: &AppState) {
    use super::gpu_manager::WorkerStatus;
    let port = state.config.read().await.server_port;
    for worker in state.gpu_manager.workers_snapshot() {
        if worker.is_remote() || worker.port() != port {
            continue;
        }
        let mut status = worker.status.write().await;
        if matches!(*status, WorkerStatus::Stopped | WorkerStatus::Error) {
            *status = WorkerStatus::Idle;
        }
        state.gpu_manager.worker_available.notify_one();
    }
}

/// The venv site-packages directories to scan for an installed attention backend.
/// Windows has a single `Lib/site-packages`; Unix nests under `lib/pythonX.Y/`.
fn venv_site_packages(venv_path: &str) -> Vec<std::path::PathBuf> {
    let base = std::path::Path::new(venv_path);
    #[cfg(target_os = "windows")]
    {
        vec![base.join("Lib").join("site-packages")]
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut dirs = Vec::new();
        if let Ok(entries) = std::fs::read_dir(base.join("lib")) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with("python") {
                    dirs.push(entry.path().join("site-packages"));
                }
            }
        }
        dirs
    }
}

/// Cheap filesystem check that the package backing `attention_backend` is actually
/// present in the venv. Used to skip the ComfyUI launch flag when config points at a
/// backend whose package is missing (failed/rolled-back install, manual uninstall),
/// so ComfyUI falls back to default SDPA instead of crashing at startup. Also repairs
/// configs corrupted by an earlier install-failure that persisted a broken backend.
fn attention_package_present(venv_path: &str, backend: &str) -> bool {
    // Import-dir name to look for under site-packages.
    let needle = match backend {
        "sage_v1" | "sage_v2" => "sageattention",
        "flash_v1" | "flash_v2" => "flash_attn",
        _ => return true, // "default"/unknown: nothing to check
    };
    for site in venv_site_packages(venv_path) {
        if let Ok(entries) = std::fs::read_dir(&site) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                // Matches the package dir ("sageattention", "flash_attn") or its
                // dist-info ("flash_attn-2.5.8.dist-info").
                if name == needle || name.starts_with(&format!("{}-", needle)) {
                    return true;
                }
            }
        }
    }
    false
}

/// (env var, target directory) pairs for persisted GPU kernel/compiler
/// caches, given the shared cache base directory. MIOpen vars are no-ops
/// off ROCm, the inductor/Triton vars are harmless on platforms that don't
/// use them, and SYCL_CACHE_DIR/NEO_CACHE_DIR are the Intel XPU equivalents.
/// Callers skip entries the user has already set explicitly.
fn kernel_cache_targets(cache_base: &std::path::Path) -> [(&'static str, std::path::PathBuf); 6] {
    [
        ("TORCHINDUCTOR_CACHE_DIR", cache_base.join("torchinductor")),
        ("TRITON_CACHE_DIR", cache_base.join("triton")),
        ("MIOPEN_USER_DB_PATH", cache_base.join("miopen")),
        ("MIOPEN_CUSTOM_CACHE_DIR", cache_base.join("miopen")),
        ("SYCL_CACHE_DIR", cache_base.join("sycl")),
        ("NEO_CACHE_DIR", cache_base.join("neo")),
    ]
}

/// Spawn the ComfyUI process (or detect an already-running one).
async fn ensure_git_for_startup(state: &AppState, config: &AppConfig) {
    #[cfg(windows)]
    if let Some(base) = crate::config::app_data_dir() {
        if let Err(error) =
            super::git::ensure_available(&base, &state.http_client, config.network_proxy.as_deref())
                .await
        {
            // Core generation can still start offline. Setup and Update report
            // this as an error because they need Git to complete their work.
            log::warn!("Git is unavailable for custom-node installation: {error}");
        }
    }
    #[cfg(not(windows))]
    let _ = (state, config);
}

/// Returns immediately — does NOT wait for the server to become ready.
pub async fn start_comfyui_process(state: &AppState) -> Result<StartResult, AppError> {
    start_comfyui_process_with_generation(state)
        .await
        .map(|(result, _)| result)
}

/// Start ComfyUI and also return the `comfyui_generation` counter captured while
/// still holding `comfyui_lifecycle`, so readiness polling cannot miss an
/// immediate stop or restart.
pub async fn start_comfyui_process_with_generation(
    state: &AppState,
) -> Result<(StartResult, u64), AppError> {
    let _lifecycle = state.comfyui_lifecycle.lock().await;
    let mut config = state.config.read().await.clone();

    if config.server_mode != ServerMode::AutoLaunch {
        if let Some(worker) = state.gpu_manager.first_worker() {
            if !worker.is_remote() {
                worker.set_endpoint(config.server_port, config.server_url.clone());
            }
        }
        // External mode only connects. It must never install local nodes or
        // claim readiness without reaching and validating the selected server.
        let health_url = format!("{}/system_stats", config.server_url);
        if !comfyui_health_ok(&state.http_client, &health_url).await {
            return Err(AppError::ConnectionFailed(format!(
                "Cannot reach ComfyUI at {}",
                config.server_url
            )));
        }
        super::nodes::verify_required_mooshie_nodes(&state.http_client, &config.server_url)
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
        mark_legacy_worker_idle(state).await;
        let gen = state
            .comfyui_generation
            .load(std::sync::atomic::Ordering::SeqCst);
        return Ok((StartResult::Skipped, gen));
    }

    let has_local_worker = !uses_configured_gpu_workers(&config)
        || config
            .gpu_workers
            .iter()
            .any(|w| w.enabled && !w.is_remote());

    // Only managed local mode with at least one enabled local worker may modify
    // the local ComfyUI installation.
    if has_local_worker && !config.comfyui_path.is_empty() {
        let main_exists = std::path::Path::new(&config.comfyui_path)
            .join("main.py")
            .exists();
        if main_exists {
            ensure_git_for_startup(state, &config).await;
            // Must run before launch: ComfyUI caches its model file lists at startup.
            migrate_anima_lllite_weights(&config.comfyui_path);
            super::nodes::ensure_mooshie_nodes(&config.comfyui_path)
                .map_err(AppError::ProcessSpawnFailed)?;
            // Non-fatal: logs a warning on failure rather than blocking startup.
            super::nodes::ensure_mooshie_node_requirements(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
            super::nodes::ensure_required_controlnet_nodes(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
            super::nodes::ensure_required_style_transfer_nodes(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
            super::nodes::ensure_required_gguf_nodes(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
            super::nodes::ensure_required_architecture_nodes(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
        }
    }

    if uses_configured_gpu_workers(&config) {
        let retired = state.gpu_manager.sync_from_config(&config).await;
        for w in retired {
            if let Some(ws) = w.ws_handle.lock().await.take() {
                ws.abort();
            }
        }
        let mut started_any = false;
        let mut first_error: Option<AppError> = None;
        for (_worker_id, result) in start_all_workers(state).await {
            match result {
                Ok(()) => started_any = true,
                Err(err) => {
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
            }
        }
        if !started_any {
            if let Some(err) = first_error {
                return Err(err);
            }
            return Err(AppError::ProcessSpawnFailed(
                "No enabled GPU workers could be started".to_string(),
            ));
        }
        // Multi-worker mode: start_comfyui command still waits for the primary
        // server_url worker readiness and then WS connects as usual.
        let gen = state
            .comfyui_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        return Ok((StartResult::Spawned, gen));
    }

    // Reuse a keep-alive instance only when its saved OS identity still matches.
    // A compatible ComfyUI found on a port may belong to another application.
    if let Some(owned) = ManagedProcess::load(&config, None) {
        if !owned.spawned_by_this_version() {
            log::info!("Restarting ComfyUI left running by another app version");
            stop_owned_process(&state.comfyui_process, &config, None).await?;
        } else if is_orphaned_leftover(&owned, &config) {
            log::warn!("{ORPHAN_RESTART_LOG}");
            stop_owned_process(&state.comfyui_process, &config, None).await?;
        }
    }
    if let Some(owned) = ManagedProcess::load(&config, None) {
        set_managed_endpoint(state, None, owned.port).await;
        config = state.config.read().await.clone();
        let health_url = format!("{}/system_stats", config.server_url);
        if !comfyui_health_ok(&state.http_client, &health_url).await {
            let gen = state
                .comfyui_generation
                .load(std::sync::atomic::Ordering::SeqCst);
            return Ok((StartResult::Spawned, gen)); // Our process is still starting.
        }
        if super::nodes::verify_required_mooshie_nodes(&state.http_client, &config.server_url)
            .await
            .is_ok()
        {
            mark_legacy_worker_idle(state).await;
            let gen = state
                .comfyui_generation
                .load(std::sync::atomic::Ordering::SeqCst);
            return Ok((StartResult::AlreadyRunning, gen));
        }
        stop_owned_process(&state.comfyui_process, &config, None).await?;
    }

    #[cfg(target_os = "windows")]
    let python_path = format!("{}/Scripts/python.exe", config.venv_path);
    #[cfg(not(target_os = "windows"))]
    let python_path = format!("{}/bin/python", config.venv_path);
    let main_path = format!("{}/main.py", config.comfyui_path);

    // Detect stale venv: the uv trampoline executables and pyvenv.cfg embed
    // absolute paths to the Python installation.  When the user moves their
    // data directory (externally, not via the in-app Move feature), these
    // paths break and uv reports "entity not found (os error 2)".
    //
    // We detect this by:
    //   1. Python binary doesn't exist at all, OR
    //   2. pyvenv.cfg `home` key points to a non-existent directory
    // In either case, re-run `uv venv --allow-existing` to fix the paths.
    if !config.venv_path.is_empty() {
        let needs_repair = if !std::path::Path::new(&python_path).exists() {
            true
        } else {
            // Check pyvenv.cfg for stale `home` path
            let pyvenv_cfg = std::path::Path::new(&config.venv_path).join("pyvenv.cfg");
            if let Ok(content) = std::fs::read_to_string(&pyvenv_cfg) {
                content.lines().any(|line| {
                    if let Some(value) = line
                        .strip_prefix("home")
                        .and_then(|s| s.strip_prefix('=').or_else(|| s.strip_prefix(" =")))
                    {
                        let home_dir = value.trim();
                        !home_dir.is_empty() && !std::path::Path::new(home_dir).exists()
                    } else {
                        false
                    }
                })
            } else {
                false
            }
        };

        if needs_repair {
            let venv_dir = std::path::Path::new(&config.venv_path);
            if venv_dir.exists() {
                log::warn!(
                    "Stale venv detected (python='{}') — attempting repair",
                    python_path
                );
                if let Some(base) = venv_dir.parent() {
                    let uv = {
                        #[cfg(target_os = "windows")]
                        {
                            base.join("bin").join("uv.exe")
                        }
                        #[cfg(not(target_os = "windows"))]
                        {
                            base.join("bin").join("uv")
                        }
                    };
                    let python_dir = base.join("python");
                    if uv.exists() {
                        let python_dir_str = python_dir.to_string_lossy().to_string();
                        let venv_str = config.venv_path.clone();
                        let uv_str = uv.to_string_lossy().to_string();
                        let mut repair = tokio_command_no_window(&uv_str);
                        repair
                            .args([
                                "venv",
                                &venv_str,
                                "--python",
                                if cfg!(target_os = "macos") {
                                    super::runtime::MACOS_PYTHON.trim()
                                } else {
                                    "3.11"
                                },
                                "--allow-existing",
                            ])
                            .env("UV_PYTHON_INSTALL_DIR", &python_dir_str)
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null());
                        match repair.status().await {
                            Ok(s) if s.success() => {
                                log::info!("Venv repair succeeded");
                            }
                            Ok(s) => {
                                log::warn!("Venv repair: uv exited with {}", s);
                            }
                            Err(e) => {
                                log::warn!("Venv repair failed: {}", e);
                            }
                        }
                    }
                }
            }
        }
    }

    // Validate paths before attempting to spawn
    if config.venv_path.is_empty() || !std::path::Path::new(&python_path).exists() {
        return Err(AppError::ProcessSpawnFailed(format!(
            "Python not found at '{}'. Run setup first or check your venv_path config.",
            python_path
        )));
    }
    if config.comfyui_path.is_empty() || !std::path::Path::new(&main_path).exists() {
        return Err(AppError::ProcessSpawnFailed(format!(
            "ComfyUI main.py not found at '{}'. Run setup first or check your comfyui_path config.",
            main_path
        )));
    }

    validate_extra_args(&config.extra_args)?;
    #[cfg(target_os = "macos")]
    super::runtime::validate_macos_args(&config.extra_args)?;

    let port_reservation = reserve_port(config.server_port)?;
    let port = port_reservation.local_addr()?.port();
    if port != config.server_port {
        log::info!(
            "ComfyUI port {} is occupied; using {port} without touching the existing process",
            config.server_port
        );
    }
    set_managed_endpoint(state, None, port).await;
    config.server_port = port;
    config.server_url = format!("http://127.0.0.1:{port}");

    log::info!("Spawning ComfyUI: {} {}", python_path, main_path);

    let mut cmd = tokio_command_no_window(&python_path);
    cmd.arg(&main_path)
        .arg("--listen")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(config.server_port.to_string())
        .arg("--disable-auto-launch"); // MooshieUI is the frontend — no browser needed

    // Enable latent previews over WebSocket
    apply_preview_method_flag(&mut cmd, &config);

    // Self-heal: force CPU mode when the installed torch has no GPU accelerator
    // support. Without this, ComfyUI's own startup code assumes CUDA is present
    // and crashes instead of falling back — see torch_has_accelerator() above.
    // Checked before the VRAM-mode flag below because ComfyUI's argparser treats
    // --cpu and --lowvram/--novram/--highvram as mutually exclusive; passing both
    // exits with code 2 ("argument --cpu: not allowed with argument --lowvram").
    let force_cpu = !config.extra_args.iter().any(|a| a == "--cpu")
        && !torch_has_accelerator(&python_path).await;
    if force_cpu {
        cmd.arg("--cpu");
        log::warn!("Installed torch has no GPU accelerator support; launching ComfyUI with --cpu");
    }

    // VRAM management flag (mutually exclusive with --cpu, so skip when forcing CPU)
    if !force_cpu && !config.extra_args.iter().any(|a| a == "--cpu") {
        match config.vram_mode.as_str() {
            "high" => {
                apply_highvram_flag(&mut cmd, &config).await;
            }
            "low" => {
                cmd.arg("--lowvram");
            }
            "none" => {
                cmd.arg("--novram");
            }
            // "normal" and "auto" use ComfyUI's default behavior
            _ => {}
        }
    }

    apply_attention_flag(&mut cmd, &config, std::path::Path::new(&python_path)).await;
    apply_comfy_kitchen_triton_flag(&mut cmd, &config, force_cpu);
    apply_reserve_vram_flag(&mut cmd, &config, force_cpu);

    // Auto-apply --bf16-vae for Blackwell GPUs to prevent NaN/black images
    // from fp16 VAE overflow, unless the user has already set a VAE precision flag.
    let has_vae_flag = config.extra_args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--bf16-vae" | "--fp16-vae" | "--fp32-vae" | "--cpu-vae"
        )
    });
    if !has_vae_flag && has_blackwell_gpu().await {
        cmd.arg("--bf16-vae");
        log::info!("Auto-applied --bf16-vae for Blackwell GPU");
    }

    // Shared model directory support (newline-separated for multiple
    // directories), regenerated from the current settings on every spawn.
    if let Some(yaml_path) = write_extra_model_paths_config(&config, None) {
        cmd.arg("--extra-model-paths-config").arg(&yaml_path);
    }

    for arg in &config.extra_args {
        cmd.arg(arg);
    }

    // Force UTF-8 and unbuffered stdio so custom nodes that print Unicode
    // symbols (e.g. Untwisting-RoPE progress markers) don't crash on Windows
    // with cp1252/ANSI encoding errors and output streams immediately to logs.
    cmd.env("PYTHONUTF8", "1");
    cmd.env("PYTHONIOENCODING", "utf-8");
    cmd.env("PYTHONUNBUFFERED", "1");

    // Persist GPU kernel / compile caches across app restarts.
    //
    // On newer GPUs the first generation after each launch can spend many minutes
    // compiling and autotuning kernels. This is most severe on AMD RDNA4
    // (gfx120x) with bleeding-edge ROCm, where MIOpen has no prebuilt kernel db
    // and does an exhaustive search, but it also affects the torch.compile /
    // Triton path on CUDA and Intel XPU's SYCL/NEO compiler caches. Those
    // caches default to per-process or /tmp locations, so the compile cost is
    // re-paid on every restart. Point them at a stable directory under the app
    // data dir (the parent of the ComfyUI install) so the cost is paid once.
    // Any value the user already set in the environment wins.
    {
        let cache_base = std::path::Path::new(&config.comfyui_path)
            .parent()
            .map(|p| p.join("kernel-cache"))
            .unwrap_or_else(|| std::env::temp_dir().join("mooshieui-kernel-cache"));
        for (var, dir) in kernel_cache_targets(&cache_base) {
            if std::env::var_os(var).is_some() {
                continue; // respect an explicit user override
            }
            match std::fs::create_dir_all(&dir) {
                Ok(()) => {
                    cmd.env(var, &dir);
                }
                Err(e) => log::warn!("Could not create kernel cache dir {:?}: {}", dir, e),
            }
        }
        // Unlike CUDA/ROCm, Intel's SYCL runtime ships with persistent kernel
        // caching disabled by default (SYCL_CACHE_PERSISTENT=0) — without this,
        // SYCL_CACHE_DIR above has nothing to persist into.
        if std::env::var_os("SYCL_CACHE_PERSISTENT").is_none() {
            cmd.env("SYCL_CACHE_PERSISTENT", "1");
        }
        log::info!("Persistent kernel cache dir: {}", cache_base.display());
    }

    // When running inside an AppImage, the bundled LD_LIBRARY_PATH and LD_PRELOAD
    // can interfere with Python/PyTorch. Clear them for the child process so it
    // uses the system's native libraries (CUDA, ROCm, etc.).
    #[cfg(target_os = "linux")]
    strip_appimage_env(&mut cmd);

    // Hide the console window on Windows so ComfyUI doesn't pop up a terminal
    #[cfg(target_os = "windows")]
    {
        #[allow(unused_imports)]
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    // Log ComfyUI output to a per-user file for debugging
    let log_file = create_stderr_log(None).map(|(log_path, f)| {
        log::info!("ComfyUI log: {}", log_path.display());
        f
    });

    let (stdout_stdio, stderr_stdio) = stdio_from_log_file(log_file);
    cmd.stdout(stdout_stdio)
        .stderr(stderr_stdio)
        .kill_on_drop(!config.keep_alive);

    drop(port_reservation);
    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::ProcessSpawnFailed(e.to_string()))?;

    remember_spawn(&config, None, config.server_port, &mut child).await?;
    *state.comfyui_process.lock().await = Some(child);
    let gen = state
        .comfyui_generation
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        + 1;

    Ok((StartResult::Spawned, gen))
}

/// Poll until the ComfyUI HTTP server responds on `/system_stats`.
/// Returns `Ok(WaitReadyOutcome::Ready)` once ready, `Ok(WaitReadyOutcome::Superseded)`
/// if stopped/restarted while waiting, or an error after crash/timeout.
pub async fn wait_for_ready(
    state: &AppState,
    timeout_secs: u64,
) -> Result<WaitReadyOutcome, AppError> {
    let expected_gen = state
        .comfyui_generation
        .load(std::sync::atomic::Ordering::SeqCst);
    wait_for_ready_for_generation(state, timeout_secs, expected_gen).await
}

/// Generation-pinned variant of [`wait_for_ready`] so callers don't report
/// intentional stops or restarts (like an in-app update) as a ComfyUI crash.
pub async fn wait_for_ready_for_generation(
    state: &AppState,
    timeout_secs: u64,
    expected_gen: u64,
) -> Result<WaitReadyOutcome, AppError> {
    let base_url = state.base_url().await;
    let url = format!("{}/system_stats", base_url);
    let iterations = timeout_secs * 2; // 500ms per iteration
    let is_superseded = || {
        state
            .comfyui_generation
            .load(std::sync::atomic::Ordering::SeqCst)
            != expected_gen
    };

    for i in 0..iterations {
        if is_superseded() {
            log::info!("ComfyUI readiness wait superseded by stop or restart");
            return Ok(WaitReadyOutcome::Superseded);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        if is_superseded() {
            log::info!("ComfyUI readiness wait superseded by stop or restart");
            return Ok(WaitReadyOutcome::Superseded);
        }

        // Check if the server is responding
        if comfyui_health_ok(&state.http_client, &url).await {
            if is_superseded() {
                log::info!("ComfyUI readiness wait superseded by stop or restart");
                return Ok(WaitReadyOutcome::Superseded);
            }
            if let Err(e) =
                super::nodes::verify_required_mooshie_nodes(&state.http_client, &base_url).await
            {
                if is_superseded() {
                    log::info!("ComfyUI readiness wait superseded during node verification");
                    return Ok(WaitReadyOutcome::Superseded);
                }
                return Err(AppError::ProcessSpawnFailed(e));
            }
            if let Err(e) =
                super::nodes::verify_required_controlnet_nodes(&state.http_client, &base_url).await
            {
                log::warn!(
                    "ControlNet custom nodes not loaded at startup (optional): {}",
                    e
                );
            }
            if let Err(e) =
                super::nodes::verify_required_style_transfer_nodes(&state.http_client, &base_url)
                    .await
            {
                log::warn!(
                    "Style transfer custom nodes not loaded at startup (optional): {}",
                    e
                );
            }
            if let Err(e) =
                super::nodes::verify_required_gguf_nodes(&state.http_client, &base_url).await
            {
                log::warn!("GGUF custom nodes not loaded at startup (optional): {}", e);
            }
            if is_superseded() {
                log::info!("ComfyUI readiness wait superseded by stop or restart");
                return Ok(WaitReadyOutcome::Superseded);
            }
            mark_legacy_worker_idle(state).await;
            return Ok(WaitReadyOutcome::Ready);
        }

        // Every 2 seconds, check if the child process has already exited (crashed)
        if i % 4 == 3 {
            let mut process = state.comfyui_process.lock().await;
            if is_superseded() {
                log::info!("ComfyUI readiness wait superseded by stop or restart");
                return Ok(WaitReadyOutcome::Superseded);
            }
            if let Some(ref mut child) = *process {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        *process = None;
                        if is_superseded() {
                            log::info!("ComfyUI readiness wait superseded by stop or restart");
                            return Ok(WaitReadyOutcome::Superseded);
                        }
                        let log_excerpt = read_comfyui_log_tail(30);
                        let msg = if let Some(ref log) = log_excerpt {
                            // Detect PyTorch installed without GPU support
                            if log.contains("Torch not compiled with CUDA enabled")
                                || log.contains("CUDA not available")
                            {
                                // The "ROCm is Linux-only" hint only makes sense off Linux.
                                // On Linux, point AMD users at the right remedy instead.
                                #[cfg(target_os = "linux")]
                                let note =
                                    "Note: if you have an AMD GPU, make sure it is ROCm-supported \
                                     and select AMD (ROCm) when reinstalling PyTorch.";
                                #[cfg(not(target_os = "linux"))]
                                let note =
                                    "Note: AMD GPU acceleration (ROCm) is only available on Linux.";
                                format!(
                                    "PyTorch was installed without GPU support. \
                                     The CPU-only version of PyTorch was installed instead of the GPU-accelerated version. \
                                     Go to Settings → Advanced → Reinstall PyTorch to fix this, \
                                     or re-run setup and make sure the correct GPU type is selected. \
                                     {}",
                                    note
                                )
                            } else {
                                format!(
                                    "ComfyUI process exited with {} — last log output:\n{}",
                                    status, log
                                )
                            }
                        } else {
                            format!("ComfyUI process exited with {}", status)
                        };
                        return Err(AppError::ProcessSpawnFailed(msg));
                    }
                    Ok(None) => {} // Still running, keep waiting
                    Err(e) => {
                        log::warn!("Failed to check ComfyUI process status: {}", e);
                    }
                }
            }
        }
    }

    if is_superseded() {
        log::info!("ComfyUI readiness wait superseded by stop or restart");
        return Ok(WaitReadyOutcome::Superseded);
    }

    // Timeout — read logs for diagnostics
    let log_excerpt = read_comfyui_log_tail(30);
    let msg = if let Some(log) = log_excerpt {
        format!(
            "ComfyUI did not start within {} seconds — last log output:\n{}",
            timeout_secs, log
        )
    } else {
        format!("ComfyUI did not start within {} seconds", timeout_secs)
    };
    Err(AppError::ConnectionFailed(msg))
}

/// Route both stdout and stderr of a spawned ComfyUI process into the same log
/// file so `print()` statements and library progress output are captured
/// alongside Python tracebacks.
fn stdio_from_log_file(
    log_file: Option<std::fs::File>,
) -> (std::process::Stdio, std::process::Stdio) {
    match log_file {
        Some(f) => {
            let stdout = match f.try_clone() {
                Ok(cloned) => std::process::Stdio::from(cloned),
                Err(e) => {
                    log::warn!("Could not clone ComfyUI log handle for stdout: {}", e);
                    std::process::Stdio::null()
                }
            };
            (stdout, std::process::Stdio::from(f))
        }
        None => (std::process::Stdio::null(), std::process::Stdio::null()),
    }
}

fn strip_ansi_escapes(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() {
            if bytes[i + 1] == b'[' {
                // CSI: ESC [ <param/intermediate 0x20..=0x3F>* <final 0x40..=0x7E>
                let mut j = i + 2;
                while j < bytes.len() && (0x20..=0x3f).contains(&bytes[j]) {
                    j += 1;
                }
                if j < bytes.len() && (0x40..=0x7e).contains(&bytes[j]) {
                    i = j + 1;
                    continue;
                }
            } else if bytes[i + 1] == b']' {
                // OSC: ESC ] ... (BEL | ESC \)
                let mut j = i + 2;
                let mut terminated_end = None;
                while j < bytes.len() {
                    if bytes[j] == 0x07 {
                        terminated_end = Some(j + 1);
                        break;
                    }
                    if bytes[j] == 0x1b && j + 1 < bytes.len() && bytes[j + 1] == b'\\' {
                        terminated_end = Some(j + 2);
                        break;
                    }
                    j += 1;
                }
                if let Some(end) = terminated_end {
                    i = end;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Strip ANSI escapes and collapse bare `\r` progress overwrites (e.g. `tqdm`)
/// to their final non-empty segment.
fn clean_terminal_line(raw: &str) -> String {
    let no_ansi = strip_ansi_escapes(raw);
    if !no_ansi.contains('\r') {
        return no_ansi;
    }
    no_ansi
        .rsplit('\r')
        .find(|seg| !seg.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Read and clean the last `lines` lines from a ComfyUI log file, seeking near
/// the tail on large files and tolerating non-UTF-8 bytes.
pub fn read_log_tail_from_path(path: &std::path::Path, lines: usize) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};

    if lines == 0 {
        return None;
    }
    const MAX_TAIL_BYTES: u64 = 256 * 1024;

    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let truncated_head = len > MAX_TAIL_BYTES;
    if truncated_head {
        file.seek(SeekFrom::End(-(MAX_TAIL_BYTES as i64))).ok()?;
    }

    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    let slice = if truncated_head {
        match buf.iter().position(|&b| b == b'\n') {
            Some(pos) => &buf[pos + 1..],
            None => &buf[..],
        }
    } else {
        &buf[..]
    };

    let text = String::from_utf8_lossy(slice);
    let mut cleaned: Vec<String> = text.split('\n').map(clean_terminal_line).collect();
    if cleaned.last().is_some_and(|l| l.is_empty()) {
        cleaned.pop();
    }
    let start = cleaned.len().saturating_sub(lines);
    let tail = &cleaned[start..];
    if tail.is_empty() {
        None
    } else {
        Some(tail.join("\n"))
    }
}

/// Read the last N lines from the ComfyUI stderr/stdout log file for diagnostics.
pub fn read_comfyui_log_tail(lines: usize) -> Option<String> {
    let log_path = comfyui_stderr_log_path(None)?;
    read_log_tail_from_path(&log_path, lines)
}

pub async fn stop_comfyui_process(state: &AppState) -> Result<(), AppError> {
    let _lifecycle = state.comfyui_lifecycle.lock().await;
    state
        .comfyui_generation
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let config = state.config.read().await.clone();
    if let Some(ws) = state.ws_handle.lock().await.take() {
        ws.abort();
    }
    let main_result = stop_owned_process(&state.comfyui_process, &config, None).await;
    if let Err(e) = &main_result {
        log::error!("Failed to stop ComfyUI: {}", e);
    }
    let worker_result = stop_all_workers(state).await;
    main_result.and(worker_result)
}

/// Synchronous shutdown path used from Tauri's `RunEvent::ExitRequested`.
/// In remote mode this disconnects; it never terminates the external server.
pub fn stop_comfyui_process_blocking(state: &AppState) {
    state
        .comfyui_generation
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let Ok(config) = state.config.try_read().map(|c| c.clone()) else {
        log::info!("Config lock busy during shutdown; skipping ComfyUI stop");
        return;
    };
    if let Ok(mut ws) = state.ws_handle.try_lock() {
        if let Some(h) = ws.take() {
            h.abort();
        }
    }
    stop_owned_process_blocking(&state.comfyui_process, &config, None);
    stop_all_workers_blocking(state);
}

// ---------------------------------------------------------------------------
// Multi-GPU worker process management
// ---------------------------------------------------------------------------

use crate::comfyui::gpu_manager::{GpuWorker, WorkerStatus};
use std::sync::Arc;

/// Start a ComfyUI process for a specific local GPU worker, or probe a
/// remote worker's `/system_stats` endpoint without spawning any subprocess.
/// Sets CUDA_VISIBLE_DEVICES to pin local processes to the worker's GPU.
pub async fn start_worker_process(
    state: &AppState,
    worker: &Arc<GpuWorker>,
) -> Result<(), AppError> {
    let _lifecycle = worker.lifecycle.lock().await;
    if worker.is_remote() {
        let current_status = *worker.status.read().await;
        if current_status == WorkerStatus::Disabled {
            return Ok(());
        }
        let base_url = worker.base_url();
        let health_url = format!("{}/system_stats", base_url);
        let auth_token = worker.auth_token();
        if comfyui_health_ok_with_auth(&state.http_client, &health_url, auth_token.as_deref()).await
        {
            *worker.status.write().await = WorkerStatus::Idle;
            state.gpu_manager.worker_available.notify_one();
            log::info!(
                "Remote worker {} ({}): reachable at {}",
                worker.id,
                worker.label(),
                base_url
            );
            return Ok(());
        }
        *worker.status.write().await = WorkerStatus::Error;
        log::warn!(
            "Remote worker {} ({}): unreachable at {}",
            worker.id,
            worker.label(),
            base_url
        );
        return Err(AppError::ConnectionFailed(format!(
            "Remote worker {} ({}) unreachable at {}",
            worker.id,
            worker.label(),
            base_url
        )));
    }
    let config = state.config.read().await.clone();
    if config.server_mode != ServerMode::AutoLaunch {
        return Ok(());
    }
    validate_extra_args(&config.extra_args)?;
    #[cfg(target_os = "macos")]
    super::runtime::validate_macos_args(&config.extra_args)?;

    // Deploy custom nodes (same as single-process path)
    if !config.comfyui_path.is_empty() {
        let main_exists = std::path::Path::new(&config.comfyui_path)
            .join("main.py")
            .exists();
        if main_exists {
            ensure_git_for_startup(state, &config).await;
            // Must run before launch: ComfyUI caches its model file lists at startup.
            migrate_anima_lllite_weights(&config.comfyui_path);
            super::nodes::ensure_mooshie_nodes(&config.comfyui_path)
                .map_err(AppError::ProcessSpawnFailed)?;
            // Non-fatal: logs a warning on failure rather than blocking startup.
            super::nodes::ensure_mooshie_node_requirements(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
            super::nodes::ensure_required_controlnet_nodes(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
            super::nodes::ensure_required_style_transfer_nodes(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
            super::nodes::ensure_required_gguf_nodes(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
            super::nodes::ensure_required_architecture_nodes(
                &config.comfyui_path,
                &config.venv_path,
                config.network_proxy.as_deref(),
                config.pip_index_url.as_deref(),
            )
            .await
            .map_err(AppError::ProcessSpawnFailed)?;
        }
    }

    if config.server_mode != ServerMode::AutoLaunch {
        return Ok(());
    }

    if let Some(owned) = ManagedProcess::load(&config, Some(worker.id)) {
        if !owned.spawned_by_this_version() {
            log::info!(
                "Worker {}: restarting ComfyUI left running by another app version",
                worker.id
            );
            stop_owned_process(&worker.process, &config, Some(worker.id)).await?;
        } else if is_orphaned_leftover(&owned, &config) {
            log::warn!("Worker {}: {ORPHAN_RESTART_LOG}", worker.id);
            stop_owned_process(&worker.process, &config, Some(worker.id)).await?;
        }
    }
    if let Some(owned) = ManagedProcess::load(&config, Some(worker.id)) {
        set_managed_endpoint(state, Some(worker.id), owned.port).await;
        let base_url = worker.base_url();
        if !comfyui_health_ok(&state.http_client, &format!("{base_url}/system_stats")).await {
            *worker.status.write().await = WorkerStatus::Starting;
            return Ok(());
        }
        if super::nodes::verify_required_mooshie_nodes(&state.http_client, &base_url)
            .await
            .is_ok()
        {
            *worker.status.write().await = WorkerStatus::Idle;
            return Ok(());
        }
        stop_owned_process(&worker.process, &config, Some(worker.id)).await?;
    }

    #[cfg(target_os = "windows")]
    let python_path = format!("{}/Scripts/python.exe", config.venv_path);
    #[cfg(not(target_os = "windows"))]
    let python_path = format!("{}/bin/python", config.venv_path);
    let main_path = format!("{}/main.py", config.comfyui_path);

    if config.venv_path.is_empty() || !std::path::Path::new(&python_path).exists() {
        return Err(AppError::ProcessSpawnFailed(format!(
            "Python not found at '{}'. Run setup first.",
            python_path
        )));
    }
    if config.comfyui_path.is_empty() || !std::path::Path::new(&main_path).exists() {
        return Err(AppError::ProcessSpawnFailed(format!(
            "ComfyUI main.py not found at '{}'.",
            main_path
        )));
    }

    let port_reservation = reserve_port(worker.port())?;
    let port = port_reservation.local_addr()?.port();
    if port != worker.port() {
        log::info!(
            "Worker {}: port {} is occupied; using {port}",
            worker.id,
            worker.port()
        );
    }
    set_managed_endpoint(state, Some(worker.id), port).await;

    log::info!(
        "Worker {} (GPU {}): Spawning ComfyUI on port {}",
        worker.id,
        worker.gpu_index,
        worker.port(),
    );

    {
        let mut status = worker.status.write().await;
        *status = WorkerStatus::Starting;
    }

    let mut cmd = tokio_command_no_window(&python_path);
    cmd.arg(&main_path)
        .arg("--listen")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(worker.port().to_string())
        .arg("--disable-auto-launch"); // MooshieUI is the frontend — no browser needed

    apply_preview_method_flag(&mut cmd, &config);

    // Self-heal: force CPU mode when the installed torch has no GPU accelerator
    // support (see torch_has_accelerator() above). Checked before the VRAM-mode
    // flag below because ComfyUI's argparser treats --cpu and
    // --lowvram/--novram/--highvram as mutually exclusive.
    let force_cpu = !config.extra_args.iter().any(|a| a == "--cpu")
        && !torch_has_accelerator(&python_path).await;
    if force_cpu {
        cmd.arg("--cpu");
        log::warn!("Installed torch has no GPU accelerator support; launching ComfyUI with --cpu");
    }

    // VRAM mode: worker-specific override > global config (mutually exclusive with --cpu)
    if !force_cpu && !config.extra_args.iter().any(|a| a == "--cpu") {
        let vram_mode = worker
            .vram_mode
            .as_deref()
            .unwrap_or(config.vram_mode.as_str());
        match vram_mode {
            "high" => {
                apply_highvram_flag(&mut cmd, &config).await;
            }
            "low" => {
                cmd.arg("--lowvram");
            }
            "none" => {
                cmd.arg("--novram");
            }
            _ => {}
        }
    }

    apply_attention_flag(&mut cmd, &config, std::path::Path::new(&python_path)).await;
    apply_comfy_kitchen_triton_flag(&mut cmd, &config, force_cpu);
    apply_reserve_vram_flag(&mut cmd, &config, force_cpu);

    // bf16 VAE for Blackwell
    let has_vae_flag = config.extra_args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--bf16-vae" | "--fp16-vae" | "--fp32-vae" | "--cpu-vae"
        )
    });
    if !has_vae_flag && has_blackwell_gpu().await {
        cmd.arg("--bf16-vae");
    }

    // Extra model paths: written fresh for this worker from the current
    // settings (worker mode never goes through the single-process spawn).
    if let Some(yaml_path) = write_extra_model_paths_config(&config, Some(worker.id)) {
        cmd.arg("--extra-model-paths-config").arg(&yaml_path);
    }

    for arg in &config.extra_args {
        cmd.arg(arg);
    }

    // Force UTF-8 and unbuffered stdio so custom nodes that print Unicode
    // symbols (e.g. Untwisting-RoPE progress markers) don't crash on Windows
    // with cp1252/ANSI encoding errors and output streams immediately to logs.
    cmd.env("PYTHONUTF8", "1");
    cmd.env("PYTHONIOENCODING", "utf-8");
    cmd.env("PYTHONUNBUFFERED", "1");

    // Pin to specific GPU
    cmd.env("CUDA_VISIBLE_DEVICES", worker.gpu_index.to_string());

    // Persist GPU kernel / compile caches across restarts (see the single-process
    // spawn path for the rationale). Namespaced per GPU so concurrent workers
    // don't contend on the same MIOpen db.
    {
        let cache_base = std::path::Path::new(&config.comfyui_path)
            .parent()
            .map(|p| p.join("kernel-cache"))
            .unwrap_or_else(|| std::env::temp_dir().join("mooshieui-kernel-cache"))
            .join(format!("gpu{}", worker.gpu_index));
        for (var, dir) in kernel_cache_targets(&cache_base) {
            if std::env::var_os(var).is_some() {
                continue; // respect an explicit user override
            }
            match std::fs::create_dir_all(&dir) {
                Ok(()) => {
                    cmd.env(var, &dir);
                }
                Err(e) => log::warn!("Could not create kernel cache dir {:?}: {}", dir, e),
            }
        }
        if std::env::var_os("SYCL_CACHE_PERSISTENT").is_none() {
            cmd.env("SYCL_CACHE_PERSISTENT", "1");
        }
    }

    // AppImage cleanup on Linux
    #[cfg(target_os = "linux")]
    strip_appimage_env(&mut cmd);

    #[cfg(target_os = "windows")]
    {
        #[allow(unused_imports)]
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    let log_file = create_stderr_log(Some(worker.id)).map(|(log_path, f)| {
        log::info!("Worker {} log: {}", worker.id, log_path.display());
        f
    });

    let (stdout_stdio, stderr_stdio) = stdio_from_log_file(log_file);
    cmd.stdout(stdout_stdio)
        .stderr(stderr_stdio)
        .kill_on_drop(!config.keep_alive);

    drop(port_reservation);
    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::ProcessSpawnFailed(e.to_string()))?;

    remember_spawn(&config, Some(worker.id), port, &mut child).await?;
    *worker.process.lock().await = Some(child);
    Ok(())
}

/// Wait for a worker's ComfyUI process to become ready.
pub async fn wait_for_worker_ready(
    state: &AppState,
    worker: &Arc<GpuWorker>,
    timeout_secs: u64,
) -> Result<(), AppError> {
    let url = format!("{}/system_stats", worker.base_url());
    if worker.is_remote() {
        let auth_token = worker.auth_token();
        if comfyui_health_ok_with_auth(&state.http_client, &url, auth_token.as_deref()).await {
            *worker.status.write().await = WorkerStatus::Idle;
            state.gpu_manager.worker_available.notify_one();
            return Ok(());
        }
        *worker.status.write().await = WorkerStatus::Error;
        return Err(AppError::ConnectionFailed(format!(
            "Remote worker {} ({}): unreachable at {}",
            worker.id,
            worker.label(),
            worker.base_url()
        )));
    }
    let iterations = timeout_secs * 2;

    for i in 0..iterations {
        tokio::time::sleep(Duration::from_millis(500)).await;

        if comfyui_health_ok(&state.http_client, &url).await {
            if let Err(e) =
                super::nodes::verify_required_mooshie_nodes(&state.http_client, &worker.base_url())
                    .await
            {
                let mut status = worker.status.write().await;
                *status = WorkerStatus::Error;
                return Err(AppError::ProcessSpawnFailed(e));
            }
            if let Err(e) = super::nodes::verify_required_controlnet_nodes(
                &state.http_client,
                &worker.base_url(),
            )
            .await
            {
                log::warn!(
                    "Worker {}: ControlNet custom nodes not loaded (optional): {}",
                    worker.id,
                    e
                );
            }
            if let Err(e) = super::nodes::verify_required_style_transfer_nodes(
                &state.http_client,
                &worker.base_url(),
            )
            .await
            {
                log::warn!(
                    "Worker {}: style transfer custom nodes not loaded (optional): {}",
                    worker.id,
                    e
                );
            }
            if let Err(e) =
                super::nodes::verify_required_gguf_nodes(&state.http_client, &worker.base_url())
                    .await
            {
                log::warn!(
                    "Worker {}: GGUF custom nodes not loaded (optional): {}",
                    worker.id,
                    e
                );
            }
            let mut status = worker.status.write().await;
            *status = WorkerStatus::Idle;
            log::info!(
                "Worker {} (GPU {}): ready on port {}",
                worker.id,
                worker.gpu_index,
                worker.port()
            );
            return Ok(());
        }

        // Check for crash
        if i % 4 == 3 {
            let mut process = worker.process.lock().await;
            if let Some(ref mut child) = *process {
                match child.try_wait() {
                    Ok(Some(exit_status)) => {
                        *process = None;
                        let mut status = worker.status.write().await;
                        *status = WorkerStatus::Error;
                        let log_excerpt = comfyui_stderr_log_path(Some(worker.id))
                            .and_then(|log_path| read_log_tail_from_path(&log_path, 20));
                        let msg = match log_excerpt {
                            Some(log) => format!(
                                "Worker {} (GPU {}): process exited with {} — {}",
                                worker.id, worker.gpu_index, exit_status, log
                            ),
                            None => format!(
                                "Worker {} (GPU {}): process exited with {}",
                                worker.id, worker.gpu_index, exit_status
                            ),
                        };
                        return Err(AppError::ProcessSpawnFailed(msg));
                    }
                    Ok(None) => {}
                    Err(e) => {
                        log::warn!("Worker {}: Failed to check process: {}", worker.id, e);
                    }
                }
            }
        }
    }

    let mut status = worker.status.write().await;
    *status = WorkerStatus::Error;
    Err(AppError::ConnectionFailed(format!(
        "Worker {} (GPU {}): did not start within {} seconds",
        worker.id, worker.gpu_index, timeout_secs
    )))
}

/// Probe a remote worker via `GET /system_stats` and attach its WebSocket task
/// when reachable. Safe for `on_demand` workers: never sends POST requests.
pub async fn probe_and_attach_remote_worker(
    state: &Arc<AppState>,
    worker: &Arc<GpuWorker>,
) -> bool {
    if !worker.is_remote() {
        return false;
    }
    if *worker.status.read().await == WorkerStatus::Disabled {
        return false;
    }
    let health_url = format!("{}/system_stats", worker.base_url());
    let auth_token = worker.auth_token();
    if comfyui_health_ok_with_auth(&state.http_client, &health_url, auth_token.as_deref()).await {
        {
            let mut st = worker.status.write().await;
            if matches!(*st, WorkerStatus::Stopped | WorkerStatus::Error) {
                *st = WorkerStatus::Idle;
            }
        }
        state.gpu_manager.worker_available.notify_one();
        if let Err(e) = super::websocket::attach_worker_websocket(state, worker).await {
            log::warn!("Remote worker {} WebSocket attach failed: {}", worker.id, e);
        }
        true
    } else {
        let mut st = worker.status.write().await;
        if *st != WorkerStatus::Running && *st != WorkerStatus::Disabled {
            *st = WorkerStatus::Error;
        }
        false
    }
}

/// Synchronize `GpuManager` workers with an updated `AppConfig`, aborting
/// obsolete/disabled remote WebSockets and probing newly-enabled remote workers.
pub async fn sync_gpu_workers_after_config_update(state: &Arc<AppState>, config: &AppConfig) {
    let retired = state.gpu_manager.sync_from_config(config).await;
    for w in retired {
        if let Some(h) = w.ws_handle.lock().await.take() {
            h.abort();
        }
    }
    for w in state.gpu_manager.workers_snapshot() {
        if !w.is_remote() {
            continue;
        }
        let status = *w.status.read().await;
        if status == WorkerStatus::Disabled {
            if let Some(h) = w.ws_handle.lock().await.take() {
                h.abort();
            }
            continue;
        }
        let ws_missing = w
            .ws_handle
            .lock()
            .await
            .as_ref()
            .is_none_or(|h| h.is_finished());
        if ws_missing || matches!(status, WorkerStatus::Stopped | WorkerStatus::Error) {
            let state_clone = Arc::clone(state);
            let worker_clone = Arc::clone(&w);
            tokio::spawn(async move {
                let _ = probe_and_attach_remote_worker(&state_clone, &worker_clone).await;
            });
        }
    }
}

/// Stop a specific worker's ComfyUI process (for remote workers, aborts its
/// WebSocket task only and never touches local `ManagedProcess` state).
pub async fn stop_worker_process(
    state: &AppState,
    worker: &Arc<GpuWorker>,
) -> Result<(), AppError> {
    let _lifecycle = worker.lifecycle.lock().await;
    let config = state.config.read().await.clone();
    // Abort WebSocket task
    {
        let mut ws = worker.ws_handle.lock().await;
        if let Some(h) = ws.take() {
            h.abort();
        }
    }

    if !worker.is_remote() {
        stop_owned_process(&worker.process, &config, Some(worker.id)).await?;
    }
    worker.release();

    let mut status = worker.status.write().await;
    if *status != WorkerStatus::Disabled {
        *status = WorkerStatus::Stopped;
    }

    log::info!("Worker {} ({}): stopped", worker.id, worker.label());
    Ok(())
}

/// Start all enabled workers.
pub async fn start_all_workers(state: &AppState) -> Vec<(u32, Result<(), AppError>)> {
    let mut results = Vec::new();
    for worker in state.gpu_manager.workers_snapshot() {
        let status = *worker.status.read().await;
        if status == WorkerStatus::Disabled {
            continue;
        }
        let res = start_worker_process(state, &worker).await;
        results.push((worker.id, res));
    }
    results
}

/// Wait for all starting workers to become ready (in parallel).
pub async fn wait_all_workers_ready(state: &AppState, timeout_secs: u64) {
    let mut handles = Vec::new();

    for worker in state.gpu_manager.workers_snapshot() {
        let status = *worker.status.read().await;
        if status != WorkerStatus::Starting || worker.is_remote() {
            continue;
        }

        let w = Arc::clone(&worker);
        let http_client = state.http_client.clone();
        let base_url = w.base_url();
        let worker_id = w.id;
        let gpu_index = w.gpu_index;
        let port = w.port();

        let handle = tokio::spawn(async move {
            let url = format!("{}/system_stats", base_url);
            let iterations = timeout_secs * 2;
            for i in 0..iterations {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if comfyui_health_ok(&http_client, &url).await {
                    // Health endpoint responding is not enough: verify the
                    // required MooshieUI custom nodes are actually loaded before
                    // marking the worker Idle, mirroring wait_for_worker_ready.
                    // Otherwise a node-less worker gets handed generation jobs
                    // and fails them.
                    if let Err(e) =
                        super::nodes::verify_required_mooshie_nodes(&http_client, &base_url).await
                    {
                        let mut status = w.status.write().await;
                        *status = WorkerStatus::Error;
                        log::error!(
                            "Worker {} (GPU {}): MooshieUI nodes not loaded at {}: {}",
                            worker_id,
                            gpu_index,
                            base_url,
                            e
                        );
                        return Err(worker_id);
                    }
                    if let Err(e) =
                        super::nodes::verify_required_controlnet_nodes(&http_client, &base_url)
                            .await
                    {
                        log::warn!(
                            "Worker {}: ControlNet custom nodes not loaded (optional): {}",
                            worker_id,
                            e
                        );
                    }
                    if let Err(e) =
                        super::nodes::verify_required_style_transfer_nodes(&http_client, &base_url)
                            .await
                    {
                        log::warn!(
                            "Worker {}: style transfer custom nodes not loaded (optional): {}",
                            worker_id,
                            e
                        );
                    }
                    if let Err(e) =
                        super::nodes::verify_required_gguf_nodes(&http_client, &base_url).await
                    {
                        log::warn!(
                            "Worker {}: GGUF custom nodes not loaded (optional): {}",
                            worker_id,
                            e
                        );
                    }
                    let mut status = w.status.write().await;
                    *status = WorkerStatus::Idle;
                    log::info!(
                        "Worker {} (GPU {}): ready on port {}",
                        worker_id,
                        gpu_index,
                        port
                    );
                    return Ok(worker_id);
                }
                if i % 4 == 3 {
                    let mut process = w.process.lock().await;
                    if let Some(ref mut child) = *process {
                        if let Ok(Some(_)) = child.try_wait() {
                            *process = None;
                            let mut status = w.status.write().await;
                            *status = WorkerStatus::Error;
                            return Err(worker_id);
                        }
                    }
                }
            }
            let mut status = w.status.write().await;
            *status = WorkerStatus::Error;
            Err(worker_id)
        });
        handles.push(handle);
    }

    for handle in handles {
        match handle.await {
            Ok(Ok(id)) => log::info!("Worker {} is ready", id),
            Ok(Err(id)) => log::error!("Worker {} failed to become ready", id),
            Err(e) => log::error!("Worker ready-wait task panicked: {}", e),
        }
    }
}

/// Stop all workers.
pub async fn stop_all_workers(state: &AppState) -> Result<(), AppError> {
    let mut first_error = None;
    for worker in state.gpu_manager.workers_snapshot() {
        if let Err(e) = stop_worker_process(state, &worker).await {
            log::error!("Failed to stop worker {}: {}", worker.id, e);
            if first_error.is_none() {
                first_error = Some(e);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Stop all workers from synchronous shutdown hooks.
pub fn stop_all_workers_blocking(state: &AppState) {
    use super::gpu_manager::WorkerStatus;

    let Ok(config) = state.config.try_read().map(|c| c.clone()) else {
        log::info!("Config lock busy during shutdown; skipping worker stop");
        return;
    };
    for worker in state.gpu_manager.workers_snapshot() {
        if let Ok(mut ws) = worker.ws_handle.try_lock() {
            if let Some(h) = ws.take() {
                h.abort();
            }
        }

        if !worker.is_remote() {
            stop_owned_process_blocking(&worker.process, &config, Some(worker.id));
        }

        worker.release();
        if let Ok(mut status) = worker.status.try_write() {
            if *status != WorkerStatus::Disabled {
                *status = WorkerStatus::Stopped;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{attention_backend_flag, kernel_cache_targets, uses_configured_gpu_workers};
    use crate::config::{AppConfig, GpuWorkerConfig};

    #[tokio::test]
    async fn stop_leaves_an_unowned_listener_running_in_both_modes() {
        use crate::config::ServerMode;
        use crate::state::AppState;
        for mode in [ServerMode::AutoLaunch, ServerMode::Remote] {
            let external = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
            let port = external.local_addr().unwrap().port();
            let config = AppConfig {
                server_mode: mode,
                server_port: port,
                server_url: format!("http://127.0.0.1:{port}"),
                ..AppConfig::default()
            };
            let state = AppState::new(config);
            super::stop_comfyui_process(&state).await.unwrap();
            assert!(std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).is_err());
            assert!(std::net::TcpStream::connect(external.local_addr().unwrap()).is_ok());
        }
    }

    #[test]
    fn exit_leaves_an_unowned_listener_running() {
        let external = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = external.local_addr().unwrap().port();
        let config = AppConfig {
            server_port: port,
            ..AppConfig::default()
        };
        let state = crate::state::AppState::new(config);
        super::stop_comfyui_process_blocking(&state);
        assert!(std::net::TcpStream::connect(external.local_addr().unwrap()).is_ok());
    }

    #[tokio::test]
    async fn wait_for_ready_for_generation_returns_superseded_when_generation_changes() {
        let state = crate::state::AppState::new(AppConfig::default());
        state
            .comfyui_generation
            .store(2, std::sync::atomic::Ordering::SeqCst);
        let outcome = super::wait_for_ready_for_generation(&state, 10, 1)
            .await
            .expect("superseded wait should return Ok");
        assert_eq!(outcome, super::WaitReadyOutcome::Superseded);
    }

    #[test]
    fn fallback_updates_single_and_multi_worker_routing_and_saved_config() {
        use crate::comfyui::gpu_manager::GpuManager;
        let mut config = AppConfig::default();
        let manager = GpuManager::new(&config, reqwest::Client::new());
        assert!(super::apply_managed_endpoint(
            &manager,
            &mut config,
            None,
            32123
        ));
        let workers = manager.workers_snapshot();
        assert_eq!(workers[0].base_url(), config.server_url);
        assert_eq!(workers[0].port(), config.server_port);
        assert_eq!(config.server_port, 32123);
        assert!(!super::apply_managed_endpoint(
            &manager,
            &mut config,
            None,
            32123
        ));

        config.gpu_workers = vec![
            GpuWorkerConfig {
                gpu_index: 0,
                port: Some(18288),
                enabled: false,
                label: None,
                vram_mode: None,
                remote_url: None,
                on_demand: false,
                ..GpuWorkerConfig::default()
            },
            GpuWorkerConfig {
                gpu_index: 1,
                port: Some(18289),
                enabled: true,
                label: None,
                vram_mode: None,
                remote_url: None,
                on_demand: false,
                ..GpuWorkerConfig::default()
            },
            GpuWorkerConfig {
                gpu_index: 2,
                port: Some(18290),
                enabled: true,
                label: None,
                vram_mode: None,
                remote_url: None,
                on_demand: false,
                ..GpuWorkerConfig::default()
            },
        ];
        let manager = GpuManager::new(&config, reqwest::Client::new());
        super::apply_managed_endpoint(&manager, &mut config, Some(1), 32124);
        super::apply_managed_endpoint(&manager, &mut config, Some(2), 32125);
        let workers = manager.workers_snapshot();
        assert_eq!(workers[1].base_url(), "http://127.0.0.1:32124");
        assert_eq!(workers[2].base_url(), "http://127.0.0.1:32125");
        assert_eq!(config.server_url, workers[1].base_url());
        assert_eq!(config.gpu_workers[1].port, Some(32124));
        assert_eq!(config.gpu_workers[2].port, Some(32125));
    }

    #[test]
    fn external_worker_uses_the_configured_url() {
        let config = AppConfig {
            server_mode: crate::config::ServerMode::Remote,
            server_url: "https://example.invalid/comfy".into(),
            ..AppConfig::default()
        };
        let manager = crate::comfyui::gpu_manager::GpuManager::new(&config, reqwest::Client::new());
        assert_eq!(manager.workers_snapshot()[0].base_url(), config.server_url);
    }

    #[test]
    fn sage_backends_ask_for_the_sage_flag() {
        for backend in ["sage_v1", "sage_v2"] {
            let resolved = attention_backend_flag(backend).expect("sage should map to a flag");
            assert_eq!(resolved.flag, "--use-sage-attention");
            assert_eq!(resolved.package, "sageattention");
        }
    }

    #[test]
    fn flash_backends_ask_for_the_flash_flag() {
        for backend in ["flash_v1", "flash_v2"] {
            let resolved = attention_backend_flag(backend).expect("flash should map to a flag");
            assert_eq!(resolved.flag, "--use-flash-attention");
            assert_eq!(resolved.package, "flash-attn");
        }
    }

    #[test]
    fn default_and_unknown_backends_ask_for_no_flag() {
        // "default" is PyTorch SDPA, which takes no CLI flag. An unrecognized
        // value must behave like "default" rather than reach ComfyUI verbatim.
        assert!(attention_backend_flag("default").is_none());
        assert!(attention_backend_flag("").is_none());
        assert!(attention_backend_flag("xformers").is_none());
    }

    #[test]
    fn comfy_kitchen_backend_asks_for_ck_flag() {
        let resolved =
            attention_backend_flag("comfy_kitchen").expect("comfy_kitchen should map to a flag");
        assert_eq!(resolved.flag, "--use-ck-attention");
        assert_eq!(resolved.package, "comfy-kitchen");
    }

    #[test]
    fn has_explicit_attention_arg_detects_mutually_exclusive_flags() {
        for flag in [
            "--use-split-cross-attention",
            "--use-quad-cross-attention",
            "--use-pytorch-cross-attention",
            "--use-sage-attention",
            "--use-flash-attention",
            "--use-ck-attention",
        ] {
            assert!(
                super::has_explicit_attention_arg(&[flag.to_string()]),
                "{flag}"
            );
        }
        assert!(!super::has_explicit_attention_arg(&[
            "--fp32-vae".to_string(),
            "--enable-triton-backend".to_string(),
        ]));
    }

    #[test]
    fn comfy_kitchen_triton_flag_gating() {
        let mut config = AppConfig::default();
        assert!(!super::should_enable_comfy_kitchen_triton(
            &config, false, false
        ));

        config.comfy_kitchen_triton = true;
        assert!(super::should_enable_comfy_kitchen_triton(
            &config, false, false
        ));
        assert!(!super::should_enable_comfy_kitchen_triton(
            &config, true, false
        ));
        assert!(!super::should_enable_comfy_kitchen_triton(
            &config, false, true
        ));

        for conflicting in [
            "--cpu",
            "--enable-triton-backend",
            "--disable-triton-backend",
        ] {
            let mut blocked = config.clone();
            blocked.extra_args = vec![conflicting.to_string()];
            assert!(
                !super::should_enable_comfy_kitchen_triton(&blocked, false, false),
                "{conflicting} must suppress --enable-triton-backend"
            );
        }
    }

    #[test]
    fn configured_gpu_worker_mode_requires_explicit_config_entries() {
        let mut config = AppConfig::default();
        assert!(!uses_configured_gpu_workers(&config));

        config.gpu_workers.push(GpuWorkerConfig {
            gpu_index: 1,
            port: Some(8189),
            enabled: true,
            label: Some("GPU 1".to_string()),
            vram_mode: None,
            remote_url: None,
            on_demand: false,
            ..GpuWorkerConfig::default()
        });
        assert!(uses_configured_gpu_workers(&config));
    }

    #[test]
    fn disabled_configured_worker_still_uses_worker_mode() {
        let mut config = AppConfig::default();
        config.gpu_workers.push(GpuWorkerConfig {
            gpu_index: 1,
            port: Some(8189),
            enabled: false,
            label: None,
            vram_mode: None,
            remote_url: None,
            on_demand: false,
            ..GpuWorkerConfig::default()
        });

        assert!(uses_configured_gpu_workers(&config));
    }

    #[tokio::test]
    async fn start_and_stop_remote_worker_never_spawns_or_mutates_port() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stats_hits = std::sync::Arc::new(AtomicUsize::new(0));
        let hits = std::sync::Arc::clone(&stats_hits);

        let srv = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let hits = std::sync::Arc::clone(&hits);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    hits.fetch_add(1, Ordering::SeqCst);
                    let body =
                        r#"{"system":{"os":"linux","ram_total":1,"ram_free":1},"devices":[]}"#;
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                });
            }
        });

        // Empty venv_path / comfyui_path would fail local spawn immediately if attempted.
        let config = AppConfig {
            venv_path: String::new(),
            comfyui_path: String::new(),
            gpu_workers: vec![GpuWorkerConfig {
                gpu_index: 0,
                port: Some(18288),
                enabled: true,
                label: Some("Colab G4".into()),
                vram_mode: None,
                remote_url: Some(format!("http://{addr}")),
                on_demand: true,
                ..GpuWorkerConfig::default()
            }],
            ..AppConfig::default()
        };
        let state = crate::state::AppState::new(config);
        let worker = state.gpu_manager.worker(0).unwrap();

        super::start_worker_process(&state, &worker).await.unwrap();
        assert_eq!(
            *worker.status.read().await,
            crate::comfyui::gpu_manager::WorkerStatus::Idle
        );
        assert!(stats_hits.load(Ordering::SeqCst) >= 1);
        assert!(worker.process.lock().await.is_none());
        assert_eq!(state.config.read().await.gpu_workers[0].port, Some(18288));

        // Stopping a remote worker must not touch ManagedProcess or kill the external server.
        super::stop_worker_process(&state, &worker).await.unwrap();
        assert_eq!(
            *worker.status.read().await,
            crate::comfyui::gpu_manager::WorkerStatus::Stopped
        );
        assert!(std::net::TcpStream::connect(addr).is_ok());

        srv.abort();
    }

    #[tokio::test]
    async fn start_remote_worker_marks_error_when_unreachable() {
        let dead = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_port = dead.local_addr().unwrap().port();
        drop(dead);

        let config = AppConfig {
            venv_path: String::new(),
            comfyui_path: String::new(),
            gpu_workers: vec![GpuWorkerConfig {
                gpu_index: 0,
                port: None,
                enabled: true,
                label: Some("Offline Colab".into()),
                vram_mode: None,
                remote_url: Some(format!("http://127.0.0.1:{dead_port}")),
                on_demand: true,
                ..GpuWorkerConfig::default()
            }],
            ..AppConfig::default()
        };
        let state = crate::state::AppState::new(config);
        let worker = state.gpu_manager.worker(0).unwrap();

        let err = super::start_worker_process(&state, &worker)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Offline Colab"), "{err}");
        assert_eq!(
            *worker.status.read().await,
            crate::comfyui::gpu_manager::WorkerStatus::Error
        );
    }

    #[test]
    fn kernel_cache_targets_covers_all_backends_including_intel() {
        let base = std::path::Path::new("/tmp/mooshie-kernel-cache-test");
        let targets = kernel_cache_targets(base);
        assert_eq!(targets.len(), 6);

        let find = |var: &str| {
            targets
                .iter()
                .find(|(v, _)| *v == var)
                .map(|(_, d)| d.clone())
        };
        assert_eq!(
            find("TORCHINDUCTOR_CACHE_DIR"),
            Some(base.join("torchinductor"))
        );
        assert_eq!(find("TRITON_CACHE_DIR"), Some(base.join("triton")));
        assert_eq!(find("MIOPEN_USER_DB_PATH"), Some(base.join("miopen")));
        assert_eq!(find("MIOPEN_CUSTOM_CACHE_DIR"), Some(base.join("miopen")));
        assert_eq!(find("SYCL_CACHE_DIR"), Some(base.join("sycl")));
        assert_eq!(find("NEO_CACHE_DIR"), Some(base.join("neo")));
    }

    #[test]
    fn appimage_strip_vars_include_gstreamer_overrides() {
        for expected in [
            "LD_LIBRARY_PATH",
            "LD_PRELOAD",
            "PYTHONHOME",
            "PYTHONPATH",
            "PYTHONDONTWRITEBYTECODE",
            "GDK_BACKEND",
            "GST_PLUGIN_SYSTEM_PATH_1_0",
            "GST_PLUGIN_PATH_1_0",
            "GST_PLUGIN_SCANNER_1_0",
            "GST_PTP_HELPER_1_0",
            "GST_REGISTRY_REUSE_PLUGIN_SCANNER",
            "GST_REGISTRY_1_0",
        ] {
            assert!(
                super::APPIMAGE_STRIP_ENV_VARS.contains(&expected),
                "missing {expected} from APPIMAGE_STRIP_ENV_VARS"
            );
        }
    }
}

#[cfg(test)]
mod extra_model_paths_tests {
    use super::{
        build_extra_model_paths_yaml, extra_model_paths_yaml_name, stderr_log_name,
        write_extra_model_paths_config_in,
    };

    fn scratch_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-extra-model-paths-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn no_configured_dirs_yields_no_yaml() {
        assert!(build_extra_model_paths_yaml("").is_none());
        assert!(build_extra_model_paths_yaml(" \n\t\n").is_none());
    }

    #[test]
    fn flat_dirs_expose_only_their_category_and_quote_paths() {
        let (yaml, count) =
            build_extra_model_paths_yaml("/no/such/My LoRAs\n\n/no/such/vae\"x").unwrap();
        assert_eq!(count, 2);
        assert!(yaml.contains("mooshieui_1:\n  base_path: \"/no/such/My LoRAs\"\n  loras: \".\"\n"));
        assert!(yaml.contains("mooshieui_2:\n  base_path: \"/no/such/vae\\\"x\"\n  vae: \".\"\n"));
        assert!(!yaml.contains("custom_nodes"));

        let (latent_yaml, latent_count) =
            build_extra_model_paths_yaml("/no/such/latent_upscale_models").unwrap();
        assert_eq!(latent_count, 1);
        assert!(latent_yaml.contains(
            "mooshieui_1:\n  base_path: \"/no/such/latent_upscale_models\"\n  latent_upscale_models: \".\"\n"
        ));
    }

    #[test]
    fn every_spawn_gets_its_own_file_names() {
        assert_eq!(extra_model_paths_yaml_name(None), "extra_model_paths.yaml");
        assert_eq!(
            extra_model_paths_yaml_name(Some(2)),
            "extra_model_paths-worker2.yaml"
        );
        assert_ne!(stderr_log_name(None), stderr_log_name(Some(0)));
        assert_ne!(stderr_log_name(Some(0)), stderr_log_name(Some(1)));
    }

    /// A worker spawn must never pass along a config it did not just write:
    /// a pre-existing file is replaced with the current settings, or removed
    /// (and not passed to ComfyUI) when no directory is configured.
    #[test]
    fn a_planted_config_is_never_reused() {
        let dir = scratch_dir("planted");
        let planted = dir.join(extra_model_paths_yaml_name(Some(1)));
        std::fs::write(&planted, "evil:\n  custom_nodes: /tmp/evil\n").unwrap();

        assert_eq!(write_extra_model_paths_config_in(&dir, None, Some(1)), None);
        assert!(!planted.exists());

        std::fs::write(&planted, "evil:\n  custom_nodes: /tmp/evil\n").unwrap();
        let written =
            write_extra_model_paths_config_in(&dir, Some("/no/such/loras"), Some(1)).unwrap();
        assert_eq!(written, planted);
        let content = std::fs::read_to_string(&written).unwrap();
        assert!(!content.contains("custom_nodes"));
        assert!(content.contains("base_path: \"/no/such/loras\""));
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// Reject launch options that ComfyUI no longer supports across all OSes.
pub fn validate_extra_args(args: &[String]) -> Result<(), String> {
    for arg in args {
        let flag = arg.split('=').next().unwrap_or(arg).trim();
        if flag == "--directml" {
            return Err(
                "ComfyUI removed --directml support in v0.46.0. Remove --directml from Settings > Paths > Extra CLI Arguments and use CUDA, ROCm, XPU, MPS, or --cpu instead."
                    .into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod extra_args_validation_tests {
    use super::validate_extra_args;

    #[test]
    fn rejects_removed_directml_flag() {
        for bad in ["--directml", "--directml=0"] {
            let err = validate_extra_args(&[bad.into()]).unwrap_err();
            assert!(err.contains("--directml"), "{err}");
        }
    }

    #[test]
    fn accepts_supported_launch_flags() {
        assert!(validate_extra_args(&[
            "--cpu".into(),
            "--fp32-vae".into(),
            "--cuda-device=0".into(),
        ])
        .is_ok());
    }
}

#[cfg(test)]
mod highvram_conflict_tests {
    use super::highvram_conflict;
    use crate::config::AppConfig;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn highvram_is_dropped_only_on_evidence() {
        let big = || Some(("h3_nvfp4.safetensors".to_string(), 12 * GIB + GIB / 2));
        let conflict = highvram_conflict(Some(12 * GIB), big()).expect("DiT fills the card");
        assert_eq!(conflict.model, "h3_nvfp4.safetensors");
        assert_eq!(conflict.vram_bytes, 12 * GIB);
        assert!(highvram_conflict(Some(24 * GIB), big()).is_none());
        // The 20 GB int8 DiT fits a 24 GB card but leaves too little for activations.
        let int8 = || Some(("h3_int8.safetensors".to_string(), 20 * GIB));
        assert!(highvram_conflict(Some(24 * GIB), int8()).is_some());
        assert!(highvram_conflict(Some(32 * GIB), int8()).is_none());
        // An SDXL checkpoint leaves room on a 16 GB card; a 12 GB FLUX fp8 does not.
        let sdxl = || Some(("illustrious.safetensors".to_string(), 7 * GIB));
        assert!(highvram_conflict(Some(16 * GIB), sdxl()).is_none());
        let flux = || Some(("flux1-dev-fp8.safetensors".to_string(), 12 * GIB));
        assert!(highvram_conflict(Some(16 * GIB), flux()).is_some());
        // Unreadable VRAM or no model installed: keep the flag.
        assert!(highvram_conflict(None, big()).is_none());
        assert!(highvram_conflict(Some(12 * GIB), None).is_none());
    }

    #[tokio::test]
    async fn gpu_probes_fail_closed_without_the_tools() {
        // A missing interpreter must read as "no accelerator", not hang or panic.
        assert!(!super::torch_has_accelerator("/nonexistent/mooshieui/python").await);
    }

    #[test]
    fn preview_method_flag_validates_and_respects_extra_args() {
        fn args_for(config: &AppConfig) -> Vec<String> {
            let mut cmd = tokio::process::Command::new("python");
            super::apply_preview_method_flag(&mut cmd, config);
            cmd.as_std()
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        }

        assert_eq!(
            args_for(&AppConfig::default()),
            vec!["--preview-method", "auto"]
        );

        for (raw, expected) in [
            ("taesd", "taesd"),
            (" TAESD ", "taesd"),
            ("latent2rgb", "latent2rgb"),
            ("none", "none"),
            ("unknown", "auto"),
        ] {
            let cfg = AppConfig {
                preview_method: raw.into(),
                ..AppConfig::default()
            };
            assert_eq!(args_for(&cfg), vec!["--preview-method", expected], "{raw}");
        }

        for extra in ["--preview-method", "--preview-method=taesd"] {
            let cfg = AppConfig {
                preview_method: "latent2rgb".into(),
                extra_args: vec![extra.into()],
                ..AppConfig::default()
            };
            assert!(
                args_for(&cfg).is_empty(),
                "{extra} must suppress duplicate flag"
            );
        }
    }

    #[test]
    fn reserve_vram_flag_formats_clamps_and_respects_overrides() {
        fn args_for(config: &AppConfig, force_cpu: bool) -> Vec<String> {
            let mut cmd = tokio::process::Command::new("python");
            super::apply_reserve_vram_flag(&mut cmd, config, force_cpu);
            cmd.as_std()
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        }

        assert!(args_for(&AppConfig::default(), false).is_empty());

        let half = AppConfig {
            reserve_vram_gb: 1.5,
            ..AppConfig::default()
        };
        assert_eq!(args_for(&half, false), vec!["--reserve-vram", "1.5"]);
        assert!(
            args_for(&half, true).is_empty(),
            "force_cpu must skip --reserve-vram"
        );

        let clamped = AppConfig {
            reserve_vram_gb: 128.0,
            ..AppConfig::default()
        };
        assert_eq!(args_for(&clamped, false), vec!["--reserve-vram", "64"]);

        let negative = AppConfig {
            reserve_vram_gb: -2.0,
            ..AppConfig::default()
        };
        assert!(args_for(&negative, false).is_empty());

        for extra in ["--cpu", "--reserve-vram", "--reserve-vram=2.0"] {
            let cfg = AppConfig {
                reserve_vram_gb: 1.5,
                extra_args: vec![extra.into()],
                ..AppConfig::default()
            };
            assert!(
                args_for(&cfg, false).is_empty(),
                "{extra} must suppress --reserve-vram"
            );
        }
    }
}

#[cfg(test)]
mod log_tail_tests {
    use super::{clean_terminal_line, read_log_tail_from_path, stdio_from_log_file};
    use std::io::Write;

    #[test]
    fn clean_terminal_line_strips_ansi_and_collapses_carriage_returns() {
        assert_eq!(
            clean_terminal_line("\x1b[31mERROR:\x1b[0m something failed"),
            "ERROR: something failed"
        );
        assert_eq!(
            clean_terminal_line("\x1b]0;ComfyUI\x07\x1b[32m10%\x1b[0m\r\x1b[32m100%\x1b[0m\r"),
            "100%"
        );
        assert_eq!(clean_terminal_line("line with crlf\r"), "line with crlf");
        assert_eq!(clean_terminal_line("\r\r"), "");
    }

    #[test]
    fn stdio_from_log_file_clones_handle_for_stdout_and_stderr() {
        let dir = std::env::temp_dir().join(format!("mooshieui-log-stdio-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("combined.log");

        let file = std::fs::File::create(&path).unwrap();
        let (stdout, stderr) = stdio_from_log_file(Some(file));
        drop(stdout);
        drop(stderr);

        let mut f1 = std::fs::File::create(&path).unwrap();
        let mut f2 = f1.try_clone().unwrap();
        writeln!(f1, "from stdout").unwrap();
        writeln!(f2, "from stderr").unwrap();
        drop(f1);
        drop(f2);

        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("from stdout"));
        assert!(content.contains("from stderr"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn read_log_tail_from_path_handles_large_files_and_non_utf8() {
        let dir = std::env::temp_dir().join(format!("mooshieui-log-tail-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("comfyui.log");

        {
            let mut f = std::fs::File::create(&path).unwrap();
            let filler = "x".repeat(512);
            for i in 0..600 {
                writeln!(f, "line-{i:04} {filler}").unwrap();
            }
            f.write_all(b"invalid-\xff-\xfe-utf8\n").unwrap();
            f.write_all(b"10%\r50%\r100%\r\n").unwrap();
            f.write_all(b"\x1b[31mRuntimeError: boom\x1b[0m\n").unwrap();
        }

        let tail = read_log_tail_from_path(&path, 4).unwrap();
        let lines: Vec<&str> = tail.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("line-0599 "));
        assert!(lines[1].starts_with("invalid-"));
        assert_eq!(lines[2], "100%");
        assert_eq!(lines[3], "RuntimeError: boom");

        std::fs::remove_dir_all(&dir).ok();
    }
}
