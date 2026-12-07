//! Live Hugging Face Hub model search, repository file tree inspection, and
//! Hugging Face token management.
//!
//! Compiles in both `desktop` and `server` builds; the `#[tauri::command]`
//! wrappers are `#[cfg(feature = "desktop")]`, while `*_internal` entry points
//! are shared with `webserver.rs`.

use std::collections::HashMap;
#[cfg(feature = "desktop")]
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(feature = "desktop")]
use tauri::State;

use crate::comfyui::client::{is_huggingface_url, resolve_hf_token, send_hf_safe_request};
use crate::error::AppError;
use crate::state::AppState;

const HF_API_BASE: &str = "https://huggingface.co/api/models";
const HF_REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const HF_USER_AGENT: &str = "MooshieUI";

const MODEL_FILE_EXTENSIONS: &[&str] = &[
    "safetensors",
    "gguf",
    "ckpt",
    "pt",
    "pth",
    "bin",
    "onnx",
    "sft",
];

const LOCAL_MODEL_SCAN_CATEGORIES: &[&str] = &[
    "checkpoints",
    "diffusion_models",
    "text_encoders",
    "vae",
    "loras",
    "controlnet",
    "upscale_models",
    "latent_upscale_models",
    "model_patches",
    "unet",
    "clip",
    "embeddings",
];

const RESERVED_HF_PREFIXES: &[&str] = &[
    "api",
    "blog",
    "collections",
    "datasets",
    "docs",
    "enterprise",
    "join",
    "login",
    "models",
    "organizations",
    "papers",
    "pricing",
    "settings",
    "spaces",
    "tasks",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HfModelSummary {
    pub id: String,
    pub author: String,
    pub downloads: u64,
    pub likes: u64,
    pub last_modified: Option<String>,
    pub gated: bool,
    pub tags: Vec<String>,
    pub pipeline_tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HfRepoFile {
    pub path: String,
    pub filename: String,
    pub suggested_filename: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub is_model_file: bool,
    pub suggested_category: String,
    pub download_url: String,
    pub already_installed: bool,
    pub installed_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HfRepoTree {
    pub repo_id: String,
    pub revision: String,
    pub gated: bool,
    pub has_hf_token: bool,
    pub has_masked_hashes: bool,
    pub highlighted_file: Option<String>,
    pub author: Option<String>,
    pub downloads: u64,
    pub likes: u64,
    pub tags: Vec<String>,
    pub pipeline_tag: Option<String>,
    pub files: Vec<HfRepoFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedHfRepo {
    pub owner: String,
    pub repo: String,
    pub revision: String,
    pub highlighted_file: Option<String>,
}

impl ParsedHfRepo {
    pub fn repo_id(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }
}

/// Normalize Hugging Face's `gated` JSON field, which may be `false`, `true`,
/// `"auto"`, `"manual"`, or absent.
pub(crate) fn normalize_hf_gated(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("false")
        }
        _ => false,
    }
}

/// Strictly whitelist the sort parameter for `/api/models`.
pub(crate) fn whitelist_hf_sort(sort: &str) -> Result<&'static str, AppError> {
    match sort.trim() {
        "" | "downloads" => Ok("downloads"),
        "likes" => Ok("likes"),
        "lastModified" => Ok("lastModified"),
        "trendingScore" => Ok("trendingScore"),
        _ => Err(AppError::Other(
            "Invalid Hugging Face sort option (expected downloads, likes, lastModified, or trendingScore)".into(),
        )),
    }
}

fn is_valid_hf_repo_segment(seg: &str) -> bool {
    if seg.is_empty() || seg.len() > 128 {
        return false;
    }
    if seg == "." || seg == ".." || seg.contains("..") {
        return false;
    }
    if seg.starts_with('.') || seg.ends_with('.') {
        return false;
    }
    seg.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(crate) fn validate_hf_revision(revision: Option<&str>) -> Result<String, AppError> {
    let trimmed = revision.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        return Ok("main".to_string());
    }
    if trimmed.len() > 128
        || trimmed.starts_with('/')
        || trimmed.ends_with('/')
        || trimmed.contains("//")
        || trimmed.contains("..")
        || trimmed.contains('%')
        || trimmed.contains('\\')
    {
        return Err(AppError::Other("Invalid Hugging Face revision".into()));
    }
    for part in trimmed.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(AppError::Other("Invalid Hugging Face revision".into()));
        }
    }
    Ok(trimmed.to_string())
}

fn validate_safe_repo_rel_path(path: &str) -> Option<String> {
    let trimmed = path.trim().trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.contains('%')
        || trimmed.contains('?')
        || trimmed.contains('#')
    {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains(".."))
    {
        return None;
    }
    Some(parts.join("/"))
}

/// Parse and strictly validate a Hugging Face repository specifier:
/// accepts `"owner/repo"` or an `https://` URL on `huggingface.co` / `hf.co`
/// (including `/tree/<rev>` and `/blob/<rev>/...` or `/resolve/<rev>/...`).
pub(crate) fn parse_huggingface_repo_input(
    repo_input: &str,
    revision_override: Option<&str>,
) -> Result<ParsedHfRepo, AppError> {
    let trimmed = repo_input.trim();
    if trimmed.is_empty() {
        return Err(AppError::Other(
            "Enter a Hugging Face repository (owner/repo) or URL".into(),
        ));
    }
    if trimmed.contains('\\') || trimmed.contains('\0') || trimmed.contains('%') {
        return Err(AppError::Other(
            "Invalid Hugging Face repository input".into(),
        ));
    }

    let (segments, has_scheme) = if trimmed.contains("://") {
        let parsed = reqwest::Url::parse(trimmed)
            .map_err(|_| AppError::Other("Invalid Hugging Face repository URL".into()))?;
        if parsed.scheme() != "https" {
            return Err(AppError::Other(
                "Hugging Face repository URLs must use https://".into(),
            ));
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(AppError::Other(
                "Credentials in repository URL are not allowed".into(),
            ));
        }
        if parsed.query().is_some() || parsed.fragment().is_some() {
            return Err(AppError::Other(
                "Query parameters and fragments are not allowed in repository URLs".into(),
            ));
        }
        let host = parsed
            .host_str()
            .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(
            host.as_str(),
            "huggingface.co" | "www.huggingface.co" | "hf.co" | "www.hf.co"
        ) {
            return Err(AppError::Other(
                "URL must point to huggingface.co or hf.co".into(),
            ));
        }
        let segs: Vec<String> = parsed
            .path_segments()
            .map(|iter| iter.filter(|s| !s.is_empty()).map(str::to_string).collect())
            .unwrap_or_default();
        (segs, true)
    } else {
        if trimmed.contains('?') || trimmed.contains('#') || trimmed.contains('@') {
            return Err(AppError::Other(
                "Invalid characters in Hugging Face repository ID".into(),
            ));
        }
        let clean = trimmed.trim_matches('/');
        let segs: Vec<String> = clean
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        (segs, false)
    };

    if segments.len() < 2 {
        return Err(AppError::Other(
            "Expected a Hugging Face repository in owner/repo format".into(),
        ));
    }

    let owner = &segments[0];
    let repo = &segments[1];
    if RESERVED_HF_PREFIXES
        .iter()
        .any(|reserved| owner.eq_ignore_ascii_case(reserved))
    {
        return Err(AppError::Other(
            "Expected a Hugging Face model repository (owner/repo), not a datasets/spaces/system path"
                .into(),
        ));
    }
    if !is_valid_hf_repo_segment(owner) || !is_valid_hf_repo_segment(repo) {
        return Err(AppError::Other("Invalid owner or repository name".into()));
    }

    let mut url_revision: Option<String> = None;
    let mut highlighted_file: Option<String> = None;

    if segments.len() > 2 {
        let kind = segments[2].as_str();
        if !matches!(kind, "tree" | "blob" | "resolve") {
            let msg = if has_scheme {
                "Unsupported Hugging Face repository path (expected repo root, /tree/<rev>, /blob/<rev>/..., or /resolve/<rev>/...)"
            } else {
                "Expected owner/repo format"
            };
            return Err(AppError::Other(msg.into()));
        }
        if segments.len() >= 4 {
            url_revision = Some(segments[3].clone());
        }
        if matches!(kind, "blob" | "resolve") && segments.len() > 4 {
            highlighted_file = validate_safe_repo_rel_path(&segments[4..].join("/"));
        }
    }

    let effective_rev = match revision_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(explicit) => validate_hf_revision(Some(explicit))?,
        None => validate_hf_revision(url_revision.as_deref())?,
    };

    Ok(ParsedHfRepo {
        owner: owner.to_string(),
        repo: repo.to_string(),
        revision: effective_rev,
        highlighted_file,
    })
}

pub(crate) fn is_hf_model_filename(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower
        .rsplit_once('.')
        .is_some_and(|(_, ext)| MODEL_FILE_EXTENSIONS.contains(&ext))
}

pub(crate) fn infer_hf_model_category(path: &str) -> &'static str {
    let lower = path.trim().to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('/').filter(|s| !s.is_empty()).collect();
    let (dirs, filename) = match parts.split_last() {
        Some((file, dirs)) => (dirs, *file),
        None => (&[][..], lower.as_str()),
    };

    // Check explicit folder names from innermost to outermost.
    for dir in dirs.iter().rev() {
        match *dir {
            "text_encoders" | "text_encoder" | "text_encoder_2" | "text_encoder_3" | "clip"
            | "clip_gguf" | "t5" => return "text_encoders",
            "vae" | "vae_approx" | "taesd" => return "vae",
            "loras" | "lora" | "lycoris" => return "loras",
            "controlnet" | "control_net" | "controlnets" => return "controlnet",
            "upscale_models" | "upscalers" | "upscaler" | "esrgan" | "realesrgan" | "swinir" => {
                return "upscale_models"
            }
            "model_patches" | "patches" | "ipadapter" | "ip_adapter" | "redux" => {
                return "model_patches"
            }
            "diffusion_models" | "diffusion_model" | "unet" | "unet_gguf" | "transformer"
            | "transformers" => return "diffusion_models",
            "checkpoints" | "checkpoint" | "comfyui_checkpoints" => return "checkpoints",
            _ => {}
        }
    }

    // Fallback to filename heuristics when folder path is generic/root.
    if filename.contains("lora")
        || filename.contains("lycoris")
        || filename.contains("locon")
        || filename.contains("loha")
        || filename.contains("lokr")
    {
        return "loras";
    }
    if filename.contains("controlnet")
        || filename.contains("control_net")
        || filename.contains("control-net")
        || filename.contains("t2i-adapter")
        || filename.contains("t2i_adapter")
    {
        return "controlnet";
    }
    if filename.contains("upscale")
        || filename.contains("esrgan")
        || filename.contains("realesrgan")
        || filename.contains("omnisr")
        || filename.contains("ultrasharp")
        || filename.contains("remacri")
        || filename.contains("swinir")
        || filename.starts_with("4x")
        || filename.starts_with("2x")
        || filename.starts_with("8x")
    {
        return "upscale_models";
    }
    if filename.contains("model_patch")
        || filename.contains("ip-adapter")
        || filename.contains("ip_adapter")
        || filename.contains("ipadapter")
        || filename.contains("redux")
        || filename.contains("ref_adapter")
        || filename.contains("snapref")
    {
        return "model_patches";
    }
    if filename.contains("vae")
        || filename.contains("taef")
        || filename.contains("taesd")
        || filename.contains("stage_a")
        || filename == "ae.safetensors"
        || filename.starts_with("ae.")
    {
        return "vae";
    }
    if filename.contains("t5xxl")
        || filename.contains("umt5")
        || filename.contains("byt5")
        || filename.contains("clip_l")
        || filename.contains("clip-l")
        || filename.contains("clip_g")
        || filename.contains("clip-g")
        || filename.contains("text_encoder")
        || filename.contains("text-encoder")
        || filename.contains("qwen_3_")
        || filename.contains("qwen3_")
        || filename.contains("qwen3vl")
        || filename.contains("qwen3.5")
        || filename.contains("mmproj")
    {
        return "text_encoders";
    }
    if filename.ends_with(".gguf")
        || filename.contains("unet")
        || filename.contains("diffusion_pytorch_model")
        || filename.contains("diffusion_model")
        || filename.contains("stage_b_lite")
        || filename.contains("stage_c_lite")
    {
        return "diffusion_models";
    }

    "checkpoints"
}

fn sanitize_filename_token(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Derive a collision-safe target filename when the repo file has a generic
/// Diffusers-style name such as `model.safetensors` or
/// `diffusion_pytorch_model.safetensors`.
pub(crate) fn suggest_install_filename(repo_name: &str, rel_path: &str) -> String {
    let parts: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
    let basename = parts.last().copied().unwrap_or(rel_path);
    let lower = basename.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    let is_generic = matches!(
        stem,
        "model" | "diffusion_pytorch_model" | "pytorch_model" | "weights"
    ) || stem.starts_with("model-00")
        || stem.starts_with("diffusion_pytorch_model-00")
        || stem.starts_with("pytorch_model-00");

    if !is_generic {
        return basename.to_string();
    }

    let parent = parts
        .len()
        .checked_sub(2)
        .and_then(|idx| parts.get(idx).copied())
        .filter(|p| !p.is_empty());
    let repo_prefix = sanitize_filename_token(repo_name);
    match parent {
        Some(p) => format!(
            "{}_{}_{}",
            repo_prefix,
            sanitize_filename_token(p),
            basename
        ),
        None => format!("{}_{}", repo_prefix, basename),
    }
}

pub(crate) fn extract_valid_lfs_sha256(entry: &Value) -> (Option<String>, bool) {
    let Some(oid) = entry
        .get("lfs")
        .and_then(|lfs| lfs.get("oid"))
        .and_then(Value::as_str)
        .map(str::trim)
    else {
        return (None, false);
    };

    if oid.chars().all(|c| c == '*') {
        return (None, true);
    }
    if oid.len() == 64 && oid.bytes().all(|b| b.is_ascii_hexdigit()) {
        (Some(oid.to_ascii_lowercase()), false)
    } else {
        (None, false)
    }
}

fn parse_hf_model_summary(item: &Value) -> Option<HfModelSummary> {
    let id = item.get("id")?.as_str()?.trim().to_string();
    if id.is_empty() {
        return None;
    }
    let author = item
        .get("author")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| id.split('/').next().unwrap_or("").to_string());
    let downloads = item.get("downloads").and_then(Value::as_u64).unwrap_or(0);
    let likes = item.get("likes").and_then(Value::as_u64).unwrap_or(0);
    let last_modified = item
        .get("lastModified")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let gated = normalize_hf_gated(item.get("gated"));
    let tags = item
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let pipeline_tag = item
        .get("pipeline_tag")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    Some(HfModelSummary {
        id,
        author,
        downloads,
        likes,
        last_modified,
        gated,
        tags,
        pipeline_tag,
    })
}

pub async fn set_hf_token_internal(
    state: &AppState,
    token: &str,
    allow_env_ref: bool,
) -> Result<bool, AppError> {
    let trimmed = token.trim();
    crate::key_source::check(trimmed).map_err(AppError::Other)?;
    if !allow_env_ref && crate::key_source::is_env_ref(trimmed) {
        return Err(AppError::Other(
            "Only the instance owner can read keys from environment variables.".into(),
        ));
    }
    let configured = !trimmed.is_empty();
    let mut cfg = state.config.write().await;
    cfg.hf_token = if configured {
        Some(trimmed.to_string())
    } else {
        None
    };
    crate::config::save_config(&cfg).map_err(AppError::Other)?;
    Ok(configured)
}

pub async fn has_hf_token_internal(state: &AppState) -> bool {
    let cfg = state.config.read().await;
    resolve_hf_token(Some(&cfg)).is_some()
}

pub async fn search_huggingface_models_internal(
    state: &AppState,
    query: String,
    sort: String,
    limit: Option<u32>,
) -> Result<Vec<HfModelSummary>, AppError> {
    let sort_key = whitelist_hf_sort(&sort)?;
    let clamped_limit = limit.unwrap_or(24).clamp(1, 50);

    let mut url = reqwest::Url::parse(HF_API_BASE)
        .map_err(|_| AppError::Other("Invalid Hugging Face API URL".into()))?;
    {
        let mut pairs = url.query_pairs_mut();
        let trimmed_query = query.trim();
        if !trimmed_query.is_empty() {
            pairs.append_pair("search", trimmed_query);
        }
        pairs.append_pair("sort", sort_key);
        pairs.append_pair("direction", "-1");
        pairs.append_pair("limit", &clamped_limit.to_string());
        for field in [
            "author",
            "lastModified",
            "gated",
            "downloads",
            "likes",
            "tags",
            "pipeline_tag",
        ] {
            pairs.append_pair("expand[]", field);
        }
    }

    let hf_token = {
        let cfg = state.config.read().await;
        resolve_hf_token(Some(&cfg))
    };

    let resp = send_hf_safe_request(
        &state.http_client_no_redirect,
        reqwest::Method::GET,
        url.as_str(),
        hf_token.as_deref(),
        &[
            ("Accept", "application/json"),
            ("User-Agent", HF_USER_AGENT),
        ],
        Some(HF_REQUEST_TIMEOUT),
    )
    .await?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(AppError::ApiError {
            status: status.as_u16(),
            message: if body.is_empty() {
                status.to_string()
            } else {
                crate::http_error::readable_body("Hugging Face", status.as_u16(), &body)
            },
        });
    }

    let items: Vec<Value> = serde_json::from_str(&body)
        .map_err(|e| AppError::Other(format!("Failed to parse Hugging Face response: {e}")))?;

    Ok(items.iter().filter_map(parse_hf_model_summary).collect())
}

#[derive(Clone)]
struct LocalModelCandidate {
    category: String,
    filename: String,
    path: std::path::PathBuf,
}

fn match_local_installed_files(
    comfyui_path: &str,
    extra_model_paths: Option<&str>,
    files: &mut [HfRepoFile],
) {
    if comfyui_path.trim().is_empty() && extra_model_paths.is_none_or(|s| s.trim().is_empty()) {
        return;
    }

    let mut cached_by_hash: HashMap<String, LocalModelCandidate> = HashMap::new();
    let mut uncached_by_size: HashMap<u64, Vec<LocalModelCandidate>> = HashMap::new();
    let mut seen_paths = std::collections::HashSet::new();

    for category in LOCAL_MODEL_SCAN_CATEGORIES {
        let Ok(list) = crate::commands::api::list_model_files_for_config(
            comfyui_path,
            extra_model_paths,
            category,
        ) else {
            continue;
        };
        for entry in list {
            if entry.size_bytes == 0 {
                continue;
            }
            let path = std::path::PathBuf::from(&entry.path);
            let canonical_key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !seen_paths.insert(canonical_key) {
                continue;
            }
            let candidate = LocalModelCandidate {
                category: category.to_string(),
                filename: entry.filename,
                path: path.clone(),
            };
            if let Some(cached) = crate::model_hash_cache::cached_sha256_if_fresh(&path) {
                cached_by_hash
                    .entry(cached.to_ascii_lowercase())
                    .or_insert(candidate);
            } else {
                uncached_by_size
                    .entry(entry.size_bytes)
                    .or_default()
                    .push(candidate);
            }
        }
    }

    for file in files.iter_mut() {
        let Some(ref sha) = file.sha256 else {
            continue;
        };
        let needle = sha.to_ascii_lowercase();
        if let Some(hit) = cached_by_hash.get(&needle) {
            file.already_installed = true;
            file.installed_path = Some(format!("{}/{}", hit.category, hit.filename));
            continue;
        }
        if file.size == 0 {
            continue;
        }
        if let Some(candidates) = uncached_by_size.get(&file.size) {
            for candidate in candidates {
                let Ok(computed) = crate::model_hash_cache::sha256(&candidate.path) else {
                    continue;
                };
                let computed_lc = computed.to_ascii_lowercase();
                cached_by_hash
                    .entry(computed_lc.clone())
                    .or_insert_with(|| candidate.clone());
                if computed_lc == needle {
                    file.already_installed = true;
                    file.installed_path =
                        Some(format!("{}/{}", candidate.category, candidate.filename));
                    break;
                }
            }
        }
    }
}

pub async fn list_huggingface_repo_files_internal(
    state: &AppState,
    repo_input: String,
    revision: Option<String>,
) -> Result<HfRepoTree, AppError> {
    let parsed = parse_huggingface_repo_input(&repo_input, revision.as_deref())?;
    let repo_id = parsed.repo_id();
    let rev = parsed.revision.clone();

    let hf_token = {
        let cfg = state.config.read().await;
        resolve_hf_token(Some(&cfg))
    };
    let has_hf_token = hf_token.is_some();

    let mut meta_url = reqwest::Url::parse(HF_API_BASE)
        .map_err(|_| AppError::Other("Invalid Hugging Face API URL".into()))?;
    meta_url
        .path_segments_mut()
        .map_err(|_| AppError::Other("Invalid Hugging Face API URL".into()))?
        .push(&parsed.owner)
        .push(&parsed.repo);
    {
        let mut pairs = meta_url.query_pairs_mut();
        for field in [
            "author",
            "gated",
            "downloads",
            "likes",
            "tags",
            "pipeline_tag",
        ] {
            pairs.append_pair("expand[]", field);
        }
    }

    let mut tree_url = reqwest::Url::parse(HF_API_BASE)
        .map_err(|_| AppError::Other("Invalid Hugging Face API URL".into()))?;
    {
        let mut segs = tree_url
            .path_segments_mut()
            .map_err(|_| AppError::Other("Invalid Hugging Face API URL".into()))?;
        segs.push(&parsed.owner);
        segs.push(&parsed.repo);
        segs.push("tree");
        for part in rev.split('/') {
            segs.push(part);
        }
    }
    tree_url
        .query_pairs_mut()
        .append_pair("recursive", "1")
        .append_pair("expand", "true");

    let headers = [
        ("Accept", "application/json"),
        ("User-Agent", HF_USER_AGENT),
    ];
    let (meta_res, tree_res) = tokio::join!(
        send_hf_safe_request(
            &state.http_client_no_redirect,
            reqwest::Method::GET,
            meta_url.as_str(),
            hf_token.as_deref(),
            &headers,
            Some(HF_REQUEST_TIMEOUT),
        ),
        send_hf_safe_request(
            &state.http_client_no_redirect,
            reqwest::Method::GET,
            tree_url.as_str(),
            hf_token.as_deref(),
            &headers,
            Some(HF_REQUEST_TIMEOUT),
        )
    );

    let tree_resp = tree_res?;
    let tree_status = tree_resp.status();
    let tree_body = tree_resp.text().await.unwrap_or_default();
    if !tree_status.is_success() {
        let code = tree_status.as_u16();
        let msg = if matches!(code, 401 | 403) {
            "This Hugging Face repository is gated or private. Accept the license on Hugging Face and configure a valid Hugging Face token."
                .to_string()
        } else if tree_body.is_empty() {
            tree_status.to_string()
        } else {
            crate::http_error::readable_body("Hugging Face", code, &tree_body)
        };
        return Err(AppError::ApiError {
            status: code,
            message: msg,
        });
    }

    let tree_entries: Vec<Value> = serde_json::from_str(&tree_body)
        .map_err(|e| AppError::Other(format!("Failed to parse Hugging Face tree: {e}")))?;

    let mut gated = false;
    let mut meta_summary: Option<HfModelSummary> = None;
    if let Ok(meta_resp) = meta_res {
        let meta_status = meta_resp.status();
        if matches!(meta_status.as_u16(), 401 | 403) {
            gated = true;
        } else if meta_status.is_success() {
            if let Ok(meta_body) = meta_resp.text().await {
                if let Ok(val) = serde_json::from_str::<Value>(&meta_body) {
                    meta_summary = parse_hf_model_summary(&val);
                    if let Some(ref s) = meta_summary {
                        gated = s.gated;
                    }
                }
            }
        }
    }

    let mut has_masked_hashes = false;
    let mut files: Vec<HfRepoFile> = Vec::new();
    for entry in &tree_entries {
        if entry.get("type").and_then(Value::as_str) != Some("file") {
            continue;
        }
        let Some(raw_path) = entry.get("path").and_then(Value::as_str) else {
            continue;
        };
        let Some(rel_path) = validate_safe_repo_rel_path(raw_path) else {
            continue;
        };
        let filename = rel_path.rsplit('/').next().unwrap_or(&rel_path).to_string();
        let size = entry
            .get("size")
            .and_then(Value::as_u64)
            .or_else(|| {
                entry
                    .get("lfs")
                    .and_then(|l| l.get("size"))
                    .and_then(Value::as_u64)
            })
            .unwrap_or(0);
        let (sha256, masked) = extract_valid_lfs_sha256(entry);
        if masked {
            has_masked_hashes = true;
        }
        let is_model_file = is_hf_model_filename(&rel_path);
        let suggested_category = infer_hf_model_category(&rel_path).to_string();
        let suggested_filename = suggest_install_filename(&parsed.repo, &rel_path);

        let mut download_url = reqwest::Url::parse("https://huggingface.co")
            .map_err(|_| AppError::Other("Invalid base URL".into()))?;
        {
            let mut segs = download_url
                .path_segments_mut()
                .map_err(|_| AppError::Other("Invalid download URL".into()))?;
            segs.push(&parsed.owner);
            segs.push(&parsed.repo);
            segs.push("resolve");
            for part in rev.split('/') {
                segs.push(part);
            }
            for part in rel_path.split('/') {
                segs.push(part);
            }
        }
        if !is_huggingface_url(download_url.as_str()) {
            continue;
        }

        files.push(HfRepoFile {
            path: rel_path,
            filename,
            suggested_filename,
            size,
            sha256,
            is_model_file,
            suggested_category,
            download_url: download_url.to_string(),
            already_installed: false,
            installed_path: None,
        });
    }

    if has_masked_hashes {
        gated = true;
    }

    files.sort_by(|a, b| {
        b.is_model_file
            .cmp(&a.is_model_file)
            .then_with(|| a.path.to_lowercase().cmp(&b.path.to_lowercase()))
    });

    let (comfyui_path, extra_model_paths) = {
        let cfg = state.config.read().await;
        (cfg.comfyui_path.clone(), cfg.extra_model_paths.clone())
    };
    let files = tokio::task::spawn_blocking(move || {
        let mut files = files;
        match_local_installed_files(&comfyui_path, extra_model_paths.as_deref(), &mut files);
        files
    })
    .await
    .map_err(|e| AppError::Other(format!("Local model scan failed: {e}")))?;

    Ok(HfRepoTree {
        repo_id: meta_summary
            .as_ref()
            .map(|m| m.id.clone())
            .unwrap_or(repo_id),
        revision: rev,
        gated,
        has_hf_token,
        has_masked_hashes,
        highlighted_file: parsed.highlighted_file,
        author: meta_summary.as_ref().map(|m| m.author.clone()),
        downloads: meta_summary.as_ref().map(|m| m.downloads).unwrap_or(0),
        likes: meta_summary.as_ref().map(|m| m.likes).unwrap_or(0),
        tags: meta_summary
            .as_ref()
            .map(|m| m.tags.clone())
            .unwrap_or_default(),
        pipeline_tag: meta_summary.and_then(|m| m.pipeline_tag),
        files,
    })
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn set_hf_token(
    state: State<'_, Arc<AppState>>,
    token: String,
) -> Result<bool, AppError> {
    set_hf_token_internal(state.inner(), &token, true).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn has_hf_token(state: State<'_, Arc<AppState>>) -> Result<bool, AppError> {
    Ok(has_hf_token_internal(state.inner()).await)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn search_huggingface_models(
    state: State<'_, Arc<AppState>>,
    query: String,
    sort: String,
    limit: Option<u32>,
) -> Result<Vec<HfModelSummary>, AppError> {
    search_huggingface_models_internal(state.inner(), query, sort, limit).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn list_huggingface_repo_files(
    state: State<'_, Arc<AppState>>,
    repo_input: String,
    revision: Option<String>,
) -> Result<HfRepoTree, AppError> {
    list_huggingface_repo_files_internal(state.inner(), repo_input, revision).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn repo_input_parser_accepts_shorthand_and_valid_hf_urls() {
        let p = parse_huggingface_repo_input("black-forest-labs/FLUX.1-dev", None).unwrap();
        assert_eq!(p.repo_id(), "black-forest-labs/FLUX.1-dev");
        assert_eq!(p.revision, "main");
        assert_eq!(p.highlighted_file, None);

        let p2 = parse_huggingface_repo_input(
            "https://huggingface.co/Comfy-Org/z_image_turbo/tree/v1.0",
            None,
        )
        .unwrap();
        assert_eq!(p2.repo_id(), "Comfy-Org/z_image_turbo");
        assert_eq!(p2.revision, "v1.0");

        let p3 = parse_huggingface_repo_input(
            "https://hf.co/Comfy-Org/z_image_turbo/blob/main/split_files/vae/ae.safetensors",
            None,
        )
        .unwrap();
        assert_eq!(p3.repo_id(), "Comfy-Org/z_image_turbo");
        assert_eq!(p3.revision, "main");
        assert_eq!(
            p3.highlighted_file.as_deref(),
            Some("split_files/vae/ae.safetensors")
        );

        let p4 = parse_huggingface_repo_input(
            "https://huggingface.co/Comfy-Org/z_image_turbo/tree/main",
            Some("dev-branch"),
        )
        .unwrap();
        assert_eq!(p4.revision, "dev-branch");
    }

    #[test]
    fn repo_input_parser_rejects_traversal_ssrf_and_smuggling() {
        for bad in [
            "",
            "   ",
            "onlyowner",
            "../etc/passwd",
            "owner/..",
            "owner/repo..evil",
            "owner/repo?search=evil",
            "owner/repo#frag",
            "owner/repo%2f..",
            "http://huggingface.co/owner/repo",
            "https://user:pass@huggingface.co/owner/repo",
            "https://evil.com/owner/repo",
            "https://huggingface.co.evil.com/owner/repo",
            "https://127.0.0.1/owner/repo",
            "https://huggingface.co/owner/repo?download=true",
            "https://huggingface.co/owner/repo/../../secret",
            "https://huggingface.co/datasets/owner/repo",
            "https://huggingface.co/spaces/owner/repo",
            "https://huggingface.co/owner/repo/discussions",
        ] {
            assert!(
                parse_huggingface_repo_input(bad, None).is_err(),
                "expected rejection for: {bad}"
            );
        }

        for bad_rev in ["../main", "a//b", "a?b=c", "%2e%2e", "/main", "main/"] {
            assert!(
                parse_huggingface_repo_input("owner/repo", Some(bad_rev)).is_err(),
                "expected revision rejection for: {bad_rev}"
            );
        }
    }

    #[test]
    fn sort_whitelist_enforces_exact_values() {
        assert_eq!(whitelist_hf_sort("").unwrap(), "downloads");
        assert_eq!(whitelist_hf_sort("downloads").unwrap(), "downloads");
        assert_eq!(whitelist_hf_sort("likes").unwrap(), "likes");
        assert_eq!(whitelist_hf_sort("lastModified").unwrap(), "lastModified");
        assert_eq!(whitelist_hf_sort("trendingScore").unwrap(), "trendingScore");
        assert!(whitelist_hf_sort("downloads&limit=999").is_err());
        assert!(whitelist_hf_sort("random").is_err());
    }

    #[test]
    fn gated_normalization_handles_bools_strings_and_null() {
        assert!(!normalize_hf_gated(None));
        assert!(!normalize_hf_gated(Some(&json!(null))));
        assert!(!normalize_hf_gated(Some(&json!(false))));
        assert!(!normalize_hf_gated(Some(&json!("false"))));
        assert!(!normalize_hf_gated(Some(&json!(""))));
        assert!(normalize_hf_gated(Some(&json!(true))));
        assert!(normalize_hf_gated(Some(&json!("auto"))));
        assert!(normalize_hf_gated(Some(&json!("manual"))));
    }

    #[test]
    fn model_extensions_and_category_inference_match_comfyui_layout() {
        assert!(is_hf_model_filename("split_files/vae/ae.safetensors"));
        assert!(is_hf_model_filename("flux-Q8_0.GGUF"));
        assert!(is_hf_model_filename("model.sft"));
        assert!(is_hf_model_filename("model.onnx"));
        assert!(!is_hf_model_filename("README.md"));
        assert!(!is_hf_model_filename("config.json"));

        assert_eq!(
            infer_hf_model_category("split_files/diffusion_models/z_image_turbo_bf16.safetensors"),
            "diffusion_models"
        );
        assert_eq!(
            infer_hf_model_category("split_files/text_encoders/qwen_3_4b.safetensors"),
            "text_encoders"
        );
        assert_eq!(
            infer_hf_model_category("split_files/vae/ae.safetensors"),
            "vae"
        );
        assert_eq!(
            infer_hf_model_category("split_files/loras/my_style_lora.safetensors"),
            "loras"
        );
        assert_eq!(
            infer_hf_model_category("controlnet/canny_v1.safetensors"),
            "controlnet"
        );
        assert_eq!(
            infer_hf_model_category("OmniSR_X4_DIV2K.safetensors"),
            "upscale_models"
        );
        assert_eq!(
            infer_hf_model_category("model_patches/flux_redux.safetensors"),
            "model_patches"
        );
        assert_eq!(
            infer_hf_model_category("sd3.5_large-Q8_0.gguf"),
            "diffusion_models"
        );
        assert_eq!(
            infer_hf_model_category("sd_xl_base_1.0.safetensors"),
            "checkpoints"
        );
    }

    #[test]
    fn masked_lfs_hashes_are_detected_and_never_treated_as_sha256() {
        let masked = json!({
            "path": "flux1-dev.safetensors",
            "lfs": { "oid": "*".repeat(64) }
        });
        assert_eq!(extract_valid_lfs_sha256(&masked), (None, true));

        let real = json!({
            "path": "ae.safetensors",
            "lfs": { "oid": "2407613050b809ffdff18a4ac99af83ea6b95443ecebdf80e064a79c825574a6" }
        });
        assert_eq!(
            extract_valid_lfs_sha256(&real),
            (
                Some("2407613050b809ffdff18a4ac99af83ea6b95443ecebdf80e064a79c825574a6".into()),
                false
            )
        );
    }

    #[test]
    fn generic_diffusers_filenames_get_collision_safe_suggestions() {
        assert_eq!(
            suggest_install_filename("FLUX.1-dev", "ae.safetensors"),
            "ae.safetensors"
        );
        assert_eq!(
            suggest_install_filename("FLUX.1-dev", "text_encoder/model.safetensors"),
            "FLUX.1-dev_text_encoder_model.safetensors"
        );
        assert_eq!(
            suggest_install_filename(
                "stable-diffusion-3.5-large",
                "vae/diffusion_pytorch_model.safetensors"
            ),
            "stable-diffusion-3.5-large_vae_diffusion_pytorch_model.safetensors"
        );
    }
}
