//! Generation setups the MCP server reuses.
//!
//! The frontend works out a model's family, loaders, text encoder and tuned
//! defaults before it sends `generate`, and none of that can be rebuilt from a
//! filename on the Rust side. So the MCP server never builds a request from
//! scratch: it remembers the last request the owner ran with each model and
//! lets an agent change only what is safe to change (prompt, size, steps, CFG,
//! seed, sampler, LoRAs).
//!
//! Three kinds are remembered, each per model: local txt2img, NovelAI txt2img
//! (keyed by the NovelAI model id) and local Image Edit. img2img and upscale
//! reuse the txt2img setup with the mode changed.
//!
//! Stored in `mcp_setups.json` in the app data directory, without the prompt
//! and without any input image.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};

use crate::comfyui::types::{GenerationParams, LoraParam};

/// Most models remembered; the least recently used one is dropped beyond it.
const MAX_SETUPS: usize = 40;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Setup {
    /// Checkpoint, or diffusion model for split loaders. The lookup key.
    pub model: String,
    pub last_used_ms: u64,
    pub params: GenerationParams,
}

static SETUPS: LazyLock<Mutex<Vec<Setup>>> = LazyLock::new(|| Mutex::new(load()));

fn path() -> Option<std::path::PathBuf> {
    crate::config::app_data_dir().map(|d| d.join("mcp_setups.json"))
}

fn load() -> Vec<Setup> {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn persist(setups: &[Setup]) {
    let Some(path) = path() else { return };
    let Ok(text) = serde_json::to_string(setups) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)) {
        log::warn!("Could not save MCP setups: {e}");
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Mode of an Image Edit setup.
pub const EDIT_MODE: &str = "image_edit";

/// The model a request runs, as the setup key. NovelAI requests are keyed by
/// the NovelAI model id.
pub fn model_key(params: &GenerationParams) -> String {
    if let Some(nai) = &params.novelai {
        return if crate::novelai::models::is_novelai_model(&params.checkpoint) {
            params.checkpoint.clone()
        } else {
            nai.model.clone()
        };
    }
    if params.use_split_model {
        params.diffusion_model.clone().unwrap_or_default()
    } else {
        params.checkpoint.clone()
    }
}

/// Whether a setup runs on NovelAI.
pub fn is_novelai(params: &GenerationParams) -> bool {
    params.novelai.is_some()
}

/// A request reduced to a reusable setup, or `None` when it is not one: plain
/// txt2img (local or NovelAI) and local Image Edit qualify. Paused/resumed
/// runs, NovelAI img2img/inpainting/upscale and every other mode are skipped.
pub fn snapshot(params: &GenerationParams) -> Option<GenerationParams> {
    let mode_ok = match params.mode.as_str() {
        "txt2img" => true,
        EDIT_MODE => params.novelai.is_none(),
        _ => false,
    };
    let nai_ok = params.novelai.as_ref().is_none_or(|nai| {
        matches!(nai.action.as_str(), "" | "generate")
            && !crate::novelai::is_upscale_request(params)
    });
    if !mode_ok
        || !nai_ok
        || params.target_worker.is_some()
        || params.checkpoint.starts_with("comfy-partner:")
        || params.video_comfy_cloud_enabled
        || params.pause_at_step.is_some()
        || !params.resume_stages.is_empty()
        || model_key(params).trim().is_empty()
    {
        return None;
    }
    let mut p = params.clone();
    p.target_worker = None;
    // The prompt and everything tied to it belongs to that one image.
    p.positive_prompt.clear();
    p.positive_segments.clear();
    p.negative_segments.clear();
    p.detail_segments.clear();
    p.positive_regions.clear();
    p.facefix_prompt_override = None;
    p.upscale_positive_prompt = None;
    p.upscale_negative_prompt = None;
    if let Some(mm) = p.moody_moss.as_mut() {
        mm.face_prompt.clear();
        mm.area_prompt.clear();
        mm.area_detail = false;
    }
    // Inputs that point at one particular image (ComfyUI input files).
    p.input_image = None;
    p.mask_image = None;
    p.controlnet = None;
    p.controlnets.clear();
    p.style_transfer_enabled = false;
    p.style_reference_image = None;
    p.style_ref_enabled = false;
    p.style_ref_image = None;
    p.style_ref_image_2 = None;
    p.guide_image_enabled = false;
    p.guide_image = None;
    p.snapref_references.clear();
    p.snapref_two_characters = false;
    if p.snapref_mode == "Mix" {
        p.snapref_mode = "Character & Style".to_string();
    }
    p.edit_reference_images.clear();
    p.resume_edit_image = None;
    p.resume_edit_mask = None;
    p.video_first_frame = None;
    p.video_last_frame = None;
    p.video_ref_images.clear();
    p.video_ref_videos.clear();
    p.video_low_noise_loras.clear();
    p.video_audio_input = None;
    p.video_comfy_cloud_enabled = false;
    p.comfy_partner_quality.clear();
    p.comfy_partner_resolution.clear();
    p.comfy_partner_aspect_ratio.clear();
    p.refine_only = false;
    p.outpaint_top = 0;
    p.outpaint_bottom = 0;
    p.outpaint_left = 0;
    p.outpaint_right = 0;
    p.outpaint_feather = 40;
    if let Some(nai) = p.novelai.as_mut() {
        // Character boxes are that image's cast; vibes and precise
        // references are pictures (and a vibe costs Anlas to encode).
        nai.characters.clear();
        nai.vibes.clear();
        nai.director_references.clear();
        nai.local_positive_prompt = None;
        nai.local_negative_prompt = None;
        nai.face_detail.custom_prompt.clear();
        nai.face_detail.keep_character_reference = false;
        nai.multi_char_pr.enabled = false;
        nai.focused_inpainting = false;
        nai.outpaint_max_resolution = false;
        nai.outpaint_upscale_2x = false;
        nai.action = "generate".into();
        if p.upscale_method == crate::novelai::enhance::ENHANCE_UPSCALE_METHOD {
            p.upscale_enabled = false;
        }
    }
    p.seed = -1;
    Some(p)
}

/// Remember a request the owner just ran. Cheap and best-effort.
pub fn remember(params: &GenerationParams) {
    let Some(snap) = snapshot(params) else {
        return;
    };
    let model = model_key(&snap);
    let mut setups = SETUPS.lock().unwrap();
    setups.retain(|s| !(s.model == model && s.params.mode == snap.mode));
    setups.insert(
        0,
        Setup {
            model,
            last_used_ms: now_ms(),
            params: snap,
        },
    );
    setups.truncate(MAX_SETUPS);
    persist(&setups);
}

pub fn count() -> usize {
    SETUPS.lock().unwrap().len()
}

/// All setups, most recently used first.
pub fn list() -> Vec<Setup> {
    SETUPS.lock().unwrap().clone()
}

fn file_stem(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = match base.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => base,
    };
    stem.to_ascii_lowercase()
}

/// What a lookup is for: a txt2img setup (also used for img2img and upscale)
/// or an Image Edit one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Generate,
    Edit,
}

impl Purpose {
    fn mode(self) -> &'static str {
        match self {
            Self::Generate => "txt2img",
            Self::Edit => EDIT_MODE,
        }
    }

    fn how_to_add(self, model: &str) -> String {
        match self {
            Self::Generate => {
                format!("Generate one txt2img image with '{model}' in MooshieUI to add it.")
            }
            Self::Edit => format!("Run one Image Edit with '{model}' in MooshieUI to add it."),
        }
    }
}

/// Find a setup by model name. `None` picks the most recently used one. The
/// name may be the exact filename, or its file name without folder or
/// extension, case-insensitively; a unique substring also matches.
pub fn find(all: &[Setup], model: Option<&str>, purpose: Purpose) -> Result<Setup, String> {
    let setups: Vec<Setup> = all
        .iter()
        .filter(|s| s.params.mode == purpose.mode())
        .cloned()
        .collect();
    let Some(wanted) = model.map(str::trim).filter(|m| !m.is_empty()) else {
        return setups.first().cloned().ok_or_else(|| match purpose {
            Purpose::Generate => "No saved generation setup yet. Generate one image in MooshieUI (txt2img, local or NovelAI) with the model you want, then try again.".to_string(),
            Purpose::Edit => "No saved Image Edit setup yet. Run one Image Edit in MooshieUI with an edit model (Qwen Image Edit, Flux Kontext, FLUX 3 Klein, MOSS-Image or Anima), then try again.".to_string(),
        });
    };
    let lower = wanted.to_ascii_lowercase();
    let stem = file_stem(wanted);
    let exact = setups
        .iter()
        .find(|s| s.model == wanted)
        .or_else(|| {
            setups
                .iter()
                .find(|s| s.model.to_ascii_lowercase() == lower)
        })
        .or_else(|| setups.iter().find(|s| file_stem(&s.model) == stem));
    if let Some(s) = exact {
        return Ok(s.clone());
    }
    let partial: Vec<&Setup> = setups
        .iter()
        .filter(|s| s.model.to_ascii_lowercase().contains(&lower))
        .collect();
    match partial.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!(
            "No saved setup for '{wanted}'. Models with a setup: {}. {}",
            names(&setups),
            purpose.how_to_add(wanted)
        )),
        many => Err(format!(
            "'{wanted}' matches several models: {}. Use the full name.",
            many.iter()
                .map(|s| s.model.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn names(setups: &[Setup]) -> String {
    if setups.is_empty() {
        return "none".into();
    }
    setups
        .iter()
        .map(|s| s.model.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LoraOverride {
    pub name: String,
    pub strength: Option<f64>,
    pub strength_clip: Option<f64>,
}

/// What an agent may change on top of a setup.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Overrides {
    #[serde(default)]
    pub prompt: String,
    pub negative_prompt: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub steps: Option<u32>,
    pub cfg: Option<f64>,
    pub seed: Option<i64>,
    pub batch_size: Option<u32>,
    pub sampler: Option<String>,
    pub scheduler: Option<String>,
    /// Replaces the setup's LoRAs when present; `[]` removes them all.
    pub loras: Option<Vec<LoraOverride>>,
    /// Ask for a transparent background (models that support it, Ming-Image
    /// Design; ignored by the rest).
    pub transparent_background: Option<bool>,
    /// Enable iterative self-correction review passes (SenseNova U1.6; ignored by others).
    pub self_correction: Option<bool>,
    /// Native ComfyUI v0.50.0 seamless tiling mode (`"off"`, `"both"`, `"x"`, `"y"`).
    pub seamless_tiling: Option<String>,
    pub outpaint_top: Option<u32>,
    pub outpaint_bottom: Option<u32>,
    pub outpaint_left: Option<u32>,
    pub outpaint_right: Option<u32>,
    pub outpaint_feather: Option<u32>,
}

pub const MIN_SIDE: u32 = 256;
pub const MAX_SIDE: u32 = 4096;

/// Snap a side length to a multiple of 16, which every supported family
/// accepts (SD and SDXL need 8, Flux and the DiT families 16).
fn snap_side(v: u32) -> u32 {
    (v.clamp(MIN_SIDE, MAX_SIDE) + 8) / 16 * 16
}

/// NovelAI takes multiples of 64 only.
fn snap_side_nai(v: u32) -> u32 {
    ((v.clamp(MIN_SIDE, MAX_SIDE) + 32) / 64 * 64).max(64)
}

/// The Opus free window: one image of at most a megapixel at 28 steps or
/// fewer. MCP requests to NovelAI must stay inside it, so an assistant can
/// never spend the owner's Anlas.
pub fn check_novelai_free_window(p: &GenerationParams) -> Result<(), String> {
    use crate::novelai::face_pass::{FREE_PIXELS, FREE_STEPS};
    let pixels = u64::from(p.width) * u64::from(p.height);
    if pixels > FREE_PIXELS {
        return Err(format!(
            "{}x{} is over NovelAI's free size (1 megapixel, e.g. 832x1216 or 1024x1024). MCP only makes free NovelAI images, so pick a smaller size.",
            p.width, p.height
        ));
    }
    if p.steps > FREE_STEPS {
        return Err(format!(
            "{} steps is over NovelAI's free limit of {FREE_STEPS}. MCP only makes free NovelAI images.",
            p.steps
        ));
    }
    if p.batch_size > 1 {
        return Err("NovelAI only makes one free image per request, so batch_size must be 1. Call generate_image again for more.".into());
    }
    Ok(())
}

/// The request to run: `base` with the agent's changes applied.
pub fn apply(base: &GenerationParams, o: &Overrides) -> Result<GenerationParams, String> {
    let prompt = o.prompt.trim();
    if prompt.is_empty() {
        return Err("prompt is required".into());
    }
    if prompt.chars().count() > 10_000 {
        return Err("prompt is too long (10000 characters at most)".into());
    }
    let nai = is_novelai(base);
    let snap: fn(u32) -> u32 = if nai { snap_side_nai } else { snap_side };
    let mut p = base.clone();
    if p.mode != EDIT_MODE {
        p.mode = "txt2img".into();
    }
    p.denoise = 1.0;
    p.positive_prompt = prompt.to_string();
    if let Some(neg) = &o.negative_prompt {
        p.negative_prompt = neg.trim().to_string();
    }
    if let Some(w) = o.width {
        p.width = snap(w);
    }
    if let Some(h) = o.height {
        p.height = snap(h);
    }
    if let Some(steps) = o.steps {
        if !(1..=150).contains(&steps) {
            return Err("steps must be between 1 and 150".into());
        }
        p.steps = steps;
    }
    if let Some(cfg) = o.cfg {
        if !(0.0..=30.0).contains(&cfg) {
            return Err("cfg must be between 0 and 30".into());
        }
        p.cfg = cfg;
    }
    p.seed = o.seed.filter(|s| *s >= 0).unwrap_or(-1);
    if let Some(n) = o.batch_size {
        if !(1..=8).contains(&n) {
            return Err("batch_size must be between 1 and 8".into());
        }
        p.batch_size = n;
    }
    let sampler = o
        .sampler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let scheduler = o
        .scheduler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(block) = p.novelai.as_mut() {
        // NovelAI names its own samplers (k_euler_ancestral, k_dpmpp_2m...)
        // and schedules (karras, exponential...).
        if let Some(s) = sampler {
            block.sampler = s.to_string();
        }
        if let Some(s) = scheduler {
            block.noise_schedule = s.to_string();
        }
    } else {
        if let Some(s) = sampler {
            p.sampler_name = s.to_string();
        }
        if let Some(s) = scheduler {
            p.scheduler = s.to_string();
        }
    }
    if let Some(loras) = &o.loras {
        if nai && !loras.is_empty() {
            return Err(
                "NovelAI models don't take LoRAs. Leave loras out for a NovelAI model.".into(),
            );
        }
        if loras.len() > 10 {
            return Err("10 LoRAs at most".into());
        }
        let mut out = Vec::with_capacity(loras.len());
        for l in loras {
            let name = l.name.trim();
            if name.is_empty() {
                return Err("every LoRA needs a name".into());
            }
            let strength = l.strength.unwrap_or(1.0);
            let clip = l.strength_clip.unwrap_or(strength);
            if !(-5.0..=5.0).contains(&strength) || !(-5.0..=5.0).contains(&clip) {
                return Err(format!("LoRA '{name}' strength must be between -5 and 5"));
            }
            out.push(LoraParam {
                name: name.to_string(),
                strength_model: strength,
                strength_clip: clip,
            });
        }
        if !nai {
            p.loras = out;
        }
    }
    if let Some(t) = o.transparent_background {
        p.transparent_background = t;
    }
    if let Some(sc) = o.self_correction {
        p.self_correction = sc;
    }
    if let Some(ref tiling) = o.seamless_tiling {
        let norm = tiling.trim().to_ascii_lowercase();
        if !matches!(norm.as_str(), "off" | "both" | "x" | "y") {
            return Err(format!(
                "invalid seamless_tiling \"{tiling}\": expected \"off\", \"both\", \"x\", or \"y\""
            ));
        }
        p.seamless_tiling = norm;
    }
    for (name, val, target) in [
        ("outpaint_top", o.outpaint_top, &mut p.outpaint_top),
        ("outpaint_bottom", o.outpaint_bottom, &mut p.outpaint_bottom),
        ("outpaint_left", o.outpaint_left, &mut p.outpaint_left),
        ("outpaint_right", o.outpaint_right, &mut p.outpaint_right),
    ] {
        if let Some(px) = val {
            if px > 2048 {
                return Err(format!("{name} must be between 0 and 2048"));
            }
            *target = px;
        }
    }
    if let Some(feather) = o.outpaint_feather {
        if feather > 512 {
            return Err("outpaint_feather must be between 0 and 512".into());
        }
        p.outpaint_feather = feather;
    }
    if let Some(block) = p.novelai.as_mut() {
        // Face crops shrunk into the free window, never paid ones.
        block.face_detail.anlas_policy = "fit_free".into();
        block.multi_char_pr.enabled = false;
    }
    if nai {
        if p.upscale_method == crate::novelai::enhance::ENHANCE_UPSCALE_METHOD {
            p.upscale_enabled = false;
        }
        check_novelai_free_window(&p)?;
    }
    Ok(p)
}

/// The metadata map embedded in a saved image, the same keys the frontend's
/// `buildPngMetadata` writes, so the gallery, "Use these settings" and the
/// gallery index read MCP images like any other.
pub fn image_metadata(params: &GenerationParams, seed: i64) -> HashMap<String, String> {
    let mut m = HashMap::new();
    m.insert("positive_prompt".into(), params.positive_prompt.clone());
    m.insert("negative_prompt".into(), params.negative_prompt.clone());
    m.insert("steps".into(), params.steps.to_string());
    m.insert("sampler".into(), params.sampler_name.clone());
    m.insert("scheduler".into(), params.scheduler.clone());
    m.insert("cfg".into(), params.cfg.to_string());
    m.insert("seed".into(), seed.to_string());
    m.insert("size".into(), format!("{}x{}", params.width, params.height));
    m.insert("model".into(), model_key(params));
    m.insert("vae".into(), params.vae.clone().unwrap_or_default());
    m.insert("mode".into(), params.mode.clone());
    m.insert(
        "date".into(),
        chrono::Local::now().format("%Y-%m-%d").to_string(),
    );
    if !params.loras.is_empty() {
        m.insert(
            "loras".into(),
            params
                .loras
                .iter()
                .map(|l| format!("{}:{:.2}:{:.2}", l.name, l.strength_model, l.strength_clip))
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    if params.output_bit_depth != "8bit" {
        m.insert("bit_depth".into(), params.output_bit_depth.clone());
    }
    if params.upscale_enabled {
        m.insert(
            "upscale_model".into(),
            params.upscale_model.clone().unwrap_or_default(),
        );
        m.insert("upscale_scale".into(), params.upscale_scale.to_string());
        m.insert("upscale_denoise".into(), params.upscale_denoise.to_string());
    }
    m.insert(
        "mooshie_model_architecture".into(),
        params.model_architecture.clone(),
    );
    m.insert("mooshie_source".into(), "mcp".into());
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> GenerationParams {
        GenerationParams {
            mode: "txt2img".into(),
            positive_prompt: "a cat".into(),
            negative_prompt: "blurry".into(),
            checkpoint: "sdxl/illustrious_v2.safetensors".into(),
            sampler_name: "euler".into(),
            scheduler: "normal".into(),
            steps: 28,
            cfg: 5.0,
            seed: 1234,
            width: 832,
            height: 1216,
            batch_size: 1,
            denoise: 1.0,
            output_bit_depth: "8bit".into(),
            ..Default::default()
        }
    }

    fn setup(model: &str) -> Setup {
        Setup {
            model: model.into(),
            last_used_ms: 0,
            params: base(),
        }
    }

    #[test]
    fn snapshot_drops_the_prompt_and_inputs() {
        let mut p = base();
        p.input_image = Some("x.png".into());
        p.style_ref_enabled = true;
        p.style_ref_image_2 = Some("second.png".into());
        p.snapref_two_characters = true;
        p.snapref_mode = "Mix".into();
        p.role_ref_kv_adapter = Some("anima-role-ref-kv-v3.1.safetensors".into());
        p.role_ref_kv_strength = 1.25;
        p.snapref_references = vec![crate::comfyui::types::SnapRefReference {
            image: Some("character.png".into()),
            strength: 1.0,
            role: None,
        }];
        let snap = snapshot(&p).unwrap();
        assert!(snap.positive_prompt.is_empty());
        assert_eq!(snap.negative_prompt, "blurry");
        assert_eq!(snap.input_image, None);
        assert!(!snap.style_ref_enabled);
        assert_eq!(snap.style_ref_image_2, None);
        assert!(snap.snapref_references.is_empty());
        assert!(!snap.snapref_two_characters);
        assert_eq!(snap.snapref_mode, "Character & Style");
        assert_eq!(
            snap.role_ref_kv_adapter.as_deref(),
            Some("anima-role-ref-kv-v3.1.safetensors")
        );
        assert_eq!(snap.role_ref_kv_strength, 1.25);
        assert_eq!(snap.seed, -1);
    }

    fn nai_base() -> GenerationParams {
        let mut p = base();
        p.checkpoint = "nai-diffusion-4-5-full".into();
        p.width = 832;
        p.height = 1216;
        p.novelai = Some(crate::novelai::params::NovelAiParams {
            model: "nai-diffusion-4-5-full".into(),
            action: "generate".into(),
            characters: vec![Default::default()],
            ..Default::default()
        });
        p
    }

    #[test]
    fn novelai_txt2img_is_remembered_without_its_cast() {
        let mut p = nai_base();
        if let Some(mm) = p.moody_moss.as_mut() {
            mm.face_prompt = "x".into();
        }
        p.novelai.as_mut().unwrap().multi_char_pr.enabled = true;
        let snap = snapshot(&p).unwrap();
        assert_eq!(model_key(&snap), "nai-diffusion-4-5-full");
        let nai = snap.novelai.as_ref().unwrap();
        assert!(nai.characters.is_empty());
        assert!(!nai.multi_char_pr.enabled);
        let mut img2img = nai_base();
        img2img.novelai.as_mut().unwrap().action = "img2img".into();
        assert!(snapshot(&img2img).is_none());
    }

    #[test]
    fn moody_moss_prompts_belong_to_one_image() {
        let mut p = base();
        p.moody_moss = Some(crate::comfyui::types::MoodyMossFinish {
            face_detail: true,
            face_prompt: "freckles".into(),
            area_detail: true,
            area_prompt: "hands".into(),
            ..Default::default()
        });
        let snap = snapshot(&p).unwrap();
        let mm = snap.moody_moss.unwrap();
        assert!(mm.face_detail);
        assert!(mm.face_prompt.is_empty());
        assert!(mm.area_prompt.is_empty());
        assert!(!mm.area_detail);
    }

    #[test]
    fn guide_image_belongs_to_one_image() {
        let mut p = base();
        p.guide_image_enabled = true;
        p.guide_image = Some("guide.png".into());
        let snap = snapshot(&p).unwrap();
        assert!(!snap.guide_image_enabled);
        assert!(snap.guide_image.is_none());
    }

    #[test]
    fn image_edit_setups_are_kept_apart_from_txt2img() {
        let mut edit = base();
        edit.mode = EDIT_MODE.into();
        edit.edit_reference_images = vec!["ref.png".into()];
        let snap = snapshot(&edit).unwrap();
        assert!(snap.edit_reference_images.is_empty());
        let setups = vec![
            Setup {
                model: "a.safetensors".into(),
                last_used_ms: 0,
                params: snap,
            },
            setup("b.safetensors"),
        ];
        assert_eq!(
            find(&setups, None, Purpose::Edit).unwrap().model,
            "a.safetensors"
        );
        assert_eq!(
            find(&setups, None, Purpose::Generate).unwrap().model,
            "b.safetensors"
        );
        assert!(find(&setups, Some("b"), Purpose::Edit).is_err());
    }

    #[test]
    fn transparent_background_is_an_override_and_otherwise_kept() {
        let mut base = GenerationParams {
            model_architecture: "mingimage".into(),
            ..Default::default()
        };
        let o = |t: Option<bool>| Overrides {
            prompt: "a logo".into(),
            transparent_background: t,
            ..Default::default()
        };
        assert!(apply(&base, &o(Some(true))).unwrap().transparent_background);
        base.transparent_background = true;
        assert!(apply(&base, &o(None)).unwrap().transparent_background);
        assert!(
            !apply(&base, &o(Some(false)))
                .unwrap()
                .transparent_background
        );
    }

    #[test]
    fn self_correction_is_an_override_and_otherwise_kept() {
        let mut base = GenerationParams {
            model_architecture: "sensenova_u16".into(),
            ..Default::default()
        };
        let o = |sc: Option<bool>| Overrides {
            prompt: "a poster with crisp typography".into(),
            self_correction: sc,
            ..Default::default()
        };
        assert!(apply(&base, &o(Some(true))).unwrap().self_correction);
        base.self_correction = true;
        assert!(apply(&base, &o(None)).unwrap().self_correction);
        assert!(!apply(&base, &o(Some(false))).unwrap().self_correction);
    }

    #[test]
    fn seamless_tiling_is_validated_and_applied_or_kept() {
        let mut base = GenerationParams {
            model_architecture: "flux".into(),
            ..Default::default()
        };
        let o = |tiling: Option<&str>| Overrides {
            prompt: "tileable brick texture".into(),
            seamless_tiling: tiling.map(str::to_string),
            ..Default::default()
        };
        assert_eq!(
            apply(&base, &o(Some("Both"))).unwrap().seamless_tiling,
            "both"
        );
        assert_eq!(apply(&base, &o(Some("x"))).unwrap().seamless_tiling, "x");
        assert_eq!(apply(&base, &o(Some("y"))).unwrap().seamless_tiling, "y");
        base.seamless_tiling = "both".into();
        assert_eq!(apply(&base, &o(None)).unwrap().seamless_tiling, "both");
        assert_eq!(
            apply(&base, &o(Some("off"))).unwrap().seamless_tiling,
            "off"
        );
        assert!(apply(&base, &o(Some("radial"))).is_err());
    }

    #[test]
    fn novelai_stays_inside_the_free_window() {
        let ok = |o: Overrides| apply(&nai_base(), &o);
        let p = || Overrides {
            prompt: "1girl".into(),
            ..Default::default()
        };
        let r = ok(p()).unwrap();
        assert_eq!(
            r.novelai.as_ref().unwrap().face_detail.anlas_policy,
            "fit_free"
        );
        assert!(ok(Overrides {
            width: Some(1216),
            height: Some(1216),
            ..p()
        })
        .is_err());
        assert!(ok(Overrides {
            steps: Some(29),
            ..p()
        })
        .is_err());
        assert!(ok(Overrides {
            batch_size: Some(2),
            ..p()
        })
        .is_err());
        assert!(ok(Overrides {
            loras: Some(vec![LoraOverride {
                name: "x".into(),
                ..Default::default()
            }]),
            ..p()
        })
        .is_err());
        // Sides snap to NovelAI's 64 px grid.
        let r = ok(Overrides {
            width: Some(1000),
            height: Some(1000),
            ..p()
        })
        .unwrap();
        assert_eq!((r.width, r.height), (1024, 1024));
        // Samplers go to the NovelAI block.
        let r = ok(Overrides {
            sampler: Some("k_dpmpp_2m".into()),
            ..p()
        })
        .unwrap();
        assert_eq!(r.novelai.unwrap().sampler, "k_dpmpp_2m");
    }

    #[test]
    fn only_plain_txt2img_is_remembered() {
        let mut p = base();
        p.mode = "img2img".into();
        assert!(snapshot(&p).is_none());
        let mut p = base();
        p.pause_at_step = Some(10);
        assert!(snapshot(&p).is_none());
        let mut p = base();
        p.checkpoint.clear();
        assert!(snapshot(&p).is_none());
    }

    #[test]
    fn split_models_are_keyed_by_the_diffusion_model() {
        let mut p = base();
        p.use_split_model = true;
        p.diffusion_model = Some("flux2_klein.safetensors".into());
        assert_eq!(model_key(&p), "flux2_klein.safetensors");
    }

    #[test]
    fn find_matches_names_loosely_but_not_ambiguously() {
        let setups = vec![
            setup("sdxl/illustrious_v2.safetensors"),
            setup("anima_preview.safetensors"),
            setup("anima_final.safetensors"),
        ];
        assert_eq!(
            find(&setups, None, Purpose::Generate).unwrap().model,
            setups[0].model
        );
        assert_eq!(
            find(&setups, Some("illustrious_v2"), Purpose::Generate)
                .unwrap()
                .model,
            setups[0].model
        );
        assert_eq!(
            find(&setups, Some("ANIMA_FINAL.safetensors"), Purpose::Generate)
                .unwrap()
                .model,
            setups[2].model
        );
        assert_eq!(
            find(&setups, Some("illus"), Purpose::Generate)
                .unwrap()
                .model,
            setups[0].model
        );
        assert!(find(&setups, Some("anima"), Purpose::Generate)
            .unwrap_err()
            .contains("several"));
        assert!(find(&setups, Some("pony"), Purpose::Generate).is_err());
        assert!(find(&[], None, Purpose::Generate).is_err());
    }

    #[test]
    fn apply_changes_only_what_was_asked() {
        let o = Overrides {
            prompt: "  a dog  ".into(),
            width: Some(1000),
            seed: Some(-5),
            ..Default::default()
        };
        let p = apply(&base(), &o).unwrap();
        assert_eq!(p.positive_prompt, "a dog");
        assert_eq!(p.negative_prompt, "blurry");
        assert_eq!(p.width, 1008);
        assert_eq!(p.height, 1216);
        assert_eq!(p.steps, 28);
        assert_eq!(p.seed, -1);
    }

    #[test]
    fn apply_rejects_bad_values() {
        let bad = |o: Overrides| apply(&base(), &o).is_err();
        assert!(bad(Overrides::default()));
        let p = || Overrides {
            prompt: "x".into(),
            ..Default::default()
        };
        assert!(bad(Overrides {
            steps: Some(0),
            ..p()
        }));
        assert!(bad(Overrides {
            cfg: Some(31.0),
            ..p()
        }));
        assert!(bad(Overrides {
            batch_size: Some(9),
            ..p()
        }));
        assert!(bad(Overrides {
            loras: Some(vec![LoraOverride::default()]),
            ..p()
        }));
        assert!(bad(Overrides {
            outpaint_left: Some(2049),
            ..p()
        }));
        assert!(bad(Overrides {
            outpaint_feather: Some(513),
            ..p()
        }));
    }

    #[test]
    fn outpaint_overrides_validate_and_apply() {
        let p = apply(
            &base(),
            &Overrides {
                prompt: "extend landscape".into(),
                outpaint_top: Some(64),
                outpaint_bottom: Some(128),
                outpaint_left: Some(256),
                outpaint_right: Some(256),
                outpaint_feather: Some(48),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(p.outpaint_top, 64);
        assert_eq!(p.outpaint_bottom, 128);
        assert_eq!(p.outpaint_left, 256);
        assert_eq!(p.outpaint_right, 256);
        assert_eq!(p.outpaint_feather, 48);

        let mut outpaint_run = p.clone();
        outpaint_run.mode = "outpainting".into();
        assert!(snapshot(&outpaint_run).is_none());
    }

    #[test]
    fn snapshot_clears_outpaint_workflow_flags() {
        let mut p = base();
        p.checkpoint = "nai-diffusion-4-5-full".into();
        let mut nai = crate::novelai::params::NovelAiParams::default();
        nai.focused_inpainting = true;
        nai.outpaint_max_resolution = true;
        nai.outpaint_upscale_2x = true;
        nai.face_detail.keep_character_reference = true;
        p.novelai = Some(nai);
        let snap = snapshot(&p).expect("txt2img snapshot");
        let snapped_nai = snap.novelai.expect("novelai params");
        assert!(!snapped_nai.focused_inpainting);
        assert!(!snapped_nai.outpaint_max_resolution);
        assert!(!snapped_nai.outpaint_upscale_2x);
        assert!(!snapped_nai.face_detail.keep_character_reference);

        for action in ["face_detail", "local_refine"] {
            let mut action_run = p.clone();
            action_run.novelai.as_mut().unwrap().action = action.into();
            assert!(snapshot(&action_run).is_none());
        }
    }

    #[test]
    fn sides_snap_to_sixteen_within_bounds() {
        assert_eq!(snap_side(1), MIN_SIDE);
        assert_eq!(snap_side(100_000), MAX_SIDE);
        assert_eq!(snap_side(1024), 1024);
        assert_eq!(snap_side(1031), 1024);
        assert_eq!(snap_side(1033), 1040);
    }

    #[test]
    fn lora_clip_strength_defaults_to_model_strength() {
        let o = Overrides {
            prompt: "x".into(),
            loras: Some(vec![LoraOverride {
                name: "style.safetensors".into(),
                strength: Some(0.7),
                strength_clip: None,
            }]),
            ..Default::default()
        };
        let p = apply(&base(), &o).unwrap();
        assert_eq!(p.loras.len(), 1);
        assert_eq!(p.loras[0].strength_clip, 0.7);
    }

    #[test]
    fn metadata_uses_the_frontend_keys() {
        let m = image_metadata(&base(), 42);
        assert_eq!(m["positive_prompt"], "a cat");
        assert_eq!(m["seed"], "42");
        assert_eq!(m["size"], "832x1216");
        assert_eq!(m["model"], "sdxl/illustrious_v2.safetensors");
        assert_eq!(m["mooshie_source"], "mcp");
    }

    #[test]
    fn snapshot_rejects_comfy_partner_and_cloud_video() {
        let mut partner = base();
        partner.checkpoint = "comfy-partner:nano-banana-2.1".into();
        assert!(snapshot(&partner).is_none());

        let mut cloud_vid = base();
        cloud_vid.video_comfy_cloud_enabled = true;
        assert!(snapshot(&cloud_vid).is_none());
    }

    #[test]
    fn snapshot_clears_video_ref_videos_and_controlnets() {
        let mut p = base();
        p.video_ref_images = vec!["char.png".into()];
        p.video_ref_videos = vec!["source.mp4".into()];
        p.video_audio_input = Some("voice.wav".into());
        p.controlnets = vec![crate::comfyui::types::ControlNetParam {
            enabled: true,
            preset: Some("canny".into()),
            controlnet_model: Some("canny.safetensors".into()),
            image: Some("edge.png".into()),
            preprocessor: None,
            strength: 0.8,
            start_percent: 0.0,
            end_percent: 1.0,
        }];
        let snap = snapshot(&p).expect("txt2img snapshot");
        assert!(snap.video_ref_images.is_empty());
        assert!(snap.video_ref_videos.is_empty());
        assert!(snap.video_audio_input.is_none());
        assert!(snap.controlnets.is_empty());
    }

    #[test]
    fn snapshot_and_apply_disable_novelai_enhance_refiner() {
        let mut p = nai_base();
        p.upscale_enabled = true;
        p.upscale_method = crate::novelai::enhance::ENHANCE_UPSCALE_METHOD.into();
        let snap = snapshot(&p).expect("txt2img snapshot");
        assert!(!snap.upscale_enabled);

        let applied = apply(
            &p,
            &Overrides {
                prompt: "1girl".into(),
                ..Default::default()
            },
        )
        .expect("apply disables novelai_enhance");
        assert!(!applied.upscale_enabled);
    }
}
