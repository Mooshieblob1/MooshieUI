use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct PromptResponse {
    pub prompt_id: String,
    pub number: Option<i64>,
    pub node_errors: serde_json::Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SystemStats {
    pub system: SystemInfo,
    pub devices: Vec<DeviceInfo>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SystemInfo {
    pub os: String,
    pub ram_total: u64,
    pub ram_free: u64,
    pub comfyui_version: Option<String>,
    pub python_version: Option<String>,
    pub pytorch_version: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    pub r#type: String,
    pub vram_total: u64,
    pub vram_free: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct QueueInfo {
    pub queue_running: Vec<serde_json::Value>,
    pub queue_pending: Vec<serde_json::Value>,
    /// Ordered queue positions from the internal fair-queue tracker.
    /// Empty when not populated (e.g. raw ComfyUI response).
    #[serde(default)]
    pub queue_positions: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UploadResponse {
    pub name: String,
    pub subfolder: String,
    pub r#type: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SamplerInfo {
    pub samplers: Vec<String>,
    pub schedulers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoraParam {
    pub name: String,
    pub strength_model: f64,
    pub strength_clip: f64,
}

/// Per-face crop plan passed directly to `MooshieFaceDetailer` when Rust has
/// already run detection, tagging, and character-to-face assignment.
#[derive(Debug, Clone, Default)]
pub struct PerFacePlan {
    pub box_json: String,
    pub mask_b64: Option<String>,
    pub positive_prompt: String,
    pub negative_prompt: Option<String>,
    pub seed_offset: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptSegment {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

/// A `<segment:...>` auto-refinement region parsed from the positive prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetailSegment {
    /// Detection target: free text (CLIPSeg) or "yolo-<model filename>[-<match index>]".
    pub target: String,
    /// Refinement prompt for the detected region (may be empty).
    pub prompt: String,
    /// Denoise strength for the re-sample, (0, 1].
    pub creativity: f64,
    /// Detection threshold, (0, 1).
    pub threshold: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PositiveRegion {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default = "default_region_strength")]
    pub strength: f64,
}

/// Seeds are 63-bit and exceed JavaScript's 2^53 safe-integer range, so they
/// must cross the IPC/JSON boundary as strings. Serializes an i64 as a decimal
/// string; accepts a string or a bare number (old persisted settings/clients).
///
/// A negative seed means "pick one at random". ComfyUI itself takes any seed
/// in `0..=u64::MAX`, so a seed copied from it can be above `i64::MAX`. Such a
/// seed is folded into range by clearing its top bit: the same input always
/// gives the same seed, rather than failing the whole request or wrapping to a
/// negative number that would quietly turn into a random seed.
pub mod seed_string {
    use serde::{de, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &i64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&v.to_string())
    }

    /// A ComfyUI (unsigned 64-bit) seed as a non-negative i64.
    fn fold_u64(v: u64) -> i64 {
        (v & i64::MAX as u64) as i64
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
        struct SeedVisitor;
        impl<'de> de::Visitor<'de> for SeedVisitor {
            type Value = i64;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a seed as an integer or string")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<i64, E> {
                Ok(v)
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<i64, E> {
                Ok(fold_u64(v))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<i64, E> {
                // `as` saturates (and maps NaN to 0), so only the sign matters.
                Ok(if v < 0.0 {
                    v as i64
                } else {
                    fold_u64(v as u64)
                })
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<i64, E> {
                let v = v.trim();
                v.parse::<i64>()
                    .or_else(|_| v.parse::<u64>().map(fold_u64))
                    .map_err(|_| {
                        E::custom(format!(
                            "invalid seed \"{v}\": use -1 for a random seed or a whole number from 0 to {}",
                            u64::MAX
                        ))
                    })
            }
        }
        d.deserialize_any(SeedVisitor)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GenerationParams {
    pub mode: String,
    pub positive_prompt: String,
    pub negative_prompt: String,
    #[serde(default)]
    pub positive_segments: Vec<PromptSegment>,
    #[serde(default)]
    pub negative_segments: Vec<PromptSegment>,
    #[serde(default)]
    pub detail_segments: Vec<DetailSegment>,
    #[serde(default)]
    pub positive_regions: Vec<PositiveRegion>,
    pub checkpoint: String,
    pub vae: Option<String>,
    pub loras: Vec<LoraParam>,
    pub sampler_name: String,
    pub scheduler: String,
    pub steps: u32,
    pub cfg: f64,
    #[serde(with = "seed_string")]
    pub seed: i64,
    pub width: u32,
    pub height: u32,
    pub batch_size: u32,
    pub denoise: f64,
    #[serde(default)]
    pub differential_diffusion: bool,
    pub input_image: Option<String>,
    pub mask_image: Option<String>,
    pub grow_mask_by: Option<u32>,
    #[serde(default)]
    pub outpaint_top: u32,
    #[serde(default)]
    pub outpaint_bottom: u32,
    #[serde(default)]
    pub outpaint_left: u32,
    #[serde(default)]
    pub outpaint_right: u32,
    #[serde(default = "default_outpaint_feather")]
    pub outpaint_feather: u32,
    pub upscale_enabled: bool,
    pub upscale_method: String,
    pub upscale_model: Option<String>,
    pub upscale_scale: f64,
    /// Post-model-upscale downscale ratio (<= 1.0) applied when the frontend's
    /// target-scale cap is enabled, so the refine pass never runs above the
    /// requested scale even though the upscale model's native factor is higher.
    #[serde(default = "default_upscale_model_downscale_ratio")]
    pub upscale_model_downscale_ratio: f64,
    #[serde(default = "default_upscale_creativity")]
    pub upscale_creativity: f64,
    pub upscale_denoise: f64,
    pub upscale_steps: u32,
    pub upscale_tile_size: u32,
    pub upscale_tiling: bool,
    /// Skip MultiDiffusion and tiled VAE during refine (faster; may OOM on Anima).
    #[serde(default)]
    pub upscale_fast_refine: bool,
    /// "Refine" mode — when true with mode="img2img", skip the main img2img
    /// KSampler/VAE round-trip and feed the loaded input image directly into
    /// the upscale chain. Mirrors SwarmUI's "Refine Image" button: a single
    /// low-denoise second pass at higher resolution.
    #[serde(default)]
    pub refine_only: bool,
    /// Also save the base image as it was before the upscale chain ran.
    #[serde(default)]
    pub save_pre_upscale_image: bool,
    /// Enable Soft Guidance (CFG rescaling) for upscale pass to prevent hallucination
    #[serde(default)]
    pub upscale_soft_guidance: bool,
    /// Soft Guidance multiplier (0.0=off, 0.4=recommended for upscale, 0.7=general)
    #[serde(default = "default_soft_guidance_multiplier")]
    pub upscale_soft_guidance_multiplier: f64,
    /// Quality-only positive prompt for tiled upscale KSampler (reduces tile artifacts)
    #[serde(default)]
    pub upscale_positive_prompt: Option<String>,
    /// Quality-only negative prompt for tiled upscale KSampler (reduces tile artifacts)
    #[serde(default)]
    pub upscale_negative_prompt: Option<String>,
    /// Moody Moss 4K HD: sample txt2img in two passes the way the Moody Moss
    /// Mix author's ComfyUI workflow does (a short first pass that stops with
    /// noise left, a 1.5x latent upscale, then a detail pass on the full
    /// schedule). Only honoured for MOSS-Image txt2img; see
    /// `templates::txt2img::moody_moss_hd_active`.
    #[serde(default)]
    pub moody_moss_hd: bool,
    /// Ask for a transparent background. Ming-Image puts its fixed RGBA phrase
    /// in front of the prompt (`architectures::ming_image`); other models
    /// ignore it.
    #[serde(default)]
    pub transparent_background: bool,
    /// Enable iterative SenseNova U1.6 self-correction passes (`task = "self-correction"`).
    /// Models that do not support self-correction ignore this flag.
    #[serde(default)]
    pub self_correction: bool,
    /// The rest of the Moody Moss 4K HD workflow: its face and area
    /// detailers, skin contrast pass and SeedVR2 final. Sent only for a Moody
    /// Moss Mix model; see `templates::moody_moss`.
    #[serde(default)]
    pub moody_moss: Option<MoodyMossFinish>,
    /// When true, use separate UNETLoader + CLIPLoader + VAELoader instead of CheckpointLoaderSimple
    #[serde(default)]
    pub use_split_model: bool,
    /// Diffusion model filename (in models/diffusion_models/)
    #[serde(default)]
    pub diffusion_model: Option<String>,
    /// CLIP/text encoder filename (in models/text_encoders/)
    #[serde(default)]
    pub clip_model: Option<String>,
    /// CLIP model type for CLIPLoader (e.g. "wan", "sd3", etc.)
    #[serde(default)]
    pub clip_type: Option<String>,
    /// Folder the active model physically lives in, set only when it disagrees
    /// with what the file actually is (a diffusion model in `checkpoints/`, or a
    /// full checkpoint in `diffusion_models/`). `None` for correctly-placed files.
    ///
    /// ComfyUI's stock loaders validate the filename against their own folder's
    /// listing, so a misplaced file cannot be named to them — it is loaded by
    /// absolute path instead (see `resolved_model_path`).
    #[serde(default)]
    pub model_source_category: Option<String>,
    /// Absolute path to the active model, resolved backend-side when
    /// `model_source_category` is set. Never sent by the frontend.
    #[serde(default)]
    pub resolved_model_path: Option<String>,
    // --- Video generation (MiniMax H3) ---
    /// "fl2va" (first/last frame -> video+audio) or "ref2va" (reference images).
    /// Empty string when the client predates video support.
    #[serde(default)]
    pub video_variant: String,
    #[serde(default = "default_video_duration_seconds")]
    pub video_duration_seconds: f64,
    #[serde(default = "default_video_megapixels")]
    pub video_megapixels: f64,
    #[serde(default = "default_video_aspect_ratio")]
    pub video_aspect_ratio: String,
    /// First-frame image for fl2va, same encoding as `input_image`.
    #[serde(default)]
    pub video_first_frame: Option<String>,
    #[serde(default)]
    pub video_last_frame: Option<String>,
    /// Up to 9 reference images for ref2va.
    #[serde(default)]
    pub video_ref_images: Vec<String>,
    /// Up to 3 reference videos (ComfyUI input filenames) for ref2va.
    #[serde(default)]
    pub video_ref_videos: Vec<String>,
    /// Pass each reference video's audio track into MiniMaxH3ReferenceToVideo.
    #[serde(default = "default_true")]
    pub video_ref_video_audio: bool,
    #[serde(default)]
    pub video_rife_enabled: bool,
    #[serde(default = "default_rife_multiplier")]
    pub video_rife_multiplier: u32,
    #[serde(default = "default_rife_scale_factor")]
    pub video_rife_scale_factor: f64,
    #[serde(default = "default_rife_fast_mode")]
    pub video_rife_fast_mode: bool,
    #[serde(default = "default_rife_ensemble")]
    pub video_rife_ensemble: bool,
    /// Which VFI model interpolates: "rife" (fast, default) or "gmfss"
    /// (GMFSS Fortuna — slower, better on anime). Unknown values fall back to
    /// RIFE in `InterpEngine::parse`.
    #[serde(default = "default_video_interp_engine")]
    pub video_interp_engine: String,
    /// MiniMax-H3 Turbo LoRA — distilled few-step sampling (4-8 steps instead
    /// of 20). Requires the `ComfyUI-MiniMax-H3-Turbo` custom node pack.
    #[serde(default)]
    pub video_turbo_enabled: bool,
    /// Explicit sampling mode. Empty preserves older clients' Turbo boolean.
    #[serde(default)]
    pub video_acceleration: String,
    #[serde(default)]
    pub video_turbo_preset: String,
    #[serde(default)]
    pub video_vdn_precision: super::h3_vdn::VdnPrecision,
    #[serde(default)]
    pub video_save_draft: bool,
    /// Sampling steps used when the Turbo LoRA is on (clamped to 4..=8 by the
    /// video validation arm). Ignored when `video_turbo_enabled` is false.
    #[serde(default = "default_video_turbo_steps")]
    pub video_turbo_steps: u32,
    /// Turbo LoRA filename inside `models/loras/`. Defaults to the recommended
    /// checkpoint when the client omits it.
    #[serde(default)]
    pub video_turbo_lora: Option<String>,
    /// The user's own MiniMax H3 LoRAs (style, character, camera, ...), chained
    /// model-only right after the DiT loader and before any acceleration
    /// adapter. Separate from `loras`, which belongs to the image model.
    /// Only `strength_model` is read: H3 LoRAs never touch the text encoder.
    #[serde(default)]
    pub video_loras: Vec<LoraParam>,
    /// TeaCache — reuses the previous step's model output while the
    /// accumulated input delta stays under threshold, skipping the real
    /// forward pass. Requires the `ComfyUI-MiniMaxH3-TeaCache` custom node
    /// pack.
    #[serde(default)]
    pub video_teacache_enabled: bool,
    /// Animated live previews during H3 sampling, decoded with the taeh3 tiny
    /// autoencoder by `MooshieH3LivePreview`. Needs `models/vae_approx/taeh3.safetensors`.
    #[serde(default)]
    pub video_live_preview: bool,
    #[serde(default)]
    pub video_diffusion_model: Option<String>,
    #[serde(default)]
    pub video_clip_model: Option<String>,
    #[serde(default)]
    pub video_vae_model: Option<String>,
    #[serde(default)]
    pub video_audio_vae_model: Option<String>,
    /// Active H3 tier id (e.g. "int8", "custom"). Informational; the template
    /// uses the model filenames directly and does not branch on the tier string.
    #[serde(default)]
    pub video_model_tier: Option<String>,
    /// `KSamplerSelect` override for the non-turbo path. `None` means the
    /// preset default ("res_multistep"). Ignored when `video_turbo_enabled`.
    #[serde(default)]
    pub video_sampler: Option<String>,
    /// `BasicScheduler` override for the non-turbo path. `None` means the
    /// preset default ("simple"). Ignored when `video_turbo_enabled`.
    #[serde(default)]
    pub video_scheduler: Option<String>,
    /// Compiled H3 Director `timeline_data` JSON. `None` (or an empty string)
    /// selects the plain native H3 graph; anything else routes the video build
    /// through `MooshieH3Director`. Kept as an opaque string because the node
    /// is the authority on the schema - Rust only forwards it.
    #[serde(default)]
    pub video_timeline_data: Option<String>,
    /// Drives the Director's `use_custom_motion` widget: true when the timeline
    /// has at least one motion clip. A widget rather than a `timeline_data` key,
    /// so it travels separately.
    #[serde(default)]
    pub video_timeline_custom_motion: bool,
    /// Drives the Director's `use_custom_audio` widget. Also decides whether the
    /// Director's `combined_audio` output replaces H3's jointly-generated
    /// stereo track — with no audio segments that output is digital silence.
    #[serde(default)]
    pub video_timeline_custom_audio: bool,
    /// When true in video mode, route through Comfy Partner / Comfy Cloud
    /// nodes (`api.comfy.org`) using the user's Comfy Credits instead of local GPU.
    #[serde(default)]
    pub video_comfy_cloud_enabled: bool,
    /// Model selector for Comfy Credits video (`minimax_h3`, `minimax_h3_max`,
    /// `minimax_h3_max_turbo`, or `comfy_cloud_h3`).
    #[serde(default)]
    pub video_comfy_model: String,
    /// Target resolution preset for Comfy Credits video (`480p`/`720p`/`480P`/`768P`/`2K`/`1080p`/`1440p`/`4K`).
    #[serde(default)]
    pub video_comfy_resolution: String,
    /// Enable native audio generation on Comfy Partner video models that support it
    /// (Veo 3.1, LTX 2.5, FLUX 3 Video).
    #[serde(default = "default_true")]
    pub video_comfy_audio: bool,
    /// Local video workflow engine (`"minimax_h3"` | `"ltx25"` | `"wan22"` | `"pan2"`).
    #[serde(default = "default_video_engine")]
    pub video_engine: String,
    /// Low-noise expert diffusion/UNET model filename for Wan 2.2 14B dual-expert mode.
    #[serde(default)]
    pub video_low_noise_model: Option<String>,
    /// LoRA stack applied to the low-noise expert in Wan 2.2 dual-expert mode.
    #[serde(default)]
    pub video_low_noise_loras: Vec<LoraParam>,
    /// Spatial latent upscaler filename in `models/latent_upscale_models` for LTX-2.5 2-stage refine.
    #[serde(default)]
    pub video_latent_upscaler: Option<String>,
    /// Enable Stage 2 spatial latent upscaling & refinement for LTX-2.5.
    #[serde(default = "default_true")]
    pub video_two_stage_upscale: bool,
    /// Enable dual-expert (high-noise + low-noise) sampling for Wan 2.2 14B.
    #[serde(default = "default_true")]
    pub video_wan_dual_expert: bool,
    /// Wan 2.2 workflow mode (`"t2v"` | `"i2v"` | `"ti2v_5b"` | `"s2v"`).
    #[serde(default = "default_video_wan_mode")]
    pub video_wan_mode: String,
    /// Enable native ComfyUI Context Windows for long local video generation.
    #[serde(default)]
    pub video_context_windows: bool,
    /// Context window length in frames (snapped per video engine).
    #[serde(default)]
    pub video_context_length: Option<u32>,
    /// Context window overlap in frames (snapped per video engine).
    #[serde(default)]
    pub video_context_overlap: Option<u32>,
    /// Uploaded audio input filename in ComfyUI input/ for Wan 2.2 S2V lip-sync.
    #[serde(default)]
    pub video_audio_input: Option<String>,
    /// Audio encoder filename in models/audio_encoders/ for Wan 2.2 S2V.
    #[serde(default)]
    pub video_audio_encoder: Option<String>,
    /// Quality tier for Comfy Partner image models (e.g. `low`/`medium`/`high`, `1K`/`2K`/`4K`, `turbo`).
    #[serde(default)]
    pub comfy_partner_quality: String,
    /// Resolution preset for Comfy Partner image models (e.g. `1k`/`2k`/`4k`/`1.5k`/`768sq`).
    #[serde(default)]
    pub comfy_partner_resolution: String,
    /// Aspect ratio override (`1:1`, `16:9`, `auto`, ...) for Comfy Partner image models.
    #[serde(default)]
    pub comfy_partner_aspect_ratio: String,
    /// Optional ControlNet parameters (legacy single-slot; slot 0 mirrors controlnets[0])
    #[serde(default)]
    pub controlnet: Option<ControlNetParam>,
    /// Multi-ControlNet stack (up to 4 layers). Takes precedence over `controlnet` when non-empty.
    #[serde(default)]
    pub controlnets: Vec<ControlNetParam>,
    /// Detected model architecture from the frontend (e.g. "sd3", "sdxl", "sd15", "illustrious", "unknown")
    #[serde(default)]
    pub model_architecture: String,
    /// True when the resolved family belongs to the SDXL-like bucket.
    #[serde(default)]
    pub is_sdxl_like: bool,
    /// True when metadata or filename indicates a v-pred SDXL variant.
    #[serde(default)]
    pub is_vpred_model: bool,
    /// RescaleCFG for v-pred models — rescales the CFG vector each step so its
    /// magnitude matches the positive-only prediction (Common Diffusion Noise
    /// Schedules paper, Appendix I). V-pred models oversaturate and burn at
    /// normal CFG without it. Only applied when `is_vpred_model` is true.
    #[serde(default = "default_vpred_rescale_cfg")]
    pub vpred_rescale_cfg: bool,
    /// RescaleCFG blend multiplier (0 = plain CFG, 0.7 = recommended, 1 = full rescale).
    #[serde(default = "default_vpred_rescale_cfg_multiplier")]
    pub vpred_rescale_cfg_multiplier: f64,
    /// Enable Smart Guidance (positive-biased) — patches model for all generation passes
    #[serde(default)]
    pub smart_guidance: bool,
    /// NAG (Normalized Attention Guidance) — keeps the negative prompt effective
    /// via an attention-level patch. SDXL-family only.
    #[serde(default)]
    pub nag_enabled: bool,
    /// NAG guidance scale (core node default 5.0).
    #[serde(default = "default_nag_scale")]
    pub nag_scale: f64,
    /// APG (Adaptive Projected Guidance) — projects the CFG update onto its
    /// perpendicular component to prevent oversaturation. SDXL-family only.
    #[serde(default)]
    pub apg_enabled: bool,
    /// APG parallel-component scale (1.0 = default CFG behavior).
    #[serde(default = "default_apg_eta")]
    pub apg_eta: f64,
    /// APG guidance-vector norm clamp (0 disables normalization).
    #[serde(default = "default_apg_norm_threshold")]
    pub apg_norm_threshold: f64,
    /// APG guidance running-average momentum (0 disables).
    #[serde(default)]
    pub apg_momentum: f64,
    /// BlockSparseAttention mode (`""` / `"off"` | `"spark-attn"` | `"sol-attn"` | `"vsa"`).
    #[serde(default)]
    pub sparse_attention: String,
    /// BlockSparseAttention keep percent (`0.5..=95.0`) for `spark-attn` and `vsa`.
    #[serde(default = "default_sparse_attention_keep_percent")]
    pub sparse_attention_keep_percent: f64,
    /// BlockSparseAttention Sol threshold tau (`0.0..=4.0`) for `sol-attn`.
    #[serde(default = "default_sparse_attention_tau")]
    pub sparse_attention_tau: f64,
    /// MiniMax-H3 only: keep `sink_conditioning = "text_and_audio"` so only
    /// conditioning/reference tokens remain dense while generated frames sparsify.
    #[serde(default)]
    pub sparse_attention_ref_only: bool,
    /// Native ComfyUI v0.50.0 EasyCache step-reuse acceleration.
    #[serde(default)]
    pub easycache_enabled: bool,
    #[serde(default = "default_easycache_threshold")]
    pub easycache_threshold: f64,
    #[serde(default = "default_easycache_start")]
    pub easycache_start: f64,
    #[serde(default = "default_easycache_end")]
    pub easycache_end: f64,
    /// Native ComfyUI v0.50.0 TorchCompileModel acceleration.
    #[serde(default)]
    pub torch_compile_enabled: bool,
    #[serde(default = "default_torch_compile_backend")]
    pub torch_compile_backend: String,
    /// Native ComfyUI v0.50.0 SeamlessTiling + SeamlessTilingVAE mode
    /// (`""` / `"off"` | `"both"` | `"x"` | `"y"`).
    #[serde(default = "default_seamless_tiling")]
    pub seamless_tiling: String,
    /// FluxGuidance value for Flux Dev / Flux 2 Klein family. Default 3.5.
    #[serde(default = "default_flux_guidance")]
    pub flux_guidance: f32,
    /// Face fix (FaceDetailer) — detect faces with YOLOv8 and re-denoise them
    #[serde(default)]
    pub facefix_enabled: bool,
    #[serde(default)]
    pub facefix_detector: Option<String>,
    #[serde(default = "default_facefix_denoise")]
    pub facefix_denoise: f64,
    #[serde(default = "default_facefix_steps")]
    pub facefix_steps: u32,
    #[serde(default = "default_facefix_guide_size")]
    pub facefix_guide_size: u32,
    #[serde(default = "default_facefix_max_faces")]
    pub facefix_max_faces: u32,
    /// When set, condition the face detailer on a face-only subset of the prompt
    /// (auto-extracted) instead of the full prompt, so scene/pose/background tags
    /// don't bleed into the re-denoised face region.
    #[serde(default)]
    pub facefix_auto_prompt: bool,
    /// Detector confidence, crop padding and seam feather for the detailer.
    ///
    /// The FaceFix panel does not expose these and never sets them, so the
    /// defaults are the values the node was called with when they were
    /// hardcoded. They exist because the NovelAI face-detail panel *does*
    /// expose them, and under its `local` engine its sliders have to reach the
    /// graph or they visibly do nothing.
    #[serde(default = "default_facefix_bbox_threshold")]
    pub facefix_bbox_threshold: f64,
    #[serde(default = "default_facefix_bbox_padding")]
    pub facefix_bbox_padding: f64,
    #[serde(default = "default_facefix_feather")]
    pub facefix_feather: u32,
    /// Composite using the detector's segmentation mask instead of a square box.
    /// Defaults to `true` when omitted.
    #[serde(default)]
    pub facefix_use_seg_mask: Option<bool>,
    /// Match repainted crop border exposure/color to the original image.
    /// Defaults to `true` when omitted.
    #[serde(default)]
    pub facefix_color_match: Option<bool>,
    /// Skip faces whose unpadded box covers at least this fraction of the
    /// image's short side (`0.0` repaints all).
    #[serde(default)]
    pub facefix_max_face_ratio: f64,
    /// Pre-planned per-face prompts and masks (used by NovelAI's local face
    /// engine so multi-character scenes keep per-face identity prompts).
    #[serde(skip)]
    pub facefix_per_face: Vec<PerFacePlan>,
    /// Exact text to condition the face detailer on, bypassing
    /// `facefix_auto_prompt`'s extraction and its full-prompt fallback.
    ///
    /// Set by the NovelAI face-detail panel's `local` engine, which owns its
    /// own prompt modes. Empty means "render the face with no prompt", which
    /// is what its `generic` mode asks for, so this is deliberately not
    /// filtered for emptiness.
    #[serde(default)]
    pub facefix_prompt_override: Option<String>,
    /// Output image bit depth — "8bit" (default) or "16bit"
    #[serde(default = "default_output_bit_depth")]
    pub output_bit_depth: String,
    /// Storage format the Rust bridge will produce for this generation.
    /// "png" (default, backward compatible), "jxl" or "webp" (raw pixels out of
    /// ComfyUI, encoded to JPEG XL / lossless WebP in the Tauri backend).
    #[serde(default = "default_output_format")]
    pub output_format: String,
    /// Anima Untwisting RoPE training-free style transfer (txt2img only in v1).
    #[serde(default)]
    pub style_transfer_enabled: bool,
    /// ComfyUI input filename for the style reference image.
    #[serde(default)]
    pub style_reference_image: Option<String>,
    /// UntwistingRoPE low_scale_end — primary style strength knob (default 1.5).
    #[serde(default = "default_style_transfer_low_scale_end")]
    pub style_transfer_low_scale_end: f64,
    /// UntwistingRoPE high_scale_start — structure match (default 1.0).
    #[serde(default = "default_style_transfer_high_scale_start")]
    pub style_transfer_high_scale_start: f64,
    #[serde(default = "default_style_transfer_beta")]
    pub style_transfer_beta: f64,
    #[serde(default = "default_style_transfer_adain_strength")]
    pub style_transfer_adain_strength: f64,
    /// RF inversion mode: linear | rf_gamma | rf_gamma_rk2 | fireflow
    #[serde(default = "default_style_transfer_rf_mode")]
    pub style_transfer_rf_mode: String,
    #[serde(default = "default_style_transfer_gamma")]
    pub style_transfer_gamma: f64,
    #[serde(default = "default_style_transfer_gamma_curve")]
    pub style_transfer_gamma_curve: f64,
    #[serde(default = "default_style_transfer_norm_strength")]
    pub style_transfer_norm_strength: f64,
    #[serde(default = "default_style_transfer_pmi_alpha")]
    pub style_transfer_pmi_alpha: f64,
    /// Target megapixels for ImageScaleToTotalPixelsX (default 1.05).
    #[serde(default = "default_style_transfer_megapixels")]
    pub style_transfer_megapixels: f64,
    /// Blocks range for UntwistingRoPE node (e.g. "0-999").
    #[serde(default = "default_style_transfer_blocks")]
    pub style_transfer_blocks: String,
    #[serde(default)]
    pub style_ref_enabled: bool,
    pub style_ref_image: Option<String>,
    #[serde(default = "default_style_ref_strength")]
    pub style_ref_strength: f32,
    #[serde(default = "default_style_ref_weight_type")]
    pub style_ref_weight_type: String,
    #[serde(default)]
    pub style_ref_start: f32,
    #[serde(default = "default_style_ref_end")]
    pub style_ref_end: f32,
    /// Guide image (txt2img): blends each early step's prediction toward
    /// this image's latent via core LatentOperationBlend.
    #[serde(default)]
    pub guide_image_enabled: bool,
    #[serde(default)]
    pub guide_image: Option<String>,
    /// 0 leaves the prediction alone, 1 replaces it with the guide latent.
    #[serde(default = "default_guide_strength")]
    pub guide_strength: f64,
    /// Fraction of the schedule the guide runs for, from the start.
    #[serde(default = "default_guide_end_percent")]
    pub guide_end_percent: f64,
    /// Flux Redux: style model filename in models/style_models/
    pub style_ref_redux_model: Option<String>,
    /// Redux/IPAdapter: clip_vision model filename in models/clip_vision/
    pub style_ref_clip_vision: Option<String>,
    /// Anima character reference: optional second character, stitched to the
    /// right of `style_ref_image` (the prompt says who is on which side).
    #[serde(default)]
    pub style_ref_image_2: Option<String>,
    /// Anima character reference: `AnimaRefAdapter.ref_guidance`. 1 is the
    /// cheapest (no extra model call per step), higher pushes harder.
    #[serde(default = "default_anima_ref_guidance")]
    pub anima_ref_guidance: f32,
    /// Anima Style Reference method: `anima_ref_adapter` (default, also when
    /// empty), `snapref`, `role_ref_kv`, or `art_style` (MooshieAnimaArtStyle).
    #[serde(default)]
    pub anima_ref_method: String,
    /// Anima art style: `MooshieAnimaArtStyle.stats_match`, how far each block's
    /// channel statistics move towards the picture's (0 off, 0.6 default).
    #[serde(default = "default_anima_art_style_match")]
    pub anima_art_style_match: f32,
    /// Anima art style: leave the first quarter of the steps alone so the
    /// prompt keeps its own composition.
    #[serde(default = "default_anima_art_style_restyle")]
    pub anima_art_style_restyle: bool,
    /// Anima art style: area the picture is shrunk to first, in megapixels.
    #[serde(default = "default_anima_art_style_megapixels")]
    pub anima_art_style_megapixels: f32,
    #[serde(default)]
    pub snapref_adapter: Option<String>,
    #[serde(default = "default_snapref_mode")]
    pub snapref_mode: String,
    #[serde(default = "default_style_ref_end")]
    pub snapref_fidelity: f32,
    #[serde(default)]
    pub snapref_two_characters: bool,
    #[serde(default)]
    pub snapref_references: Vec<SnapRefReference>,
    #[serde(default)]
    pub role_ref_kv_adapter: Option<String>,
    #[serde(default = "default_role_ref_kv_strength")]
    pub role_ref_kv_strength: f32,
    /// Anima character reference: `AnimaRefAdapter.correction` (apg, rescale, none).
    #[serde(default = "default_anima_ref_correction")]
    pub anima_ref_correction: String,
    /// Anima TeaCache — reuses the previous step's DiT output while the
    /// accumulated input delta stays under threshold, skipping the forward
    /// pass. MooshieUI-authored node, always deployed (no lazy install).
    #[serde(default)]
    pub anima_teacache_enabled: bool,
    /// Reference images for Image Edit mode (ComfyUI input filenames). Slot 0 is
    /// the primary edit source; slots 1-2 are Qwen Image Edit Plus extras.
    #[serde(default)]
    pub edit_reference_images: Vec<String>,
    /// Extra model files a registered architecture loads, keyed by its
    /// `ModelSlot::key` (a second text encoder, a second expert, a stage B...).
    /// See `crate::architectures`.
    #[serde(default)]
    pub architecture_files: std::collections::BTreeMap<String, String>,
    /// Anima ReStyler: how strongly the output follows the reference image.
    /// Scales the reference latent before the Cosmos temporal concat; 1.0 is
    /// full adherence, lower values let the prompt/style diverge more.
    #[serde(default = "default_edit_reference_strength")]
    pub edit_reference_strength: f64,
    /// Anima ReStyler "drastic restyle": sample a 2x-wide split-screen canvas
    /// (reference left, inpainted output right, ~1.4 MP total) with the
    /// original ReStyler's `(split screen, multiple views, split screen:1.2)`
    /// prompt hack, then crop the right half and scale it to the target size.
    #[serde(default)]
    pub edit_split_screen: bool,
    /// Krea 2 Image Edit recipe: `identity` (Identity Edit V2), `general`
    /// (General Edit V2) or `style` (Style Reference). Anything else builds
    /// General Edit. See `templates/krea2_edit.rs`.
    #[serde(default)]
    pub krea2_edit_method: String,
    /// Krea 2 Image Edit: the method's edit LoRA (a `models/loras` name),
    /// picked by the frontend from whichever size is installed.
    #[serde(default)]
    pub krea2_edit_lora: String,
    /// Krea 2 Identity/General Edit: `Krea2EditModelPatch.ref_boost` for the
    /// last (or only) reference. `None` uses the recipe default (2 / 4).
    #[serde(default)]
    pub krea2_edit_ref_boost: Option<f64>,
    /// Krea 2 Identity/General Edit: place the last reference beside the
    /// canvas instead of pinned to its layout, so a person can be restaged
    /// freely.
    #[serde(default)]
    pub krea2_edit_beside: bool,
    /// Ideogram 4.6 Image Edit: apply `Ideogram46Snapback` to restore unchanged
    /// pixels from the first reference after decode.
    #[serde(default = "default_ideogram_snapback")]
    pub ideogram_snapback: bool,
    /// NovelAI-specific parameters. Present only when `checkpoint` names a
    /// NovelAI model.
    #[serde(default)]
    pub novelai: Option<crate::novelai::params::NovelAiParams>,
    // --- Pause / resume (txt2img only) ---
    /// Stop sampling after this many steps and return the latent with its
    /// leftover noise, so a later request can resume from it. `None` runs the
    /// full schedule. Only honoured in txt2img mode.
    #[serde(default)]
    pub pause_at_step: Option<u32>,
    /// Earlier stages of a paused run, oldest first. Each is rebuilt with
    /// identical node IDs so ComfyUI's execution cache serves its latent
    /// instead of sampling it again; this request's own settings sample the
    /// remaining steps on top of the last stage's latent.
    #[serde(default)]
    pub resume_stages: Vec<ResumeStage>,
    /// ComfyUI input filename of the paused preview with the user's changes
    /// painted on it. Encoded, noised back to the paused noise level and
    /// blended into the paused latent under `resume_edit_mask` before the
    /// remaining steps run. Ignored unless `resume_stages` is non-empty.
    #[serde(default)]
    pub resume_edit_image: Option<String>,
    /// Mask (white = take the edit) for `resume_edit_image`. Without it the
    /// whole latent is replaced by the edit.
    #[serde(default)]
    pub resume_edit_mask: Option<String>,
    /// Filled in by `templates::build_workflow` while assembling one stage of
    /// a paused run. Never sent by the frontend.
    #[serde(skip)]
    pub stage: Option<StageContext>,
    /// Explicit GPU worker ID to run this job on (e.g. an `on_demand` or
    /// remote worker). `None` uses automatic local distribution.
    #[serde(default)]
    pub target_worker: Option<u32>,
}

/// One completed stage of a paused txt2img run.
/// Finishing steps of the Moody Moss 4K HD workflow, rebuilt from core and
/// MooshieUI nodes. Defaults are the workflow's own values.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MoodyMossFinish {
    /// Re-detail the most confident face (txt2img).
    pub face_detail: bool,
    /// Detailer prompt; empty reuses the main prompt.
    pub face_prompt: String,
    /// LoRAs for the face detailer only, on top of the bare model.
    pub face_loras: Vec<LoraParam>,
    pub face_denoise: f64,
    /// "Detail Anything": re-detail the painted mask (inpainting).
    pub area_detail: bool,
    pub area_prompt: String,
    pub area_loras: Vec<LoraParam>,
    pub area_denoise: f64,
    /// 1x skin contrast model blended over the image (txt2img).
    pub skin_contrast: bool,
    pub skin_contrast_strength: f64,
    /// SeedVR2 restoration upscale blended with a 4x model upscale (txt2img).
    pub seedvr2: bool,
    /// Use the 7B SeedVR2 model instead of the 3B one.
    pub seedvr2_7b: bool,
    /// Share of the 4x model upscale in the final blend.
    pub seedvr2_mix: f64,
    /// Long edge of the final image in pixels.
    pub long_edge: u32,
}

impl Default for MoodyMossFinish {
    fn default() -> Self {
        Self {
            face_detail: false,
            face_prompt: String::new(),
            face_loras: Vec::new(),
            face_denoise: 0.35,
            area_detail: false,
            area_prompt: String::new(),
            area_loras: Vec::new(),
            area_denoise: 0.45,
            skin_contrast: false,
            skin_contrast_strength: 0.2,
            seedvr2: false,
            seedvr2_7b: false,
            seedvr2_mix: 0.4,
            long_edge: 4096,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResumeStage {
    /// The exact parameters that stage was generated with (its own
    /// `pause_at_step` marks where it stopped).
    pub params: Box<GenerationParams>,
    /// The resolved seed that stage sampled with.
    #[serde(with = "seed_string")]
    pub seed: i64,
    /// GPU worker that ran the stage, when known. The resume prefers it so
    /// the cached latent is on the same ComfyUI process.
    #[serde(default)]
    pub worker_id: Option<u32>,
}

/// Model/CLIP/VAE outputs of a stage's loader nodes, before any LoRA is
/// applied. Later stages start their own LoRA chain from these so the
/// checkpoint is loaded once for the whole run.
#[derive(Debug, Clone)]
pub struct BaseSources {
    pub model: (String, u32),
    pub clip: (String, u32),
    pub vae: (String, u32),
}

/// Where one stage of a paused run sits in the sampling schedule.
#[derive(Debug, Clone, Default)]
pub struct StageContext {
    /// First node ID this stage may allocate.
    pub first_id: u32,
    /// Step the stage starts sampling at (0 for the first stage).
    pub start_step: u32,
    /// Step the stage stops at, or `None` to finish the schedule.
    pub end_step: Option<u32>,
    /// Latent output of the previous stage's sampler, or `None` to start from
    /// an empty latent.
    pub latent: Option<(String, u32)>,
    /// Loader outputs of the first stage, or `None` to emit loaders.
    pub base: Option<BaseSources>,
    /// Scheduler and step count the run's schedule was built with (the first
    /// stage's), which every stage's `start_step`/`end_step` index into.
    pub schedule: Option<(String, u32)>,
    /// This stage finishes the run on a different scheduler or step count
    /// than `schedule`: it samples an explicit sigma tail with SamplerCustom
    /// instead of indexing the original schedule with KSamplerAdvanced.
    pub custom_tail: bool,
}

fn default_true() -> bool {
    true
}

fn default_output_bit_depth() -> String {
    "8bit".to_string()
}

fn default_output_format() -> String {
    "png".to_string()
}

fn default_style_transfer_low_scale_end() -> f64 {
    1.5
}

fn default_style_transfer_high_scale_start() -> f64 {
    1.0
}

fn default_style_transfer_beta() -> f64 {
    50.0
}

fn default_style_transfer_adain_strength() -> f64 {
    0.5
}

fn default_style_transfer_rf_mode() -> String {
    "rf_gamma_rk2".to_string()
}

fn default_style_transfer_gamma() -> f64 {
    0.5
}

fn default_style_transfer_gamma_curve() -> f64 {
    2.0
}

fn default_style_transfer_norm_strength() -> f64 {
    1.0
}

fn default_style_transfer_pmi_alpha() -> f64 {
    0.5
}

fn default_style_transfer_megapixels() -> f64 {
    1.05
}

fn default_style_transfer_blocks() -> String {
    "0-999".to_string()
}

fn default_style_ref_strength() -> f32 {
    0.6
}
fn default_role_ref_kv_strength() -> f32 {
    1.0
}
fn default_style_ref_weight_type() -> String {
    "linear".to_string()
}
fn default_style_ref_end() -> f32 {
    1.0
}
fn default_guide_strength() -> f64 {
    0.6
}
fn default_guide_end_percent() -> f64 {
    0.35
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapRefReference {
    pub image: Option<String>,
    pub strength: f32,
    #[serde(default)]
    pub role: Option<String>,
}

fn default_snapref_mode() -> String {
    "Character & Style".into()
}

fn default_anima_art_style_match() -> f32 {
    0.6
}
fn default_anima_art_style_megapixels() -> f32 {
    1.0
}
fn default_anima_art_style_restyle() -> bool {
    true
}
fn default_anima_ref_guidance() -> f32 {
    4.5
}
fn default_anima_ref_correction() -> String {
    "apg".to_string()
}

fn default_region_strength() -> f64 {
    1.0
}

fn default_video_duration_seconds() -> f64 {
    5.0
}

fn default_video_megapixels() -> f64 {
    0.4
}

fn default_video_aspect_ratio() -> String {
    "16:9".to_string()
}

fn default_video_turbo_steps() -> u32 {
    6
}

fn default_rife_multiplier() -> u32 {
    2
}

fn default_rife_scale_factor() -> f64 {
    1.0
}

fn default_rife_fast_mode() -> bool {
    true
}

fn default_rife_ensemble() -> bool {
    true
}

fn default_video_interp_engine() -> String {
    "rife".to_string()
}

fn default_video_engine() -> String {
    "minimax_h3".to_string()
}

fn default_video_wan_mode() -> String {
    "t2v".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlNetParam {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub preset: Option<String>,
    pub controlnet_model: Option<String>,
    pub image: Option<String>,
    pub preprocessor: Option<String>,
    #[serde(default = "default_strength")]
    pub strength: f64,
    #[serde(default)]
    pub start_percent: f64,
    #[serde(default = "default_end_percent")]
    pub end_percent: f64,
}

fn default_strength() -> f64 {
    1.0
}

fn default_end_percent() -> f64 {
    1.0
}

fn default_facefix_denoise() -> f64 {
    0.4
}

fn default_edit_reference_strength() -> f64 {
    1.0
}

fn default_flux_guidance() -> f32 {
    3.5
}

fn default_soft_guidance_multiplier() -> f64 {
    0.4
}

fn default_vpred_rescale_cfg() -> bool {
    true
}

fn default_vpred_rescale_cfg_multiplier() -> f64 {
    0.7
}

fn default_nag_scale() -> f64 {
    5.0
}

fn default_apg_eta() -> f64 {
    1.0
}

fn default_apg_norm_threshold() -> f64 {
    5.0
}

fn default_upscale_model_downscale_ratio() -> f64 {
    1.0
}

fn default_facefix_steps() -> u32 {
    20
}

fn default_facefix_guide_size() -> u32 {
    512
}

fn default_facefix_max_faces() -> u32 {
    8
}

fn default_facefix_bbox_threshold() -> f64 {
    0.5
}

fn default_facefix_bbox_padding() -> f64 {
    1.5
}

fn default_facefix_feather() -> u32 {
    20
}

fn default_outpaint_feather() -> u32 {
    40
}

fn default_sparse_attention_keep_percent() -> f64 {
    20.0
}

fn default_sparse_attention_tau() -> f64 {
    1.3
}

fn default_ideogram_snapback() -> bool {
    true
}

fn default_easycache_threshold() -> f64 {
    0.2
}

fn default_easycache_start() -> f64 {
    0.15
}

fn default_easycache_end() -> f64 {
    0.95
}

fn default_torch_compile_backend() -> String {
    "inductor".to_string()
}

fn default_seamless_tiling() -> String {
    "off".to_string()
}

fn default_upscale_creativity() -> f64 {
    4.0
}

#[cfg(test)]
mod seed_tests {
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Seeded {
        #[serde(with = "super::seed_string")]
        seed: i64,
    }

    fn seed(value: serde_json::Value) -> Result<i64, serde_json::Error> {
        serde_json::from_value::<Seeded>(serde_json::json!({ "seed": value })).map(|s| s.seed)
    }

    fn fold(v: u64) -> i64 {
        (v & i64::MAX as u64) as i64
    }

    #[test]
    fn random_and_in_range_seeds_are_unchanged() {
        assert_eq!(seed("-1".into()).unwrap(), -1);
        assert_eq!(seed((-1).into()).unwrap(), -1);
        assert_eq!(seed(" 42 ".into()).unwrap(), 42);
        assert_eq!(seed(i64::MAX.to_string().into()).unwrap(), i64::MAX);
        assert_eq!(seed(i64::MAX.into()).unwrap(), i64::MAX);
    }

    #[test]
    fn a_comfyui_seed_above_i64_max_is_folded_not_rejected_or_randomised() {
        // String form, as the frontend sends it.
        assert_eq!(seed(u64::MAX.to_string().into()).unwrap(), i64::MAX);
        assert_eq!(seed("9223372036854775808".into()).unwrap(), 0);
        assert_eq!(
            seed("12345678901234567890".into()).unwrap(),
            fold(12345678901234567890)
        );
        // A bare JSON number must not wrap negative (negative means random).
        assert_eq!(seed(u64::MAX.into()).unwrap(), i64::MAX);
        assert_eq!(seed(((1u64 << 63) + 7).into()).unwrap(), 7);
        assert_eq!(seed(1.0e19.into()).unwrap(), fold(1.0e19 as u64));
    }

    #[test]
    fn a_seed_outside_the_comfyui_range_says_what_is_accepted() {
        let err = seed("99999999999999999999999".into()).unwrap_err();
        assert!(err.to_string().contains("-1 for a random seed"), "{err}");
        assert!(seed("12abc".into()).is_err());
    }
}
