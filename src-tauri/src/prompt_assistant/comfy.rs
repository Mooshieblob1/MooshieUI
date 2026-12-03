//! Comfy Credits / Partner LLM support via Comfy Org's OpenRouter proxy.
//!
//! Routes requests to `https://api.comfy.org/proxy/openrouter/api/v1/chat/completions`
//! using each user's own Comfy account API key (`X-API-KEY: ck_...`).
//! Mirrors the curated model list, storage upload flow, and reasoning flags from
//! ComfyUI's official `comfy_api_nodes/nodes_openrouter.py`.

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use crate::error::AppError;

pub const COMFY_API_BASE: &str = "https://api.comfy.org";
pub const COMFY_OPENROUTER_BASE_URL: &str = "https://api.comfy.org/proxy/openrouter/api/v1";
pub const COMFY_DEFAULT_MODEL: &str = "google/gemini-3.5-flash";
pub const COMFY_DEFAULT_FALLBACKS: &[&str] = &[
    "x-ai/grok-4.20",
    "openai/gpt-5.6-luna",
    "anthropic/claude-haiku-4.5",
];

pub const PRICE_CREDITS_HEADER: &str = "X-Comfy-Credits-Used";

pub const ERR_INSUFFICIENT_CREDITS: &str = "comfy_insufficient_credits";
pub const ERR_RATE_LIMITED: &str = "comfy_rate_limited";
pub const ERR_INVALID_KEY: &str = "comfy_invalid_key";
pub const ERR_ACCOUNT_ISSUE: &str = "comfy_account_issue";

const STORAGE_URL: &str = "https://api.comfy.org/customers/storage";
const BALANCE_URL: &str = "https://api.comfy.org/customers/balance";
const EVENTS_URL_BASE: &str = "https://api.comfy.org/customers/events";
const EVENTS_PAGE_LIMIT: usize = 100;
const EVENTS_MAX_PAGES: usize = 3;
const STORAGE_CREATE_TIMEOUT: Duration = Duration::from_secs(30);
const STORAGE_UPLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const BALANCE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_STORAGE_JSON_BYTES: usize = 64 * 1024;
const MAX_BALANCE_JSON_BYTES: usize = 64 * 1024;
const MAX_EVENTS_JSON_BYTES: usize = 256 * 1024;
const MAX_NODES_FILE_BYTES: u64 = 256 * 1024;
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

/// Extract `_ModelSpec("<slug>", ...)` entries from ComfyUI's
/// `comfy_api_nodes/nodes_openrouter.py` while preserving order and deduplicating.
pub fn parse_nodes_openrouter_models(contents: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in contents.lines() {
        let trimmed = line.trim();
        let Some(after) = trimmed.strip_prefix("_ModelSpec(") else {
            continue;
        };
        let rest = after.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            continue;
        };
        let after_quote = &rest[quote.len_utf8()..];
        let Some(end) = after_quote.find(quote) else {
            continue;
        };
        let slug = after_quote[..end].trim();
        if !slug.is_empty()
            && slug.contains('/')
            && !slug.chars().any(|c| c.is_whitespace() || c.is_control())
            && seen.insert(slug.to_string())
        {
            out.push(slug.to_string());
        }
    }
    out
}

/// Read the local ComfyUI install's `nodes_openrouter.py` when present so new
/// partner models appear automatically between MooshieUI releases.
pub fn list_models_for_install(comfyui_path: Option<&str>) -> Vec<String> {
    let Some(base) = comfyui_path.map(str::trim).filter(|p| !p.is_empty()) else {
        return list_models();
    };
    let path = Path::new(base)
        .join("comfy_api_nodes")
        .join("nodes_openrouter.py");
    let Ok(file) = std::fs::File::open(path) else {
        return list_models();
    };
    let mut contents = String::new();
    if file
        .take(MAX_NODES_FILE_BYTES)
        .read_to_string(&mut contents)
        .is_err()
    {
        return list_models();
    }
    let parsed = parse_nodes_openrouter_models(&contents);
    if parsed.is_empty() {
        list_models()
    } else {
        parsed
    }
}

/// Attach standard Comfy Org API key and telemetry headers to requests sent
/// directly to `https://api.comfy.org`. Never attach to presigned URLs.
pub fn attach_comfy_headers(
    mut req: reqwest::RequestBuilder,
    api_key: &str,
) -> reqwest::RequestBuilder {
    let key = api_key.trim();
    if !key.is_empty() {
        req = req.header("X-API-KEY", key);
    }
    req.header("Comfy-Usage-Source", USAGE_SOURCE)
        .header(
            "Comfy-Env",
            if cfg!(feature = "desktop") {
                "desktop"
            } else {
                "server"
            },
        )
        .header("Comfy-Core-Version", env!("CARGO_PKG_VERSION"))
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

/// Map Comfy API 401/402/403/409/429 responses to structured error codes so the UI
/// can show clear, actionable messages instead of raw HTTP noise.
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
        409 => Some(AppError::LlmError(format!(
            "{ERR_ACCOUNT_ISSUE}: There is a problem with your Comfy account (HTTP 409){detail}"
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

/// Sanitized Comfy Credits balance and paid-eligibility summary for the UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ComfyCreditsStatus {
    pub configured: bool,
    pub eligible: bool,
    pub has_credits: bool,
    pub has_purchased_credits: bool,
    pub effective_balance_usd: f64,
    pub prepaid_balance_usd: f64,
    pub cloud_credit_balance_usd: f64,
    pub currency: String,
    pub error: Option<String>,
}

impl Default for ComfyCreditsStatus {
    fn default() -> Self {
        Self {
            configured: false,
            eligible: false,
            has_credits: false,
            has_purchased_credits: false,
            effective_balance_usd: 0.0,
            prepaid_balance_usd: 0.0,
            cloud_credit_balance_usd: 0.0,
            currency: "usd".to_string(),
            error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedBalance {
    pub effective_cents: i64,
    pub prepaid_cents: i64,
    pub cloud_credit_cents: i64,
    pub currency: String,
}

fn json_cents(obj: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> Option<i64> {
    for key in keys {
        let Some(val) = obj.get(*key) else {
            continue;
        };
        if let Some(n) = val.as_i64() {
            return Some(n);
        }
        if let Some(n) = val.as_f64().filter(|f| f.is_finite()) {
            return Some(n.round() as i64);
        }
    }
    None
}

/// Parse `/customers/balance` JSON. Comfy's frontend treats `*_micros` fields on
/// `/customers/balance` as cents (`centsToCredits = round(e * 211 / 100)`), and
/// newer payloads also carry `*_cents`.
pub fn parse_balance_json(value: &serde_json::Value) -> Result<ParsedBalance, AppError> {
    let obj = value
        .as_object()
        .ok_or_else(|| AppError::LlmError("Unexpected Comfy balance response.".into()))?;
    let amount = json_cents(obj, &["amount_cents", "amount_micros"]).unwrap_or(0);
    let effective_cents = json_cents(
        obj,
        &[
            "effective_balance_cents",
            "effective_balance_micros",
            "amount_cents",
            "amount_micros",
        ],
    )
    .unwrap_or(amount);
    let prepaid_cents =
        json_cents(obj, &["prepaid_balance_cents", "prepaid_balance_micros"]).unwrap_or(0);
    let cloud_credit_cents = json_cents(
        obj,
        &["cloud_credit_balance_cents", "cloud_credit_balance_micros"],
    )
    .unwrap_or(0);
    let currency = obj
        .get("currency")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "usd".to_string());
    Ok(ParsedBalance {
        effective_cents,
        prepaid_cents,
        cloud_credit_cents,
        currency,
    })
}

/// True when `/customers/events` includes a paid credit purchase (`credit_added`,
/// `topup_completed`) or an active subscription/invoice payment (`subscription_created`,
/// `subscription_renewed`, `subscription_updated`, `invoice_paid`, `payment_succeeded`).
pub fn events_show_purchase(value: &serde_json::Value) -> bool {
    let Some(items) = extract_event_items(value) else {
        return false;
    };
    items.iter().any(|entry| {
        entry
            .get("event_type")
            .and_then(|v| v.as_str())
            .is_some_and(|t| {
                let lower = t.trim().to_ascii_lowercase();
                matches!(
                    lower.as_str(),
                    "credit_added"
                        | "topup_completed"
                        | "subscription_created"
                        | "subscription_renewed"
                        | "subscription_updated"
                        | "invoice_paid"
                        | "payment_succeeded"
                )
            })
    })
}

fn extract_event_items(value: &serde_json::Value) -> Option<&[serde_json::Value]> {
    value
        .as_array()
        .or_else(|| value.get("events").and_then(|v| v.as_array()))
        .or_else(|| value.get("data").and_then(|v| v.as_array()))
        .map(Vec::as_slice)
}

fn cents_to_usd(cents: i64) -> f64 {
    (cents.max(0) as f64) / 100.0
}

/// Query `api.comfy.org/customers/balance` (and `/customers/events` if needed)
/// with the user's `ck_...` key to verify active balance + prior purchase.
pub async fn fetch_credits_status(
    client: &reqwest::Client,
    api_key: Option<&str>,
) -> ComfyCreditsStatus {
    let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) else {
        return ComfyCreditsStatus::default();
    };
    let mut base_status = ComfyCreditsStatus {
        configured: true,
        ..ComfyCreditsStatus::default()
    };

    let mut resp = match attach_comfy_headers(
        client
            .get(BALANCE_URL)
            .header("Accept", "application/json")
            .timeout(BALANCE_TIMEOUT),
        key,
    )
    .send()
    .await
    {
        Ok(r) => r,
        Err(e) => {
            base_status.error = Some(format!("Could not reach Comfy API: {e}"));
            return base_status;
        }
    };

    if !resp.status().is_success() {
        let status = resp.status();
        let (body, _) = super::server::read_limited(&mut resp, 16 * 1024)
            .await
            .unwrap_or_default();
        let detail =
            crate::http_error::detail_suffix(status.as_u16(), &String::from_utf8_lossy(&body));
        if matches!(status.as_u16(), 401 | 403) {
            base_status.error = Some(format!(
                "{ERR_INVALID_KEY}: Comfy API key was rejected (HTTP {}){detail}",
                status.as_u16()
            ));
        } else {
            base_status.error = Some(format!("Comfy balance returned {status}{detail}"));
        }
        return base_status;
    }

    let json =
        match super::server::bounded_json(resp, MAX_BALANCE_JSON_BYTES, "Comfy balance response")
            .await
        {
            Ok(v) => v,
            Err(e) => {
                base_status.error = Some(e.to_string());
                return base_status;
            }
        };
    let parsed = match parse_balance_json(&json) {
        Ok(p) => p,
        Err(e) => {
            base_status.error = Some(e.to_string());
            return base_status;
        }
    };

    let has_credits = parsed.effective_cents > 0;
    let mut has_purchased_credits = parsed.prepaid_cents > 0;
    if has_credits && !has_purchased_credits {
        for page in 1..=EVENTS_MAX_PAGES {
            let url = format!("{EVENTS_URL_BASE}?page={page}&limit={EVENTS_PAGE_LIMIT}");
            let Ok(events_resp) = attach_comfy_headers(
                client
                    .get(&url)
                    .header("Accept", "application/json")
                    .timeout(BALANCE_TIMEOUT),
                key,
            )
            .send()
            .await
            else {
                break;
            };
            if !events_resp.status().is_success() {
                break;
            }
            let Ok(events_json) = super::server::bounded_json(
                events_resp,
                MAX_EVENTS_JSON_BYTES,
                "Comfy customer events",
            )
            .await
            else {
                break;
            };
            if events_show_purchase(&events_json) {
                has_purchased_credits = true;
                break;
            }
            let item_count = extract_event_items(&events_json).map_or(0, |items| items.len());
            if item_count < EVENTS_PAGE_LIMIT {
                break;
            }
        }
    }

    ComfyCreditsStatus {
        configured: true,
        eligible: has_credits && has_purchased_credits,
        has_credits,
        has_purchased_credits,
        effective_balance_usd: cents_to_usd(parsed.effective_cents),
        prepaid_balance_usd: cents_to_usd(parsed.prepaid_cents),
        cloud_credit_balance_usd: cents_to_usd(parsed.cloud_credit_cents),
        currency: parsed.currency,
        error: None,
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

/// Upload raw image/media bytes through Comfy's `/customers/storage` endpoint
/// and return the presigned download URL.
pub async fn upload_bytes(
    client: &reqwest::Client,
    api_key: &str,
    bytes: Vec<u8>,
    file_name: &str,
    content_type: &str,
) -> Result<String, AppError> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(AppError::LlmError(
            "Comfy API key is required for storage upload.".into(),
        ));
    }

    let create_resp = attach_comfy_headers(
        client
            .post(STORAGE_URL)
            .json(&serde_json::json!({
                "file_name": file_name,
                "content_type": content_type,
            }))
            .timeout(STORAGE_CREATE_TIMEOUT),
        key,
    )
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

    // Presigned storage PUTs sign exact headers -- do NOT attach X-API-KEY here.
    let put_resp = client
        .put(upload_url)
        .header("Content-Type", content_type)
        .body(bytes)
        .timeout(STORAGE_UPLOAD_TIMEOUT)
        .send()
        .await
        .map_err(|e| AppError::LlmUnavailable(format!("Comfy upload failed: {e}")))?;

    if !put_resp.status().is_success() {
        return Err(AppError::LlmUnavailable(format!(
            "Comfy upload returned HTTP {}",
            put_resp.status().as_u16()
        )));
    }

    Ok(download_url.to_string())
}

/// Upload a vision image through Comfy's `/customers/storage` endpoint and
/// return the presigned download URL, matching `comfy_api_nodes/util/upload_helpers.py`.
pub async fn upload_image(
    client: &reqwest::Client,
    api_key: &str,
    img: &super::vision::VisionImage,
) -> Result<String, AppError> {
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

    upload_bytes(
        client,
        api_key,
        bytes,
        &format!("image.{file_ext}"),
        content_type,
    )
    .await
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

        let err_409 = map_http_error("comfy", "", reqwest::StatusCode::CONFLICT, "").unwrap();
        assert!(!err_409.is_llm_unavailable());
        assert!(err_409.to_string().contains(ERR_ACCOUNT_ISSUE));
    }

    #[test]
    fn parse_balance_and_events_gate_on_paid_positive_balance() {
        let bonus_only = serde_json::json!({
            "amount_micros": 500,
            "prepaid_balance_micros": 0,
            "cloud_credit_balance_micros": 500,
            "currency": "usd"
        });
        let b1 = parse_balance_json(&bonus_only).unwrap();
        assert_eq!(b1.effective_cents, 500);
        assert_eq!(b1.prepaid_cents, 0);
        assert_eq!(cents_to_usd(b1.effective_cents), 5.0);
        assert!(!events_show_purchase(&serde_json::json!({
            "events": [{ "event_type": "account_created" }]
        })));
        assert!(events_show_purchase(&serde_json::json!({
            "events": [
                { "event_type": "api_usage_completed" },
                { "event_type": "topup_completed" }
            ]
        })));
        assert!(events_show_purchase(&serde_json::json!({
            "data": [{ "event_type": "credit_added" }]
        })));

        let zero_prepaid = serde_json::json!({
            "effective_balance_cents": 0,
            "prepaid_balance_cents": 0,
            "currency": "USD"
        });
        let b2 = parse_balance_json(&zero_prepaid).unwrap();
        assert_eq!(b2.effective_cents, 0);
        assert_eq!(b2.currency, "usd");
    }

    #[test]
    fn parse_nodes_openrouter_models_extracts_unique_slugs() {
        let sample = r#"
MODELS: list[_ModelSpec] = [
    _ModelSpec("anthropic/claude-opus-5", "frontier_reasoning", 0.1, 0.2),
    _ModelSpec('google/gemini-3.5-flash', 'reasoning', 0.1, 0.2),
    _ModelSpec("anthropic/claude-opus-5", "frontier_reasoning", 0.1, 0.2),
    _ModelSpec("invalid_no_slash", "standard", 0.1, 0.2),
]
"#;
        assert_eq!(
            parse_nodes_openrouter_models(sample),
            vec![
                "anthropic/claude-opus-5".to_string(),
                "google/gemini-3.5-flash".to_string()
            ]
        );
    }

    #[test]
    fn events_show_purchase_accepts_subscription_and_invoice_events() {
        for event_type in [
            "credit_added",
            "topup_completed",
            "subscription_created",
            "subscription_renewed",
            "subscription_updated",
            "invoice_paid",
            "payment_succeeded",
        ] {
            assert!(
                events_show_purchase(&serde_json::json!({
                    "events": [
                        { "event_type": "api_usage_completed" },
                        { "event_type": event_type }
                    ]
                })),
                "{event_type} should qualify as paid"
            );
        }
        assert!(!events_show_purchase(&serde_json::json!({
            "events": [
                { "event_type": "api_usage_completed" },
                { "event_type": "bonus_granted" }
            ]
        })));
    }
}
