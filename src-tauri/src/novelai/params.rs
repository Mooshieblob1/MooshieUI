//! Frontend-facing NovelAI parameters.
//!
//! These arrive nested under `GenerationParams::novelai` so the NovelAI-only
//! surface never pollutes the ComfyUI parameter set. Everything here is plain
//! data with no `tauri` dependency, so it compiles in both the desktop and
//! server builds.

use serde::{Deserialize, Serialize};

/// A character position, normalised to the 0..1 coordinate space the API
/// expects. Since V5 the UI places characters freely on the canvas, so any
/// value in range is valid; the 5x5 grid helper below survives because the
/// grid's cell centres live in the same space, which is what keeps positions
/// saved by the old grid picker loading unchanged.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct NovelAiCoord {
    pub x: f64,
    pub y: f64,
}

impl Default for NovelAiCoord {
    fn default() -> Self {
        Self { x: 0.5, y: 0.5 }
    }
}

impl NovelAiCoord {
    /// Convert a zero-based 5x5 grid cell into NovelAI's normalised centre.
    ///
    /// NovelAI's grid uses cell centres, so column 0 maps to 0.1 and column 4
    /// to 0.9. Out-of-range cells clamp rather than error: a malformed client
    /// should place the character in the middle, not fail a paid generation.
    pub fn from_grid(col: i32, row: i32) -> Self {
        let clamp = |v: i32| v.clamp(0, 4) as f64;
        Self {
            x: (clamp(col) * 2.0 + 1.0) / 10.0,
            y: (clamp(row) * 2.0 + 1.0) / 10.0,
        }
    }
}

/// One character prompt, matching NovelAI's per-character caption slots.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NovelAiCharacter {
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub negative_prompt: String,
    /// Canvas position. Only sent when `use_coords` is on for the generation.
    #[serde(default)]
    pub center: NovelAiCoord,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// A vibe-transfer reference.
///
/// `encoding` is a cached `.naiv4vibe` payload; when present no encode is
/// charged. `image` is the raw base64 PNG used the first time a vibe is
/// encoded, which costs 2 Anlas on V4 and later.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NovelAiVibe {
    #[serde(default)]
    pub encoding: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default = "default_vibe_strength")]
    pub strength: f64,
    #[serde(default = "default_information_extracted")]
    pub information_extracted: f64,
    /// Model the `encoding` was minted for.
    ///
    /// A token is only good for the model and the extraction level it was
    /// made with, so these two travel with it and a change to either forces
    /// a fresh encode. The client persists all three and sends them back,
    /// which is what keeps a restart from paying for the same vibe twice.
    #[serde(default)]
    pub encoded_model: Option<String>,
    #[serde(default)]
    pub encoded_information_extracted: Option<f64>,
}

/// A Precise Reference (`director_reference_*`) entry (V4.5 and V5).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovelAiDirectorReference {
    /// Base64 PNG at whatever size the user picked. `reference_canvas`
    /// prepares it according to the model (`letterbox` on V4.5, 97-bucket
    /// cover-crop on V5) while the payload is built; the output canvas is
    /// unaffected.
    #[serde(default)]
    pub image: String,
    /// What to take from the reference: `"character"`, `"character_mainoutfit"`,
    /// `"style"`, `"costume"`, `"character&style"`, or `"character&style_anyoutfit"`.
    #[serde(default = "default_reference_description")]
    pub description: String,
    #[serde(default = "default_reference_strength")]
    pub strength: f64,
    /// How closely the result tracks the reference. Reaches NovelAI inverted,
    /// as `director_reference_secondary_strength_values`, which is the form
    /// their own client sends. V5 removed the Fidelity slider and pins this
    /// to 1.0 (`0.0` secondary strength).
    #[serde(default = "default_reference_fidelity")]
    pub fidelity: f64,
    /// Whether this entry is included when generating. Disabled entries stay
    /// in the UI with their settings without being sent or billed.
    #[serde(default = "default_reference_enabled")]
    pub enabled: bool,
    /// Optional 0-based index into `NovelAiParams::characters` when
    /// multi-character Precise Reference isolation is active. `None` means global.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_character_index: Option<usize>,
    /// Normalized 0..1 horizontal center on the combined multi-character sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_x: Option<f64>,
    /// Normalized 0..1 vertical center on the combined multi-character sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_y: Option<f64>,
    /// Relative size fraction (`0.20..1.35`) on the combined multi-character sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_scale: Option<f64>,
}

impl Default for NovelAiDirectorReference {
    fn default() -> Self {
        Self {
            image: String::new(),
            description: default_reference_description(),
            strength: default_reference_strength(),
            fidelity: default_reference_fidelity(),
            enabled: default_reference_enabled(),
            target_character_index: None,
            sheet_x: None,
            sheet_y: None,
            sheet_scale: None,
        }
    }
}

/// Experimental multi-character Precise Reference isolation settings.
///
/// Supports stitching targeted character references onto a single spatial
/// layout sheet (`"sheet"`), running isolated per-character `img2img` passes
/// (`"passes"`), or combining both (`"hybrid"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovelAiMultiCharPr {
    #[serde(default)]
    pub enabled: bool,
    /// `"sheet"`, `"passes"`, or `"hybrid"`. Unknown values fall back to `"sheet"`.
    #[serde(default = "default_multi_char_strategy")]
    pub strategy: String,
    /// Automatically segment opaque character references onto transparent
    /// cutouts before placing them on the combined sheet.
    #[serde(default = "default_true")]
    pub sheet_cutout: bool,
    /// `"yolo"` or `"coords"`.
    #[serde(default = "default_multi_char_locator")]
    pub locator: String,
    /// YOLO weight in `models/ultralytics`.
    #[serde(default = "default_multi_char_detector")]
    pub detector_model: String,
    /// Minimum detection confidence.
    #[serde(default = "default_multi_char_threshold")]
    pub threshold: f64,
    /// Bounding box expansion factor around detected person regions.
    #[serde(default = "default_multi_char_padding")]
    pub padding: f64,
    /// img2img denoise strength for each isolated character pass.
    #[serde(default = "default_multi_char_strength")]
    pub strength: f64,
    /// Composite feather radius in pixels.
    #[serde(default = "default_multi_char_feather")]
    pub feather: u32,
    /// `"fit_free"` caps each isolated crop at 1 MP and 28 steps;
    /// `"allow_paid"` keeps the main step count.
    #[serde(default = "default_anlas_policy")]
    pub anlas_policy: String,
}

impl Default for NovelAiMultiCharPr {
    fn default() -> Self {
        Self {
            enabled: false,
            strategy: default_multi_char_strategy(),
            sheet_cutout: true,
            locator: default_multi_char_locator(),
            detector_model: default_multi_char_detector(),
            threshold: default_multi_char_threshold(),
            padding: default_multi_char_padding(),
            strength: default_multi_char_strength(),
            feather: default_multi_char_feather(),
            anlas_policy: default_anlas_policy(),
        }
    }
}

impl NovelAiMultiCharPr {
    fn normalized_strategy(&self) -> &str {
        if self.strategy.eq_ignore_ascii_case("passes") {
            "passes"
        } else if self.strategy.eq_ignore_ascii_case("hybrid") {
            "hybrid"
        } else {
            "sheet"
        }
    }

    pub fn is_sheet_only(&self) -> bool {
        self.normalized_strategy() == "sheet"
    }

    pub fn uses_sheet(&self) -> bool {
        matches!(self.normalized_strategy(), "sheet" | "hybrid")
    }

    pub fn uses_passes(&self) -> bool {
        matches!(self.normalized_strategy(), "passes" | "hybrid")
    }

    /// Crops are kept inside the Opus 1 MP / 28-step free base window.
    pub fn fits_free_window(&self) -> bool {
        !self.anlas_policy.eq_ignore_ascii_case("allow_paid")
    }
}

/// The NovelAI-mode face detailer block.
///
/// Detection is always local YOLO inside ComfyUI; `detailer_engine` picks who
/// repaints the crop. `novelai` sends each face back to NovelAI as img2img,
/// which keeps the style of the base render; `local` hands off to the existing
/// ComfyUI face-fix chain, which needs [`NovelAiParams::local_checkpoint`].
///
/// This block deliberately does not reuse the top-level `facefix_*` fields.
/// Those belong to the local-mode FaceFix panel, which is hidden in NovelAI
/// mode, so their persisted values would arm a pass the user cannot see.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovelAiFaceDetail {
    #[serde(default)]
    pub enabled: bool,
    /// `novelai` or `local`.
    #[serde(default = "default_detailer_engine")]
    pub detailer_engine: String,
    /// YOLO weight in `models/ultralytics`.
    #[serde(default = "default_face_detector")]
    pub detector_model: String,
    /// Minimum detection confidence.
    #[serde(default = "default_face_threshold")]
    pub threshold: f64,
    /// Crop side as a multiple of the bounding box's long side.
    #[serde(default = "default_face_padding")]
    pub padding: f64,
    /// 0 means every detection.
    #[serde(default = "default_face_max_faces")]
    pub max_faces: u32,
    /// Long side the crop is scaled to before repainting; capped at 1024 on NovelAI.
    #[serde(default = "default_face_guide_size")]
    pub guide_size: u32,
    /// img2img strength for the crop pass.
    #[serde(default = "default_face_strength")]
    pub strength: f64,
    /// Steps for the crop pass. Clamped to 28 on the NovelAI engine so a free
    /// pass does not silently become a paid one. The frontend tracks the main
    /// steps slider into this field until the user moves the detailer one (see
    /// `steps_linked` in `NovelAiFaceDetail`, which is UI-only state), so what
    /// arrives here is always a concrete step count.
    #[serde(default = "default_face_steps")]
    pub steps: u32,
    /// Composite feather in pixels. The effective value is at least a sixth of
    /// the crop's short side.
    #[serde(default = "default_face_feather")]
    pub feather: u32,
    /// `auto`, `generic` or `custom`.
    #[serde(default = "default_face_prompt_mode")]
    pub prompt_mode: String,
    /// Used verbatim when `prompt_mode` is `custom`.
    #[serde(default)]
    pub custom_prompt: String,
    /// `fit_free` caps request pixels/steps at the Opus window;
    /// `allow_paid` allows the requested steps above that window.
    #[serde(default = "default_anlas_policy")]
    pub anlas_policy: String,
    /// General-tag confidence floor for the tagger run on the crop. Higher
    /// than the interrogator default on purpose: a wrong tag read off a
    /// malformed face gets painted in confidently.
    #[serde(default = "default_tagger_threshold")]
    pub tagger_threshold: f64,
    /// Composite using the detector's segmentation mask (soft ellipse fallback
    /// for bbox-only detectors) instead of a padded square.
    #[serde(default = "default_true")]
    pub use_seg_mask: bool,
    /// Match the repainted crop's RGB mean/std to the original crop border ring
    /// before blending.
    #[serde(default = "default_true")]
    pub color_match: bool,
    /// Skip faces whose unpadded box covers at least this fraction of the
    /// image's short side (`0.0` repaints every detected face).
    #[serde(default)]
    pub max_face_ratio: f64,
    /// `img2img` (full padded crop) or `infill` (segmentation-masked inpaint,
    /// falling back to `img2img` on V5 Curated which lacks native inpainting).
    #[serde(default = "default_face_repaint_mode")]
    pub repaint_mode: String,
    /// Preserve enabled character Precise References on face crops (costume/style-only
    /// refs and vibes are always stripped).
    #[serde(default)]
    pub keep_character_reference: bool,
    /// `high` or `medium` (when supported by the active NovelAI model and no
    /// active Precise References override it).
    #[serde(default = "default_effort")]
    pub effort: String,
    /// Suppress NovelAI Variety+ (`skip_cfg_above_sigma`) on face crops.
    #[serde(default = "default_true")]
    pub disable_variety_plus: bool,
}

impl Default for NovelAiFaceDetail {
    fn default() -> Self {
        Self {
            enabled: false,
            detailer_engine: default_detailer_engine(),
            detector_model: default_face_detector(),
            threshold: default_face_threshold(),
            padding: default_face_padding(),
            max_faces: default_face_max_faces(),
            guide_size: default_face_guide_size(),
            strength: default_face_strength(),
            steps: default_face_steps(),
            feather: default_face_feather(),
            prompt_mode: default_face_prompt_mode(),
            custom_prompt: String::new(),
            anlas_policy: default_anlas_policy(),
            tagger_threshold: default_tagger_threshold(),
            use_seg_mask: true,
            color_match: true,
            max_face_ratio: 0.0,
            repaint_mode: default_face_repaint_mode(),
            keep_character_reference: false,
            effort: default_effort(),
            disable_variety_plus: true,
        }
    }
}

impl NovelAiFaceDetail {
    /// The face is repainted by NovelAI rather than a local checkpoint.
    pub fn uses_novelai_engine(&self) -> bool {
        !self.detailer_engine.eq_ignore_ascii_case("local")
    }

    /// The pass is on and hands off to the local ComfyUI chain.
    pub fn uses_local_engine(&self) -> bool {
        self.enabled && !self.uses_novelai_engine()
    }

    /// Crops are shrunk to stay inside the Opus free window.
    pub fn fits_free_window(&self) -> bool {
        !self.anlas_policy.eq_ignore_ascii_case("allow_paid")
    }
}

/// The NovelAI-only half of a generation request.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NovelAiParams {
    /// NovelAI model id, e.g. `nai-diffusion-4-5-full`.
    pub model: String,
    /// `generate`, `img2img` or `infill`. Defaults to `generate`.
    #[serde(default = "default_action")]
    pub action: String,
    /// `high` or `medium`, NovelAI's effort toggle. Medium swaps in V5 Full's
    /// distilled checkpoint, which costs about 40% less and fixes the steps,
    /// sampler and UC. Ignored on a model without one, and anything other than
    /// `medium` (an empty string from an older client included) is High. See
    /// `models::uses_medium_effort`.
    #[serde(default = "default_effort")]
    pub effort: String,
    /// NovelAI sampler name, e.g. `k_euler_ancestral`.
    ///
    /// Held here rather than reusing `GenerationParams::sampler_name` because
    /// that field names a ComfyUI sampler and is still what the free local
    /// post-process pass samples with. NovelAI's names would be rejected there.
    #[serde(default = "default_sampler")]
    pub sampler: String,
    #[serde(default = "default_noise_schedule")]
    pub noise_schedule: String,
    #[serde(default)]
    pub cfg_rescale: f64,
    #[serde(default = "default_uncond_scale")]
    pub uncond_scale: f64,
    #[serde(default)]
    pub dynamic_thresholding: bool,
    /// "Variety+" — suppresses CFG above a sigma threshold.
    #[serde(default)]
    pub variety_plus: bool,
    /// "Transparent BG" — ask V5 for a real alpha channel.
    ///
    /// NovelAI has no request field for this. The feature is a prompt tag their
    /// own UI inserts for you, so the toggle is honoured by appending the tag
    /// while the request body is built. See `payload::with_transparency`.
    #[serde(default)]
    pub transparent_background: bool,
    /// Append the model's quality tags to the prompt. NovelAI's backend does
    /// not do this from a flag; see `payload::with_quality_tags`.
    #[serde(default = "default_true")]
    pub quality_toggle: bool,
    /// Which quality tags the toggle adds: 0 Standard, 1 Light (V5 only;
    /// older models fall back to Standard). See `presets::QualityPreset`.
    #[serde(default)]
    pub quality_preset: u8,
    /// Undesired-content preset in MooshieUI's numbering (0 Heavy, 1 Light,
    /// 2 Human Focus, 3 None, 4 Furry Focus), written into the UC by
    /// `payload::with_uc_preset`. See `presets::UcPreset`.
    #[serde(default)]
    pub uc_preset: u8,
    #[serde(default)]
    pub legacy_uc: bool,
    #[serde(default)]
    pub characters: Vec<NovelAiCharacter>,
    /// When false, NovelAI infers placement and character centres are omitted.
    #[serde(default)]
    pub use_coords: bool,
    /// img2img denoise. NovelAI's `strength` is the inverse of ComfyUI's
    /// denoise convention only in naming; the value is passed through as-is.
    #[serde(default = "default_img2img_strength")]
    pub strength: f64,
    #[serde(default)]
    pub noise: f64,
    /// Inpainting/outpainting denoise strength (`0.01..=1.0`). NovelAI's site
    /// defaults infill to `1.0` (full redraw inside the mask) and omits `img2img`
    /// unless lowered below `1.0`.
    #[serde(default = "default_inpaint_strength")]
    pub inpaint_strength: f64,
    /// Crop and upscale around the mask to ~1 MP (within Opus's free window)
    /// before infilling, then blend back onto the original canvas.
    #[serde(default)]
    pub focused_inpainting: bool,
    /// Outpainting: request NovelAI's highest allowed resolution (~3 MP) for
    /// the padded aspect ratio with zero source distortion.
    #[serde(default)]
    pub outpaint_max_resolution: bool,
    /// Outpainting: chain NovelAI's standalone 2x `/ai/upscale` directly after
    /// the outpaint infill completes in a single job.
    #[serde(default)]
    pub outpaint_upscale_2x: bool,
    /// Infill: keep the untouched region pixel-identical to the input.
    #[serde(default = "default_true")]
    pub add_original_image: bool,
    #[serde(default)]
    pub vibes: Vec<NovelAiVibe>,
    /// Scale the vibe strengths down so they sum to 1. NovelAI's own
    /// client offers this as a checkbox next to the strength sliders.
    #[serde(default)]
    pub normalize_reference_strength: bool,
    #[serde(default)]
    pub director_references: Vec<NovelAiDirectorReference>,
    /// Run the local ComfyUI upscale/facefix chain on the returned image.
    ///
    /// This costs no Anlas: NovelAI has already been paid for the base image
    /// and the second pass runs entirely on the user's own GPU.
    #[serde(default)]
    pub local_post_process: bool,
    /// Local checkpoint the post-process pass samples with. Required for the
    /// pass to run at all: `checkpoint` names a NovelAI model in this mode and
    /// ComfyUI cannot load it.
    #[serde(default)]
    pub local_checkpoint: Option<String>,
    /// Architecture of `local_checkpoint`, in the same vocabulary as
    /// `GenerationParams::model_architecture` (e.g. "anima", "illustrious").
    /// Drives the v-pred / cascade / rectified-flow injections.
    #[serde(default)]
    pub local_architecture: Option<String>,
    /// `local_checkpoint` is a v-prediction SDXL variant.
    #[serde(default)]
    pub local_is_vpred: bool,
    /// Folder `local_checkpoint` physically lives in, "checkpoints" or
    /// "diffusion_models". Compared against the loader mode below to decide
    /// whether the file has to be opened by absolute path.
    #[serde(default)]
    pub local_model_category: Option<String>,
    /// Load `local_checkpoint` with UNETLoader + CLIPLoader + VAELoader
    /// instead of CheckpointLoaderSimple. Split-file models (Anima, Flux,
    /// Chroma, ...) carry no text encoder or VAE of their own.
    #[serde(default)]
    pub local_use_split_model: bool,
    /// Text encoder for the split load, and the CLIPLoader type it needs.
    #[serde(default)]
    pub local_clip_model: Option<String>,
    #[serde(default)]
    pub local_clip_type: Option<String>,
    /// VAE for the split load.
    #[serde(default)]
    pub local_vae: Option<String>,
    /// Extra files a registered architecture's split load needs (Flux.1's
    /// CLIP-L, ...), keyed by model slot; becomes the local pass's
    /// `architecture_files`. See `crate::architectures`.
    #[serde(default)]
    pub local_architecture_files: std::collections::BTreeMap<String, String>,
    /// Prompt in ComfyUI weight syntax, for the local pass only.
    ///
    /// Unset by the app: the local pass translates the top-level
    /// `positive_prompt`, which may hold NovelAI's `1.1::tag::` syntax, on its
    /// own (`templates::upscale_standalone::build_params`). An override for a
    /// caller that wants that pass to run on different text.
    #[serde(default)]
    pub local_positive_prompt: Option<String>,
    /// Negative counterpart of [`Self::local_positive_prompt`].
    #[serde(default)]
    pub local_negative_prompt: Option<String>,
    /// Sampler for the local pass, filled from the picked model's
    /// recommendation.
    ///
    /// Step count and denoise are deliberately absent: those come from the
    /// upscale and face-fix panels, which the user can see and set. Sampler,
    /// schedule and guidance have no such control in NovelAI mode, where the
    /// sampler panel is hidden and the top-level values still describe the
    /// NovelAI request. `None` leaves the top-level value alone.
    #[serde(default)]
    pub local_sampler: Option<String>,
    /// Noise schedule for the local pass. See [`Self::local_sampler`].
    #[serde(default)]
    pub local_scheduler: Option<String>,
    /// Guidance scale for the local pass. See [`Self::local_sampler`].
    #[serde(default)]
    pub local_cfg: Option<f64>,
    /// Keep user-picked `local_sampler` / `local_scheduler` / `local_cfg` instead
    /// of auto-syncing them from the local checkpoint's recommendation.
    #[serde(default)]
    pub local_sampling_override: bool,
    /// Prompt source for the local refiner pass: `"scene"` (translated main
    /// prompt), `"quality_only"` (auto quality/negative tags only), or `"custom"`.
    #[serde(default = "default_local_prompt_mode")]
    pub local_prompt_mode: String,
    /// Extra LoRAs applied exclusively during the local ComfyUI refiner pass.
    #[serde(default)]
    pub local_loras: Vec<crate::comfyui::types::LoraParam>,
    /// Order when both local post-process and NovelAI face detail run:
    /// `"refine_then_faces"` (default) or `"faces_then_refine"`.
    #[serde(default = "default_local_pass_order")]
    pub local_pass_order: String,
    /// Deliver the pre-face-detail image into the gallery before running the
    /// face detail pass.
    #[serde(default)]
    pub save_pre_face_detail: bool,
    /// The NovelAI-mode face detailer panel's settings.
    #[serde(default)]
    pub face_detail: NovelAiFaceDetail,
    /// Experimental multi-character Precise Reference isolation settings.
    #[serde(default)]
    pub multi_char_pr: NovelAiMultiCharPr,
    /// Queued NovelAI Enhance settings for the Refiner panel (`upscale_method == "novelai_enhance"`).
    #[serde(default)]
    pub enhance: NovelAiEnhance,
}

/// Settings for the queued NovelAI Enhance pass in the Refiner panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovelAiEnhance {
    /// `"1x"`, `"1.5x"`, or `"max"`.
    #[serde(default = "default_enhance_scale")]
    pub scale: String,
    /// Magnitude `1.0..=5.0`, mapped to `(strength, noise)` when `use_advanced` is false.
    #[serde(default = "default_enhance_magnitude")]
    pub magnitude: f64,
    /// When true, use explicit `strength` and `noise` instead of deriving from `magnitude`.
    #[serde(default)]
    pub use_advanced: bool,
    /// Explicit img2img strength (`0.01..=0.99`), used when `use_advanced` is true.
    #[serde(default = "default_enhance_strength")]
    pub strength: f64,
    /// Explicit img2img noise (`0.0..=0.99`), used when `use_advanced` is true.
    #[serde(default)]
    pub noise: f64,
}

impl Default for NovelAiEnhance {
    fn default() -> Self {
        Self {
            scale: default_enhance_scale(),
            magnitude: default_enhance_magnitude(),
            use_advanced: false,
            strength: default_enhance_strength(),
            noise: 0.0,
        }
    }
}

impl NovelAiParams {
    /// Characters the user actually enabled, with blank slots dropped.
    pub fn active_characters(&self) -> Vec<&NovelAiCharacter> {
        self.characters
            .iter()
            .filter(|c| c.enabled && !c.prompt.trim().is_empty())
            .collect()
    }
}

fn default_true() -> bool {
    true
}

fn default_action() -> String {
    "generate".to_string()
}

fn default_effort() -> String {
    super::models::EFFORT_HIGH.to_string()
}

fn default_sampler() -> String {
    "k_euler_ancestral".to_string()
}

fn default_noise_schedule() -> String {
    "karras".to_string()
}

fn default_uncond_scale() -> f64 {
    1.0
}

fn default_vibe_strength() -> f64 {
    0.6
}

fn default_information_extracted() -> f64 {
    1.0
}

fn default_reference_strength() -> f64 {
    1.0
}

fn default_reference_fidelity() -> f64 {
    1.0
}

fn default_reference_description() -> String {
    "character".to_string()
}

fn default_reference_enabled() -> bool {
    true
}

fn default_img2img_strength() -> f64 {
    0.7
}

fn default_inpaint_strength() -> f64 {
    1.0
}

fn default_detailer_engine() -> String {
    "novelai".to_string()
}

/// Same weight the FaceFix panel recommends, and the same
/// `models/ultralytics` folder.
fn default_face_detector() -> String {
    "Anzhc Face seg 640 v4 y11n.pt".to_string()
}

fn default_face_threshold() -> f64 {
    0.4
}

fn default_face_padding() -> f64 {
    1.5
}

fn default_face_max_faces() -> u32 {
    3
}

/// 1024 keeps a square crop exactly at the free window's one-megapixel edge.
fn default_face_guide_size() -> u32 {
    1024
}

/// High enough to actually redraw a smeared face, low enough that the
/// identity survives. Tuned by hand against real NovelAI output.
fn default_face_strength() -> f64 {
    0.5
}

/// The free window's ceiling, so the default never costs Anlas.
fn default_face_steps() -> u32 {
    28
}

fn default_face_feather() -> u32 {
    20
}

fn default_local_prompt_mode() -> String {
    "scene".to_string()
}

fn default_local_pass_order() -> String {
    "refine_then_faces".to_string()
}

fn default_face_prompt_mode() -> String {
    "auto".to_string()
}

fn default_face_repaint_mode() -> String {
    "img2img".to_string()
}

fn default_anlas_policy() -> String {
    "fit_free".to_string()
}

fn default_tagger_threshold() -> f64 {
    0.4
}

fn default_multi_char_strategy() -> String {
    "sheet".to_string()
}

fn default_multi_char_locator() -> String {
    "yolo".to_string()
}

fn default_multi_char_detector() -> String {
    "person_yolov8m-seg.pt".to_string()
}

fn default_multi_char_threshold() -> f64 {
    0.35
}

fn default_multi_char_padding() -> f64 {
    1.2
}

fn default_multi_char_strength() -> f64 {
    0.65
}

fn default_multi_char_feather() -> u32 {
    24
}

fn default_enhance_scale() -> String {
    "1x".to_string()
}

fn default_enhance_magnitude() -> f64 {
    3.0
}

fn default_enhance_strength() -> f64 {
    0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_maps_to_cell_centres() {
        assert_eq!(
            NovelAiCoord::from_grid(0, 0),
            NovelAiCoord { x: 0.1, y: 0.1 }
        );
        assert_eq!(
            NovelAiCoord::from_grid(2, 2),
            NovelAiCoord { x: 0.5, y: 0.5 }
        );
        assert_eq!(
            NovelAiCoord::from_grid(4, 4),
            NovelAiCoord { x: 0.9, y: 0.9 }
        );
    }

    #[test]
    fn grid_clamps_instead_of_failing() {
        assert_eq!(
            NovelAiCoord::from_grid(-3, 9),
            NovelAiCoord { x: 0.1, y: 0.9 }
        );
    }

    #[test]
    fn active_characters_drops_disabled_and_blank() {
        let params = NovelAiParams {
            characters: vec![
                NovelAiCharacter {
                    prompt: "1girl".into(),
                    enabled: true,
                    ..Default::default()
                },
                NovelAiCharacter {
                    prompt: "1boy".into(),
                    enabled: false,
                    ..Default::default()
                },
                NovelAiCharacter {
                    prompt: "   ".into(),
                    enabled: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let active = params.active_characters();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].prompt, "1girl");
    }
}
