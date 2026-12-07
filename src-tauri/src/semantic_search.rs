//! Local CLIP semantic gallery search (text & image similarity) + 2D visual map.
//!
//! Uses `Xenova/clip-vit-base-patch32` quantized ONNX vision + text models with
//! a pure-Rust GPT-2/CLIP byte-level BPE tokenizer, 2-component PCA projection,
//! deterministic spherical k-means clustering, and TF-IDF cluster labeling.
//! Embeddings live in `{gallery_dir}/index.sqlite` (`image_embeddings`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ort::session::Session;
use ort::value::TensorElementType;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::gallery_index::{self, StoredSemanticCluster, StoredSemanticEmbedding};
use crate::state::AppState;

pub const CLIP_MODEL_ID: &str = "clip-vit-b32";
pub const CLIP_DIM: usize = 512;
pub const CLIP_IMAGE_SIZE: u32 = 224;
pub const CLIP_CONTEXT_LEN: usize = 77;

const CLIP_BOS_TOKEN: &str = "<|startoftext|>";
const CLIP_EOS_TOKEN: &str = "<|endoftext|>";
const DEFAULT_BOS_ID: i64 = 49406;
const DEFAULT_EOS_ID: i64 = 49407;

const CLIP_MEAN: [f32; 3] = [0.48145466, 0.4578275, 0.40821073];
const CLIP_STD: [f32; 3] = [0.26862954, 0.261_302_6, 0.275_777_1];

const CLUSTER_COLORS: &[&str] = &[
    "#6366f1", // indigo
    "#f59e0b", // amber
    "#10b981", // emerald
    "#ec4899", // pink
    "#06b6d4", // cyan
    "#f97316", // orange
    "#8b5cf6", // violet
    "#84cc16", // lime
    "#ef4444", // red
    "#14b8a6", // teal
    "#eab308", // yellow
    "#3b82f6", // blue
];

pub struct ModelFileSpec {
    pub filename: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
}

pub const CLIP_BUNDLE_FILES: &[ModelFileSpec] = &[
    ModelFileSpec {
        filename: "vision_model_quantized.onnx",
        url: "https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/main/onnx/vision_model_quantized.onnx",
        size_bytes: 89_117_001,
        sha256: "583fd1110a514667812fee7d684952aaf82a99b959760c8d7dca7e0ab9839299",
    },
    ModelFileSpec {
        filename: "text_model_quantized.onnx",
        url: "https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/main/onnx/text_model_quantized.onnx",
        size_bytes: 64_504_507,
        sha256: "73baab855d406190da9faa498cfedf65f15cf309f4cc7385b7b032e6d08e5c3a",
    },
    ModelFileSpec {
        filename: "vocab.json",
        url: "https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/main/vocab.json",
        size_bytes: 862_328,
        sha256: "5047b556ce86ccaf6aa22b3ffccfc52d391ea4accdab9c2f2407da5b742d4363",
    },
    ModelFileSpec {
        filename: "merges.txt",
        url: "https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/main/merges.txt",
        size_bytes: 524_619,
        sha256: "9fd691f7c8039210e0fced15865466c65820d09b63988b0174bfe25de299051a",
    },
];

pub const CLIP_TOTAL_BYTES: u64 = 89_117_001 + 64_504_507 + 862_328 + 524_619;

// ---------------------------------------------------------------------------
// Public DTOs (IPC / SSE payloads)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticStatus {
    pub model_installed: bool,
    pub ort_ready: bool,
    pub indexing: bool,
    pub indexed_count: usize,
    pub total_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticDownloadProgress {
    pub file: String,
    pub downloaded: u64,
    pub total: u64,
    pub percent: f32,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticIndexProgress {
    pub done: usize,
    pub total: usize,
    pub indexing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticMatch {
    /// Gallery filename (relative to the caller's gallery dir), matching `OutputImage.gallery_filename`.
    pub path: String,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticMapPoint {
    /// Gallery filename (relative to the caller's gallery dir), matching `OutputImage.gallery_filename`.
    pub path: String,
    pub x: f32,
    pub y: f32,
    pub cluster_id: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticCluster {
    pub id: i32,
    pub label: String,
    pub count: usize,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticImageMap {
    pub points: Vec<SemanticMapPoint>,
    pub clusters: Vec<SemanticCluster>,
}

// ---------------------------------------------------------------------------
// Model paths & download verification
// ---------------------------------------------------------------------------

pub fn model_dir() -> Option<PathBuf> {
    crate::config::app_data_dir().map(|d| d.join("semantic_models").join(CLIP_MODEL_ID))
}

pub fn is_model_installed_at(dir: &Path) -> bool {
    CLIP_BUNDLE_FILES.iter().all(|spec| {
        let p = dir.join(spec.filename);
        std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() > 0)
    })
}

pub fn is_model_installed() -> bool {
    model_dir().is_some_and(|d| is_model_installed_at(&d))
}

pub fn is_ort_ready() -> bool {
    crate::interrogator::is_ort_library_present_at(&crate::interrogator::default_ort_root_dir())
}

async fn download_and_verify_file<F>(
    client: &reqwest::Client,
    spec: &ModelFileSpec,
    dest: &Path,
    mut on_chunk: F,
) -> Result<(), AppError>
where
    F: FnMut(u64, u64),
{
    if dest.exists() {
        let dest_clone = dest.to_path_buf();
        let valid =
            tokio::task::spawn_blocking(move || crate::comfyui::client::sha256_file(&dest_clone))
                .await
                .map_err(|e| AppError::Other(format!("Hash task failed: {e}")))?
                .is_ok_and(|got| got == spec.sha256);
        if valid {
            on_chunk(spec.size_bytes, spec.size_bytes);
            return Ok(());
        }
        let _ = std::fs::remove_file(dest);
    }

    let part = crate::comfyui::client::partial_download_path(dest);
    let (downloaded, expected_len) =
        crate::interrogator::stream_download_with_progress(client, spec.url, dest, |dl, tot, _| {
            let effective_total = if tot > 0 { tot } else { spec.size_bytes };
            on_chunk(dl, effective_total);
        })
        .await?;

    let verify_result = async {
        crate::comfyui::client::check_download_length(spec.filename, downloaded, expected_len)?;
        let part_clone = part.clone();
        let computed =
            tokio::task::spawn_blocking(move || crate::comfyui::client::sha256_file(&part_clone))
                .await
                .map_err(|e| AppError::Other(format!("Hash task failed: {e}")))??;
        if computed != spec.sha256 {
            return Err(AppError::Other(format!(
                "Checksum mismatch for '{}': expected {}, got {}",
                spec.filename, spec.sha256, computed
            )));
        }
        std::fs::rename(&part, dest)?;
        Ok(())
    }
    .await;

    if verify_result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    verify_result
}

// ---------------------------------------------------------------------------
// Pure-Rust CLIP BPE Tokenizer
// ---------------------------------------------------------------------------

fn build_byte_to_unicode() -> [char; 256] {
    let mut table = ['\0'; 256];
    let mut mapped = [false; 256];
    for b in (33u16..=126).chain(161..=172).chain(174..=255) {
        let idx = b as usize;
        table[idx] = char::from_u32(b as u32).unwrap();
        mapped[idx] = true;
    }
    let mut n = 0u32;
    for (idx, flag) in mapped.iter().enumerate() {
        if !flag {
            table[idx] = char::from_u32(256 + n).unwrap();
            n += 1;
        }
    }
    table
}

pub struct ClipTokenizer {
    vocab: HashMap<String, i64>,
    bpe_ranks: HashMap<(String, String), usize>,
    byte_encoder: [char; 256],
    pattern: Regex,
    bos_id: i64,
    eos_id: i64,
}

impl ClipTokenizer {
    pub fn from_files(vocab_path: &Path, merges_path: &Path) -> Result<Self, AppError> {
        let vocab_json = std::fs::read_to_string(vocab_path)
            .map_err(|e| AppError::Other(format!("Failed to read CLIP vocab.json: {e}")))?;
        let merges_txt = std::fs::read_to_string(merges_path)
            .map_err(|e| AppError::Other(format!("Failed to read CLIP merges.txt: {e}")))?;
        Self::from_strs(&vocab_json, &merges_txt)
    }

    pub fn from_strs(vocab_json: &str, merges_txt: &str) -> Result<Self, AppError> {
        let vocab: HashMap<String, i64> = serde_json::from_str(vocab_json)
            .map_err(|e| AppError::Other(format!("Failed to parse CLIP vocab.json: {e}")))?;

        let mut bpe_ranks = HashMap::new();
        let mut rank = 0usize;
        for line in merges_txt.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((a, b)) = trimmed.split_once(' ') {
                bpe_ranks.insert((a.to_string(), b.to_string()), rank);
                rank += 1;
            }
        }

        let pattern = Regex::new(
            r"<\|startoftext\|>|<\|endoftext\|>|'s|'t|'re|'ve|'m|'ll|'d|[\p{L}]+|[\p{N}]|[^\s\p{L}\p{N}]+",
        )
        .map_err(|e| AppError::Other(format!("CLIP regex compile failed: {e}")))?;

        let bos_id = vocab.get(CLIP_BOS_TOKEN).copied().unwrap_or(DEFAULT_BOS_ID);
        let eos_id = vocab.get(CLIP_EOS_TOKEN).copied().unwrap_or(DEFAULT_EOS_ID);

        Ok(Self {
            vocab,
            bpe_ranks,
            byte_encoder: build_byte_to_unicode(),
            pattern,
            bos_id,
            eos_id,
        })
    }

    fn bpe(&self, token: &str) -> Vec<String> {
        let mut word: Vec<String> = token
            .as_bytes()
            .iter()
            .map(|&b| self.byte_encoder[b as usize].to_string())
            .collect();
        if word.is_empty() {
            return word;
        }
        if let Some(last) = word.last_mut() {
            last.push_str("</w>");
        }

        while word.len() > 1 {
            let mut best_rank = usize::MAX;
            let mut best_pair: Option<(String, String)> = None;
            for pair in word.windows(2) {
                if let Some(&rank) = self.bpe_ranks.get(&(pair[0].clone(), pair[1].clone())) {
                    if rank < best_rank {
                        best_rank = rank;
                        best_pair = Some((pair[0].clone(), pair[1].clone()));
                    }
                }
            }
            let Some((first, second)) = best_pair else {
                break;
            };

            let mut next = Vec::with_capacity(word.len());
            let mut i = 0;
            while i < word.len() {
                if i + 1 < word.len() && word[i] == first && word[i + 1] == second {
                    let mut merged = String::with_capacity(first.len() + second.len());
                    merged.push_str(&first);
                    merged.push_str(&second);
                    next.push(merged);
                    i += 2;
                } else {
                    next.push(word[i].clone());
                    i += 1;
                }
            }
            word = next;
        }
        word
    }

    /// Tokenize text into fixed-length `[77]` `input_ids` and `attention_mask`.
    pub fn encode(&self, text: &str) -> (Vec<i64>, Vec<i64>) {
        // CLIP collapses whitespace runs and lowercases before regex splitting.
        let cleaned = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();

        let max_content = CLIP_CONTEXT_LEN.saturating_sub(2);
        let mut content_ids = Vec::with_capacity(max_content);

        for m in self.pattern.find_iter(&cleaned) {
            let piece = m.as_str();
            if piece == CLIP_BOS_TOKEN || piece == CLIP_EOS_TOKEN {
                continue;
            }
            for bpe_tok in self.bpe(piece) {
                if let Some(&id) = self.vocab.get(&bpe_tok) {
                    content_ids.push(id);
                    if content_ids.len() >= max_content {
                        break;
                    }
                }
            }
            if content_ids.len() >= max_content {
                break;
            }
        }

        let mut input_ids = vec![self.eos_id; CLIP_CONTEXT_LEN];
        let mut attention_mask = vec![0i64; CLIP_CONTEXT_LEN];

        input_ids[0] = self.bos_id;
        attention_mask[0] = 1;

        for (i, &id) in content_ids.iter().enumerate() {
            input_ids[i + 1] = id;
            attention_mask[i + 1] = 1;
        }

        let eos_pos = 1 + content_ids.len();
        input_ids[eos_pos] = self.eos_id;
        attention_mask[eos_pos] = 1;

        (input_ids, attention_mask)
    }
}

// ---------------------------------------------------------------------------
// CLIP Image Preprocessor
// ---------------------------------------------------------------------------

fn clip_resize_dims(width: u32, height: u32, shortest_edge: u32) -> (u32, u32) {
    let w = width.max(1);
    let h = height.max(1);
    if w <= h {
        let new_h = ((shortest_edge as f64 * h as f64) / w as f64)
            .round()
            .max(shortest_edge as f64) as u32;
        (shortest_edge, new_h)
    } else {
        let new_w = ((shortest_edge as f64 * w as f64) / h as f64)
            .round()
            .max(shortest_edge as f64) as u32;
        (new_w, shortest_edge)
    }
}

/// Resize (shortest edge -> 224, CatmullRom bicubic), center-crop 224x224,
/// and normalize into NCHW `[1, 3, 224, 224]` f32 using OpenAI CLIP constants.
pub fn preprocess_clip_image(img: &image::DynamicImage) -> Vec<f32> {
    let rgb = if img.color().has_alpha() {
        let rgba = img.to_rgba8();
        let mut out = image::RgbImage::new(rgba.width(), rgba.height());
        for (dst, src) in out.pixels_mut().zip(rgba.pixels()) {
            let a = src[3] as f32 / 255.0;
            for c in 0..3 {
                dst[c] = (src[c] as f32 * a + 255.0 * (1.0 - a)).round() as u8;
            }
        }
        out
    } else {
        img.to_rgb8()
    };

    let (rw, rh) = clip_resize_dims(rgb.width(), rgb.height(), CLIP_IMAGE_SIZE);
    let resized = image::imageops::resize(&rgb, rw, rh, image::imageops::FilterType::CatmullRom);
    let left = (rw.saturating_sub(CLIP_IMAGE_SIZE)) / 2;
    let top = (rh.saturating_sub(CLIP_IMAGE_SIZE)) / 2;

    let plane = (CLIP_IMAGE_SIZE * CLIP_IMAGE_SIZE) as usize;
    let mut data = vec![0.0f32; plane * 3];
    for y in 0..CLIP_IMAGE_SIZE {
        for x in 0..CLIP_IMAGE_SIZE {
            let px = resized.get_pixel(left + x, top + y);
            let idx = (y * CLIP_IMAGE_SIZE + x) as usize;
            for c in 0..3 {
                data[c * plane + idx] = (px[c] as f32 / 255.0 - CLIP_MEAN[c]) / CLIP_STD[c];
            }
        }
    }
    data
}

pub fn decode_image_bytes(bytes: &[u8]) -> Result<image::DynamicImage, AppError> {
    crate::commands::api::decode_gallery_image(bytes).map_err(AppError::Other)
}

// ---------------------------------------------------------------------------
// L2 normalization, cosine similarity, PCA, k-means, TF-IDF cluster naming
// ---------------------------------------------------------------------------

pub fn l2_normalize(vec: &mut [f32]) {
    let norm_sq: f64 = vec.iter().map(|&x| (x as f64) * (x as f64)).sum();
    let norm = norm_sq.sqrt();
    if norm > 1e-12 {
        let inv = (1.0 / norm) as f32;
        for v in vec.iter_mut() {
            *v *= inv;
        }
    }
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = x as f64;
        let yf = y as f64;
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    let denom = (na * nb).sqrt();
    if denom <= 1e-12 {
        0.0
    } else {
        (dot / denom).clamp(-1.0, 1.0) as f32
    }
}

fn dot_f64(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(&x, &y)| x * y).sum()
}

fn normalize_f64(v: &mut [f64]) -> bool {
    let norm = dot_f64(v, v).sqrt();
    if norm <= 1e-12 {
        return false;
    }
    for x in v.iter_mut() {
        *x /= norm;
    }
    true
}

fn scale_axis_to_unit_range(vals: &[f64]) -> Vec<f32> {
    if vals.is_empty() {
        return Vec::new();
    }
    let min = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let max = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = max - min;
    if span <= 1e-9 {
        return vec![0.0; vals.len()];
    }
    vals.iter()
        .map(|&v| (2.0 * (v - min) / span - 1.0).clamp(-1.0, 1.0) as f32)
        .collect()
}

/// Deterministic 2-component PCA via power iteration on centered `N x D` embeddings.
/// Returns `(x, y)` coordinates normalized to `[-1.0, 1.0]`.
pub fn pca_2d(vectors: &[Vec<f32>]) -> Vec<(f32, f32)> {
    let n = vectors.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![(0.0, 0.0)];
    }
    let dim = vectors[0].len();
    if dim == 0 || vectors.iter().any(|v| v.len() != dim) {
        return vec![(0.0, 0.0); n];
    }

    let mut mean = vec![0.0f64; dim];
    for v in vectors {
        for (m, &val) in mean.iter_mut().zip(v.iter()) {
            *m += val as f64;
        }
    }
    for m in &mut mean {
        *m /= n as f64;
    }

    let centered: Vec<Vec<f64>> = vectors
        .iter()
        .map(|v| {
            v.iter()
                .zip(mean.iter())
                .map(|(&val, &m)| val as f64 - m)
                .collect()
        })
        .collect();

    // Deterministic seed vector for component 1 (first non-trivial pattern).
    let mut v1: Vec<f64> = (0..dim).map(|j| ((j % 7) as f64 - 3.0) + 0.37).collect();
    normalize_f64(&mut v1);

    let mut proj = vec![0.0f64; n];
    for _ in 0..40 {
        for (i, row) in centered.iter().enumerate() {
            proj[i] = dot_f64(row, &v1);
        }
        let mut next = vec![0.0f64; dim];
        for (i, row) in centered.iter().enumerate() {
            let p = proj[i];
            if p != 0.0 {
                for (dst, &val) in next.iter_mut().zip(row.iter()) {
                    *dst += p * val;
                }
            }
        }
        if !normalize_f64(&mut next) {
            break;
        }
        let align = dot_f64(&v1, &next).abs();
        v1 = next;
        if 1.0 - align < 1e-7 {
            break;
        }
    }

    let coords_x_raw: Vec<f64> = centered.iter().map(|row| dot_f64(row, &v1)).collect();

    // Component 2: orthogonalize against v1 at every step.
    let mut v2: Vec<f64> = (0..dim)
        .map(|j| if j % 2 == 0 { 1.0 } else { -0.73 } + (j % 5) as f64 * 0.19)
        .collect();
    let d12 = dot_f64(&v2, &v1);
    for (x, &u) in v2.iter_mut().zip(v1.iter()) {
        *x -= d12 * u;
    }
    if !normalize_f64(&mut v2) {
        v2 = vec![0.0; dim];
        if dim > 1 {
            v2[1] = 1.0;
        }
    }

    for _ in 0..40 {
        for (i, row) in centered.iter().enumerate() {
            proj[i] = dot_f64(row, &v2);
        }
        let mut next = vec![0.0f64; dim];
        for (i, row) in centered.iter().enumerate() {
            let p = proj[i];
            if p != 0.0 {
                for (dst, &val) in next.iter_mut().zip(row.iter()) {
                    *dst += p * val;
                }
            }
        }
        let overlap = dot_f64(&next, &v1);
        for (x, &u) in next.iter_mut().zip(v1.iter()) {
            *x -= overlap * u;
        }
        if !normalize_f64(&mut next) {
            break;
        }
        let align = dot_f64(&v2, &next).abs();
        v2 = next;
        if 1.0 - align < 1e-7 {
            break;
        }
    }

    let coords_y_raw: Vec<f64> = centered.iter().map(|row| dot_f64(row, &v2)).collect();

    let xs = scale_axis_to_unit_range(&coords_x_raw);
    let ys = scale_axis_to_unit_range(&coords_y_raw);
    xs.into_iter().zip(ys).collect()
}

pub fn recommended_cluster_count(n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    if n < 3 {
        return n;
    }
    ((n as f64 / 8.0).sqrt().round() as usize)
        .clamp(3, 12)
        .min(n)
}

/// Deterministic spherical k-means over L2-normalized embedding vectors.
/// Returns `(cluster_count, per_item_cluster_id)` with IDs sorted `0..k` by cluster size descending.
pub fn kmeans_clusters(vectors: &[Vec<f32>]) -> (usize, Vec<i32>) {
    let n = vectors.len();
    if n == 0 {
        return (0, Vec::new());
    }
    let dim = vectors[0].len();
    let k = recommended_cluster_count(n);
    if k <= 1 || dim == 0 {
        return (1, vec![0; n]);
    }

    // Deterministic farthest-point seeding for spread-out initial centroids.
    let mut centroids: Vec<Vec<f32>> = Vec::with_capacity(k);
    centroids.push(vectors[0].clone());
    l2_normalize(&mut centroids[0]);

    let mut max_sim = vec![-1.0f32; n];
    for _ in 1..k {
        let last = centroids.last().unwrap();
        let mut best_idx = 0usize;
        let mut lowest_sim = f32::INFINITY;
        for (i, v) in vectors.iter().enumerate() {
            let sim = cosine_similarity(v, last);
            if sim > max_sim[i] {
                max_sim[i] = sim;
            }
            if max_sim[i] < lowest_sim {
                lowest_sim = max_sim[i];
                best_idx = i;
            }
        }
        let mut c = vectors[best_idx].clone();
        l2_normalize(&mut c);
        centroids.push(c);
    }

    let mut labels = vec![0usize; n];
    for _ in 0..25 {
        let mut changed = false;
        for (i, v) in vectors.iter().enumerate() {
            let mut best_c = 0usize;
            let mut best_sim = f32::NEG_INFINITY;
            for (c_idx, centroid) in centroids.iter().enumerate() {
                let sim = cosine_similarity(v, centroid);
                if sim > best_sim {
                    best_sim = sim;
                    best_c = c_idx;
                }
            }
            if labels[i] != best_c {
                labels[i] = best_c;
                changed = true;
            }
        }

        let mut sums = vec![vec![0.0f64; dim]; k];
        let mut counts = vec![0usize; k];
        for (i, v) in vectors.iter().enumerate() {
            let c = labels[i];
            counts[c] += 1;
            for (dst, &val) in sums[c].iter_mut().zip(v.iter()) {
                *dst += val as f64;
            }
        }

        for c_idx in 0..k {
            if counts[c_idx] == 0 {
                continue;
            }
            let mut next: Vec<f32> = sums[c_idx]
                .iter()
                .map(|&s| (s / counts[c_idx] as f64) as f32)
                .collect();
            l2_normalize(&mut next);
            centroids[c_idx] = next;
        }

        if !changed {
            break;
        }
    }

    // Compact non-empty clusters to 0..actual_k ordered by cluster size descending.
    let mut count_by_id: HashMap<usize, usize> = HashMap::new();
    for &cid in &labels {
        *count_by_id.entry(cid).or_default() += 1;
    }
    let mut ordered_ids: Vec<(usize, usize)> = count_by_id.into_iter().collect();
    ordered_ids.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let remap: HashMap<usize, i32> = ordered_ids
        .iter()
        .enumerate()
        .map(|(new_id, (old_id, _))| (*old_id, new_id as i32))
        .collect();

    let final_labels = labels.into_iter().map(|cid| remap[&cid]).collect();
    (ordered_ids.len(), final_labels)
}

const BOILERPLATE_TOKENS: &[&str] = &[
    "masterpiece",
    "best quality",
    "high quality",
    "amazing quality",
    "very aesthetic",
    "absurdres",
    "highres",
    "newest",
    "recent",
    "general",
    "sensitive",
    "safe",
    "explicit",
    "nsfw",
    "score 9",
    "score 8 up",
    "score 7 up",
    "a",
    "an",
    "the",
    "and",
    "with",
    "for",
    "from",
    "into",
    "that",
    "this",
];

fn clean_prompt_chunk(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '"'));
    // Strip trailing weight like `:1.2` or `:-0.5`.
    let without_weight = if let Some((head, tail)) = trimmed.rsplit_once(':') {
        if !head.is_empty() && tail.trim().parse::<f32>().is_ok() {
            head.trim()
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    without_weight
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn extract_metadata_tokens(prompt: Option<&str>, checkpoint: Option<&str>) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut seen = HashSet::new();
    let boilerplate: HashSet<&str> = BOILERPLATE_TOKENS.iter().copied().collect();

    if let Some(p) = prompt {
        for raw_chunk in p.split(',') {
            let trimmed = raw_chunk.trim();
            if trimmed.is_empty() || trimmed.starts_with('<') {
                continue;
            }
            let clean = clean_prompt_chunk(trimmed);
            if clean.len() < 2 || boilerplate.contains(clean.as_str()) {
                continue;
            }
            let word_count = clean.split_whitespace().count();
            if word_count <= 3 {
                if seen.insert(clean.clone()) {
                    tokens.push(clean);
                }
            } else {
                // Natural language clause: extract meaningful words rather than the whole sentence.
                for w in clean
                    .split(|c: char| !c.is_alphanumeric() && c != '-')
                    .filter(|w| w.len() >= 3 && !boilerplate.contains(*w))
                {
                    let owned = w.to_string();
                    if seen.insert(owned.clone()) {
                        tokens.push(owned);
                    }
                }
            }
        }
    }

    if tokens.is_empty() {
        if let Some(ckpt) = checkpoint {
            let stem = Path::new(ckpt)
                .file_stem()
                .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if stem.len() >= 2 && seen.insert(stem.clone()) {
                tokens.push(stem);
            }
        }
    }

    tokens
}

fn title_case_phrase(s: &str) -> String {
    s.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => {
                    let mut out = first.to_uppercase().to_string();
                    out.push_str(chars.as_str());
                    out
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Build cluster labels and palette colors via TF-IDF over cluster images' prompt & checkpoint tokens.
pub(crate) fn label_clusters(
    items: &[StoredSemanticEmbedding],
    cluster_ids: &[i32],
    k: usize,
) -> Vec<StoredSemanticCluster> {
    let mut cluster_counts = vec![0usize; k];
    let mut doc_tokens: Vec<Vec<String>> = Vec::with_capacity(items.len());
    let mut global_df: HashMap<String, usize> = HashMap::new();
    let mut docs_with_tokens = 0usize;

    for (item, &cid) in items.iter().zip(cluster_ids.iter()) {
        if cid >= 0 && (cid as usize) < k {
            cluster_counts[cid as usize] += 1;
        }
        let toks = extract_metadata_tokens(item.prompt.as_deref(), item.checkpoint.as_deref());
        if !toks.is_empty() {
            docs_with_tokens += 1;
            for tok in &toks {
                *global_df.entry(tok.clone()).or_default() += 1;
            }
        }
        doc_tokens.push(toks);
    }

    let mut cluster_tf: Vec<HashMap<String, usize>> = vec![HashMap::new(); k];
    for (toks, &cid) in doc_tokens.iter().zip(cluster_ids.iter()) {
        if cid < 0 || (cid as usize) >= k {
            continue;
        }
        let map = &mut cluster_tf[cid as usize];
        for tok in toks {
            *map.entry(tok.clone()).or_default() += 1;
        }
    }

    let mut out = Vec::with_capacity(k);
    for cid in 0..k {
        let count = cluster_counts[cid];
        let min_freq = if count <= 2 { 1 } else { 2 };
        let tf_map = &cluster_tf[cid];

        let mut scored: Vec<(String, f64, usize)> = tf_map
            .iter()
            .filter(|(_, &freq)| freq >= min_freq)
            .map(|(tok, &freq)| {
                let tf = freq as f64 / count.max(1) as f64;
                let df = global_df.get(tok).copied().unwrap_or(1) as f64;
                let idf = ((docs_with_tokens as f64 + 1.0) / (df + 1.0)).ln() + 1.0;
                (tok.clone(), tf * idf, freq)
            })
            .collect();

        scored.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.0.cmp(&b.0))
        });

        let mut chosen: Vec<String> = Vec::new();
        for (tok, _, _) in scored {
            if chosen
                .iter()
                .any(|c| c == &tok || c.contains(&tok) || tok.contains(c))
            {
                continue;
            }
            chosen.push(tok);
            if chosen.len() >= 2 {
                break;
            }
        }

        let label = if chosen.is_empty() {
            format!("Cluster {}", cid + 1)
        } else {
            chosen
                .iter()
                .map(|t| title_case_phrase(t))
                .collect::<Vec<_>>()
                .join(" · ")
        };

        out.push(StoredSemanticCluster {
            id: cid as i32,
            label,
            color: CLUSTER_COLORS[cid % CLUSTER_COLORS.len()].to_string(),
            count,
        });
    }

    out
}

// ---------------------------------------------------------------------------
// ONNX Inference Engine
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct SemanticEngine {
    vision: Option<Session>,
    text: Option<Session>,
    tokenizer: Option<ClipTokenizer>,
    loaded_dir: Option<PathBuf>,
}

impl SemanticEngine {
    pub fn unload(&mut self) {
        self.vision = None;
        self.text = None;
        self.tokenizer = None;
        self.loaded_dir = None;
    }

    fn ensure_loaded(&mut self, dir: &Path) -> Result<(), AppError> {
        if self.loaded_dir.as_deref() == Some(dir)
            && self.vision.is_some()
            && self.text.is_some()
            && self.tokenizer.is_some()
        {
            return Ok(());
        }
        if !is_model_installed_at(dir) {
            return Err(AppError::Other(
                "CLIP semantic search model is not installed yet.".into(),
            ));
        }
        if !is_ort_ready() {
            return Err(AppError::Other(
                "ONNX Runtime library is not installed yet.".into(),
            ));
        }

        let env = crate::interrogator::shared_ort_env_default()?;
        let thread_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);

        let tokenizer =
            ClipTokenizer::from_files(&dir.join("vocab.json"), &dir.join("merges.txt"))?;

        let vision = Session::builder(&env)
            .map_err(|e| AppError::Other(format!("Failed to create CLIP vision builder: {e}")))?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level1)
            .map_err(|e| AppError::Other(format!("Failed to configure CLIP vision session: {e}")))?
            .with_intra_threads(thread_count)
            .map_err(|e| AppError::Other(format!("Failed to set CLIP vision threads: {e}")))?
            .commit_from_file(dir.join("vision_model_quantized.onnx"))
            .map_err(|e| AppError::Other(format!("Failed to load CLIP vision ONNX: {e}")))?;

        let text = Session::builder(&env)
            .map_err(|e| AppError::Other(format!("Failed to create CLIP text builder: {e}")))?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level1)
            .map_err(|e| AppError::Other(format!("Failed to configure CLIP text session: {e}")))?
            .with_intra_threads(thread_count)
            .map_err(|e| AppError::Other(format!("Failed to set CLIP text threads: {e}")))?
            .commit_from_file(dir.join("text_model_quantized.onnx"))
            .map_err(|e| AppError::Other(format!("Failed to load CLIP text ONNX: {e}")))?;

        self.tokenizer = Some(tokenizer);
        self.vision = Some(vision);
        self.text = Some(text);
        self.loaded_dir = Some(dir.to_path_buf());
        Ok(())
    }

    pub fn embed_image(
        &mut self,
        dir: &Path,
        img: &image::DynamicImage,
    ) -> Result<Vec<f32>, AppError> {
        self.ensure_loaded(dir)?;
        let session = self
            .vision
            .as_mut()
            .ok_or_else(|| AppError::Other("CLIP vision session unavailable".into()))?;

        let input_name = session
            .inputs()
            .iter()
            .find(|i| i.name() == "pixel_values")
            .or_else(|| session.inputs().first())
            .map(|i| i.name().to_string())
            .ok_or_else(|| AppError::Other("CLIP vision model has no inputs".into()))?;

        let out_name = session
            .outputs()
            .iter()
            .find(|o| o.name() == "image_embeds")
            .or_else(|| {
                session
                    .outputs()
                    .iter()
                    .find(|o| o.name() == "pooler_output")
            })
            .or_else(|| session.outputs().first())
            .map(|o| o.name().to_string())
            .ok_or_else(|| AppError::Other("CLIP vision model has no outputs".into()))?;

        let pixels = preprocess_clip_image(img);
        let shape = vec![1_i64, 3, CLIP_IMAGE_SIZE as i64, CLIP_IMAGE_SIZE as i64];
        let tensor = ort::value::Tensor::from_array((shape, pixels))
            .map_err(|e| AppError::Other(format!("CLIP vision tensor error: {e}")))?;

        let outputs = session
            .run(ort::inputs![input_name.as_str() => tensor])
            .map_err(|e| AppError::Other(format!("CLIP vision inference failed: {e}")))?;

        let (out_shape, slice) = outputs
            .get(&out_name)
            .ok_or_else(|| AppError::Other(format!("CLIP vision output '{}' missing", out_name)))?
            .try_extract_tensor::<f32>()
            .map_err(|e| AppError::Other(format!("Failed to extract CLIP image embedding: {e}")))?;

        let mut vec = extract_embedding_slice(out_shape, slice)?;
        l2_normalize(&mut vec);
        Ok(vec)
    }

    pub fn embed_text(&mut self, dir: &Path, query: &str) -> Result<Vec<f32>, AppError> {
        self.ensure_loaded(dir)?;
        let (input_ids, attention_mask) = self
            .tokenizer
            .as_ref()
            .ok_or_else(|| AppError::Other("CLIP tokenizer unavailable".into()))?
            .encode(query);

        let session = self
            .text
            .as_mut()
            .ok_or_else(|| AppError::Other("CLIP text session unavailable".into()))?;

        let input_meta: Vec<(String, Option<TensorElementType>)> = session
            .inputs()
            .iter()
            .map(|o| {
                let ty = match o.dtype() {
                    ort::value::ValueType::Tensor { ty, .. } => Some(*ty),
                    _ => None,
                };
                (o.name().to_string(), ty)
            })
            .collect();

        let out_name = session
            .outputs()
            .iter()
            .find(|o| o.name() == "text_embeds")
            .or_else(|| {
                session
                    .outputs()
                    .iter()
                    .find(|o| o.name() == "pooler_output")
            })
            .or_else(|| session.outputs().first())
            .map(|o| o.name().to_string())
            .ok_or_else(|| AppError::Other("CLIP text model has no outputs".into()))?;

        let mut bound: Vec<(String, ort::session::SessionInputValue<'_>)> =
            Vec::with_capacity(input_meta.len());
        let shape = vec![1_i64, CLIP_CONTEXT_LEN as i64];

        for (name, ty) in &input_meta {
            let source: Vec<i64> = if name == "attention_mask" {
                attention_mask.clone()
            } else if name == "position_ids" {
                (0..CLIP_CONTEXT_LEN as i64).collect()
            } else {
                input_ids.clone()
            };
            let val: ort::session::SessionInputValue<'_> = if *ty == Some(TensorElementType::Int32)
            {
                let data: Vec<i32> = source.into_iter().map(|v| v as i32).collect();
                ort::value::Tensor::from_array((shape.clone(), data))
                    .map_err(|e| AppError::Other(format!("CLIP text i32 tensor error: {e}")))?
                    .into()
            } else {
                ort::value::Tensor::from_array((shape.clone(), source))
                    .map_err(|e| AppError::Other(format!("CLIP text i64 tensor error: {e}")))?
                    .into()
            };
            bound.push((name.clone(), val));
        }

        let outputs = session
            .run(bound)
            .map_err(|e| AppError::Other(format!("CLIP text inference failed: {e}")))?;

        let (out_shape, slice) = outputs
            .get(&out_name)
            .ok_or_else(|| AppError::Other(format!("CLIP text output '{}' missing", out_name)))?
            .try_extract_tensor::<f32>()
            .map_err(|e| AppError::Other(format!("Failed to extract CLIP text embedding: {e}")))?;

        let mut vec = extract_embedding_slice(out_shape, slice)?;
        l2_normalize(&mut vec);
        Ok(vec)
    }
}

fn extract_embedding_slice(shape: &[i64], slice: &[f32]) -> Result<Vec<f32>, AppError> {
    if slice.is_empty() {
        return Err(AppError::Other("CLIP output tensor was empty".into()));
    }
    if shape.len() == 2 && shape[1] > 0 {
        let dim = shape[1] as usize;
        if slice.len() >= dim {
            return Ok(slice[..dim].to_vec());
        }
    }
    if shape.len() == 1 && slice.len() >= CLIP_DIM {
        return Ok(slice[..CLIP_DIM].to_vec());
    }
    if slice.len() >= CLIP_DIM {
        return Ok(slice[..CLIP_DIM].to_vec());
    }
    Ok(slice.to_vec())
}

// ---------------------------------------------------------------------------
// Service coordinating model download, background indexing, search, and map
// ---------------------------------------------------------------------------

struct ActiveIndexJob {
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
}

#[derive(Default)]
pub struct SemanticService {
    engine: Mutex<SemanticEngine>,
    download_lock: tokio::sync::Mutex<()>,
    jobs: Mutex<HashMap<PathBuf, ActiveIndexJob>>,
}

impl SemanticService {
    pub fn status_for_dir(&self, dir: &Path) -> SemanticStatus {
        let model_installed = is_model_installed();
        let ort_ready = is_ort_ready();
        let active = self.jobs.lock().ok().and_then(|jobs| {
            jobs.get(dir).map(|j| {
                (
                    j.done.load(Ordering::Relaxed),
                    j.total.load(Ordering::Relaxed),
                )
            })
        });
        let (indexed_count, total_count) = if let Some((done, total)) = active {
            (done, total)
        } else {
            gallery_index::semantic_counts(dir, CLIP_MODEL_ID)
        };
        SemanticStatus {
            model_installed,
            ort_ready,
            indexing: active.is_some(),
            indexed_count,
            total_count,
        }
    }

    pub async fn download_model<F>(
        &self,
        client: &reqwest::Client,
        mut on_progress: F,
    ) -> Result<(), AppError>
    where
        F: FnMut(SemanticDownloadProgress) + Send,
    {
        let _guard = self.download_lock.lock().await;
        let dest_dir = model_dir()
            .ok_or_else(|| AppError::Other("Cannot resolve app data directory".into()))?;
        std::fs::create_dir_all(&dest_dir)?;

        let ort_root = crate::interrogator::default_ort_root_dir();
        if !crate::interrogator::is_ort_library_present_at(&ort_root) {
            crate::interrogator::ensure_ort_library_with_progress(
                client,
                &ort_root,
                |downloaded, total, _done| {
                    let pct = if total > 0 {
                        (downloaded as f32 / total as f32 * 5.0).clamp(0.0, 5.0)
                    } else {
                        0.0
                    };
                    on_progress(SemanticDownloadProgress {
                        file: "ONNX Runtime".to_string(),
                        downloaded,
                        total,
                        percent: pct,
                        done: false,
                    });
                },
            )
            .await?;
        }

        let mut completed_bytes: u64 = 0;
        for spec in CLIP_BUNDLE_FILES {
            let dest = dest_dir.join(spec.filename);
            let base = completed_bytes;
            download_and_verify_file(client, spec, &dest, |dl, _file_tot| {
                let overall_dl = (base + dl).min(CLIP_TOTAL_BYTES);
                let pct = (overall_dl as f32 / CLIP_TOTAL_BYTES as f32 * 100.0).clamp(0.0, 100.0);
                on_progress(SemanticDownloadProgress {
                    file: spec.filename.to_string(),
                    downloaded: overall_dl,
                    total: CLIP_TOTAL_BYTES,
                    percent: pct,
                    done: false,
                });
            })
            .await?;
            completed_bytes += spec.size_bytes;
        }

        on_progress(SemanticDownloadProgress {
            file: CLIP_BUNDLE_FILES.last().unwrap().filename.to_string(),
            downloaded: CLIP_TOTAL_BYTES,
            total: CLIP_TOTAL_BYTES,
            percent: 100.0,
            done: true,
        });
        Ok(())
    }

    pub fn cancel_index_for_dir(&self, dir: &Path) {
        if let Ok(jobs) = self.jobs.lock() {
            if let Some(job) = jobs.get(dir) {
                job.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn start_index_for_dir<F>(
        self: &Arc<Self>,
        dir: PathBuf,
        mut emit_progress: F,
    ) -> Result<(), AppError>
    where
        F: FnMut(SemanticIndexProgress) + Send + 'static,
    {
        if !is_model_installed() {
            return Err(AppError::Other(
                "CLIP semantic search model is not installed. Download it first.".into(),
            ));
        }
        if !is_ort_ready() {
            return Err(AppError::Other(
                "ONNX Runtime library is not installed yet.".into(),
            ));
        }

        {
            let jobs = self
                .jobs
                .lock()
                .map_err(|_| AppError::Other("Semantic index lock poisoned".into()))?;
            if jobs.contains_key(&dir) {
                return Ok(());
            }
        }

        let model_root = model_dir()
            .ok_or_else(|| AppError::Other("Cannot resolve app data directory".into()))?;

        let unindexed = gallery_index::unindexed_still_files(&dir, CLIP_MODEL_ID);
        let (already_indexed, total) = gallery_index::semantic_counts(&dir, CLIP_MODEL_ID);

        let cancel = Arc::new(AtomicBool::new(false));
        let done_counter = Arc::new(AtomicUsize::new(already_indexed));
        let total_counter = Arc::new(AtomicUsize::new(total));

        {
            let mut jobs = self
                .jobs
                .lock()
                .map_err(|_| AppError::Other("Semantic index lock poisoned".into()))?;
            jobs.insert(
                dir.clone(),
                ActiveIndexJob {
                    cancel: Arc::clone(&cancel),
                    done: Arc::clone(&done_counter),
                    total: Arc::clone(&total_counter),
                },
            );
        }

        let service = Arc::clone(self);
        tokio::spawn(async move {
            emit_progress(SemanticIndexProgress {
                done: already_indexed,
                total,
                indexing: true,
            });

            let mut newly_indexed = 0usize;
            for file_path in unindexed {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }

                let svc = Arc::clone(&service);
                let model_root_clone = model_root.clone();
                let path_clone = file_path.clone();
                let res = tokio::task::spawn_blocking(move || -> Result<(), AppError> {
                    let bytes = std::fs::read(&path_clone)?;
                    let file_size = bytes.len() as u64;
                    let fmt = crate::metadata::detect_format(&bytes);
                    let meta = crate::metadata::read_image_metadata(&bytes).ok().flatten();
                    let img = decode_image_bytes(&bytes)?;
                    let vec = {
                        let mut engine = svc
                            .engine
                            .lock()
                            .map_err(|_| AppError::Other("CLIP engine lock poisoned".into()))?;
                        engine.embed_image(&model_root_clone, &img)?
                    };
                    gallery_index::ensure_image_row_if_missing(
                        &path_clone,
                        file_size,
                        fmt,
                        meta.as_ref(),
                    );
                    gallery_index::upsert_embedding(&path_clone, CLIP_MODEL_ID, &vec);
                    Ok(())
                })
                .await;

                match res {
                    Ok(Ok(())) => {
                        newly_indexed += 1;
                    }
                    Ok(Err(e)) => {
                        log::warn!("semantic_search: skipped {}: {}", file_path.display(), e);
                    }
                    Err(e) => {
                        log::warn!(
                            "semantic_search: task panic for {}: {}",
                            file_path.display(),
                            e
                        );
                    }
                }

                let current = done_counter.fetch_add(1, Ordering::Relaxed) + 1;
                emit_progress(SemanticIndexProgress {
                    done: current.min(total),
                    total,
                    indexing: true,
                });
                tokio::task::yield_now().await;
            }

            // Recompute 2D PCA map & clusters if new images were added or map is missing.
            let dir_for_map = dir.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let stored = gallery_index::load_dir_embeddings(&dir_for_map, CLIP_MODEL_ID);
                let needs_map = newly_indexed > 0
                    || stored
                        .iter()
                        .any(|s| s.map_x.is_none() || s.map_y.is_none() || s.cluster_id.is_none());
                if needs_map && !stored.is_empty() {
                    recompute_and_persist_map(&dir_for_map, &stored);
                }
            })
            .await;

            if let Ok(mut jobs) = service.jobs.lock() {
                jobs.remove(&dir);
            }

            let final_done = done_counter.load(Ordering::Relaxed).min(total);
            emit_progress(SemanticIndexProgress {
                done: final_done,
                total,
                indexing: false,
            });
        });

        Ok(())
    }

    pub async fn search_text(
        &self,
        dir: &Path,
        query: &str,
        limit: Option<u32>,
    ) -> Result<Vec<SemanticMatch>, AppError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let model_root = model_dir()
            .ok_or_else(|| AppError::Other("Cannot resolve app data directory".into()))?;
        let query_owned = trimmed.to_string();
        let dir_owned = dir.to_path_buf();
        let limit = limit.unwrap_or(200).clamp(1, 5000) as usize;

        let query_vec = {
            let mut engine = self
                .engine
                .lock()
                .map_err(|_| AppError::Other("CLIP engine lock poisoned".into()))?;
            engine.embed_text(&model_root, &query_owned)?
        };

        let items = tokio::task::spawn_blocking(move || {
            gallery_index::load_dir_embeddings(&dir_owned, CLIP_MODEL_ID)
        })
        .await
        .map_err(|e| AppError::Other(format!("Search task failed: {e}")))?;

        Ok(rank_embeddings(&query_vec, &items, limit))
    }

    pub async fn search_image(
        &self,
        dir: &Path,
        resolved_gallery_path: Option<PathBuf>,
        image_bytes: Option<Vec<u8>>,
        limit: Option<u32>,
    ) -> Result<Vec<SemanticMatch>, AppError> {
        let model_root = model_dir()
            .ok_or_else(|| AppError::Other("Cannot resolve app data directory".into()))?;
        let dir_owned = dir.to_path_buf();
        let limit = limit.unwrap_or(200).clamp(1, 5000) as usize;

        let cached_vec = if let Some(ref p) = resolved_gallery_path {
            let p_clone = p.clone();
            tokio::task::spawn_blocking(move || {
                gallery_index::embedding_for_path(&p_clone, CLIP_MODEL_ID)
            })
            .await
            .map_err(|e| AppError::Other(format!("Embedding lookup task failed: {e}")))?
        } else {
            None
        };

        let query_vec = if let Some(vec) = cached_vec {
            vec
        } else {
            let bytes = match (resolved_gallery_path, image_bytes) {
                (Some(p), None) => tokio::fs::read(&p).await?,
                (None, Some(b)) => b,
                _ => {
                    return Err(AppError::Other(
                        "Provide exactly one image source for similarity search.".into(),
                    ))
                }
            };
            let img = tokio::task::spawn_blocking(move || decode_image_bytes(&bytes))
                .await
                .map_err(|e| AppError::Other(format!("Image decode task failed: {e}")))??;
            let mut engine = self
                .engine
                .lock()
                .map_err(|_| AppError::Other("CLIP engine lock poisoned".into()))?;
            engine.embed_image(&model_root, &img)?
        };

        let items = tokio::task::spawn_blocking(move || {
            gallery_index::load_dir_embeddings(&dir_owned, CLIP_MODEL_ID)
        })
        .await
        .map_err(|e| AppError::Other(format!("Search task failed: {e}")))?;

        Ok(rank_embeddings(&query_vec, &items, limit))
    }

    pub async fn image_map(&self, dir: &Path) -> Result<SemanticImageMap, AppError> {
        let dir_owned = dir.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let stored = gallery_index::load_dir_embeddings(&dir_owned, CLIP_MODEL_ID);
            if stored.is_empty() {
                return SemanticImageMap {
                    points: Vec::new(),
                    clusters: Vec::new(),
                };
            }
            let clusters_stored = gallery_index::load_semantic_clusters(&dir_owned);
            let needs_recompute = clusters_stored.is_empty()
                || stored
                    .iter()
                    .any(|s| s.map_x.is_none() || s.map_y.is_none() || s.cluster_id.is_none());

            if needs_recompute {
                recompute_and_persist_map(&dir_owned, &stored)
            } else {
                let mut counts_by_cluster: HashMap<i32, usize> = HashMap::new();
                let points: Vec<SemanticMapPoint> = stored
                    .iter()
                    .map(|s| {
                        let cid = s.cluster_id.unwrap_or(0);
                        *counts_by_cluster.entry(cid).or_default() += 1;
                        SemanticMapPoint {
                            path: s.filename.clone(),
                            x: s.map_x.unwrap_or(0.0),
                            y: s.map_y.unwrap_or(0.0),
                            cluster_id: cid,
                        }
                    })
                    .collect();
                let clusters: Vec<SemanticCluster> = clusters_stored
                    .into_iter()
                    .filter_map(|c| {
                        let live_count = counts_by_cluster.get(&c.id).copied().unwrap_or(0);
                        (live_count > 0).then_some(SemanticCluster {
                            id: c.id,
                            label: c.label,
                            count: live_count,
                            color: c.color,
                        })
                    })
                    .collect();
                SemanticImageMap { points, clusters }
            }
        })
        .await
        .map_err(|e| AppError::Other(format!("Image map task failed: {e}")))
    }
}

pub(crate) fn rank_embeddings(
    query_vec: &[f32],
    items: &[StoredSemanticEmbedding],
    limit: usize,
) -> Vec<SemanticMatch> {
    let mut matches: Vec<SemanticMatch> = items
        .iter()
        .map(|item| SemanticMatch {
            path: item.filename.clone(),
            score: cosine_similarity(query_vec, &item.vec),
        })
        .collect();
    matches.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.path.cmp(&b.path))
    });
    matches.truncate(limit);
    matches
}

fn recompute_and_persist_map(dir: &Path, stored: &[StoredSemanticEmbedding]) -> SemanticImageMap {
    let vectors: Vec<Vec<f32>> = stored.iter().map(|s| s.vec.clone()).collect();
    let coords = pca_2d(&vectors);
    let (k, cids) = kmeans_clusters(&vectors);
    let cluster_rows = label_clusters(stored, &cids, k);

    let assignments: Vec<(PathBuf, f32, f32, i32)> = stored
        .iter()
        .zip(coords.iter())
        .zip(cids.iter())
        .map(|((item, &(x, y)), &cid)| (item.path.clone(), x, y, cid))
        .collect();

    gallery_index::save_map_projection(dir, &assignments, &cluster_rows);

    let points = stored
        .iter()
        .zip(coords)
        .zip(cids)
        .map(|((item, (x, y)), cluster_id)| SemanticMapPoint {
            path: item.filename.clone(),
            x,
            y,
            cluster_id,
        })
        .collect();

    let clusters = cluster_rows
        .into_iter()
        .map(|c| SemanticCluster {
            id: c.id,
            label: c.label,
            count: c.count,
            color: c.color,
        })
        .collect();

    SemanticImageMap { points, clusters }
}

/// Resolve an optional base64 payload (stripping optional `data:...;base64,` URI prefix).
pub fn decode_base64_image(raw: &str) -> Result<Vec<u8>, AppError> {
    use base64::Engine;
    let payload = raw
        .trim()
        .split_once(";base64,")
        .map(|(_, b64)| b64)
        .unwrap_or_else(|| raw.trim());
    base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|e| AppError::Other(format!("Invalid base64 image data: {e}")))
}

/// Resolve a `gallery_path` query argument (filename, linked token on desktop, or canonical path in `dir`).
pub fn resolve_query_gallery_path(
    dir: &Path,
    gallery_path: &str,
    allow_linked_or_abs: bool,
) -> Result<PathBuf, AppError> {
    let trimmed = gallery_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::Other("Empty gallery path".into()));
    }
    if crate::commands::api::is_single_safe_filename(trimmed) {
        #[cfg(feature = "desktop")]
        if allow_linked_or_abs && crate::linked_folders::is_token(trimmed) {
            return crate::linked_folders::resolve(trimmed)
                .ok_or_else(|| AppError::Other("Linked image not found".into()));
        }
        let candidate = dir.join(trimmed);
        if candidate.is_file() {
            return Ok(candidate);
        }
        #[cfg(feature = "desktop")]
        if allow_linked_or_abs {
            if let Ok(resolved) = crate::commands::api::resolve_desktop_gallery_path(dir, trimmed) {
                return Ok(resolved);
            }
        }
        return Err(AppError::Other(format!(
            "Gallery image not found: {}",
            trimmed
        )));
    }
    if allow_linked_or_abs {
        let p = Path::new(trimmed);
        if p.is_absolute() && p.is_file() {
            if let (Ok(canon_dir), Ok(canon_p)) = (dir.canonicalize(), p.canonicalize()) {
                if canon_p.starts_with(&canon_dir) {
                    return Ok(canon_p);
                }
            }
        }
    }
    Err(AppError::Other("Invalid gallery image path".into()))
}

pub fn broadcast_sse_event(
    state: &AppState,
    event: &str,
    mut payload: serde_json::Value,
    target_user: Option<Option<&str>>,
) {
    if let Some(user_opt) = target_user {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "_target_user".to_string(),
                match user_opt {
                    Some(u) => serde_json::Value::String(u.to_string()),
                    None => serde_json::Value::Null,
                },
            );
        }
    }
    let _ = state.event_tx.send(crate::state::BroadcastEvent {
        event: event.to_string(),
        payload,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_bpe_tokenizer_handles_lowercase_whitespace_punctuation_and_padding() {
        let vocab = serde_json::json!({
            "a</w>": 320,
            "c": 66,
            "a": 64,
            "t</w>": 339,
            "cat</w>": 2368,
            "1": 16,
            "1</w>": 272,
            "2": 17,
            "2</w>": 273,
            "!</w>": 256,
            "<|startoftext|>": 49406,
            "<|endoftext|>": 49407
        })
        .to_string();
        let merges = "#version: 0.2\nc a\nca t</w>\n";
        let tok = ClipTokenizer::from_strs(&vocab, merges).unwrap();

        let (ids, mask) = tok.encode("  A   CAT  12! ");
        assert_eq!(ids.len(), CLIP_CONTEXT_LEN);
        assert_eq!(mask.len(), CLIP_CONTEXT_LEN);

        // Expect: [BOS, "a", "cat", "1", "2", "!", EOS, PAD...]
        assert_eq!(ids[0], 49406);
        assert_eq!(ids[1], 320);
        assert_eq!(ids[2], 2368);
        assert_eq!(ids[3], 272);
        assert_eq!(ids[4], 273);
        assert_eq!(ids[5], 256);
        assert_eq!(ids[6], 49407);
        assert!(ids[7..].iter().all(|&id| id == 49407));
        assert_eq!(&mask[..7], &[1, 1, 1, 1, 1, 1, 1]);
        assert!(mask[7..].iter().all(|&m| m == 0));
    }

    #[test]
    fn clip_bpe_tokenizer_truncates_to_77_tokens_preserving_eos() {
        let vocab = serde_json::json!({
            "a</w>": 320,
            "<|startoftext|>": 49406,
            "<|endoftext|>": 49407
        })
        .to_string();
        let tok = ClipTokenizer::from_strs(&vocab, "#version: 0.2\n").unwrap();
        let long = vec!["a"; 120].join(" ");
        let (ids, mask) = tok.encode(&long);
        assert_eq!(ids.len(), 77);
        assert_eq!(ids[0], 49406);
        assert!(ids[1..76].iter().all(|&id| id == 320));
        assert_eq!(ids[76], 49407);
        assert!(mask.iter().all(|&m| m == 1));
    }

    #[test]
    fn clip_image_preprocessor_produces_normalized_nchw_and_center_crops() {
        // 448x224 image: left/right quarters black, middle half white.
        // Center crop should keep only the white center.
        let mut rgb = image::RgbImage::from_pixel(448, 224, image::Rgb([0, 0, 0]));
        for y in 0..224 {
            for x in 112..336 {
                rgb.put_pixel(x, y, image::Rgb([255, 255, 255]));
            }
        }
        let tensor = preprocess_clip_image(&image::DynamicImage::ImageRgb8(rgb));
        let plane = (CLIP_IMAGE_SIZE * CLIP_IMAGE_SIZE) as usize;
        assert_eq!(tensor.len(), plane * 3);

        let expected_white_r = (1.0 - CLIP_MEAN[0]) / CLIP_STD[0];
        let expected_white_g = (1.0 - CLIP_MEAN[1]) / CLIP_STD[1];
        let expected_white_b = (1.0 - CLIP_MEAN[2]) / CLIP_STD[2];

        let center_idx = (112 * CLIP_IMAGE_SIZE + 112) as usize;
        assert!((tensor[center_idx] - expected_white_r).abs() < 1e-3);
        assert!((tensor[plane + center_idx] - expected_white_g).abs() < 1e-3);
        assert!((tensor[2 * plane + center_idx] - expected_white_b).abs() < 1e-3);

        // Even near left/right edge of 224x224 center crop, pixels are inside the white band.
        let edge_idx = (112 * CLIP_IMAGE_SIZE + 4) as usize;
        assert!((tensor[edge_idx] - expected_white_r).abs() < 1e-2);
    }

    #[test]
    fn cosine_ranking_and_l2_normalization_order_best_matches_first() {
        let mut q = vec![3.0f32, 4.0, 0.0];
        l2_normalize(&mut q);
        let norm: f32 = q.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-5);

        let item = |name: &str, mut v: Vec<f32>| {
            l2_normalize(&mut v);
            StoredSemanticEmbedding {
                path: PathBuf::from(name),
                filename: name.to_string(),
                vec: v,
                map_x: None,
                map_y: None,
                cluster_id: None,
                prompt: None,
                checkpoint: None,
            }
        };

        let items = vec![
            item("opposite.png", vec![-3.0, -4.0, 0.0]),
            item("ortho.png", vec![0.0, 0.0, 1.0]),
            item("exact.png", vec![6.0, 8.0, 0.0]),
            item("close.png", vec![3.0, 4.0, 1.0]),
        ];

        let ranked = rank_embeddings(&q, &items, 10);
        let names: Vec<&str> = ranked.iter().map(|m| m.path.as_str()).collect();
        assert_eq!(
            names,
            vec!["exact.png", "close.png", "ortho.png", "opposite.png"]
        );
        assert!((ranked[0].score - 1.0).abs() < 1e-5);
        assert!(ranked[1].score > ranked[2].score);
        assert!((ranked[3].score + 1.0).abs() < 1e-5);
    }

    #[test]
    fn pca_2d_is_deterministic_normalized_and_separates_clusters() {
        assert!(pca_2d(&[]).is_empty());
        assert_eq!(pca_2d(&[vec![1.0, 0.0]]), vec![(0.0, 0.0)]);

        let mut vecs = Vec::new();
        for i in 0..10 {
            let mut v = vec![0.0f32; 16];
            v[0] = 1.0 + (i as f32) * 0.01;
            v[1] = 0.5;
            l2_normalize(&mut v);
            vecs.push(v);
        }
        for i in 0..10 {
            let mut v = vec![0.0f32; 16];
            v[0] = -1.0 - (i as f32) * 0.01;
            v[1] = -0.5;
            l2_normalize(&mut v);
            vecs.push(v);
        }

        let coords_a = pca_2d(&vecs);
        let coords_b = pca_2d(&vecs);
        assert_eq!(coords_a, coords_b);
        assert_eq!(coords_a.len(), 20);
        for &(x, y) in &coords_a {
            assert!((-1.0001..=1.0001).contains(&x), "x out of range: {x}");
            assert!((-1.0001..=1.0001).contains(&y), "y out of range: {y}");
        }

        // Group 0 and Group 1 should separate cleanly along primary axis.
        let mean_x_0: f32 = coords_a[..10].iter().map(|(x, _)| *x).sum::<f32>() / 10.0;
        let mean_x_1: f32 = coords_a[10..].iter().map(|(x, _)| *x).sum::<f32>() / 10.0;
        assert!((mean_x_0 - mean_x_1).abs() > 1.5);
    }

    #[test]
    fn kmeans_separates_orthogonal_clusters_and_respects_k_bounds() {
        assert_eq!(recommended_cluster_count(0), 0);
        assert_eq!(recommended_cluster_count(1), 1);
        assert_eq!(recommended_cluster_count(2), 2);
        assert_eq!(recommended_cluster_count(16), 3);
        assert_eq!(recommended_cluster_count(72), 3);
        assert_eq!(recommended_cluster_count(200), 5);
        assert_eq!(recommended_cluster_count(10_000), 12);

        let mut vecs = Vec::new();
        for cluster in 0..3 {
            for j in 0..10 {
                let mut v = vec![0.0f32; 16];
                v[cluster * 2] = 1.0;
                v[cluster * 2 + 1] = 0.02 * (j as f32);
                l2_normalize(&mut v);
                vecs.push(v);
            }
        }
        let (k, cids) = kmeans_clusters(&vecs);
        assert_eq!(k, 4.min(recommended_cluster_count(30)).max(3)); // 30/8 = 3.75 -> sqrt ~1.93 -> clamped to 3
        assert_eq!(k, 3);
        assert_eq!(cids.len(), 30);
        assert!(cids[..10].iter().all(|&c| c == cids[0]));
        assert!(cids[10..20].iter().all(|&c| c == cids[10]));
        assert!(cids[20..].iter().all(|&c| c == cids[20]));
        assert_ne!(cids[0], cids[10]);
        assert_ne!(cids[0], cids[20]);
        assert_ne!(cids[10], cids[20]);
    }

    #[test]
    fn cluster_labeling_prefers_distinctive_prompt_tokens_and_falls_back() {
        let make = |name: &str, prompt: Option<&str>, ckpt: Option<&str>| StoredSemanticEmbedding {
            path: PathBuf::from(name),
            filename: name.to_string(),
            vec: vec![0.0; 4],
            map_x: Some(0.0),
            map_y: Some(0.0),
            cluster_id: None,
            prompt: prompt.map(str::to_string),
            checkpoint: ckpt.map(str::to_string),
        };
        let items = vec![
            make("1.png", Some("masterpiece, cyberpunk, neon_lights"), None),
            make(
                "2.png",
                Some("masterpiece, (cyberpunk:1.2), neon_lights"),
                None,
            ),
            make("3.png", Some("masterpiece, forest, waterfall"), None),
            make("4.png", Some("masterpiece, forest, sunlight"), None),
            make("5.png", None, None),
            make("6.png", None, None),
        ];
        let clusters = label_clusters(&items, &[0, 0, 1, 1, 2, 2], 3);
        assert_eq!(clusters.len(), 3);
        assert!(clusters[0].label.contains("Cyberpunk"));
        assert!(clusters[1].label.contains("Forest"));
        assert_eq!(clusters[2].label, "Cluster 3");
    }
}
