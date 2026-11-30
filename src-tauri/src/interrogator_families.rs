use std::collections::HashMap;
use std::path::Path;

use image::imageops::FilterType;
use serde::Deserialize;

use crate::error::AppError;
use crate::interrogator::{CategoryThresholds, TagDef};

pub const CAT_GENERAL: u8 = 0;
pub const CAT_ARTIST: u8 = 1;
pub const CAT_COPYRIGHT: u8 = 3;
pub const CAT_CHARACTER: u8 = 4;
pub const CAT_META: u8 = 5;
pub const CAT_RATING: u8 = 9;
pub const CAT_SKIP: u8 = 255;

/// Parsed `preprocess.json["test"]` configuration for Animetimm dbv4 models.
#[derive(Debug, Clone)]
pub struct AnimetimmPreprocess {
    pub pad_size: (u32, u32),
    pub resize: ResizeTarget,
    pub crop_size: (u32, u32),
    pub mean: [f32; 3],
    pub std: [f32; 3],
}

#[derive(Debug, Clone, Copy)]
pub enum ResizeTarget {
    ShortSide(u32),
    Exact(u32, u32),
}

impl Default for AnimetimmPreprocess {
    fn default() -> Self {
        Self {
            pad_size: (512, 512),
            resize: ResizeTarget::ShortSide(448),
            crop_size: (448, 448),
            mean: [0.485, 0.456, 0.406],
            std: [0.229, 0.224, 0.225],
        }
    }
}

impl AnimetimmPreprocess {
    pub fn from_file(path: &Path) -> Result<Self, AppError> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            AppError::InterrogatorError(format!("Failed to read '{}': {}", path.display(), e))
        })?;
        Self::from_json_str(&text)
    }

    pub fn from_json_str(json_str: &str) -> Result<Self, AppError> {
        let root: serde_json::Value = serde_json::from_str(json_str)
            .map_err(|e| AppError::InterrogatorError(format!("Invalid preprocess.json: {}", e)))?;
        let stages = root.get("test").and_then(|v| v.as_array()).ok_or_else(|| {
            AppError::InterrogatorError("preprocess.json is missing 'test' stages array".into())
        })?;

        let mut cfg = Self::default();
        for stage in stages {
            let stype = stage.get("type").and_then(|v| v.as_str()).unwrap_or("");
            match stype {
                "pad_to_size" => {
                    if let Some((w, h)) = parse_size_pair(stage.get("size")) {
                        cfg.pad_size = (w, h);
                    }
                }
                "resize" => {
                    if let Some(s) = stage.get("size") {
                        if let Some(n) = s.as_u64() {
                            cfg.resize = ResizeTarget::ShortSide((n as u32).max(1));
                        } else if let Some((w, h)) = parse_size_pair(Some(s)) {
                            cfg.resize = ResizeTarget::Exact(w, h);
                        }
                    }
                }
                "center_crop" => {
                    if let Some((w, h)) = parse_size_pair(stage.get("size")) {
                        cfg.crop_size = (w, h);
                    }
                }
                "normalize" => {
                    if let Some(mean) = parse_triple(stage.get("mean")) {
                        cfg.mean = mean;
                    }
                    if let Some(std) = parse_triple(stage.get("std")) {
                        cfg.std = std;
                    }
                }
                _ => {}
            }
        }
        Ok(cfg)
    }
}

fn parse_size_pair(val: Option<&serde_json::Value>) -> Option<(u32, u32)> {
    let val = val?;
    if let Some(n) = val.as_u64() {
        let s = (n as u32).max(1);
        return Some((s, s));
    }
    let arr = val.as_array()?;
    if arr.len() >= 2 {
        let a = (arr[0].as_u64()? as u32).max(1);
        let b = (arr[1].as_u64()? as u32).max(1);
        return Some((a, b));
    }
    None
}

fn parse_triple(val: Option<&serde_json::Value>) -> Option<[f32; 3]> {
    let val = val?;
    if let Some(f) = val.as_f64() {
        let v = f as f32;
        return Some([v, v, v]);
    }
    let arr = val.as_array()?;
    if arr.len() >= 3 {
        return Some([
            arr[0].as_f64()? as f32,
            arr[1].as_f64()? as f32,
            arr[2].as_f64()? as f32,
        ]);
    }
    None
}

/// Composite an image with alpha onto a solid `bg` RGB color.
pub fn flatten_alpha(img: &image::DynamicImage, bg: [u8; 3]) -> image::RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    let mut out = image::RgbImage::new(rgba.width(), rgba.height());
    for (dst, src) in out.pixels_mut().zip(rgba.pixels()) {
        let a = src[3] as f32 / 255.0;
        let inv = 1.0 - a;
        for c in 0..3 {
            dst[c] = (src[c] as f32 * a + bg[c] as f32 * inv).round() as u8;
        }
    }
    out
}

/// Numerically stable sigmoid activation.
#[inline]
pub fn sigmoid(x: f32) -> f32 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

/// Convert an `RgbImage` into normalized planar RGB (`NCHW`, `[1, 3, H, W]`).
pub fn rgb_to_nchw(rgb: &image::RgbImage, mean: [f32; 3], std: [f32; 3]) -> Vec<f32> {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    let plane = w * h;
    let mut data = vec![0.0f32; plane * 3];
    for y in 0..h {
        for x in 0..w {
            let px = rgb.get_pixel(x as u32, y as u32);
            let idx = y * w + x;
            for c in 0..3 {
                data[c * plane + idx] = (px[c] as f32 / 255.0 - mean[c]) / std[c];
            }
        }
    }
    data
}

/// WD v3 preprocessing: white-pad square, CatmullRom resize to `input_size`, NHWC BGR `[0..255]`.
pub fn preprocess_wd_v3(img: &image::DynamicImage, input_size: u32) -> Vec<f32> {
    let img = if img.width() > input_size * 3 || img.height() > input_size * 3 {
        let pre_size = input_size * 2;
        img.resize(pre_size, pre_size, FilterType::Nearest)
    } else {
        img.clone()
    };
    let rgb = flatten_alpha(&img, [255, 255, 255]);
    let (w, h) = (rgb.width(), rgb.height());
    let max_dim = w.max(h);
    let mut padded = image::RgbImage::from_pixel(max_dim, max_dim, image::Rgb([255, 255, 255]));
    image::imageops::overlay(
        &mut padded,
        &rgb,
        ((max_dim - w) / 2) as i64,
        ((max_dim - h) / 2) as i64,
    );
    let resized = image::imageops::resize(&padded, input_size, input_size, FilterType::CatmullRom);
    let pixels = (input_size * input_size) as usize;
    let mut input_data = vec![0.0f32; pixels * 3];
    for y in 0..input_size {
        for x in 0..input_size {
            let pixel = resized.get_pixel(x, y);
            let idx = (y * input_size + x) as usize;
            input_data[idx * 3] = pixel[2] as f32;
            input_data[idx * 3 + 1] = pixel[1] as f32;
            input_data[idx * 3 + 2] = pixel[0] as f32;
        }
    }
    input_data
}

/// PixAI v0.9 ONNX preprocessing: flatten onto white, direct bilinear resize, NCHW `[-1, 1]`.
pub fn preprocess_pixai_v09(img: &image::DynamicImage, size: u32) -> Vec<f32> {
    let rgb = flatten_alpha(img, [255, 255, 255]);
    let resized = image::imageops::resize(&rgb, size, size, FilterType::Triangle);
    rgb_to_nchw(&resized, [0.5, 0.5, 0.5], [0.5, 0.5, 0.5])
}

/// PixAI v1.0 ONNX preprocessing: flatten onto white, aspect-fit bilinear resize,
/// center on black `[0, 0, 0]` `size x size`, normalize NCHW `[-1, 1]`.
pub fn preprocess_pixai_v10(img: &image::DynamicImage, size: u32) -> Vec<f32> {
    let rgb = flatten_alpha(img, [255, 255, 255]);
    let (w, h) = (rgb.width(), rgb.height());
    let canvas = if w != size || h != size {
        let scale = (size as f64 / h.max(1) as f64).min(size as f64 / w.max(1) as f64);
        let nw = ((w as f64 * scale) as u32).clamp(1, size);
        let nh = ((h as f64 * scale) as u32).clamp(1, size);
        let resized = image::imageops::resize(&rgb, nw, nh, FilterType::Triangle);
        let mut c = image::RgbImage::from_pixel(size, size, image::Rgb([0, 0, 0]));
        image::imageops::overlay(
            &mut c,
            &resized,
            ((size - nw) / 2) as i64,
            ((size - nh) / 2) as i64,
        );
        c
    } else {
        rgb
    };
    rgb_to_nchw(&canvas, [0.5, 0.5, 0.5], [0.5, 0.5, 0.5])
}

/// Animetimm ONNX preprocessing matching `preprocess.json["test"]`:
/// flatten alpha onto white -> `pad_to_size` -> `resize` -> `center_crop` -> normalize NCHW.
pub fn preprocess_animetimm(img: &image::DynamicImage, cfg: &AnimetimmPreprocess) -> Vec<f32> {
    let rgb = flatten_alpha(img, [255, 255, 255]);
    let (orig_w, orig_h) = (rgb.width(), rgb.height());

    // 1. pad_to_size on white with bilinear resize
    let (pw, ph) = cfg.pad_size;
    let ratio = (pw as f64 / orig_w.max(1) as f64).min(ph as f64 / orig_h.max(1) as f64);
    let pad_resized_w = ((orig_w as f64 * ratio).round() as u32).clamp(1, pw);
    let pad_resized_h = ((orig_h as f64 * ratio).round() as u32).clamp(1, ph);
    let fit = image::imageops::resize(&rgb, pad_resized_w, pad_resized_h, FilterType::Triangle);
    let mut padded = image::RgbImage::from_pixel(pw, ph, image::Rgb([255, 255, 255]));
    image::imageops::overlay(
        &mut padded,
        &fit,
        ((pw - pad_resized_w) / 2) as i64,
        ((ph - pad_resized_h) / 2) as i64,
    );

    // 2. resize (bicubic)
    let resized = match cfg.resize {
        ResizeTarget::Exact(rw, rh) => {
            if rw == pw && rh == ph {
                padded
            } else {
                image::imageops::resize(&padded, rw, rh, FilterType::CatmullRom)
            }
        }
        ResizeTarget::ShortSide(target) => {
            let (cw, ch) = (padded.width(), padded.height());
            let (rw, rh) = if cw <= ch {
                (
                    target,
                    ((target as f64 * ch as f64 / cw.max(1) as f64).round() as u32).max(target),
                )
            } else {
                (
                    ((target as f64 * cw as f64 / ch.max(1) as f64).round() as u32).max(target),
                    target,
                )
            };
            if rw == cw && rh == ch {
                padded
            } else {
                image::imageops::resize(&padded, rw, rh, FilterType::CatmullRom)
            }
        }
    };

    // 3. center_crop
    let (crop_w, crop_h) = cfg.crop_size;
    let cropped = if resized.width() == crop_w && resized.height() == crop_h {
        resized
    } else {
        let cw = crop_w.min(resized.width());
        let ch = crop_h.min(resized.height());
        let left = (resized.width() - cw) / 2;
        let top = (resized.height() - ch) / 2;
        image::imageops::crop_imm(&resized, left, top, cw, ch).to_image()
    };

    rgb_to_nchw(&cropped, cfg.mean, cfg.std)
}

/// Camie v2 ONNX preprocessing: flatten alpha, aspect-fit Lanczos resize to `size`,
/// center on `(124, 116, 104)` pad color, ImageNet normalize NCHW.
pub fn preprocess_camie_v2(img: &image::DynamicImage, size: u32) -> Vec<f32> {
    let rgb = flatten_alpha(img, [255, 255, 255]);
    let (w, h) = (rgb.width(), rgb.height());
    let aspect = w as f64 / h.max(1) as f64;
    let (nw, nh) = if aspect > 1.0 {
        (size, ((size as f64 / aspect) as u32).clamp(1, size))
    } else {
        (((size as f64 * aspect) as u32).clamp(1, size), size)
    };
    let resized = image::imageops::resize(&rgb, nw, nh, FilterType::Lanczos3);
    let mut canvas = image::RgbImage::from_pixel(size, size, image::Rgb([124, 116, 104]));
    image::imageops::overlay(
        &mut canvas,
        &resized,
        ((size - nw) / 2) as i64,
        ((size - nh) / 2) as i64,
    );
    rgb_to_nchw(&canvas, [0.485, 0.456, 0.406], [0.229, 0.224, 0.225])
}

/// OppaiOracle X1.1 ONNX preprocessing: flatten alpha onto grey `114`,
/// downscale-only Lanczos fit to `size`, center on `(114, 114, 114)` canvas,
/// normalize `[-1, 1]` NCHW + boolean `padding_mask` (`true` on padding pixels).
pub fn preprocess_oppaioracle(img: &image::DynamicImage, size: u32) -> (Vec<f32>, Vec<bool>) {
    let rgb = flatten_alpha(img, [114, 114, 114]);
    let (w, h) = (rgb.width(), rgb.height());
    let scale = 1.0_f64
        .min(size as f64 / w.max(1) as f64)
        .min(size as f64 / h.max(1) as f64);
    let nw = ((w as f64 * scale).round() as u32).clamp(1, size);
    let nh = ((h as f64 * scale).round() as u32).clamp(1, size);

    let fit = if nw != w || nh != h {
        image::imageops::resize(&rgb, nw, nh, FilterType::Lanczos3)
    } else {
        rgb
    };
    let left = (size - nw) / 2;
    let top = (size - nh) / 2;
    let mut canvas = image::RgbImage::from_pixel(size, size, image::Rgb([114, 114, 114]));
    image::imageops::overlay(&mut canvas, &fit, left as i64, top as i64);

    let pixels = rgb_to_nchw(&canvas, [0.5, 0.5, 0.5], [0.5, 0.5, 0.5]);
    let mut mask = vec![true; (size * size) as usize];
    for y in top..(top + nh) {
        let row_start = (y * size + left) as usize;
        for x in 0..nw as usize {
            mask[row_start + x] = false;
        }
    }
    (pixels, mask)
}

#[derive(Deserialize)]
struct PixaiTagsFile {
    num_classes: usize,
    categories: Vec<PixaiTagCategory>,
}

#[derive(Deserialize)]
struct PixaiTagCategory {
    name: String,
    offset: usize,
    count: usize,
    tags: Vec<String>,
}

/// Parse PixAI v1.0 `tags.json` into a dense vector indexed by model logit index.
pub fn parse_pixai_v1_tags_json(path: &Path) -> Result<Vec<TagDef>, AppError> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        AppError::InterrogatorError(format!("Failed to read '{}': {}", path.display(), e))
    })?;
    parse_pixai_v1_tags_json_str(&text)
}

pub fn parse_pixai_v1_tags_json_str(json_str: &str) -> Result<Vec<TagDef>, AppError> {
    let parsed: PixaiTagsFile = serde_json::from_str(json_str)
        .map_err(|e| AppError::InterrogatorError(format!("Invalid PixAI v1.0 tags.json: {}", e)))?;
    let mut tags = vec![
        TagDef {
            name: String::new(),
            category: CAT_SKIP,
        };
        parsed.num_classes
    ];
    for cat in parsed.categories {
        if cat.tags.len() != cat.count || cat.offset + cat.count > parsed.num_classes {
            return Err(AppError::InterrogatorError(format!(
                "Invalid PixAI v1.0 tags.json slice for category '{}' (offset={}, count={}, tags={})",
                cat.name,
                cat.offset,
                cat.count,
                cat.tags.len()
            )));
        }
        let code = match cat.name.as_str() {
            "general" => CAT_GENERAL,
            "style" | "artist" => CAT_ARTIST,
            "copyright" => CAT_COPYRIGHT,
            "character" => CAT_CHARACTER,
            "meta" => CAT_META,
            "rating" => CAT_RATING,
            _ => CAT_GENERAL,
        };
        for (i, name) in cat.tags.into_iter().enumerate() {
            tags[cat.offset + i] = TagDef {
                name,
                category: code,
            };
        }
    }
    Ok(tags)
}

#[derive(Deserialize)]
struct CamieMetadataFile {
    dataset_info: CamieDatasetInfo,
}

#[derive(Deserialize)]
struct CamieDatasetInfo {
    total_tags: usize,
    tag_mapping: CamieTagMapping,
}

#[derive(Deserialize)]
struct CamieTagMapping {
    idx_to_tag: HashMap<String, String>,
    tag_to_category: HashMap<String, String>,
}

/// Parse Camie v2 `camie-tagger-v2-metadata.json`. Artist tags are skipped because
/// upstream Camie v2 artist predictions are unreliable (matches localtagger).
pub fn parse_camie_v2_metadata(path: &Path) -> Result<Vec<TagDef>, AppError> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        AppError::InterrogatorError(format!("Failed to read '{}': {}", path.display(), e))
    })?;
    parse_camie_v2_metadata_str(&text)
}

pub fn parse_camie_v2_metadata_str(json_str: &str) -> Result<Vec<TagDef>, AppError> {
    let parsed: CamieMetadataFile = serde_json::from_str(json_str).map_err(|e| {
        AppError::InterrogatorError(format!("Invalid Camie v2 metadata JSON: {}", e))
    })?;
    let total = parsed.dataset_info.total_tags;
    let mut tags = vec![
        TagDef {
            name: String::new(),
            category: CAT_SKIP,
        };
        total
    ];
    for (idx_str, tag_name) in parsed.dataset_info.tag_mapping.idx_to_tag {
        let idx: usize = idx_str.parse().map_err(|_| {
            AppError::InterrogatorError(format!("Invalid Camie tag index '{}'", idx_str))
        })?;
        if idx >= total {
            continue;
        }
        let cat_name = parsed
            .dataset_info
            .tag_mapping
            .tag_to_category
            .get(&tag_name)
            .map(|s| s.as_str())
            .unwrap_or("general");
        let category = match cat_name {
            "general" => CAT_GENERAL,
            "character" => CAT_CHARACTER,
            "copyright" => CAT_COPYRIGHT,
            "meta" | "year" => CAT_META,
            "rating" => CAT_RATING,
            "artist" => CAT_SKIP,
            _ => CAT_GENERAL,
        };
        tags[idx] = TagDef {
            name: tag_name,
            category,
        };
    }
    Ok(tags)
}

/// Parse OppaiOracle X1.1 `selected_tags.csv` (`tag_id,name,category`), stripping
/// category prefixes (`gen:`, `char:`, `copyright:`, `artist:`, `meta:`, `rating:`).
pub fn parse_oppaioracle_csv(path: &Path) -> Result<Vec<TagDef>, AppError> {
    let file = std::fs::File::open(path).map_err(|e| {
        AppError::InterrogatorError(format!("Failed to read '{}': {}", path.display(), e))
    })?;
    parse_oppaioracle_csv_reader(file)
}

pub fn parse_oppaioracle_csv_reader<R: std::io::Read>(reader: R) -> Result<Vec<TagDef>, AppError> {
    let mut csv_reader = csv::Reader::from_reader(reader);
    let (id_idx, name_idx) = {
        let headers = csv_reader.headers().map_err(|e| {
            AppError::InterrogatorError(format!("Failed to read OppaiOracle CSV headers: {}", e))
        })?;
        let id_idx = headers.iter().position(|h| h == "tag_id").ok_or_else(|| {
            AppError::InterrogatorError("OppaiOracle selected_tags.csv missing 'tag_id'".into())
        })?;
        let name_idx = headers.iter().position(|h| h == "name").ok_or_else(|| {
            AppError::InterrogatorError("OppaiOracle selected_tags.csv missing 'name'".into())
        })?;
        (id_idx, name_idx)
    };

    let mut entries: Vec<(usize, TagDef)> = Vec::new();
    let mut max_id = 0usize;
    for rec in csv_reader.records() {
        let rec = rec.map_err(|e| {
            AppError::InterrogatorError(format!("OppaiOracle CSV parse error: {}", e))
        })?;
        let tag_id: usize = rec.get(id_idx).unwrap_or("").parse().map_err(|_| {
            AppError::InterrogatorError("OppaiOracle CSV contains non-integer tag_id".into())
        })?;
        let raw_name = rec.get(name_idx).unwrap_or("");
        max_id = max_id.max(tag_id);
        let def = if let Some((prefix, name)) = raw_name.split_once(':') {
            let category = match prefix {
                "gen" => CAT_GENERAL,
                "char" => CAT_CHARACTER,
                "copyright" => CAT_COPYRIGHT,
                "artist" => CAT_ARTIST,
                "meta" => CAT_META,
                "rating" => CAT_RATING,
                _ => CAT_SKIP,
            };
            TagDef {
                name: name.to_string(),
                category,
            }
        } else {
            TagDef {
                name: String::new(),
                category: CAT_SKIP,
            }
        };
        entries.push((tag_id, def));
    }

    if entries.is_empty() {
        return Err(AppError::InterrogatorError(
            "OppaiOracle selected_tags.csv is empty".into(),
        ));
    }
    let mut tags = vec![
        TagDef {
            name: String::new(),
            category: CAT_SKIP,
        };
        max_id + 1
    ];
    for (idx, def) in entries {
        tags[idx] = def;
    }
    Ok(tags)
}

/// Partition raw model probabilities using `tag_list` and `thresholds`.
pub fn partition_probabilities(
    probs: &[f32],
    tag_list: &[TagDef],
    thresholds: CategoryThresholds,
) -> crate::interrogator::InterrogationResult {
    use crate::interrogator::{InterrogationResult, TagResult};

    let mut character_tags = Vec::new();
    let mut artist_tags = Vec::new();
    let mut general_tags = Vec::new();
    let mut copyright_tags = Vec::new();
    let mut meta_tags = Vec::new();
    let mut rating_tags = Vec::new();

    for (i, &prob) in probs.iter().enumerate() {
        let Some(tag) = tag_list.get(i) else {
            continue;
        };
        if tag.category == CAT_SKIP || tag.name.is_empty() {
            continue;
        }
        let result = TagResult {
            name: tag.name.clone(),
            confidence: prob,
        };
        match tag.category {
            CAT_GENERAL => {
                if prob >= thresholds.general {
                    general_tags.push(result);
                }
            }
            CAT_ARTIST => {
                if prob >= thresholds.artist {
                    artist_tags.push(result);
                }
            }
            CAT_COPYRIGHT => {
                if prob >= thresholds.copyright {
                    copyright_tags.push(result);
                }
            }
            CAT_CHARACTER => {
                if prob >= thresholds.character {
                    character_tags.push(result);
                }
            }
            CAT_META => {
                if prob >= thresholds.meta {
                    meta_tags.push(result);
                }
            }
            CAT_RATING => {
                // Return all rating scores so UI shows full breakdown or filters client-side.
                rating_tags.push(result);
            }
            _ => {
                if prob >= thresholds.general {
                    general_tags.push(result);
                }
            }
        }
    }

    let sort_desc = |list: &mut Vec<TagResult>| {
        list.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    };
    sort_desc(&mut character_tags);
    sort_desc(&mut artist_tags);
    sort_desc(&mut general_tags);
    sort_desc(&mut copyright_tags);
    sort_desc(&mut meta_tags);
    sort_desc(&mut rating_tags);

    InterrogationResult {
        character_tags,
        artist_tags,
        general_tags,
        copyright_tags,
        meta_tags,
        rating_tags,
        image_token: None,
        artist_detection: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixai_v1_tags_json_maps_style_to_artist_and_meta() {
        let raw = r#"{
            "num_classes": 4,
            "categories": [
                {"name": "general", "offset": 0, "count": 1, "tags": ["1girl"]},
                {"name": "style", "offset": 1, "count": 1, "tags": ["wlop"]},
                {"name": "meta", "offset": 2, "count": 1, "tags": ["highres"]},
                {"name": "rating", "offset": 3, "count": 1, "tags": ["general"]}
            ]
        }"#;
        let tags = parse_pixai_v1_tags_json_str(raw).unwrap();
        assert_eq!(tags.len(), 4);
        assert_eq!(tags[0].category, CAT_GENERAL);
        assert_eq!(tags[1].category, CAT_ARTIST);
        assert_eq!(tags[2].category, CAT_META);
        assert_eq!(tags[3].category, CAT_RATING);
    }

    #[test]
    fn pixai_v1_tags_json_rejects_count_mismatch() {
        let bad = r#"{"num_classes": 2, "categories": [{"name": "general", "offset": 0, "count": 2, "tags": ["1girl"]}]}"#;
        assert!(parse_pixai_v1_tags_json_str(bad).is_err());
    }

    #[test]
    fn camie_v2_metadata_skips_artists_and_maps_year_to_meta() {
        let raw = r#"{
            "dataset_info": {
                "total_tags": 4,
                "tag_mapping": {
                    "idx_to_tag": {"0": "1girl", "1": "some_artist", "2": "2024", "3": "touhou"},
                    "tag_to_category": {"1girl": "general", "some_artist": "artist", "2024": "year", "touhou": "copyright"}
                }
            }
        }"#;
        let tags = parse_camie_v2_metadata_str(raw).unwrap();
        assert_eq!(tags[0].category, CAT_GENERAL);
        assert_eq!(tags[1].category, CAT_SKIP);
        assert_eq!(tags[2].category, CAT_META);
        assert_eq!(tags[3].category, CAT_COPYRIGHT);
    }

    #[test]
    fn oppaioracle_csv_strips_prefixes_and_skips_special_tokens() {
        let csv_data = "tag_id,name,category\n0,<PAD>,0\n1,<UNK>,0\n2,gen:1girl,0\n3,char:reimu,0\n4,copyright:touhou,0\n5,artist:zun,0\n6,meta:highres,0\n7,rating:safe,0\n";
        let tags = parse_oppaioracle_csv_reader(csv_data.as_bytes()).unwrap();
        assert_eq!(tags.len(), 8);
        assert_eq!(tags[0].category, CAT_SKIP);
        assert_eq!(tags[1].category, CAT_SKIP);
        assert_eq!(
            (tags[2].name.as_str(), tags[2].category),
            ("1girl", CAT_GENERAL)
        );
        assert_eq!(
            (tags[3].name.as_str(), tags[3].category),
            ("reimu", CAT_CHARACTER)
        );
        assert_eq!(
            (tags[4].name.as_str(), tags[4].category),
            ("touhou", CAT_COPYRIGHT)
        );
        assert_eq!(
            (tags[5].name.as_str(), tags[5].category),
            ("zun", CAT_ARTIST)
        );
        assert_eq!(
            (tags[6].name.as_str(), tags[6].category),
            ("highres", CAT_META)
        );
        assert_eq!(
            (tags[7].name.as_str(), tags[7].category),
            ("safe", CAT_RATING)
        );
    }

    #[test]
    fn pixai_v10_preprocess_pads_black_and_normalizes_corners_to_minus_one() {
        // Wide image 100x50 of pure white -> padded top/bottom should be -1.0 in [-1, 1]
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            100,
            50,
            image::Rgb([255, 255, 255]),
        ));
        let data = preprocess_pixai_v10(&img, 128);
        let plane = 128 * 128;
        assert_eq!(data.len(), plane * 3);
        // Top-left corner (0,0) is black pad -> (0.0 - 0.5)/0.5 = -1.0
        assert!((data[0] - (-1.0)).abs() < 1e-5);
        // Center (64,64) is white -> (1.0 - 0.5)/0.5 = +1.0
        let center_idx = 64 * 128 + 64;
        assert!((data[center_idx] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn oppaioracle_preprocess_downscale_only_and_padding_mask() {
        // 100x100 image into 448x448 -> NOT upscaled, centered on grey 114 with mask false only in center 100x100
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            100,
            100,
            image::Rgb([255, 255, 255]),
        ));
        let (pixels, mask) = preprocess_oppaioracle(&img, 448);
        assert_eq!(pixels.len(), 3 * 448 * 448);
        assert_eq!(mask.len(), 448 * 448);
        // Top-left corner is padding -> mask is true
        assert!(mask[0]);
        // Center pixel (224, 224) is image -> mask is false and pixel value is +1.0
        assert!(!mask[224 * 448 + 224]);
        assert!((pixels[224 * 448 + 224] - 1.0).abs() < 1e-5);
        // Exactly 100*100 pixels have mask == false
        assert_eq!(mask.iter().filter(|&&m| !m).count(), 10_000);
    }

    #[test]
    fn animetimm_preprocess_json_parses_caformer_and_eva02() {
        let caformer_json = r#"{"test":[
            {"type":"pad_to_size","size":[512,512]},
            {"type":"resize","size":384},
            {"type":"center_crop","size":[384,384]},
            {"type":"normalize","mean":[0.485,0.456,0.406],"std":[0.229,0.224,0.225]}
        ]}"#;
        let cfg = AnimetimmPreprocess::from_json_str(caformer_json).unwrap();
        assert_eq!(cfg.crop_size, (384, 384));
        assert!(matches!(cfg.resize, ResizeTarget::ShortSide(384)));

        let eva_json = r#"{"test":[
            {"type":"pad_to_size","size":[512,512]},
            {"type":"resize","size":[448,448]},
            {"type":"center_crop","size":[448,448]},
            {"type":"normalize","mean":[0.481,0.457,0.408],"std":[0.268,0.261,0.275]}
        ]}"#;
        let cfg_eva = AnimetimmPreprocess::from_json_str(eva_json).unwrap();
        assert!(matches!(cfg_eva.resize, ResizeTarget::Exact(448, 448)));
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::new(64, 32));
        assert_eq!(preprocess_animetimm(&img, &cfg_eva).len(), 3 * 448 * 448);
    }

    #[test]
    fn camie_preprocess_outputs_imagenet_nchw() {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::new(300, 200));
        let data = preprocess_camie_v2(&img, 512);
        assert_eq!(data.len(), 3 * 512 * 512);
    }
}
