//! Temporary per-character neutral portrait/full-body generator and
//! side-by-side white-background stitcher for multi-character Enhance Precise
//! Reference workflows.
//!
//! Zero `tauri` dependencies so both desktop and `--no-default-features --features server`
//! builds compile cleanly.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::comfyui::types::GenerationParams;
use crate::error::AppError;
use crate::novelai::client::{NovelAiClient, CANCELLED_MESSAGE};
use crate::novelai::face_detail::decode_rgba;
use crate::novelai::gate;
use crate::novelai::models::{self, NovelAiModel, ReferenceCanvasMode};
use crate::novelai::params::{
    NovelAiCharacter, NovelAiCoord, NovelAiDirectorReference, NovelAiParams,
};
use crate::novelai::reference_canvas;
use crate::novelai::{build_request, EventSink, NaiCredential};
use crate::state::AppState;

/// Portrait dimensions for each neutral full-body shot (1 MP Opus-free ceiling).
pub const SHOT_WIDTH: u32 = 832;
pub const SHOT_HEIGHT: u32 = 1216;
/// Maximum step count kept inside Opus's free allowance.
pub const SHOT_MAX_FREE_STEPS: u32 = 28;
/// Pause between sequential NovelAI requests to avoid burst rate-limiting.
const SHOT_REQUEST_GAP: Duration = Duration::from_millis(400);
/// Poll interval while checking cancellation during an active shot request.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// Pure white horizontal gap between raw panels before fitting onto the canvas.
const RAW_PANEL_GAP: u32 = 16;
/// Maximum number of pending stitch results cached in memory.
const RESULT_CACHE_CAP: usize = 16;
/// Maximum lifetime of an unclaimed stitch result in memory.
const RESULT_TTL: Duration = Duration::from_secs(600);
/// Maximum accepted base64 length (bytes/chars) for a pre-existing image slot (32 MB).
const MAX_PREEXISTING_IMAGE_B64_LEN: usize = 32 * 1024 * 1024;

fn default_true() -> bool {
    true
}

/// One character's neutral full-body generation payload (or pre-existing panel image).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct StitchCharacterShot {
    pub label: String,
    #[serde(default)]
    pub positive_prompt: String,
    #[serde(default)]
    pub negative_prompt: String,
    #[serde(default)]
    pub character_prompt: Option<String>,
    #[serde(default)]
    pub character_negative: Option<String>,
    #[serde(default)]
    pub guide_references: Vec<NovelAiDirectorReference>,
    /// Optional pre-existing individual character image (bare base64 or data URL).
    /// When set, NovelAI generation is skipped for this slot and this image is stitched directly.
    #[serde(default)]
    pub preexisting_image: Option<String>,
}

/// Request payload for `novelai_stitch_character_prs`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct StitchCharacterPrRequest {
    pub stitch_id: String,
    pub model: String,
    pub steps: u32,
    pub cfg: f64,
    #[serde(default)]
    pub sampler: String,
    #[serde(default)]
    pub noise_schedule: String,
    #[serde(default)]
    pub cfg_rescale: f64,
    #[serde(default = "default_true")]
    pub quality_toggle: bool,
    #[serde(default)]
    pub quality_preset: u8,
    #[serde(default)]
    pub uc_preset: u8,
    #[serde(default)]
    pub legacy_uc: bool,
    pub shots: Vec<StitchCharacterShot>,
}

/// Returned immediately when the stitch job starts in the background.
#[derive(Debug, Clone, Serialize)]
pub struct StitchPrStartResponse {
    pub stitch_id: String,
}

/// Final combined white-background Precise Reference image returned by
/// `novelai_take_stitch_pr_result`.
#[derive(Debug, Clone, Serialize)]
pub struct StitchPrResult {
    pub image: String,
    pub width: u32,
    pub height: u32,
    pub count: usize,
    /// Per-slot base64 PNG of newly generated individual shots (`None` when supplied via `preexisting_image`).
    pub shot_images: Vec<Option<String>>,
}

fn cancelled_stitches() -> &'static Mutex<HashSet<String>> {
    static CANCELLED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    CANCELLED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn stitch_results() -> &'static Mutex<HashMap<String, (Instant, StitchPrResult)>> {
    static RESULTS: OnceLock<Mutex<HashMap<String, (Instant, StitchPrResult)>>> = OnceLock::new();
    RESULTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Request cancellation of an active stitch job by `stitch_id`.
pub fn cancel(stitch_id: &str) {
    let id = stitch_id.trim();
    if id.is_empty() {
        return;
    }
    let mut set = cancelled_stitches()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    set.insert(id.to_string());
}

/// Check whether `stitch_id` has been marked cancelled.
pub fn is_cancelled(stitch_id: &str) -> bool {
    let set = cancelled_stitches()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    set.contains(stitch_id)
}

/// Clear the cancellation flag for `stitch_id`.
pub fn clear_cancel(stitch_id: &str) {
    let mut set = cancelled_stitches()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    set.remove(stitch_id);
}

fn prune_stale_results(map: &mut HashMap<String, (Instant, StitchPrResult)>, now: Instant) {
    map.retain(|_, (created_at, _)| now.saturating_duration_since(*created_at) <= RESULT_TTL);
    while map.len() >= RESULT_CACHE_CAP {
        let Some(oldest_key) = map
            .iter()
            .min_by_key(|(_, (created_at, _))| *created_at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        map.remove(&oldest_key);
    }
}

/// Store a completed temporary stitch result in memory for frontend pickup.
pub fn store_result(stitch_id: &str, result: StitchPrResult) {
    let now = Instant::now();
    let mut map = stitch_results()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    prune_stale_results(&mut map, now);
    map.insert(stitch_id.to_string(), (now, result));
}

/// Consume and remove a completed temporary stitch result by `stitch_id`.
pub fn take_result(stitch_id: &str) -> Option<StitchPrResult> {
    let now = Instant::now();
    let mut map = stitch_results()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    map.retain(|_, (created_at, _)| now.saturating_duration_since(*created_at) <= RESULT_TTL);
    map.remove(stitch_id).map(|(_, res)| res)
}

/// Validate a stitch request up front before taking an API key or spawning.
pub fn validate_request(req: &StitchCharacterPrRequest) -> Result<&'static NovelAiModel, AppError> {
    let id = req.stitch_id.trim();
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(AppError::Other("Invalid stitch job identifier.".into()));
    }
    if req.shots.len() < 2 || req.shots.len() > 22 {
        return Err(AppError::Other(
            "Stitch PR requires between 2 and 22 characters.".into(),
        ));
    }
    let model = models::find(&req.model)
        .ok_or_else(|| AppError::Other(format!("Unknown NovelAI model: {}", req.model)))?;
    if !model.precise_reference {
        return Err(AppError::Other(format!(
            "{} does not support Precise Reference.",
            model.label
        )));
    }
    if req.shots.len() > model.max_characters {
        return Err(AppError::Other(format!(
            "{} supports at most {} characters.",
            model.label, model.max_characters
        )));
    }
    for (idx, shot) in req.shots.iter().enumerate() {
        let pre = shot
            .preexisting_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(raw) = pre {
            if raw.len() > MAX_PREEXISTING_IMAGE_B64_LEN {
                return Err(AppError::Other(format!(
                    "Character {} pre-existing image exceeds maximum size.",
                    idx + 1
                )));
            }
        } else if shot.positive_prompt.trim().is_empty() {
            return Err(AppError::Other(format!(
                "Character {} has neither a preexisting image nor a neutral shot prompt.",
                idx + 1
            )));
        }
    }
    Ok(model)
}

/// True if at least one slot in `req.shots` requires NovelAI generation.
pub fn needs_generation(req: &StitchCharacterPrRequest) -> bool {
    req.shots.iter().any(|shot| {
        shot.preexisting_image
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
    })
}

fn decode_preexisting_image_bytes(raw: &str) -> Result<Vec<u8>, AppError> {
    let trimmed = raw.trim();
    if trimmed.len() > MAX_PREEXISTING_IMAGE_B64_LEN {
        return Err(AppError::Other(
            "Pre-existing character image exceeds maximum allowed size.".into(),
        ));
    }
    let b64 = if trimmed.starts_with("data:") {
        let Some((_, rest)) = trimmed.split_once(',') else {
            return Err(AppError::Other(
                "Invalid data URL for pre-existing character image.".into(),
            ));
        };
        rest.trim()
    } else {
        trimmed
    };
    if b64.is_empty() {
        return Err(AppError::Other(
            "Empty pre-existing character image payload.".into(),
        ));
    }
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|err| {
            AppError::Other(format!("Failed to decode pre-existing image base64: {err}"))
        })
}

/// Build the temporary `832x1216` NovelAI `GenerationParams` for one character shot.
pub fn build_shot_params(
    req: &StitchCharacterPrRequest,
    model: &NovelAiModel,
    shot: &StitchCharacterShot,
) -> GenerationParams {
    let sampler = if req.sampler.trim().is_empty() {
        "k_euler_ancestral".to_string()
    } else {
        req.sampler.trim().to_string()
    };
    let noise_schedule = if req.noise_schedule.trim().is_empty() {
        "karras".to_string()
    } else {
        req.noise_schedule.trim().to_string()
    };
    let cfg = if req.cfg.is_finite() && req.cfg > 0.0 {
        req.cfg
    } else {
        5.0
    };
    let cfg_rescale = if req.cfg_rescale.is_finite() {
        req.cfg_rescale.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let characters = if model.v4_prompt {
        let char_pos = shot
            .character_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(cp) = char_pos {
            let char_neg = if model.character_negatives {
                shot.character_negative
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string()
            } else {
                String::new()
            };
            vec![NovelAiCharacter {
                prompt: cp.to_string(),
                negative_prompt: char_neg,
                center: NovelAiCoord::default(),
                enabled: true,
            }]
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let guide_references = shot
        .guide_references
        .iter()
        .filter(|r| r.enabled && !r.image.trim().is_empty())
        .take(8)
        .map(|r| NovelAiDirectorReference {
            image: r.image.clone(),
            description: r.description.clone(),
            strength: if r.strength.is_finite() {
                r.strength.clamp(0.0, model.precise_reference_strength_max)
            } else {
                1.0
            },
            fidelity: if r.fidelity.is_finite() {
                r.fidelity.clamp(0.0, 1.0)
            } else {
                1.0
            },
            enabled: true,
            target_character_index: None,
            sheet_x: None,
            sheet_y: None,
            sheet_scale: None,
        })
        .collect();

    GenerationParams {
        mode: "txt2img".to_string(),
        positive_prompt: shot.positive_prompt.clone(),
        negative_prompt: shot.negative_prompt.clone(),
        checkpoint: req.model.clone(),
        steps: req.steps.clamp(1, SHOT_MAX_FREE_STEPS),
        cfg,
        seed: crate::novelai::resolve_seed(-1),
        width: SHOT_WIDTH,
        height: SHOT_HEIGHT,
        batch_size: 1,
        denoise: 1.0,
        novelai: Some(NovelAiParams {
            model: req.model.clone(),
            action: "generate".to_string(),
            effort: models::EFFORT_HIGH.to_string(),
            sampler,
            noise_schedule,
            cfg_rescale,
            quality_toggle: req.quality_toggle,
            quality_preset: req.quality_preset,
            uc_preset: req.uc_preset,
            legacy_uc: req.legacy_uc,
            characters,
            use_coords: false,
            director_references: guide_references,
            transparent_background: false,
            local_post_process: false,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn composite_over_white(rgba: &RgbaImage) -> RgbImage {
    let (w, h) = (rgba.width(), rgba.height());
    let mut out = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
    for y in 0..h {
        for x in 0..w {
            let [r, g, b, a] = rgba.get_pixel(x, y).0;
            if a == 255 {
                out.put_pixel(x, y, Rgb([r, g, b]));
            } else if a > 0 {
                let alpha = f32::from(a) / 255.0;
                let inv = 1.0 - alpha;
                let rr = (f32::from(r) * alpha + 255.0 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let gg = (f32::from(g) * alpha + 255.0 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let bb = (f32::from(b) * alpha + 255.0 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                out.put_pixel(x, y, Rgb([rr, gg, bb]));
            }
        }
    }
    out
}

fn trim_horizontal_margins(rgb: &RgbImage) -> RgbImage {
    let (w, h) = (rgb.width(), rgb.height());
    if w == 0 || h == 0 {
        return rgb.clone();
    }
    let min_fg_rows = (h / 200).max(1);
    let mut first_fg: Option<u32> = None;
    let mut last_fg: Option<u32> = None;

    for x in 0..w {
        let mut fg = 0u32;
        for y in 0..h {
            let [r, g, b] = rgb.get_pixel(x, y).0;
            if r < 244 || g < 244 || b < 244 {
                fg += 1;
                if fg >= min_fg_rows {
                    break;
                }
            }
        }
        if fg >= min_fg_rows {
            if first_fg.is_none() {
                first_fg = Some(x);
            }
            last_fg = Some(x);
        }
    }

    let (Some(min_x), Some(max_x)) = (first_fg, last_fg) else {
        return rgb.clone();
    };

    let pad = (w / 18).max(24);
    let mut left = min_x.saturating_sub(pad);
    let mut right = max_x.saturating_add(1).saturating_add(pad).min(w);

    let min_width = ((w * 35) / 100).max(1).min(w);
    let cur_width = right.saturating_sub(left);
    if cur_width < min_width {
        let extra = min_width - cur_width;
        let grow_left = extra / 2;
        let grow_right = extra - grow_left;
        left = left.saturating_sub(grow_left);
        right = right.saturating_add(grow_right).min(w);
        let after = right.saturating_sub(left);
        if after < min_width {
            let rem = min_width - after;
            if left > 0 {
                left = left.saturating_sub(rem);
            } else {
                right = right.saturating_add(rem).min(w);
            }
        }
    }

    let out_w = right.saturating_sub(left).max(1);
    image::imageops::crop_imm(rgb, left, 0, out_w, h).to_image()
}

fn edge_strip_mean_rgb(img: &RgbImage, x_start: u32, x_end: u32) -> f32 {
    let h = img.height();
    if x_end <= x_start || h == 0 {
        return 0.0;
    }
    let mut sum = 0u64;
    let count = u64::from(x_end - x_start) * u64::from(h) * 3;
    for y in 0..h {
        for x in x_start..x_end {
            let [r, g, b] = img.get_pixel(x, y).0;
            sum += u64::from(r) + u64::from(g) + u64::from(b);
        }
    }
    sum as f32 / count as f32
}

fn feather_outer_side_edges_to_white(img: &mut RgbImage) {
    let (w, h) = (img.width(), img.height());
    let edge = 8u32.min(w / 4);
    if edge < 2 || h == 0 {
        return;
    }

    if edge_strip_mean_rgb(img, 0, edge) >= 225.0 {
        for x in 0..edge {
            let t = x as f32 / edge as f32;
            let inv = 1.0 - t;
            for y in 0..h {
                let p = img.get_pixel_mut(x, y);
                p.0[0] = (f32::from(p.0[0]) * t + 255.0 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                p.0[1] = (f32::from(p.0[1]) * t + 255.0 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                p.0[2] = (f32::from(p.0[2]) * t + 255.0 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
    }

    let right_start = w.saturating_sub(edge);
    if edge_strip_mean_rgb(img, right_start, w) >= 225.0 {
        for offset in 0..edge {
            let x = w - 1 - offset;
            let t = offset as f32 / edge as f32;
            let inv = 1.0 - t;
            for y in 0..h {
                let p = img.get_pixel_mut(x, y);
                p.0[0] = (f32::from(p.0[0]) * t + 255.0 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                p.0[1] = (f32::from(p.0[1]) * t + 255.0 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                p.0[2] = (f32::from(p.0[2]) * t + 255.0 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Stitch `images` side-by-side left-to-right onto an exact NovelAI-accepted
/// opaque white canvas (`V5` 97-bucket or `V4.5` canvas).
pub fn stitch_side_by_side_white(
    images: &[RgbaImage],
    canvas_mode: ReferenceCanvasMode,
) -> Result<(Vec<u8>, u32, u32), AppError> {
    if images.len() < 2 {
        return Err(AppError::Other(
            "Stitch PR requires at least 2 character images.".into(),
        ));
    }

    let mut panels: Vec<RgbImage> = Vec::with_capacity(images.len());
    for rgba in images {
        if rgba.width() == 0 || rgba.height() == 0 {
            return Err(AppError::Other(
                "Character reference image has zero dimensions.".into(),
            ));
        }
        let white_rgb = composite_over_white(rgba);
        let mut trimmed = trim_horizontal_margins(&white_rgb);
        feather_outer_side_edges_to_white(&mut trimmed);
        panels.push(trimmed);
    }

    let n = panels.len() as u32;
    let total_panels_w: u32 = panels.iter().map(|p| p.width()).sum();
    let raw_w = total_panels_w.saturating_add(RAW_PANEL_GAP.saturating_mul(n - 1));
    let raw_h = panels.iter().map(|p| p.height()).max().unwrap_or(1).max(1);

    let (cw, ch) = match canvas_mode {
        ReferenceCanvasMode::Bucket => reference_canvas::choose_v5_bucket(raw_w, raw_h),
        ReferenceCanvasMode::Letterbox => reference_canvas::choose_canvas(raw_w, raw_h),
    };

    let scale = (f64::from(cw) / f64::from(raw_w)).min(f64::from(ch) / f64::from(raw_h));
    let mut gap = ((f64::from(RAW_PANEL_GAP) * scale).round() as u32).max(2);
    let mut drawn: Vec<(u32, u32)> = panels
        .iter()
        .map(|p| {
            let dw = (f64::from(p.width()) * scale).round().max(1.0) as u32;
            let dh = (f64::from(p.height()) * scale)
                .round()
                .max(1.0)
                .min(f64::from(ch)) as u32;
            (dw, dh)
        })
        .collect();

    // Prevent 1-2px rounding overflow so no panel is ever clipped on the right edge.
    let mut total_drawn_w: u32 = drawn
        .iter()
        .map(|(w, _)| *w)
        .sum::<u32>()
        .saturating_add(gap.saturating_mul(n - 1));
    if total_drawn_w > cw {
        let max_gaps = gap.saturating_mul(n - 1);
        let available_for_panels = cw.saturating_sub(n - 1).max(n);
        if total_drawn_w.saturating_sub(cw) < max_gaps {
            gap = (cw.saturating_sub(drawn.iter().map(|(w, _)| *w).sum::<u32>())) / (n - 1);
        } else {
            gap = 1;
            let panel_sum: u32 = drawn.iter().map(|(w, _)| *w).sum();
            let adj = f64::from(available_for_panels) / f64::from(panel_sum.max(1));
            for (dw, dh) in &mut drawn {
                *dw = (f64::from(*dw) * adj).floor().max(1.0) as u32;
                *dh = (f64::from(*dh) * adj).floor().max(1.0) as u32;
            }
        }
        total_drawn_w = drawn
            .iter()
            .map(|(w, _)| *w)
            .sum::<u32>()
            .saturating_add(gap.saturating_mul(n - 1));
    }

    let mut canvas = RgbImage::from_pixel(cw, ch, Rgb([255, 255, 255]));
    let mut cursor_x = cw.saturating_sub(total_drawn_w) / 2;

    for (panel, (draw_w, draw_h)) in panels.iter().zip(drawn) {
        let resized = if panel.width() == draw_w && panel.height() == draw_h {
            panel.clone()
        } else {
            image::imageops::resize(panel, draw_w, draw_h, FilterType::Lanczos3)
        };
        let top = ch.saturating_sub(draw_h) / 2;
        image::imageops::overlay(&mut canvas, &resized, i64::from(cursor_x), i64::from(top));
        cursor_x = cursor_x.saturating_add(draw_w).saturating_add(gap);
    }

    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(canvas)
        .write_to(&mut buf, ImageFormat::Png)
        .map_err(|err| AppError::Other(format!("Failed to encode stitched PNG: {err}")))?;
    Ok((buf.into_inner(), cw, ch))
}

fn emit_status(
    sink: &EventSink,
    stitch_id: &str,
    phase: &str,
    current: usize,
    total: usize,
    label: &str,
    error: Option<&str>,
) {
    sink.emit(
        "novelai:stitch_pr_status",
        serde_json::json!({
            "stitch_id": stitch_id,
            "phase": phase,
            "current": current,
            "total": total,
            "label": label,
            "error": error,
        }),
    );
}

async fn run_stitch_inner(
    state: &Arc<AppState>,
    sink: &EventSink,
    req: &StitchCharacterPrRequest,
    model: &'static NovelAiModel,
    credential: Option<&NaiCredential>,
) -> Result<(), AppError> {
    let stitch_id = req.stitch_id.trim().to_string();
    let total = req.shots.len();
    let total_to_generate = req
        .shots
        .iter()
        .filter(|s| {
            s.preexisting_image
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
        })
        .count();

    let client = if total_to_generate > 0 {
        let cred = credential.ok_or_else(|| {
            AppError::Other("NovelAI API key is required to generate missing stitch shots.".into())
        })?;
        Some(
            NovelAiClient::new(&state.http_client, cred.as_str())?
                .cancel_when(|| is_cancelled(&stitch_id)),
        )
    } else {
        None
    };

    let mut decoded_shots: Vec<RgbaImage> = Vec::with_capacity(total);
    let mut shot_images: Vec<Option<String>> = vec![None; total];
    let mut generated_count = 0usize;

    for (idx, shot) in req.shots.iter().enumerate() {
        if is_cancelled(&stitch_id) {
            return Err(AppError::Other(CANCELLED_MESSAGE.into()));
        }

        if let Some(pre_raw) = shot
            .preexisting_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let bytes = decode_preexisting_image_bytes(pre_raw)?;
            decoded_shots.push(decode_rgba(bytes).await?);
            continue;
        }

        let active_client = client
            .as_ref()
            .ok_or_else(|| AppError::Other("Missing NovelAI client for shot generation.".into()))?;

        generated_count += 1;
        emit_status(
            sink,
            &stitch_id,
            "generating",
            generated_count,
            total_to_generate,
            &shot.label,
            None,
        );

        if generated_count > 1 {
            gate::sleep_unless(SHOT_REQUEST_GAP, &|| is_cancelled(&stitch_id))
                .await
                .map_err(|_| AppError::Other(CANCELLED_MESSAGE.into()))?;
        }

        let shot_params = build_shot_params(req, model, shot);
        let body = build_request(&shot_params)?;

        let images = tokio::select! {
            res = active_client.generate(&body) => res?,
            _ = async {
                loop {
                    tokio::time::sleep(CANCEL_POLL_INTERVAL).await;
                    if is_cancelled(&stitch_id) {
                        break;
                    }
                }
            } => {
                return Err(AppError::Other(CANCELLED_MESSAGE.into()));
            }
        };

        if is_cancelled(&stitch_id) {
            return Err(AppError::Other(CANCELLED_MESSAGE.into()));
        }

        let png = images.into_iter().next().ok_or_else(|| {
            AppError::Other(format!(
                "NovelAI returned no image for character {}.",
                idx + 1
            ))
        })?;
        shot_images[idx] = Some(base64::engine::general_purpose::STANDARD.encode(&png));
        decoded_shots.push(decode_rgba(png).await?);
    }

    if let Some(active_client) = client {
        active_client.release();
    }
    if is_cancelled(&stitch_id) {
        return Err(AppError::Other(CANCELLED_MESSAGE.into()));
    }

    emit_status(sink, &stitch_id, "stitching", total, total, "", None);

    let canvas_mode = model.precise_reference_canvas;
    let (png_bytes, width, height) =
        tokio::task::spawn_blocking(move || stitch_side_by_side_white(&decoded_shots, canvas_mode))
            .await
            .map_err(|err| AppError::Other(format!("Stitch task failed: {err}")))??;

    if is_cancelled(&stitch_id) {
        return Err(AppError::Other(CANCELLED_MESSAGE.into()));
    }

    let encoded = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    store_result(
        &stitch_id,
        StitchPrResult {
            image: encoded,
            width,
            height,
            count: total,
            shot_images,
        },
    );
    emit_status(sink, &stitch_id, "done", total, total, "", None);
    Ok(())
}

/// Generate sequential neutral full-body shots for `req.shots` (reusing any
/// supplied `preexisting_image` slots without calling NovelAI), stitch them
/// side-by-side onto a white canvas, store the result in memory, and broadcast
/// progress via `novelai:stitch_pr_status`.
pub async fn run_stitch(
    state: Arc<AppState>,
    sink: EventSink,
    req: StitchCharacterPrRequest,
    model: &'static NovelAiModel,
    credential: Option<NaiCredential>,
) {
    let stitch_id = req.stitch_id.trim().to_string();
    let total = req.shots.len();
    clear_cancel(&stitch_id);

    if let Err(err) = run_stitch_inner(&state, &sink, &req, model, credential.as_ref()).await {
        if is_cancelled(&stitch_id) {
            emit_status(&sink, &stitch_id, "cancelled", 0, total, "", None);
        } else {
            let msg = err.to_string();
            log::error!("Stitch PR {stitch_id} failed: {msg}");
            emit_status(&sink, &stitch_id, "error", 0, total, "", Some(&msg));
        }
    }

    clear_cancel(&stitch_id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn solid_panel_with_subject(
        w: u32,
        h: u32,
        subject_x_range: std::ops::Range<u32>,
        color: [u8; 4],
    ) -> RgbaImage {
        let mut img = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
        for y in (h / 10)..(h * 9 / 10) {
            for x in subject_x_range.clone() {
                img.put_pixel(x, y, Rgba(color));
            }
        }
        img
    }

    fn base_req() -> StitchCharacterPrRequest {
        StitchCharacterPrRequest {
            stitch_id: "stitch_test_1".into(),
            model: "nai-diffusion-5-full".into(),
            steps: 35,
            cfg: 5.0,
            sampler: "k_euler_ancestral".into(),
            noise_schedule: "karras".into(),
            cfg_rescale: 0.0,
            quality_toggle: true,
            quality_preset: 0,
            uc_preset: 0,
            legacy_uc: false,
            shots: vec![
                StitchCharacterShot {
                    label: "Alice".into(),
                    positive_prompt: "1girl, solo, full body, white background".into(),
                    negative_prompt: "cropped".into(),
                    character_prompt: Some("girl, blue hair, white dress, standing".into()),
                    character_negative: Some("red hair".into()),
                    guide_references: vec![NovelAiDirectorReference {
                        image: "AAAA".into(),
                        description: "character".into(),
                        strength: 2.0,
                        fidelity: 1.0,
                        enabled: true,
                        target_character_index: Some(1),
                        sheet_x: Some(0.25),
                        sheet_y: Some(0.5),
                        sheet_scale: Some(0.8),
                    }],
                    preexisting_image: None,
                },
                StitchCharacterShot {
                    label: "Bob".into(),
                    positive_prompt: "1boy, solo, full body, white background".into(),
                    negative_prompt: "cropped".into(),
                    character_prompt: Some("boy, black hair, coat, standing".into()),
                    character_negative: None,
                    guide_references: Vec::new(),
                    preexisting_image: None,
                },
            ],
        }
    }

    #[test]
    fn validate_request_checks_id_count_model_and_prompts() {
        let req = base_req();
        let model = validate_request(&req).expect("valid request");
        assert_eq!(model.id, "nai-diffusion-5-full");

        let mut bad_id = req.clone();
        bad_id.stitch_id = "../bad".into();
        assert!(validate_request(&bad_id).is_err());

        let mut one_shot = req.clone();
        one_shot.shots.truncate(1);
        assert!(validate_request(&one_shot).is_err());

        let mut unsupported = req.clone();
        unsupported.model = "nai-diffusion-4-full".into();
        assert!(validate_request(&unsupported).is_err());

        let mut empty_prompt = req.clone();
        empty_prompt.shots[1].positive_prompt = "   ".into();
        assert!(validate_request(&empty_prompt).is_err());
    }

    #[test]
    fn build_shot_params_clamps_to_opus_window_and_strips_sheet_overrides() {
        let req = base_req();
        let model = validate_request(&req).unwrap();
        let params = build_shot_params(&req, model, &req.shots[0]);
        assert_eq!(params.width, 832);
        assert_eq!(params.height, 1216);
        assert_eq!(params.steps, 28);
        assert_eq!(params.batch_size, 1);

        let nai = params.novelai.as_ref().expect("novelai params");
        assert_eq!(nai.effort, models::EFFORT_HIGH);
        assert!(!nai.use_coords);
        assert!(!nai.transparent_background);
        assert!(!nai.local_post_process);
        assert_eq!(nai.characters.len(), 1);
        assert_eq!(
            nai.characters[0].prompt,
            "girl, blue hair, white dress, standing"
        );
        assert_eq!(nai.characters[0].negative_prompt, "red hair");
        assert_eq!(nai.director_references.len(), 1);
        assert!(nai.director_references[0].target_character_index.is_none());
        assert!(nai.director_references[0].sheet_x.is_none());
        assert!(nai.director_references[0].sheet_y.is_none());
        assert!(nai.director_references[0].sheet_scale.is_none());
    }

    #[test]
    fn stitch_side_by_side_white_preserves_left_to_right_order_and_passes_v5_bucket() {
        let left_red = solid_panel_with_subject(832, 1216, 300..532, [220, 30, 30, 255]);
        let right_blue = solid_panel_with_subject(832, 1216, 300..532, [30, 40, 230, 255]);
        let (png_bytes, cw, ch) =
            stitch_side_by_side_white(&[left_red, right_blue], ReferenceCanvasMode::Bucket)
                .expect("stitched png");

        let decoded = image::load_from_memory(&png_bytes).unwrap();
        assert!(!decoded.color().has_alpha());
        let rgb = decoded.to_rgb8();
        assert_eq!((rgb.width(), rgb.height()), (cw, ch));

        // Corners stay pure opaque white.
        assert_eq!(rgb.get_pixel(0, 0), &Rgb([255, 255, 255]));
        assert_eq!(rgb.get_pixel(cw - 1, ch - 1), &Rgb([255, 255, 255]));

        // Red subject sits strictly in the left half; blue subject in the right half.
        let mut red_x_sum = 0u64;
        let mut red_count = 0u64;
        let mut blue_x_sum = 0u64;
        let mut blue_count = 0u64;
        for y in 0..ch {
            for x in 0..cw {
                let [r, g, b] = rgb.get_pixel(x, y).0;
                if r > 180 && g < 80 && b < 80 {
                    red_x_sum += u64::from(x);
                    red_count += 1;
                } else if b > 180 && r < 80 && g < 80 {
                    blue_x_sum += u64::from(x);
                    blue_count += 1;
                }
            }
        }
        assert!(red_count > 100 && blue_count > 100);
        let red_cx = red_x_sum as f64 / red_count as f64;
        let blue_cx = blue_x_sum as f64 / blue_count as f64;
        assert!(red_cx < f64::from(cw) * 0.5);
        assert!(blue_cx > f64::from(cw) * 0.5);

        // Passthrough invariance: bucket_reference returns the encoded PNG untouched.
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        assert_eq!(reference_canvas::bucket_reference(&b64), b64);
    }

    #[test]
    fn stitch_side_by_side_white_passes_v45_letterbox_untouched() {
        let p1 = solid_panel_with_subject(832, 1216, 250..550, [20, 180, 40, 255]);
        let p2 = solid_panel_with_subject(832, 1216, 250..550, [180, 20, 180, 255]);
        let p3 = solid_panel_with_subject(832, 1216, 250..550, [20, 180, 180, 255]);
        let (png_bytes, cw, ch) =
            stitch_side_by_side_white(&[p1, p2, p3], ReferenceCanvasMode::Letterbox)
                .expect("stitched v4.5 png");
        assert!(reference_canvas::ACCEPTED_CANVASES.contains(&(cw, ch)));
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        assert_eq!(reference_canvas::letterbox_reference(&b64), b64);
    }

    #[test]
    fn feather_outer_side_edges_fades_light_gray_borders_to_pure_white() {
        let mut panel = RgbImage::from_pixel(100, 100, Rgb([235, 235, 235]));
        feather_outer_side_edges_to_white(&mut panel);
        assert_eq!(panel.get_pixel(0, 50), &Rgb([255, 255, 255]));
        assert_eq!(panel.get_pixel(99, 50), &Rgb([255, 255, 255]));
        assert_eq!(panel.get_pixel(50, 50), &Rgb([235, 235, 235]));
    }

    #[test]
    fn cancel_and_take_result_manage_lifecycle() {
        let id = "unit_test_stitch_lifecycle";
        clear_cancel(id);
        assert!(!is_cancelled(id));
        cancel(id);
        assert!(is_cancelled(id));
        clear_cancel(id);
        assert!(!is_cancelled(id));

        store_result(
            id,
            StitchPrResult {
                image: "PNG_B64".into(),
                width: 1216,
                height: 832,
                count: 2,
                shot_images: vec![Some("SHOT_0".into()), None],
            },
        );
        let taken = take_result(id).expect("stored result");
        assert_eq!(taken.image, "PNG_B64");
        assert_eq!(taken.count, 2);
        assert_eq!(taken.shot_images, vec![Some("SHOT_0".into()), None]);
        assert!(take_result(id).is_none());
    }

    #[test]
    fn validate_request_allows_preexisting_image_without_prompt_and_tracks_needs_generation() {
        let mut req = base_req();
        assert!(needs_generation(&req));

        req.shots[0].positive_prompt = "".into();
        req.shots[0].preexisting_image = Some("AAAA".into());
        assert!(validate_request(&req).is_ok());
        assert!(needs_generation(&req));

        req.shots[1].positive_prompt = "   ".into();
        req.shots[1].preexisting_image = Some("data:image/webp;base64,BBBB".into());
        assert!(validate_request(&req).is_ok());
        assert!(!needs_generation(&req));

        req.shots[1].preexisting_image = Some("x".repeat(MAX_PREEXISTING_IMAGE_B64_LEN + 1));
        assert!(validate_request(&req).is_err());
    }

    #[test]
    fn decode_preexisting_image_bytes_accepts_bare_and_data_url_and_stitches_locally() {
        let p1 = solid_panel_with_subject(120, 200, 30..90, [210, 20, 20, 255]);
        let p2 = solid_panel_with_subject(120, 200, 30..90, [20, 20, 210, 255]);
        let mut buf1 = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(p1)
            .write_to(&mut buf1, ImageFormat::Png)
            .unwrap();
        let mut buf2 = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(p2)
            .write_to(&mut buf2, ImageFormat::WebP)
            .unwrap();

        let bare_png = base64::engine::general_purpose::STANDARD.encode(buf1.into_inner());
        let data_webp = format!(
            "data:image/webp;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(buf2.into_inner())
        );

        let b1 = decode_preexisting_image_bytes(&bare_png).expect("bare png");
        let b2 = decode_preexisting_image_bytes(&data_webp).expect("data url webp");
        assert!(decode_preexisting_image_bytes("data:image/png;base64").is_err());
        assert!(decode_preexisting_image_bytes("!!!not_base64!!!").is_err());

        let img1 = image::load_from_memory(&b1).unwrap().to_rgba8();
        let img2 = image::load_from_memory(&b2).unwrap().to_rgba8();
        let (stitched, cw, ch) =
            stitch_side_by_side_white(&[img1, img2], ReferenceCanvasMode::Bucket)
                .expect("stitched png+webp");
        assert!(cw > 0 && ch > 0 && !stitched.is_empty());
    }
}
