//! The NovelAI face detailer's pure logic: crop geometry, the free-window
//! rule, the face prompt, and the feathered composite.
//!
//! Everything here is deliberately free of I/O so it can be unit tested, which
//! matters more than usual: every mistake in this file is paid for in Anlas or
//! in a visibly wrong face, and neither shows up in a compile error.
//!
//! The geometry is a port of `MooshieFaceDetailer.process` in
//! `comfyui/mooshie_nodes.py`. The two must agree, because the panel's sliders
//! drive both engines and a user switching between them expects the same crop.

use std::collections::{HashMap, HashSet};

use image::RgbaImage;

use crate::novelai::params::{NovelAiCharacter, NovelAiFaceDetail};
use crate::templates::face_detect::{DetectedRegion, FaceBox};

/// The Opus free window's pixel ceiling.
///
/// Mirrors `novelAiOpusCovers` in `src/lib/utils/novelaiCost.ts`, which is the
/// frontend's copy of the same rule. The runtime decision (downscale, or warn
/// and bill) happens here, so the constants have to exist on both sides; the
/// test below pins them so a change to one is a change to a named number
/// rather than a silent divergence.
pub const FREE_PIXELS: u64 = 1_048_576;

/// The free window's step ceiling. A crop asking for more is billed in full,
/// so the request clamps to this rather than honouring a higher panel value.
pub const FREE_STEPS: u32 = 28;

/// NovelAI's dimension grid.
const DIMENSION_STEP: u32 = 64;

/// Framing that is always appended and never derived for face detectors.
///
/// The point of the whole prompt exercise is that a face crop must not be
/// conditioned on full-body composition, so the one thing the prompt is
/// allowed to assert unconditionally is that it *is* a face crop.
pub const FRAMING_ANCHOR: &[&str] = &["portrait", "close-up", "face focus"];

/// Pick the trailing framing anchor from the selected detector weight name so
/// hand/eye/person detectors are not told to paint faces over non-face crops.
pub fn framing_anchor_for_detector(detector_model: &str) -> &'static [&'static str] {
    let lower = detector_model.to_ascii_lowercase();
    if lower.contains("hand") {
        &["detailed hands", "fingers", "close-up"]
    } else if lower.contains("eye") {
        &["detailed eyes", "close-up", "eye focus"]
    } else if lower.contains("person") || lower.contains("body") {
        &["detailed", "high quality"]
    } else {
        FRAMING_ANCHOR
    }
}

/// True when an unpadded detection already fills at least `max_face_ratio` of
/// the image's short side and repainting at `<= 1024` px would blur detail.
pub fn should_skip_large_face(
    face: &FaceBox,
    image_w: u32,
    image_h: u32,
    max_face_ratio: f64,
) -> bool {
    if max_face_ratio <= 0.0 || !max_face_ratio.is_finite() {
        return false;
    }
    let short_side = image_w.min(image_h);
    if short_side == 0 {
        return false;
    }
    let face_long = face.width().max(face.height()).max(0) as f64;
    face_long / f64::from(short_side) >= max_face_ratio
}

/// Tagger output that describes a defect rather than the face.
///
/// The crop is being re-rendered because it looks wrong, so any tag the tagger
/// reads off that wrongness would ask NovelAI to reproduce it.
const DEFECT_TAGS: &[&str] = &[
    "blurry",
    "blurry_background",
    "blurry_foreground",
    "depth_of_field",
    "lowres",
    "jpeg_artifacts",
    "bad_anatomy",
    "bad_hands",
    "artist_name",
    "watermark",
    "signature",
    "web_address",
    "censored",
    "mosaic_censoring",
];

/// Style tags that the tagger often hallucinates on weak/pale face crops; dropped
/// unless the user's own prompt explicitly asks for that medium or style.
const CONDITIONAL_STYLE_TAGS: &[&str] = &[
    "3d",
    "realistic",
    "photorealistic",
    "monochrome",
    "greyscale",
    "grayscale",
    "sketch",
];

/// Medium, style, and lighting descriptors from the main prompt worth carrying
/// onto every face crop so the repainted face keeps the image's look.
const STYLE_MEDIUM_TAGS: &[&str] = &[
    "monochrome",
    "greyscale",
    "grayscale",
    "sketch",
    "watercolor",
    "watercolor_(medium)",
    "oil_painting_(medium)",
    "traditional_media",
    "cel_shading",
    "retro_artstyle",
    "1980s_(style)",
    "1990s_(style)",
    "pixel_art",
    "lineart",
    "chromatic_aberration",
    "backlighting",
    "dramatic_lighting",
    "rim_lighting",
    "chiaroscuro",
    "flat_color",
    "anime_coloring",
    "painterly",
    "sepia",
    "3d",
    "realistic",
    "photorealistic",
    "impressionism",
    "gouache_(medium)",
    "ink_(medium)",
    "pencil_(medium)",
    "marker_(medium)",
    "pastel_(medium)",
    "high_contrast",
    "soft_lighting",
    "neon_lights",
];

/// Round down onto NovelAI's grid, never below one full step.
fn snap_down(px: u32) -> u32 {
    (px / DIMENSION_STEP).max(1) * DIMENSION_STEP
}

/// Round to the nearest grid step, never below one full step.
fn snap_nearest(px: u32) -> u32 {
    ((px + DIMENSION_STEP / 2) / DIMENSION_STEP).max(1) * DIMENSION_STEP
}

/// Where a face is cut from, and what size it is sent at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropPlan {
    /// Source rectangle in the base image.
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// The size the crop is sent to NovelAI at. Multiples of 64, because
    /// NovelAI rejects anything else.
    pub req_w: u32,
    pub req_h: u32,
}

impl CropPlan {
    pub fn request_pixels(&self) -> u64 {
        u64::from(self.req_w) * u64::from(self.req_h)
    }

    /// Does this crop fit the Opus free window at the given step count?
    pub fn is_free(&self, steps: u32) -> bool {
        fits_free_window(self.req_w, self.req_h, steps, 1)
    }
}

/// The free window: one sample, at most a megapixel, at most 28 steps.
///
/// All three have to hold. A crop that satisfies two of them is billed exactly
/// like one that satisfies none.
pub fn fits_free_window(width: u32, height: u32, steps: u32, n_samples: u32) -> bool {
    u64::from(width) * u64::from(height) <= FREE_PIXELS && steps <= FREE_STEPS && n_samples <= 1
}

/// Shrink a request onto the free window, keeping the aspect ratio.
///
/// The uniform factor is `sqrt(free / pixels)`, and snapping *down* after it
/// can only remove pixels, so the result is inside the window by construction.
/// The loop is a backstop for the degenerate case where one side has already
/// bottomed out at a single grid step.
fn fit_into_free_window(width: u32, height: u32) -> (u32, u32) {
    let pixels = u64::from(width) * u64::from(height);
    if pixels <= FREE_PIXELS {
        return (width, height);
    }
    let factor = (FREE_PIXELS as f64 / pixels as f64).sqrt();
    let mut w = snap_down((f64::from(width) * factor) as u32);
    let mut h = snap_down((f64::from(height) * factor) as u32);
    while u64::from(w) * u64::from(h) > FREE_PIXELS && (w > DIMENSION_STEP || h > DIMENSION_STEP) {
        if w >= h {
            w = w.saturating_sub(DIMENSION_STEP).max(DIMENSION_STEP);
        } else {
            h = h.saturating_sub(DIMENSION_STEP).max(DIMENSION_STEP);
        }
    }
    (w, h)
}

/// Work out the crop rectangle and the request size for one face.
///
/// `None` means the face is not worth detailing: a crop under 8 px on a side
/// carries no detail to improve and would only cost a round trip.
///
/// Requests fit within 1024x1024, including under `allow_paid`. The original
/// crop rectangle is retained for resizing and compositing the result back.
/// `fit_free` additionally applies the Opus pixel limit.
pub fn plan_crop(
    face: &FaceBox,
    image_w: u32,
    image_h: u32,
    padding: f64,
    guide_size: u32,
    fit_free: bool,
) -> Option<CropPlan> {
    if image_w == 0 || image_h == 0 {
        return None;
    }
    let bw = face.width() as f64;
    let bh = face.height() as f64;
    if bw <= 0.0 || bh <= 0.0 {
        return None;
    }

    let cx = (face.x1 + face.x2) as f64 / 2.0;
    let cy = (face.y1 + face.y2) as f64 / 2.0;
    // A square window around the box's centre, like the Python node: a face
    // box is tight around the features, and img2img needs the jaw, hair line
    // and neck around them or it repaints a head that does not fit its body.
    let size = bw.max(bh) * padding.max(1.0);

    let x1 = (cx - size / 2.0).floor().max(0.0) as u32;
    let y1 = (cy - size / 2.0).floor().max(0.0) as u32;
    let x2 = (cx + size / 2.0).ceil().clamp(0.0, f64::from(image_w)) as u32;
    let y2 = (cy + size / 2.0).ceil().clamp(0.0, f64::from(image_h)) as u32;

    let w = x2.saturating_sub(x1);
    let h = y2.saturating_sub(y1);
    if w < 8 || h < 8 {
        return None;
    }

    // Scale the long side to `guide_size`. This deliberately runs in both
    // directions: a small face is enlarged so NovelAI has pixels to work with,
    // a large one is reduced. Clamp imported settings too: allowing paid
    // steps must not turn a close-up face into a larger request.
    let guide_size = guide_size.clamp(DIMENSION_STEP, 1024);
    let scale = f64::from(guide_size) / f64::from(w.max(h));
    let req_w = snap_nearest((f64::from(w) * scale).round() as u32);
    let req_h = snap_nearest((f64::from(h) * scale).round() as u32);
    let (req_w, req_h) = if fit_free {
        fit_into_free_window(req_w, req_h)
    } else {
        (req_w, req_h)
    };

    Some(CropPlan {
        x: x1,
        y: y1,
        w,
        h,
        req_w,
        req_h,
    })
}

/// Which character box, if any, this face belongs to.
///
/// Only meaningful with `use_coords`: without it NovelAI places characters
/// itself and the stored centres say nothing about where they landed. Returns
/// the character prompt, which is already an isolated per-character identity
/// description and so is exactly the right shape to condition a face on.
pub fn nearest_character<'a>(
    characters: &'a [NovelAiCharacter],
    use_coords: bool,
    plan: &CropPlan,
    image_w: u32,
    image_h: u32,
) -> Option<&'a NovelAiCharacter> {
    if !use_coords || image_w == 0 || image_h == 0 {
        return None;
    }
    let fx = (f64::from(plan.x) + f64::from(plan.w) / 2.0) / f64::from(image_w);
    let fy = (f64::from(plan.y) + f64::from(plan.h) / 2.0) / f64::from(image_h);

    characters
        .iter()
        .filter(|c| c.enabled && !c.prompt.trim().is_empty())
        .min_by(|a, b| {
            let d = |c: &NovelAiCharacter| (c.center.x - fx).powi(2) + (c.center.y - fy).powi(2);
            d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// Match active characters onto detected face/region boxes (`region_idx -> char_idx`).
///
/// A single active character always claims every face even when `use_coords` is
/// off ("AI's Choice"). Multi-character prompts use 1-to-1 Hungarian assignment
/// against coordinates (`use_coords = true`) or cropped tagger cues + gender
/// signals (`use_coords = false`).
pub fn match_characters_to_faces(
    characters: &[NovelAiCharacter],
    use_coords: bool,
    regions: &[DetectedRegion],
    det_tags: &[Vec<String>],
    image_w: u32,
    image_h: u32,
) -> HashMap<usize, usize> {
    let mut out = HashMap::new();
    if regions.is_empty() {
        return out;
    }
    let active: Vec<(usize, &NovelAiCharacter)> = characters
        .iter()
        .enumerate()
        .filter(|(_, c)| c.enabled && !c.prompt.trim().is_empty())
        .collect();
    if active.is_empty() {
        return out;
    }
    if active.len() == 1 {
        let char_idx = active[0].0;
        for reg_idx in 0..regions.len() {
            out.insert(reg_idx, char_idx);
        }
        return out;
    }

    let assigned = crate::novelai::char_pr_pass::assign_regions_to_characters(
        &active, regions, det_tags, use_coords, image_w, image_h,
    );
    for (char_idx, reg_idx) in assigned {
        out.insert(reg_idx, char_idx);
    }
    out
}

/// Merge a matched character's undesired content into the base negative prompt.
pub fn merge_negative_prompts(base_neg: &str, char_neg: Option<&str>) -> String {
    let Some(extra) = char_neg.map(str::trim).filter(|s| !s.is_empty()) else {
        return base_neg.to_string();
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for item in base_neg.split(',').chain(extra.split(',')) {
        let trimmed = item.trim();
        let key = canonical(trimmed);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out.join(", ")
}
/// Which sources actually fed the prompt. Logged, and asserted on in tests:
/// the one outcome that must never happen is the base prompt reaching a face
/// crop whole, which is the live hazard in the local `facefix` chain today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FacePromptTier {
    /// The user's own text, verbatim.
    Custom,
    /// The framing anchor alone.
    Generic,
    /// Prompt identity plus tagger attributes.
    Merged,
    /// The tagger only: the prompt had nothing face-relevant in it.
    TaggerOnly,
    /// Prompt identity only: no tagger, or it found nothing usable.
    IdentityOnly,
    /// Nothing was available. The anchor still holds the framing.
    AnchorOnly,
}

/// Canonical form used for de-duplication: NovelAI and the tagger disagree on
/// spaces versus underscores for the same tag.
fn canonical(tag: &str) -> String {
    tag.trim().to_lowercase().replace(' ', "_")
}

/// Strip outer ComfyUI `(tag:1.1)` / `[tag]` / `{tag}` and NovelAI
/// `weight::tag::` wrappers while keeping qualifiers like `watercolor (medium)`
/// intact.
fn unwrap_prompt_item(raw: &str) -> &str {
    let mut s = raw.trim();
    loop {
        let prev = s;
        if s.ends_with("::") {
            let body = &s[..s.len() - 2];
            if let Some(pos) = body.find("::") {
                let prefix = body[..pos].trim();
                if prefix.is_empty() || prefix.parse::<f32>().is_ok() {
                    s = body[pos + 2..].trim();
                }
            }
        }
        if s.len() >= 2 {
            let bytes = s.as_bytes();
            let pair = (bytes[0], bytes[s.len() - 1]);
            if matches!(pair, (b'(', b')') | (b'[', b']') | (b'{', b'}')) {
                let inner = s[1..s.len() - 1].trim();
                if matches!(pair, (b'(', b')') | (b'[', b']')) {
                    if let Some(idx) = inner.rfind(':') {
                        if idx > 0 && inner[idx + 1..].trim().parse::<f32>().is_ok() {
                            s = inner[..idx].trim_end();
                            continue;
                        }
                    }
                }
                s = inner;
                continue;
            }
        }
        if s == prev {
            break;
        }
    }
    s
}

fn is_corpus_artist(token: &str) -> bool {
    let c = crate::prompt_assistant::grounding::corpus();
    let canon = crate::prompt_assistant::grounding::normalize(token);
    if canon.is_empty() {
        return false;
    }
    c.artists.contains(&canon)
        || c.alias_to_canonical
            .get(&canon)
            .is_some_and(|resolved| c.artists.contains(resolved))
}

/// Pull explicit `artist:` tags, bare artist names from the Danbooru corpus,
/// `@artist` / `by artist` forms, and style/medium/lighting descriptors back out
/// of the prompt so crops retain the render's style without full-scene leakage.
fn style_and_artist_items(prompt: &str) -> Vec<String> {
    let c = crate::prompt_assistant::grounding::corpus();
    prompt
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .filter(|item| {
            let clean = unwrap_prompt_item(item);
            if clean.is_empty() {
                return false;
            }
            let lower = clean.to_ascii_lowercase();
            if lower.starts_with("artist:") {
                return true;
            }
            if let Some(rest) = clean.strip_prefix('@') {
                return is_corpus_artist(rest);
            }
            if let Some(rest) = lower.strip_prefix("by ") {
                return is_corpus_artist(rest);
            }
            let canon = crate::prompt_assistant::grounding::normalize(clean);
            if canon.is_empty() {
                return false;
            }
            if STYLE_MEDIUM_TAGS.contains(&canon.as_str()) {
                return true;
            }
            !c.tags.contains_key(&canon) && is_corpus_artist(clean)
        })
        .map(str::to_string)
        .collect()
}

/// Keep only tagger output that belongs on a face crop.
///
/// [`DEFECT_TAGS`] strips repair targets (`blurry`, `lowres`, etc.), while
/// [`CONDITIONAL_STYLE_TAGS`] strips medium/style hallucinations (`3d`,
/// `monochrome`, `sketch`) unless the user's own prompt explicitly requests them.
fn usable_tagger_tags(tags: &[String], base_prompt: &str) -> Vec<String> {
    let prompt_canonicals: HashSet<String> = base_prompt
        .split(',')
        .map(|item| canonical(unwrap_prompt_item(item)))
        .filter(|key| !key.is_empty())
        .collect();

    tags.iter()
        .filter(|tag| !tag.trim().is_empty())
        .filter(|tag| {
            let canon = canonical(tag);
            if DEFECT_TAGS.contains(&canon.as_str()) {
                return false;
            }
            if CONDITIONAL_STYLE_TAGS.contains(&canon.as_str()) {
                return prompt_canonicals.contains(&canon);
            }
            true
        })
        .map(|tag| tag.trim().replace('_', " "))
        .collect()
}

/// Build the prompt one crop is rendered with, choosing the trailing anchor from
/// `detector_model`.
pub fn build_face_prompt_for_detector(
    detail: &NovelAiFaceDetail,
    base_prompt: &str,
    character_prompt: Option<&str>,
    tagger_tags: &[String],
    detector_model: &str,
) -> (String, FacePromptTier) {
    let mode = detail.prompt_mode.trim().to_lowercase();
    let anchor = framing_anchor_for_detector(detector_model);

    if mode == "custom" {
        let custom = detail.custom_prompt.trim();
        if !custom.is_empty() {
            return (custom.to_string(), FacePromptTier::Custom);
        }
        // An empty custom prompt is a half-configured panel, not a request to
        // fall back to the user's scene prompt.
        return (join_unique(&[], &[], anchor), FacePromptTier::Generic);
    }
    if mode == "generic" {
        return (join_unique(&[], &[], anchor), FacePromptTier::Generic);
    }

    // `auto`. Identity comes from the character box when the face maps to one,
    // because that text describes one person rather than the whole scene.
    let identity_source = character_prompt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(base_prompt);
    let identity = crate::prompt_assistant::grounding::extract_face_tags(identity_source);
    let mut identity_items: Vec<String> = style_and_artist_items(base_prompt);
    identity_items.extend(
        identity
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    );
    let tagger_items = usable_tagger_tags(tagger_tags, base_prompt);

    let tier = match (identity_items.is_empty(), tagger_items.is_empty()) {
        (false, false) => FacePromptTier::Merged,
        (true, false) => FacePromptTier::TaggerOnly,
        (false, true) => FacePromptTier::IdentityOnly,
        (true, true) => FacePromptTier::AnchorOnly,
    };
    (join_unique(&identity_items, &tagger_items, anchor), tier)
}

/// Build the prompt one face crop is rendered with.
///
/// `character_prompt` is the matching character box when there is one;
/// `tagger_tags` are the names the WD tagger read off this crop, still in
/// their underscore form. Neither is required: the fallback chain degrades to
/// the framing anchor alone rather than ever reaching for the full prompt.
pub fn build_face_prompt(
    detail: &NovelAiFaceDetail,
    base_prompt: &str,
    character_prompt: Option<&str>,
    tagger_tags: &[String],
) -> (String, FacePromptTier) {
    build_face_prompt_for_detector(
        detail,
        base_prompt,
        character_prompt,
        tagger_tags,
        &detail.detector_model,
    )
}

/// Join identity, tagger and anchor into one prompt, first occurrence winning.
///
/// Order is deliberate: identity first because NovelAI weights early tokens
/// more heavily, the anchor last because it only has to be present.
fn join_unique(identity: &[String], tagger: &[String], anchor: &[&str]) -> String {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for item in identity
        .iter()
        .map(String::as_str)
        .chain(tagger.iter().map(String::as_str))
        .chain(anchor.iter().copied())
    {
        let key = canonical(item);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        out.push(item.trim().to_string());
    }
    out.join(", ")
}

/// How wide the feather ramp is for an unmasked square crop.
///
/// The floor of a sixth of the short side is what hides NovelAI's slight
/// colour shift at low strength: a 20 px feather on a 1024 px crop is a hard
/// edge by comparison.
pub fn feather_extent(w: u32, h: u32, feather: u32) -> u32 {
    let requested = feather.max(w.min(h) / 6);
    requested.min(w.min(h) / 3)
}

/// Feather extent when a segmentation mask already isolates the silhouette.
pub fn feather_extent_masked(w: u32, h: u32, feather: u32) -> u32 {
    feather.max(12).min(w.min(h) / 3)
}

/// One axis of the separable blend mask: 1.0 in the middle, a raised cosine
/// falling to 0 at interior edges while preserving canvas-boundary edges at 1.0.
fn boundary_ramp(len: u32, feather: u32, fade_start: bool, fade_end: bool) -> Vec<f32> {
    let len_usize = len as usize;
    let mut v = vec![1.0f32; len_usize];
    let f = (feather as usize).min(len_usize / 2);
    if f == 0 || (!fade_start && !fade_end) {
        return v;
    }
    for i in 0..f {
        // `linspace(0, pi, f)`: both endpoints included so interior boundaries reach 0.0.
        let t = if f == 1 {
            0.0
        } else {
            std::f32::consts::PI * i as f32 / (f - 1) as f32
        };
        let value = 0.5 * (1.0 - t.cos());
        if fade_start {
            v[i] = value;
        }
        if fade_end {
            v[len_usize - 1 - i] = v[len_usize - 1 - i].min(value);
        }
    }
    v
}

#[cfg(test)]
fn ramp_vector(len: u32, feather: u32) -> Vec<f32> {
    boundary_ramp(len, feather, true, true)
}

/// Match repainted crop RGB exposure and colour tone to the base image over the
/// transition ring so low-strength seams blend without haloing.
pub fn match_crop_color(
    base: &RgbaImage,
    patch: &mut RgbaImage,
    plan: &CropPlan,
    mask_alpha: Option<&[f32]>,
) {
    let w = plan
        .w
        .min(patch.width())
        .min(base.width().saturating_sub(plan.x));
    let h = plan
        .h
        .min(patch.height())
        .min(base.height().saturating_sub(plan.y));
    if w == 0 || h == 0 {
        return;
    }

    let mut samples_b: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let mut samples_p: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];

    if let Some(mask) = mask_alpha {
        for y in 0..h {
            let row_offset = (y as usize) * (plan.w as usize);
            for x in 0..w {
                let a = mask.get(row_offset + x as usize).copied().unwrap_or(0.0);
                if (0.05..=0.6).contains(&a) {
                    let bpx = base.get_pixel(plan.x + x, plan.y + y).0;
                    if bpx[3] < 250 {
                        continue;
                    }
                    let ppx = patch.get_pixel(x, y).0;
                    for c in 0..3 {
                        samples_b[c].push(f64::from(bpx[c]));
                        samples_p[c].push(f64::from(ppx[c]));
                    }
                }
            }
        }
    }

    if samples_b[0].len() < 16 {
        for c in 0..3 {
            samples_b[c].clear();
            samples_p[c].clear();
        }
        let bx = (w / 7).max(2).min(w / 2);
        let by = (h / 7).max(2).min(h / 2);
        for y in 0..h {
            for x in 0..w {
                if x < bx || x >= w - bx || y < by || y >= h - by {
                    let bpx = base.get_pixel(plan.x + x, plan.y + y).0;
                    if bpx[3] < 250 {
                        continue;
                    }
                    let ppx = patch.get_pixel(x, y).0;
                    for c in 0..3 {
                        samples_b[c].push(f64::from(bpx[c]));
                        samples_p[c].push(f64::from(ppx[c]));
                    }
                }
            }
        }
    }

    let n = samples_b[0].len();
    if n < 4 {
        return;
    }

    let mut gains = [1.0f64; 3];
    let mut biases = [0.0f64; 3];
    for c in 0..3 {
        let nf = n as f64;
        let mean_b = samples_b[c].iter().sum::<f64>() / nf;
        let mean_p = samples_p[c].iter().sum::<f64>() / nf;
        let var_b = samples_b[c]
            .iter()
            .map(|&v| {
                let d = v - mean_b;
                d * d
            })
            .sum::<f64>()
            / nf;
        let var_p = samples_p[c]
            .iter()
            .map(|&v| {
                let d = v - mean_p;
                d * d
            })
            .sum::<f64>()
            / nf;
        let std_b = var_b.sqrt();
        let std_p = var_p.sqrt();
        let gain = if std_p > 1.0 {
            (std_b / std_p).clamp(0.8, 1.25)
        } else {
            1.0
        };
        let bias = (mean_b - gain * mean_p).clamp(-24.0, 24.0);
        gains[c] = gain;
        biases[c] = bias;
    }

    for y in 0..h {
        for x in 0..w {
            let px = patch.get_pixel_mut(x, y);
            for c in 0..3 {
                let adjusted = f64::from(px.0[c]) * gains[c] + biases[c];
                px.0[c] = adjusted.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Paste a rendered face back over its source rectangle, optionally masked by a
/// segmentation alpha map and toned via transition-ring colour matching.
pub fn composite_face_masked(
    base: &mut RgbaImage,
    patch: &RgbaImage,
    plan: &CropPlan,
    mask_alpha: Option<&[f32]>,
    feather: u32,
    color_match: bool,
) {
    let w = plan
        .w
        .min(patch.width())
        .min(base.width().saturating_sub(plan.x));
    let h = plan
        .h
        .min(patch.height())
        .min(base.height().saturating_sub(plan.y));
    if w == 0 || h == 0 {
        return;
    }

    let mut adjusted_storage;
    let src_patch = if color_match {
        adjusted_storage = patch.clone();
        match_crop_color(base, &mut adjusted_storage, plan, mask_alpha);
        &adjusted_storage
    } else {
        patch
    };

    let extent = if mask_alpha.is_some() {
        feather_extent_masked(w, h, feather)
    } else {
        feather_extent(w, h, feather)
    };
    let fade_left = plan.x > 0;
    let fade_right = plan.x.saturating_add(w) < base.width();
    let fade_top = plan.y > 0;
    let fade_bottom = plan.y.saturating_add(h) < base.height();

    let vertical = boundary_ramp(h, extent, fade_top, fade_bottom);
    let horizontal = boundary_ramp(w, extent, fade_left, fade_right);

    for y in 0..h {
        let vy = vertical[y as usize];
        let row_offset = (y as usize) * (plan.w as usize);
        for x in 0..w {
            let border_alpha = vy * horizontal[x as usize];
            let mask = mask_alpha
                .and_then(|m| m.get(row_offset + x as usize).copied())
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let alpha = border_alpha * mask;
            if alpha <= 0.0 {
                continue;
            }
            let src = src_patch.get_pixel(x, y).0;
            let dst = base.get_pixel_mut(plan.x + x, plan.y + y);
            for c in 0..3 {
                let blended = f32::from(src[c]) * alpha + f32::from(dst.0[c]) * (1.0 - alpha);
                dst.0[c] = blended.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Paste a rendered face back over its source rectangle.
///
/// `patch` must already be the crop's pixel size. The blend is done in pixel
/// space rather than with a NovelAI mask on purpose: NovelAI's masks are hard
/// and effectively latent-resolution, and infill would switch the request to
/// the model's inpainting variant, which on some V5 models is a different
/// model entirely.
pub fn composite_face(base: &mut RgbaImage, patch: &RgbaImage, plan: &CropPlan, feather: u32) {
    composite_face_masked(base, patch, plan, None, feather, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::novelai::params::NovelAiCoord;

    fn face(x1: i64, y1: i64, x2: i64, y2: i64) -> FaceBox {
        FaceBox {
            x1,
            y1,
            x2,
            y2,
            confidence: 0.9,
        }
    }

    fn detail(mode: &str) -> NovelAiFaceDetail {
        NovelAiFaceDetail {
            prompt_mode: mode.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn the_free_window_constants_match_the_frontend_rule() {
        // Mirrors `novelAiOpusCovers` in src/lib/utils/novelaiCost.ts.
        assert_eq!(FREE_PIXELS, 1024 * 1024);
        assert_eq!(FREE_STEPS, 28);
        assert!(fits_free_window(1024, 1024, 28, 1));
        assert!(!fits_free_window(1088, 1024, 28, 1));
        assert!(!fits_free_window(1024, 1024, 29, 1));
        assert!(!fits_free_window(1024, 1024, 28, 2));
    }

    #[test]
    fn a_centred_face_is_padded_and_scaled_to_the_guide_size() {
        // A 200 px box at 1.5 padding is a 300 px square window.
        let plan = plan_crop(&face(400, 400, 600, 600), 1024, 1024, 1.5, 1024, true).unwrap();
        assert_eq!((plan.x, plan.y), (350, 350));
        assert_eq!((plan.w, plan.h), (300, 300));
        assert_eq!((plan.req_w, plan.req_h), (1024, 1024));
        assert!(plan.is_free(28));
    }

    #[test]
    fn an_edge_face_is_clamped_to_the_image_and_stays_rectangular() {
        let plan = plan_crop(&face(0, 0, 200, 200), 1024, 1024, 1.5, 1024, true).unwrap();
        assert_eq!((plan.x, plan.y), (0, 0));
        // The window would start at -50, so the crop is short on one side.
        assert_eq!((plan.w, plan.h), (250, 250));
        assert!(plan.is_free(28));
    }

    #[test]
    fn a_tiny_face_is_upscaled_rather_than_sent_at_its_own_size() {
        let plan = plan_crop(&face(100, 100, 140, 140), 1024, 1024, 1.5, 1024, true).unwrap();
        assert_eq!((plan.w, plan.h), (60, 60));
        assert_eq!((plan.req_w, plan.req_h), (1024, 1024));
    }

    #[test]
    fn a_face_under_eight_pixels_is_skipped() {
        assert!(plan_crop(&face(10, 10, 14, 14), 1024, 1024, 1.5, 1024, true).is_none());
    }

    #[test]
    fn an_upscaled_image_stays_inside_the_free_window_under_fit_free() {
        // 1664x2432 (a 2x upscale of 832x1216) with a 730 px face: the natural
        // crop is 1095 px, which would be billed.
        let plan = plan_crop(&face(400, 400, 1130, 1130), 1664, 2432, 1.5, 1536, true).unwrap();
        assert!(
            plan.request_pixels() <= FREE_PIXELS,
            "requested {}x{}",
            plan.req_w,
            plan.req_h
        );
        assert_eq!(plan.req_w % 64, 0);
        assert_eq!(plan.req_h % 64, 0);
        assert!(plan.is_free(28));
    }

    #[test]
    fn oversized_faces_keep_the_source_rectangle_but_cap_both_request_dimensions() {
        for fit_free in [true, false] {
            for guide_size in [1024, 1536, u32::MAX] {
                let plan = plan_crop(
                    &face(400, 400, 1600, 1600),
                    2048,
                    2048,
                    1.5,
                    guide_size,
                    fit_free,
                )
                .unwrap();
                assert_eq!((plan.x, plan.y, plan.w, plan.h), (100, 100, 1800, 1800));
                assert_eq!((plan.req_w, plan.req_h), (1024, 1024));
                assert!(plan.is_free(28));
            }
        }
    }

    #[test]
    fn oversized_edge_crops_preserve_aspect_ratio_on_the_request_grid() {
        for fit_free in [true, false] {
            let plan = plan_crop(&face(0, 0, 512, 2048), 512, 2048, 1.0, 2048, fit_free).unwrap();
            assert_eq!((plan.w, plan.h), (512, 2048));
            assert_eq!((plan.req_w, plan.req_h), (256, 1024));
        }
    }

    #[test]
    fn a_lower_guide_size_still_controls_the_face_request() {
        let plan = plan_crop(&face(400, 400, 1600, 1600), 2048, 2048, 1.5, 768, false).unwrap();
        assert_eq!((plan.w, plan.h), (1800, 1800));
        assert_eq!((plan.req_w, plan.req_h), (768, 768));
    }

    #[test]
    fn a_face_maps_to_the_nearest_enabled_character() {
        let characters = vec![
            NovelAiCharacter {
                prompt: "left girl".into(),
                center: NovelAiCoord { x: 0.25, y: 0.3 },
                enabled: true,
                ..Default::default()
            },
            NovelAiCharacter {
                prompt: "right girl".into(),
                center: NovelAiCoord { x: 0.75, y: 0.3 },
                enabled: true,
                ..Default::default()
            },
            NovelAiCharacter {
                prompt: "disabled girl".into(),
                center: NovelAiCoord { x: 0.76, y: 0.3 },
                enabled: false,
                ..Default::default()
            },
        ];
        let plan = plan_crop(&face(700, 200, 900, 400), 1024, 1024, 1.5, 1024, true).unwrap();
        let matched = nearest_character(&characters, true, &plan, 1024, 1024).unwrap();
        assert_eq!(matched.prompt, "right girl");

        // Without `use_coords` the stored centres say nothing about the render.
        assert!(nearest_character(&characters, false, &plan, 1024, 1024).is_none());
    }

    #[test]
    fn auto_merges_prompt_identity_with_tagger_tags_and_the_anchor() {
        let (prompt, tier) = build_face_prompt(
            &detail("auto"),
            "artist:wlop, 1girl, blue hair, red eyes, full body, standing, city street, night",
            None,
            &["smile".into(), "blush".into(), "blurry".into()],
        );
        assert_eq!(tier, FacePromptTier::Merged);
        assert!(prompt.starts_with("artist:wlop"), "got: {prompt}");
        for kept in ["1girl", "blue hair", "red eyes", "smile", "blush"] {
            assert!(prompt.contains(kept), "{kept} missing from: {prompt}");
        }
        for dropped in ["full body", "standing", "city street", "blurry"] {
            assert!(!prompt.contains(dropped), "{dropped} leaked into: {prompt}");
        }
        assert!(
            prompt.ends_with("portrait, close-up, face focus"),
            "got: {prompt}"
        );
    }

    #[test]
    fn auto_never_falls_back_to_the_whole_prompt() {
        // Nothing face-relevant, no tagger: the anchor is all that is left.
        let (prompt, tier) = build_face_prompt(
            &detail("auto"),
            "cowboy shot, standing, city street, night, rain",
            None,
            &[],
        );
        assert_eq!(tier, FacePromptTier::AnchorOnly);
        assert_eq!(prompt, "portrait, close-up, face focus");
    }

    #[test]
    fn the_character_box_wins_over_the_scene_prompt_for_identity() {
        let (prompt, _) = build_face_prompt(
            &detail("auto"),
            "2girls, blue hair, city street",
            Some("1girl, green eyes, twintails"),
            &[],
        );
        assert!(prompt.contains("green eyes"), "got: {prompt}");
        assert!(!prompt.contains("blue hair"), "got: {prompt}");
    }

    #[test]
    fn the_tagger_alone_still_produces_a_face_prompt() {
        let (prompt, tier) = build_face_prompt(
            &detail("auto"),
            "city street",
            None,
            &["closed_eyes".into()],
        );
        assert_eq!(tier, FacePromptTier::TaggerOnly);
        assert!(prompt.starts_with("closed eyes"), "got: {prompt}");
    }

    #[test]
    fn generic_and_empty_custom_both_reduce_to_the_anchor() {
        let (prompt, tier) = build_face_prompt(&detail("generic"), "1girl, blue hair", None, &[]);
        assert_eq!(tier, FacePromptTier::Generic);
        assert_eq!(prompt, "portrait, close-up, face focus");

        let (prompt, tier) = build_face_prompt(&detail("custom"), "1girl, blue hair", None, &[]);
        assert_eq!(tier, FacePromptTier::Generic);
        assert_eq!(prompt, "portrait, close-up, face focus");
    }

    #[test]
    fn custom_text_is_used_verbatim() {
        let mut d = detail("custom");
        d.custom_prompt = "  perfect face, detailed eyes  ".into();
        let (prompt, tier) = build_face_prompt(&d, "1girl, blue hair", None, &["smile".into()]);
        assert_eq!(tier, FacePromptTier::Custom);
        assert_eq!(prompt, "perfect face, detailed eyes");
    }

    #[test]
    fn the_feather_ramp_runs_from_zero_to_one_and_back() {
        let v = ramp_vector(100, 10);
        assert_eq!(v[0], 0.0);
        assert_eq!(v[99], 0.0);
        assert_eq!(v[50], 1.0);
        assert!(v[5] > 0.0 && v[5] < 1.0);
        // Symmetric, and monotonic through the ramp.
        assert!((v[3] - v[96]).abs() < 1e-6);
        assert!(v[3] < v[7]);
    }

    #[test]
    fn the_feather_floor_scales_with_the_crop() {
        // A 20 px feather on a 600 px crop is a hard edge, so the floor wins.
        assert_eq!(feather_extent(600, 600, 20), 100);
        // ...but it never eats more than a third of the crop.
        assert_eq!(feather_extent(30, 30, 20), 10);
    }

    #[test]
    fn compositing_replaces_the_centre_and_leaves_the_border_alone() {
        let mut base = RgbaImage::from_pixel(200, 200, image::Rgba([0, 0, 0, 255]));
        let patch = RgbaImage::from_pixel(100, 100, image::Rgba([255, 255, 255, 255]));
        let plan = CropPlan {
            x: 50,
            y: 50,
            w: 100,
            h: 100,
            req_w: 1024,
            req_h: 1024,
        };
        composite_face(&mut base, &patch, &plan, 10);

        assert_eq!(base.get_pixel(100, 100).0[0], 255, "centre is the new face");
        assert_eq!(
            base.get_pixel(50, 50).0[0],
            0,
            "the crop's corner is unchanged"
        );
        assert_eq!(
            base.get_pixel(10, 10).0[0],
            0,
            "outside the crop is unchanged"
        );
        let edge = base.get_pixel(53, 100).0[0];
        assert!(edge > 0 && edge < 255, "the seam is blended, got {edge}");
    }

    #[test]
    fn compositing_stays_inside_the_image() {
        let mut base = RgbaImage::from_pixel(120, 120, image::Rgba([0, 0, 0, 255]));
        let patch = RgbaImage::from_pixel(100, 100, image::Rgba([255, 255, 255, 255]));
        let plan = CropPlan {
            x: 80,
            y: 80,
            w: 100,
            h: 100,
            req_w: 1024,
            req_h: 1024,
        };
        // Would run 60 px past the edge; must clip rather than panic.
        composite_face(&mut base, &patch, &plan, 10);
    }

    #[test]
    fn bare_artist_and_style_tags_are_preserved_without_scene_leakage() {
        let (prompt, tier) = build_face_prompt(
            &detail("auto"),
            "1.2::watercolor (medium)::, @wlop, dramatic lighting, 1girl, blue hair, city street, standing",
            None,
            &["smile".into()],
        );
        assert_eq!(tier, FacePromptTier::Merged);
        assert!(
            prompt.contains("watercolor (medium)"),
            "style lost: {prompt}"
        );
        assert!(
            prompt.contains("dramatic lighting"),
            "lighting lost: {prompt}"
        );
        assert!(prompt.contains("1girl"), "identity lost: {prompt}");
        assert!(prompt.contains("blue hair"), "identity lost: {prompt}");
        assert!(!prompt.contains("city street"), "scene leaked: {prompt}");
        assert!(!prompt.contains("standing"), "pose leaked: {prompt}");
    }

    #[test]
    fn conditional_style_tags_are_suppressed_unless_prompt_asks_for_them() {
        let (clean, _) = build_face_prompt(
            &detail("auto"),
            "1girl, red eyes",
            None,
            &["monochrome".into(), "3d".into(), "smile".into()],
        );
        assert!(
            !clean.contains("monochrome"),
            "hallucinated style kept: {clean}"
        );
        assert!(!clean.contains("3d"), "hallucinated style kept: {clean}");
        assert!(clean.contains("smile"), "face tag dropped: {clean}");

        let (explicit, _) = build_face_prompt(
            &detail("auto"),
            "monochrome, 1girl, red eyes",
            None,
            &["monochrome".into(), "3d".into(), "smile".into()],
        );
        assert!(
            explicit.contains("monochrome"),
            "explicit style dropped: {explicit}"
        );
        assert!(!explicit.contains("3d"), "unasked style leaked: {explicit}");
    }

    #[test]
    fn detector_aware_anchors_adapt_for_hands_eyes_and_person() {
        let (hand_p, _) =
            build_face_prompt_for_detector(&detail("generic"), "", None, &[], "hand_yolov8s.pt");
        assert_eq!(hand_p, "detailed hands, fingers, close-up");

        let (eye_p, _) =
            build_face_prompt_for_detector(&detail("generic"), "", None, &[], "eye_mesh_v2.pt");
        assert_eq!(eye_p, "detailed eyes, close-up, eye focus");

        let (person_p, _) = build_face_prompt_for_detector(
            &detail("generic"),
            "",
            None,
            &[],
            "person_yolov8m-seg.pt",
        );
        assert_eq!(person_p, "detailed, high quality");
    }

    #[test]
    fn large_faces_respect_max_face_ratio() {
        let big = face(100, 100, 800, 800); // 700px on 1000x1000 = 0.7
        assert!(!should_skip_large_face(&big, 1000, 1000, 0.0));
        assert!(should_skip_large_face(&big, 1000, 1000, 0.65));
        assert!(!should_skip_large_face(&big, 1000, 1000, 0.8));
    }

    #[test]
    fn match_characters_to_faces_assigns_single_and_disambiguates_multi() {
        let regions = vec![
            DetectedRegion {
                bbox: face(100, 100, 300, 300),
                mask_png: None,
            },
            DetectedRegion {
                bbox: face(700, 100, 900, 300),
                mask_png: None,
            },
        ];
        // Single active character claims every face even with `use_coords = false`.
        let one_char = vec![NovelAiCharacter {
            prompt: "1girl, blue hair".into(),
            enabled: true,
            ..Default::default()
        }];
        let single_map = match_characters_to_faces(&one_char, false, &regions, &[], 1000, 1000);
        assert_eq!(single_map.get(&0), Some(&0));
        assert_eq!(single_map.get(&1), Some(&0));

        // Two characters without `use_coords`: tagger cues match boy vs girl.
        let two_chars = vec![
            NovelAiCharacter {
                prompt: "1boy, blonde hair".into(),
                enabled: true,
                ..Default::default()
            },
            NovelAiCharacter {
                prompt: "1girl, black hair".into(),
                enabled: true,
                ..Default::default()
            },
        ];
        let det_tags = vec![
            vec!["1girl".into(), "black_hair".into()],
            vec!["1boy".into(), "blonde_hair".into()],
        ];
        let multi_map =
            match_characters_to_faces(&two_chars, false, &regions, &det_tags, 1000, 1000);
        assert_eq!(multi_map.get(&0), Some(&1));
        assert_eq!(multi_map.get(&1), Some(&0));
    }

    #[test]
    fn merge_negative_prompts_deduplicates_preserving_order() {
        let merged = merge_negative_prompts(
            "lowres, blurry, bad eyes",
            Some("bad_eyes, monochrome, ugly"),
        );
        assert_eq!(merged, "lowres, blurry, bad eyes, monochrome, ugly");
        assert_eq!(merge_negative_prompts("lowres", None), "lowres");
    }

    #[test]
    fn color_match_and_masked_composite_keep_canvas_edges_and_reduce_shift() {
        let mut base = RgbaImage::from_pixel(100, 100, image::Rgba([100, 100, 100, 255]));
        let mut patch = RgbaImage::from_pixel(40, 40, image::Rgba([140, 140, 140, 255]));
        let plan = CropPlan {
            x: 0,
            y: 30,
            w: 40,
            h: 40,
            req_w: 1024,
            req_h: 1024,
        };
        match_crop_color(&base, &mut patch, &plan, None);
        assert!(
            patch.get_pixel(20, 20).0[0] < 130,
            "expected downward shift, got {}",
            patch.get_pixel(20, 20).0[0]
        );

        let bright_patch = RgbaImage::from_pixel(40, 40, image::Rgba([200, 200, 200, 255]));
        let mask = vec![1.0f32; 40 * 40];
        composite_face_masked(&mut base, &bright_patch, &plan, Some(&mask), 10, false);
        // `plan.x == 0` touches the left canvas border, so the border edge stays painted.
        assert_eq!(base.get_pixel(0, 50).0[0], 200);
        // Interior right edge (`x == 39`) is away from the canvas edge, so it fades to base.
        assert_eq!(base.get_pixel(39, 50).0[0], 100);
    }
}
