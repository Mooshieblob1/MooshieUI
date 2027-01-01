export interface LoraEntry {
  name: string;
  strength_model: number;
  strength_clip: number;
  enabled: boolean;
  /** Trigger words inserted into the prompt via the LoRA's trigger-word chips, tracked so they can be removed on deselect. */
  insertedWords?: string[];
}

export interface LoraPayloadEntry {
  name: string;
  strength_model: number;
  strength_clip: number;
}

export interface ControlNetPayload {
  enabled: boolean;
  preset: string | null;
  controlnet_model: string | null;
  preprocessor: string | null;
  image: string | null;
  strength: number;
  start_percent: number;
  end_percent: number;
}

export interface PromptSegment {
  text: string;
  start: number;
  end: number;
}

/** A <segment:...> auto-refinement region parsed from the positive prompt. */
export interface DetailSegment {
  /** Detection target: free text (CLIPSeg) or "yolo-<model filename>[-<match index>]". */
  target: string;
  /** Refinement prompt for the detected region (may be empty). */
  prompt: string;
  /** Denoise strength for the re-sample, (0, 1]. */
  creativity: number;
  /** Detection threshold, (0, 1). */
  threshold: number;
}

export interface PositiveRegion {
  text: string;
  x: number;
  y: number;
  width: number;
  height: number;
  strength: number;
}

export type RegionalPromptShape = "box" | "circle" | "lasso";

/** How regional prompts are applied in txt2img. */
export type RegionalPromptStrategy = "conditioning" | "inpaint_chain";

export interface RegionalPromptPoint {
  x: number;
  y: number;
}

export interface RegionalPromptSelection {
  id: string;
  shape: RegionalPromptShape;
  text: string;
  strength: number;
  x: number;
  y: number;
  width: number;
  height: number;
  points?: RegionalPromptPoint[];
}

/** An extra, user-named prompt box appended below the main positive/negative box. */
export interface ExtraPromptBox {
  /** uuid — Svelte {#each} key and textarea height storageKey. */
  id: string;
  /** User-editable display name (may be empty). */
  name: string;
  /** Raw prompt text; sanitized and concatenated only at send time. */
  content: string;
}

/**
 * Generation modes the app supports. Exported so every consumer (gallery
 * filename parsing, progress tracking, the save-to-gallery wrappers) shares one
 * definition — hand-copied unions silently drift when a mode is added.
 */
export type GenerationMode = "txt2img" | "img2img" | "inpainting" | "outpainting" | "image_edit" | "video";

/**
 * MiniMax H3 workflow variants. `fl2va` drives the first/last-frame graph (which
 * doubles as text-to-video when neither frame is set); `ref2va` drives the
 * reference-image graph. Each variant needs its own diffusion model file.
 */
export type VideoEngine = "minimax_h3" | "ltx25" | "wan22" | "pan2";
export type VideoWanMode = "t2v" | "i2v" | "ti2v_5b" | "s2v";
export type VideoVariant = "fl2va" | "ref2va";
export type VideoAcceleration = "standard" | "turbo";
export type VideoTurboPreset =
  | "larryvrh"
  | "lightx2v_fl2v_4"
  | "lightx2v_fl2v_8"
  | "lightx2v_ref2v_8"
  | "lightx2v_fusion_ref2v_4"
  | "lightx2v_fusion_ref2v_8"
  | "pdd_fl2va_8"
  | "pdd_ref2va_8";
export type VideoVdnPrecision = "bf16" | "int8";

/**
 * Aspect ratio selections offered in the UI. `auto` is a UI-only value: the
 * store resolves it to the uploaded frame's own `W:H` before the params leave
 * the frontend, so the backend only ever sees a numeric ratio.
 */
export type VideoAspectRatio =
  | "auto"
  | "16:9"
  | "9:16"
  | "1:1"
  | "4:3"
  | "3:4"
  | "21:9"
  | "2:3"
  | "3:2";

/** A character's placement, as a fraction of the canvas. */
export interface NovelAiCoord {
  x: number;
  y: number;
}

export interface NovelAiCharacter {
  prompt: string;
  negative_prompt: string;
  /** Normalised 0..1 grid centre. Only sent when `use_coords` is on. */
  center: NovelAiCoord;
  enabled: boolean;
  /** Frontend-only provenance: saved MooshieUI character id bound to this box. */
  source_character_id?: string;
}

export interface NovelAiVibe {
  /** Cached `.naiv4vibe` payload. When present, no encode is charged. */
  encoding?: string | null;
  /** Raw base64 PNG, used the first time a vibe is encoded (costs 2 Anlas). */
  image?: string | null;
  strength: number;
  information_extracted: number;
  /** Model the cached `encoding` was minted for. */
  encoded_model?: string | null;
  /** Extraction level baked into the cached `encoding`. */
  encoded_information_extracted?: number | null;
}

/** One entry of the `novelai:vibes_encoded` event: a token the backend just
 * minted, plus the pair it is only valid for. */
export interface NovelAiVibeEncoding {
  index: number;
  encoding: string;
  encoded_model?: string | null;
  encoded_information_extracted?: number | null;
}

/** A Precise Reference (also called character reference) for V4.5 and V5. */
export interface NovelAiDirectorReference {
  /**
   * Base64 PNG at whatever size the user picked. The Rust payload builder
   * prepares it for the selected model (3-canvas letterbox on V4.5, 97-bucket
   * cover-crop on V5).
   */
  image: string;
  /**
   * What to take from the reference: "character", "character_mainoutfit",
   * "style", "costume", "character&style", or "character&style_anyoutfit".
   */
  description: string;
  strength: number;
  /**
   * How closely the result tracks the reference. NovelAI takes this inverted,
   * as `director_reference_secondary_strength_values`; the inversion happens
   * in Rust so the slider reads the way NovelAI's own client labels it.
   * V5 removed the Fidelity slider and pins this to 1.0 (0.0 secondary strength).
   */
  fidelity: number;
  /**
   * Whether this entry is included when generating. Defaults to true when omitted;
   * disabled entries stay in the panel with their settings without being sent or billed.
   */
  enabled?: boolean;
  /** Frontend-only provenance: saved character id when attached from Characters. */
  source_character_id?: string;
  /** Frontend-only provenance: entry id (`ref.id` or `"__card__"`) on that character card. */
  source_ref_id?: string;
  /** Frontend-only: true when auto-attached via Use/Enhance, false when attached manually. */
  auto_attached?: boolean;
  /**
   * Target 0-based index into `NovelAiParams.characters` for experimental
   * multi-character Precise Reference isolation (`-1` forces global in UI,
   * `undefined`/`null` resolves automatically from `source_character_id`).
   */
  target_character_index?: number | null;
  /** Normalized 0..1 center X on the combined multi-character sheet. */
  sheet_x?: number | null;
  /** Normalized 0..1 center Y on the combined multi-character sheet. */
  sheet_y?: number | null;
  /** Relative size fraction (`0.20..1.35`) on the combined multi-character sheet. */
  sheet_scale?: number | null;
  /** Frontend-only: temporary stitched PR generated on Enhance apply. */
  stitched_temporary?: boolean;
  /** Frontend-only: ordered saved character ids (or null for unsaved) in a stitched PR. */
  stitched_character_ids?: (string | null)[];
  /** Frontend-only: ordered character labels in a stitched PR. */
  stitched_character_labels?: string[];
}

export interface StitchCharacterShot {
  label: string;
  positive_prompt: string;
  negative_prompt: string;
  character_prompt?: string | null;
  character_negative?: string | null;
  guide_references: NovelAiDirectorReference[];
  preexisting_image?: string | null;
}

export interface StitchCharacterPrRequest {
  stitch_id: string;
  model: string;
  steps: number;
  cfg: number;
  sampler: string;
  noise_schedule: string;
  cfg_rescale: number;
  quality_toggle: boolean;
  quality_preset: number;
  uc_preset: number;
  legacy_uc: boolean;
  shots: StitchCharacterShot[];
}

export interface StitchPrStatusEvent {
  stitch_id: string;
  phase: "generating" | "stitching" | "done" | "cancelled" | "error";
  current: number;
  total: number;
  label: string;
  error?: string | null;
}

export interface StitchPrResult {
  image: string;
  width: number;
  height: number;
  count: number;
  shot_images?: (string | null)[];
}

/**
 * Experimental multi-character Precise Reference isolation settings.
 * Mirrors `NovelAiMultiCharPr` in `src-tauri/src/novelai/params.rs`.
 */
export interface NovelAiMultiCharPr {
  enabled: boolean;
  /** "sheet" | "passes" | "hybrid". */
  strategy: "sheet" | "passes" | "hybrid";
  /** Auto-cut out opaque refs with local YOLO segmentation before stitching sheet. */
  sheet_cutout: boolean;
  /** "yolo" | "coords". */
  locator: string;
  /** YOLO weight in `models/ultralytics`. */
  detector_model: string;
  threshold: number;
  padding: number;
  /** img2img denoise strength for each isolated character pass. */
  strength: number;
  /** Composite feather radius in pixels. */
  feather: number;
  /** "fit_free" | "allow_paid". */
  anlas_policy: string;
}

/**
 * The NovelAI-mode face detailer. Mirrors `NovelAiFaceDetail` in
 * `src-tauri/src/novelai/params.rs`.
 *
 * Detection is always local YOLO; `detailer_engine` picks who repaints the
 * crop. Deliberately separate from the top-level `facefix_*` params, whose
 * panel is hidden in NovelAI mode.
 */
export interface NovelAiFaceDetail {
  enabled: boolean;
  /** "novelai" | "local". */
  detailer_engine: string;
  /** YOLO weight in `models/ultralytics`. */
  detector_model: string;
  threshold: number;
  /** Crop side as a multiple of the bounding box's long side. */
  padding: number;
  /** 0 means every detection. */
  max_faces: number;
  /** Long side the crop is scaled to; capped at 1024 on NovelAI. */
  guide_size: number;
  /** img2img strength for the face crop. */
  strength: number;
  /** Clamped to 28 on NovelAI under the fit_free policy. */
  steps: number;
  /**
   * While true the detailer follows the main steps slider and `steps` is
   * ignored. Moving the detailer slider clears it and pins `steps`; moving the
   * main slider sets it again, so the pin is an override of the current main
   * value rather than a permanent one. UI-only state: `novelAiParams()`
   * resolves it away, so Rust always receives a concrete `steps` and has no
   * matching field.
   */
  steps_linked: boolean;
  /** At least a sixth of the crop's short side, whatever is set here. */
  feather: number;
  /** "auto" | "generic" | "custom". */
  prompt_mode: string;
  custom_prompt: string;
  /** "fit_free" | "allow_paid". */
  anlas_policy: string;
  /** General-tag confidence floor for the tagger run on the crop. */
  tagger_threshold: number;
  /** Blend using the detector's segmentation mask instead of a padded square. */
  use_seg_mask: boolean;
  /** Match repainted crop border exposure/color to the base image. */
  color_match: boolean;
  /** Skip faces whose unpadded box exceeds this fraction of the short side (0 = off). */
  max_face_ratio: number;
  /** "img2img" | "infill". */
  repaint_mode: string;
  /** Keep enabled character Precise References on face crops (never outfits/vibes). */
  keep_character_reference: boolean;
  /** "high" | "medium" when supported by the model. */
  effort: string;
  /** Suppress NovelAI Variety+ (`skip_cfg_above_sigma`) on face crops. */
  disable_variety_plus: boolean;
}

/**
 * The NovelAI-only request surface. Mirrors `src-tauri/src/novelai/params.rs`.
 *
 * Nested under `GenerationParams.novelai` so NovelAI's controls never leak into
 * the ComfyUI parameter set. Field names are snake_case because they reach
 * serde unchanged.
 */
export interface NovelAiParams {
  model: string;
  /** "generate" | "img2img" | "infill". */
  action: string;
  /**
   * NovelAI's effort toggle, "high" or "medium". Medium runs V5 Full's
   * distilled checkpoint: about 40% cheaper, with steps, sampler and UC fixed.
   * Ignored on models without one. Mirrors `params.rs`.
   */
  effort: string;
  /**
   * NovelAI sampler, e.g. `k_euler_ancestral`. Separate from the top-level
   * `sampler_name`, which stays a ComfyUI sampler for the local post-process.
   */
  sampler: string;
  noise_schedule: string;
  cfg_rescale: number;
  uncond_scale: number;
  dynamic_thresholding: boolean;
  /** "Variety+": suppresses CFG above a sigma threshold. */
  variety_plus: boolean;
  /**
   * "Transparent BG": ask V5 for a real alpha channel.
   *
   * NovelAI has no request field for it. The backend appends the prompt tag
   * their own UI inserts, so the user's prompt box stays untouched.
   */
  transparent_background: boolean;
  quality_toggle: boolean;
  /**
   * Which quality tags the toggle adds: 0 Standard, 1 Light (V5 only; older
   * models fall back to Standard). Mirrors `presets::QualityPreset`.
   */
  quality_preset: number;
  /**
   * Undesired content preset, in MooshieUI's numbering: 0 Heavy, 1 Light,
   * 2 Human Focus, 3 None, 4 Furry Focus. Mirrors `presets::UcPreset`.
   */
  uc_preset: number;
  legacy_uc: boolean;
  characters: NovelAiCharacter[];
  /** When false, NovelAI infers placement and character centres are omitted. */
  use_coords: boolean;
  /** img2img strength. */
  strength: number;
  noise: number;
  /** Inpainting / outpainting strength (0.01-1.0, default 1.0). */
  inpaint_strength: number;
  /** Crop and upscale around the mask to ~1 MP for small edits, then blend back. */
  focused_inpainting: boolean;
  /** Outpainting: request NovelAI's max allowed resolution (~3 MP) without distorting source aspect. */
  outpaint_max_resolution: boolean;
  /** Outpainting: chain NovelAI 2x `/ai/upscale` in the same job after outpainting completes. */
  outpaint_upscale_2x: boolean;
  /** Infill: keep the unmasked region pixel-identical to the input. */
  add_original_image: boolean;
  vibes: NovelAiVibe[];
  /** Scale the vibe strengths so they sum to 1. */
  normalize_reference_strength: boolean;
  director_references: NovelAiDirectorReference[];
  /**
   * Upscale and face-fix the returned image on this machine. Free.
   */
  local_post_process: boolean;
  /** Model the local pass renders with. Required for it to run at all. */
  local_checkpoint: string | null;
  local_architecture: string | null;
  local_is_vpred: boolean;
  /** Folder `local_checkpoint` lives in: "checkpoints" or "diffusion_models". */
  local_model_category: string | null;
  /** Load it with UNETLoader + CLIPLoader + VAELoader, not as a checkpoint. */
  local_use_split_model: boolean;
  /** Text encoder and CLIPLoader type for the split load. */
  local_clip_model: string | null;
  local_clip_type: string | null;
  /** VAE for the split load. */
  local_vae: string | null;
  /** Extra files a registered architecture's split load needs (Flux.1's CLIP-L), by model slot. */
  local_architecture_files?: Record<string, string>;
  /**
   * Sampler for the local pass, filled from the picked model's recommendation.
   * Steps and denoise are deliberately absent: those come from the upscale and
   * face-fix panels, which the user can see. NovelAI's own sampler names and
   * guidance describe a different model and have no panel of their own in
   * NovelAI mode, so they cannot be carried over. `null` means no
   * recommendation was known.
   */
  local_sampler: string | null;
  local_scheduler: string | null;
  local_cfg: number | null;
  /** Keep custom `local_sampler` / `local_scheduler` / `local_cfg` instead of syncing to model defaults. */
  local_sampling_override: boolean;
  /** Prompt source for local refine: `"scene"`, `"quality_only"`, or `"custom"`. */
  local_prompt_mode: "scene" | "quality_only" | "custom";
  /** Prompt in ComfyUI weight syntax, for the local pass only. */
  local_positive_prompt: string | null;
  local_negative_prompt: string | null;
  /** Extra LoRAs applied exclusively to the local refiner pass. */
  local_loras: LoraPayloadEntry[];
  /** Pass order when both local refine and NovelAI faces run. */
  local_pass_order: "refine_then_faces" | "faces_then_refine";
  /** Save the pre-face-detail image into the gallery before running the face pass. */
  save_pre_face_detail: boolean;
  /** The NovelAI-mode face detailer panel's settings. */
  face_detail: NovelAiFaceDetail;
  /** Experimental multi-character Precise Reference isolation settings. */
  multi_char_pr: NovelAiMultiCharPr;
  /** Queued NovelAI Enhance settings for the Refiner panel. */
  enhance: NovelAiEnhance;
}

/** Queued NovelAI Enhance settings in the Refiner panel. Mirrors `NovelAiEnhance` in Rust. */
export interface NovelAiEnhance {
  scale: "1x" | "1.5x" | "max";
  magnitude: number;
  use_advanced: boolean;
  strength: number;
  noise: number;
}

/** NovelAI's `/user/subscription` response, as the backend re-serialises it. */
/**
 * The Opus generation allowance, already reduced to what the bar draws.
 *
 * Every value here is derived in Rust so the UI has no NovelAI arithmetic in
 * it. Present only for an active Opus subscription; lower tiers get null.
 */
export interface NovelAiOpusAllowance {
  /** Allowance remaining. Floored at 0, but a bonus grant can exceed 100. */
  percent: number;
  /** `percent` capped at 100, for the bar's width only. */
  barPercent: number;
  /** Above a full allowance, i.e. bonus allowance the bar cannot draw in full. */
  isBonus: boolean;
  approxImages: number;
  isEmpty: boolean;
  isLow: boolean;
  refillPercentPerDay: number;
  refillImagesPerDay: number;
  secondsUntilNextPercent: number;
}

export interface NovelAiSubscription {
  tier: number;
  active: boolean;
  expiresAt?: number | null;
  trainingStepsLeft?: {
    fixedTrainingStepsLeft: number;
    purchasedTrainingSteps: number;
  } | null;
  perks?: unknown;
  usage?: {
    percent: number;
    isNegative: boolean;
    timeUntilNextPercent: number;
  } | null;
  opusAllowance?: NovelAiOpusAllowance | null;
  /** Everything NovelAI returned that the backend does not name yet. */
  [key: string]: unknown;
}

export interface GenerationParams {
  mode: GenerationMode;
  positive_prompt: string;
  negative_prompt: string;
  positive_segments: PromptSegment[];
  negative_segments: PromptSegment[];
  detail_segments: DetailSegment[];
  positive_regions?: PositiveRegion[];
  checkpoint: string;
  vae: string | null;
  loras: LoraPayloadEntry[];
  sampler_name: string;
  scheduler: string;
  steps: number;
  cfg: number;
  /** Decimal string ("-1" = random) — 63-bit seeds exceed JS's safe-integer range. */
  seed: string;
  width: number;
  height: number;
  batch_size: number;
  denoise: number;
  differential_diffusion: boolean;
  input_image: string | null;
  mask_image: string | null;
  grow_mask_by: number | null;
  outpaint_top?: number;
  outpaint_bottom?: number;
  outpaint_left?: number;
  outpaint_right?: number;
  outpaint_feather?: number;
  upscale_enabled: boolean;
  upscale_method: string;
  upscale_model: string | null;
  upscale_scale: number;
  /** Post-model-upscale downscale ratio (<= 1.0) applied when the target-scale cap is
   *  enabled, so the diffusion refine pass never runs at more than the requested scale. */
  upscale_model_downscale_ratio: number;
  upscale_creativity?: number;
  upscale_denoise: number;
  upscale_steps: number;
  upscale_tile_size: number;
  upscale_tiling: boolean;
  upscale_fast_refine?: boolean;
  upscale_soft_guidance: boolean;
  upscale_soft_guidance_multiplier: number;
  /** Quality-prompt override for the upscale pass (family-specific). Null falls back to base conditioning. */
  upscale_positive_prompt: string | null;
  /** Negative quality-prompt override for the upscale pass. Null falls back to base conditioning. */
  upscale_negative_prompt: string | null;
  /** Also save the base image before the upscale chain runs. */
  save_pre_upscale_image?: boolean;
  smart_guidance: boolean;
  sparse_attention?: SparseAttentionMode;
  sparse_attention_keep_percent?: number;
  sparse_attention_tau?: number;
  sparse_attention_ref_only?: boolean;
  easycache_enabled?: boolean;
  easycache_threshold?: number;
  easycache_start?: number;
  easycache_end?: number;
  torch_compile_enabled?: boolean;
  torch_compile_backend?: TorchCompileBackend;
  seamless_tiling?: SeamlessTilingMode;
  /** FluxGuidance value (Flux Dev / Flux 2 Klein only). Default 3.5. */
  flux_guidance?: number;
  /** "Refine" mode: skip the main img2img sampler and feed the loaded image
   *  straight into the upscale chain. Mirrors SwarmUI's Refine button. */
  refine_only?: boolean;
  use_split_model: boolean;
  diffusion_model: string | null;
  clip_model: string | null;
  clip_type: string | null;
  /** Folder the active model physically lives in when it contradicts its detected
   *  kind ("checkpoints" / "diffusion_models"); null when correctly placed. The
   *  backend resolves it to an absolute path for the Mooshie path loader nodes. */
  model_source_category: string | null;
  /** Auto face-refinement pass after the main sample. */
  facefix_enabled: boolean;
  /** YOLO/segmentation detector model filename, or null for the default. */
  facefix_detector: string | null;
  facefix_denoise: number;
  facefix_steps: number;
  facefix_guide_size: number;
  /** Cap on faces refined per image; 0 means no limit. */
  facefix_max_faces: number;
  /** Reuse the positive prompt for each detected face instead of a generic prompt. */
  facefix_auto_prompt: boolean;
  controlnet: ControlNetPayload | null;
  controlnets?: ControlNetPayload[];
  model_architecture: string;
  is_sdxl_like?: boolean;
  is_vpred_model?: boolean;
  /** RescaleCFG for v-pred models: rescale the guidance vector each step to
   *  stop oversaturation/burn. Applied only when is_vpred_model is true. */
  vpred_rescale_cfg?: boolean;
  /** Moody Moss 4K HD two-pass txt2img (MOSS-Image only). */
  moody_moss_hd?: boolean;
  /** Ask for a transparent background (Ming-Image Design only). */
  transparent_background?: boolean;
  /** Enable SenseNova U1.6 iterative self-correction review passes. */
  self_correction?: boolean;
  moody_moss?: import("../utils/moodyMoss.js").MoodyMossFinishPayload;
  /** RescaleCFG blend (0 = plain CFG, 0.7 = recommended, 1 = full rescale). */
  vpred_rescale_cfg_multiplier?: number;
  /** NAG (Normalized Attention Guidance): attention-level negative guidance.
   *  SDXL-family only. */
  nag_enabled?: boolean;
  nag_scale?: number;
  /** APG (Adaptive Projected Guidance): projects the CFG update to prevent
   *  oversaturation at higher CFG. SDXL-family only, needs CFG > 1. */
  apg_enabled?: boolean;
  apg_eta?: number;
  apg_norm_threshold?: number;
  apg_momentum?: number;
  output_bit_depth: string;
  /** Storage format for this generation: "png" (default), "jxl", or "webp". */
  output_format: string;
  /** Anima Untwisting RoPE style transfer (txt2img only). */
  style_transfer_enabled?: boolean;
  style_reference_image?: string | null;
  style_transfer_low_scale_end?: number;
  style_transfer_high_scale_start?: number;
  style_transfer_beta?: number;
  style_transfer_adain_strength?: number;
  style_transfer_rf_mode?: string;
  style_transfer_gamma?: number;
  style_transfer_gamma_curve?: number;
  style_transfer_norm_strength?: number;
  style_transfer_pmi_alpha?: number;
  style_transfer_megapixels?: number;
  style_transfer_blocks?: string;
  style_ref_enabled?: boolean;
  style_ref_image?: string | null;
  style_ref_strength?: number;
  style_ref_weight_type?: string;
  style_ref_start?: number;
  style_ref_end?: number;
  style_ref_redux_model?: string | null;
  style_ref_clip_vision?: string | null;
  guide_image_enabled?: boolean;
  guide_image?: string | null;
  guide_strength?: number;
  guide_end_percent?: number;
  /** Anima character reference: second character, stitched right of style_ref_image. */
  style_ref_image_2?: string | null;
  /** Anima Style Reference method (Reference Adapter, SnapRef, Role Ref KV or art style). */
  anima_ref_method?: "anima_ref_adapter" | "snapref" | "role_ref_kv" | "art_style";
  /** Anima art style: MooshieAnimaArtStyle stats_match (0 off, 0.6 default). */
  anima_art_style_match?: number;
  /** Anima art style: keep the prompt's composition (first quarter of steps untouched). */
  anima_art_style_restyle?: boolean;
  /** Anima art style: area the picture is shrunk to first, in megapixels. */
  anima_art_style_megapixels?: number;
  /** SnapRef: adapter weights file in models/loras. */
  snapref_adapter?: string | null;
  snapref_mode?: "Character & Style" | "Character" | "Style" | "Mix";
  snapref_fidelity?: number;
  snapref_two_characters?: boolean;
  snapref_references?: { image: string | null; strength: number; role?: "cs" | "char" | "style" }[];
  /** Anima-Role-Ref-KV: adapter weights file in models/loras. */
  role_ref_kv_adapter?: string | null;
  /** Anima-Role-Ref-KV: AnimaRoleRefKVApply strength (0 to 2, default 1). */
  role_ref_kv_strength?: number;
  /** Anima character reference: AnimaRefAdapter ref_guidance (1 = no extra model call). */
  anima_ref_guidance?: number;
  /** Anima character reference: AnimaRefAdapter correction (apg, rescale, none). */
  anima_ref_correction?: string;
  /** Anima TeaCache: reuses the previous step's DiT output when little changed. */
  anima_teacache_enabled?: boolean;
  /** Image Edit mode reference images (ComfyUI input filenames); slot 0 primary. */
  edit_reference_images?: string[];
  /** Extra files of a registered architecture, keyed by model slot (src-tauri/src/architectures). */
  architecture_files?: Record<string, string>;
  /** Anima ReStyler reference adherence: 1.0 full, lower restyles harder. */
  edit_reference_strength?: number;
  /** Anima ReStyler drastic restyle: split-screen inpaint of a 2x-wide composite, right half cropped as output. */
  edit_split_screen?: boolean;
  /** Krea 2 Image Edit recipe: identity, general or style (templates/krea2_edit.rs). */
  krea2_edit_method?: string;
  /** Krea 2 Image Edit: the installed edit LoRA for the method (models/loras name). */
  krea2_edit_lora?: string;
  /** Krea 2 Identity/General Edit ref_boost for the last reference; omitted uses the method default. */
  krea2_edit_ref_boost?: number;
  /** Krea 2 Identity/General Edit: last reference beside the canvas (free restaging). */
  krea2_edit_beside?: boolean;
  /** Ideogram 4.6 Image Edit: restore unchanged pixels from the first reference via Ideogram46Snapback. */
  ideogram_snapback?: boolean;
  // --- Video generation (MiniMax H3) ---
  video_variant?: VideoVariant;
  /** 1-15 s; the backend snaps this to the nearest 17n+5 frame count at 24 fps. */
  video_duration_seconds?: number;
  /** Pixel budget; the backend derives width/height from this plus the aspect ratio. */
  video_megapixels?: number;
  /** A preset (`16:9`) or a literal `W:H` resolved from an uploaded frame. */
  video_aspect_ratio?: string;
  /** fl2va first-frame image (ComfyUI input filename). */
  video_first_frame?: string | null;
  /** fl2va last-frame image (ComfyUI input filename). */
  video_last_frame?: string | null;
  /** ref2va reference images (ComfyUI input filenames), at most 9. */
  video_ref_images?: string[];
  /** ref2va reference videos (ComfyUI input filenames), at most 3. */
  video_ref_videos?: string[];
  /** Pass each reference video's soundtrack to MiniMaxH3ReferenceToVideo. */
  video_ref_video_audio?: boolean;
  video_rife_enabled?: boolean;
  video_rife_multiplier?: number;
  video_rife_scale_factor?: number;
  video_rife_fast_mode?: boolean;
  video_rife_ensemble?: boolean;
  /** VFI model: "rife" (fast, default) or "gmfss" (slower, better on anime). */
  video_interp_engine?: string;
  /** MiniMax-H3 Turbo LoRA (distilled few-step sampling). */
  video_turbo_enabled?: boolean;
  /** Explicit mode; older clients can continue sending video_turbo_enabled. */
  /** Historical VDN metadata remains readable; it is no longer selectable. */
  video_acceleration?: VideoAcceleration | "vdn";
  video_turbo_preset?: VideoTurboPreset;
  video_vdn_precision?: VideoVdnPrecision;
  video_save_draft?: boolean;
  /** Sampling steps while Turbo is on; the backend clamps to 4..8. */
  video_turbo_steps?: number;
  /** Turbo adapter filename inside `models/loras/`. */
  video_turbo_lora?: string | null;
  /** The user's own H3 LoRAs, chained model-only before any acceleration adapter. */
  video_loras?: LoraPayloadEntry[];
  /** MiniMax-H3 TeaCache: reuses the previous step's model output when little changed. */
  video_teacache_enabled?: boolean;
  /** Animated taeh3 live previews during H3 sampling. */
  video_live_preview?: boolean;
  /** Active H3 tier id, including "custom" for user-supplied model files. */
  video_model_tier?: string;
  /** Custom sampler name for KSamplerSelect; null/absent means preset default (res_multistep). */
  video_sampler?: string | null;
  /** Custom scheduler name for BasicScheduler; null/absent means preset default (simple). */
  video_scheduler?: string | null;
  video_diffusion_model?: string | null;
  video_clip_model?: string | null;
  video_vae_model?: string | null;
  video_audio_vae_model?: string | null;
  /**
   * Compiled H3 Director `timeline_data` JSON, or null to build the plain
   * native H3 graph. Produced by `compileTimeline()` in `timelineProvider.ts`.
   */
  video_timeline_data?: string | null;
  /** Director `use_custom_motion` widget: the timeline has motion clips. */
  video_timeline_custom_motion?: boolean;
  /** Director `use_custom_audio` widget: the timeline has audio cues. */
  video_timeline_custom_audio?: boolean;
  /** Optional Comfy Cloud / Partner Node video routing via Comfy Credits. */
  video_comfy_cloud_enabled?: boolean;
  video_comfy_model?: ComfyH3Model;
  video_comfy_resolution?: string;
  video_comfy_audio?: boolean;
  video_engine?: VideoEngine;
  video_low_noise_model?: string | null;
  video_low_noise_loras?: LoraPayloadEntry[];
  video_latent_upscaler?: string | null;
  video_two_stage_upscale?: boolean;
  video_wan_dual_expert?: boolean;
  video_wan_mode?: VideoWanMode;
  video_context_windows?: boolean;
  video_context_length?: number | null;
  video_context_overlap?: number | null;
  video_audio_input?: string | null;
  video_audio_encoder?: string | null;
  /** Comfy Partner image controls (`comfy-partner:*` checkpoints). */
  comfy_partner_quality?: string;
  comfy_partner_resolution?: string;
  comfy_partner_aspect_ratio?: string;
  /** Present only for NovelAI generations; its presence is not the backend
   *  switch, `checkpoint` naming a NovelAI model is. */
  novelai?: NovelAiParams | null;
  /** Stop sampling after this many steps and keep the leftover noise so the
   *  run can be resumed. Null runs the full schedule. txt2img only. */
  pause_at_step?: number | null;
  /** Earlier stages of a paused run, oldest first. The backend rebuilds them
   *  with identical node IDs so ComfyUI serves their latents from cache. */
  resume_stages?: ResumeStage[];
  /** ComfyUI input filename of the paused preview with corrections painted on
   *  it; blended into the paused latent at the paused noise level on resume. */
  resume_edit_image?: string | null;
  /** Mask for `resume_edit_image` (white = take the edit). */
  resume_edit_mask?: string | null;
  /** Optional explicit GPU worker ID for this generation (desktop + browser mode). */
  target_worker?: number | null;
}

/** One completed stage of a paused txt2img run, as sent back on resume. */
export interface ResumeStage {
  /** The exact params that stage ran with; its own `pause_at_step` marks where it stopped. */
  params: GenerationParams;
  /** Resolved seed that stage sampled with (decimal string, like `GenerationParams.seed`). */
  seed: string;
  /** GPU worker that ran the stage, so the resume can target the same execution cache. */
  worker_id?: number | null;
}

export interface OutputImage {
  filename: string;
  subfolder: string;
  type: string;
  prompt_id: string;
  generation_mode?: GenerationMode;
  is_upscaled?: boolean;
  url?: string;
  thumbnailUrl?: string;
  /** Full-resolution image URL served by the backend (with metadata). */
  fullImageUrl?: string;
  gallery_filename?: string;
  /** In-memory bytes for this session-only image. Avoids fetching blob: URLs in browser mode. */
  sessionBlob?: Blob;
  /** Server temp image filename for browser-mode generated images before they are persisted. */
  tempFilename?: string;
  /** Browser-display temp image filename when canonical output is not browser-decodable (for example JXL). */
  displayTempFilename?: string;
  file_size_bytes?: number;
  generated_at_ms?: number;
  /** Playback length in seconds. Present only for `.mp4` gallery entries. */
  duration_seconds?: number;
  /** Frame rate for video entries; the player falls back to 24 when absent. */
  fps?: number;
  /** Total wall-clock generation time in ms for this image (top-left badge). */
  generationTimeMs?: number;
  metadata?: Record<string, string> | null;
  /**
   * The linked folder this file lives in, for files the gallery shows in place
   * from a folder outside it. Unset for MooshieUI's own gallery files.
   */
  linked_folder?: string;
}

export interface GalleryImageEntry {
  filename: string;
  size_bytes: number;
  modified_ms: number;
  /** Playback length in seconds. Present only for `.mp4` entries. */
  duration_seconds?: number;
  /** Frame rate for video entries; the player falls back to 24 when absent. */
  fps?: number;
  /** Linked-folder entries only: the folder, as configured in Settings. */
  linked_folder?: string;
  /** Linked-folder entries only: the file's path inside that folder. */
  display_name?: string;
}

/** How the A/B comparison viewer blends the two images. */
export type CompareMode = "slider" | "fade" | "difference" | "side_by_side";

/** Divider axis for slider mode (also the split axis for side-by-side). */
export type CompareOrientation = "horizontal" | "vertical";

export interface SamplerInfo {
  samplers: string[];
  schedulers: string[];
}

export interface SystemStats {
  system: {
    os: string;
    ram_total: number;
    ram_free: number;
    comfyui_version?: string;
    python_version?: string;
    pytorch_version?: string;
  };
  devices: {
    name: string;
    type: string;
    vram_total: number;
    vram_free: number;
  }[];
}

export interface AppConfig {
  server_mode: "autolaunch" | "remote";
  server_url: string;
  server_port: number;
  comfyui_path: string;
  venv_path: string;
  extra_args: string[];
  default_checkpoint: string | null;
  default_sampler: string;
  default_scheduler: string;
  default_steps: number;
  default_cfg: number;
  default_width: number;
  default_height: number;
  vram_mode: string;
  keep_alive: boolean;
  auto_start: boolean;
  /** Unload ComfyUI's models after a stretch with no generations (off by default). */
  comfyui_idle_unload: boolean;
  /** Minutes without generations before that unload. */
  comfyui_idle_unload_minutes: number;
  theme: string;
  theme_palette: string;
  font_scale: number;
  setup_complete: boolean;
  extra_model_paths: string | null;
  interrogator_general_threshold: number;
  interrogator_character_threshold: number;
  /** Id of the selected tagger from the backend's model registry. */
  interrogator_model: string;
  /** Also guess the artist with Kaloscope 3.0 when interrogating. */
  interrogator_detect_artists: boolean;
  /** Minimum Kaloscope softmax score for an artist tag (0-1). */
  interrogator_artist_threshold: number;
  /** Ask the prompt assistant which saved characters are in an interrogated image. */
  interrogator_detect_characters: boolean;
  prompt_assistant_model_id: string | null;
  prompt_assistant_idle_timeout_secs: number;
  prompt_assistant_setup_done: boolean;
  civitai_api_key: string | null;
  /**
   * Present for every non-admin browser client (moderators included), whose
   * `civitai_api_key` is always null; true when a server-side key is stored.
   */
  civitai_api_key_configured?: boolean;
  /** Never populated for clients: redacted to null on the way out. */
  hf_token?: string | null;
  /** True when a Hugging Face token is configured in `AppConfig`. */
  hf_token_configured?: boolean;
  /** Optional HTTP/HTTPS/SOCKS5 proxy URL used for CivitAI API and downloads. */
  civitai_proxy: string | null;
  civitai_proxy_configured?: boolean;
  /** Never populated for clients: the key is redacted to null on the way out. */
  novelai_api_key: string | null;
  /** True when a key is stored, so the UI can show "key set" without the value. */
  novelai_api_key_configured?: boolean;
  /** The owner's cloud provider keys. Always null on the client, for every role. */
  elevenlabs_api_key?: string | null;
  fal_api_key?: string | null;
  segmind_api_key?: string | null;
  comfy_api_key?: string | null;
  elevenlabs_api_key_configured?: boolean;
  fal_api_key_configured?: boolean;
  segmind_api_key_configured?: boolean;
  comfy_api_key_configured?: boolean;
  /** When set, in-app error reports POST here (Sub-project B proxy) instead of opening a prefilled GitHub issue. */
  report_endpoint?: string | null;
  gallery_path: string | null;
  browser_mode: boolean;
  ui_server_port: number;
  lan_enabled: boolean;
  /** Requests from this computer are the admin without signing in (browser mode). */
  trust_localhost: boolean;
  /** Ask the router (UPnP) to forward the LAN port for access from outside (browser mode, LAN on). */
  upnp_enabled: boolean;
  /** Shut the backend down when the browser tab stops sending heartbeats (browser mode). */
  browser_auto_shutdown: boolean;
  attention_backend: string;
  /** Pass `--enable-triton-backend` to ComfyUI for comfy-kitchen Triton kernels. */
  comfy_kitchen_triton: boolean;
  gpu_workers: GpuWorkerConfig[];
  /** HTTP(S) proxy for git/pip when installing ControlNet custom nodes (optional). */
  network_proxy: string | null;
  /** PyPI index URL for pip/uv installs, e.g. a regional mirror (optional). */
  pip_index_url: string | null;
  /** Optional gallery output filename template. */
  output_filename_template: string | null;
  /** Optional webhook endpoint URL for generation lifecycle events. */
  webhook_url: string | null;
  webhook_events: string[];
  webhook_include_sensitive: boolean;
  webhook_allow_private_targets: boolean;
  /** Eagle export through its local API: "Send to Eagle" in the gallery. */
  eagle_enabled?: boolean;
  /** With Eagle export on, also send each image as it is saved. */
  eagle_auto_send?: boolean;
  /** Eagle folder id for sent images; empty means Eagle's inbox. */
  eagle_folder_id?: string | null;
  theme_profile_id: string | null;
  theme_profiles: ThemeProfile[];
  /** Prompt assistant: use an external OpenAI-compatible endpoint instead of the local llama-server. */
  llm_external_enabled: boolean;
  /** External LLM provider id: anthropic | openai | xai | xai-oauth | openrouter | nous | custom. */
  llm_provider: string;
  /** External LLM API root, e.g. http://localhost:1234/v1 or https://api.openai.com/v1. */
  llm_external_base_url: string;
  /**
   * Always empty: the external LLM credential never leaves Rust, and a
   * full-config save cannot change it (use `setLlmApiKey`).
   */
  llm_external_api_key: string;
  /** True when a key is stored server-side. */
  llm_external_api_key_configured?: boolean;
  /** External LLM model name (e.g. gpt-4o-mini). */
  llm_external_model: string;
  /**
   * More models on the same provider, tried in order when the one above cannot
   * answer. Part of the provider row: a full-config save cannot change it (use
   * `setLlmFallbackModels`).
   */
  llm_fallback_models?: string[];
  /** Selected OpenRouter preset id ("free" | "balanced" | "quality" | "custom"). */
  llm_openrouter_preset?: string;
  /** Answer with an installed local model when the external provider cannot. */
  llm_fallback_local?: boolean;
  /** "low" (default), "medium", "high", or "default" for each model's own. */
  llm_reasoning_effort?: string;
  /** Prompt detail / model tier: "auto" (default), "compact", "standard", or "full". */
  llm_model_tier?: string;
  /** Opt-in Danbooru tag + character wiki RAG lookup (cached in local SQLite). */
  llm_online_rag_enabled?: boolean;
  /** OAuth client id presented to xAI; empty until an operator supplies one. */
  llm_xai_client_id: string;
  /** Scope override for the xAI sign-in; empty means the backend default. */
  llm_xai_scope: string;
  /** Disable the 7-day gallery image auto-expiry entirely (default: false). */
  gallery_never_expire: boolean;
  /**
   * When true, video outputs are NOT automatically saved to the gallery.
   * The frontend receives the raw output path and must explicitly call
   * `save_video_to_gallery_manual` to persist the clip. Mirrors the
   * image-side `manualSaveMode` toggle.
   */
  manual_save_mode: boolean;
  /** Folders the desktop gallery shows in place, without copying. Desktop only. */
  linked_gallery_folders?: string[];
  /** Live preview decoding method passed to ComfyUI `--preview-method` (default: "auto"). */
  preview_method?: "auto" | "latent2rgb" | "taesd" | "none";
  /** Amount of VRAM in GB to leave free via `--reserve-vram` (0 = disabled). */
  reserve_vram_gb?: number;
  /** Automatically restart managed ComfyUI when a CUDA/HIP OOM error occurs. */
  restart_on_oom?: boolean;
}

export interface ThemeTone {
  main: string;
  sub: string;
  trim: string;
  background: string;
  text: string;
}

export interface ThemeProfile {
  id: string;
  name: string;
  palette: "mooshie" | "nord" | "solarized" | "gruvbox" | "catppuccin" | "custom";
  dark: ThemeTone;
  light: ThemeTone;
  background_image: string | null;
  background_fade: number;
  logo_image: string | null;
  hide_branding: boolean;
}

/** The local MCP server for AI assistants (`get_mcp_status`). */
export interface McpStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  /** Endpoint to give the assistant, e.g. `http://127.0.0.1:3210/mcp`. */
  url: string;
  /** Bearer token every request must send. */
  token: string;
  /** Why an enabled server is not running (port taken, ...). */
  error: string | null;
  /** Models with a saved txt2img setup the server can reuse. */
  setups: number;
  /** `url` with the token in the path, for apps that take only a URL. */
  local_connector_url: string;
  /** Whether the built-in Cloudflare quick tunnel is switched on. */
  tunnel: boolean;
  tunnel_status: McpTunnelStatus;
  /** The tunnel's public address with the token in the path, while it runs. */
  tunnel_connector_url: string | null;
  /** The owner's own public https address, or "". */
  public_url: string;
  public_connector_url: string | null;
}

export interface McpTunnelStatus {
  state: "off" | "downloading" | "starting" | "running" | "error";
  url: string | null;
  error: string | null;
}

export interface QueueInfo {
  queue_running: unknown[];
  queue_pending: unknown[];
  /** Ordered queue positions from the server's fair-queue tracker. */
  queue_positions?: Array<{
    prompt_id: string;
    position: number;
    /** Only present for admin/moderator callers. */
    username?: string | null;
  }>;
}

/** A single row in the queue panel, covering both running and pending items. */
export interface QueuePanelItem {
  promptId: string;
  /** 1-based position among the current user's pending items (0 = running). */
  userPosition: number;
  /** Short summary derived from the prompt text. */
  summary: string;
  /** Model name used for this generation. */
  modelName: string;
  /** Image dimensions, e.g. "1024x768". */
  dimensions: string;
  /** Batch size, e.g. "x4". Empty string when batch = 1. */
  batchLabel: string;
  /** Elapsed seconds for the currently-running item; undefined for pending. */
  elapsedSecs?: number;
  /** True when this item is currently running in ComfyUI. */
  running: boolean;
}

export interface QueueDisplayItem {
  id: string;
  promptId: string;
  number?: number;
  mode?: string;
  summary: string;
  raw: unknown;
}

export interface CategoryThresholds {
  general: number;
  character: number;
  copyright: number;
  artist: number;
  meta: number;
  rating: number;
}

export interface TagResult {
  name: string;
  confidence: number;
}

export interface InterrogationResult {
  character_tags: TagResult[];
  artist_tags: TagResult[];
  general_tags: TagResult[];
  copyright_tags: TagResult[];
  meta_tags?: TagResult[];
  rating_tags: TagResult[];
  /** Reaches the interrogated image server-side, for `describeImage`. */
  image_token?: string;
  /** Set when Kaloscope ran; absent when artist detection is off. */
  artist_detection?: {
    /** The threshold the run used (0-1). */
    threshold: number;
    /** Best guesses under the threshold, highest first. */
    below_threshold: TagResult[];
  };
}

/** One selectable tagger, plus whether its files are already on disk. */
export interface InterrogatorModelStatus {
  id: string;
  label: string;
  group: string;
  description: string;
  repo: string | null;
  size_bytes: number;
  input_size: number;
  downloaded: boolean;
  is_custom: boolean;
  /** The Kaloscope artist detector: shown in the downloaded list, never in the tagger picker. */
  is_artist_detector: boolean;
  recommended: boolean;
  requires_python: boolean;
  default_thresholds: CategoryThresholds;
  supported_categories: string[];
  license_note?: string | null;
}

export interface TaggerPythonStatus {
  python_available: boolean;
  python_path: string | null;
  has_torch: boolean;
  has_timm: boolean;
  has_safetensors: boolean;
  has_gpu: boolean;
  missing_packages: string[];
}

export interface BatchZipEntry {
  filename: string;
  content: string;
}

export interface GpuWorkerConfig {
  gpu_index: number;
  port: number | null;
  enabled: boolean;
  label: string | null;
  vram_mode: string | null;
  remote_url?: string | null;
  on_demand?: boolean;
  auth_token?: string | null;
  provider?: string | null;
  idle_shutdown_minutes?: number | null;
}

export interface GpuWorkerInfo {
  worker_id: number;
  port: number;
  status: string;
  reserved: boolean;
  label: string;
  is_remote?: boolean;
  remote_url?: string | null;
  on_demand?: boolean;
  has_auth_token?: boolean;
  provider?: string | null;
  idle_shutdown_minutes?: number | null;
}

export interface GpuWorkerStatus {
  id: number;
  gpu_index: number;
  label: string;
  port: number;
  status: "stopped" | "starting" | "idle" | "running" | "error" | "disabled";
  reserved: boolean;
  is_remote: boolean;
  remote_url?: string | null;
  on_demand: boolean;
  has_auth_token?: boolean;
  provider?: string | null;
  idle_shutdown_minutes?: number | null;
}

export interface ColabPairingPayload {
  v: number;
  url: string;
  token: string;
  label?: string | null;
  idle_minutes?: number | null;
  drive_mounted?: boolean | null;
}

export interface ColabWorkerStatus {
  provider: string;
  gpu_name?: string | null;
  vram_total_mb?: number | null;
  vram_free_mb?: number | null;
  drive_mounted: boolean;
  model_storage: string;
  idle_shutdown_minutes: number;
  idle_seconds_remaining?: number | null;
  active_downloads: number;
  busy: boolean;
  remote_downloads_supported: boolean;
}

export interface RemoteWorkerProbeResult {
  ok: boolean;
  normalized_url: string;
  device_name?: string | null;
  vram_total_mb?: number | null;
  vram_free_mb?: number | null;
  comfyui_version?: string | null;
  error?: string | null;
  colab_status?: ColabWorkerStatus | null;
}

export interface GpuStats {
  index: number;
  name: string;
  vram_used_mb: number;
  vram_total_mb: number;
  gpu_util: number;
  temperature: number;
  power_draw_w: number;
  worker: GpuWorkerInfo | null;
}

export interface LlmGpu {
  name: string;
  vram_mb: number;
  vendor: string;
}

export interface LlmHardware {
  gpus: LlmGpu[];
  total_vram_mb: number;
  system_ram_mb: number;
  recommended_model_id: string;
}

export interface LlmVariant {
  format: "gguf";
  quant: string | null;
  size_mb: number;
  vram_mb: number;
  repo: string;
  file: string;
  /** Vision projector loaded beside `file`; null for text-only models. */
  mmproj: string | null;
  /**
   * Mixture-of-experts models only: VRAM needed with the experts kept in
   * system RAM, for cards too small for `vram_mb`. Null for dense models.
   */
  cpu_moe_vram_mb: number | null;
}

export interface LlmCatalogEntry {
  id: string;
  name: string;
  /** A captioner only describes images and is never the assistant model. */
  purpose: "tag_upsampler" | "natural_language" | "captioner";
  families: string[];
  variants: LlmVariant[];
  pros: string;
  cons: string;
  best_for: string;
  /** A large download offered to those who can run it, never recommended by default. */
  opt_in: boolean;
}

export interface LlmStatus {
  installed_models: string[];
  active_model: string | null;
  server_running: boolean;
  external_enabled: boolean;
  external_vision?: boolean | null;
  describe_model?: string | null;
  model_tier?: string;
  online_rag_enabled?: boolean;
}

export interface RagCanonEntry {
  tag: string;
  series?: string | null;
  summary: string;
  traits: string[];
  source: string;
}

export interface PromptRagResult {
  promptBlock: string;
  characters: string[];
  copyrights: string[];
  artists: string[];
  tags: string[];
  canon: RagCanonEntry[];
  onlineUsed: boolean;
}

export interface PromptAssistantOpts {
  length?: "short" | "medium" | "detailed";
  include_artists?: boolean;
  /** The change to make. Non-empty turns an enhance into an edit of the prompt. */
  instruction?: string;
  /** One optional label per attached reference image, in the same order. */
  reference_labels?: string[];
  /**
   * Saved characters the request refers to, with their look and memory notes
   * (`characterNotesBlock`). Only an external provider is sent it.
   */
  character_notes?: string;
  /** User-defined Enhance concept recipes rendered for the system prompt. */
  recipes?: string;
  /**
   * Non-empty live prompt currently sitting in the main editor, passed as loose
   * context when "Include current prompt" is unticked.
   */
  live_prompt?: string;
  /** From the Enhance chat: the answer may start with a `<reply>` block for the user. */
  chat?: boolean;
}

/** Ids of the external LLM providers the backend registry knows about. */
export type LlmProviderId =
  | "chatgpt"
  | "gemini-cli"
  | "anthropic"
  | "openai"
  | "xai"
  /** xAI reached with a signed-in session, so a SuperGrok subscription pays. */
  | "xai-oauth"
  | "openrouter"
  | "comfy"
  | "nous"
  | "custom";

/**
 * Provider settings as the backend reports them. The API key is deliberately
 * absent: it is stored in Rust config and never crosses into the frontend.
 */
export interface LlmProviderState {
  provider: LlmProviderId | string;
  base_url: string;
  model: string;
  /** Tried in order when `model` times out, is rate limited or the server fails. */
  fallback_models: string[];
  /** Selected OpenRouter preset id ("free" | "balanced" | "quality" | "custom"). */
  openrouter_preset: string;
  /** An installed local model answers when the provider cannot. */
  fallback_local: boolean;
  api_key_configured: boolean;
  /** The provider has a sign-in flow this build implements. */
  oauth: boolean;
  companion: boolean;
  signed_in: boolean;
  /** The external provider, not the bundled local model, is what runs. */
  enabled: boolean;
  /**
   * OAuth client id override for xAI, or empty for the shared one below. Unlike
   * the API key this is not a secret (OAuth client ids are public by design), so
   * it round-trips to the UI for whoever set it up to see.
   */
  xai_client_id: string;
  /** Scope override for the xAI sign-in, or empty for the built-in default. */
  xai_scope: string;
  /** The client id sign-in uses while the override is empty, shown as its hint. */
  xai_client_id_default: string;
  model_tier?: string;
  online_rag_enabled?: boolean;
  configured_providers?: string[];
}

/** The one-time code the xAI device sign-in wants typed on xAI's page. */
export interface LlmDeviceCode {
  provider: string;
  user_code: string;
  verification_uri: string;
  /** Pre-filled URL when the server offers one, else the bare page. */
  verification_uri_complete: string;
}

export type OpenRouterPresetId = "free" | "balanced" | "quality";

export interface OpenRouterPreset {
  primary_model: string;
  fallback_models: string[];
  supports_vision: boolean;
  supports_reasoning: boolean;
  note: string;
}

export interface LlmPresetManifest {
  version: number;
  updated_at: string;
  openrouter: {
    free: OpenRouterPreset;
    balanced: OpenRouterPreset;
    quality: OpenRouterPreset;
  };
}

export interface OpenRouterKeyStatus {
  is_free_tier: boolean;
  limit: number | null;
  limit_remaining: number | null;
  usage: number;
}

/** Cloud voice, video, and partner-node providers that run on the user's own key. */
export type CloudProviderId = "elevenlabs" | "fal" | "segmind" | "comfy";

export type SparseAttentionMode = "" | "spark-attn" | "sol-attn" | "vsa";
export type TorchCompileBackend = "inductor" | "cudagraphs";
export type SeamlessTilingMode = "off" | "both" | "x" | "y";

export type ComfyH3Model =
  | "minimax_h3"
  | "minimax_h3_max"
  | "minimax_h3_max_turbo"
  | "comfy_cloud_h3"
  | "veo_3_1"
  | "veo_3_1_fast"
  | "veo_3_1_lite"
  | "grok_video_1_5"
  | "grok_video_1_5_lite"
  | "ltx_2_5_fast"
  | "ltx_2_5_pro"
  | "flux_3_video"
  | "flux_3_1_video"
  | "flux_3_1_video_fast";

export interface ComfyCreditsStatus {
  configured: boolean;
  eligible: boolean;
  has_credits: boolean;
  has_purchased_credits: boolean;
  effective_balance_usd: number;
  prepaid_balance_usd: number;
  cloud_credit_balance_usd: number;
  currency: string;
  error: string | null;
}

/** Which cloud providers the current account has a key for (`cloud_key_status`). */
export type CloudKeyStatus = Record<CloudProviderId, boolean>;

/** Owner key fields that can read their key from an environment variable. */
export type KeyEnvField = "civitai" | "hf" | "novelai" | CloudProviderId | "llm";

/** A key field that names a variable. Carries the name, never the value. */
export interface EnvKeyRef {
  name: string;
  /** Whether the variable holds a value in MooshieUI's environment. */
  set: boolean;
}

export interface KeyEnvStatus {
  /** Only the instance owner may name variables; false for everyone else. */
  available: boolean;
  keys: Partial<Record<KeyEnvField, EnvKeyRef>>;
}

export interface SemanticStatus {
  model_installed: boolean;
  ort_ready: boolean;
  indexing: boolean;
  indexed_count: number;
  total_count: number;
}

export interface SemanticDownloadProgress {
  file: string;
  downloaded: number;
  total: number;
  percent: number;
  done: boolean;
}

export interface SemanticIndexProgress {
  done: number;
  total: number;
  indexing: boolean;
}

export interface SemanticMatch {
  path: string;
  score: number;
}

export interface SemanticMapPoint {
  path: string;
  x: number;
  y: number;
  cluster_id: number;
}

export interface SemanticCluster {
  id: number;
  label: string;
  count: number;
  color: string;
}

export interface SemanticImageMap {
  points: SemanticMapPoint[];
  clusters: SemanticCluster[];
}

/** Local loopback bridge for the MooshieUI browser extension (`get_extension_bridge_status`). */
export interface ExtensionBridgeStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  url: string;
  token: string;
  error: string | null;
  setups: number;
}

export type ExtensionActionPayload =
  | {
      kind: "image";
      target: string;
      temp_filename?: string | null;
      gallery_filename?: string | null;
      filename?: string;
      mime_type?: string;
      source_url?: string | null;
      page_title?: string | null;
    }
  | {
      kind: "text";
      target: string;
      text: string;
      negative?: string | null;
      name?: string | null;
      tags?: string[] | null;
      source_url?: string | null;
    }
  | {
      kind: "media";
      media_kind: "audio" | "video";
      target: "music_style" | "music_link" | "video_scene";
      url?: string | null;
      temp_filename?: string | null;
      filename?: string | null;
      source_url?: string | null;
    }
  | {
      kind: "reveal_gallery";
      filename: string;
    };
