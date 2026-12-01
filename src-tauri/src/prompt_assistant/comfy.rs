//! Comfy Credits / Partner LLM support via Comfy Org's OpenRouter proxy.
//!
//! Routes requests to `https://api.comfy.org/proxy/openrouter/api/v1/chat/completions`
//! using each user's own Comfy account API key (`X-API-KEY: ck_...`).
//! Mirrors the curated model list, storage upload flow, and reasoning flags from
//! ComfyUI's official `comfy_api_nodes/nodes_openrouter.py`.

use base64::Engine;
use serde::Deserialize;
use std::time::Duration;

use crate::error::AppError;

pub const COMFY_API_BASE: &str = "https://api.comfy.org";
pub const COMFY_OPENROUTER_BASE_URL: &str = "https://api.comfy.org/proxy/openrouter/api/v1";
pub const COMFY_DEFAULT_MODEL: &str = "google/gemini-3.5-flash";

pub const ERR_INSUFFICIENT_CREDITS: &str = "comfy_insufficient_credits";
pub const ERR_RATE_LIMITED: &str = "comfy_rate_limited";
pub const ERR_INVALID_KEY: &str = "comfy_invalid_key";

const STORAGE_URL: &str = "https://api.comfy.org/customers/storage";
const STORAGE_CREATE_TIMEOUT: Duration = Duration::from_secs(30);
const STORAGE_UPLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_STORAGE_JSON_BYTES: usize = 64 * 1024;
const USAGE_SOURCE: &str = "mooshieui";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasoningProfile {
    Off,
    Optional,
    Always,
}

#[derive(Debug, Clone, Copy)]
struct ComfyModelSpec {
    slug: &'static str,
    vision: bool,
    reasoning: ReasoningProfile,
}

/// Curated models supported by ComfyUI's `OpenRouterLLMNode` (`nodes_openrouter.py`).
const COMFY_MODELS: &[ComfyModelSpec] = &[
    // Vision + optional reasoning
    ComfyModelSpec {
        slug: "anthropic/claude-opus-5",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "anthropic/claude-opus-4.8",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "anthropic/claude-opus-4.7",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "anthropic/claude-fable-5",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "anthropic/claude-sonnet-5",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "anthropic/claude-haiku-4.5",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "openai/gpt-5.6-sol-pro",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "openai/gpt-5.6-sol",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "openai/gpt-5.6-terra-pro",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "openai/gpt-5.6-terra",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "openai/gpt-5.6-luna-pro",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "openai/gpt-5.6-luna",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "openai/gpt-5.5-pro",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "openai/gpt-5.5",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "google/gemini-3.5-flash",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "x-ai/grok-4.5",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "x-ai/grok-4.20",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "x-ai/grok-4.3",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "qwen/qwen3.6-plus",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "qwen/qwen3.6-flash",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "mistralai/mistral-medium-3-5",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "moonshotai/kimi-k3",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "moonshotai/kimi-k2.6",
        vision: true,
        reasoning: ReasoningProfile::Optional,
    },
    // Vision + always reasoning
    ComfyModelSpec {
        slug: "meta/muse-wonder",
        vision: true,
        reasoning: ReasoningProfile::Always,
    },
    ComfyModelSpec {
        slug: "meta/muse-spark-1.3",
        vision: true,
        reasoning: ReasoningProfile::Always,
    },
    ComfyModelSpec {
        slug: "meta/muse-ember",
        vision: true,
        reasoning: ReasoningProfile::Always,
    },
    // Vision + no reasoning toggle
    ComfyModelSpec {
        slug: "mistralai/mistral-large-2512",
        vision: true,
        reasoning: ReasoningProfile::Off,
    },
    // Text-only + optional reasoning
    ComfyModelSpec {
        slug: "deepseek/deepseek-v4-pro",
        vision: false,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "deepseek/deepseek-v4-flash",
        vision: false,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "deepseek/deepseek-v3.2",
        vision: false,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "z-ai/glm-4.6",
        vision: false,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "z-ai/glm-5",
        vision: false,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "moonshotai/kimi-k2-thinking",
        vision: false,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "perplexity/sonar-reasoning-pro",
        vision: false,
        reasoning: ReasoningProfile::Optional,
    },
    ComfyModelSpec {
        slug: "perplexity/sonar-deep-research",
        vision: false,
        reasoning: ReasoningProfile::Optional,
    },
    // Text-only + no reasoning toggle
    ComfyModelSpec {
        slug: "perplexity/sonar-pro",
        vision: false,
        reasoning: ReasoningProfile::Off,
    },
];

const STANDARD_EFFORTS: &[&str] = &["low", "medium", "high"];
const ALWAYS_EFFORTS: &[&str] = &["minimal", "low", "medium", "high"];

fn lookup_spec(model: &str) -> Option<&'static ComfyModelSpec> {
    let target = model.trim().to_ascii_lowercase();
    if target.is_empty() {
        return None;
    }
    COMFY_MODELS
        .iter()
        .find(|spec| spec.slug.eq_ignore_ascii_case(&target))
}

/// Curated model IDs available via Comfy Partner Nodes (`OpenRouterLLMNode`).
pub fn list_models() -> Vec<String> {
    COMFY_MODELS
        .iter()
        .map(|spec| spec.slug.to_string())
        .collect()
}

/// Cached/known vision support for curated Comfy OpenRouter models.
pub fn vision_support(model: &str) -> Option<bool> {
    lookup_spec(model).map(|spec| spec.vision)
}

/// Reasoning effort options and `always_on` flag for curated Comfy OpenRouter models.
pub fn reasoning_profile(model: &str) -> Option<(Vec<&'static str>, bool)> {
    let spec = lookup_spec(model)?;
    match spec.reasoning {
        ReasoningProfile::Off => None,
        ReasoningProfile::Optional => Some((STANDARD_EFFORTS.to_vec(), false)),
        ReasoningProfile::Always => Some((ALWAYS_EFFORTS.to_vec(), true)),
    }
}

/// True when the active request targets `https://api.comfy.org` (or provider `"comfy"`).
pub fn is_comfy_endpoint(provider_id: &str, base_url: &str) -> bool {
    if provider_id.trim().eq_ignore_ascii_case("comfy") {
        return true;
    }
    url::Url::parse(base_url.trim()).ok().is_some_and(|u| {
        u.host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("api.comfy.org"))
    })
}

/// Map Comfy API 401/402/403/429 responses to structured error codes so the UI can
/// show clear, actionable messages instead of raw HTTP noise.
pub fn map_http_error(
    provider_id: &str,
    base_url: &str,
    status: reqwest::StatusCode,
    detail: &str,
) -> Option<AppError> {
    if !is_comfy_endpoint(provider_id, base_url) {
        return None;
    }
    match status.as_u16() {
        402 => Some(AppError::LlmError(format!(
            "{ERR_INSUFFICIENT_CREDITS}: Comfy account has insufficient credits (HTTP 402){detail}"
        ))),
        429 => Some(AppError::LlmUnavailable(format!(
            "{ERR_RATE_LIMITED}: Comfy API rate limit reached (HTTP 429){detail}"
        ))),
        401 | 403 => Some(AppError::LlmError(format!(
            "{ERR_INVALID_KEY}: Comfy API key was rejected (HTTP {}){detail}",
            status.as_u16()
        ))),
        _ => None,
    }
}

#[derive(Deserialize)]
struct StorageCreateResponse {
    upload_url: String,
    download_url: String,
}

fn validate_https_url(raw: &str, field: &str) -> Result<url::Url, AppError> {
    let parsed = url::Url::parse(raw.trim())
        .map_err(|_| AppError::LlmError(format!("Comfy storage returned an invalid {field}.")))?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return Err(AppError::LlmError(format!(
            "Comfy storage returned a non-HTTPS {field}."
        )));
    }
    Ok(parsed)
}

/// Upload an image through Comfy's `/customers/storage` endpoint and return the
/// presigned download URL, matching `comfy_api_nodes/util/upload_helpers.py`.
pub async fn upload_image(
    client: &reqwest::Client,
    api_key: &str,
    img: &super::vision::VisionImage,
) -> Result<String, AppError> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(AppError::LlmError(
            "Comfy API key is required for storage upload.".into(),
        ));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(img.base64.trim())
        .map_err(|e| AppError::LlmError(format!("Invalid vision image base64: {e}")))?;

    let content_type = if img.media_type.trim().is_empty() {
        "image/jpeg"
    } else {
        img.media_type.trim()
    };
    let file_ext = match content_type {
        "image/png" => "png",
        "image/webp" => "webp",
        _ => "jpg",
    };

    let create_resp = client
        .post(STORAGE_URL)
        .header("X-API-KEY", key)
        .header("Comfy-Usage-Source", USAGE_SOURCE)
        .json(&serde_json::json!({
            "file_name": format!("image.{file_ext}"),
            "content_type": content_type,
        }))
        .timeout(STORAGE_CREATE_TIMEOUT)
        .send()
        .await
        .map_err(|e| AppError::LlmUnavailable(format!("Comfy storage request failed: {e}")))?;

    if !create_resp.status().is_success() {
        let mut resp = create_resp;
        let status = resp.status();
        let (body, _) = super::server::read_limited(&mut resp, 16 * 1024)
            .await
            .unwrap_or_default();
        let detail =
            crate::http_error::detail_suffix(status.as_u16(), &String::from_utf8_lossy(&body));
        if let Some(mapped) = map_http_error("comfy", COMFY_API_BASE, status, &detail) {
            return Err(mapped);
        }
        return Err(AppError::LlmError(format!(
            "Comfy storage returned {status}{detail}"
        )));
    }

    let json = super::server::bounded_json(
        create_resp,
        MAX_STORAGE_JSON_BYTES,
        "Comfy storage create response",
    )
    .await?;
    let parsed: StorageCreateResponse = serde_json::from_value(json)
        .map_err(|e| AppError::LlmError(format!("Unexpected Comfy storage response: {e}")))?;
    let upload_url = validate_https_url(&parsed.upload_url, "upload_url")?;
    let download_url = validate_https_url(&parsed.download_url, "download_url")?;

    // Presigned storage PUTs sign exact headers — do NOT attach X-API-KEY here.
    let put_resp = client
        .put(upload_url)
        .header("Content-Type", content_type)
        .body(bytes)
        .timeout(STORAGE_UPLOAD_TIMEOUT)
        .send()
        .await
        .map_err(|e| AppError::LlmUnavailable(format!("Comfy image upload failed: {e}")))?;

    if !put_resp.status().is_success() {
        return Err(AppError::LlmUnavailable(format!(
            "Comfy image upload returned HTTP {}",
            put_resp.status().as_u16()
        )));
    }

    Ok(download_url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_models_contains_expected_providers_without_duplicates() {
        let models = list_models();
        assert_eq!(models.len(), 36);
        assert!(models.iter().any(|m| m == "anthropic/claude-opus-5"));
        assert!(models.iter().any(|m| m == "google/gemini-3.5-flash"));
        assert!(models.iter().any(|m| m == "openai/gpt-5.6-sol"));
        assert!(models.iter().any(|m| m == "x-ai/grok-4.5"));
        assert!(models.iter().any(|m| m == "deepseek/deepseek-v4-flash"));
        assert!(models.iter().any(|m| m == "meta/muse-wonder"));
        let mut sorted = models.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), models.len());
    }

    #[test]
    fn vision_and_reasoning_profiles_match_curated_models() {
        assert_eq!(vision_support("google/gemini-3.5-flash"), Some(true));
        assert_eq!(vision_support("anthropic/claude-sonnet-5"), Some(true));
        assert_eq!(vision_support("deepseek/deepseek-v4-flash"), Some(false));
        assert_eq!(vision_support("unknown/model"), None);

        assert_eq!(
            reasoning_profile("google/gemini-3.5-flash"),
            Some((vec!["low", "medium", "high"], false))
        );
        assert_eq!(
            reasoning_profile("meta/muse-wonder"),
            Some((vec!["minimal", "low", "medium", "high"], true))
        );
        assert_eq!(reasoning_profile("mistralai/mistral-large-2512"), None);
        assert_eq!(reasoning_profile("perplexity/sonar-pro"), None);
    }

    #[test]
    fn is_comfy_endpoint_matches_exact_host_and_rejects_lookalikes() {
        assert!(is_comfy_endpoint("comfy", ""));
        assert!(is_comfy_endpoint("COMFY", ""));
        assert!(is_comfy_endpoint(
            "",
            "https://api.comfy.org/proxy/openrouter/api/v1"
        ));
        assert!(is_comfy_endpoint(
            "",
            "https://api.comfy.org/customers/storage"
        ));
        assert!(!is_comfy_endpoint("", "https://api.comfy.org.evil.com/v1"));
        assert!(!is_comfy_endpoint("", "https://sub.api.comfy.org/v1"));
        assert!(!is_comfy_endpoint(
            "openrouter",
            "https://openrouter.ai/api/v1"
        ));
    }

    #[test]
    fn map_http_error_handles_comfy_statuses_and_ignores_others() {
        let err_402 = map_http_error(
            "",
            COMFY_OPENROUTER_BASE_URL,
            reqwest::StatusCode::PAYMENT_REQUIRED,
            ": Insufficient credits",
        )
        .unwrap();
        assert!(!err_402.is_llm_unavailable());
        assert!(err_402.to_string().contains(ERR_INSUFFICIENT_CREDITS));

        let err_429 =
            map_http_error("comfy", "", reqwest::StatusCode::TOO_MANY_REQUESTS, "").unwrap();
        assert!(err_429.is_llm_unavailable());
        assert!(err_429.to_string().contains(ERR_RATE_LIMITED));

        let err_401 = map_http_error(
            "",
            COMFY_OPENROUTER_BASE_URL,
            reqwest::StatusCode::UNAUTHORIZED,
            "",
        )
        .unwrap();
        assert!(!err_401.is_llm_unavailable());
        assert!(err_401.to_string().contains(ERR_INVALID_KEY));

        let err_403 = map_http_error(
            "",
            COMFY_OPENROUTER_BASE_URL,
            reqwest::StatusCode::FORBIDDEN,
            "",
        )
        .unwrap();
        assert!(!err_403.is_llm_unavailable());
        assert!(err_403.to_string().contains(ERR_INVALID_KEY));

        assert!(map_http_error(
            "",
            COMFY_OPENROUTER_BASE_URL,
            reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            "",
        )
        .is_none());
        assert!(map_http_error(
            "openrouter",
            "https://openrouter.ai/api/v1",
            reqwest::StatusCode::PAYMENT_REQUIRED,
            "",
        )
        .is_none());
    }
}
