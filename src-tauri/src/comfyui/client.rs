use reqwest::multipart;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::comfyui::types::*;
use crate::error::AppError;
use crate::state::AppState;

fn is_optional_model_category(category: &str) -> bool {
    matches!(
        category,
        "diffusion_models"
            | "unet"
            | "unet_gguf"
            | "text_encoders"
            | "clip"
            | "clip_gguf"
            | "controlnet"
            | "ultralytics"
            | "model_patches"
            | "optical_flow"
            | "latent_upscale_models"
    )
}

pub fn is_huggingface_url(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .filter(|parsed| matches!(parsed.scheme(), "http" | "https"))
        .and_then(|parsed| {
            parsed
                .host_str()
                .map(|host| host.trim_end_matches('.').to_ascii_lowercase())
        })
        .is_some_and(|host| {
            host == "huggingface.co"
                || host.ends_with(".huggingface.co")
                || host == "hf.co"
                || host.ends_with(".hf.co")
        })
}

/// Whether `url` is a first-party Hugging Face Hub endpoint that should receive
/// an `Authorization: Bearer` header.
///
/// Rejects plain `http://`, userinfo URLs, third-party CDNs / S3 / CloudFront /
/// XetHub / `cdn-lfs*` hosts, and URLs carrying pre-signed signature parameters
/// so the user's token is never leaked to storage or CDN hosts.
pub fn should_send_hf_auth_to_url(url: &reqwest::Url) -> bool {
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
    else {
        return false;
    };
    let is_first_party_host = host == "huggingface.co"
        || host == "www.huggingface.co"
        || host == "hf.co"
        || host == "www.hf.co"
        || (host.ends_with(".huggingface.co") && !host.starts_with("cdn-lfs"));
    if !is_first_party_host {
        return false;
    }
    !url.query_pairs().any(|(k, _)| {
        matches!(
            k.to_ascii_lowercase().as_str(),
            "signature"
                | "x-amz-signature"
                | "x-amz-credential"
                | "key-pair-id"
                | "expires"
                | "policy"
        )
    })
}

pub(crate) fn is_civitai_url(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(|host| host.to_ascii_lowercase()))
        .is_some_and(|host| host == "civitai.com" || host.ends_with(".civitai.com"))
}

/// Returns true when a non-2xx upload response looks like a JSON-only gateway
/// rejecting the multipart request rather than a ComfyUI error.
///
/// The previous heuristic (`body.contains("application/json")`) was too broad:
/// any ComfyUI JSON 4xx response body would match it. We now require:
///   - HTTP 415 (Unsupported Media Type) — ComfyUI never emits this; always a proxy.
///   - HTTP 400/413/422 with a body that mentions multipart, content-type, or
///     "unsupported media type" — patterns specific to a proxy rejecting the
///     multipart form; a plain ComfyUI error body does not use these terms.
fn is_proxy_upload_rejection(status: u16, body: &str) -> bool {
    // 415 Unsupported Media Type is unambiguously a content-negotiation rejection.
    // ComfyUI itself never returns 415.
    if status == 415 {
        return true;
    }
    // For other 4xx statuses only flag as proxy if the body mentions
    // multipart-specific terms. A plain ComfyUI JSON error must pass through.
    if matches!(status, 400 | 413 | 422) {
        let body_lc = body.to_lowercase();
        return body_lc.contains("multipart")
            || body_lc.contains("content-type")
            || body_lc.contains("unsupported media type");
    }
    false
}

/// Extract the host (and port if non-default) from a URL string,
/// falling back to the raw URL if parsing fails.
fn host_from_url(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .map(|parsed| {
            let host = parsed.host_str().unwrap_or(url).to_string();
            match parsed.port() {
                Some(port) => format!("{}:{}", host, port),
                None => host,
            }
        })
        .unwrap_or_else(|| url.to_string())
}

/// Classify a failed upload response. Returns a dedicated
/// `upload_rejected_non_multipart:` error for proxy/gateway rejections so the
/// frontend can render an actionable message, and a standard `ApiError` for
/// all other non-2xx responses.
fn classify_upload_error(url: &str, status: u16, body: &str) -> AppError {
    if is_proxy_upload_rejection(status, body) {
        let host = host_from_url(url);
        // Keep the raw body available but cap it so it doesn't flood logs.
        // Cut on a char boundary: a byte slice panics when a proxy's error
        // page puts a multibyte character across the 300-byte mark.
        let truncated = match body.char_indices().nth(300) {
            Some((end, _)) => format!("{}... (truncated)", &body[..end]),
            None => body.to_string(),
        };
        log::warn!(
            "Upload rejected by proxy at {}: HTTP {} -- {}",
            host,
            status,
            truncated
        );
        AppError::Other(format!(
            "upload_rejected_non_multipart:{}|{}|{}",
            host, status, truncated
        ))
    } else {
        AppError::ApiError {
            status,
            message: crate::http_error::readable_body("ComfyUI", status, body),
        }
    }
}

/// Resolve the effective Hugging Face token from `AppConfig` (supporting
/// `env:NAME` via `key_source`), falling back to standard Hugging Face
/// environment variables when no token is configured in `AppConfig`.
pub fn resolve_hf_token(config: Option<&crate::config::AppConfig>) -> Option<String> {
    if let Some(cfg) = config {
        if let Some(raw) = cfg
            .hf_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return crate::key_source::resolve(Some(raw));
        }
    }

    ["HF_TOKEN", "HUGGINGFACE_HUB_TOKEN", "HUGGINGFACE_TOKEN"]
        .iter()
        .find_map(|key| {
            std::env::var(key)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|value| !value.is_empty())
        })
}

/// Build the `Authorization: Bearer <token>` header value from `AppConfig` (or
/// fallback HF env vars), if a token is available.
pub fn huggingface_auth_header(config: &crate::config::AppConfig) -> Option<String> {
    resolve_hf_token(Some(config)).map(|token| format!("Bearer {token}"))
}

pub fn huggingface_token_for_url_with_config(
    url: &str,
    config: Option<&crate::config::AppConfig>,
) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if !should_send_hf_auth_to_url(&parsed) {
        return None;
    }
    resolve_hf_token(config)
}

pub fn huggingface_token_for_url(url: &str) -> Option<String> {
    huggingface_token_for_url_with_config(url, None)
}

/// Execute an HTTP request using a no-redirect client and follow up to 10
/// redirects manually, attaching `Authorization: Bearer <token>` ONLY on hops
/// whose URL passes [`should_send_hf_auth_to_url`].
pub async fn send_hf_safe_request(
    no_redirect_client: &reqwest::Client,
    method: reqwest::Method,
    initial_url: &str,
    hf_token: Option<&str>,
    headers: &[(&str, &str)],
    timeout: Option<std::time::Duration>,
) -> Result<reqwest::Response, AppError> {
    const MAX_REDIRECTS: usize = 10;

    let mut current_url =
        reqwest::Url::parse(initial_url).map_err(|_| AppError::Other("Invalid URL".into()))?;
    if !matches!(current_url.scheme(), "http" | "https") {
        return Err(AppError::Other("Unsupported URL scheme".into()));
    }
    let mut current_method = method;
    let clean_token = hf_token.map(str::trim).filter(|t| !t.is_empty());

    for _hop in 0..=MAX_REDIRECTS {
        let mut req = no_redirect_client.request(current_method.clone(), current_url.clone());
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        if let Some(token) = clean_token {
            if should_send_hf_auth_to_url(&current_url) {
                req = req.bearer_auth(token);
            }
        }
        if let Some(dur) = timeout {
            req = req.timeout(dur);
        }

        let resp = req.send().await.map_err(reqwest::Error::without_url)?;
        if !resp.status().is_redirection() {
            return Ok(resp);
        }

        let Some(location) = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
        else {
            return Ok(resp);
        };

        let next_url = current_url
            .join(location)
            .map_err(|_| AppError::Other("Invalid redirect URL".into()))?;
        if !matches!(next_url.scheme(), "http" | "https") {
            return Err(AppError::Other("Unsupported redirect URL scheme".into()));
        }
        if current_url.scheme() == "https" && next_url.scheme() != "https" {
            return Err(AppError::Other(
                "Refusing insecure redirect from HTTPS to HTTP".into(),
            ));
        }

        if resp.status() == reqwest::StatusCode::SEE_OTHER
            && current_method != reqwest::Method::HEAD
        {
            current_method = reqwest::Method::GET;
        }
        current_url = next_url;
    }

    Err(AppError::Other(
        "Too many redirects while contacting Hugging Face".into(),
    ))
}

/// A URL safe to show in an error or log line: no query string, fragment or
/// userinfo. The Model Hub appends the CivitAI key as `?token=`, and signed
/// CDN links carry credentials in the query, so those parts never leave here.
pub fn redact_url_for_display(url: &str) -> String {
    match reqwest::Url::parse(url) {
        Ok(mut parsed) => {
            parsed.set_query(None);
            parsed.set_fragment(None);
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            parsed.to_string()
        }
        Err(_) => url.split(['?', '#']).next().unwrap_or_default().to_string(),
    }
}

pub fn download_status_error_message(url: &str, status: reqwest::StatusCode) -> String {
    let shown = redact_url_for_display(url);
    let url = shown.as_str();
    if is_huggingface_url(url) && matches!(status.as_u16(), 401 | 403) {
        format!(
            "Failed to download {url}: HTTP {status}. This Hugging Face file requires access; add a Hugging Face token in Settings or the Model Hub (or set HF_TOKEN), or install the file manually."
        )
    } else if is_civitai_url(url) && matches!(status.as_u16(), 401 | 403 | 404) {
        format!(
            "Failed to download {url}: HTTP {status}. CivitAI rejected this download. The model version may have been removed, or it requires an account that can view restricted/mature content. Add a valid CivitAI API key in Settings (it is shared with the Model Hub) and confirm your account can access this model."
        )
    } else {
        format!("Failed to download {url}: HTTP {status}")
    }
}

/// Decode a percent-encoded string (`%XX` sequences). Invalid sequences are kept
/// verbatim. Used for RFC 5987 `filename*=UTF-8''...` Content-Disposition values.
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether `filename` and `subfolder` name a file inside ComfyUI's output
/// directory for a `/view` request.
///
/// The filename must be one plain path component. The subfolder may nest
/// (ComfyUI reports `audio` or `a/b`, with backslashes on Windows), but it must
/// be relative and every piece of it a plain component: no `..`, no root, no
/// drive prefix.
pub(crate) fn is_safe_view_target(filename: &str, subfolder: &str) -> bool {
    use crate::commands::api::is_single_safe_filename;
    is_single_safe_filename(filename)
        && !subfolder.starts_with(['/', '\\'])
        && subfolder
            .split(['/', '\\'])
            .filter(|part| !part.is_empty())
            .all(is_single_safe_filename)
}

/// Build the `/view` request for an output image.
///
/// Both values reach us from REST callers. Anything that is not a plain
/// output-relative name is refused, and reqwest encodes the query so a
/// `&type=input` smuggled into either value stays inside that value.
fn output_view_request(
    client: &reqwest::Client,
    base_url: &str,
    filename: &str,
    subfolder: &str,
) -> Result<reqwest::RequestBuilder, AppError> {
    if !is_safe_view_target(filename, subfolder) {
        return Err(AppError::Other("Invalid output image path".to_string()));
    }
    Ok(client.get(format!("{base_url}/view")).query(&[
        ("filename", filename),
        ("subfolder", subfolder),
        ("type", "output"),
    ]))
}

/// Reject path separators / traversal so a server-supplied filename can never
/// escape the destination directory.
fn sanitize_download_filename(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return None;
    }
    Some(trimmed.to_string())
}

/// Extract a safe filename from a `Content-Disposition` header value, handling
/// RFC 5987 `filename*=UTF-8''...` (percent-encoded) and quoted/plain `filename=`.
fn filename_from_content_disposition(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();

    if let Some(idx) = lower.find("filename*=") {
        let rest = &value[idx + "filename*=".len()..];
        let token = rest.split(';').next().unwrap_or("").trim();
        // Strip an optional `charset'lang'` prefix (e.g. `UTF-8''name`).
        let encoded = token.rsplit('\'').next().unwrap_or(token);
        if let Some(name) = sanitize_download_filename(&percent_decode(encoded)) {
            return Some(name);
        }
    }

    if let Some(idx) = lower.find("filename=") {
        let rest = &value[idx + "filename=".len()..];
        let token = rest.split(';').next().unwrap_or("");
        if let Some(name) = sanitize_download_filename(token) {
            return Some(name);
        }
    }

    None
}

pub fn reject_non_model_download_content_type(
    url: &str,
    content_type: &str,
) -> Result<(), AppError> {
    let content_type = content_type.to_ascii_lowercase();
    let looks_like_error_body = [
        "text/html",
        "text/plain",
        "application/json",
        "application/problem+json",
        "application/xml",
        "text/xml",
    ]
    .iter()
    .any(|needle| content_type.contains(needle));

    if looks_like_error_body {
        return Err(AppError::ApiError {
            status: 200,
            message: format!(
                "The URL returned '{}' instead of model bytes for {}. This usually means the download requires authentication, a direct file URL, or a different token.",
                content_type,
                redact_url_for_display(url)
            ),
        });
    }

    Ok(())
}

pub fn validate_downloaded_model_file(
    path: &std::path::Path,
    filename: &str,
) -> Result<(), AppError> {
    validate_model_file_as(path, path, filename).map(|_| ())
}

/// What a structural check could establish about a model file's length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModelFileCompleteness {
    /// The format records where its data ends and the file reaches that point
    /// (safetensors, GGUF, zip-based torch checkpoints).
    Verified,
    /// The format has no cheap completeness marker (legacy pickle `.pth`,
    /// `.onnx`, a GGUF with an unknown tensor type, ...). Only the bytes that
    /// could be checked were, so a truncated file can still pass.
    Unverified,
}

/// Validate the model bytes at `path` as the format implied by `named_as`'s
/// extension. Lets a `.part` download be checked before it gets its real name.
fn validate_model_file_as(
    path: &std::path::Path,
    named_as: &std::path::Path,
    filename: &str,
) -> Result<ModelFileCompleteness, AppError> {
    let size = std::fs::metadata(path)?.len();
    if size == 0 {
        return Err(AppError::Other(format!(
            "Downloaded model '{}' is empty",
            filename
        )));
    }

    let ext = named_as
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "safetensors" || ext == "sft" {
        validate_safetensors_file(path, filename, size)?;
        return Ok(ModelFileCompleteness::Verified);
    }
    if ext == "gguf" {
        return validate_gguf_file(path, filename, size);
    }
    // torch.save has written zip archives since PyTorch 1.6, whatever the
    // extension (.pt/.pth/.ckpt/.bin); their end record sits at the very end.
    validate_zip_container(path, filename, size)
}

/// Check that a zip archive (a modern torch checkpoint) still ends with its
/// end-of-central-directory record. A truncated archive loses that record,
/// which is exactly what `torch.load` then chokes on. Files that are not zip
/// archives (legacy pickle checkpoints, ONNX, ...) are passed as unverified.
fn validate_zip_container(
    path: &std::path::Path,
    filename: &str,
    file_size: u64,
) -> Result<ModelFileCompleteness, AppError> {
    use std::io::{Read, Seek, SeekFrom};

    const LOCAL_HEADER: &[u8; 4] = b"PK\x03\x04";
    const END_RECORD: &[u8; 4] = b"PK\x05\x06";
    const END_RECORD_LEN: usize = 22;

    let mut file = std::fs::File::open(path)?;
    let mut magic = [0u8; 4];
    if file_size < 4 || file.read_exact(&mut magic).is_err() || &magic != LOCAL_HEADER {
        return Ok(ModelFileCompleteness::Unverified);
    }

    let incomplete = || {
        AppError::Other(format!(
            "'{}' is incomplete: its zip end record is missing, so the file was cut off",
            filename
        ))
    };
    if file_size < END_RECORD_LEN as u64 {
        return Err(incomplete());
    }
    // The end record is 22 bytes plus a comment of at most 64 KiB.
    let tail_len = file_size.min((END_RECORD_LEN + u16::MAX as usize) as u64);
    let tail_start = file_size - tail_len;
    file.seek(SeekFrom::Start(tail_start))?;
    let mut tail = vec![0u8; tail_len as usize];
    file.read_exact(&mut tail)?;

    let found = (0..=tail.len() - END_RECORD_LEN).rev().any(|i| {
        if &tail[i..i + 4] != END_RECORD {
            return false;
        }
        let field = |at: usize| u32::from_le_bytes(tail[at..at + 4].try_into().unwrap());
        let comment_len = u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize;
        if i + END_RECORD_LEN + comment_len != tail.len() {
            return false;
        }
        let (cd_size, cd_offset) = (field(i + 12), field(i + 16));
        // Zip64 archives park 0xFFFFFFFF here and keep the real values elsewhere.
        cd_size == u32::MAX
            || cd_offset == u32::MAX
            || cd_offset as u64 + cd_size as u64 <= tail_start + i as u64
    });
    if found {
        Ok(ModelFileCompleteness::Verified)
    } else {
        Err(incomplete())
    }
}

/// `(block size in elements, bytes per block)` for a ggml tensor type, from
/// gguf-py's `GGML_QUANT_SIZES`. `None` for types this build does not know,
/// which only makes the GGUF check less complete, never wrong.
fn ggml_type_block(ggml_type: u32) -> Option<(u64, u64)> {
    Some(match ggml_type {
        0 => (1, 4),      // F32
        1 => (1, 2),      // F16
        2 => (32, 18),    // Q4_0
        3 => (32, 20),    // Q4_1
        6 => (32, 22),    // Q5_0
        7 => (32, 24),    // Q5_1
        8 => (32, 34),    // Q8_0
        9 => (32, 36),    // Q8_1
        10 => (256, 84),  // Q2_K
        11 => (256, 110), // Q3_K
        12 => (256, 144), // Q4_K
        13 => (256, 176), // Q5_K
        14 => (256, 210), // Q6_K
        15 => (256, 292), // Q8_K
        16 => (256, 66),  // IQ2_XXS
        17 => (256, 74),  // IQ2_XS
        18 => (256, 98),  // IQ3_XXS
        19 => (256, 50),  // IQ1_S
        20 => (32, 18),   // IQ4_NL
        21 => (256, 110), // IQ3_S
        22 => (256, 82),  // IQ2_S
        23 => (256, 136), // IQ4_XS
        24 => (1, 1),     // I8
        25 => (1, 2),     // I16
        26 => (1, 4),     // I32
        27 => (1, 8),     // I64
        28 => (1, 8),     // F64
        29 => (256, 56),  // IQ1_M
        30 => (1, 2),     // BF16
        34 => (256, 54),  // TQ1_0
        35 => (256, 66),  // TQ2_0
        39 => (32, 17),   // MXFP4
        _ => return None,
    })
}

/// Sequential reader over a GGUF header that refuses to step past the end of
/// the file, so a cut-off header reads as incomplete instead of as garbage.
struct GgufHeaderReader {
    reader: std::io::BufReader<std::fs::File>,
    pos: u64,
    len: u64,
}

impl GgufHeaderReader {
    fn take(&mut self, n: u64) -> Result<(), String> {
        if self.len.saturating_sub(self.pos) < n {
            return Err("the header runs past the end of the file".into());
        }
        self.pos += n;
        Ok(())
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], String> {
        use std::io::Read;
        self.take(N as u64)?;
        let mut buf = [0u8; N];
        self.reader
            .read_exact(&mut buf)
            .map_err(|e| e.to_string())?;
        Ok(buf)
    }

    fn u32(&mut self) -> Result<u32, String> {
        self.bytes::<4>().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, String> {
        self.bytes::<8>().map(u64::from_le_bytes)
    }

    fn skip(&mut self, n: u64) -> Result<(), String> {
        self.take(n)?;
        let n = i64::try_from(n).map_err(|_| "implausible length in header".to_string())?;
        self.reader.seek_relative(n).map_err(|e| e.to_string())
    }

    fn string(&mut self) -> Result<Vec<u8>, String> {
        use std::io::Read;
        let len = self.u64()?;
        if len > 1 << 20 {
            return Err(format!("implausible string length {}", len));
        }
        self.take(len)?;
        let mut buf = vec![0u8; len as usize];
        self.reader
            .read_exact(&mut buf)
            .map_err(|e| e.to_string())?;
        Ok(buf)
    }

    fn skip_string(&mut self) -> Result<(), String> {
        let len = self.u64()?;
        self.skip(len)
    }

    /// Skip one metadata value of GGUF value type `ty`.
    fn skip_value(&mut self, ty: u32, depth: u32) -> Result<(), String> {
        match ty {
            0 | 1 | 7 => self.skip(1), // u8, i8, bool
            2 | 3 => self.skip(2),     // u16, i16
            4..=6 => self.skip(4),     // u32, i32, f32
            10..=12 => self.skip(8),   // u64, i64, f64
            8 => self.skip_string(),
            9 if depth < 4 => {
                let elem = self.u32()?;
                let count = self.u64()?;
                match elem {
                    0 | 1 | 7 => self.skip(count),
                    2 | 3 => self.skip(count.saturating_mul(2)),
                    4..=6 => self.skip(count.saturating_mul(4)),
                    10..=12 => self.skip(count.saturating_mul(8)),
                    _ => (0..count).try_for_each(|_| self.skip_value(elem, depth + 1)),
                }
            }
            _ => Err(format!("unknown metadata value type {}", ty)),
        }
    }
}

/// Walk a GGUF header (metadata + tensor table) and check the file is long
/// enough to hold every tensor it declares.
fn validate_gguf_file(
    path: &std::path::Path,
    filename: &str,
    file_size: u64,
) -> Result<ModelFileCompleteness, AppError> {
    let mut r = GgufHeaderReader {
        reader: std::io::BufReader::new(std::fs::File::open(path)?),
        pos: 0,
        len: file_size,
    };
    let invalid = |why: String| {
        AppError::Other(format!(
            "'{}' is not a complete GGUF file: {}. Delete it and download it again.",
            filename, why
        ))
    };

    if r.bytes::<4>().map_err(&invalid)? != *b"GGUF" {
        return Err(invalid(
            "missing GGUF magic (the server may have saved an HTML/JSON error page)".into(),
        ));
    }
    let version = r.u32().map_err(&invalid)?;
    // v1 used 32-bit counts; nothing current writes it. Unknown future
    // versions may change the layout. Neither can be walked safely.
    if !(2..=3).contains(&version) {
        return Ok(ModelFileCompleteness::Unverified);
    }

    let parsed = (|| -> Result<(u64, bool), String> {
        let tensor_count = r.u64()?;
        let kv_count = r.u64()?;
        if tensor_count > 1 << 24 || kv_count > 1 << 24 {
            return Err(format!(
                "implausible header ({} tensors, {} metadata entries)",
                tensor_count, kv_count
            ));
        }

        let mut alignment: u64 = 32;
        for _ in 0..kv_count {
            let key = r.string()?;
            let ty = r.u32()?;
            if key == b"general.alignment" && ty == 4 {
                alignment = u64::from(r.u32()?);
            } else {
                r.skip_value(ty, 0)?;
            }
        }
        if alignment == 0 || !alignment.is_power_of_two() {
            return Err(format!("invalid alignment {}", alignment));
        }

        let mut data_end: u64 = 0;
        let mut all_sizes_known = true;
        for _ in 0..tensor_count {
            r.skip_string()?;
            let n_dims = r.u32()?;
            if n_dims > 8 {
                return Err(format!("implausible tensor rank {}", n_dims));
            }
            let mut dims = Vec::with_capacity(n_dims as usize);
            for _ in 0..n_dims {
                dims.push(r.u64()?);
            }
            let ggml_type = r.u32()?;
            let offset = r.u64()?;

            let elements = dims.iter().try_fold(1u64, |acc, &d| acc.checked_mul(d));
            let row = dims.first().copied().unwrap_or(1);
            let bytes = match (ggml_type_block(ggml_type), elements) {
                (Some((block, size)), Some(n)) if row % block == 0 => (n / block).checked_mul(size),
                _ => None,
            };
            match bytes {
                Some(bytes) => data_end = data_end.max(offset.saturating_add(bytes)),
                None => {
                    // Unknown type: the tensor still starts at `offset`.
                    all_sizes_known = false;
                    data_end = data_end.max(offset);
                }
            }
        }

        let data_start = r.pos.div_ceil(alignment).saturating_mul(alignment);
        Ok((data_start.saturating_add(data_end), all_sizes_known))
    })();

    let (required, all_sizes_known) = parsed.map_err(invalid)?;
    if required > file_size {
        return Err(AppError::Other(format!(
            "'{}' is incomplete: its tensors end at byte {} but the file is only {} bytes",
            filename, required, file_size
        )));
    }
    Ok(if all_sizes_known {
        ModelFileCompleteness::Verified
    } else {
        ModelFileCompleteness::Unverified
    })
}

/// Size the server reports for `url`, from a HEAD request. `None` whenever it
/// cannot be told reliably (offline, no Content-Length, an error page, a
/// transfer encoding), so callers only ever act on a real answer.
async fn remote_content_length_with_hf(
    http_client: &reqwest::Client,
    no_redirect_client: Option<&reqwest::Client>,
    hf_token: Option<&str>,
    url: &str,
) -> Option<u64> {
    let resp = if is_huggingface_url(url) {
        let client = no_redirect_client.unwrap_or(http_client);
        let fallback_token;
        let token = match hf_token {
            Some(t) => Some(t),
            None => {
                fallback_token = resolve_hf_token(None);
                fallback_token.as_deref()
            }
        };
        send_hf_safe_request(
            client,
            reqwest::Method::HEAD,
            url,
            token,
            &[],
            Some(std::time::Duration::from_secs(15)),
        )
        .await
        .ok()?
    } else {
        let req = http_client.head(url);
        tokio::time::timeout(std::time::Duration::from_secs(15), req.send())
            .await
            .ok()?
            .ok()?
    };
    if !resp.status().is_success() {
        return None;
    }
    let header = |name: reqwest::header::HeaderName| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_ascii_lowercase)
    };
    if header(reqwest::header::CONTENT_ENCODING).is_some_and(|enc| enc != "identity") {
        return None;
    }
    let content_type = header(reqwest::header::CONTENT_TYPE).unwrap_or_default();
    reject_non_model_download_content_type(url, &content_type).ok()?;
    // Read the header itself: `Response::content_length()` is the (empty) body
    // size for a HEAD response.
    header(reqwest::header::CONTENT_LENGTH)?.trim().parse().ok()
}

/// Whether a model file already at a download's destination can be reused
/// instead of downloading `url` again. An empty or structurally broken file,
/// or one whose SHA-256 differs from `expected_sha256`, is deleted. A file whose
/// format cannot prove its own length is compared with the server's
/// Content-Length and re-downloaded (without deleting it first, so a failed
/// download never loses it) when they differ.
pub async fn reuse_existing_model_download(
    http_client: &reqwest::Client,
    url: &str,
    dest: &std::path::Path,
    filename: &str,
    expected_sha256: Option<&str>,
) -> Result<bool, AppError> {
    reuse_existing_model_download_with_hf(
        http_client,
        None,
        None,
        url,
        dest,
        filename,
        expected_sha256,
    )
    .await
}

pub async fn reuse_existing_model_download_with_hf(
    http_client: &reqwest::Client,
    no_redirect_client: Option<&reqwest::Client>,
    hf_token: Option<&str>,
    url: &str,
    dest: &std::path::Path,
    filename: &str,
    expected_sha256: Option<&str>,
) -> Result<bool, AppError> {
    let size = match tokio::fs::metadata(dest).await {
        Ok(meta) if meta.is_file() => meta.len(),
        _ => return Ok(false),
    };
    if size == 0 {
        let _ = std::fs::remove_file(dest);
        return Ok(false);
    }

    let (path, name) = (dest.to_path_buf(), filename.to_string());
    let checked = tokio::task::spawn_blocking(move || validate_model_file_as(&path, &path, &name))
        .await
        .map_err(|e| AppError::Other(format!("Model check task failed: {}", e)))?;
    let completeness = match checked {
        Ok(completeness) => completeness,
        Err(e) => {
            log::warn!(
                "Existing '{}' is unusable ({}); re-downloading",
                filename,
                e
            );
            let _ = std::fs::remove_file(dest);
            return Ok(false);
        }
    };

    if let Some(expected_hex) = expected_sha256 {
        let path = dest.to_path_buf();
        let computed = tokio::task::spawn_blocking(move || sha256_file(&path))
            .await
            .map_err(|e| AppError::Other(format!("Hash task failed: {}", e)))??;
        if computed == expected_hex.to_lowercase() {
            return Ok(true);
        }
        let _ = std::fs::remove_file(dest);
        return Ok(false);
    }

    if completeness == ModelFileCompleteness::Verified {
        return Ok(true);
    }
    match remote_content_length_with_hf(http_client, no_redirect_client, hf_token, url).await {
        Some(remote) if remote != size => {
            log::warn!(
                "Existing '{}' is {} bytes but the server reports {}; re-downloading",
                filename,
                size,
                remote
            );
            Ok(false)
        }
        _ => Ok(true),
    }
}

fn validate_safetensors_file(
    path: &std::path::Path,
    filename: &str,
    file_size: u64,
) -> Result<(), AppError> {
    use std::io::Read;

    if file_size < 9 {
        return Err(AppError::Other(format!(
            "'{}' is too small to be a valid safetensors file",
            filename
        )));
    }

    let mut file = std::fs::File::open(path)?;
    let mut size_buf = [0u8; 8];
    file.read_exact(&mut size_buf)?;
    let header_size = u64::from_le_bytes(size_buf);

    if header_size == 0 || header_size > 100 * 1024 * 1024 {
        return Err(AppError::Other(format!(
            "'{}' has an invalid safetensors header size ({})",
            filename, header_size
        )));
    }
    if 8 + header_size > file_size {
        return Err(AppError::Other(format!(
            "'{}' is incomplete: safetensors header declares {} bytes but the file is only {} bytes",
            filename, header_size, file_size
        )));
    }

    let mut header_buf = vec![0u8; header_size as usize];
    file.read_exact(&mut header_buf)?;
    let header: serde_json::Value = serde_json::from_slice(&header_buf).map_err(|e| {
        AppError::Other(format!(
            "'{}' is not a valid safetensors file: {}. The server may have saved an HTML/JSON error page instead of the model.",
            filename, e
        ))
    })?;
    let header = header.as_object().ok_or_else(|| {
        AppError::Other(format!("'{}' has an invalid safetensors header", filename))
    })?;

    let mut tensor_count = 0usize;
    let mut max_end = 0u64;
    for (key, value) in header {
        if key == "__metadata__" {
            continue;
        }
        tensor_count += 1;
        if let Some(offsets) = value.get("data_offsets").and_then(|v| v.as_array()) {
            if let Some(end) = offsets.get(1).and_then(|v| v.as_u64()) {
                max_end = max_end.max(end);
            }
        }
    }

    if tensor_count == 0 {
        return Err(AppError::Other(format!(
            "'{}' has no tensors in its safetensors header",
            filename
        )));
    }

    let required_size = 8 + header_size + max_end;
    if required_size > file_size {
        return Err(AppError::Other(format!(
            "'{}' is incomplete: tensor data ends at byte {} but the file is only {} bytes",
            filename, required_size, file_size
        )));
    }

    Ok(())
}

/// Compute SHA256 of a file. Returns lowercase hex. Used to verify downloaded model files.
pub fn sha256_file(path: &std::path::Path) -> Result<String, AppError> {
    use std::io::Read;
    const BUF_SIZE: usize = 8 * 1024 * 1024;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUF_SIZE];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Path a model download streams into before it is verified and renamed over
/// its final name. An interrupted download can only leave this `.part` file
/// behind, never a truncated file that a later run would take as a cache hit.
pub fn partial_download_path(dest: &std::path::Path) -> std::path::PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

/// Reject a download whose byte count differs from the server's Content-Length.
pub fn check_download_length(
    filename: &str,
    downloaded: u64,
    expected: Option<u64>,
) -> Result<(), AppError> {
    match expected {
        Some(expected) if expected != downloaded => Err(AppError::Other(format!(
            "Download of '{}' is incomplete: received {} of {} bytes",
            filename, downloaded, expected
        ))),
        _ => Ok(()),
    }
}

/// Verify a fully streamed `.part` download and move it to `dest`: the size
/// must match Content-Length (when the server sent one), the SHA-256 must match
/// `expected_sha256` (when given) and the bytes must pass the model format check
/// for `dest`'s extension. The `.part` file is removed on any failure, so `dest`
/// only ever holds a complete, verified file.
pub async fn finalize_partial_download(
    part: &std::path::Path,
    dest: &std::path::Path,
    filename: &str,
    downloaded: u64,
    expected_len: Option<u64>,
    expected_sha256: Option<&str>,
) -> Result<(), AppError> {
    let result = async {
        check_download_length(filename, downloaded, expected_len)?;
        let mut verified_sha256: Option<String> = None;
        if let Some(expected_hex) = expected_sha256 {
            let part_clone = part.to_path_buf();
            let computed = tokio::task::spawn_blocking(move || sha256_file(&part_clone))
                .await
                .map_err(|e| AppError::Other(format!("Hash task failed: {}", e)))??;
            if computed != expected_hex.to_lowercase() {
                return Err(AppError::Other(format!(
                    "SHA256 mismatch for '{}': expected {}, got {}",
                    filename,
                    expected_hex.to_lowercase(),
                    computed
                )));
            }
            verified_sha256 = Some(computed);
        }
        validate_model_file_as(part, dest, filename)?;
        std::fs::rename(part, dest)?;
        if let Some(hash) = verified_sha256 {
            crate::model_hash_cache::remember_known(dest, &hash);
        }
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = std::fs::remove_file(part);
    }
    result
}

#[cfg(test)]
mod partial_download_tests {
    use super::*;

    fn scratch_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-partial-download-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn part_path_appends_suffix_to_the_full_name() {
        let dest = std::path::Path::new("/models/loras/foo.v2.gguf");
        assert_eq!(
            partial_download_path(dest),
            std::path::Path::new("/models/loras/foo.v2.gguf.part")
        );
    }

    #[test]
    fn length_check_only_rejects_a_mismatch() {
        assert!(check_download_length("m.gguf", 10, Some(10)).is_ok());
        assert!(check_download_length("m.gguf", 10, None).is_ok());
        assert!(check_download_length("m.gguf", 7, Some(10)).is_err());
        assert!(check_download_length("m.gguf", 12, Some(10)).is_err());
    }

    #[tokio::test]
    async fn truncated_download_never_reaches_the_final_name() {
        let dir = scratch_dir("truncated");
        let dest = dir.join("model.gguf");
        let part = partial_download_path(&dest);
        std::fs::write(&part, b"trunc").unwrap();
        let err = finalize_partial_download(&part, &dest, "model.gguf", 5, Some(1024), None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("incomplete"), "{err}");
        assert!(!part.exists());
        assert!(!dest.exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hash_mismatch_is_discarded_and_match_is_renamed() {
        let dir = scratch_dir("hash");
        let dest = dir.join("model.ckpt");
        let part = partial_download_path(&dest);
        let body = b"model bytes";
        std::fs::write(&part, body).unwrap();
        let wrong = "0".repeat(64);
        assert!(finalize_partial_download(
            &part,
            &dest,
            "model.ckpt",
            body.len() as u64,
            Some(body.len() as u64),
            Some(&wrong),
        )
        .await
        .is_err());
        assert!(!part.exists() && !dest.exists());

        std::fs::write(&part, body).unwrap();
        let right = sha256_file(&part).unwrap().to_uppercase();
        finalize_partial_download(
            &part,
            &dest,
            "model.ckpt",
            body.len() as u64,
            Some(body.len() as u64),
            Some(&right),
        )
        .await
        .unwrap();
        assert!(!part.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn part_file_is_validated_as_its_final_format() {
        let dir = scratch_dir("format");
        let dest = dir.join("lora.safetensors");
        let part = partial_download_path(&dest);
        // An HTML error page is not a safetensors file, even under `.part`.
        let body = b"<html>rate limited</html>";
        std::fs::write(&part, body).unwrap();
        assert!(finalize_partial_download(
            &part,
            &dest,
            "lora.safetensors",
            body.len() as u64,
            None,
            None,
        )
        .await
        .is_err());
        assert!(!part.exists() && !dest.exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod existing_model_tests {
    use super::*;

    fn scratch_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-existing-model-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A stored-only zip with one entry, laid out the way `torch.save` writes.
    fn zip_bytes(comment: &[u8]) -> Vec<u8> {
        let name = b"archive/data.pkl";
        let data = b"tensor bytes";
        let mut out = Vec::new();
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[0u8; 22]);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        let cd_offset = out.len() as u32;
        out.extend_from_slice(b"PK\x01\x02");
        out.extend_from_slice(&[0u8; 24]);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(name);
        let cd_size = out.len() as u32 - cd_offset;
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0]);
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
        out.extend_from_slice(comment);
        out
    }

    fn gguf_string(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&(s.len() as u64).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }

    /// A GGUF v3 file with an F32 [4, 2] tensor and a Q8_0 [32] tensor after
    /// it (32 + 34 data bytes), plus a string-array metadata entry to skip.
    fn gguf_bytes(second_tensor_type: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"GGUF");
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&2u64.to_le_bytes()); // tensors
        out.extend_from_slice(&2u64.to_le_bytes()); // metadata entries
        gguf_string(&mut out, "tokenizer.ggml.tokens");
        out.extend_from_slice(&9u32.to_le_bytes()); // array
        out.extend_from_slice(&8u32.to_le_bytes()); // of strings
        out.extend_from_slice(&2u64.to_le_bytes());
        gguf_string(&mut out, "a");
        gguf_string(&mut out, "bc");
        gguf_string(&mut out, "general.alignment");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&64u32.to_le_bytes());
        for (name, dims, ty, offset) in [
            ("w", vec![4u64, 2], 0u32, 0u64),
            ("q", vec![32u64], second_tensor_type, 64),
        ] {
            gguf_string(&mut out, name);
            out.extend_from_slice(&(dims.len() as u32).to_le_bytes());
            for d in dims {
                out.extend_from_slice(&d.to_le_bytes());
            }
            out.extend_from_slice(&ty.to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
        }
        out.resize(out.len().div_ceil(64) * 64, 0);
        out.extend_from_slice(&[1u8; 64]); // "w" (32 bytes) padded to 64
        out.extend_from_slice(&[2u8; 34]); // "q": one Q8_0 block
        out
    }

    fn check(
        dir: &std::path::Path,
        name: &str,
        bytes: &[u8],
    ) -> Result<ModelFileCompleteness, AppError> {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        validate_model_file_as(&path, &path, name)
    }

    #[test]
    fn zip_checkpoints_must_keep_their_end_record() {
        let dir = scratch_dir("zip");
        let full = zip_bytes(b"");
        assert_eq!(
            check(&dir, "model.pth", &full).unwrap(),
            ModelFileCompleteness::Verified
        );
        let commented = zip_bytes(b"saved by torch");
        assert_eq!(
            check(&dir, "model.ckpt", &commented).unwrap(),
            ModelFileCompleteness::Verified
        );
        for cut in [1, 10, 22, full.len() / 2] {
            let err = check(&dir, "model.pt", &full[..full.len() - cut]).unwrap_err();
            assert!(err.to_string().contains("incomplete"), "cut {cut}: {err}");
        }
        // Legacy pickle checkpoints and ONNX have no end marker to look for.
        assert_eq!(
            check(&dir, "legacy.pth", b"\x80\x02legacy pickle").unwrap(),
            ModelFileCompleteness::Unverified
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn gguf_tensor_table_bounds_the_file_size() {
        let dir = scratch_dir("gguf");
        let full = gguf_bytes(8);
        assert_eq!(
            check(&dir, "unet.gguf", &full).unwrap(),
            ModelFileCompleteness::Verified
        );
        // Cut inside the last tensor, inside the tensor table, and in the metadata.
        for keep in [full.len() - 1, full.len() - 40, 60, 30] {
            assert!(
                check(&dir, "unet.gguf", &full[..keep]).is_err(),
                "kept {keep}"
            );
        }
        let err = check(&dir, "unet.gguf", b"<html>not found</html>").unwrap_err();
        assert!(err.to_string().contains("GGUF"), "{err}");
        // An unknown tensor type still bounds the file by its offset, but
        // cannot prove the last tensor is whole.
        let unknown = gguf_bytes(250);
        assert_eq!(
            check(&dir, "unet.gguf", &unknown).unwrap(),
            ModelFileCompleteness::Unverified
        );
        assert!(check(&dir, "unet.gguf", &unknown[..unknown.len() - 35]).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Serve every connection one fixed HEAD response with `Content-Length: len`.
    async fn head_server(len: u64) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        format!("http://{addr}/model.onnx")
    }

    #[tokio::test]
    async fn existing_files_are_reused_only_when_complete() {
        let dir = scratch_dir("reuse");
        // Loopback only; keep any system proxy out of the way.
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let offline = "http://127.0.0.1:9/model";

        // Self-verifying formats never need the network.
        let gguf = dir.join("unet.gguf");
        let full = gguf_bytes(8);
        std::fs::write(&gguf, &full).unwrap();
        assert!(
            reuse_existing_model_download(&client, offline, &gguf, "unet.gguf", None)
                .await
                .unwrap()
        );
        std::fs::write(&gguf, &full[..full.len() - 5]).unwrap();
        assert!(
            !reuse_existing_model_download(&client, offline, &gguf, "unet.gguf", None)
                .await
                .unwrap()
        );
        assert!(!gguf.exists(), "a truncated file is removed");

        // A hash mismatch is removed; a match is reused.
        let ckpt = dir.join("model.ckpt");
        std::fs::write(&ckpt, zip_bytes(b"")).unwrap();
        let wrong = "0".repeat(64);
        assert!(!reuse_existing_model_download(
            &client,
            offline,
            &ckpt,
            "model.ckpt",
            Some(&wrong)
        )
        .await
        .unwrap());
        assert!(!ckpt.exists());
        std::fs::write(&ckpt, zip_bytes(b"")).unwrap();
        let right = sha256_file(&ckpt).unwrap();
        assert!(
            reuse_existing_model_download(&client, offline, &ckpt, "model.ckpt", Some(&right))
                .await
                .unwrap()
        );

        // No format check: compare with the server's size, trust it when unreachable.
        let onnx = dir.join("model.onnx");
        std::fs::write(&onnx, b"0123456789").unwrap();
        let bigger = head_server(4096).await;
        assert!(
            !reuse_existing_model_download(&client, &bigger, &onnx, "model.onnx", None)
                .await
                .unwrap()
        );
        assert!(onnx.exists(), "kept until a complete copy replaces it");
        let same = head_server(10).await;
        assert!(
            reuse_existing_model_download(&client, &same, &onnx, "model.onnx", None)
                .await
                .unwrap()
        );
        assert!(
            reuse_existing_model_download(&client, offline, &onnx, "model.onnx", None)
                .await
                .unwrap()
        );

        let missing = dir.join("missing.bin");
        assert!(
            !reuse_existing_model_download(&client, offline, &missing, "missing.bin", None)
                .await
                .unwrap()
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

impl AppState {
    pub async fn api_get(&self, path: &str) -> Result<Value, AppError> {
        self.api_get_for_worker(None, path).await
    }

    pub async fn api_get_for_worker(
        &self,
        worker_id: Option<u32>,
        path: &str,
    ) -> Result<Value, AppError> {
        // Delegate to the GPU manager so the request is dispatched to a real
        // worker port (or the explicitly targeted remote/on-demand worker).
        self.gpu_manager.api_get_for_worker(worker_id, path).await
    }

    pub async fn api_post(&self, path: &str, body: &Value) -> Result<Value, AppError> {
        self.gpu_manager.api_post(path, body).await
    }

    pub async fn get_models_list(&self, category: &str) -> Result<Vec<String>, AppError> {
        self.get_models_list_for_worker(category, None).await
    }

    pub async fn get_models_list_for_worker(
        &self,
        category: &str,
        worker_id: Option<u32>,
    ) -> Result<Vec<String>, AppError> {
        let val = match self
            .api_get_for_worker(worker_id, &format!("/models/{}", category))
            .await
        {
            Ok(value) => value,
            Err(e) if is_optional_model_category(category) => {
                log::debug!(
                    "Optional ComfyUI model category '{}' unavailable: {}",
                    category,
                    e
                );
                return Ok(Vec::new());
            }
            Err(e) => return Err(e),
        };
        let models: Vec<String> = serde_json::from_value(val)?;

        // ComfyUI may return models from wrong categories when external model
        // directories (SwarmUI, A1111, etc.) are configured — e.g. LoRAs showing
        // up under checkpoints.  Filter out entries whose path prefix indicates
        // they belong to a different category.
        let exclude: &[&str] = match category {
            "checkpoints" => &[
                "Lora/",
                "Lora\\",
                "loras/",
                "loras\\",
                "LyCORIS/",
                "LyCORIS\\",
                "VAE/",
                "VAE\\",
                "vae/",
                "vae\\",
                "upscale_models/",
                "upscale_models\\",
                "latent_upscale_models/",
                "latent_upscale_models\\",
                "ESRGAN/",
                "ESRGAN\\",
                "RealESRGAN/",
                "RealESRGAN\\",
                "embeddings/",
                "embeddings\\",
                "controlnet/",
                "controlnet\\",
                "ControlNet/",
                "ControlNet\\",
                "ultralytics/",
                "ultralytics\\",
                "yolov8/",
                "yolov8\\",
                "clip/",
                "clip\\",
                "unet/",
                "unet\\",
                "diffusion_models/",
                "diffusion_models\\",
                "DiffusionModels/", // StabilityMatrix
                "DiffusionModels\\",
                "text_encoders/",
                "text_encoders\\",
                "TextEncoders/", // StabilityMatrix
                "TextEncoders\\",
            ],
            "loras" => &[
                "checkpoints/",
                "checkpoints\\",
                "Stable-diffusion/",
                "Stable-diffusion\\",
                "Stable-Diffusion/",
                "Stable-Diffusion\\",
                "StableDiffusion/",
                "StableDiffusion\\",
                "VAE/",
                "VAE\\",
                "vae/",
                "vae\\",
                "upscale_models/",
                "upscale_models\\",
                "latent_upscale_models/",
                "latent_upscale_models\\",
                "ultralytics/",
                "ultralytics\\",
                "yolov8/",
                "yolov8\\",
            ],
            _ => &[],
        };

        if exclude.is_empty() {
            Ok(models)
        } else {
            Ok(models
                .into_iter()
                .filter(|m| !exclude.iter().any(|pfx| m.starts_with(pfx)))
                .collect())
        }
    }

    pub async fn get_samplers_and_schedulers(&self) -> Result<SamplerInfo, AppError> {
        self.get_samplers_and_schedulers_for_worker(None).await
    }

    pub async fn get_samplers_and_schedulers_for_worker(
        &self,
        worker_id: Option<u32>,
    ) -> Result<SamplerInfo, AppError> {
        let val = self
            .api_get_for_worker(worker_id, "/object_info/KSampler")
            .await?;

        let samplers = val["KSampler"]["input"]["required"]["sampler_name"][0]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let schedulers = val["KSampler"]["input"]["required"]["scheduler"][0]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        Ok(SamplerInfo {
            samplers,
            schedulers,
        })
    }

    pub async fn get_embeddings_list(&self) -> Result<Vec<String>, AppError> {
        self.get_embeddings_list_for_worker(None).await
    }

    pub async fn get_embeddings_list_for_worker(
        &self,
        worker_id: Option<u32>,
    ) -> Result<Vec<String>, AppError> {
        let val = self.api_get_for_worker(worker_id, "/embeddings").await?;
        let embeddings: Vec<String> = serde_json::from_value(val)?;
        Ok(embeddings)
    }

    pub async fn queue_prompt_request(
        &self,
        workflow: Value,
        client_id: &str,
    ) -> Result<PromptResponse, AppError> {
        let body = prompt_request_body(workflow, client_id);
        let val = self.api_post("/prompt", &body).await?;
        let resp: PromptResponse = serde_json::from_value(val)?;
        Ok(resp)
    }

    pub async fn get_history_for(&self, prompt_id: &str) -> Result<Value, AppError> {
        if let Some(wid) = self.prompt_queue.recent_worker_of(prompt_id) {
            return self
                .gpu_manager
                .get_history_from_worker(wid, prompt_id)
                .await;
        }
        self.api_get(&format!("/history/{}", prompt_id)).await
    }

    pub async fn get_queue_info(&self) -> Result<QueueInfo, AppError> {
        use crate::comfyui::gpu_manager::WorkerStatus;

        let workers = self.gpu_manager.workers_snapshot();
        let mut ready_workers = Vec::new();
        for w in workers {
            let status = *w.status.read().await;
            if status == WorkerStatus::Idle || status == WorkerStatus::Running {
                ready_workers.push(w);
            }
        }
        if ready_workers.is_empty() {
            let val = self.api_get("/queue").await?;
            let info: QueueInfo = serde_json::from_value(val)?;
            return Ok(info);
        }

        let fetches = ready_workers.into_iter().map(|w| {
            let client = self.http_client.clone();
            let base = w.base_url();
            let auth = w.auth_token();
            async move {
                let url = format!("{base}/queue");
                let resp = super::gpu_manager::apply_bearer_auth(
                    client.get(&url).timeout(std::time::Duration::from_secs(3)),
                    auth.as_deref(),
                )
                .send()
                .await
                .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                resp.json::<QueueInfo>().await.ok()
            }
        });

        let results = futures_util::future::join_all(fetches).await;
        let mut merged = QueueInfo {
            queue_running: Vec::new(),
            queue_pending: Vec::new(),
            queue_positions: Vec::new(),
        };
        let mut any_ok = false;
        for item in results.into_iter().flatten() {
            any_ok = true;
            merged.queue_running.extend(item.queue_running);
            merged.queue_pending.extend(item.queue_pending);
        }
        if !any_ok {
            let val = self.api_get("/queue").await?;
            let info: QueueInfo = serde_json::from_value(val)?;
            return Ok(info);
        }
        Ok(merged)
    }

    pub async fn interrupt(&self) -> Result<(), AppError> {
        self.api_post("/interrupt", &serde_json::json!({})).await?;
        // Flush execution cache and free VRAM after interruption.
        // Rapid interrupts on Blackwell GPUs with cudaMallocAsync can leave
        // VRAM in an inconsistent state, causing subsequent gens to produce
        // all-black images from corrupted model weights.
        let _ = self
            .api_post(
                "/free",
                &serde_json::json!({ "unload_models": true, "free_memory": true }),
            )
            .await;
        Ok(())
    }

    pub async fn delete_queue_items(&self, ids: Vec<String>) -> Result<(), AppError> {
        use crate::comfyui::gpu_manager::WorkerStatus;

        let mut targeted_workers: std::collections::HashSet<u32> = std::collections::HashSet::new();
        let mut ids_to_delete: Vec<String> = Vec::new();
        for id in ids {
            if let Some(wid) = self.prompt_queue.recent_worker_of(&id) {
                targeted_workers.insert(wid);
            }
            for related_id in self.prompt_queue.cancel_and_remove(&id) {
                if !ids_to_delete.iter().any(|existing| existing == &related_id) {
                    ids_to_delete.push(related_id);
                }
            }
        }

        for hp in self.prompt_queue.take_held_related_to(&ids_to_delete) {
            {
                let mut result = hp.result.lock().await;
                *result = Some(Err("generation.error_cancelled".to_string()));
            }
            hp.submitted.notify_one();
        }

        if !ids_to_delete.is_empty() {
            for worker in self.gpu_manager.workers_snapshot() {
                let is_running = *worker.status.read().await == WorkerStatus::Running;
                if worker.is_on_demand() && !targeted_workers.contains(&worker.id) && !is_running {
                    continue;
                }
                let _ = worker
                    .apply_auth(
                        self.http_client
                            .post(format!("{}/queue", worker.base_url()))
                            .json(&serde_json::json!({ "delete": ids_to_delete })),
                    )
                    .send()
                    .await;
            }
        }

        self.broadcast_queue_positions();
        self.prompt_queue.drain_notify.notify_one();
        Ok(())
    }

    pub async fn get_system_stats_info(&self) -> Result<SystemStats, AppError> {
        let val = self.api_get("/system_stats").await?;
        let stats: SystemStats = serde_json::from_value(val)?;
        Ok(stats)
    }

    pub async fn upload_image_file(&self, file_path: &str) -> Result<UploadResponse, AppError> {
        self.upload_image_file_for_worker(file_path, None).await
    }

    pub async fn upload_image_file_for_worker(
        &self,
        file_path: &str,
        worker_id: Option<u32>,
    ) -> Result<UploadResponse, AppError> {
        let (base_url, auth_token) = self.endpoint_for_worker(worker_id).await?;
        let url = format!("{}/upload/image", base_url);
        let file_bytes = tokio::fs::read(file_path).await?;
        let file_name = std::path::Path::new(file_path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();

        let part = multipart::Part::bytes(file_bytes)
            .file_name(file_name)
            .mime_str("image/png")
            .map_err(|e| AppError::Other(format!("Failed to set upload MIME type: {}", e)))?;

        let form = multipart::Form::new()
            .part("image", part)
            .text("type", "input")
            .text("overwrite", "true");

        let resp = super::gpu_manager::apply_bearer_auth(
            self.http_client.post(&url).multipart(form),
            auth_token.as_deref(),
        )
        .send()
        .await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(classify_upload_error(&url, status, &body));
        }
        let upload_resp: UploadResponse = resp.json().await?;
        Ok(upload_resp)
    }

    pub async fn upload_image_from_bytes(
        &self,
        bytes: Vec<u8>,
        filename: String,
    ) -> Result<UploadResponse, AppError> {
        self.upload_image_from_bytes_for_worker(bytes, filename, None)
            .await
    }

    pub async fn upload_image_from_bytes_for_worker(
        &self,
        bytes: Vec<u8>,
        filename: String,
        worker_id: Option<u32>,
    ) -> Result<UploadResponse, AppError> {
        let (base_url, auth_token) = self.endpoint_for_worker(worker_id).await?;
        let url = format!("{}/upload/image", base_url);

        let part = multipart::Part::bytes(bytes)
            .file_name(filename)
            .mime_str("image/png")
            .map_err(|e| AppError::Other(format!("Failed to set upload MIME type: {}", e)))?;

        let form = multipart::Form::new()
            .part("image", part)
            .text("type", "input")
            .text("overwrite", "true");

        let resp = super::gpu_manager::apply_bearer_auth(
            self.http_client.post(&url).multipart(form),
            auth_token.as_deref(),
        )
        .send()
        .await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(classify_upload_error(&url, status, &body));
        }
        let upload_resp: UploadResponse = resp.json().await?;
        Ok(upload_resp)
    }

    /// Upload raw image bytes to ComfyUI, falling back to an in-memory NovelAI
    /// upload buffer when `allow_local_fallback` is true and ComfyUI is offline.
    pub async fn upload_image_from_bytes_with_fallback(
        &self,
        bytes: Vec<u8>,
        filename: String,
        allow_local_fallback: bool,
    ) -> Result<UploadResponse, AppError> {
        self.upload_image_from_bytes_with_fallback_for_worker(
            bytes,
            filename,
            allow_local_fallback,
            None,
        )
        .await
    }

    pub async fn upload_image_from_bytes_with_fallback_for_worker(
        &self,
        bytes: Vec<u8>,
        filename: String,
        allow_local_fallback: bool,
        worker_id: Option<u32>,
    ) -> Result<UploadResponse, AppError> {
        let is_remote = worker_id.is_some_and(|id| self.gpu_manager.is_remote_worker(id));
        if !allow_local_fallback || is_remote {
            return self
                .upload_image_from_bytes_for_worker(bytes, filename, worker_id)
                .await;
        }
        match self
            .upload_image_from_bytes_for_worker(bytes.clone(), filename.clone(), worker_id)
            .await
        {
            Ok(resp) => Ok(resp),
            Err(err) => {
                log::info!(
                    "ComfyUI upload unavailable for '{filename}' ({err}); storing in NovelAI local upload buffer"
                );
                Ok(self.store_local_upload(bytes))
            }
        }
    }

    /// Upload a file from disk to ComfyUI, falling back to an in-memory NovelAI
    /// upload buffer when `allow_local_fallback` is true and ComfyUI is offline.
    pub async fn upload_image_file_with_fallback(
        &self,
        file_path: &str,
        allow_local_fallback: bool,
    ) -> Result<UploadResponse, AppError> {
        self.upload_image_file_with_fallback_for_worker(file_path, allow_local_fallback, None)
            .await
    }

    pub async fn upload_image_file_with_fallback_for_worker(
        &self,
        file_path: &str,
        allow_local_fallback: bool,
        worker_id: Option<u32>,
    ) -> Result<UploadResponse, AppError> {
        let is_remote = worker_id.is_some_and(|id| self.gpu_manager.is_remote_worker(id));
        if !allow_local_fallback || is_remote {
            return self
                .upload_image_file_for_worker(file_path, worker_id)
                .await;
        }
        let bytes = tokio::fs::read(file_path).await?;
        let filename = std::path::Path::new(file_path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        self.upload_image_from_bytes_with_fallback_for_worker(bytes, filename, true, worker_id)
            .await
    }

    /// Downloads a file from a URL to the models/<category> directory,
    /// emitting `download:progress` events with byte-level progress.
    /// If `dest_dir_override` is provided, the file is written there instead
    /// of the default `{comfyui_path}/models/{category}` path.
    /// Returns `Ok(true)` if an already-present valid file at `dest` was reused.
    #[cfg(feature = "desktop")]
    pub async fn download_model_file(
        &self,
        app: &tauri::AppHandle,
        url: &str,
        category: &str,
        filename: &str,
        dest_dir_override: Option<&str>,
        expected_sha256: Option<&str>,
    ) -> Result<bool, AppError> {
        use tauri::Emitter;

        // Drop any stale cancel flag from a previous attempt so this download starts clean (#399).
        self.clear_download_cancel(filename);

        let models_dir = if let Some(dir) = dest_dir_override {
            std::path::PathBuf::from(dir)
        } else {
            let config = self.config.read().await;
            let comfyui_path = if config.comfyui_path.is_empty() {
                let exe_dir = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|p| p.to_path_buf()));
                if let Some(dir) = exe_dir {
                    dir.to_string_lossy().to_string()
                } else {
                    ".".to_string()
                }
            } else {
                config.comfyui_path.clone()
            };
            std::path::Path::new(&comfyui_path)
                .join("models")
                .join(category)
        };

        tokio::fs::create_dir_all(&models_dir).await?;
        let dest = models_dir.join(filename);

        let hf_token = if is_huggingface_url(url) {
            let cfg = self.config.read().await;
            resolve_hf_token(Some(&cfg))
        } else {
            None
        };

        // Reuse a file already on disk only if it is complete (format check,
        // or the server's length when the format cannot tell) and matches the
        // expected hash when one is supplied; otherwise download it again.
        let http_client = self.http_client_for_url(url).await?;
        if reuse_existing_model_download_with_hf(
            &http_client,
            Some(&self.http_client_no_redirect),
            hf_token.as_deref(),
            url,
            &dest,
            filename,
            expected_sha256,
        )
        .await?
        {
            return Ok(true);
        }

        let resp = if is_huggingface_url(url) {
            send_hf_safe_request(
                &self.http_client_no_redirect,
                reqwest::Method::GET,
                url,
                hf_token.as_deref(),
                &[],
                None,
            )
            .await?
        } else {
            let mut req = http_client.get(url);
            if is_civitai_url(url)
                && !reqwest::Url::parse(url)
                    .is_ok_and(|u| u.query_pairs().any(|(k, _)| k == "token"))
            {
                // The Model Hub appends `?token=` only when it holds the key
                // itself; a key read from an environment variable never reaches
                // it, so the configured key goes on here instead. reqwest drops
                // the header if CivitAI redirects to another host.
                if let Some(key) = self.config.read().await.civitai_key() {
                    req = req.bearer_auth(key);
                }
            }
            // reqwest errors quote the full URL, which may carry `?token=`.
            req.send().await.map_err(reqwest::Error::without_url)?
        };
        if !resp.status().is_success() {
            let status = resp.status();
            return Err(AppError::ApiError {
                status: status.as_u16(),
                message: download_status_error_message(url, status),
            });
        }

        // Reject HTML responses — they indicate a web page URL was used instead
        // of a direct file URL (e.g. a HuggingFace model page instead of a /resolve/ URL).
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        reject_non_model_download_content_type(url, &content_type)?;

        // Stream into `<dest>.part`; it is renamed over `dest` only after the
        // size/hash/format checks pass, and deleted on every failure path.
        let part = partial_download_path(&dest);
        let expected_len = resp.content_length();
        let total = expected_len.unwrap_or(0);
        let mut downloaded: u64 = 0;
        let mut file = std::fs::File::create(&part)?;
        let mut last_emit: u64 = 0;

        app.emit(
            "download:progress",
            crate::setup::DownloadProgress {
                filename: filename.to_string(),
                downloaded: 0,
                total,
                done: false,
            },
        )
        .ok();

        // A stalled connection (server stops sending bytes without closing the
        // socket) leaves `resp.chunk().await` pending forever — reqwest's default
        // client has no read timeout, so nothing else would ever surface this as
        // an error. Bound each chunk read so a stall fails loudly instead of
        // hanging the download (and the UI's downloading state) indefinitely.
        const STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

        let mut resp = resp;
        loop {
            let chunk = match tokio::time::timeout(STALL_TIMEOUT, resp.chunk()).await {
                Ok(Ok(chunk)) => chunk,
                Ok(Err(e)) => {
                    // Connection dropped mid-stream: never leave the partial file.
                    drop(file);
                    let _ = std::fs::remove_file(&part);
                    app.emit(
                        "download:progress",
                        crate::setup::DownloadProgress {
                            filename: filename.to_string(),
                            downloaded,
                            total,
                            done: true,
                        },
                    )
                    .ok();
                    return Err(e.without_url().into());
                }
                Err(_) => {
                    drop(file);
                    let _ = std::fs::remove_file(&part);
                    app.emit(
                        "download:progress",
                        crate::setup::DownloadProgress {
                            filename: filename.to_string(),
                            downloaded,
                            total,
                            done: true,
                        },
                    )
                    .ok();
                    return Err(AppError::Other(format!(
                        "Download stalled for '{}': no data received for {} seconds",
                        filename,
                        STALL_TIMEOUT.as_secs()
                    )));
                }
            };
            let Some(chunk) = chunk else {
                break;
            };
            use std::io::Write;
            // Abort cleanly if the user cancelled this download (#399).
            if self.is_download_cancelled(filename) {
                drop(file);
                let _ = std::fs::remove_file(&part);
                self.clear_download_cancel(filename);
                app.emit(
                    "download:progress",
                    crate::setup::DownloadProgress {
                        filename: filename.to_string(),
                        downloaded,
                        total,
                        done: true,
                    },
                )
                .ok();
                return Err(AppError::Other(format!("Download cancelled: {}", filename)));
            }
            if let Err(e) = file.write_all(&chunk) {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err(e.into());
            }
            downloaded += chunk.len() as u64;

            if downloaded - last_emit > 256 * 1024 || downloaded == total {
                last_emit = downloaded;
                app.emit(
                    "download:progress",
                    crate::setup::DownloadProgress {
                        filename: filename.to_string(),
                        downloaded,
                        total,
                        done: false,
                    },
                )
                .ok();
            }
        }
        drop(file);

        app.emit(
            "download:progress",
            crate::setup::DownloadProgress {
                filename: filename.to_string(),
                downloaded,
                total,
                done: true,
            },
        )
        .ok();

        // Length, SHA256 (if supplied) and format checks, then rename into place.
        finalize_partial_download(
            &part,
            &dest,
            filename,
            downloaded,
            expected_len,
            expected_sha256,
        )
        .await?;
        Ok(false)
    }

    /// Resolve the real filename a URL would download to, without downloading the
    /// file. Sends a ranged GET so only headers (not the body) cross the wire,
    /// follows redirects, and reads the `Content-Disposition` filename the server
    /// reports — CivitAI download links carry the name there, not in the URL.
    /// Auth is attached per host (CivitAI key / Hugging Face token from config or
    /// env) so the lookup matches what an authenticated download would see, with no
    /// cross-host token leakage. Returns `Ok(None)` (never an error) when no usable
    /// filename is found, so callers can silently fall back to URL-based inference.
    pub async fn resolve_download_filename(&self, url: &str) -> Result<Option<String>, AppError> {
        let parsed = match reqwest::Url::parse(url) {
            Ok(parsed) => parsed,
            Err(_) => return Ok(None),
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            return Ok(None);
        }

        let resp = if is_huggingface_url(url) {
            let hf_token = {
                let cfg = self.config.read().await;
                resolve_hf_token(Some(&cfg))
            };
            match send_hf_safe_request(
                &self.http_client_no_redirect,
                reqwest::Method::GET,
                url,
                hf_token.as_deref(),
                &[("Range", "bytes=0-0")],
                Some(std::time::Duration::from_secs(15)),
            )
            .await
            {
                Ok(r) => r,
                Err(_) => return Ok(None),
            }
        } else {
            let http_client = self.http_client_for_url(url).await?;
            let mut req = http_client
                .get(url)
                .header(reqwest::header::RANGE, "bytes=0-0");
            if is_civitai_url(url) {
                let key = self.config.read().await.civitai_key();
                if let Some(key) = key.filter(|v| !v.trim().is_empty()) {
                    req = req.bearer_auth(key);
                }
            }
            match req.send().await {
                Ok(resp) => resp,
                Err(_) => return Ok(None),
            }
        };
        let status = resp.status();
        if !status.is_success() && status != reqwest::StatusCode::PARTIAL_CONTENT {
            return Ok(None);
        }

        let filename = resp
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|value| value.to_str().ok())
            .and_then(filename_from_content_disposition);
        // Drop the response without reading the body so the file never streams.
        drop(resp);
        Ok(filename)
    }

    pub async fn get_output_image_bytes(
        &self,
        filename: &str,
        subfolder: &str,
    ) -> Result<Vec<u8>, AppError> {
        self.get_output_image_bytes_for_prompt(filename, subfolder, None)
            .await
    }

    pub async fn get_output_image_bytes_for_prompt(
        &self,
        filename: &str,
        subfolder: &str,
        prompt_id: Option<&str>,
    ) -> Result<Vec<u8>, AppError> {
        let worker_id = prompt_id
            .and_then(|pid| self.prompt_queue.recent_worker_of(pid))
            .or_else(|| {
                self.output_owners
                    .lookup(subfolder, filename)
                    .and_then(|record| record.worker_id)
            });
        let (base_url, auth_token) = match worker_id.and_then(|wid| self.gpu_manager.worker(wid)) {
            Some(worker) => (worker.base_url(), worker.auth_token()),
            None => self.endpoint_for_worker(None).await?,
        };
        let req = output_view_request(&self.http_client, &base_url, filename, subfolder)?;
        let resp = super::gpu_manager::apply_bearer_auth(req, auth_token.as_deref())
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::ApiError {
                status: resp.status().as_u16(),
                message: "Failed to fetch image".to_string(),
            });
        }
        Ok(resp.bytes().await?.to_vec())
    }

    /// Read back an image the app previously uploaded via `/upload/image`.
    ///
    /// Uploaded frames only ever exist as a filename on this side; ComfyUI's
    /// input directory is the one place the bytes still live, which is what
    /// makes the frame recoverable after a reload.
    pub async fn get_input_image_bytes(
        &self,
        filename: &str,
        subfolder: &str,
    ) -> Result<Vec<u8>, AppError> {
        self.get_input_image_bytes_for_worker(filename, subfolder, None)
            .await
    }

    pub async fn get_input_image_bytes_for_worker(
        &self,
        filename: &str,
        subfolder: &str,
        worker_id: Option<u32>,
    ) -> Result<Vec<u8>, AppError> {
        if filename.starts_with(Self::LOCAL_UPLOAD_PREFIX) {
            return self.get_local_upload(filename).ok_or_else(|| {
                AppError::Other(format!(
                    "Cached local upload '{filename}' expired or was not found; re-upload the image"
                ))
            });
        }
        // Uploaded names come from user files and routinely carry spaces and
        // other characters that need escaping in a query string.
        let encode = |s: &str| {
            percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
        };
        let (base_url, auth_token) = self.endpoint_for_worker(worker_id).await?;
        let url = format!(
            "{}/view?filename={}&subfolder={}&type=input",
            base_url,
            encode(filename),
            encode(subfolder)
        );
        let resp = super::gpu_manager::apply_bearer_auth(
            self.http_client.get(&url),
            auth_token.as_deref(),
        )
        .send()
        .await?;
        if !resp.status().is_success() {
            return Err(AppError::ApiError {
                status: resp.status().as_u16(),
                message: "Failed to fetch input image".to_string(),
            });
        }
        Ok(resp.bytes().await?.to_vec())
    }
}

/// Body for ComfyUI's `POST /prompt`. A workflow carrying its own live preview
/// node turns off ComfyUI's default previewer for that prompt only, so its
/// single-frame JPEGs do not interleave with the animated preview.
pub fn prompt_request_body(workflow: Value, client_id: &str) -> Value {
    let has_live_preview = workflow.as_object().is_some_and(|nodes| {
        nodes
            .values()
            .any(|node| node["class_type"] == "MooshieH3LivePreview")
    });
    let mut body = serde_json::json!({
        "prompt": workflow,
        "client_id": client_id,
    });
    if has_live_preview {
        body["extra_data"] = serde_json::json!({ "preview_method": "none" });
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_body_turns_off_default_previews_only_for_live_preview_workflows() {
        let plain = serde_json::json!({ "1": { "class_type": "KSampler", "inputs": {} } });
        let body = prompt_request_body(plain.clone(), "app");
        assert_eq!(body["prompt"], plain);
        assert_eq!(body["client_id"], "app");
        assert!(body.get("extra_data").is_none());

        let preview = serde_json::json!({
            "1": { "class_type": "KSampler", "inputs": {} },
            "2": { "class_type": "MooshieH3LivePreview", "inputs": {} }
        });
        let body = prompt_request_body(preview, "app");
        assert_eq!(body["extra_data"]["preview_method"], "none");
    }

    #[test]
    fn proxy_rejection_415_always_matches() {
        assert!(is_proxy_upload_rejection(415, ""));
        assert!(is_proxy_upload_rejection(415, r#"{"error":"unsupported"}"#));
        // Even an innocuous body: 415 alone is decisive
        assert!(is_proxy_upload_rejection(415, "OK"));
    }

    #[test]
    fn proxy_rejection_400_multipart_body() {
        // A gateway that only accepts JSON might say this:
        let body = r#"{"message":"Multipart form data is not supported. Use application/json."}"#;
        assert!(is_proxy_upload_rejection(400, body));
    }

    #[test]
    fn proxy_rejection_422_content_type_body() {
        let body = "Invalid content-type header for this endpoint";
        assert!(is_proxy_upload_rejection(422, body));
    }

    #[test]
    fn proxy_rejection_does_not_match_plain_comfyui_json_error() {
        // A normal ComfyUI JSON error body (e.g. validation failure) must NOT
        // be classified as a proxy rejection even though it's JSON.
        let body = r#"{"error":"node_not_found","details":"KSampler not registered"}"#;
        assert!(!is_proxy_upload_rejection(400, body));
        assert!(!is_proxy_upload_rejection(422, body));
    }

    #[test]
    fn proxy_rejection_does_not_match_non_4xx() {
        // Non-4xx errors are never proxy rejections in this heuristic.
        let body = r#"{"error":"internal error"}"#;
        assert!(!is_proxy_upload_rejection(500, body));
        assert!(!is_proxy_upload_rejection(200, body));
    }

    #[test]
    fn proxy_rejection_unsupported_media_type_phrase_in_body() {
        let body = "413 - Request Entity Too Large: unsupported media type for upload";
        assert!(is_proxy_upload_rejection(413, body));
    }
}

#[cfg(test)]
mod view_request_tests {
    use super::{classify_upload_error, is_safe_view_target, output_view_request};
    use crate::error::AppError;

    #[test]
    fn view_targets_must_stay_inside_the_output_dir() {
        assert!(is_safe_view_target("ComfyUI_00001_.png", ""));
        assert!(is_safe_view_target("mooshie_yue2_00001_.flac", "audio"));
        assert!(is_safe_view_target("x.png", "a/b"));
        assert!(is_safe_view_target("x.png", "a\\b"));

        assert!(!is_safe_view_target("", ""));
        assert!(!is_safe_view_target("../x.png", ""));
        assert!(!is_safe_view_target("a/x.png", ""));
        assert!(!is_safe_view_target("D:x.png", ""));
        assert!(!is_safe_view_target("x.png", ".."));
        assert!(!is_safe_view_target("x.png", "a/../.."));
        assert!(!is_safe_view_target("x.png", "/etc"));
        assert!(!is_safe_view_target("x.png", "\\server"));
        assert!(!is_safe_view_target("x.png", "C:\\Windows"));
    }

    #[test]
    fn view_query_keeps_injected_params_inside_their_value() {
        let client = reqwest::Client::new();
        let req = output_view_request(&client, "http://127.0.0.1:8188", "x.png&type=input", "")
            .expect("valid target")
            .build()
            .expect("request builds");
        let pairs: Vec<(String, String)> = req
            .url()
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("filename".to_string(), "x.png&type=input".to_string()),
                ("subfolder".to_string(), String::new()),
                ("type".to_string(), "output".to_string()),
            ]
        );
        assert_eq!(req.url().path(), "/view");
    }

    #[test]
    fn view_request_refuses_traversal() {
        let client = reqwest::Client::new();
        assert!(
            output_view_request(&client, "http://127.0.0.1:8188", "x.png", "../input").is_err()
        );
    }

    #[test]
    fn proxy_error_body_truncation_is_char_safe() {
        // 2-byte chars put a char boundary on every even byte; 3-byte ones
        // put the 300th byte in the middle of a char.
        for body in ["\u{e9}".repeat(400), "\u{20ac}".repeat(400)] {
            match classify_upload_error("http://127.0.0.1:8188", 415, &body) {
                AppError::Other(msg) => assert!(msg.contains("(truncated)")),
                other => panic!("unexpected error: {other:?}"),
            }
        }
    }
}

#[cfg(test)]
mod download_error_redaction_tests {
    use super::{
        download_status_error_message, redact_url_for_display,
        reject_non_model_download_content_type,
    };
    use crate::error::AppError;

    const KEYED: &str =
        "https://user:pw@civitai.com/api/download/models/42?type=Model&token=SECRETKEY#x";

    #[test]
    fn urls_lose_query_fragment_and_userinfo() {
        assert_eq!(
            redact_url_for_display(KEYED),
            "https://civitai.com/api/download/models/42"
        );
        assert_eq!(
            redact_url_for_display("not a url?token=SECRETKEY"),
            "not a url"
        );
        assert_eq!(
            redact_url_for_display("https://huggingface.co/a/b/resolve/main/c.safetensors"),
            "https://huggingface.co/a/b/resolve/main/c.safetensors"
        );
    }

    #[test]
    fn download_errors_never_quote_the_token() {
        for status in [401u16, 404, 500] {
            let msg = download_status_error_message(
                KEYED,
                reqwest::StatusCode::from_u16(status).unwrap(),
            );
            assert!(!msg.contains("SECRETKEY"), "{msg}");
            assert!(msg.contains("civitai.com/api/download/models/42"), "{msg}");
        }
        // The CivitAI-specific hint still applies after redaction.
        let msg = download_status_error_message(KEYED, reqwest::StatusCode::UNAUTHORIZED);
        assert!(msg.contains("CivitAI rejected this download"), "{msg}");

        match reject_non_model_download_content_type(KEYED, "text/html") {
            Err(AppError::ApiError { message, .. }) => {
                assert!(!message.contains("SECRETKEY"), "{message}")
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }
}

#[cfg(test)]
mod hf_auth_safety_tests {
    use super::{
        huggingface_auth_header, huggingface_token_for_url_with_config, is_huggingface_url,
        should_send_hf_auth_to_url,
    };
    use crate::config::AppConfig;

    #[test]
    fn hf_auth_host_guard_allows_only_first_party_https_without_signed_params() {
        for ok in [
            "https://huggingface.co/api/models",
            "https://huggingface.co/black-forest-labs/FLUX.1-dev/resolve/main/ae.safetensors",
            "https://hf.co/black-forest-labs/FLUX.1-dev/resolve/main/ae.safetensors",
            "https://www.huggingface.co/owner/repo/resolve/main/model.safetensors",
            "https://router.huggingface.co/v1/models",
        ] {
            let u = reqwest::Url::parse(ok).unwrap();
            assert!(should_send_hf_auth_to_url(&u), "expected allowed: {ok}");
        }

        for denied in [
            "http://huggingface.co/owner/repo/resolve/main/a.safetensors",
            "http://hf.co/owner/repo/resolve/main/a.safetensors",
            "https://user:pass@huggingface.co/owner/repo",
            "https://cdn-lfs.huggingface.co/repos/123",
            "https://cdn-lfs-us-1.huggingface.co/repos/123?Expires=1&Signature=abc&Key-Pair-Id=K",
            "https://cas-bridge.xethub.hf.co/xet-bridge-us/foo",
            "https://cdn-lfs.hf.co/repos/123",
            "https://s3.amazonaws.com/bucket/key?X-Amz-Signature=deadbeef",
            "https://d123.cloudfront.net/file.safetensors",
            "https://huggingface.co/signed?Signature=abc",
            "https://huggingface.co/signed?X-Amz-Signature=abc",
            "https://huggingface.co.evil.com/api/models",
            "https://evil-huggingface.co/api/models",
        ] {
            let u = reqwest::Url::parse(denied).unwrap();
            assert!(!should_send_hf_auth_to_url(&u), "expected denied: {denied}");
        }
    }

    #[test]
    fn is_huggingface_url_recognizes_hf_and_hf_co() {
        assert!(is_huggingface_url("https://huggingface.co/a/b"));
        assert!(is_huggingface_url("https://hf.co/a/b"));
        assert!(is_huggingface_url("https://cdn-lfs.hf.co/a/b"));
        assert!(!is_huggingface_url("https://civitai.com/api/v1/models"));
        assert!(!is_huggingface_url("https://huggingface.co.evil.com/a/b"));
    }

    #[test]
    fn huggingface_auth_header_resolves_config_token() {
        let cfg = AppConfig {
            hf_token: Some("  hf_test_secret_123  ".into()),
            ..Default::default()
        };
        assert_eq!(
            huggingface_auth_header(&cfg).as_deref(),
            Some("Bearer hf_test_secret_123")
        );
        assert_eq!(
            huggingface_token_for_url_with_config(
                "https://huggingface.co/owner/repo/resolve/main/m.safetensors",
                Some(&cfg)
            )
            .as_deref(),
            Some("hf_test_secret_123")
        );
        assert_eq!(
            huggingface_token_for_url_with_config(
                "https://cas-bridge.xethub.hf.co/object/123",
                Some(&cfg)
            ),
            None
        );
        assert_eq!(
            huggingface_token_for_url_with_config(
                "https://s3.amazonaws.com/bucket/m.safetensors",
                Some(&cfg)
            ),
            None
        );
    }
}
