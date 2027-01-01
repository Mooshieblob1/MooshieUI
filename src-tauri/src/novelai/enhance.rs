//! Queued NovelAI Enhance pass for the Refiner panel.
//!
//! Runs NovelAI's img2img Enhance pass over each generated image immediately
//! after the base render (and any outpaint 2x / multi-character PR pass) and
//! before any Face Detailer pass (NovelAI or local ComfyUI).

use crate::comfyui::types::GenerationParams;
use crate::error::AppError;
use crate::novelai::params::NovelAiEnhance;

pub const ENHANCE_UPSCALE_METHOD: &str = "novelai_enhance";
pub const ENHANCE_MAX_PIXELS: u64 = 3 * 1024 * 1024;
pub const ENHANCE_MID_SCALE: f64 = 1.5;
pub const MIN_MEANINGFUL_MAX_SCALE: f64 = 1.05;
pub const DIMENSION_STEP: u32 = 64;
pub const MAGNITUDE_MIN: f64 = 1.0;
pub const MAGNITUDE_MAX: f64 = 5.0;
pub const MAGNITUDE_DEFAULT: f64 = 3.0;
pub const STRENGTH_MIN: f64 = 0.01;
pub const STRENGTH_MAX: f64 = 0.99;
pub const NOISE_MIN: f64 = 0.0;
pub const NOISE_MAX: f64 = 0.99;

/// Strength/noise lookup table mirroring `MAGNITUDE_TABLE` in `novelaiEnhance.ts`.
const MAGNITUDE_TABLE: [(f64, f64); 5] = [
    (0.3, 0.0), // 1
    (0.4, 0.0), // 2
    (0.5, 0.0), // 3
    (0.6, 0.1), // 4
    (0.7, 0.2), // 5
];

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// True when the request asks to run NovelAI Enhance as the post-generation refiner.
pub fn is_requested(params: &GenerationParams) -> bool {
    params.upscale_enabled
        && params.upscale_method == ENHANCE_UPSCALE_METHOD
        && params.novelai.is_some()
        && !matches!(params.mode.as_str(), "inpainting" | "image_edit" | "video")
        && !super::is_upscale_request(params)
        && !super::is_local_refine_request(params)
        && !super::is_face_detail_request(params)
}

/// Snap a scaled pixel dimension onto NovelAI's 64 px grid, never below 64.
pub fn snap_dimension_f64(px: f64) -> u32 {
    if !px.is_finite() || px <= 0.0 {
        return DIMENSION_STEP;
    }
    let snapped = (px / f64::from(DIMENSION_STEP)).round() as u32;
    snapped.saturating_mul(DIMENSION_STEP).max(DIMENSION_STEP)
}

/// Snapped target canvas dimensions for a given source size and scale multiplier.
pub fn enhance_target_size(width: u32, height: u32, scale: f64) -> (u32, u32) {
    (
        snap_dimension_f64(f64::from(width) * scale),
        snap_dimension_f64(f64::from(height) * scale),
    )
}

/// Whether `scale` fits under NovelAI's 3 MP ceiling once snapped onto the 64 px grid.
pub fn enhance_scale_fits(width: u32, height: u32, scale: f64) -> bool {
    width > 0 && height > 0 && {
        let (tw, th) = enhance_target_size(width, height, scale);
        u64::from(tw) * u64::from(th) <= ENHANCE_MAX_PIXELS
    }
}

/// Largest scale whose snapped dimensions stay at or below 3 MP (never below 1.0).
pub fn max_enhance_scale(width: u32, height: u32) -> f64 {
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 {
        return 1.0;
    }
    let mut scale = (ENHANCE_MAX_PIXELS as f64 / pixels as f64).sqrt();
    for _ in 0..100 {
        if scale <= 1.0 {
            break;
        }
        let (tw, th) = enhance_target_size(width, height, scale);
        if u64::from(tw) * u64::from(th) <= ENHANCE_MAX_PIXELS {
            break;
        }
        scale -= 0.01;
    }
    scale.max(1.0)
}

/// Resolve the snapped target canvas size from a UI scale choice (`"1x"`, `"1.5x"`, `"max"`).
pub fn resolve_target_size(width: u32, height: u32, scale_choice: &str) -> (u32, u32) {
    let mid_avail = enhance_scale_fits(width, height, ENHANCE_MID_SCALE);
    let max_s = max_enhance_scale(width, height);
    let floor = if mid_avail { ENHANCE_MID_SCALE } else { 1.0 };
    let max_avail = max_s >= floor * MIN_MEANINGFUL_MAX_SCALE;
    let effective_scale = match scale_choice.trim() {
        "max" if max_avail => max_s,
        "1.5x" if mid_avail => ENHANCE_MID_SCALE,
        _ => 1.0,
    };
    enhance_target_size(width, height, effective_scale)
}

pub fn clamp_magnitude(value: f64) -> f64 {
    if !value.is_finite() {
        return MAGNITUDE_DEFAULT;
    }
    round2(value.clamp(MAGNITUDE_MIN, MAGNITUDE_MAX))
}

/// Map a magnitude (`1.0..=5.0`) to an img2img `(strength, noise)` pair.
pub fn magnitude_to_denoise(magnitude: f64) -> (f64, f64) {
    let m = clamp_magnitude(magnitude);
    let lo_idx = (m.floor() as usize).saturating_sub(1).min(4);
    let hi_idx = (m.ceil() as usize).saturating_sub(1).min(4);
    let t = m - m.floor();
    let (lo_s, lo_n) = MAGNITUDE_TABLE[lo_idx];
    let (hi_s, hi_n) = MAGNITUDE_TABLE[hi_idx];
    (
        round2(lo_s + (hi_s - lo_s) * t),
        round2(lo_n + (hi_n - lo_n) * t),
    )
}

/// Resolve effective `(strength, noise)` from either magnitude or explicit advanced controls.
pub fn resolve_denoise(enhance: &NovelAiEnhance) -> (f64, f64) {
    if enhance.use_advanced {
        let strength = if enhance.strength.is_finite() {
            round2(enhance.strength.clamp(STRENGTH_MIN, STRENGTH_MAX))
        } else {
            0.5
        };
        let noise = if enhance.noise.is_finite() {
            round2(enhance.noise.clamp(NOISE_MIN, NOISE_MAX))
        } else {
            0.0
        };
        (strength, noise)
    } else {
        magnitude_to_denoise(enhance.magnitude)
    }
}

/// Derive a deterministic seed per batch image for the Enhance img2img pass.
pub fn enhance_seed(base_seed: i64, index: usize) -> i64 {
    let modulus = super::MAX_SEED + 1;
    let base = base_seed.rem_euclid(modulus);
    let offset = (index as i64).saturating_add(1).rem_euclid(modulus);
    (base + offset) % modulus
}

/// Build the NovelAI `img2img` Enhance request parameters for a single generated image.
pub fn build_enhance_params(
    resolved: &GenerationParams,
    input_image_b64: String,
    target_w: u32,
    target_h: u32,
    strength: f64,
    noise: f64,
    index: usize,
) -> GenerationParams {
    let mut out = resolved.clone();
    out.mode = "img2img".to_string();
    out.width = target_w;
    out.height = target_h;
    out.batch_size = 1;
    out.seed = enhance_seed(resolved.seed, index);
    out.input_image = Some(input_image_b64);
    out.mask_image = None;
    out.upscale_enabled = false;
    out.save_pre_upscale_image = false;

    if let Some(nai) = out.novelai.as_mut() {
        nai.action = "img2img".to_string();
        nai.strength = strength;
        nai.noise = noise;
        nai.local_post_process = false;
        nai.face_detail = Default::default();
        nai.multi_char_pr = Default::default();
        nai.outpaint_upscale_2x = false;
    }

    out
}

/// Read pixel dimensions from an encoded image buffer without decoding all pixels.
pub fn png_dimensions(png: &[u8]) -> Result<(u32, u32), AppError> {
    let reader = image::ImageReader::new(std::io::Cursor::new(png))
        .with_guessed_format()
        .map_err(|e| AppError::Other(format!("Could not inspect enhanced image format: {e}")))?;
    reader
        .into_dimensions()
        .map_err(|e| AppError::Other(format!("Could not read enhanced image dimensions: {e}")))
}

/// Map a NovelAI Enhance request error into a frontend notification reason key suffix.
pub fn classify_error_reason(err: &AppError) -> &'static str {
    if matches!(err, AppError::ApiError { status: 402, .. })
        || err.to_string().contains("Not enough Anlas")
    {
        "insufficient_anlas"
    } else {
        "run_failed"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::novelai::params::{
        NovelAiCharacter, NovelAiDirectorReference, NovelAiFaceDetail, NovelAiParams, NovelAiVibe,
    };

    fn sample_params() -> GenerationParams {
        GenerationParams {
            mode: "txt2img".into(),
            positive_prompt: "1girl, solo".into(),
            negative_prompt: "lowres".into(),
            checkpoint: "nai-diffusion-4-5-full".into(),
            steps: 28,
            cfg: 5.0,
            seed: 42,
            width: 832,
            height: 1216,
            batch_size: 2,
            upscale_enabled: true,
            upscale_method: ENHANCE_UPSCALE_METHOD.into(),
            novelai: Some(NovelAiParams {
                model: "nai-diffusion-4-5-full".into(),
                effort: "high".into(),
                sampler: "k_euler_ancestral".into(),
                characters: vec![NovelAiCharacter {
                    prompt: "blue eyes".into(),
                    enabled: true,
                    ..Default::default()
                }],
                vibes: vec![NovelAiVibe {
                    encoding: Some("encoded-token".into()),
                    strength: 0.6,
                    ..Default::default()
                }],
                director_references: vec![NovelAiDirectorReference {
                    image: "ref-img".into(),
                    ..Default::default()
                }],
                local_post_process: true,
                face_detail: NovelAiFaceDetail {
                    enabled: true,
                    ..Default::default()
                },
                outpaint_upscale_2x: true,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn is_requested_respects_mode_method_and_special_actions() {
        let mut p = sample_params();
        assert!(is_requested(&p));

        for mode in ["txt2img", "img2img", "outpainting"] {
            p.mode = mode.into();
            assert!(is_requested(&p), "{mode} should allow enhance");
        }
        for mode in ["inpainting", "image_edit", "video"] {
            p.mode = mode.into();
            assert!(!is_requested(&p), "{mode} must skip enhance");
        }
        p.mode = "txt2img".into();

        p.upscale_enabled = false;
        assert!(!is_requested(&p));
        p.upscale_enabled = true;

        for method in ["model", "algorithmic", "seedvr2"] {
            p.upscale_method = method.into();
            assert!(!is_requested(&p), "{method} is not novelai_enhance");
        }
        p.upscale_method = ENHANCE_UPSCALE_METHOD.into();

        for action in [
            crate::novelai::UPSCALE_ACTION,
            crate::novelai::LOCAL_REFINE_ACTION,
            crate::novelai::FACE_DETAIL_ACTION,
        ] {
            p.novelai.as_mut().unwrap().action = action.into();
            assert!(!is_requested(&p), "standalone {action} must skip enhance");
        }

        p.novelai = None;
        assert!(!is_requested(&p));
    }

    #[test]
    fn resolve_target_size_matches_modal_geometry() {
        assert_eq!(resolve_target_size(832, 1216, "1x"), (832, 1216));
        assert_eq!(resolve_target_size(832, 1216, "1.5x"), (1280, 1856));
        let (max_w, max_h) = resolve_target_size(832, 1216, "max");
        assert!(u64::from(max_w) * u64::from(max_h) <= ENHANCE_MAX_PIXELS);
        assert!(max_w > 1280 && max_h > 1856);
        assert_eq!(max_w % 64, 0);
        assert_eq!(max_h % 64, 0);

        // 1536x2048 is already at the 3 MP ceiling, so 1.5x and max fall back to 1x.
        assert_eq!(resolve_target_size(1536, 2048, "1.5x"), (1536, 2048));
        assert_eq!(resolve_target_size(1536, 2048, "max"), (1536, 2048));
    }

    #[test]
    fn magnitude_and_advanced_denoise_resolve_accurately() {
        assert_eq!(magnitude_to_denoise(1.0), (0.3, 0.0));
        assert_eq!(magnitude_to_denoise(2.0), (0.4, 0.0));
        assert_eq!(magnitude_to_denoise(3.0), (0.5, 0.0));
        assert_eq!(magnitude_to_denoise(4.0), (0.6, 0.1));
        assert_eq!(magnitude_to_denoise(5.0), (0.7, 0.2));
        assert_eq!(magnitude_to_denoise(1.25), (0.33, 0.0));
        assert_eq!(magnitude_to_denoise(3.5), (0.55, 0.05));
        assert_eq!(magnitude_to_denoise(-5.0), (0.3, 0.0));
        assert_eq!(magnitude_to_denoise(99.0), (0.7, 0.2));
        assert_eq!(magnitude_to_denoise(f64::NAN), (0.5, 0.0));

        let adv = NovelAiEnhance {
            scale: "1.5x".into(),
            magnitude: 3.0,
            use_advanced: true,
            strength: 1.5,
            noise: -0.2,
        };
        assert_eq!(resolve_denoise(&adv), (0.99, 0.0));

        let adv_nan = NovelAiEnhance {
            use_advanced: true,
            strength: f64::NAN,
            noise: f64::INFINITY,
            ..adv
        };
        assert_eq!(resolve_denoise(&adv_nan), (0.5, 0.0));
    }

    #[test]
    fn enhance_seed_is_deterministic_and_wraps_at_max_seed() {
        assert_eq!(enhance_seed(42, 0), 43);
        assert_eq!(enhance_seed(42, 1), 44);
        assert_eq!(enhance_seed(super::super::MAX_SEED, 0), 0);
        assert_eq!(enhance_seed(-1, 0), 0);
    }

    #[test]
    fn build_enhance_params_preserves_scene_and_strips_downstream_passes() {
        let mut p = sample_params();
        p.mask_image = Some("mask-data".into());
        p.save_pre_upscale_image = true;
        p.novelai.as_mut().unwrap().multi_char_pr.enabled = true;

        let out = build_enhance_params(&p, "base-img".into(), 1280, 1856, 0.55, 0.05, 0);
        assert_eq!(out.mode, "img2img");
        assert_eq!(out.width, 1280);
        assert_eq!(out.height, 1856);
        assert_eq!(out.batch_size, 1);
        assert_eq!(out.seed, 43);
        assert_eq!(out.input_image.as_deref(), Some("base-img"));
        assert!(out.mask_image.is_none());
        assert!(!out.upscale_enabled);
        assert!(!out.save_pre_upscale_image);
        assert_eq!(out.positive_prompt, "1girl, solo");
        assert_eq!(out.negative_prompt, "lowres");

        let nai = out.novelai.as_ref().unwrap();
        assert_eq!(nai.action, "img2img");
        assert_eq!(nai.strength, 0.55);
        assert_eq!(nai.noise, 0.05);
        assert!(!nai.local_post_process);
        assert!(!nai.face_detail.enabled);
        assert!(!nai.multi_char_pr.enabled);
        assert!(!nai.outpaint_upscale_2x);
        assert_eq!(nai.characters.len(), 1);
        assert_eq!(nai.vibes.len(), 1);
        assert_eq!(nai.director_references.len(), 1);
    }

    #[test]
    fn classify_error_reason_detects_insufficient_anlas() {
        let err_402 = AppError::ApiError {
            status: 402,
            message: "Payment required".into(),
        };
        assert_eq!(classify_error_reason(&err_402), "insufficient_anlas");

        let err_msg = AppError::Other("Not enough Anlas for this generation.".into());
        assert_eq!(classify_error_reason(&err_msg), "insufficient_anlas");

        let err_other = AppError::Other("Network timeout".into());
        assert_eq!(classify_error_reason(&err_other), "run_failed");
    }
}
