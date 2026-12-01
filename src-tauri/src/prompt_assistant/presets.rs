//! Curated OpenRouter model presets with remote manifest, disk cache, and
//! compiled-in fallback.
//!
//! OpenRouter rotates `:free` variants and upgrades model slugs frequently. The
//! static manifest at [`MANIFEST_URL`] lets MooshieUI refresh preset choices
//! without a binary release, backed by a 24-hour disk cache and a compiled-in
//! fallback so offline startup or network errors never block setup.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::AppError;

pub const MANIFEST_URL: &str = "https://mooshieui.com/llm-presets.json";
pub const CACHE_TTL_SECS: i64 = 24 * 60 * 60;

const SUPPORTED_VERSION: u32 = 1;
const FETCH_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_MODEL_ID_LEN: usize = 160;
const MAX_NOTE_LEN: usize = 240;
const CACHE_FILENAME: &str = "llm-presets-cache.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenRouterPreset {
    pub primary_model: String,
    #[serde(default)]
    pub fallback_models: Vec<String>,
    #[serde(default)]
    pub supports_vision: bool,
    #[serde(default)]
    pub supports_reasoning: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenRouterPresets {
    pub free: OpenRouterPreset,
    pub balanced: OpenRouterPreset,
    pub quality: OpenRouterPreset,
}

impl OpenRouterPresets {
    pub fn by_id(&self, id: &str) -> Option<&OpenRouterPreset> {
        match id.trim() {
            "free" => Some(&self.free),
            "balanced" => Some(&self.balanced),
            "quality" => Some(&self.quality),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LlmPresetManifest {
    pub version: u32,
    pub updated_at: String,
    pub openrouter: OpenRouterPresets,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskCache {
    fetched_at: i64,
    manifest: LlmPresetManifest,
}

/// Compiled-in OpenRouter preset manifest verified live against
/// `https://openrouter.ai/api/v1/models` (2026-12-01).
pub fn builtin_manifest() -> LlmPresetManifest {
    LlmPresetManifest {
        version: SUPPORTED_VERSION,
        updated_at: "2026-12-01".to_string(),
        openrouter: OpenRouterPresets {
            free: OpenRouterPreset {
                primary_model: "google/gemma-4-31b-it:free".to_string(),
                fallback_models: vec![
                    "google/gemma-4-26b-a4b-it:free".to_string(),
                    "nvidia/nemotron-3.5-super-vl:free".to_string(),
                    "particle-ai/particle-1:free".to_string(),
                ],
                supports_vision: true,
                supports_reasoning: false,
                note: "$0, no credit card needed. Shared free-tier rate limits apply.".to_string(),
            },
            balanced: OpenRouterPreset {
                primary_model: "deepseek/deepseek-v4.1-flash".to_string(),
                fallback_models: vec![
                    "openai/gpt-6-luna".to_string(),
                    "google/gemini-3.5-flash-lite".to_string(),
                    "x-ai/grok-4.3".to_string(),
                ],
                supports_vision: true,
                supports_reasoning: true,
                note: "Fast, low-cost vision and reasoning. ~$5 lasts months for typical use."
                    .to_string(),
            },
            quality: OpenRouterPreset {
                primary_model: "anthropic/claude-sonnet-5.5".to_string(),
                fallback_models: vec![
                    "x-ai/grok-4.7".to_string(),
                    "google/gemini-4-neon".to_string(),
                    "openai/gpt-6.2-sol".to_string(),
                ],
                supports_vision: true,
                supports_reasoning: true,
                note: "Frontier vision and reasoning for heavy Comic Runner scripts and character chat."
                    .to_string(),
            },
        },
    }
}

fn is_valid_model_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_MODEL_ID_LEN && id.bytes().all(|b| b.is_ascii_graphic())
}

fn sanitize_note(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NOTE_LEN)
        .collect()
}

fn sanitize_preset(mut preset: OpenRouterPreset, name: &str) -> Result<OpenRouterPreset, AppError> {
    let primary = preset.primary_model.trim().to_string();
    if !is_valid_model_id(&primary) {
        return Err(AppError::LlmError(format!(
            "Invalid primary model id in preset '{name}'."
        )));
    }
    let mut fallbacks = Vec::new();
    for raw in preset.fallback_models {
        let trimmed = raw.trim();
        if is_valid_model_id(trimmed)
            && trimmed != primary
            && !fallbacks.iter().any(|existing| existing == trimmed)
        {
            fallbacks.push(trimmed.to_string());
            if fallbacks.len() >= super::providers::MAX_FALLBACK_MODELS {
                break;
            }
        }
    }
    preset.primary_model = primary;
    preset.fallback_models = fallbacks;
    preset.note = sanitize_note(&preset.note);
    Ok(preset)
}

fn validate_manifest(mut manifest: LlmPresetManifest) -> Result<LlmPresetManifest, AppError> {
    if manifest.version != SUPPORTED_VERSION {
        return Err(AppError::LlmError(format!(
            "Unsupported LLM preset manifest version: {}",
            manifest.version
        )));
    }
    let updated_at: String = manifest
        .updated_at
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    if updated_at.is_empty() {
        return Err(AppError::LlmError(
            "LLM preset manifest is missing updated_at.".into(),
        ));
    }
    manifest.updated_at = updated_at;
    manifest.openrouter = OpenRouterPresets {
        free: sanitize_preset(manifest.openrouter.free, "free")?,
        balanced: sanitize_preset(manifest.openrouter.balanced, "balanced")?,
        quality: sanitize_preset(manifest.openrouter.quality, "quality")?,
    };
    Ok(manifest)
}

/// Parse and validate a remote or cached manifest JSON string.
pub fn parse_and_validate(raw: &str) -> Result<LlmPresetManifest, AppError> {
    if raw.len() > MAX_MANIFEST_BYTES {
        return Err(AppError::LlmError(
            "LLM preset manifest exceeds maximum allowed size.".into(),
        ));
    }
    let parsed: LlmPresetManifest = serde_json::from_str(raw)
        .map_err(|e| AppError::LlmError(format!("Invalid LLM preset manifest JSON: {e}")))?;
    validate_manifest(parsed)
}

/// Whether a cached manifest written at `fetched_at` is still within the 24-hour TTL at `now`.
pub fn is_cache_fresh(fetched_at: i64, now: i64) -> bool {
    fetched_at > 0 && now >= fetched_at && (now - fetched_at) < CACHE_TTL_SECS
}

fn cache_file_path() -> Option<PathBuf> {
    crate::config::app_data_dir().map(|dir| dir.join("prompt-assistant").join(CACHE_FILENAME))
}

fn read_cached(path: &Path) -> Option<DiskCache> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > (MAX_MANIFEST_BYTES as u64) * 2 {
        return None;
    }
    let raw = std::fs::read_to_string(path).ok()?;
    let cached: DiskCache = serde_json::from_str(&raw).ok()?;
    let manifest = validate_manifest(cached.manifest).ok()?;
    Some(DiskCache {
        fetched_at: cached.fetched_at,
        manifest,
    })
}

fn write_cached(path: &Path, fetched_at: i64, manifest: &LlmPresetManifest) {
    if let Some(parent) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            log::warn!("Could not create preset cache directory: {e}");
            return;
        }
    }
    let payload = DiskCache {
        fetched_at,
        manifest: manifest.clone(),
    };
    let Ok(bytes) = serde_json::to_vec_pretty(&payload) else {
        return;
    };
    if let Err(e) = crate::config::write_private_file_atomic(path, &bytes) {
        log::warn!("Could not write LLM preset cache: {e}");
    }
}

async fn load_or_fetch_at<F, Fut>(
    cache_path: Option<&Path>,
    now: i64,
    force_refresh: bool,
    fetch: F,
) -> LlmPresetManifest
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<String, AppError>>,
{
    let cached = cache_path.and_then(read_cached);
    if !force_refresh {
        if let Some(ref entry) = cached {
            if is_cache_fresh(entry.fetched_at, now) {
                return entry.manifest.clone();
            }
        }
    }

    match fetch().await {
        Ok(raw) => match parse_and_validate(&raw) {
            Ok(manifest) => {
                if let Some(path) = cache_path {
                    write_cached(path, now, &manifest);
                }
                return manifest;
            }
            Err(e) => {
                log::warn!("[prompt-assistant] ignoring invalid remote LLM preset manifest: {e}");
            }
        },
        Err(e) => {
            log::warn!("[prompt-assistant] could not fetch remote LLM preset manifest: {e}");
        }
    }

    let builtin = builtin_manifest();
    if let Some(stale) = cached {
        if stale.manifest.updated_at >= builtin.updated_at {
            return stale.manifest;
        }
    }
    builtin
}

async fn fetch_remote_manifest(client: &reqwest::Client) -> Result<String, AppError> {
    let mut resp = client
        .get(MANIFEST_URL)
        .header("Accept", "application/json")
        .timeout(FETCH_TIMEOUT)
        .send()
        .await
        .map_err(|e| AppError::LlmError(format!("Preset manifest request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::LlmError(format!(
            "Preset manifest returned HTTP {}",
            resp.status().as_u16()
        )));
    }
    let (bytes, truncated) = super::server::read_limited(&mut resp, MAX_MANIFEST_BYTES)
        .await
        .map_err(|e| AppError::LlmError(format!("Preset manifest read failed: {e}")))?;
    if truncated {
        return Err(AppError::LlmError(
            "Remote LLM preset manifest exceeded size limit.".into(),
        ));
    }
    String::from_utf8(bytes)
        .map_err(|e| AppError::LlmError(format!("Preset manifest is not valid UTF-8: {e}")))
}

/// Return the curated OpenRouter presets from the 24-hour cache, remote
/// manifest, or compiled-in fallback. Never fails.
pub async fn get_manifest(client: &reqwest::Client, force_refresh: bool) -> LlmPresetManifest {
    let path = cache_file_path();
    let now = chrono::Utc::now().timestamp();
    load_or_fetch_at(path.as_deref(), now, force_refresh, || {
        fetch_remote_manifest(client)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn sample_remote_json(updated_at: &str, free_model: &str) -> String {
        serde_json::json!({
            "version": 1,
            "updated_at": updated_at,
            "openrouter": {
                "free": {
                    "primary_model": free_model,
                    "fallback_models": ["vendor/alt-free:free", free_model, " ", "vendor/alt-free:free"],
                    "supports_vision": true,
                    "supports_reasoning": false,
                    "note": "Remote free note\n"
                },
                "balanced": {
                    "primary_model": "deepseek/deepseek-v4.1-flash",
                    "fallback_models": ["openai/gpt-6-luna"],
                    "supports_vision": true,
                    "supports_reasoning": true,
                    "note": "Remote balanced note"
                },
                "quality": {
                    "primary_model": "anthropic/claude-sonnet-5.5",
                    "fallback_models": ["x-ai/grok-4.7"],
                    "supports_vision": true,
                    "supports_reasoning": true,
                    "note": "Remote quality note"
                }
            }
        })
        .to_string()
    }

    fn temp_cache_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "mooshie-presets-test-{}-{}-{}.json",
            name,
            std::process::id(),
            uuid::Uuid::new_v4()
        ))
    }

    #[test]
    fn builtin_manifest_passes_validation() {
        let builtin = builtin_manifest();
        let json = serde_json::to_string(&builtin).unwrap();
        let validated = parse_and_validate(&json).unwrap();
        assert_eq!(validated, builtin);
        assert!(validated.openrouter.by_id("free").is_some());
        assert!(validated.openrouter.by_id("balanced").is_some());
        assert!(validated.openrouter.by_id("quality").is_some());
        assert!(validated.openrouter.by_id("unknown").is_none());
    }

    #[test]
    fn parse_rejects_wrong_version_empty_model_and_bad_json() {
        assert!(parse_and_validate("not json").is_err());
        let bad_ver =
            sample_remote_json("2026-12-01", "a/b:free").replace("\"version\":1", "\"version\":2");
        assert!(parse_and_validate(&bad_ver).is_err());
        let empty_primary = sample_remote_json("2026-12-01", "   ");
        assert!(parse_and_validate(&empty_primary).is_err());
        let whitespace_primary = sample_remote_json("2026-12-01", "bad model id");
        assert!(parse_and_validate(&whitespace_primary).is_err());
    }

    #[test]
    fn parse_deduplicates_and_caps_fallbacks() {
        let json = serde_json::json!({
            "version": 1,
            "updated_at": "2026-12-02",
            "openrouter": {
                "free": {
                    "primary_model": "a/primary:free",
                    "fallback_models": ["a/primary:free", "b/one:free", "b/one:free", "c/two:free", "d/three:free", "e/four:free", "f/five:free", "has space"],
                    "supports_vision": true,
                    "supports_reasoning": false,
                    "note": "hello\x07world"
                },
                "balanced": builtin_manifest().openrouter.balanced,
                "quality": builtin_manifest().openrouter.quality
            }
        })
        .to_string();
        let parsed = parse_and_validate(&json).unwrap();
        assert_eq!(
            parsed.openrouter.free.fallback_models,
            vec!["b/one:free", "c/two:free", "d/three:free", "e/four:free"]
        );
        assert_eq!(parsed.openrouter.free.note, "helloworld");
    }

    #[test]
    fn cache_freshness_respects_24h_ttl_and_future_timestamps() {
        let t0 = 1_700_000_000;
        assert!(is_cache_fresh(t0, t0));
        assert!(is_cache_fresh(t0, t0 + CACHE_TTL_SECS - 1));
        assert!(!is_cache_fresh(t0, t0 + CACHE_TTL_SECS));
        assert!(!is_cache_fresh(t0 + 10, t0));
        assert!(!is_cache_fresh(0, t0));
    }

    #[tokio::test]
    async fn cache_hit_within_24h_skips_fetch_and_refetches_after_expiry() {
        let path = temp_cache_path("ttl");
        let calls = AtomicUsize::new(0);
        let t0 = 1_700_000_000;

        let m1 = load_or_fetch_at(Some(&path), t0, false, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok(sample_remote_json("2026-12-02", "remote/v1:free")) }
        })
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(m1.openrouter.free.primary_model, "remote/v1:free");

        // Within 24h: served from disk cache without calling fetch.
        let m2 = load_or_fetch_at(Some(&path), t0 + CACHE_TTL_SECS - 60, false, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok(sample_remote_json("2026-12-03", "remote/v2:free")) }
        })
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(m2.openrouter.free.primary_model, "remote/v1:free");

        // After 24h: refetches and updates cache.
        let m3 = load_or_fetch_at(Some(&path), t0 + CACHE_TTL_SECS, false, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok(sample_remote_json("2026-12-03", "remote/v2:free")) }
        })
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(m3.openrouter.free.primary_model, "remote/v2:free");

        // force_refresh bypasses a fresh cache.
        let m4 = load_or_fetch_at(Some(&path), t0 + CACHE_TTL_SECS + 5, true, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok(sample_remote_json("2026-12-04", "remote/v3:free")) }
        })
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(m4.openrouter.free.primary_model, "remote/v3:free");

        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn network_or_json_failure_falls_back_cleanly() {
        let path = temp_cache_path("fallback");
        let t0 = 1_700_000_000;

        // No cache + broken fetch -> compiled-in fallback.
        let m1 = load_or_fetch_at(Some(&path), t0, false, || async {
            Ok("{invalid".to_string())
        })
        .await;
        assert_eq!(m1, builtin_manifest());

        // Seed cache with newer manifest, then expire cache and fail fetch -> keeps newer stale cache.
        let _ = load_or_fetch_at(Some(&path), t0, false, || async {
            Ok(sample_remote_json("2099-01-01", "remote/newer:free"))
        })
        .await;
        let m2 = load_or_fetch_at(Some(&path), t0 + CACHE_TTL_SECS + 1, false, || async {
            Err(AppError::LlmError("offline".into()))
        })
        .await;
        assert_eq!(m2.openrouter.free.primary_model, "remote/newer:free");

        // Seed cache with older date than builtin, then expire and fail fetch -> prefers newer builtin.
        let _ = load_or_fetch_at(Some(&path), t0 + CACHE_TTL_SECS + 10, true, || async {
            Ok(sample_remote_json("2020-01-01", "remote/old:free"))
        })
        .await;
        let m3 = load_or_fetch_at(Some(&path), t0 + (CACHE_TTL_SECS * 3), false, || async {
            Err(AppError::LlmError("offline".into()))
        })
        .await;
        assert_eq!(m3, builtin_manifest());

        let _ = std::fs::remove_file(&path);
    }
}
