use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Per-GPU worker configuration for multi-GPU setups.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuWorkerConfig {
    /// CUDA device index (maps to CUDA_VISIBLE_DEVICES).
    #[serde(default)]
    pub gpu_index: u32,
    /// Port for this worker's ComfyUI instance. Auto-assigned if None.
    #[serde(default)]
    pub port: Option<u16>,
    /// Whether this worker is enabled.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Human-readable label (e.g. "RTX 4090").
    #[serde(default)]
    pub label: Option<String>,
    /// VRAM mode override ("high", "normal", "low", "none"). Falls back to global.
    #[serde(default)]
    pub vram_mode: Option<String>,
    /// Optional external ComfyUI base URL (e.g. "http://127.0.0.1:18188").
    #[serde(default)]
    pub remote_url: Option<String>,
    /// When true, automatic local prompt distribution skips this worker;
    /// it is only used when explicitly selected via `target_worker`.
    #[serde(default)]
    pub on_demand: bool,
    /// Optional Bearer token used for authenticated remote workers (e.g. Colab).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_token: Option<String>,
    /// Optional worker provider identifier (e.g. "colab").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Auto-shutdown idle timeout in minutes for managed remote workers (0 = off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_shutdown_minutes: Option<u32>,
}

impl Default for GpuWorkerConfig {
    fn default() -> Self {
        Self {
            gpu_index: 0,
            port: None,
            enabled: true,
            label: None,
            vram_mode: None,
            remote_url: None,
            on_demand: false,
            auth_token: None,
            provider: None,
            idle_shutdown_minutes: None,
        }
    }
}

impl GpuWorkerConfig {
    /// True when this worker connects to an external ComfyUI URL instead of
    /// spawning a local CUDA subprocess.
    pub fn is_remote(&self) -> bool {
        self.remote_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty())
    }
}

fn default_true() -> bool {
    true
}

/// A user-supplied ONNX tagger folder registered as a custom model.
/// MooshieUI never downloads or deletes these files; the user manages them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomInterrogatorModel {
    /// Stable id derived from the folder name (e.g. "custom-my-tagger").
    pub id: String,
    /// Human-readable display name shown in the dropdown.
    pub label: String,
    /// Absolute path to the folder containing model.onnx and selected_tags.csv.
    pub path: String,
}

fn default_llm_idle_timeout() -> u64 {
    30
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeTone {
    pub main: String,
    pub sub: String,
    pub trim: String,
    pub background: String,
    pub text: String,
}

impl Default for ThemeTone {
    fn default() -> Self {
        Self {
            main: "#ffcc00".to_string(),
            sub: "#404040".to_string(),
            trim: "#ffd54d".to_string(),
            background: "#0a0a0a".to_string(),
            text: "#f5f5f5".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeProfile {
    pub id: String,
    pub name: String,
    pub palette: String,
    #[serde(default)]
    pub dark: ThemeTone,
    #[serde(default)]
    pub light: ThemeTone,
    pub background_image: Option<String>,
    pub background_fade: f64,
    pub logo_image: Option<String>,
    pub hide_branding: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub server_mode: ServerMode,
    pub server_url: String,
    pub server_port: u16,
    pub comfyui_path: String,
    pub venv_path: String,
    pub extra_args: Vec<String>,
    pub default_checkpoint: Option<String>,
    pub default_sampler: String,
    pub default_scheduler: String,
    pub default_steps: u32,
    pub default_cfg: f64,
    pub default_width: u32,
    pub default_height: u32,
    /// VRAM management mode: "auto", "high", "normal", "low", "none"
    pub vram_mode: String,
    /// Keep ComfyUI running after the app closes (default: false)
    pub keep_alive: bool,
    /// Automatically start ComfyUI when the app launches (default: true)
    pub auto_start: bool,
    /// Unload the managed ComfyUI's models and clear its cache after a stretch
    /// with no activity, to free VRAM and RAM (off by default). ComfyUI keeps
    /// running; see `comfyui::idle_unload`.
    pub comfyui_idle_unload: bool,
    /// Minutes without ComfyUI activity before that unload.
    pub comfyui_idle_unload_minutes: u32,
    /// UI theme mode: "dark", "light"
    pub theme: String,
    /// UI color palette shared across dark and light modes.
    pub theme_palette: String,
    /// UI font scale multiplier (1.0 = default)
    pub font_scale: f64,
    pub setup_complete: bool,
    /// Optional shared model directory (e.g. from another ComfyUI/Forge install)
    pub extra_model_paths: Option<String>,
    /// Interrogator: general tag confidence threshold (0.0–1.0)
    pub interrogator_general_threshold: f32,
    /// Interrogator: character tag confidence threshold (0.0–1.0)
    pub interrogator_character_threshold: f32,
    /// Interrogator: id of the selected tagger from `interrogator::INTERROGATOR_MODELS`.
    /// Unknown ids produce a clear error at run time.
    pub interrogator_model: String,
    /// User-supplied ONNX tagger folders registered as custom models.
    /// MooshieUI never downloads or deletes files from these paths.
    #[serde(default)]
    pub interrogator_custom_models: Vec<CustomInterrogatorModel>,
    /// Interrogator: also guess the artist with Kaloscope 3.0 (extra 169 MB download
    /// on the first run). On by default.
    pub interrogator_detect_artists: bool,
    /// Interrogator: minimum Kaloscope softmax score for an artist tag (0.0–1.0).
    pub interrogator_artist_threshold: f32,
    /// Interrogator: ask the prompt assistant LLM which saved characters are in
    /// the image and suggest them. The saved characters live in the frontend.
    pub interrogator_detect_characters: bool,
    /// Prompt assistant: selected/installed catalog model id (None = not chosen yet).
    pub prompt_assistant_model_id: Option<String>,
    /// Prompt assistant: idle seconds before the llama-server subprocess is unloaded.
    #[serde(default = "default_llm_idle_timeout")]
    pub prompt_assistant_idle_timeout_secs: u64,
    /// Prompt assistant: true once the user has completed first-run setup.
    pub prompt_assistant_setup_done: bool,
    /// Optional CivitAI API key for authenticated hash lookups and metadata
    /// fetching. This and every other owner key field below may instead hold
    /// `env:NAME`; read them through `civitai_key()` and its siblings.
    pub civitai_api_key: Option<String>,
    /// Optional Hugging Face access token for gated model repositories and
    /// authenticated downloads. May hold `env:NAME`; read through
    /// `hf_token_resolved()`. Never sent to any client, and only changed
    /// through `set_hf_token`.
    #[serde(default)]
    pub hf_token: Option<String>,
    /// Optional HTTP/HTTPS/SOCKS5 proxy URL used only for CivitAI API requests
    /// and CivitAI model downloads. Example: `socks5://127.0.0.1:1080`.
    #[serde(default)]
    pub civitai_proxy: Option<String>,
    /// Optional NovelAI API key. Required before any NovelAI model can be used.
    #[serde(default)]
    pub novelai_api_key: Option<String>,
    /// The instance owner's cloud voice and video keys (ElevenLabs, fal.ai,
    /// Segmind). Named accounts keep their own in `user_secrets` instead.
    /// Never sent to any client, admin included (see [`cloud_secrets_mut`]),
    /// and only changed through `set_cloud_api_key`.
    #[serde(default)]
    pub elevenlabs_api_key: Option<String>,
    #[serde(default)]
    pub fal_api_key: Option<String>,
    #[serde(default)]
    pub segmind_api_key: Option<String>,
    #[serde(default)]
    pub comfy_api_key: Option<String>,
    /// Custom gallery directory. When `None`, defaults to `{app_data_dir}/gallery`.
    pub gallery_path: Option<String>,
    /// Run the UI in the default web browser instead of the Tauri window.
    pub browser_mode: bool,
    /// Port for the embedded UI web server (used in browser mode). Defaults to 3200.
    pub ui_server_port: u16,
    /// Enable LAN access (bind to 0.0.0.0 instead of 127.0.0.1). Only effective in browser mode.
    pub lan_enabled: bool,
    /// Treat requests from this computer (at `localhost` or an IP address) as
    /// the admin without signing in. Turn this off when a reverse proxy on the
    /// same computer rewrites `Host` to the upstream address and adds no
    /// forwarding headers, so every request must sign in. Applied through
    /// [`local_trust_enabled`], which the `MOOSHIEUI_TRUST_LOCALHOST`
    /// environment variable can also switch off.
    #[serde(default = "default_true")]
    pub trust_localhost: bool,
    /// Ask the router (UPnP) to forward the web server's port so people
    /// outside the home network can connect. Only acts while LAN access is
    /// on and the server listens on the network. Off by default: it puts the
    /// sign-in page on the internet.
    #[serde(default)]
    pub upnp_enabled: bool,
    /// Shut the backend (and ComfyUI with it) down when the browser tab stops
    /// sending heartbeats. Only armed in single-user browser mode. Turn this
    /// off when the machine sleeps or the browser freezes background tabs and
    /// the backend should survive it.
    #[serde(default = "default_true")]
    pub browser_auto_shutdown: bool,
    /// Attention backend: "default", "comfy_kitchen", "sage_v1", "sage_v2", "flash_v1", "flash_v2"
    pub attention_backend: String,
    /// Pass `--enable-triton-backend` to ComfyUI to allow Triton JIT kernels in
    /// comfy-kitchen (ComfyUI disables the Triton backend by default at launch).
    #[serde(default)]
    pub comfy_kitchen_triton: bool,
    /// Multi-GPU worker configs. When empty, single-worker mode (backward compat).
    #[serde(default)]
    pub gpu_workers: Vec<GpuWorkerConfig>,
    /// Optional HTTP(S) proxy for git clone and pip when installing ControlNet custom nodes.
    /// Example: `http://127.0.0.1:7890`. Also applied via HTTP_PROXY / HTTPS_PROXY env vars.
    pub network_proxy: Option<String>,
    /// Optional PyPI index URL for pip/uv installs (e.g. a regional mirror).
    /// Example: `https://pypi.tuna.tsinghua.edu.cn/simple`
    pub pip_index_url: Option<String>,
    /// Optional gallery output filename template.
    /// Supported keys: {prompt_id}, {mode}, {index}, {date}, {time}, {model}, {seed}
    pub output_filename_template: Option<String>,
    /// Optional webhook URL for generation/image events.
    pub webhook_url: Option<String>,
    /// Enabled webhook event names (e.g. "image_saved").
    #[serde(default)]
    pub webhook_events: Vec<String>,
    /// Whether webhook payloads include prompt/metadata fields.
    pub webhook_include_sensitive: bool,
    /// Allow localhost/private webhook targets.
    pub webhook_allow_private_targets: bool,
    /// Eagle (eagle.cool) export through its local API: shows "Send to Eagle"
    /// in the gallery.
    pub eagle_enabled: bool,
    /// With Eagle export on, also send every image as it is saved.
    pub eagle_auto_send: bool,
    /// Eagle folder id the images go into. None puts them in Eagle's inbox.
    pub eagle_folder_id: Option<String>,
    /// Active custom theme profile ID. Null = built-in palette only.
    pub theme_profile_id: Option<String>,
    /// User-defined custom theme profiles.
    #[serde(default)]
    pub theme_profiles: Vec<ThemeProfile>,
    /// Optional TLS certificate PEM path for the browser-mode web server.
    pub tls_cert_path: Option<String>,
    /// Optional TLS private key PEM path for the browser-mode web server.
    pub tls_key_path: Option<String>,
    /// Prompt assistant: use an external OpenAI-compatible endpoint (LM Studio,
    /// OpenAI, OpenRouter, ...) instead of the bundled local llama-server.
    #[serde(default)]
    pub llm_external_enabled: bool,
    /// External LLM provider id (`anthropic`, `openai`, `xai`, `openrouter`,
    /// `custom`). Selects the wire format and the API root; the credentials and
    /// model still live in the `llm_external_*` fields below. Installs that
    /// predate this field default to `custom`, which is the OpenAI-compatible
    /// behaviour they already had.
    #[serde(default = "default_llm_provider")]
    pub llm_provider: String,
    /// External LLM API root, e.g. `http://localhost:1234/v1` or `https://api.openai.com/v1`.
    /// `/chat/completions` is appended.
    #[serde(default)]
    pub llm_external_base_url: String,
    /// External LLM API key (sent as a Bearer token; leave empty for keyless local servers).
    #[serde(default)]
    pub llm_external_api_key: String,
    /// External LLM model name (e.g. `gpt-4o-mini`, or the model id LM Studio exposes).
    #[serde(default)]
    pub llm_external_model: String,
    /// More models on the same provider, tried in order when the model above
    /// cannot answer right now (no response, timeout, rate limit, server
    /// error). Part of the provider row: set by `set_llm_fallback_models` and
    /// cleared on a provider switch, since model names do not carry over.
    #[serde(default)]
    pub llm_fallback_models: Vec<String>,
    /// Selected OpenRouter preset id (`free`, `balanced`, `quality`, or `custom`
    /// when overridden manually; empty outside OpenRouter or pre-preset configs).
    #[serde(default)]
    pub llm_openrouter_preset: String,
    /// When the external provider (and every fallback model) cannot answer,
    /// answer with an installed bundled natural-language model instead.
    #[serde(default)]
    pub llm_fallback_local: bool,
    /// How hard a hosted model that reasons should think before answering:
    /// `"low"` (the default), `"medium"`, `"high"`, or `"default"` for each
    /// model's own default. Mapped per model in `prompt_assistant::reasoning`;
    /// models and providers that take no effort ignore it.
    #[serde(default = "default_llm_reasoning_effort")]
    pub llm_reasoning_effort: String,
    /// Prompt assistant detail / tier override: `"auto"` (default), `"compact"`,
    /// `"standard"`, or `"full"`. Controls rule slicing, RAG budget, and memory caps.
    #[serde(default = "default_llm_model_tier")]
    pub llm_model_tier: String,
    /// Opt-in online Danbooru tag + character wiki lookup for unknown characters,
    /// cached locally in SQLite. Off by default.
    #[serde(default)]
    pub llm_online_rag_enabled: bool,
    /// Refresh token for providers whose sign-in issues a *short-lived* access
    /// token (Nous Portal). Empty for every other provider: an API key does not
    /// expire, and OpenRouter's PKCE flow issues a long-lived key rather than
    /// an OAuth token pair. Secret, and redacted the same way the key is.
    #[serde(default)]
    pub llm_oauth_refresh_token: String,
    /// OAuth client id this install registered for itself via RFC 7591 dynamic
    /// client registration. Needed to redeem `llm_oauth_refresh_token`, and
    /// per-install rather than baked into the binary, so MooshieUI never has to
    /// impersonate someone else's registered client.
    #[serde(default)]
    pub llm_oauth_client_id: String,
    /// Unix seconds after which `llm_external_api_key` stops being accepted.
    /// `0` means the credential does not expire, which is the case for every
    /// API key and for OpenRouter's issued key.
    #[serde(default)]
    pub llm_oauth_expires_at: i64,
    /// OAuth client id to present to xAI. Empty by default and never shipped
    /// with a value: xAI allowlists client ids and has issued none to this
    /// project, so signing in to a SuperGrok subscription stays off until
    /// whoever runs the install supplies one. Unlike `llm_oauth_client_id` this
    /// is operator configuration rather than a session artifact, so it outlives
    /// signing out. Not a secret -- OAuth client ids are public by design.
    #[serde(default)]
    pub llm_xai_client_id: String,
    /// Scope string for the xAI sign-in. Empty means the built-in default
    /// (`openid profile email offline_access api:access`); an operator whose
    /// client id was issued for a narrower or wider grant can override it.
    #[serde(default)]
    pub llm_xai_scope: String,
    /// Saved credentials and per-provider model settings, keyed by provider id,
    /// so switching between providers keeps sign-ins and API keys intact.
    /// Never sent to any client, admin included.
    #[serde(default)]
    pub llm_provider_credentials: std::collections::BTreeMap<String, LlmProviderCredential>,
    /// Report proxy endpoint (Cloudflare Tunnel URL). When set, in-app error
    /// reports POST here instead of opening a prefilled GitHub issue. Defaults to
    /// the hosted proxy; set to null/empty to fall back to prefilled issues.
    #[serde(default = "default_report_endpoint")]
    pub report_endpoint: Option<String>,
    /// Disable the 7-day gallery image auto-expiry entirely (default: false).
    /// The expiry exists as a disk-usage safety net for shared/public servers;
    /// this is an opt-in escape hatch for single-owner setups (e.g. a home
    /// server reached remotely over Tailscale/LAN under one's own account)
    /// where there's no untrusted guest to protect against.
    #[serde(default)]
    pub gallery_never_expire: bool,
    /// When true, video outputs (ComfyUI generations, RIFE interpolations) are
    /// NOT automatically moved into the gallery. The frontend receives the raw
    /// output path and must explicitly call `save_video_to_gallery_manual` to
    /// persist the clip. Mirrors the image-side `manualSaveMode` toggle.
    #[serde(default)]
    pub manual_save_mode: bool,
    /// Folders outside the gallery that the desktop gallery shows in place,
    /// without copying (see `linked_folders`). Desktop only.
    #[serde(default)]
    pub linked_gallery_folders: Vec<String>,
    /// ComfyUI live preview method: "auto", "latent2rgb", "taesd", "none".
    #[serde(default = "default_preview_method")]
    pub preview_method: String,
    /// VRAM in GB reserved for OS and other apps (--reserve-vram). 0.0 = off.
    #[serde(default)]
    pub reserve_vram_gb: f64,
    /// Automatically restart managed ComfyUI when execution fails with OOM.
    #[serde(default)]
    pub restart_on_oom: bool,
}

fn default_preview_method() -> String {
    "auto".to_string()
}

/// Default report proxy endpoint. In-app error reports post here unless the
/// config explicitly overrides it (null/empty falls back to prefilled issues).
fn default_report_endpoint() -> Option<String> {
    Some("https://report.mooshieblob.com/report".to_string())
}

/// Default for `llm_reasoning_effort`: the fast end, which is what a prompt
/// rewrite needs.
fn default_llm_reasoning_effort() -> String {
    "low".to_string()
}

/// Default for `llm_model_tier`: infer Compact / Standard / Full from the active model.
fn default_llm_model_tier() -> String {
    "auto".to_string()
}

/// Default external LLM provider id. Kept as a literal because `config` is
/// compiled in builds that gate out `prompt_assistant`; the registry asserts it
/// matches `providers::DEFAULT_PROVIDER`.
fn default_llm_provider() -> String {
    "custom".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ServerMode {
    #[serde(alias = "AutoLaunch")]
    AutoLaunch,
    #[serde(alias = "Remote")]
    Remote,
}

/// The owner's keys as they are used. Any key field may hold `env:NAME`
/// instead of the key (see [`crate::key_source`]), so code that sends a key
/// reads it through these rather than the raw field.
/// Saved credential + settings snapshot for a single LLM provider id.
/// Never serialized to any client or included in backups.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LlmProviderCredential {
    pub api_key: String,
    pub oauth_refresh_token: String,
    pub oauth_client_id: String,
    pub oauth_expires_at: i64,
    pub base_url: String,
    pub model: String,
    pub fallback_models: Vec<String>,
    pub openrouter_preset: String,
}

impl AppConfig {
    pub fn civitai_key(&self) -> Option<String> {
        crate::key_source::resolve(self.civitai_api_key.as_deref())
    }

    pub fn hf_token_resolved(&self) -> Option<String> {
        crate::key_source::resolve(self.hf_token.as_deref())
    }

    pub fn novelai_key(&self) -> Option<String> {
        crate::key_source::resolve(self.novelai_api_key.as_deref())
    }

    /// Empty when no key is stored or the named variable is unset, matching
    /// the raw field's "empty means keyless" convention.
    pub fn llm_api_key(&self) -> String {
        let primary =
            crate::key_source::resolve(Some(&self.llm_external_api_key)).unwrap_or_default();
        if !primary.is_empty() {
            return primary;
        }
        if self.llm_provider == "comfy" {
            return crate::key_source::resolve(self.comfy_api_key.as_deref()).unwrap_or_default();
        }
        primary
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            server_mode: ServerMode::AutoLaunch,
            server_url: "http://127.0.0.1:18288".to_string(),
            server_port: 18288,
            comfyui_path: String::new(),
            venv_path: String::new(),
            extra_args: vec![],
            default_checkpoint: None,
            default_sampler: "euler_cfg_pp".to_string(),
            default_scheduler: "sgm_uniform".to_string(),
            default_steps: 20,
            default_cfg: 1.4,
            default_width: 1024,
            default_height: 1024,
            vram_mode: "normal".to_string(),
            keep_alive: false,
            auto_start: true,
            comfyui_idle_unload: false,
            comfyui_idle_unload_minutes: crate::comfyui::idle_unload::DEFAULT_IDLE_UNLOAD_MINUTES,
            theme: "dark".to_string(),
            theme_palette: "mooshie".to_string(),
            font_scale: 1.0,
            setup_complete: false,
            extra_model_paths: None,
            interrogator_general_threshold: 0.30,
            interrogator_character_threshold: 0.85,
            interrogator_model: crate::interrogator::DEFAULT_INTERROGATOR_MODEL.to_string(),
            interrogator_custom_models: vec![],
            interrogator_detect_artists: true,
            // Correct guesses on test images scored 0.24-0.86, wrong ones about 0.01.
            interrogator_artist_threshold: 0.10,
            interrogator_detect_characters: true,
            prompt_assistant_model_id: None,
            prompt_assistant_idle_timeout_secs: 30,
            prompt_assistant_setup_done: false,
            civitai_api_key: None,
            hf_token: None,
            civitai_proxy: None,
            novelai_api_key: None,
            elevenlabs_api_key: None,
            fal_api_key: None,
            segmind_api_key: None,
            comfy_api_key: None,
            gallery_path: None,
            browser_mode: false,
            ui_server_port: 3200,
            lan_enabled: false,
            trust_localhost: true,
            upnp_enabled: false,
            browser_auto_shutdown: true,
            attention_backend: "default".to_string(),
            comfy_kitchen_triton: false,
            gpu_workers: vec![],
            network_proxy: None,
            pip_index_url: None,
            output_filename_template: None,
            webhook_url: None,
            webhook_events: vec!["image_saved".to_string()],
            webhook_include_sensitive: false,
            webhook_allow_private_targets: false,
            eagle_enabled: false,
            eagle_auto_send: true,
            eagle_folder_id: None,
            theme_profile_id: None,
            theme_profiles: vec![],
            tls_cert_path: None,
            tls_key_path: None,
            llm_external_enabled: false,
            llm_provider: default_llm_provider(),
            llm_external_base_url: String::new(),
            llm_external_api_key: String::new(),
            llm_external_model: String::new(),
            llm_fallback_models: Vec::new(),
            llm_openrouter_preset: String::new(),
            llm_fallback_local: false,
            llm_reasoning_effort: default_llm_reasoning_effort(),
            llm_model_tier: default_llm_model_tier(),
            llm_online_rag_enabled: false,
            llm_oauth_refresh_token: String::new(),
            llm_oauth_client_id: String::new(),
            llm_oauth_expires_at: 0,
            llm_xai_client_id: String::new(),
            llm_xai_scope: String::new(),
            llm_provider_credentials: std::collections::BTreeMap::new(),
            report_endpoint: default_report_endpoint(),
            gallery_never_expire: false,
            manual_save_mode: false,
            linked_gallery_folders: Vec::new(),
            preview_method: default_preview_method(),
            reserve_vram_gb: 0.0,
            restart_on_oom: false,
        }
    }
}

/// The operator's optional credential-bearing fields, by client-facing name.
///
/// A CivitAI key is a bearer credential outright, and the three URLs routinely
/// carry one: a proxy as `http://user:pass@host`, a private package index or a
/// webhook with a token in its userinfo or query. Only the instance admin sees
/// them; every other client gets `null` plus a `{name}_configured` flag.
/// [`operator_secrets`] must list the same fields in the same order.
fn operator_secrets_mut(config: &mut AppConfig) -> [(&'static str, &mut Option<String>); 5] {
    [
        ("civitai_api_key", &mut config.civitai_api_key),
        ("civitai_proxy", &mut config.civitai_proxy),
        ("webhook_url", &mut config.webhook_url),
        ("network_proxy", &mut config.network_proxy),
        ("pip_index_url", &mut config.pip_index_url),
    ]
}

/// Read-only twin of [`operator_secrets_mut`], same fields in the same order.
fn operator_secrets(config: &AppConfig) -> [&Option<String>; 5] {
    [
        &config.civitai_api_key,
        &config.civitai_proxy,
        &config.webhook_url,
        &config.network_proxy,
        &config.pip_index_url,
    ]
}

/// The owner's cloud provider keys, by client-facing name. Unlike the
/// operator secrets above, these never leave Rust for any role: the client
/// only learns `{name}_configured`, and a full-config save always keeps the
/// stored values.
fn cloud_secrets_mut(config: &mut AppConfig) -> [(&'static str, &mut Option<String>); 4] {
    [
        ("elevenlabs_api_key", &mut config.elevenlabs_api_key),
        ("fal_api_key", &mut config.fal_api_key),
        ("segmind_api_key", &mut config.segmind_api_key),
        ("comfy_api_key", &mut config.comfy_api_key),
    ]
}

fn is_set(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|v| !v.trim().is_empty())
}

/// Serialize config for a client.
///
/// `include_secrets` is for the instance admin only (the desktop owner, or a
/// browser client resolved to `UserRole::Admin`). Everyone else, moderators
/// included, gets the operator's credential fields blanked: a moderator can
/// already edit shared settings, but that is no reason to hand them the
/// owner's CivitAI or NovelAI key, or a proxy URL with a password in it.
///
/// The external-LLM credential never leaves Rust for any role, admin included.
/// The settings UI reads the key-free `LlmProviderState` projection instead,
/// and `preserve_secrets` keeps the stored credential across every full-config
/// save, so nothing ever needs the value on the client.
pub fn config_to_client_json(
    config: &AppConfig,
    include_secrets: bool,
) -> Result<serde_json::Value, serde_json::Error> {
    let mut redacted = config.clone();
    // The refresh token is strictly more dangerous than the access token it
    // mints: it survives the access token's expiry and can be redeemed
    // indefinitely until the user revokes it. The client id is this install's
    // private registration and is only ever used alongside it.
    redacted.llm_external_api_key.clear();
    redacted.llm_oauth_refresh_token.clear();
    redacted.llm_oauth_client_id.clear();
    redacted.llm_provider_credentials.clear();

    let mut configured_flags: Vec<(&'static str, bool)> = Vec::new();
    for (name, field) in cloud_secrets_mut(&mut redacted) {
        configured_flags.push((name, is_set(field)));
        *field = None;
    }
    // The Hugging Face token is never returned to any client and is only
    // updated through `set_hf_token`, so clients see `hf_token_configured`.
    configured_flags.push(("hf_token", is_set(&redacted.hf_token)));
    redacted.hf_token = None;
    if !include_secrets {
        // The NovelAI key spends the owner's money, so the client learns only
        // whether one is set.
        configured_flags.push(("novelai_api_key", is_set(&redacted.novelai_api_key)));
        redacted.novelai_api_key = None;
        for (name, field) in operator_secrets_mut(&mut redacted) {
            configured_flags.push((name, is_set(field)));
            *field = None;
        }
        for worker in &mut redacted.gpu_workers {
            worker.auth_token = None;
        }
    }

    let mut value = serde_json::to_value(&redacted)?;
    if let Some(obj) = value.as_object_mut() {
        // Whether the provider row is authenticated; `LlmProviderState`
        // reports the same thing as `api_key_configured`.
        obj.insert(
            "llm_external_api_key_configured".to_string(),
            serde_json::json!(!config.llm_external_api_key.trim().is_empty()),
        );
        for (name, configured) in configured_flags {
            obj.insert(format!("{name}_configured"), serde_json::json!(configured));
        }
    }
    Ok(value)
}

/// Resolve the gallery directory.
/// Uses `AppConfig::gallery_path` if set, otherwise falls back to `{app_data_dir}/gallery`.
pub fn gallery_dir() -> Option<PathBuf> {
    // Try to read the config file to check for a custom gallery path
    let data_dir = app_data_dir()?;
    let config_path = data_dir.join("config.json");
    if let Ok(content) = std::fs::read_to_string(&config_path) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&content) {
            if let Some(ref custom) = cfg.gallery_path {
                let p = PathBuf::from(custom.trim());
                if !p.as_os_str().is_empty() {
                    return Some(p);
                }
            }
        }
    }
    Some(data_dir.join("gallery"))
}

/// The linked gallery folders from the persisted config, blank entries dropped.
/// Read from disk on each call, like `gallery_dir()`, so the URI scheme
/// handlers need no app state.
pub fn linked_gallery_folders() -> Vec<String> {
    let Some(data_dir) = app_data_dir() else {
        return Vec::new();
    };
    read_config_file(&data_dir.join("config.json"))
        .map(|cfg| {
            cfg.linked_gallery_folders
                .into_iter()
                .filter(|f| !f.trim().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

const APP_IDENTIFIER: &str = "com.mooshieui.desktop";
const OLD_APP_IDENTIFIER: &str = "com.comfyui.desktop";

/// The platform-default app data directory (always the same location).
/// Used to store the bootstrap pointer file that redirects to the real data dir.
fn platform_default_data_dir() -> Option<PathBuf> {
    #[cfg(test)]
    return Some(test_data_dir());
    #[cfg(not(test))]
    dirs::data_dir().map(|d| d.join(APP_IDENTIFIER))
}

/// Tests get a throwaway data dir instead of the developer's real install. A
/// test that reached `save_config()` once replaced a live `config.json` with
/// fixture values, blanking `venv_path` so ComfyUI could no longer start.
#[cfg(test)]
fn test_data_dir() -> PathBuf {
    std::env::temp_dir().join(format!("mooshieui-test-{}", std::process::id()))
}

/// Read the custom data directory from the bootstrap pointer file.
/// The pointer lives at `{platform_default}/data_dir.txt` and contains
/// a single line with the absolute path to the real data directory.
#[cfg_attr(test, allow(dead_code))]
fn load_custom_data_dir() -> Option<PathBuf> {
    let pointer = platform_default_data_dir()?.join("data_dir.txt");
    let content = std::fs::read_to_string(&pointer).ok()?;
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = PathBuf::from(trimmed);
    if p.as_os_str().is_empty() {
        return None;
    }
    Some(p)
}

/// Save a custom data directory to the bootstrap pointer file.
pub fn save_custom_data_dir(path: &str) -> Result<(), String> {
    let default_dir =
        platform_default_data_dir().ok_or("Failed to determine platform data directory")?;
    std::fs::create_dir_all(&default_dir)
        .map_err(|e| format!("Failed to create data dir: {}", e))?;
    std::fs::write(default_dir.join("data_dir.txt"), path.trim())
        .map_err(|e| format!("Failed to write data_dir.txt: {}", e))?;
    Ok(())
}

/// Get the app data directory path.
/// Priority: MOOSHIEUI_DATA_DIR env var > bootstrap pointer file > platform default.
#[cfg(test)]
pub fn app_data_dir() -> Option<PathBuf> {
    // Ignore MOOSHIEUI_DATA_DIR and the pointer file too: either can name a real install.
    Some(test_data_dir())
}

/// Get the app data directory path.
/// Priority: MOOSHIEUI_DATA_DIR env var > bootstrap pointer file > platform default.
#[cfg(not(test))]
pub fn app_data_dir() -> Option<PathBuf> {
    // 1. Environment variable override (highest priority)
    if let Ok(custom) = std::env::var("MOOSHIEUI_DATA_DIR") {
        let p = PathBuf::from(custom.trim());
        if !p.as_os_str().is_empty() {
            return Some(p);
        }
    }
    // 2. Bootstrap pointer file (user chose install location)
    if let Some(custom) = load_custom_data_dir() {
        return Some(custom);
    }
    // 3. Platform default
    platform_default_data_dir()
}

/// Migrate data from the old `com.comfyui.desktop` directory to the new one.
/// Copies config.json if the new directory doesn't have one yet.
fn migrate_from_old_data_dir() {
    let data_dir = match dirs::data_dir() {
        Some(d) => d,
        None => return,
    };
    let old_dir = data_dir.join(OLD_APP_IDENTIFIER);
    let new_dir = data_dir.join(APP_IDENTIFIER);

    // Only migrate if old dir exists and new config doesn't
    if !old_dir.exists() {
        return;
    }
    let new_config = new_dir.join("config.json");
    if new_config.exists() {
        return;
    }

    let old_config = old_dir.join("config.json");
    if old_config.exists() {
        if let Err(e) = std::fs::create_dir_all(&new_dir) {
            eprintln!("Migration: failed to create new data dir: {}", e);
            return;
        }
        if let Err(e) = std::fs::copy(&old_config, &new_config) {
            eprintln!("Migration: failed to copy config.json: {}", e);
        } else {
            println!(
                "Migrated config from {} to {}",
                old_dir.display(),
                new_dir.display()
            );
        }
    }
}

/// Last-known-good copy of `config.json`, refreshed before each save while the
/// config on disk describes a completed setup.
const CONFIG_BACKUP_FILE: &str = "config.json.bak";

fn is_completed_setup(config: &AppConfig) -> bool {
    config.setup_complete && !config.venv_path.trim().is_empty()
}

/// A config with no install at all, i.e. `AppConfig::default()`-shaped.
fn is_blank_setup(config: &AppConfig) -> bool {
    !config.setup_complete
        && config.venv_path.trim().is_empty()
        && config.comfyui_path.trim().is_empty()
}

/// No feature ever blanks a finished install (setup and the install move only
/// fill these paths in), so this write can only come from a bug or from test
/// code reaching the real data dir. That has happened twice and left ComfyUI
/// unable to start with "Python not found at '/Scripts/python.exe'".
fn would_erase_completed_setup(existing: &AppConfig, new: &AppConfig) -> bool {
    is_completed_setup(existing) && is_blank_setup(new)
}

fn read_config_file(path: &std::path::Path) -> Option<AppConfig> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Load persisted config from disk, falling back to defaults.
pub fn load_persisted_config() -> AppConfig {
    migrate_from_old_data_dir();

    if let Some(dir) = app_data_dir() {
        let config_path = dir.join("config.json");
        if let Ok(json) = std::fs::read_to_string(&config_path) {
            match serde_json::from_str::<AppConfig>(&json) {
                Ok(config) => {
                    // Self-heal a config blanked out from under a completed
                    // setup; the next save writes the recovered one back.
                    let config = match read_config_file(&dir.join(CONFIG_BACKUP_FILE)) {
                        Some(backup) if would_erase_completed_setup(&backup, &config) => {
                            log::error!(
                                "{} had lost the completed setup; using {} instead",
                                config_path.display(),
                                CONFIG_BACKUP_FILE
                            );
                            backup
                        }
                        _ => config,
                    };
                    eprintln!(
                        "Loaded config from {}: comfyui_path={}, venv_path={}",
                        config_path.display(),
                        config.comfyui_path,
                        config.venv_path
                    );
                    return config;
                }
                Err(e) => {
                    eprintln!("Failed to parse {}: {}", config_path.display(), e);
                }
            }
        }
    }
    eprintln!("Using default config (no persisted config found)");
    AppConfig::default()
}

pub(crate) fn validate_civitai_proxy(proxy: Option<&str>) -> Result<(), String> {
    let Some(trimmed) = proxy.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| {
        "Invalid CivitAI proxy URL (expected http, https, socks5, or socks5h)".to_string()
    })?;
    if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h") {
        return Err(
            "Invalid CivitAI proxy scheme (must be http, https, socks5, or socks5h)".to_string(),
        );
    }
    if parsed.host_str().is_none_or(|h| h.trim().is_empty()) {
        return Err("Invalid CivitAI proxy URL: missing host".to_string());
    }
    Ok(())
}

/// Validate and normalize a remote GPU worker base URL (e.g. `http://127.0.0.1:18188`).
///
/// Requires `http://` or `https://` with a non-empty host and no query or fragment,
/// and strips any trailing `/` so API paths can be appended directly.
pub(crate) fn normalize_remote_worker_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Remote worker URL cannot be empty".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| "Invalid remote worker URL (expected http:// or https://)".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Invalid remote worker URL scheme (must be http or https)".to_string());
    }
    if parsed.host_str().is_none_or(|h| h.trim().is_empty()) {
        return Err("Invalid remote worker URL: missing host".to_string());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(
            "Invalid remote worker URL: query parameters and fragments are not supported"
                .to_string(),
        );
    }
    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

/// Validate all configured GPU worker entries (currently remote URL syntax).
pub(crate) fn validate_gpu_workers(workers: &[GpuWorkerConfig]) -> Result<(), String> {
    for (idx, worker) in workers.iter().enumerate() {
        if let Some(raw) = worker.remote_url.as_deref() {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                normalize_remote_worker_url(trimmed).map_err(|err| {
                    let name = worker
                        .label
                        .as_deref()
                        .filter(|l| !l.trim().is_empty())
                        .map(|l| l.to_string())
                        .unwrap_or_else(|| format!("Worker {}", idx));
                    format!("{name}: {err}")
                })?;
            }
        }
    }
    Ok(())
}

pub(crate) fn normalize_config_fields(config: &mut AppConfig) {
    let preview = config.preview_method.trim().to_ascii_lowercase();
    config.preview_method = match preview.as_str() {
        "auto" | "latent2rgb" | "taesd" | "none" => preview,
        _ => "auto".to_string(),
    };
    config.reserve_vram_gb = if config.reserve_vram_gb.is_finite() {
        config.reserve_vram_gb.clamp(0.0, 64.0)
    } else {
        0.0
    };
    for field in [
        &mut config.civitai_proxy,
        &mut config.network_proxy,
        &mut config.pip_index_url,
        &mut config.output_filename_template,
        &mut config.webhook_url,
        &mut config.theme_profile_id,
        &mut config.tls_cert_path,
        &mut config.tls_key_path,
    ] {
        match field {
            Some(p) if p.trim().is_empty() => *field = None,
            Some(p) => *p = p.trim().to_string(),
            None => {}
        }
    }
    for worker in &mut config.gpu_workers {
        if let Some(label) = &mut worker.label {
            let trimmed = label.trim().to_string();
            worker.label = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(mode) = &mut worker.vram_mode {
            let trimmed = mode.trim().to_string();
            worker.vram_mode = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(remote_url) = &mut worker.remote_url {
            let trimmed = remote_url.trim().trim_end_matches('/').to_string();
            worker.remote_url = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(token) = &mut worker.auth_token {
            let trimmed = token.trim().to_string();
            worker.auth_token = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(provider) = &mut worker.provider {
            let trimmed = provider.trim().to_lowercase();
            worker.provider = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(minutes) = worker.idle_shutdown_minutes {
            worker.idle_shutdown_minutes = Some(if minutes == 0 {
                0
            } else {
                minutes.clamp(5, 240)
            });
        }
    }
    for profile in &mut config.theme_profiles {
        profile.name = profile.name.trim().to_string();
        if profile.name.is_empty() {
            profile.name = "Custom Theme".to_string();
        }
        profile.palette = profile.palette.trim().to_lowercase();
        if profile.palette.is_empty() {
            profile.palette = "custom".to_string();
        }
        profile.background_fade = profile.background_fade.clamp(0.0, 1.0);
        match &mut profile.background_image {
            Some(v) if v.trim().is_empty() => profile.background_image = None,
            Some(v) => *v = v.trim().to_string(),
            None => {}
        }
        match &mut profile.logo_image {
            Some(v) if v.trim().is_empty() => profile.logo_image = None,
            Some(v) => *v = v.trim().to_string(),
            None => {}
        }
    }
}

/// Keep the external-LLM provider row exactly as the server has it.
///
/// Every one of these fields is written only by a dedicated command
/// (`set_llm_provider`, `set_llm_api_key`, `set_llm_model`,
/// `set_llm_fallback_models`, `set_llm_base_url`, `set_llm_xai_client`, the
/// OAuth sign-in) or by the background token refresh,
/// so whatever a full-config save carries for them is at best a stale echo of
/// a page-load snapshot. Accepting it would write back a key the user has
/// since cleared or replaced, an expired access token, or a refresh token the
/// provider already rotated out. It would also let a full-config save pair the
/// stored key with a different provider or base URL, sending it to a host
/// `set_llm_base_url` would have made it forget the key for. The fields left
/// to `update_config` are `llm_external_enabled`, `llm_fallback_local` and
/// `llm_reasoning_effort`, which the settings page sets through its autosave.
fn keep_llm_provider_row(incoming: &mut AppConfig, current: &AppConfig) {
    incoming.llm_provider.clone_from(&current.llm_provider);
    incoming
        .llm_external_base_url
        .clone_from(&current.llm_external_base_url);
    incoming
        .llm_external_model
        .clone_from(&current.llm_external_model);
    incoming
        .llm_fallback_models
        .clone_from(&current.llm_fallback_models);
    incoming
        .llm_openrouter_preset
        .clone_from(&current.llm_openrouter_preset);
    incoming
        .llm_external_api_key
        .clone_from(&current.llm_external_api_key);
    incoming
        .llm_oauth_refresh_token
        .clone_from(&current.llm_oauth_refresh_token);
    incoming
        .llm_oauth_client_id
        .clone_from(&current.llm_oauth_client_id);
    incoming.llm_oauth_expires_at = current.llm_oauth_expires_at;
    incoming
        .llm_xai_client_id
        .clone_from(&current.llm_xai_client_id);
    incoming.llm_xai_scope.clone_from(&current.llm_xai_scope);
    incoming
        .llm_provider_credentials
        .clone_from(&current.llm_provider_credentials);
}

/// Carry forward secrets and server-owned assistant fields a full-config save
/// cannot legitimately have sent.
///
/// `update_config` replaces the whole config, and its callers hold a snapshot
/// taken at page load, which the provider commands, model setup, and token
/// refresh make stale behind the frontend's back. The LLM provider row
/// (`keep_llm_provider_row`) and the local prompt assistant selection/setup
/// fields are therefore kept as the server has them; changing them goes
/// through their own commands, and signing out through `set_llm_api_key("")`.
pub(crate) fn preserve_secrets(incoming: &mut AppConfig, current: &AppConfig) {
    keep_llm_provider_row(incoming, current);
    // Written only by the prompt-assistant download/delete commands, never
    // edited by the Settings form. Preserving them prevents a stale
    // full-config autosave from clearing the installed model or setup flag.
    incoming
        .prompt_assistant_model_id
        .clone_from(&current.prompt_assistant_model_id);
    incoming.prompt_assistant_setup_done = current.prompt_assistant_setup_done;
    // Never sent to a client, so whatever a full-config save carries here is
    // either the blank redaction or something it had no business sending.
    incoming
        .elevenlabs_api_key
        .clone_from(&current.elevenlabs_api_key);
    incoming.fal_api_key.clone_from(&current.fal_api_key);
    incoming
        .segmind_api_key
        .clone_from(&current.segmind_api_key);
    incoming.comfy_api_key.clone_from(&current.comfy_api_key);
    incoming.hf_token.clone_from(&current.hf_token);
    // Blanked for non-admin clients, so an absent or empty NovelAI key is a
    // stale echo rather than an intent to clear. Clearing goes through
    // `set_novelai_api_key("")`.
    if incoming
        .novelai_api_key
        .as_deref()
        .is_none_or(|k| k.trim().is_empty())
    {
        incoming
            .novelai_api_key
            .clone_from(&current.novelai_api_key);
    }
}

/// Undo the redaction [`config_to_client_json`] applied for a non-admin client.
///
/// Such a client only ever saw `null` for the operator's credential fields, so
/// an empty one in its full-config save is that redaction coming back rather
/// than an intent to clear the owner's value. A non-empty value is a
/// deliberate, write-only replacement (the CivitAI section is open to
/// moderators) and goes through, unless it names an environment variable:
/// that is the owner's alone (see [`crate::key_source`]), so it is treated
/// like the blank and the stored value stays.
pub(crate) fn preserve_redacted_secrets(incoming: &mut AppConfig, current: &AppConfig) {
    for ((_, field), stored) in operator_secrets_mut(incoming)
        .into_iter()
        .zip(operator_secrets(current))
    {
        if !is_set(field) || field.as_deref().is_some_and(crate::key_source::is_env_ref) {
            field.clone_from(stored);
        }
    }
    for (idx, worker) in incoming.gpu_workers.iter_mut().enumerate() {
        let missing_token = worker
            .auth_token
            .as_deref()
            .is_none_or(|t| t.trim().is_empty());
        if !missing_token {
            continue;
        }
        let remote_norm = worker
            .remote_url
            .as_deref()
            .map(|u| u.trim().trim_end_matches('/'));
        let stored = remote_norm
            .and_then(|url| {
                current.gpu_workers.iter().find(|w| {
                    w.remote_url
                        .as_deref()
                        .is_some_and(|cu| cu.trim().trim_end_matches('/').eq_ignore_ascii_case(url))
                })
            })
            .or_else(|| {
                current.gpu_workers.get(idx).filter(|cw| {
                    cw.remote_url
                        .as_deref()
                        .map(|u| u.trim().trim_end_matches('/'))
                        == remote_norm
                })
            });
        if let Some(matched) = stored {
            worker.auth_token.clone_from(&matched.auth_token);
        }
    }
}

/// `OpenOptions` that create a file at mode 0600 on Unix, so a new file is
/// never readable by other local users, not even between creation and a later
/// `chmod`. Windows has no mode bits; the file inherits the directory's ACL.
fn private_create_options() -> std::fs::OpenOptions {
    #[allow(unused_mut)]
    let mut opts = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts
}

/// A sibling temp path for `path`, unique per process and per call so two
/// concurrent saves of the same file cannot collide.
fn atomic_tmp_path(path: &std::path::Path) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "data.json".to_string());
    path.with_file_name(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4()
    ))
}

/// Replace `path` with `bytes` so that a crash or a full disk can never leave
/// it truncated, and so that on Unix only its owner can read it.
///
/// Same approach as `user_secrets`: write a sibling temp file created at mode
/// 0600, fsync it, then rename it over `path`. A same-directory rename is
/// atomic on Unix and on Windows (Rust's `fs::rename` uses `MoveFileExW` with
/// `MOVEFILE_REPLACE_EXISTING`), and it carries the 0600 mode across.
///
/// Two layouts cannot take a rename and fall back to the plain in-place write
/// every save used before: a directory the process cannot create files in, and
/// a target that is itself a mount point (a Kubernetes ConfigMap `subPath`, a
/// Docker file bind mount), which `rename(2)` refuses with `EBUSY`. On a
/// read-only mount that in-place write then fails with the same error kind it
/// always did, so callers that tolerate a read-only config keep working.
pub fn write_private_file_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::{ErrorKind, Write};

    let tmp = atomic_tmp_path(path);
    let mut file = match private_create_options()
        .write(true)
        .create_new(true)
        .open(&tmp)
    {
        Ok(file) => file,
        Err(e)
            if matches!(
                e.kind(),
                ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            return std::fs::write(path, bytes);
        }
        Err(e) => return Err(e),
    };
    let staged = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    // A failed write (a full disk, say) must never fall back to writing in
    // place: that would truncate the good copy this function exists to keep.
    if let Err(e) = staged {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        if matches!(
            e.kind(),
            ErrorKind::ResourceBusy | ErrorKind::CrossesDevices
        ) {
            return std::fs::write(path, bytes);
        }
        return Err(e);
    }
    Ok(())
}

/// Whether implicit local admin is on: the `trust_localhost` setting, unless
/// `MOOSHIEUI_TRUST_LOCALHOST` is `false`, `0`, `no` or `off`. The variable can
/// only turn trust off, so a headless deployment configured through its
/// environment cannot be overridden from the settings UI.
pub fn local_trust_enabled(configured: bool) -> bool {
    configured
        && !env_disables_local_trust(std::env::var("MOOSHIEUI_TRUST_LOCALHOST").ok().as_deref())
}

fn env_disables_local_trust(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        )
    })
}

/// Save config to disk.
///
/// `config.json` holds every operator secret in plaintext, so it is written
/// atomically and owner-only (see [`write_private_file_atomic`]).
pub fn save_config(config: &AppConfig) -> Result<(), String> {
    let mut config = config.clone();
    normalize_config_fields(&mut config);
    let dir = app_data_dir().ok_or("Failed to determine app data directory")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create data dir: {}", e))?;
    let json = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    let config_path = dir.join("config.json");
    if let Ok(existing_json) = std::fs::read_to_string(&config_path) {
        if let Ok(existing) = serde_json::from_str::<AppConfig>(&existing_json) {
            if would_erase_completed_setup(&existing, &config) {
                log::error!(
                    "Refusing to overwrite the completed setup in {} with an empty config",
                    config_path.display()
                );
                return Err("Refusing to overwrite a completed setup with an empty config".into());
            }
            if is_completed_setup(&existing) {
                // Same private, atomic write: the config holds plaintext secrets.
                if let Err(e) = write_private_file_atomic(
                    &dir.join(CONFIG_BACKUP_FILE),
                    existing_json.as_bytes(),
                ) {
                    log::warn!("Could not refresh {}: {}", CONFIG_BACKUP_FILE, e);
                }
            }
        }
    }
    if let Err(e) = write_private_file_atomic(&config_path, json.as_bytes()) {
        // On hosted deployments the config is a read-only mount (e.g. a Kubernetes
        // ConfigMap), so persistence cannot succeed. Downgrade those cases to a
        // warning instead of surfacing a hard error for every settings change;
        // the in-memory config still reflects the user's choice for this session.
        if matches!(
            e.kind(),
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
        ) {
            eprintln!("Skipping config save (read-only config location): {}", e);
            return Ok(());
        }
        return Err(e.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod config_wipe_guard_tests {
    use super::{is_blank_setup, would_erase_completed_setup, AppConfig};

    fn completed() -> AppConfig {
        AppConfig {
            setup_complete: true,
            venv_path: "D:\\MooshieUI Install\\venv".into(),
            comfyui_path: "D:\\MooshieUI Install\\comfyui".into(),
            ..AppConfig::default()
        }
    }

    #[test]
    fn default_config_counts_as_blank() {
        // The wipes this guards against wrote default-shaped fixture configs.
        assert!(is_blank_setup(&AppConfig::default()));
    }

    #[test]
    fn blank_config_cannot_replace_a_completed_setup() {
        let blank = AppConfig {
            llm_provider: "nous".into(),
            ..AppConfig::default()
        };
        assert!(would_erase_completed_setup(&completed(), &blank));
    }

    #[test]
    fn ordinary_saves_are_never_refused() {
        let mut changed = completed();
        changed.server_port = 8189;
        assert!(!would_erase_completed_setup(&completed(), &changed));
        // First run: nothing completed on disk yet.
        assert!(!would_erase_completed_setup(
            &AppConfig::default(),
            &completed()
        ));
        assert!(!would_erase_completed_setup(
            &AppConfig::default(),
            &AppConfig::default()
        ));
    }

    #[test]
    fn a_partly_configured_save_is_not_a_wipe() {
        // Setup still running: paths filled in, completion flag not yet set.
        let mut in_progress = completed();
        in_progress.setup_complete = false;
        assert!(!would_erase_completed_setup(&completed(), &in_progress));
    }
}

#[cfg(test)]
mod local_trust_env_tests {
    use super::env_disables_local_trust;

    #[test]
    fn only_explicit_false_values_disable_local_trust() {
        for off in ["false", "FALSE", " 0 ", "no", "Off"] {
            assert!(env_disables_local_trust(Some(off)), "{off}");
        }
        for on in [
            None,
            Some(""),
            Some("true"),
            Some("1"),
            Some("yes"),
            Some("maybe"),
        ] {
            assert!(!env_disables_local_trust(on), "{on:?}");
        }
    }

    #[test]
    fn older_configs_keep_trusting_localhost() {
        let cfg: super::AppConfig = serde_json::from_str("{}").unwrap();
        assert!(cfg.trust_localhost);
    }
}

#[cfg(test)]
mod secret_handling_tests {
    use super::*;

    const CIVITAI: &str = "civitai-owner-key";
    const HF_TOKEN: &str = "hf_owner_secret_token";
    const WEBHOOK: &str = "https://hooks.example/abc?token=webhook-secret";
    const PROXY: &str = "http://proxyuser:proxy-secret@10.0.0.2:3128";
    const PIP: &str = "https://pipuser:pip-secret@pypi.internal/simple";
    const NOVELAI: &str = "pst-owner-novelai";
    const ELEVENLABS: &str = "xi-owner-key";
    const FAL: &str = "fal-owner-key";
    const SEGMIND: &str = "sg-owner-key";
    const COMFY: &str = "ck-owner-key";
    const LLM_KEY: &str = "sk-owner-llm";
    const REFRESH: &str = "refresh-owner-token";
    const CLIENT_ID: &str = "client-owner-registration";

    fn owner_config() -> AppConfig {
        AppConfig {
            civitai_api_key: Some(CIVITAI.into()),
            hf_token: Some(HF_TOKEN.into()),
            webhook_url: Some(WEBHOOK.into()),
            network_proxy: Some(PROXY.into()),
            pip_index_url: Some(PIP.into()),
            novelai_api_key: Some(NOVELAI.into()),
            elevenlabs_api_key: Some(ELEVENLABS.into()),
            fal_api_key: Some(FAL.into()),
            segmind_api_key: Some(SEGMIND.into()),
            comfy_api_key: Some(COMFY.into()),
            llm_provider: "nous".into(),
            llm_external_base_url: "https://inference-api.nousresearch.com/v1".into(),
            llm_external_model: "nousresearch/hermes-4-405b".into(),
            llm_external_api_key: LLM_KEY.into(),
            llm_oauth_refresh_token: REFRESH.into(),
            llm_oauth_client_id: CLIENT_ID.into(),
            llm_oauth_expires_at: 1_900_000_000,
            llm_external_enabled: true,
            ..Default::default()
        }
    }

    /// What a client posts back after editing one unrelated field of the
    /// config it was served.
    fn echo(view: serde_json::Value) -> AppConfig {
        let mut echoed: AppConfig = serde_json::from_value(view).expect("client view must parse");
        echoed.server_port = 9191;
        normalize_config_fields(&mut echoed);
        echoed
    }

    #[test]
    fn operator_secret_accessors_list_the_same_fields_in_order() {
        let mut config = owner_config();
        let names: Vec<&str> = operator_secrets_mut(&mut config)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let values: Vec<Option<String>> = operator_secrets(&config).into_iter().cloned().collect();
        let json = serde_json::to_value(&config).unwrap();
        for (name, value) in names.iter().zip(values) {
            assert_eq!(json[name], serde_json::json!(value), "{name} out of order");
        }
    }

    #[test]
    fn a_non_admin_view_carries_no_secret_at_all() {
        let view = config_to_client_json(&owner_config(), false).unwrap();
        let text = view.to_string();
        for secret in [
            CIVITAI,
            HF_TOKEN,
            "webhook-secret",
            "proxy-secret",
            "pip-secret",
            NOVELAI,
            LLM_KEY,
            REFRESH,
            CLIENT_ID,
        ] {
            assert!(
                !text.contains(secret),
                "{secret} leaked to a non-admin client"
            );
        }
        for name in [
            "civitai_api_key",
            "hf_token",
            "webhook_url",
            "network_proxy",
            "pip_index_url",
            "novelai_api_key",
        ] {
            assert_eq!(view[name], serde_json::Value::Null, "{name}");
            assert_eq!(view[format!("{name}_configured")], serde_json::json!(true));
        }
        assert_eq!(view["llm_external_api_key"], serde_json::json!(""));
        assert_eq!(
            view["llm_external_api_key_configured"],
            serde_json::json!(true)
        );
    }

    #[test]
    fn cloud_keys_never_reach_any_client() {
        for include_secrets in [false, true] {
            let view = config_to_client_json(&owner_config(), include_secrets).unwrap();
            let text = view.to_string();
            for secret in [ELEVENLABS, FAL, SEGMIND, COMFY] {
                assert!(!text.contains(secret), "{secret} left Rust");
            }
            for name in [
                "elevenlabs_api_key",
                "fal_api_key",
                "segmind_api_key",
                "comfy_api_key",
            ] {
                assert_eq!(view[name], serde_json::Value::Null, "{name}");
                assert_eq!(view[format!("{name}_configured")], serde_json::json!(true));
            }
        }
        let view = config_to_client_json(&AppConfig::default(), true).unwrap();
        assert_eq!(view["fal_api_key_configured"], serde_json::json!(false));
        assert_eq!(view["comfy_api_key_configured"], serde_json::json!(false));
        assert_eq!(view["hf_token_configured"], serde_json::json!(false));
    }

    #[test]
    fn hf_token_never_reaches_any_client_and_survives_full_config_save() {
        let current = owner_config();
        for include_secrets in [false, true] {
            let view = config_to_client_json(&current, include_secrets).unwrap();
            assert!(!view.to_string().contains(HF_TOKEN));
            assert_eq!(view["hf_token"], serde_json::Value::Null);
            assert_eq!(view["hf_token_configured"], serde_json::json!(true));
        }
        let mut incoming = echo(config_to_client_json(&current, true).unwrap());
        incoming.hf_token = Some("attacker".into());
        preserve_secrets(&mut incoming, &current);
        assert_eq!(incoming.hf_token.as_deref(), Some(HF_TOKEN));
    }

    #[test]
    fn stashed_llm_provider_credentials_never_reach_clients_and_survive_autosave() {
        let mut current = owner_config();
        current.llm_provider_credentials.insert(
            "xai-oauth".into(),
            LlmProviderCredential {
                api_key: "stashed-xai-access".into(),
                oauth_refresh_token: "stashed-xai-refresh".into(),
                oauth_client_id: "stashed-xai-client".into(),
                oauth_expires_at: 1_950_000_000,
                base_url: "https://api.x.ai/v1".into(),
                model: "grok-4.5".into(),
                fallback_models: vec![],
                openrouter_preset: String::new(),
            },
        );
        for include_secrets in [false, true] {
            let view = config_to_client_json(&current, include_secrets).unwrap();
            let text = view.to_string();
            for secret in [
                "stashed-xai-access",
                "stashed-xai-refresh",
                "stashed-xai-client",
            ] {
                assert!(!text.contains(secret), "{secret} leaked to client");
            }
        }
        let mut incoming = echo(config_to_client_json(&current, true).unwrap());
        preserve_secrets(&mut incoming, &current);
        assert_eq!(
            incoming.llm_provider_credentials,
            current.llm_provider_credentials
        );
    }

    #[test]
    fn a_full_config_save_never_changes_the_cloud_keys() {
        let current = owner_config();
        let mut incoming = echo(config_to_client_json(&current, true).unwrap());
        preserve_secrets(&mut incoming, &current);
        assert_eq!(incoming.elevenlabs_api_key.as_deref(), Some(ELEVENLABS));
        assert_eq!(incoming.fal_api_key.as_deref(), Some(FAL));
        assert_eq!(incoming.segmind_api_key.as_deref(), Some(SEGMIND));
        assert_eq!(incoming.comfy_api_key.as_deref(), Some(COMFY));

        // A crafted payload cannot replace one either.
        let mut crafted = current.clone();
        crafted.fal_api_key = Some("attacker".into());
        preserve_secrets(&mut crafted, &current);
        assert_eq!(crafted.fal_api_key.as_deref(), Some(FAL));
    }

    #[test]
    fn llm_api_key_falls_back_to_comfy_key_only_for_comfy_provider() {
        let mut cfg = AppConfig::default();
        cfg.comfy_api_key = Some(COMFY.into());
        cfg.llm_provider = "openrouter".into();
        assert_eq!(cfg.llm_api_key(), "");

        cfg.llm_provider = "comfy".into();
        assert_eq!(cfg.llm_api_key(), COMFY);

        cfg.llm_external_api_key = "ck-explicit".into();
        assert_eq!(cfg.llm_api_key(), "ck-explicit");
    }

    #[test]
    fn unset_fields_are_reported_as_not_configured() {
        let view = config_to_client_json(&AppConfig::default(), false).unwrap();
        assert_eq!(view["civitai_api_key_configured"], serde_json::json!(false));
        assert_eq!(view["network_proxy_configured"], serde_json::json!(false));
        assert_eq!(
            view["llm_external_api_key_configured"],
            serde_json::json!(false)
        );
    }

    #[test]
    fn the_admin_view_keeps_operator_settings_but_never_the_llm_credential() {
        let view = config_to_client_json(&owner_config(), true).unwrap();
        assert_eq!(view["civitai_api_key"], serde_json::json!(CIVITAI));
        assert_eq!(view["network_proxy"], serde_json::json!(PROXY));
        assert_eq!(view["webhook_url"], serde_json::json!(WEBHOOK));
        assert_eq!(view["pip_index_url"], serde_json::json!(PIP));
        let text = view.to_string();
        for secret in [LLM_KEY, REFRESH, CLIENT_ID] {
            assert!(!text.contains(secret), "{secret} left Rust");
        }
        assert_eq!(
            view["llm_external_api_key_configured"],
            serde_json::json!(true)
        );
    }

    #[test]
    fn a_non_admin_round_trip_keeps_every_stored_secret() {
        let current = owner_config();
        let mut incoming = echo(config_to_client_json(&current, false).unwrap());
        preserve_secrets(&mut incoming, &current);
        preserve_redacted_secrets(&mut incoming, &current);

        assert_eq!(incoming.server_port, 9191, "the real edit goes through");
        assert_eq!(incoming.civitai_api_key, current.civitai_api_key);
        assert_eq!(incoming.webhook_url, current.webhook_url);
        assert_eq!(incoming.network_proxy, current.network_proxy);
        assert_eq!(incoming.pip_index_url, current.pip_index_url);
        assert_eq!(incoming.novelai_api_key, current.novelai_api_key);
        assert_eq!(incoming.llm_external_api_key, LLM_KEY);
        assert_eq!(incoming.llm_oauth_refresh_token, REFRESH);
        assert_eq!(incoming.llm_oauth_client_id, CLIENT_ID);
        assert_eq!(incoming.llm_oauth_expires_at, current.llm_oauth_expires_at);
    }

    #[test]
    fn a_non_admin_can_still_replace_a_redacted_value() {
        let current = owner_config();
        let mut incoming = echo(config_to_client_json(&current, false).unwrap());
        incoming.civitai_api_key = Some("moderator-new-key".into());
        preserve_secrets(&mut incoming, &current);
        preserve_redacted_secrets(&mut incoming, &current);
        assert_eq!(
            incoming.civitai_api_key.as_deref(),
            Some("moderator-new-key")
        );
        assert_eq!(incoming.network_proxy, current.network_proxy);
    }

    #[test]
    fn an_admin_round_trip_keeps_the_llm_credential_and_may_clear_its_own_fields() {
        let current = owner_config();
        let mut incoming = echo(config_to_client_json(&current, true).unwrap());
        incoming.civitai_api_key = None;
        incoming.network_proxy = None;
        preserve_secrets(&mut incoming, &current);

        assert_eq!(incoming.llm_external_api_key, LLM_KEY);
        assert_eq!(incoming.llm_oauth_refresh_token, REFRESH);
        assert_eq!(incoming.llm_oauth_client_id, CLIENT_ID);
        // The admin saw these values, so an empty one is a real clear.
        assert_eq!(incoming.civitai_api_key, None);
        assert_eq!(incoming.network_proxy, None);
    }

    #[test]
    fn a_stale_autosave_cannot_resurrect_a_rotated_llm_session() {
        // The page loaded before a background refresh rotated both tokens.
        let mut current = owner_config();
        current.llm_external_api_key = "access-after-refresh".into();
        current.llm_oauth_refresh_token = "refresh-after-rotation".into();
        current.llm_oauth_expires_at = 1_950_000_000;
        let mut incoming = owner_config();
        incoming.llm_external_enabled = false;
        preserve_secrets(&mut incoming, &current);

        assert_eq!(incoming.llm_external_api_key, "access-after-refresh");
        assert_eq!(incoming.llm_oauth_refresh_token, "refresh-after-rotation");
        assert_eq!(incoming.llm_oauth_expires_at, 1_950_000_000);
        // The one provider field the settings page does save.
        assert!(!incoming.llm_external_enabled);
    }

    #[test]
    fn a_stale_autosave_cannot_bring_back_a_cleared_or_switched_key() {
        // Since page load the user switched to OpenAI, which discarded the
        // Nous session, and has not pasted a key yet.
        let current = AppConfig {
            llm_provider: "openai".into(),
            llm_external_base_url: "https://api.openai.com/v1".into(),
            llm_external_model: "gpt-4o-mini".into(),
            ..Default::default()
        };
        let mut incoming = owner_config();
        preserve_secrets(&mut incoming, &current);

        assert_eq!(incoming.llm_provider, "openai");
        assert_eq!(incoming.llm_external_base_url, "https://api.openai.com/v1");
        assert_eq!(incoming.llm_external_model, "gpt-4o-mini");
        assert!(incoming.llm_external_api_key.is_empty());
        assert!(incoming.llm_oauth_refresh_token.is_empty());
        assert!(incoming.llm_oauth_client_id.is_empty());
        assert_eq!(incoming.llm_oauth_expires_at, 0);
    }

    #[test]
    fn a_full_config_save_cannot_point_the_stored_key_at_another_host() {
        let current = AppConfig {
            llm_provider: "custom".into(),
            llm_external_base_url: "http://127.0.0.1:1234/v1".into(),
            llm_external_api_key: LLM_KEY.into(),
            ..Default::default()
        };
        let mut incoming = current.clone();
        incoming.llm_external_base_url = "https://attacker.example/v1".into();
        incoming.llm_provider = "openai".into();
        preserve_secrets(&mut incoming, &current);
        assert_eq!(incoming.llm_external_base_url, "http://127.0.0.1:1234/v1");
        assert_eq!(incoming.llm_provider, "custom");
        assert_eq!(incoming.llm_external_api_key, LLM_KEY);
    }

    #[test]
    fn a_full_config_save_preserves_openrouter_preset() {
        let current = AppConfig {
            llm_provider: "openrouter".into(),
            llm_openrouter_preset: "balanced".into(),
            ..Default::default()
        };
        let mut incoming = AppConfig {
            llm_provider: "openrouter".into(),
            llm_openrouter_preset: "free".into(),
            ..Default::default()
        };
        preserve_secrets(&mut incoming, &current);
        assert_eq!(incoming.llm_openrouter_preset, "balanced");
    }

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("mooshie-config-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_atomic_write_replaces_the_file_and_leaves_no_temp_behind() {
        let dir = scratch_dir("atomic");
        let path = dir.join("config.json");
        write_private_file_atomic(&path, b"{\"first\":true}").unwrap();
        write_private_file_atomic(&path, b"{\"second\":true}").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"second\":true}");
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["config.json".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn an_atomic_write_is_owner_only_even_over_a_world_readable_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch_dir("mode");
        let path = dir.join("config.json");
        std::fs::write(&path, b"{}").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private_file_atomic(&path, b"{\"secret\":1}").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn civitai_proxy_validation_checks_scheme_and_never_echoes_credentials() {
        assert!(validate_civitai_proxy(None).is_ok());
        assert!(validate_civitai_proxy(Some("   ")).is_ok());
        for valid in [
            "http://127.0.0.1:7890",
            "https://user:secret@proxy.example.com:8443",
            "socks5://127.0.0.1:1080",
            "socks5h://user:secret@127.0.0.1:1080",
        ] {
            assert!(validate_civitai_proxy(Some(valid)).is_ok(), "{valid}");
        }
        for invalid in [
            "ftp://user:SECRET_PASS@proxy.example.com:21",
            "socks4://user:SECRET_PASS@127.0.0.1:1080",
            "not a url with SECRET_PASS",
            "http://",
        ] {
            let err = validate_civitai_proxy(Some(invalid)).unwrap_err();
            assert!(!err.contains("SECRET_PASS"), "leaked credentials: {err}");
        }
    }

    #[test]
    fn civitai_proxy_is_redacted_for_non_admins() {
        let mut current = owner_config();
        current.civitai_proxy = Some("http://user:secret@127.0.0.1:7890".into());
        let redacted = config_to_client_json(&current, false).unwrap();
        assert!(redacted["civitai_proxy"].is_null());
        assert_eq!(
            redacted["civitai_proxy_configured"],
            serde_json::json!(true)
        );

        let mut incoming = echo(redacted);
        preserve_secrets(&mut incoming, &current);
        preserve_redacted_secrets(&mut incoming, &current);
        assert_eq!(incoming.civitai_proxy, current.civitai_proxy);
    }

    #[test]
    fn a_stale_autosave_cannot_wipe_prompt_assistant_setup() {
        // Setup ran after the Settings page took its initial snapshot, so an
        // unrelated autosave still carries None / false for local model setup.
        let mut current = owner_config();
        current.prompt_assistant_model_id = Some("qwen3-4b-instruct".into());
        current.prompt_assistant_setup_done = true;

        let mut incoming = owner_config();
        incoming.prompt_assistant_model_id = None;
        incoming.prompt_assistant_setup_done = false;
        incoming.prompt_assistant_idle_timeout_secs = 120;

        preserve_secrets(&mut incoming, &current);

        assert_eq!(
            incoming.prompt_assistant_model_id.as_deref(),
            Some("qwen3-4b-instruct")
        );
        assert!(incoming.prompt_assistant_setup_done);
        assert_eq!(incoming.prompt_assistant_idle_timeout_secs, 120);
    }

    #[test]
    fn gpu_worker_config_deserializes_legacy_entries_with_defaults() {
        let legacy_json = r#"{
            "gpu_index": 1,
            "port": 18289,
            "enabled": true,
            "label": "RTX 5070",
            "vram_mode": "normal"
        }"#;
        let worker: GpuWorkerConfig = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(worker.gpu_index, 1);
        assert_eq!(worker.port, Some(18289));
        assert!(worker.enabled);
        assert_eq!(worker.label.as_deref(), Some("RTX 5070"));
        assert_eq!(worker.vram_mode.as_deref(), Some("normal"));
        assert_eq!(worker.remote_url, None);
        assert!(!worker.on_demand);
        assert_eq!(worker.auth_token, None);
        assert_eq!(worker.provider, None);
        assert_eq!(worker.idle_shutdown_minutes, None);
        assert!(!worker.is_remote());
    }

    #[test]
    fn worker_auth_token_is_redacted_for_non_admins_and_preserved_on_save() {
        let current = AppConfig {
            gpu_workers: vec![GpuWorkerConfig {
                gpu_index: 0,
                port: None,
                enabled: true,
                label: Some("Colab L4".into()),
                vram_mode: None,
                remote_url: Some("https://demo.trycloudflare.com".into()),
                on_demand: true,
                auth_token: Some("super-secret-colab-token".into()),
                provider: Some("colab".into()),
                idle_shutdown_minutes: Some(15),
            }],
            ..AppConfig::default()
        };
        let redacted = config_to_client_json(&current, false).unwrap();
        assert!(redacted["gpu_workers"][0]["auth_token"].is_null());
        let mut echoed: AppConfig = serde_json::from_value(redacted).unwrap();
        preserve_redacted_secrets(&mut echoed, &current);
        assert_eq!(
            echoed.gpu_workers[0].auth_token.as_deref(),
            Some("super-secret-colab-token")
        );
    }

    #[test]
    fn gpu_worker_config_deserializes_remote_entries_without_local_fields() {
        let remote_json = r#"{
            "label": "Colab G4",
            "remote_url": "http://127.0.0.1:18188/",
            "on_demand": true
        }"#;
        let mut cfg = AppConfig {
            gpu_workers: vec![serde_json::from_str(remote_json).unwrap()],
            ..AppConfig::default()
        };
        normalize_config_fields(&mut cfg);
        let worker = &cfg.gpu_workers[0];
        assert_eq!(worker.gpu_index, 0);
        assert_eq!(worker.port, None);
        assert!(worker.enabled);
        assert_eq!(worker.remote_url.as_deref(), Some("http://127.0.0.1:18188"));
        assert!(worker.on_demand);
        assert!(worker.is_remote());
        assert!(validate_gpu_workers(&cfg.gpu_workers).is_ok());
    }

    #[test]
    fn remote_worker_url_validation_accepts_http_https_and_rejects_invalid() {
        assert_eq!(
            normalize_remote_worker_url("  http://127.0.0.1:18188/  ").unwrap(),
            "http://127.0.0.1:18188"
        );
        assert_eq!(
            normalize_remote_worker_url("https://comfy.example.com/subpath///").unwrap(),
            "https://comfy.example.com/subpath"
        );
        for bad in [
            "",
            "   ",
            "127.0.0.1:18188",
            "ws://127.0.0.1:18188",
            "ftp://example.com",
            "http://",
            "http://127.0.0.1:18188?token=abc",
            "https://example.com/#frag",
        ] {
            assert!(normalize_remote_worker_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn comfy_kitchen_triton_defaults_false_and_roundtrips() {
        let defaults: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(!defaults.comfy_kitchen_triton);

        let enabled = AppConfig {
            comfy_kitchen_triton: true,
            ..AppConfig::default()
        };
        let json = serde_json::to_string(&enabled).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert!(parsed.comfy_kitchen_triton);
    }

    #[test]
    fn preview_reserve_vram_and_oom_restart_defaults_and_normalize() {
        let legacy: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.preview_method, "auto");
        assert_eq!(legacy.reserve_vram_gb, 0.0);
        assert!(!legacy.restart_on_oom);

        let mut custom = AppConfig {
            preview_method: " TAESD ".into(),
            reserve_vram_gb: 120.0,
            restart_on_oom: true,
            ..AppConfig::default()
        };
        normalize_config_fields(&mut custom);
        assert_eq!(custom.preview_method, "taesd");
        assert_eq!(custom.reserve_vram_gb, 64.0);
        assert!(custom.restart_on_oom);

        custom.preview_method = "invalid_method".into();
        custom.reserve_vram_gb = f64::NAN;
        normalize_config_fields(&mut custom);
        assert_eq!(custom.preview_method, "auto");
        assert_eq!(custom.reserve_vram_gb, 0.0);
    }
}
