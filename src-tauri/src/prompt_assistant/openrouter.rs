//! OpenRouter-specific status lookup and actionable error mapping.
//!
//! Queries `GET https://openrouter.ai/api/v1/key` (never `/api/v1/credits`,
//! which requires a management key and returns 403 for standard PKCE OAuth
//! keys) and strips everything down to non-secret fields before returning to
//! the UI.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::config::AppConfig;
use crate::error::AppError;

const KEY_STATUS_URL: &str = "https://openrouter.ai/api/v1/key";
const KEY_STATUS_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_KEY_RESPONSE_BYTES: usize = 64 * 1024;
const ERROR_BODY_LIMIT: usize = 16 * 1024;

pub const ERR_INSUFFICIENT_CREDITS: &str = "openrouter_insufficient_credits";
pub const ERR_RATE_LIMITED: &str = "openrouter_rate_limited";
pub const ERR_FREE_RATE_LIMITED: &str = "openrouter_free_rate_limited";

/// Sanitized OpenRouter key metadata safe to return to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OpenRouterKeyStatus {
    pub is_free_tier: bool,
    pub limit: Option<f64>,
    pub limit_remaining: Option<f64>,
    pub usage: f64,
}

/// Extract sanitized account/key status from `GET /api/v1/key` JSON.
pub fn parse_key_status(value: &serde_json::Value) -> Result<OpenRouterKeyStatus, AppError> {
    let data = value
        .get("data")
        .and_then(|d| d.as_object())
        .ok_or_else(|| AppError::LlmError("Unexpected OpenRouter key status response.".into()))?;
    let is_free_tier = data
        .get("is_free_tier")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let limit = data
        .get("limit")
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite() && *n >= 0.0);
    let limit_remaining = data
        .get("limit_remaining")
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite());
    let usage = data
        .get("usage")
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite() && *n >= 0.0)
        .unwrap_or(0.0);
    Ok(OpenRouterKeyStatus {
        is_free_tier,
        limit,
        limit_remaining,
        usage,
    })
}

/// Check the user's stored OpenRouter key status via `/api/v1/key`.
/// Never leaks the key itself back to callers.
pub async fn fetch_key_status(
    client: &reqwest::Client,
    config: &RwLock<AppConfig>,
) -> Result<OpenRouterKeyStatus, AppError> {
    let (provider_id, api_key) = {
        let cfg = config.read().await;
        (cfg.llm_provider.clone(), cfg.llm_api_key())
    };
    if provider_id != "openrouter" {
        return Err(AppError::LlmError(
            "OpenRouter is not the active provider.".into(),
        ));
    }
    if api_key.trim().is_empty() {
        return Err(AppError::LlmError(
            "OpenRouter is not connected yet. Sign in or paste an API key first.".into(),
        ));
    }

    let mut resp = client
        .get(KEY_STATUS_URL)
        .bearer_auth(api_key.trim())
        .header("Accept", "application/json")
        .timeout(KEY_STATUS_TIMEOUT)
        .send()
        .await
        .map_err(|e| AppError::LlmError(format!("Could not reach OpenRouter: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        if matches!(status.as_u16(), 401 | 403) {
            return Err(AppError::LlmError(format!(
                "OpenRouter rejected the stored key (HTTP {}). Sign in again or paste a new key.",
                status.as_u16()
            )));
        }
        let body = super::server::read_limited(&mut resp, ERROR_BODY_LIMIT)
            .await
            .map(|(bytes, _)| bytes)
            .unwrap_or_default();
        let detail =
            crate::http_error::detail_suffix(status.as_u16(), &String::from_utf8_lossy(&body));
        return Err(AppError::LlmError(format!(
            "OpenRouter key status returned {status}{detail}"
        )));
    }

    let json =
        super::server::bounded_json(resp, MAX_KEY_RESPONSE_BYTES, "OpenRouter key status").await?;
    parse_key_status(&json)
}

/// True when the active request targets OpenRouter (by provider id or base URL host).
pub fn is_openrouter_endpoint(provider_id: &str, base_url: &str) -> bool {
    if provider_id.trim().eq_ignore_ascii_case("openrouter") {
        return true;
    }
    url::Url::parse(base_url.trim())
        .ok()
        .and_then(|u| {
            u.host_str().map(|host| {
                let host = host.to_ascii_lowercase();
                host == "openrouter.ai" || host.ends_with(".openrouter.ai")
            })
        })
        .unwrap_or(false)
}

/// Map OpenRouter 402 (insufficient credits) and 429 (rate limit) HTTP responses
/// to structured error codes that the UI renders with quick recovery actions.
///
/// 402 becomes a non-unavailable [`AppError::LlmError`] so a fallback chain stops
/// instead of burning through remaining models on an empty balance.
/// 429 stays [`AppError::LlmUnavailable`] so the fallback chain still tries the
/// remaining fallback models before surfacing the error.
pub fn map_http_error(
    provider_id: &str,
    base_url: &str,
    status: reqwest::StatusCode,
    model: &str,
    detail: &str,
) -> Option<AppError> {
    if !is_openrouter_endpoint(provider_id, base_url) {
        return None;
    }
    match status.as_u16() {
        402 => Some(AppError::LlmError(format!(
            "{ERR_INSUFFICIENT_CREDITS}: OpenRouter account has insufficient credits (HTTP 402){detail}"
        ))),
        429 => {
            let code = if model.trim().ends_with(":free") {
                ERR_FREE_RATE_LIMITED
            } else {
                ERR_RATE_LIMITED
            };
            Some(AppError::LlmUnavailable(format!(
                "{code}: OpenRouter rate limit reached (HTTP 429){detail}"
            )))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_key_status_free_tier_with_null_limits() {
        let payload = json!({
            "data": {
                "label": "sk-or-v1-abc...",
                "limit": null,
                "limit_remaining": null,
                "is_free_tier": true,
                "usage": 0.0
            }
        });
        let status = parse_key_status(&payload).unwrap();
        assert!(status.is_free_tier);
        assert_eq!(status.limit, None);
        assert_eq!(status.limit_remaining, None);
        assert_eq!(status.usage, 0.0);
    }

    #[test]
    fn parse_key_status_paid_tier_with_limit_and_remaining() {
        let payload = json!({
            "data": {
                "label": "MooshieUI Key",
                "limit": 10.0,
                "limit_remaining": 4.8,
                "is_free_tier": false,
                "usage": 5.2,
                "usage_daily": 0.12
            }
        });
        let status = parse_key_status(&payload).unwrap();
        assert!(!status.is_free_tier);
        assert_eq!(status.limit, Some(10.0));
        assert_eq!(status.limit_remaining, Some(4.8));
        assert_eq!(status.usage, 5.2);
        // Ensure serialization never includes label or extraneous fields.
        let serialized = serde_json::to_string(&status).unwrap();
        assert!(!serialized.contains("MooshieUI Key"));
        assert!(!serialized.contains("usage_daily"));
    }

    #[test]
    fn parse_key_status_rejects_missing_data_object() {
        assert!(parse_key_status(&json!({})).is_err());
        assert!(parse_key_status(&json!({ "data": null })).is_err());
    }

    #[test]
    fn map_http_error_402_returns_non_unavailable_insufficient_credits() {
        let err = map_http_error(
            "openrouter",
            "https://openrouter.ai/api/v1",
            reqwest::StatusCode::PAYMENT_REQUIRED,
            "deepseek/deepseek-v4.1-flash",
            ": Insufficient credits",
        )
        .unwrap();
        assert!(!err.is_llm_unavailable());
        let msg = err.to_string();
        assert!(msg.contains(ERR_INSUFFICIENT_CREDITS), "{msg}");
        assert!(msg.contains("HTTP 402"), "{msg}");
    }

    #[test]
    fn map_http_error_429_distinguishes_free_and_paid_models_and_stays_retryable() {
        let free_err = map_http_error(
            "",
            "https://openrouter.ai/api/v1",
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            "google/gemma-4-31b-it:free",
            ": Rate limit exceeded",
        )
        .unwrap();
        assert!(free_err.is_llm_unavailable());
        assert!(free_err.to_string().contains(ERR_FREE_RATE_LIMITED));

        let paid_err = map_http_error(
            "openrouter",
            "https://openrouter.ai/api/v1",
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            "deepseek/deepseek-v4.1-flash",
            "",
        )
        .unwrap();
        assert!(paid_err.is_llm_unavailable());
        assert!(paid_err.to_string().contains(ERR_RATE_LIMITED));
    }

    #[test]
    fn map_http_error_ignores_non_openrouter_or_other_statuses() {
        assert!(map_http_error(
            "openai",
            "https://api.openai.com/v1",
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            "gpt-4o-mini",
            "",
        )
        .is_none());
        assert!(map_http_error(
            "openrouter",
            "https://openrouter.ai/api/v1",
            reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            "deepseek/deepseek-v4.1-flash",
            "",
        )
        .is_none());
        assert!(is_openrouter_endpoint("", "https://openrouter.ai/api/v1"));
        assert!(!is_openrouter_endpoint(
            "",
            "https://openrouter.ai.evil.com/v1"
        ));
    }
}
