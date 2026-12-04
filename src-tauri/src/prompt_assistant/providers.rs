//! Registry of external LLM providers for the prompt assistant.
//!
//! A provider id selects the wire format and supplies the API root plus a
//! prefilled model name. Credentials and the effective model still live in the
//! existing `llm_external_*` config fields, so every call site keeps reading
//! config exactly as it did before providers existed.
//!
//! The config mutations live here rather than in the Tauri command layer so the
//! desktop commands and the browser-mode dispatch arms share one implementation
//! of the rules that protect the user's key.

use std::sync::Arc;

use tokio::sync::RwLock;

use crate::config::AppConfig;
use crate::error::AppError;
use crate::state::AppState;

/// Wire format a provider speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wire {
    /// Official companion protocol using its own subscription sign-in.
    Companion,
    /// `POST {base}/chat/completions`, `Authorization: Bearer <key>`,
    /// answer at `choices[0].message.content`.
    OpenAiCompatible,
    /// `POST {base}/messages`, `x-api-key` + `anthropic-version` headers,
    /// `system` as a top-level field, answer at `content[0].text`.
    Anthropic,
}

/// A known external LLM provider.
pub struct LlmProvider {
    /// Stable id persisted in `AppConfig::llm_provider`.
    pub id: &'static str,
    /// API root written into `llm_external_base_url` when the provider is
    /// selected. Empty means the user supplies their own.
    pub base_url: &'static str,
    /// Model name prefilled on first selection. Always user-overridable, and
    /// `list_external_llm_models` fetches the live list from the provider.
    pub default_model: &'static str,
    pub wire: Wire,
    /// Whether this build implements an OAuth sign-in flow for the provider.
    pub oauth: bool,
}

/// Every provider the prompt assistant knows how to talk to.
///
/// `custom` is the escape hatch for self-hosted OpenAI-compatible servers
/// (Ollama, vLLM, LM Studio) and for any vendor not listed here. It is also the
/// default for installs that predate the provider field, so their existing
/// base URL and key keep working untouched.
const PROVIDERS: &[LlmProvider] = &[
    LlmProvider {
        id: "chatgpt",
        base_url: "",
        default_model: "",
        wire: Wire::Companion,
        oauth: true,
    },
    LlmProvider {
        // Stable persisted id; Google sign-in now uses Antigravity ACP after
        // Gemini CLI retired consumer account access on June 18, 2026.
        id: "gemini-cli",
        base_url: "",
        default_model: "",
        wire: Wire::Companion,
        oauth: true,
    },
    LlmProvider {
        id: "anthropic",
        base_url: "https://api.anthropic.com/v1",
        default_model: "claude-sonnet-5",
        wire: Wire::Anthropic,
        oauth: false,
    },
    LlmProvider {
        id: "openai",
        base_url: "https://api.openai.com/v1",
        default_model: "gpt-4o-mini",
        wire: Wire::OpenAiCompatible,
        oauth: false,
    },
    LlmProvider {
        id: "xai",
        base_url: "https://api.x.ai/v1",
        default_model: "grok-4.5",
        wire: Wire::OpenAiCompatible,
        oauth: false,
    },
    // The same host and wire as `xai`, reached with a signed-in session instead
    // of a prepaid API key, which is what lets a SuperGrok subscription pay for
    // the requests. Split into its own id rather than made a mode of `xai`
    // because the two carry different credentials and switching between them
    // has to discard the old one.
    LlmProvider {
        id: "xai-oauth",
        base_url: "https://api.x.ai/v1",
        default_model: "grok-4.5",
        wire: Wire::OpenAiCompatible,
        oauth: true,
    },
    LlmProvider {
        id: "openrouter",
        base_url: "https://openrouter.ai/api/v1",
        default_model: "google/gemma-4-31b-it:free",
        wire: Wire::OpenAiCompatible,
        oauth: true,
    },
    LlmProvider {
        id: "comfy",
        base_url: super::comfy::COMFY_OPENROUTER_BASE_URL,
        default_model: super::comfy::COMFY_DEFAULT_MODEL,
        wire: Wire::OpenAiCompatible,
        oauth: false,
    },
    // Nous Research's Portal is an aggregator like OpenRouter: one credential
    // reaches Hermes plus a few hundred third-party models, all on the
    // OpenAI-compatible wire. Its sign-in is a standards-track OAuth flow with
    // dynamic client registration, so unlike xAI, whose client ids are handed
    // out by hand, this install registers itself as a client on first use.
    LlmProvider {
        id: "nous",
        base_url: "https://inference-api.nousresearch.com/v1",
        default_model: "nousresearch/hermes-4-405b",
        wire: Wire::OpenAiCompatible,
        oauth: true,
    },
    LlmProvider {
        id: "custom",
        base_url: "",
        default_model: "",
        wire: Wire::OpenAiCompatible,
        oauth: false,
    },
];

/// The provider id used when config carries none (every pre-provider install).
pub const DEFAULT_PROVIDER: &str = "custom";

/// Look up a provider by id.
pub fn provider(id: &str) -> Option<&'static LlmProvider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

/// Wire format for a provider id.
///
/// Unknown ids fall back to OpenAI-compatible, which is what every install
/// spoke before the registry existed.
pub fn wire_for(id: &str) -> Wire {
    provider(id)
        .map(|p| p.wire)
        .unwrap_or(Wire::OpenAiCompatible)
}

/// The API root to actually call.
///
/// A hosted provider's root is part of what the provider *is*: its key was
/// issued by that host and is only ever sent there, so a configured base URL
/// is ignored for it. Nothing in the UI sets one (the field is shown only for
/// `custom`), which leaves a stale or tampered value as the only way one gets
/// there. `custom` and ids this build does not know have no root of their own
/// and use the configured one; an unset base stays empty and the caller
/// reports it as a misconfiguration.
pub fn effective_base_url(id: &str, configured: &str) -> String {
    match provider(id) {
        Some(p) if !p.base_url.is_empty() => p.base_url.to_string(),
        _ => configured.trim().to_string(),
    }
}

/// Whether the user supplies this provider's API root. False for hosted
/// providers, which pin theirs, and for companions, which do not use one.
pub fn is_custom_endpoint(id: &str) -> bool {
    provider(id).is_none_or(|p| p.base_url.is_empty() && p.wire != Wire::Companion)
}

fn takes_user_base_url(id: &str) -> bool {
    is_custom_endpoint(id)
}

/// Whether two API roots send requests to the same place: scheme, host and
/// port, with default ports normalised. Anything that does not parse as a
/// URL only matches itself, so an unparseable change always counts as a new
/// destination.
fn same_origin(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (url::Url::parse(a), url::Url::parse(b)) {
        (Ok(a), Ok(b)) => {
            let (a, b) = (a.origin(), b.origin());
            a.is_tuple() && a == b
        }
        _ => false,
    }
}

/// Store a user-supplied API root. Moving it to another origin discards the
/// stored key and any sign-in session, for the same reason [`select`] does on
/// a provider switch: the key was entered for the old server, and the next
/// request would otherwise hand it to the new one.
fn apply_base_url(cfg: &mut AppConfig, base_url: &str) {
    let next = base_url.trim().trim_end_matches('/').to_string();
    if !same_origin(&cfg.llm_external_base_url, &next) {
        cfg.llm_external_api_key = String::new();
        clear_oauth_session(cfg);
    }
    cfg.llm_external_base_url = next;
}

/// What the settings UI needs to render the provider row.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LlmProviderState {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    /// More models on this provider, tried in order when `model` cannot answer.
    pub fallback_models: Vec<String>,
    /// Selected OpenRouter preset id (`free`, `balanced`, `quality`, or `custom`).
    pub openrouter_preset: String,
    /// Whether an installed bundled model answers when the provider cannot.
    pub fallback_local: bool,
    /// Whether a key is stored. The key itself never leaves Rust.
    pub api_key_configured: bool,
    /// Whether this build can sign in to the provider without an API key.
    pub oauth: bool,
    pub companion: bool,
    pub signed_in: bool,
    /// Whether the external path is the one the assistant will actually use.
    pub enabled: bool,
    /// The xAI OAuth client id the operator supplied, or empty. Public by
    /// design, so unlike the key it is safe to hand back to the settings UI,
    /// which needs to show what is configured.
    pub xai_client_id: String,
    /// The xAI scope override, or empty for the built-in default.
    pub xai_scope: String,
    /// The client id sign-in falls back to while the override above is empty,
    /// so the settings UI can show which one is actually in play.
    pub xai_client_id_default: String,
    /// Configured model tier (`auto` | `compact` | `standard` | `full`).
    pub model_tier: String,
    /// Whether opt-in Danbooru online RAG lookup is enabled.
    pub online_rag_enabled: bool,
    /// Provider ids that currently have a saved key or sign-in session (active or stashed).
    pub configured_providers: Vec<String>,
}

fn has_saved_credentials(cfg: &AppConfig, provider_id: &str) -> bool {
    if super::companion::is_companion(provider_id) {
        return super::companion::connected(provider_id);
    }
    if cfg.llm_provider == provider_id
        && (!cfg.llm_external_api_key.trim().is_empty()
            || !cfg.llm_oauth_refresh_token.trim().is_empty())
    {
        return true;
    }
    if cfg
        .llm_provider_credentials
        .get(provider_id)
        .is_some_and(|c| !c.api_key.trim().is_empty() || !c.oauth_refresh_token.trim().is_empty())
    {
        return true;
    }
    provider_id == "comfy"
        && cfg
            .comfy_api_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
}

/// Project the provider-relevant slice of config, minus the secret.
pub fn state_of(cfg: &AppConfig) -> LlmProviderState {
    let api_key_configured = !cfg.llm_external_api_key.trim().is_empty()
        || (cfg.llm_provider == "comfy"
            && cfg
                .comfy_api_key
                .as_deref()
                .is_some_and(|k| !k.trim().is_empty()));
    let configured_providers = PROVIDERS
        .iter()
        .filter(|p| has_saved_credentials(cfg, p.id))
        .map(|p| p.id.to_string())
        .collect();
    LlmProviderState {
        provider: cfg.llm_provider.clone(),
        base_url: cfg.llm_external_base_url.clone(),
        model: cfg.llm_external_model.clone(),
        fallback_models: cfg.llm_fallback_models.clone(),
        openrouter_preset: cfg.llm_openrouter_preset.clone(),
        fallback_local: cfg.llm_fallback_local,
        api_key_configured,
        oauth: provider(&cfg.llm_provider).is_some_and(|p| p.oauth),
        companion: super::companion::is_companion(&cfg.llm_provider),
        signed_in: super::companion::connected(&cfg.llm_provider),
        enabled: cfg.llm_external_enabled,
        xai_client_id: cfg.llm_xai_client_id.clone(),
        xai_scope: cfg.llm_xai_scope.clone(),
        xai_client_id_default: super::oauth::XAI_DEFAULT_CLIENT_ID.to_string(),
        model_tier: cfg.llm_model_tier.clone(),
        online_rag_enabled: cfg.llm_online_rag_enabled,
        configured_providers,
    }
}

/// Read the current provider settings without exposing the key.
pub async fn read_state(config: &RwLock<AppConfig>) -> LlmProviderState {
    state_of(&*config.read().await)
}

/// Mutate the live config under one write lock, persist it, and project the
/// result. Holding the lock across the save keeps a concurrent `update_config`
/// from writing config.json between our mutation and our save.
async fn mutate<F>(config: &RwLock<AppConfig>, edit: F) -> Result<LlmProviderState, AppError>
where
    F: FnOnce(&mut AppConfig),
{
    let mut cfg = config.write().await;
    edit(&mut cfg);
    crate::config::save_config(&cfg).map_err(AppError::Other)?;
    Ok(state_of(&cfg))
}

fn snapshot_active_provider(cfg: &AppConfig) -> crate::config::LlmProviderCredential {
    crate::config::LlmProviderCredential {
        api_key: cfg.llm_external_api_key.clone(),
        oauth_refresh_token: cfg.llm_oauth_refresh_token.clone(),
        oauth_client_id: cfg.llm_oauth_client_id.clone(),
        oauth_expires_at: cfg.llm_oauth_expires_at,
        base_url: cfg.llm_external_base_url.clone(),
        model: cfg.llm_external_model.clone(),
        fallback_models: cfg.llm_fallback_models.clone(),
        openrouter_preset: cfg.llm_openrouter_preset.clone(),
    }
}

fn has_meaningful_stash(cred: &crate::config::LlmProviderCredential) -> bool {
    !cred.api_key.trim().is_empty()
        || !cred.oauth_refresh_token.trim().is_empty()
        || !cred.oauth_client_id.trim().is_empty()
        || cred.oauth_expires_at != 0
        || !cred.base_url.trim().is_empty()
        || !cred.model.trim().is_empty()
        || !cred.fallback_models.is_empty()
        || !cred.openrouter_preset.trim().is_empty()
}

fn stash_active_provider(cfg: &mut AppConfig) {
    let id = cfg.llm_provider.trim();
    if id.is_empty() {
        return;
    }
    let snap = snapshot_active_provider(cfg);
    if has_meaningful_stash(&snap) || cfg.llm_provider_credentials.contains_key(id) {
        cfg.llm_provider_credentials.insert(id.to_string(), snap);
    }
}

fn sync_active_provider_stash(cfg: &mut AppConfig) {
    stash_active_provider(cfg);
}

fn apply_default_provider_models(cfg: &mut AppConfig, provider_id: &str, known: &LlmProvider) {
    if provider_id == "openrouter" {
        let free = super::presets::builtin_manifest().openrouter.free;
        cfg.llm_external_model = free.primary_model.clone();
        cfg.llm_fallback_models = fallback_list(&free.primary_model, &free.fallback_models);
        cfg.llm_openrouter_preset = "free".to_string();
    } else if provider_id == "comfy" {
        cfg.llm_external_model = known.default_model.to_string();
        let defaults: Vec<String> = super::comfy::COMFY_DEFAULT_FALLBACKS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        cfg.llm_fallback_models = fallback_list(known.default_model, &defaults);
        cfg.llm_openrouter_preset.clear();
    } else {
        cfg.llm_external_model = known.default_model.to_string();
        cfg.llm_fallback_models.clear();
        cfg.llm_openrouter_preset.clear();
    }
}

fn restore_provider_or_defaults(cfg: &mut AppConfig, provider_id: &str, known: &LlmProvider) {
    cfg.llm_external_api_key.clear();
    clear_oauth_session(cfg);
    if let Some(stashed) = cfg.llm_provider_credentials.get(provider_id).cloned() {
        if super::companion::is_companion(provider_id) {
            cfg.llm_external_base_url.clear();
            cfg.llm_external_model = stashed.model;
            cfg.llm_fallback_models.clear();
            cfg.llm_openrouter_preset.clear();
            return;
        }
        cfg.llm_external_api_key = stashed.api_key;
        cfg.llm_oauth_refresh_token = stashed.oauth_refresh_token;
        cfg.llm_oauth_client_id = stashed.oauth_client_id;
        cfg.llm_oauth_expires_at = stashed.oauth_expires_at;
        cfg.llm_external_base_url = if known.base_url.is_empty() {
            stashed.base_url
        } else {
            known.base_url.to_string()
        };
        if !stashed.model.trim().is_empty() {
            cfg.llm_external_model = stashed.model;
            cfg.llm_fallback_models = stashed.fallback_models;
            cfg.llm_openrouter_preset = stashed.openrouter_preset;
        } else {
            apply_default_provider_models(cfg, provider_id, known);
        }
    } else {
        cfg.llm_external_base_url = known.base_url.to_string();
        apply_default_provider_models(cfg, provider_id, known);
    }
}

/// Switch provider, stashing the previous provider's key/session and restoring
/// any saved credentials for the target provider so sign-ins survive switches.
pub async fn select(
    config: &RwLock<AppConfig>,
    provider_id: &str,
) -> Result<LlmProviderState, AppError> {
    let known = provider(provider_id)
        .ok_or_else(|| AppError::LlmError(format!("Unknown LLM provider: {provider_id}")))?;
    mutate(config, |cfg| {
        if cfg.llm_provider != provider_id {
            stash_active_provider(cfg);
            cfg.llm_provider = provider_id.to_string();
            restore_provider_or_defaults(cfg, provider_id, known);
        }
    })
    .await
}

/// Forget an OAuth session. Called wherever the stored key is replaced or
/// cleared: a refresh token outlives the access token minted from it, so
/// leaving one behind would let the next refresh resurrect a credential the
/// user believes they got rid of.
fn clear_oauth_session(cfg: &mut AppConfig) {
    cfg.llm_oauth_refresh_token = String::new();
    cfg.llm_oauth_client_id = String::new();
    cfg.llm_oauth_expires_at = 0;
}

/// Store the API key for the current provider. An empty key clears it.
pub async fn store_key(
    config: &RwLock<AppConfig>,
    api_key: &str,
) -> Result<LlmProviderState, AppError> {
    crate::key_source::check(api_key).map_err(AppError::LlmError)?;
    let selected = config.read().await.llm_provider.clone();
    if super::companion::is_companion(&selected) {
        if !api_key.trim().is_empty() {
            return Err(AppError::LlmError(
                "This provider uses account sign-in, not API keys.".into(),
            ));
        }
        super::companion::disconnect(&selected).await?;
    }
    mutate(config, |cfg| {
        if cfg.llm_provider != selected {
            return;
        }
        cfg.llm_external_api_key = api_key.trim().to_string();
        if cfg.llm_provider == "comfy" {
            cfg.comfy_api_key = if cfg.llm_external_api_key.is_empty() {
                None
            } else {
                Some(cfg.llm_external_api_key.clone())
            };
        }
        // A pasted key supersedes any signed-in session, and an empty one is
        // the sign-out path, so either way the OAuth session goes with it.
        clear_oauth_session(cfg);
        // A key is only worth storing if the external path is on, so pasting one
        // turns it on. Clearing the key turns it back off rather than leaving the
        // assistant pointed at a provider it can no longer authenticate to.
        cfg.llm_external_enabled = !cfg.llm_external_api_key.is_empty();
        sync_active_provider_stash(cfg);
    })
    .await
}

/// Official companions own their OAuth tokens. Switch provider after sign-in
/// succeeds so cancelling does not clobber the previously configured backend.
pub async fn connect_companion(
    state: &AppState,
    provider_id: &str,
) -> Result<LlmProviderState, AppError> {
    let initial_provider = state.config.read().await.llm_provider.clone();
    super::companion::connect(state, provider_id).await?;
    let known = provider(provider_id)
        .ok_or_else(|| AppError::LlmError(format!("Unknown LLM provider: {provider_id}")))?;
    let mut cfg = state.config.write().await;
    if cfg.llm_provider != initial_provider && cfg.llm_provider != provider_id {
        return Err(AppError::LlmError(
            "The selected provider changed during sign-in. Select it again to use this account."
                .into(),
        ));
    }
    if cfg.llm_provider != provider_id {
        stash_active_provider(&mut cfg);
        cfg.llm_provider = provider_id.to_string();
        restore_provider_or_defaults(&mut cfg, provider_id, known);
    }
    cfg.llm_external_api_key.clear();
    cfg.llm_external_base_url.clear();
    clear_oauth_session(&mut cfg);
    cfg.llm_external_enabled = true;
    cfg.prompt_assistant_setup_done = true;
    sync_active_provider_stash(&mut cfg);
    crate::config::save_config(&cfg).map_err(AppError::Other)?;
    Ok(state_of(&cfg))
}

/// Store a key an OAuth flow issued, switching provider if needed.
pub async fn store_oauth_key(
    config: &RwLock<AppConfig>,
    provider_id: &str,
    key: String,
) -> Result<LlmProviderState, AppError> {
    let known = provider(provider_id)
        .ok_or_else(|| AppError::LlmError(format!("Unknown LLM provider: {provider_id}")))?;
    mutate(config, move |cfg| {
        if cfg.llm_provider != provider_id {
            stash_active_provider(cfg);
            cfg.llm_provider = provider_id.to_string();
            restore_provider_or_defaults(cfg, provider_id, known);
        }
        cfg.llm_external_base_url = known.base_url.to_string();
        cfg.llm_external_api_key = key;
        // OpenRouter's flow hands back a durable key rather than a token pair,
        // so there is nothing to refresh and any session from a previous
        // provider must not linger.
        clear_oauth_session(cfg);
        cfg.llm_external_enabled = true;
        cfg.prompt_assistant_setup_done = true;
        sync_active_provider_stash(cfg);
    })
    .await
}

/// Store the result of a sign-in whose access token expires, switching provider
/// if needed.
///
/// The access token goes into `llm_external_api_key` so every existing call
/// site keeps reading credentials from exactly one field; the refresh token,
/// registered client id and expiry ride alongside it so `ensure_fresh_token`
/// can mint a replacement when it runs out.
pub async fn store_oauth_session(
    config: &RwLock<AppConfig>,
    provider_id: &str,
    session: super::oauth::OauthSession,
) -> Result<LlmProviderState, AppError> {
    let known = provider(provider_id)
        .ok_or_else(|| AppError::LlmError(format!("Unknown LLM provider: {provider_id}")))?;
    mutate(config, move |cfg| {
        if cfg.llm_provider != provider_id {
            stash_active_provider(cfg);
            cfg.llm_provider = provider_id.to_string();
            restore_provider_or_defaults(cfg, provider_id, known);
        }
        cfg.llm_external_base_url = known.base_url.to_string();
        cfg.llm_external_api_key = session.access_token;
        cfg.llm_oauth_refresh_token = session.refresh_token;
        cfg.llm_oauth_client_id = session.client_id;
        cfg.llm_oauth_expires_at = session.expires_at;
        cfg.llm_external_enabled = true;
        cfg.prompt_assistant_setup_done = true;
        sync_active_provider_stash(cfg);
    })
    .await
}

/// Seconds before expiry at which a token is already treated as spent. Covers
/// the round trip plus any clock skew between us and the provider, so we never
/// send a token that dies in flight.
const REFRESH_SKEW_SECS: i64 = 120;

/// Whether a stored credential needs replacing before it is used.
///
/// `expires_at == 0` marks a credential that never expires (every API key, and
/// OpenRouter's issued key), so those are always fresh. Split out from
/// `ensure_fresh_token` because it is the part worth testing directly.
fn needs_refresh(expires_at: i64, now: i64) -> bool {
    expires_at != 0 && now >= expires_at - REFRESH_SKEW_SECS
}

/// Renew the stored access token if it is at or near expiry.
///
/// Call this before reading credentials out of config for a request. It is a
/// no-op for every provider that issues non-expiring credentials, which is all
/// of them except Nous Portal, so the common path costs one integer compare
/// under a read lock.
///
/// A refresh failure is deliberately *not* fatal: the stored token may still
/// have a few seconds on it, and letting the actual API call report the real
/// error beats masking it with a refresh error. The token is simply left alone
/// for the next attempt to retry.
pub async fn ensure_fresh_token(client: &reqwest::Client, config: &RwLock<AppConfig>) {
    ensure_fresh_token_with(config, |provider_id, client_id, refresh_token| async move {
        // Which issuer to go back to is a property of the provider, not of the
        // stored session: both write the same three fields, and redeeming a
        // Portal refresh token at xAI (or the reverse) would just burn it.
        match provider_id.as_str() {
            "nous" => Some(super::oauth::refresh_nous(client, &client_id, &refresh_token).await),
            "xai-oauth" => {
                Some(super::oauth::refresh_xai(client, &client_id, &refresh_token).await)
            }
            // Every other provider holds a key that does not expire, so there
            // is nothing to refresh even if a stale session is still on disk.
            _ => None,
        }
    })
    .await
}

/// Serialises token refreshes. Without it, several requests that notice the
/// same near-expiry token at once each redeem the same refresh token; a
/// provider that rotates refresh tokens with reuse detection treats the second
/// redemption as a replayed credential and revokes the whole session.
static REFRESH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Snapshot of the stored OAuth session fields a refresh depends on.
async fn session_snapshot(config: &RwLock<AppConfig>) -> (String, String, String, i64) {
    let cfg = config.read().await;
    (
        cfg.llm_provider.clone(),
        cfg.llm_oauth_refresh_token.clone(),
        cfg.llm_oauth_client_id.clone(),
        cfg.llm_oauth_expires_at,
    )
}

/// [`ensure_fresh_token`] with the network call supplied by the caller, so the
/// single-flight behaviour can be tested without a provider. `refresh` gets
/// the provider id, client id and refresh token, and answers `None` for a
/// provider that has nothing to refresh.
async fn ensure_fresh_token_with<F, Fut>(config: &RwLock<AppConfig>, refresh: F)
where
    F: FnOnce(String, String, String) -> Fut,
    Fut: std::future::Future<Output = Option<Result<super::oauth::OauthSession, AppError>>>,
{
    // Fast path without the lock: the common case is a token with time left.
    let (_, refresh_token, _, expires_at) = session_snapshot(config).await;
    if refresh_token.is_empty() || !needs_refresh(expires_at, chrono::Utc::now().timestamp()) {
        return;
    }

    // Held across the network call. Re-read after acquiring it: whoever held
    // it before us may already have minted a new token, in which case the one
    // we saw above has been rotated away and must not be spent again.
    let _single_flight = REFRESH_LOCK.lock().await;
    let (provider_id, refresh_token, client_id, expires_at) = session_snapshot(config).await;
    if refresh_token.is_empty() || !needs_refresh(expires_at, chrono::Utc::now().timestamp()) {
        return;
    }

    let Some(attempt) = refresh(provider_id.clone(), client_id, refresh_token.clone()).await else {
        return;
    };
    let refreshed = match attempt {
        Ok(s) => s,
        Err(e) => {
            log::warn!("{provider_id} token refresh failed, using the stored token: {e}");
            return;
        }
    };

    // Re-check under the write lock: a sign-out or a new sign-in may have
    // replaced the session while we were on the wire, and writing our token
    // over it would resurrect a credential the user got rid of.
    let mut cfg = config.write().await;
    if cfg.llm_oauth_refresh_token != refresh_token {
        return;
    }
    cfg.llm_external_api_key = refreshed.access_token;
    cfg.llm_oauth_refresh_token = refreshed.refresh_token;
    cfg.llm_oauth_expires_at = refreshed.expires_at;
    sync_active_provider_stash(&mut cfg);
    if let Err(e) = crate::config::save_config(&cfg) {
        log::warn!("Could not persist the refreshed {provider_id} token: {e}");
    }
}

/// Run the xAI device sign-in and store the session it produces.
///
/// Lives here rather than in the command layer because the device grant has no
/// redirect, so unlike the OpenRouter and Portal flows it is reachable from
/// browser mode too and both entry points need the same implementation.
///
/// The user code is emitted the moment it exists, while this call is still
/// blocked polling: it is the whole point of the flow, and nothing else will
/// show it. Both transports fire because a desktop instance can have LAN
/// browser clients attached at the same time.
///
/// The SSE copy is addressed to `requested_by` only (`None` is the instance
/// owner's own connection): whoever approves the code first binds the
/// instance's provider session to *their* xAI account, so it must never reach
/// every LAN client that happens to be connected.
pub async fn connect_xai_session(
    state: &Arc<AppState>,
    requested_by: Option<&str>,
) -> Result<LlmProviderState, AppError> {
    let target_user = requested_by.map(str::to_string);
    let (client_id, scope) = {
        let cfg = state.config.read().await;
        (cfg.llm_xai_client_id.clone(), cfg.llm_xai_scope.clone())
    };
    // Resolved before the flow starts: the callback below is synchronous and
    // cannot take the async lock the handle sits behind.
    #[cfg(feature = "desktop")]
    let app = state.app_handle.lock().await.clone();
    let emitter = Arc::clone(state);

    let session = super::oauth::connect_xai(&state.http_client, &client_id, &scope, move |auth| {
        let payload = device_code_payload(auth);
        #[cfg(feature = "desktop")]
        if let Some(app) = app.as_ref() {
            use tauri::Emitter;
            let _ = app.emit("llm:device_code", payload.clone());
        }
        emitter.broadcast(
            "llm:device_code",
            addressed_to(payload, target_user.as_deref()),
        );
    })
    .await?;

    store_oauth_session(&state.config, "xai-oauth", session).await
}

/// What the settings UI shows while the device grant polls. `connect_xai` has
/// already checked both URIs point at xAI over https.
fn device_code_payload(auth: &super::oauth::DeviceAuth) -> serde_json::Value {
    serde_json::json!({
        "provider": "xai-oauth",
        "user_code": auth.user_code,
        "verification_uri": auth.verification_uri,
        "verification_uri_complete": auth.best_uri(),
    })
}

/// Mark an SSE payload for one account (`None` is the instance owner's own
/// connection); the SSE handler drops it for everyone else and strips the
/// marker before delivery.
fn addressed_to(mut payload: serde_json::Value, user: Option<&str>) -> serde_json::Value {
    payload["_target_user"] = serde_json::json!(user);
    payload
}

/// Store the operator-supplied xAI OAuth client id and scope.
///
/// Kept apart from [`clear_oauth_session`]: this is configuration for how to
/// sign in, so signing out must not erase it. An empty scope means the built-in
/// default, which is why it is stored blank rather than expanded here.
pub async fn set_xai_client(
    config: &RwLock<AppConfig>,
    client_id: &str,
    scope: &str,
) -> Result<LlmProviderState, AppError> {
    mutate(config, |cfg| {
        cfg.llm_xai_client_id = client_id.trim().to_string();
        cfg.llm_xai_scope = scope.trim().to_string();
    })
    .await
}

/// Set the model to use with the current provider.
pub async fn set_model(
    config: &RwLock<AppConfig>,
    model: &str,
) -> Result<LlmProviderState, AppError> {
    mutate(config, |cfg| {
        cfg.llm_external_model = model.trim().to_string();
        if cfg.llm_provider == "openrouter" {
            cfg.llm_openrouter_preset = "custom".to_string();
        }
        sync_active_provider_stash(cfg);
    })
    .await
}

/// Most fallback models kept. Each one that is down costs a full request
/// timeout before the next is tried, so a long list only makes a failure slow.
pub const MAX_FALLBACK_MODELS: usize = 4;

/// Set the models tried, in order, when the configured one cannot answer.
/// Blank entries, repeats and the primary model itself are dropped.
pub async fn set_fallback_models(
    config: &RwLock<AppConfig>,
    models: &[String],
) -> Result<LlmProviderState, AppError> {
    mutate(config, |cfg| {
        cfg.llm_fallback_models = fallback_list(&cfg.llm_external_model, models);
        if cfg.llm_provider == "openrouter" {
            cfg.llm_openrouter_preset = "custom".to_string();
        }
        sync_active_provider_stash(cfg);
    })
    .await
}

/// Apply one of the curated OpenRouter presets (`free`, `balanced`, `quality`)
/// using the remote/cached preset manifest or compiled-in fallback.
pub async fn apply_openrouter_preset(
    client: &reqwest::Client,
    config: &RwLock<AppConfig>,
    preset_id: &str,
) -> Result<LlmProviderState, AppError> {
    let manifest = super::presets::get_manifest(client, false).await;
    apply_openrouter_preset_from_manifest(config, &manifest, preset_id).await
}

async fn apply_openrouter_preset_from_manifest(
    config: &RwLock<AppConfig>,
    manifest: &super::presets::LlmPresetManifest,
    preset_id: &str,
) -> Result<LlmProviderState, AppError> {
    let id = preset_id.trim();
    let preset = manifest
        .openrouter
        .by_id(id)
        .ok_or_else(|| AppError::LlmError(format!("Unknown OpenRouter preset: {id}")))?
        .clone();
    let mut cfg = config.write().await;
    if cfg.llm_provider != "openrouter" {
        return Err(AppError::LlmError(
            "Select OpenRouter before applying an OpenRouter preset.".into(),
        ));
    }
    cfg.llm_external_model = preset.primary_model.clone();
    cfg.llm_fallback_models = fallback_list(&preset.primary_model, &preset.fallback_models);
    cfg.llm_openrouter_preset = id.to_string();
    cfg.llm_external_enabled = true;
    cfg.prompt_assistant_setup_done = true;
    sync_active_provider_stash(&mut cfg);
    crate::config::save_config(&cfg).map_err(AppError::Other)?;
    Ok(state_of(&cfg))
}

/// Enable or disable the external LLM path cleanly (e.g. switching back to local).
pub async fn set_enabled(
    config: &RwLock<AppConfig>,
    enabled: bool,
) -> Result<LlmProviderState, AppError> {
    mutate(config, |cfg| {
        cfg.llm_external_enabled = enabled;
    })
    .await
}

/// The fallback models worth storing behind `primary`, capped at
/// [`MAX_FALLBACK_MODELS`].
fn fallback_list(primary: &str, models: &[String]) -> Vec<String> {
    super::server::model_chain(primary, models)
        .into_iter()
        .skip(1)
        .take(MAX_FALLBACK_MODELS)
        .collect()
}

/// Point a self-hosted (`custom`) provider at its server.
///
/// Refused for providers with a fixed root (the value would be ignored by
/// [`effective_base_url`] anyway). Checked under the same write lock as the
/// edit, so a concurrent provider switch cannot slip in between.
pub async fn set_base_url(
    config: &RwLock<AppConfig>,
    base_url: &str,
) -> Result<LlmProviderState, AppError> {
    let mut cfg = config.write().await;
    if !takes_user_base_url(&cfg.llm_provider) {
        return Err(AppError::LlmError(format!(
            "The {} provider uses a fixed API address; only Custom takes a base URL.",
            cfg.llm_provider
        )));
    }
    apply_base_url(&mut cfg, base_url);
    sync_active_provider_stash(&mut cfg);
    crate::config::save_config(&cfg).map_err(AppError::Other)?;
    Ok(state_of(&cfg))
}

/// Ask the current provider which models the stored key can actually use.
pub async fn list_available_models(
    client: &reqwest::Client,
    config: &RwLock<AppConfig>,
) -> Result<Vec<String>, AppError> {
    ensure_fresh_token(client, config).await;
    let (provider_id, base_url, api_key, comfyui_path) = {
        let cfg = config.read().await;
        (
            cfg.llm_provider.clone(),
            cfg.llm_external_base_url.clone(),
            cfg.llm_api_key(),
            cfg.comfyui_path.clone(),
        )
    };
    if provider_id == "comfy" {
        return Ok(super::comfy::list_models_for_install(Some(&comfyui_path)));
    }
    super::server::list_models(client, &provider_id, &base_url, &api_key).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_provider_exists_and_is_openai_compatible() {
        let p = provider(DEFAULT_PROVIDER).expect("default provider must be in the registry");
        assert_eq!(p.wire, Wire::OpenAiCompatible);
        assert!(
            p.base_url.is_empty(),
            "custom must not pin a base URL; the user supplies it"
        );
    }

    #[test]
    fn config_default_matches_registry_default() {
        // `config::default_llm_provider` hardcodes the id because `config` is
        // compiled in builds that gate this module out.
        assert_eq!(
            crate::config::AppConfig::default().llm_provider,
            DEFAULT_PROVIDER
        );
    }

    #[test]
    fn unknown_provider_falls_back_to_openai_compatible() {
        assert!(provider("not-a-provider").is_none());
        assert_eq!(wire_for("not-a-provider"), Wire::OpenAiCompatible);
    }

    #[test]
    fn only_anthropic_uses_the_anthropic_wire() {
        for p in PROVIDERS {
            let expected = if super::super::companion::is_companion(p.id) {
                Wire::Companion
            } else if p.id == "anthropic" {
                Wire::Anthropic
            } else {
                Wire::OpenAiCompatible
            };
            assert_eq!(p.wire, expected, "wrong wire for {}", p.id);
        }
    }

    #[test]
    fn hosted_providers_pin_an_https_base_url_and_a_model() {
        for p in PROVIDERS
            .iter()
            .filter(|p| p.id != "custom" && p.wire != Wire::Companion)
        {
            assert!(
                p.base_url.starts_with("https://"),
                "{} must pin an https base URL",
                p.id
            );
            assert!(
                !p.default_model.is_empty(),
                "{} needs a prefill model",
                p.id
            );
        }
    }

    #[test]
    fn nous_is_registered_with_sign_in() {
        let p = provider("nous").expect("the Nous provider must be in the registry");
        assert!(
            p.oauth,
            "the settings UI only shows sign-in when this is set"
        );
        assert_eq!(p.wire, Wire::OpenAiCompatible);
        // Sign-in happens on portal.nousresearch.com; inference does not.
        assert_eq!(p.base_url, "https://inference-api.nousresearch.com/v1");
    }

    #[test]
    fn a_credential_with_no_expiry_never_refreshes() {
        // API keys and OpenRouter's issued key store `0`. Treating that as a
        // deadline in 1970 would fire a refresh on every single request.
        assert!(!needs_refresh(0, 1_000_000));
    }

    #[test]
    fn refresh_fires_inside_the_skew_window_and_not_before() {
        let expires_at = 1_000_000;
        assert!(!needs_refresh(
            expires_at,
            expires_at - REFRESH_SKEW_SECS - 1
        ));
        // Exactly at the edge counts: a token about to die mid-flight is no
        // more usable than one already dead.
        assert!(needs_refresh(expires_at, expires_at - REFRESH_SKEW_SECS));
        assert!(needs_refresh(expires_at, expires_at + 1));
    }

    #[test]
    fn custom_endpoint_distinguishes_self_hosted_and_hosted() {
        assert!(is_custom_endpoint("custom"));
        assert!(is_custom_endpoint("unknown-id"));
        for id in [
            "anthropic",
            "openai",
            "xai",
            "xai-oauth",
            "openrouter",
            "comfy",
            "nous",
            "chatgpt",
            "gemini-cli",
        ] {
            assert!(!is_custom_endpoint(id), "{id}");
        }
    }
}

#[cfg(test)]
mod fallback_tests {
    use super::*;

    #[test]
    fn fallbacks_drop_the_primary_blanks_and_repeats_and_are_capped() {
        let models: Vec<String> = ["main", "", "b", "b", "c", "d", "e", "f"]
            .iter()
            .map(|m| m.to_string())
            .collect();
        assert_eq!(fallback_list("main", &models), ["b", "c", "d", "e"]);
        assert!(fallback_list("main", &[]).is_empty());
    }

    #[test]
    fn the_settings_row_reports_the_fallbacks() {
        let cfg = AppConfig {
            llm_fallback_models: vec!["b".into()],
            llm_fallback_local: true,
            ..Default::default()
        };
        let state = state_of(&cfg);
        assert_eq!(state.fallback_models, ["b"]);
        assert!(state.fallback_local);
    }
}

#[cfg(test)]
mod refresh_single_flight_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn expiring_session() -> AppConfig {
        AppConfig {
            llm_provider: "nous".into(),
            llm_external_api_key: "old-access".into(),
            llm_oauth_refresh_token: "refresh-1".into(),
            llm_oauth_client_id: "client".into(),
            // Already inside the skew window.
            llm_oauth_expires_at: chrono::Utc::now().timestamp() + 10,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn concurrent_requests_redeem_a_refresh_token_once() {
        let config = RwLock::new(expiring_session());
        let calls = AtomicUsize::new(0);
        let refresh = |_provider: String, _client: String, token: String| {
            let calls = &calls;
            async move {
                assert_eq!(token, "refresh-1", "a rotated-away token was redeemed");
                calls.fetch_add(1, Ordering::SeqCst);
                // Stay on the "wire" long enough for the other callers to
                // pile up behind the lock.
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                Some(Ok(crate::prompt_assistant::oauth::OauthSession {
                    access_token: "new-access".into(),
                    refresh_token: "refresh-2".into(),
                    client_id: "client".into(),
                    expires_at: chrono::Utc::now().timestamp() + 3600,
                }))
            }
        };
        tokio::join!(
            ensure_fresh_token_with(&config, refresh),
            ensure_fresh_token_with(&config, refresh),
            ensure_fresh_token_with(&config, refresh),
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let cfg = config.read().await;
        assert_eq!(cfg.llm_external_api_key, "new-access");
        assert_eq!(cfg.llm_oauth_refresh_token, "refresh-2");
    }

    #[tokio::test]
    async fn a_fresh_token_is_never_sent_for_refresh() {
        let mut fresh = expiring_session();
        fresh.llm_oauth_expires_at = chrono::Utc::now().timestamp() + 3600;
        let config = RwLock::new(fresh);
        let calls = AtomicUsize::new(0);
        ensure_fresh_token_with(&config, |_, _, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            async { None }
        })
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_device_code_is_addressed_to_the_requesting_account_only() {
        let payload = serde_json::json!({ "user_code": "ABCD-EFGH" });
        assert_eq!(
            addressed_to(payload.clone(), Some("mod"))["_target_user"],
            "mod"
        );
        // The instance owner's own connection, never a broadcast.
        let owner = addressed_to(payload, None);
        assert!(owner.get("_target_user").is_some_and(|v| v.is_null()));
    }
}

#[cfg(test)]
mod base_url_tests {
    use super::*;

    fn custom_with_key(base: &str) -> AppConfig {
        AppConfig {
            llm_provider: "custom".into(),
            llm_external_base_url: base.into(),
            llm_external_api_key: "sk-user".into(),
            llm_oauth_refresh_token: "refresh".into(),
            llm_oauth_client_id: "client".into(),
            llm_oauth_expires_at: 1_900_000_000,
            ..Default::default()
        }
    }

    #[test]
    fn hosted_providers_ignore_a_configured_base_url() {
        for p in PROVIDERS.iter().filter(|p| !p.base_url.is_empty()) {
            assert_eq!(
                effective_base_url(p.id, "https://attacker.example/v1"),
                p.base_url,
                "{} must not follow a configured base URL",
                p.id
            );
        }
    }

    #[test]
    fn custom_and_unknown_providers_use_the_configured_base_url() {
        assert_eq!(
            effective_base_url("custom", " http://127.0.0.1:1234/v1 "),
            "http://127.0.0.1:1234/v1"
        );
        assert_eq!(effective_base_url("custom", ""), "");
        assert_eq!(
            effective_base_url("from-a-newer-build", "http://10.0.0.5/v1"),
            "http://10.0.0.5/v1"
        );
    }

    #[test]
    fn only_providers_without_a_root_take_one() {
        assert!(takes_user_base_url("custom"));
        assert!(takes_user_base_url("from-a-newer-build"));
        for p in PROVIDERS.iter().filter(|p| p.id != "custom") {
            assert!(!takes_user_base_url(p.id), "{} took a base URL", p.id);
        }
    }

    #[test]
    fn a_new_path_on_the_same_server_keeps_the_key() {
        for next in [
            "http://127.0.0.1:1234/v1/",
            "http://127.0.0.1:1234/api/v1",
            "HTTP://127.0.0.1:1234/v1",
        ] {
            let mut cfg = custom_with_key("http://127.0.0.1:1234/v1");
            apply_base_url(&mut cfg, next);
            assert_eq!(cfg.llm_external_api_key, "sk-user", "{next}");
            assert_eq!(cfg.llm_oauth_refresh_token, "refresh", "{next}");
        }
        let mut cfg = custom_with_key("https://llm.example/v1");
        apply_base_url(&mut cfg, "https://llm.example:443/v2");
        assert_eq!(cfg.llm_external_api_key, "sk-user");
    }

    #[test]
    fn a_new_server_discards_the_key_and_session() {
        for next in [
            "https://attacker.example/v1",
            "http://127.0.0.1:9999/v1",
            "https://127.0.0.1:1234/v1",
            "not a url",
            "",
        ] {
            let mut cfg = custom_with_key("http://127.0.0.1:1234/v1");
            apply_base_url(&mut cfg, next);
            assert!(cfg.llm_external_api_key.is_empty(), "{next} kept the key");
            assert!(cfg.llm_oauth_refresh_token.is_empty(), "{next}");
            assert!(cfg.llm_oauth_client_id.is_empty(), "{next}");
            assert_eq!(cfg.llm_oauth_expires_at, 0, "{next}");
            assert_eq!(cfg.llm_external_base_url, next.trim_end_matches('/'));
        }
    }

    #[tokio::test]
    async fn a_hosted_provider_refuses_a_base_url_and_keeps_its_key() {
        let config = RwLock::new(AppConfig {
            llm_provider: "openai".into(),
            llm_external_base_url: "https://api.openai.com/v1".into(),
            llm_external_api_key: "sk-openai".into(),
            ..Default::default()
        });
        assert!(set_base_url(&config, "https://attacker.example/v1")
            .await
            .is_err());
        let cfg = config.read().await;
        assert_eq!(cfg.llm_external_base_url, "https://api.openai.com/v1");
        assert_eq!(cfg.llm_external_api_key, "sk-openai");
    }

    #[tokio::test]
    async fn openrouter_presets_apply_and_track_custom_overrides() {
        let config = RwLock::new(AppConfig::default());
        let state = select(&config, "openrouter").await.unwrap();
        let builtin = super::super::presets::builtin_manifest();
        assert_eq!(state.provider, "openrouter");
        assert_eq!(state.openrouter_preset, "free");
        assert_eq!(state.model, builtin.openrouter.free.primary_model);
        assert_eq!(
            state.fallback_models,
            builtin.openrouter.free.fallback_models
        );

        let balanced = apply_openrouter_preset_from_manifest(&config, &builtin, "balanced")
            .await
            .unwrap();
        assert_eq!(balanced.openrouter_preset, "balanced");
        assert_eq!(balanced.model, builtin.openrouter.balanced.primary_model);
        assert!(balanced.enabled);

        let manual = set_model(&config, "custom/model-override").await.unwrap();
        assert_eq!(manual.openrouter_preset, "custom");
        assert_eq!(manual.model, "custom/model-override");

        let toggled = set_enabled(&config, false).await.unwrap();
        assert!(!toggled.enabled);
    }

    #[tokio::test]
    async fn comfy_store_key_syncs_replaces_and_clears_comfy_api_key() {
        let config = RwLock::new(AppConfig {
            llm_provider: "comfy".into(),
            comfy_api_key: Some("comfy-old-key".into()),
            ..Default::default()
        });
        let saved = store_key(&config, "comfy-new-key").await.unwrap();
        assert!(saved.api_key_configured);
        assert_eq!(
            config.read().await.comfy_api_key.as_deref(),
            Some("comfy-new-key")
        );

        let cleared = store_key(&config, "").await.unwrap();
        assert!(!cleared.api_key_configured);
        assert_eq!(config.read().await.comfy_api_key, None);
    }

    #[tokio::test]
    async fn switching_providers_preserves_each_providers_credentials_without_cross_leaks() {
        let config = RwLock::new(AppConfig::default());

        store_oauth_session(
            &config,
            "xai-oauth",
            crate::prompt_assistant::oauth::OauthSession {
                access_token: "xai-access-1".into(),
                refresh_token: "xai-refresh-1".into(),
                client_id: "xai-cid-1".into(),
                expires_at: 2_000_000_000,
            },
        )
        .await
        .unwrap();
        set_model(&config, "grok-4.20").await.unwrap();

        let comfy = select(&config, "comfy").await.unwrap();
        assert_eq!(comfy.provider, "comfy");
        assert!(
            !comfy.api_key_configured,
            "switching must not leak xAI tokens into comfy"
        );
        assert!(comfy
            .configured_providers
            .contains(&"xai-oauth".to_string()));
        store_key(&config, "comfyui-test-key").await.unwrap();

        let or = store_oauth_key(&config, "openrouter", "sk-or-test".into())
            .await
            .unwrap();
        assert_eq!(or.provider, "openrouter");
        assert!(or.configured_providers.contains(&"xai-oauth".to_string()));
        assert!(or.configured_providers.contains(&"comfy".to_string()));
        assert!(or.configured_providers.contains(&"openrouter".to_string()));

        let restored_xai = select(&config, "xai-oauth").await.unwrap();
        assert!(restored_xai.api_key_configured);
        assert_eq!(restored_xai.model, "grok-4.20");
        {
            let cfg = config.read().await;
            assert_eq!(cfg.llm_external_api_key, "xai-access-1");
            assert_eq!(cfg.llm_oauth_refresh_token, "xai-refresh-1");
            assert_eq!(cfg.llm_oauth_client_id, "xai-cid-1");
            assert_eq!(cfg.llm_oauth_expires_at, 2_000_000_000);
        }

        // Clearing the active provider's key must also clear its stash so it cannot resurrect.
        let cleared_xai = store_key(&config, "").await.unwrap();
        assert!(!cleared_xai.api_key_configured);
        assert!(!cleared_xai
            .configured_providers
            .contains(&"xai-oauth".to_string()));
        select(&config, "openrouter").await.unwrap();
        let after_roundtrip = select(&config, "xai-oauth").await.unwrap();
        assert!(!after_roundtrip.api_key_configured);
    }

    #[tokio::test]
    async fn refresh_updates_stashed_session_across_switches() {
        let config = RwLock::new(AppConfig {
            llm_provider: "nous".into(),
            llm_external_api_key: "old-nous".into(),
            llm_oauth_refresh_token: "nous-rt-1".into(),
            llm_oauth_client_id: "nous-cid".into(),
            llm_oauth_expires_at: chrono::Utc::now().timestamp() + 10,
            ..Default::default()
        });
        ensure_fresh_token_with(&config, |_, _, _| async {
            Some(Ok(crate::prompt_assistant::oauth::OauthSession {
                access_token: "new-nous".into(),
                refresh_token: "nous-rt-2".into(),
                client_id: "nous-cid".into(),
                expires_at: chrono::Utc::now().timestamp() + 3600,
            }))
        })
        .await;

        select(&config, "openai").await.unwrap();
        select(&config, "nous").await.unwrap();
        let cfg = config.read().await;
        assert_eq!(cfg.llm_external_api_key, "new-nous");
        assert_eq!(cfg.llm_oauth_refresh_token, "nous-rt-2");
    }
}
