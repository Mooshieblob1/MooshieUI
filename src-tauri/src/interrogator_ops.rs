use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use serde::Deserialize;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::error::AppError;
use crate::interrogator::{
    find_model, merge_artist_tags, split_at_threshold, ArtistDetection, CategoryThresholds,
    InterrogationResult, TaggerFamily,
};
use crate::state::AppState;

const BOORU_USER_AGENT: &str = concat!("MooshieUI/", env!("CARGO_PKG_VERSION"));
const MAX_BATCH_ZIP_ENTRIES: usize = 5_000;
const MAX_BATCH_ZIP_TOTAL_BYTES: usize = 50 * 1024 * 1024;
const MAX_BOORU_PREVIEW_BYTES: usize = 2 * 1024 * 1024;
const MAX_BOORU_NAMES: usize = 25;

#[derive(Debug, Clone, Deserialize)]
pub struct BatchZipEntry {
    pub filename: String,
    pub content: String,
}

/// Sanitize an entry stem into a flat ASCII-safe `.txt` filename with no traversal.
fn sanitize_txt_stem(raw: &str) -> String {
    // Split on both `/` and `\` so Windows client paths stay safe on Linux servers.
    let tail = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stem = Path::new(tail)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('.').trim();
    if trimmed.is_empty() {
        "image".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Build an in-memory DEFLATE ZIP of `{stem}.txt` caption files and return base64.
pub fn build_batch_txt_zip(entries: Vec<BatchZipEntry>) -> Result<String, AppError> {
    if entries.is_empty() {
        return Err(AppError::InterrogatorError(
            "No batch entries provided to export.".into(),
        ));
    }
    if entries.len() > MAX_BATCH_ZIP_ENTRIES {
        return Err(AppError::InterrogatorError(format!(
            "Too many entries ({}); maximum is {}.",
            entries.len(),
            MAX_BATCH_ZIP_ENTRIES
        )));
    }
    let total_bytes: usize = entries.iter().map(|e| e.content.len()).sum();
    if total_bytes > MAX_BATCH_ZIP_TOTAL_BYTES {
        return Err(AppError::InterrogatorError(
            "Batch export text exceeds 50 MB limit.".into(),
        ));
    }

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buf);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut used_names: HashSet<String> = HashSet::new();

        for entry in entries {
            let stem = sanitize_txt_stem(&entry.filename);
            let mut candidate = format!("{stem}.txt");
            let mut n = 2usize;
            while !used_names.insert(candidate.to_ascii_lowercase()) {
                candidate = format!("{stem}_{n}.txt");
                n += 1;
            }
            zip.start_file(&candidate, options).map_err(|e| {
                AppError::InterrogatorError(format!("Failed to write ZIP entry: {}", e))
            })?;
            zip.write_all(entry.content.as_bytes()).map_err(|e| {
                AppError::InterrogatorError(format!("Failed to write ZIP payload: {}", e))
            })?;
        }

        zip.finish()
            .map_err(|e| AppError::InterrogatorError(format!("Failed to finalize ZIP: {}", e)))?;
    }

    Ok(base64::engine::general_purpose::STANDARD.encode(buf.into_inner()))
}

fn booru_host(safebooru: bool) -> &'static str {
    if safebooru {
        "https://safebooru.donmai.us"
    } else {
        "https://danbooru.donmai.us"
    }
}

/// Validate that a Booru image preview URL uses HTTPS and points at `donmai.us`.
pub fn validate_booru_image_url(raw: &str) -> Result<url::Url, AppError> {
    let parsed = url::Url::parse(raw)
        .map_err(|_| AppError::InterrogatorError("Invalid preview URL returned by Booru".into()))?;
    if parsed.scheme() != "https" {
        return Err(AppError::InterrogatorError(
            "Rejected non-HTTPS Booru preview URL".into(),
        ));
    }
    let host = parsed
        .host_str()
        .map(|h| h.to_ascii_lowercase())
        .unwrap_or_default();
    if host != "donmai.us" && !host.ends_with(".donmai.us") {
        return Err(AppError::InterrogatorError(
            "Rejected Booru preview URL outside donmai.us".into(),
        ));
    }
    Ok(parsed)
}

#[derive(Deserialize)]
struct BooruTagItem {
    name: String,
    post_count: Option<u64>,
}

/// Fetch Danbooru / Safebooru post counts for up to 25 artist tag names.
pub async fn fetch_booru_artist_counts(
    client: &reqwest::Client,
    names: &[String],
    safebooru: bool,
) -> Result<HashMap<String, u64>, AppError> {
    let cleaned: Vec<String> = names
        .iter()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty() && n.len() <= 128)
        .take(MAX_BOORU_NAMES)
        .collect();
    if cleaned.is_empty() {
        return Ok(HashMap::new());
    }

    let joined = cleaned.join(",");
    let encoded: String =
        percent_encoding::utf8_percent_encode(&joined, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    let url = format!(
        "{}/tags.json?search[name_comma]={}&limit={}",
        booru_host(safebooru),
        encoded,
        cleaned.len()
    );

    let resp = client
        .get(&url)
        .header(reqwest::header::USER_AGENT, BOORU_USER_AGENT)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| AppError::InterrogatorError(format!("Booru tag lookup failed: {}", e)))?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let suffix = crate::http_error::detail_suffix(status.as_u16(), &body);
        return Err(AppError::InterrogatorError(format!(
            "Booru returned {}{}",
            status, suffix
        )));
    }

    let items: Vec<BooruTagItem> = serde_json::from_str(&body)
        .map_err(|e| AppError::InterrogatorError(format!("Invalid Booru tags response: {}", e)))?;
    let mut map = HashMap::new();
    for item in items {
        if let Some(count) = item.post_count {
            map.insert(item.name, count);
        }
    }
    Ok(map)
}

#[derive(Deserialize)]
struct BooruPostItem {
    preview_file_url: Option<String>,
    large_file_url: Option<String>,
    file_url: Option<String>,
}

/// Fetch a single random safe artist sample preview and return it as a `data:` URI
/// so desktop CSP and CORS never block hover previews.
pub async fn fetch_booru_artist_preview(
    client: &reqwest::Client,
    artist: &str,
    safebooru: bool,
) -> Result<Option<String>, AppError> {
    let artist = artist.trim();
    if artist.is_empty() || artist.len() > 128 {
        return Ok(None);
    }

    let query = format!("{} -rating:e -rating:q", artist);
    let encoded: String =
        percent_encoding::utf8_percent_encode(&query, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    let url = format!(
        "{}/posts.json?tags={}&limit=1&random=true",
        booru_host(safebooru),
        encoded
    );

    let resp = client
        .get(&url)
        .header(reqwest::header::USER_AGENT, BOORU_USER_AGENT)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| AppError::InterrogatorError(format!("Booru preview lookup failed: {}", e)))?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let suffix = crate::http_error::detail_suffix(status.as_u16(), &body);
        return Err(AppError::InterrogatorError(format!(
            "Booru returned {}{}",
            status, suffix
        )));
    }

    let posts: Vec<BooruPostItem> = resp
        .json()
        .await
        .map_err(|e| AppError::InterrogatorError(format!("Invalid Booru posts response: {}", e)))?;
    let Some(post) = posts.into_iter().next() else {
        return Ok(None);
    };
    let Some(raw_img_url) = post
        .preview_file_url
        .or(post.large_file_url)
        .or(post.file_url)
    else {
        return Ok(None);
    };

    let validated = validate_booru_image_url(&raw_img_url)?;
    let img_resp = client
        .get(validated)
        .header(reqwest::header::USER_AGENT, BOORU_USER_AGENT)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|e| AppError::InterrogatorError(format!("Failed to download preview: {}", e)))?;
    if !img_resp.status().is_success() {
        return Ok(None);
    }
    if let Some(len) = img_resp.content_length() {
        if len > MAX_BOORU_PREVIEW_BYTES as u64 {
            return Ok(None);
        }
    }
    let mime = img_resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").trim().to_string())
        .filter(|m| m.starts_with("image/"))
        .unwrap_or_else(|| "image/jpeg".to_string());

    let bytes = img_resp
        .bytes()
        .await
        .map_err(|e| AppError::InterrogatorError(format!("Failed to read preview bytes: {}", e)))?;
    if bytes.is_empty() || bytes.len() > MAX_BOORU_PREVIEW_BYTES {
        return Ok(None);
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(Some(format!("data:{};base64,{}", mime, b64)))
}

/// Run interrogation on a `blocking` thread pool thread for either ONNX or Python
/// safetensors families, automatically unloading the sibling runtime when switching.
#[allow(clippy::too_many_arguments)]
pub fn run_hybrid_interrogation_blocking(
    state: &Arc<AppState>,
    venv_path: &str,
    model_id: &str,
    model_dir: PathBuf,
    image_bytes: &[u8],
    thresholds: CategoryThresholds,
    artist_threshold: Option<f32>,
    artist_top_k: usize,
) -> Result<InterrogationResult, AppError> {
    let family = find_model(model_id)
        .map(|m| m.family)
        .unwrap_or(TaggerFamily::WdV3Onnx);

    if let Some(py_family) = family.python_family_key() {
        let root_dir = {
            let mut guard = state.interrogator.blocking_write();
            guard.unload_session();
            guard.root_dir()
        };

        let artists = match artist_threshold {
            Some(threshold) => {
                let mut guard = state.interrogator.blocking_write();
                Some((
                    threshold,
                    guard.detect_artists_only(image_bytes, artist_top_k, 0.0)?,
                ))
            }
            None => None,
        };

        let mut result = {
            let mut py_guard = state
                .python_tagger
                .lock()
                .map_err(|_| AppError::InterrogatorError("Python worker lock poisoned".into()))?;
            py_guard.infer(
                venv_path,
                &root_dir,
                py_family,
                &model_dir,
                image_bytes,
                thresholds,
            )?
        };

        if let Some((threshold, guesses)) = artists {
            let (hits, below) = split_at_threshold(guesses, threshold);
            merge_artist_tags(&mut result.artist_tags, hits);
            result.artist_detection = Some(ArtistDetection {
                threshold,
                below_threshold: below,
            });
        }
        Ok(result)
    } else {
        if let Ok(mut py_guard) = state.python_tagger.lock() {
            py_guard.unload();
        }
        let mut guard = state.interrogator.blocking_write();
        guard.set_model(model_id, model_dir);
        guard.load_session()?;
        guard.interrogate_bytes_with_thresholds(
            image_bytes,
            thresholds,
            artist_threshold,
            artist_top_k,
        )
    }
}

/// Unload both cached ONNX sessions (tagger + Kaloscope) and the Python worker.
pub fn unload_all_blocking(state: &Arc<AppState>) {
    {
        let mut guard = state.interrogator.blocking_write();
        guard.unload_all();
    }
    if let Ok(mut py_guard) = state.python_tagger.lock() {
        py_guard.unload();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_txt_stem_strips_traversal_and_bad_chars() {
        assert_eq!(
            sanitize_txt_stem("../../evil/my image (1).png"),
            "my_image__1_"
        );
        assert_eq!(sanitize_txt_stem("C:\\temp\\test.jpg"), "test");
        assert_eq!(sanitize_txt_stem("..."), "image");
    }

    #[test]
    fn build_batch_txt_zip_creates_valid_zip_with_deduped_entries() {
        let entries = vec![
            BatchZipEntry {
                filename: "../dir/cat.png".into(),
                content: "cat, 1girl".into(),
            },
            BatchZipEntry {
                filename: "other/cat.webp".into(),
                content: "cat, 1boy".into(),
            },
        ];
        let b64 = build_batch_txt_zip(entries).unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&b64)
            .unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(archive.len(), 2);
        let mut names: Vec<String> = Vec::new();
        for i in 0..archive.len() {
            names.push(archive.by_index(i).unwrap().name().unwrap().into_owned());
        }
        assert!(names.contains(&"cat.txt".to_string()));
        assert!(names.contains(&"cat_2.txt".to_string()));
    }

    #[test]
    fn build_batch_txt_zip_rejects_empty() {
        assert!(build_batch_txt_zip(vec![]).is_err());
    }

    #[test]
    fn validate_booru_image_url_enforces_https_and_donmai_domain() {
        assert!(validate_booru_image_url("https://cdn.donmai.us/sample/abc.jpg").is_ok());
        assert!(validate_booru_image_url("https://safebooru.donmai.us/img.png").is_ok());
        assert!(validate_booru_image_url("https://donmai.us/img.png").is_ok());
        assert!(validate_booru_image_url("http://cdn.donmai.us/img.png").is_err());
        assert!(validate_booru_image_url("https://evil-donmai.us/img.png").is_err());
        assert!(validate_booru_image_url("https://169.254.169.254/latest").is_err());
        assert!(validate_booru_image_url("file:///etc/passwd").is_err());
    }
}
