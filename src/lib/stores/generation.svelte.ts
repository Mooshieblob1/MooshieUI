import { ipcStore, userScopedKey } from "../utils/ipc.js";
import { triggerSync } from "../utils/syncTrigger.js";
import { compileTimeline, isTimelineActive } from "../utils/timelineProvider.js";
import {
  buildRegionalContextPrompt,
  mergeRegionalPromptText,
  parseRegionalPrompt,
  parseScheduledPrompt,
} from "../utils/promptSchedule.js";
import { parseSegmentDetailPrompt } from "../utils/promptSegmentDetail.js";
import {
  joinPromptBoxes,
  mergeComfyTags,
  mergeNovelAiTags,
  sanitizePromptForSend,
} from "../utils/promptSanitize.js";
import { expandRandomPrompt, hasRandomSyntax } from "../utils/randomPrompt.js";
import { stripPromptComments } from "../utils/promptComments.js";
import { animaCameraPrompt, appendAnimaCameraPrompt, normalizeAnimaCamera } from "../utils/animaCamera.js";
import { extractScaleFromModel } from "../utils/upscalers.js";
import {
  TURBO_MODEL_VARIANTS,
  familyUsesTagPrompts,
  signalsIndicateVPred,
  familyRequiresSeparateClip,
  familyIsSdxlLike,
  familySupportsBreakChunking,
  toTurboModelVariant,
} from "../utils/modelFamily.js";
import {
  detectModelKind,
  readModelSpec,
  setActiveTargetWorkerId,
  type ModelKind,
  type ModelSpec,
} from "../utils/api.js";
import { findFamily, registeredMode, registeredSampling, slotMatches } from "../utils/architectures.js";
import { locale } from "./locale.svelte.js";
import {
  BETA57_SCHEDULER,
  GENERIC_SAMPLING,
  MOODY_MOSS_BASE_SIZE,
  MOODY_MOSS_NEGATIVE,
  MOODY_MOSS_SAMPLING,
  isMoodyMossFilename,
  recommendedSamplingFor,
  type SamplingRecommendation,
} from "../utils/samplingRecommendation.js";
import { H3_TURBO_LORA, h3TurboPreset } from "../utils/h3Models.js";
import {
  MAX_CONTROLNET_SLOTS,
  createControlNetSlot,
  normalizeControlNetSlots,
  serializeControlNetSlots,
  toActiveControlNetPayloads,
  type ControlNetSlot,
} from "../utils/controlnetSlots.js";
import {
  MOODY_MOSS_FINISH_DEFAULTS,
  moodyMossFinishPayload,
  restoreMoodyMossSettings,
  type MoodyMossSettings,
} from "../utils/moodyMoss.js";
import { artistTagPromptBody } from "../utils/artistTag.js";
import {
  deleteModelParamSnapshot,
  getModelParamSnapshot,
  modelMemoryKey,
  pruneMissingLoras,
  readModelParamMemoryFromStorage,
  upsertModelParamSnapshot,
  writeModelParamMemoryToStorage,
  type ModelParamMemoryMap,
  type ModelParamSnapshot,
} from "../utils/modelParamMemory.js";
import {
  KREA2_EDIT_LORAS,
  KREA2_EDIT_MAX_REFERENCES,
  installedKrea2EditLora,
  parseKrea2EditMethod,
  type Krea2EditMethod,
} from "../utils/krea2Edit.js";
import { KREA2_REFUSAL_LORA_STRENGTH, krea2RefusalLoraToApply, pickKrea2Encoder } from "../utils/krea2Encoder.js";
import {
  MULTI_ANGLE_LORA,
  cameraAnglePhrase,
  clampAzimuth,
  clampDistance,
  clampElevation,
  installedMultiAngleLora,
  multiAngleLoraToApply,
} from "../utils/cameraAngle.js";
import {
  NAI_EFFORT_HIGH,
  NOVELAI_CURATE,
  NOVELAI_DEFAULTS,
  NOVELAI_MEDIUM_EFFORT,
  appendNovelAiCurateUc,
  findNovelAiModel,
  effectiveNovelAiModelForAction,
  novelAiUsesMediumEffort,
  isNovelAiModel,
  snapNovelAiDimension,
  toNovelAiSampler,
  novelAiMaxCharacters,
  NOVELAI_MAX_VIBES,
  NOVELAI_MAX_DIRECTOR_REFERENCES,
  novelAiActiveDirectorReferenceCount,
  novelAiEffortForcedByPreciseReference,
} from "../utils/novelaiModels.js";
import { translatePromptWeightSyntax } from "../utils/promptWeightSyntax.js";
import {
  H3_DIFFUSION_MARKERS,
  H3_MAX_REF_IMAGES,
  H3_MAX_REF_VIDEOS,
  H3_TURBO_DEFAULT_STEPS,
  resolveVideoAcceleration,
  H3_TURBO_MAX_STEPS,
  H3_TURBO_MIN_STEPS,
  clampH3Megapixels,
  computeH3Dimensions,
  computeH3FrameLength,
  computeVideoDimensions,
  computeVideoFrameLength,
  nativeVideoFps,
} from "../utils/videoParams.js";
import {
  COMFY_VIDEO_MODELS,
  DEFAULT_COMFY_VIDEO_MODEL,
  coerceComfyVideoModelForVariant,
  comfyVideoModelSpec,
  normalizeComfyVideoResolution,
  snapComfyVideoDuration,
} from "../utils/comfyVideo.js";
import {
  findComfyPartnerImageModel,
  isComfyPartnerImageModel,
  normalizePartnerImageOptions,
} from "../utils/comfyImageModels.js";
import type { NaiLanguageChoice } from "../utils/naiLanguage.js";
import {
  clampEnhanceNoise,
  clampEnhanceStrength,
  clampMagnitude,
  isEnhanceScaleChoice,
  MAGNITUDE_DEFAULT,
  NOVELAI_ENHANCE_UPSCALE_METHOD,
  type EnhanceScaleChoice,
} from "../utils/novelaiEnhance.js";
import type { ModelFamily, TurboModelVariant } from "../utils/modelFamily.js";
import { shouldKeepSplitVae } from "../utils/splitVae.js";
import { findWanLowNoisePartner, WAN_LOW_NOISE_SLOT, wanVariant } from "../utils/wanModels.js";
import type {
  ExtraPromptBox,
  GenerationMode,
  GenerationParams,
  LoraEntry,
  NovelAiCharacter,
  NovelAiDirectorReference,
  NovelAiEnhance,
  NovelAiFaceDetail,
  NovelAiMultiCharPr,
  NovelAiParams,
  NovelAiVibe,
  NovelAiVibeEncoding,
  RegionalPromptSelection,
  RegionalPromptStrategy,
  ResumeStage,
  SeamlessTilingMode,
  SparseAttentionMode,
  TorchCompileBackend,
  VideoAspectRatio,
  VideoEngine,
  VideoVariant,
  VideoAcceleration,
  VideoTurboPreset,
  VideoVdnPrecision,
  VideoWanMode,
  ComfyH3Model,
} from "../types/index.js";
import { models } from "./models.svelte.js";
import { styles } from "./styles.svelte.js";
import { promptPresets } from "./promptPresets.svelte.js";
import { wildcards } from "./wildcards.svelte.js";
import { loraTriggers } from "./loraTriggers.svelte.js";
import { insertTrigger, removeTrigger } from "../utils/loraTriggerText.js";

const STORE_KEY = "generation-settings";
const PROMPT_HISTORY_KEY = "mooshieui.promptHistory.v1";
const MAX_PROMPT_HISTORY = 100;

/** ModelSpec fields the model info panel renders; a spec with none is treated as empty. */
const MODEL_SPEC_DISPLAY_FIELDS = [
  "title",
  "author",
  "description",
  "architecture",
  "hash",
  "resolution",
  "prediction_type",
  "trigger_phrase",
  "usage_hint",
  "tags",
  "license",
  "thumbnail",
  "date",
  "implementation",
  "hash_sha256",
  "merged_from",
  "preprocessor",
  "encoder_layer",
  "sai_model_spec",
  // Any declared modelspec.* field at all is worth opening the panel for: the
  // panel renders unrecognised fields in its catch-all section.
  "modelspec_keys",
] as const;

/** Every model signal cleared — used for no model, unsupported files, and failed detection. */
const UNKNOWN_MODEL_METADATA = {
  modelspecPredictionType: null,
  modelspecPredictKey: null,
  modelspecHeaderVPred: false,
  modelFamily: "unknown" as ModelFamily,
  modelIsSdxlLike: false,
  modelTurboVariant: "none" as TurboModelVariant,
  modelRecommendedVae: null,
  modelRecommendedClipModel: null,
  modelRecommendedClipType: null,
};

/**
 * The NovelAI settings the UI owns, held in the exact shape they are sent in.
 *
 * Kept in wire shape (snake_case) rather than mirrored into camelCase fields
 * because `toParams()` maps by hand and a mismatch there fails silently. The
 * three omitted fields are derived at send time (`model`, `action`, `outpaint_upscale_2x`).
 */
export type NovelAiSettings = Omit<
  NovelAiParams,
  "model" | "action" | "outpaint_upscale_2x"
>;

/** NovelAI's own recommended starting point. Mirrors `novelai/params.rs`. */
export function createDefaultNovelAiSettings(): NovelAiSettings {
  return {
    // High is what V5 Full always ran, so nobody's cost or output changes
    // until they pick Medium.
    effort: NAI_EFFORT_HIGH,
    sampler: NOVELAI_DEFAULTS.sampler,
    noise_schedule: NOVELAI_DEFAULTS.noiseSchedule,
    cfg_rescale: NOVELAI_DEFAULTS.cfgRescale,
    uncond_scale: 1.0,
    dynamic_thresholding: false,
    variety_plus: false,
    transparent_background: false,
    quality_toggle: true,
    quality_preset: 0,
    uc_preset: 0,
    legacy_uc: false,
    characters: [],
    use_coords: false,
    strength: 0.7,
    noise: 0,
    inpaint_strength: 1.0,
    focused_inpainting: false,
    outpaint_max_resolution: false,
    add_original_image: true,
    vibes: [],
    normalize_reference_strength: false,
    director_references: [],
    local_post_process: false,
    local_checkpoint: null,
    local_architecture: null,
    local_is_vpred: false,
    local_model_category: null,
    local_use_split_model: false,
    local_clip_model: null,
    local_clip_type: null,
    local_vae: null,
    local_architecture_files: {},
    local_sampler: null,
    local_scheduler: null,
    local_cfg: null,
    local_sampling_override: false,
    local_prompt_mode: "scene",
    local_positive_prompt: null,
    local_negative_prompt: null,
    local_loras: [],
    local_pass_order: "refine_then_faces",
    save_pre_face_detail: false,
    face_detail: createDefaultNovelAiFaceDetail(),
    multi_char_pr: createDefaultNovelAiMultiCharPr(),
    enhance: createDefaultNovelAiEnhance(),
  };
}

/** Defaults for the queued NovelAI Enhance refiner pass. Mirrors `NovelAiEnhance::default`. */
export function createDefaultNovelAiEnhance(): NovelAiEnhance {
  return {
    scale: "1x",
    magnitude: MAGNITUDE_DEFAULT,
    use_advanced: false,
    strength: 0.5,
    noise: 0,
  };
}

/** Defaults for experimental multi-character Precise Reference isolation. Mirrors `NovelAiMultiCharPr::default`. */
export function createDefaultNovelAiMultiCharPr(): NovelAiMultiCharPr {
  return {
    enabled: false,
    strategy: "sheet",
    sheet_cutout: true,
    locator: "yolo",
    detector_model: "person_yolov8m-seg.pt",
    threshold: 0.35,
    padding: 1.2,
    strength: 0.65,
    feather: 24,
    anlas_policy: "fit_free",
  };
}

/** Defaults for the NovelAI face detailer. Mirrors `NovelAiFaceDetail::default`. */
export function createDefaultNovelAiFaceDetail(): NovelAiFaceDetail {
  return {
    enabled: false,
    detailer_engine: "novelai",
    detector_model: "Anzhc Face seg 640 v4 y11n.pt",
    threshold: 0.4,
    padding: 1.5,
    max_faces: 3,
    // 1024 puts a square crop exactly on the free window's one-megapixel edge.
    guide_size: 1024,
    strength: 0.5,
    // Only consulted once the user unlinks; until then the detailer follows the
    // main steps slider. The free window's ceiling, so it never costs Anlas.
    steps: 28,
    steps_linked: true,
    feather: 20,
    prompt_mode: "auto",
    custom_prompt: "",
    anlas_policy: "fit_free",
    tagger_threshold: 0.4,
    use_seg_mask: true,
    color_match: true,
    max_face_ratio: 0.0,
    repaint_mode: "img2img",
    keep_character_reference: false,
    effort: "high",
    disable_variety_plus: true,
  };
}

/** Sampler, schedule and CFG for the NovelAI local pass on `filename`. */
function localPassSamplingFor(filename: string, spec: ModelSpec | null): SamplingRecommendation {
  const turbo = toTurboModelVariant(spec?.turbo_model_variant) !== "none";
  return recommendedSamplingFor(filename, spec?.family, turbo) ?? GENERIC_SAMPLING;
}

/**
 * Map a recommended companion file onto what is actually installed.
 *
 * The backend recommends a plain filename; the installed list may carry the
 * same file under a subfolder ("clip/te.safetensors"). An exact hit wins, then
 * a basename match, and failing both the recommendation is kept so ComfyUI
 * reports the missing file rather than the app silently loading nothing.
 */
function matchInstalledModel(name: string | null | undefined, installed: string[]): string | null {
  const wanted = name?.trim();
  if (!wanted) return null;
  if (installed.includes(wanted)) return wanted;
  const basename = (path: string) => path.split(/[\\/]/).pop() ?? path;
  return installed.find((candidate) => basename(candidate) === basename(wanted)) ?? wanted;
}

/** A blank character prompt, centred. */
export function createNovelAiCharacter(): NovelAiCharacter {
  return {
    prompt: "",
    negative_prompt: "",
    center: { x: 0.5, y: 0.5 },
    enabled: true,
  };
}

/** A completed stage of the run currently paused (see `GenerationStore.pausedStages`). */
export interface PausedStage {
  /** Params the stage was submitted with, minus its own resume history. */
  params: GenerationParams;
  /** Resolved seed the stage sampled with. */
  seed: string;
  /** Prompt that produced the stage, for reference. */
  promptId: string;
  /** GPU worker that ran it, when known. */
  workerId?: number;
}

export interface PreparedUserPrompts {
  /** Raw joined, comment-stripped prompt boxes (before presets/wildcards), for Enhance Chat fingerprint matching. */
  rawPositive: string;
  rawNegative: string;
  rawCharacters: NovelAiCharacter[];
  /**
   * Resolved user prompt after inline/active prompt chunks, wildcards, and `<segment:...>`
   * extraction, BEFORE settings (stylePreset, artist styles, camera controls,
   * autoQualityTags, disablesNegativePrompt, weight translation, model sanitization).
   */
  positive: string;
  negative: string;
  characters: NovelAiCharacter[];
  detailSegments: ReturnType<typeof parseSegmentDetailPrompt>["segments"];
}

export interface GenerationToParamsOptions {
  /** Pre-prepared (and possibly recipe-adapted) user prompts; skips re-rolling wildcards and prompt chunks. */
  preparedPrompts?: PreparedUserPrompts;
  fixedPresetChoices?: ReadonlyMap<string, string>;
  /** When false, positive_regions is omitted (regional inpaint chain). */
  includeConditioningRegions?: boolean;
  /**
   * Extra positive tags merged right after the Artist Styles slot. The Style
   * Creator passes a fragment for an unsaved artist combination here.
   */
  extraPositive?: string;
  /**
   * Extra negative tags merged after the UC of active styles and chunks: the
   * UC of a style or chunk a caller applies itself (a style's thumbnail, a
   * portrait's picked styles and chunks).
   */
  extraNegative?: string;
  /** Skip the active Artist Styles fragment and its UC (the Style Creator supplies its own). */
  skipActiveStyles?: boolean;
  /**
   * Prompts for a picture of its own (a saved character's portrait), used
   * instead of everything the prompt area would send: the prompt boxes, the
   * extra boxes, the NovelAI character boxes, active chunks and the camera
   * angle phrase. Inline chunk tokens in them still resolve, and quality tags
   * and the style preset are still added as for any generation.
   */
  prompts?: { positive: string; negative: string };
  /**
   * Seed to use instead of the store's seed, as the same string form the
   * store holds. Lets a caller pin one seed across several submissions
   * without touching the user's setting.
   */
  seed?: string;
  /**
   * Build params for a job that is not part of the pause/resume flow (Refine,
   * the regional inpaint chain): no pause step or resume stages are sent, the
   * seed resolves from `seed`/the store rather than from the paused run, and
   * style transfer and Anima TeaCache are not switched off on a pause's account.
   */
  outsidePausedRun?: boolean;
  overrides?: Partial<
    Pick<
      GenerationParams,
      | "mode"
      | "input_image"
      | "mask_image"
      | "positive_prompt"
      | "denoise"
      | "differential_diffusion"
      | "resume_edit_image"
      | "resume_edit_mask"
    >
  >;
}

interface ModelPreset {
  steps: number;
  cfg: number;
  samplerName: string;
  scheduler: string;
  width: number;
  height: number;
  upscaleDenoise?: number;
  /** FluxGuidance override (guidance-distilled families that read it in the template, e.g. Kontext). */
  fluxGuidance?: number;
  /** Sampler to use when `samplerName` is absent from the backend's enumerated list. Defaults to "euler". */
  samplerFallback?: string;
}

type StylePresetId = "none" | "anime" | "cinematic" | "photoreal" | "digital_art" | "line_art";

// `satisfies` ties the runtime list to the shared union in types/index.ts, so a
// mode added here without updating that union is a compile error rather than a
// silent drift across the gallery/progress/save-to-gallery consumers.
const GENERATION_MODES = [
  "txt2img",
  "img2img",
  "inpainting",
  "outpainting",
  "image_edit",
  "video",
] as const satisfies readonly GenerationMode[];

interface ModeToggleState {
  differentialDiffusion: boolean;
  upscaleEnabled: boolean;
  controlnetEnabled: boolean;
  facefixEnabled: boolean;
  smartGuidance: boolean;
}

type ModeToggleStates = Record<GenerationMode, ModeToggleState>;

function isGenerationMode(value: unknown): value is GenerationMode {
  return typeof value === "string" && GENERATION_MODES.includes(value as GenerationMode);
}

function defaultModeToggleState(): ModeToggleState {
  return {
    differentialDiffusion: false,
    upscaleEnabled: false,
    controlnetEnabled: false,
    facefixEnabled: false,
    smartGuidance: false,
  };
}

function createDefaultModeToggles(): ModeToggleStates {
  return {
    txt2img: defaultModeToggleState(),
    img2img: defaultModeToggleState(),
    inpainting: defaultModeToggleState(),
    outpainting: defaultModeToggleState(),
    image_edit: defaultModeToggleState(),
    video: defaultModeToggleState(),
  };
}

function booleanOrDefault(value: unknown, fallback: boolean): boolean {
  return typeof value === "boolean" ? value : fallback;
}

/**
 * Which prompt the UI is editing.
 *
 * Only the image/video boundary splits, not every mode: H3 is prompted in prose
 * and the image models in danbooru tags, so carrying one across is never what
 * anyone meant. Within the image side people move a prompt between txt2img,
 * img2img and inpainting constantly, so those keep sharing one bucket.
 */
type PromptBucketId = "image" | "video";

/** Everything that swaps together when crossing the image/video boundary. */
interface PromptBucket {
  positivePrompt: string;
  negativePrompt: string;
  extraPositiveBoxes: ExtraPromptBox[];
  extraNegativeBoxes: ExtraPromptBox[];
}

type PromptBuckets = Record<PromptBucketId, PromptBucket>;

function newBoxId(): string {
  return crypto.randomUUID?.() || `${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

function sanitizePromptBoxes(raw: unknown): ExtraPromptBox[] {
  return (Array.isArray(raw) ? raw : [])
    .filter((b: unknown) => !!b && typeof b === "object")
    .map((b: any) => ({
      id: typeof b.id === "string" && b.id ? b.id : newBoxId(),
      name: typeof b.name === "string" ? b.name : "",
      content: typeof b.content === "string" ? b.content : "",
    }));
}

function promptBucketFor(mode: GenerationMode): PromptBucketId {
  return mode === "video" ? "video" : "image";
}

function emptyPromptBucket(): PromptBucket {
  return {
    positivePrompt: "",
    negativePrompt: "",
    extraPositiveBoxes: [],
    extraNegativeBoxes: [],
  };
}

function createDefaultPromptBuckets(): PromptBuckets {
  return { image: emptyPromptBucket(), video: emptyPromptBucket() };
}

function normalizePromptBuckets(value: unknown): PromptBuckets {
  const normalized = createDefaultPromptBuckets();
  if (!value || typeof value !== "object") return normalized;

  const raw = value as Record<string, Partial<PromptBucket> | undefined>;
  for (const id of ["image", "video"] as PromptBucketId[]) {
    const bucket = raw[id];
    if (!bucket || typeof bucket !== "object") continue;
    normalized[id] = {
      positivePrompt: typeof bucket.positivePrompt === "string" ? bucket.positivePrompt : "",
      negativePrompt: typeof bucket.negativePrompt === "string" ? bucket.negativePrompt : "",
      extraPositiveBoxes: sanitizePromptBoxes(bucket.extraPositiveBoxes),
      extraNegativeBoxes: sanitizePromptBoxes(bucket.extraNegativeBoxes),
    };
  }

  return normalized;
}

function normalizeModeToggles(value: unknown): ModeToggleStates {
  const normalized = createDefaultModeToggles();
  if (!value || typeof value !== "object") return normalized;

  const rawStates = value as Record<string, Partial<ModeToggleState> | undefined>;
  for (const mode of GENERATION_MODES) {
    const rawState = rawStates[mode];
    if (!rawState || typeof rawState !== "object") continue;
    const defaults = normalized[mode];
    normalized[mode] = {
      differentialDiffusion: booleanOrDefault(rawState.differentialDiffusion, defaults.differentialDiffusion),
      upscaleEnabled: booleanOrDefault(rawState.upscaleEnabled, defaults.upscaleEnabled),
      controlnetEnabled: booleanOrDefault(rawState.controlnetEnabled, defaults.controlnetEnabled),
      facefixEnabled: booleanOrDefault(rawState.facefixEnabled, defaults.facefixEnabled),
      smartGuidance: booleanOrDefault(rawState.smartGuidance, defaults.smartGuidance),
    };
  }

  return normalized;
}

interface StylePreset {
  id: StylePresetId;
  label: string;
  positive: string;
  negative: string;
}

/** Signature/watermark tags merged into default negative quality and style presets. */
export const STANDARD_NEGATIVE_SIGNATURE_TAGS =
  "watermark, patreon username, patreon logo, artist name, artist logo, copyright name, copyright notice";

function splitPromptTags(text: string): string[] {
  return text
    .split(",")
    .map((tag) => tag.trim())
    .filter(Boolean);
}

/** Drop Pony-style `score_N` / `score_N_up` tags, weighted or not. */
function stripScoreTags(text: string): string {
  return splitPromptTags(text)
    .filter((tag) => !/^\(*score_\d+(_up)?(:[\d.]+)?\)*$/i.test(tag))
    .join(", ");
}

function appendMissingNegativeTags(base: string): string {
  const trimmed = base.trim();
  if (!trimmed) return trimmed;

  const seen = new Set(splitPromptTags(trimmed).map((tag) => tag.toLowerCase()));
  const merged = [...splitPromptTags(trimmed)];

  for (const tag of splitPromptTags(STANDARD_NEGATIVE_SIGNATURE_TAGS)) {
    const normalized = tag.toLowerCase();
    if (!seen.has(normalized)) {
      seen.add(normalized);
      merged.push(tag);
    }
  }

  return merged.join(", ");
}

interface PromptHistoryEntry {
  id: string;
  positivePrompt: string;
  negativePrompt: string;
  mode: GenerationMode;
  stylePreset: StylePresetId;
  createdAt: number;
  favorite: boolean;
}

const STYLE_PRESETS: StylePreset[] = [
  {
    id: "none",
    label: "None",
    positive: "",
    negative: "",
  },
  {
    id: "anime",
    label: "Anime",
    positive: "anime style, vibrant colors, clean linework, detailed illustration",
    negative: appendMissingNegativeTags("photo, realistic skin texture, grainy"),
  },
  {
    id: "cinematic",
    label: "Cinematic",
    positive: "cinematic lighting, dramatic composition, film still, volumetric light",
    negative: appendMissingNegativeTags("flat lighting, low contrast"),
  },
  {
    id: "photoreal",
    label: "Photoreal",
    positive: "photorealistic, ultra-detailed, natural lighting, high dynamic range",
    negative: appendMissingNegativeTags("cartoon, anime, painting, cgi"),
  },
  {
    id: "digital_art",
    label: "Digital Art",
    positive: "digital painting, concept art, painterly details, high detail",
    negative: appendMissingNegativeTags("low detail, flat colors"),
  },
  {
    id: "line_art",
    label: "Line Art",
    positive: "line art, clean outlines, monochrome illustration",
    negative: appendMissingNegativeTags("heavy shading, photorealistic texture, noisy background"),
  },
];

/** Default quality tags for Anima models */
export const DEFAULT_ANIMA_POSITIVE_QUALITY = "newest, masterpiece, best quality, score_9, score_8, safe, highres";
export const DEFAULT_ANIMA_NEGATIVE_QUALITY = appendMissingNegativeTags(
  "worst quality, low quality, score_1, score_2, score_3, blurry, jpeg artifacts, sepia",
);

/** Default quality tags for Illustrious/NoobAI family models (SIH, NoobAI vpred, etc.) */
export const DEFAULT_ILLUSTRIOUS_POSITIVE_QUALITY = "best quality, masterpiece, absurdres, newest, very aesthetic";
export const DEFAULT_ILLUSTRIOUS_NEGATIVE_QUALITY = appendMissingNegativeTags(
  "worst quality, bad quality, low quality, lowres, artistic error, bad anatomy, extra fingers, text, signature, watermark, long body, bad hands, cropped, username",
);

/** Default quality tags for Pony Diffusion models */
export const DEFAULT_PONY_POSITIVE_QUALITY = "score_9, score_8_up, score_7_up, source_anime";
export const DEFAULT_PONY_NEGATIVE_QUALITY = appendMissingNegativeTags(
  "score_1, score_2, score_3, worst quality, low quality",
);

/** Default quality tags for Nanosaur models */
export const DEFAULT_NANOSAUR_POSITIVE_QUALITY = "newest, masterpiece, best quality, absurdres";
export const DEFAULT_NANOSAUR_NEGATIVE_QUALITY = appendMissingNegativeTags(
  "oldest, low quality, cartoon, blurry, sketch, monochrome, flat color, text, watermark",
);

/** Reference-image slots kept in the store: the most any edit family takes (FLUX 3 Klein). */
export const EDIT_REFERENCE_SLOTS = 10;

/**
 * Model-slot files (Flux.1's CLIP-L, ...) for a registered family's split
 * NovelAI local pass: the first installed file each slot accepts. The main
 * panel's auto-download covers missing ones once that family is picked there.
 */
function localSlotFiles(family: string | null, encoders: string[], vaes: string[]): Record<string, string> {
  const slots = findFamily(family)?.arch.model_slots ?? [];
  const picks: Record<string, string> = {};
  for (const slot of slots) {
    const installed = slot.category === "text_encoders" ? encoders : slot.category === "vae" ? vaes : [];
    const pick = installed.find((file) => slotMatches(slot, file));
    if (pick) picks[slot.key] = pick;
  }
  return picks;
}

class GenerationStore {
  _mode = $state<GenerationMode>("txt2img");
  lastImageMode = $state<Exclude<GenerationMode, "video">>("txt2img");
  modeToggles = $state<ModeToggleStates>(createDefaultModeToggles());
  positivePrompt = $state("");
  negativePrompt = $state("");
  extraPositiveBoxes = $state<ExtraPromptBox[]>([]);
  extraNegativeBoxes = $state<ExtraPromptBox[]>([]);
  /**
   * The prompt bucket that is *not* currently being edited, parked here until
   * the user switches back. The live fields above are always the active bucket,
   * so everything that reads or writes a prompt keeps doing so unchanged.
   */
  promptBuckets = $state<PromptBuckets>(createDefaultPromptBuckets());
  checkpoint = $state("");
  /**
   * NovelAI's half of the request. Only sent when `checkpoint` names a NovelAI
   * model, so it can be edited at any time without affecting a local
   * generation.
   */
  novelaiSettings = $state<NovelAiSettings>(createDefaultNovelAiSettings());
  /**
   * Pin the Anlas and Opus readout above the generate button.
   *
   * Display only, so it is deliberately not part of `novelaiSettings`: that
   * object is the request wire shape and every field in it is sent to NovelAI.
   *
   * On by default. The readout only renders once a NovelAI key is configured,
   * and a balance that has to be turned on is a balance nobody sees before
   * spending against it. Desktop and browser mode keep separate stores, so the
   * default is also what keeps a fresh browser client matching the desktop app.
   */
  showNovelaiUsage = $state(true);
  /**
   * Target language for the V5 prompt enhance.
   *
   * `"auto"` reads it off the prompt, which is right almost always. The override
   * exists for the case detection cannot cover: writing the idea in English and
   * wanting the prompt out in Japanese. Display only, like the usage readout, so
   * it stays out of `novelaiSettings`.
   */
  naiEnhanceLanguage = $state<NaiLanguageChoice>("auto");
  /**
   * Carry the artist tags in the current prompt through a V5 enhance, so a
   * blind rewrite does not throw away a hand-tuned artist stack. Sticky like
   * the other enhance options.
   */
  naiEnhanceKeepArtists = $state(false);
  /**
   * What the last NovelAI image Enhance was run with. The Enhance modal opens
   * on these, so someone who always enhances at 1.5x / magnitude 4 is not
   * reset to the defaults every launch. Written only when an enhance is
   * actually sent, not while the modal is being fiddled with.
   */
  naiEnhanceScaleChoice = $state<EnhanceScaleChoice>("1x");
  naiEnhanceMagnitude = $state(MAGNITUDE_DEFAULT);
  vae = $state("");
  loras = $state<LoraEntry[]>([]);
  samplerName = $state("euler_cfg_pp");
  scheduler = $state("sgm_uniform");
  #steps = $state(20);

  /**
   * Sampling steps for the main image.
   *
   * An accessor rather than a plain field so the NovelAI face detailer can
   * follow it: the detailer mirrors this value, and a hand-set detailer count
   * is an override that lasts only until this one next moves. Writing the
   * re-link here rather than at each call site means every writer gets it for
   * free (the slider, a preset, a metadata import, the NovelAI checkpoint
   * defaults), with no effect to fire and no mirrored state to drift.
   */
  get steps(): number {
    return this.#steps;
  }

  set steps(value: number) {
    if (value === this.#steps) return;
    this.#steps = value;
    // At most one settings write per override, not one per slider tick:
    // `steps_linked` goes back to true on the first move and stays there until
    // the detailer's own slider is dragged again.
    if (!this.novelaiSettings.face_detail.steps_linked) {
      this.updateNovelAiFaceDetail({ steps_linked: true });
    }
  }
  cfg = $state(1.4);
  // Decimal string ("-1" = random): 63-bit seeds exceed JS's safe-integer range.
  seed = $state("-1");
  width = $state(512);
  height = $state(512);
  batchSize = $state(1);
  /**
   * Stop the next txt2img run after this many steps (0 = run to the end).
   * Deliberately not persisted: a pause is a one-off action, and a pause step
   * surviving a restart would silently truncate the next session's first image.
   */
  pauseAtStep = $state(0);
  /**
   * Completed stages of the run currently paused, oldest first. Non-empty
   * means the next Generate continues that run from the last stage's latent
   * with whatever prompt, CFG, sampler and LoRAs are set now. In memory only:
   * the latents live in ComfyUI's execution cache, which a restart clears.
   */
  pausedStages = $state<PausedStage[]>([]);
  /**
   * The paused preview has been sent to the inpaint canvas so corrections
   * can be painted into it. While set, Generate in inpainting mode continues
   * the paused run with the painted image instead of starting an inpaint.
   */
  pausedEditArmed = $state(false);
  /**
   * Optional explicit target GPU worker (null = Auto local dispatch).
   * Kept in memory only so launching the app always starts safely on local.
   */
  targetWorker = $state<number | null>(null);

  setTargetWorker(id: number | null) {
    this.targetWorker = id;
    setActiveTargetWorkerId(this.isNovelAi || this.isComfyPartner ? null : id);
  }
  denoise = $state(0.7);
  inputImage = $state<string | null>(null);
  maskImage = $state<string | null>(null);
  growMaskBy = $state(6);
  outpaintTop = $state(0);
  outpaintBottom = $state(0);
  outpaintLeft = $state(256);
  outpaintRight = $state(256);
  outpaintFeather = $state(40);
  differentialDiffusion = $state(false);
  upscaleEnabled = $state(false);
  upscaleMethod = $state<"algorithmic" | "model" | "seedvr2" | "kandinsky_sr" | "novelai_enhance">("algorithmic");
  upscaleModel = $state<string | null>(null);
  upscaleScale = $state(2.0);
  upscaleCreativity = $state(4.0);
  /** Optional cap on the effective upscale multiplier when using a model upscaler
   *  (e.g. refine only to 2x after a 4x model), so users aren't nudged into always
   *  taking the full native scale of whatever model they picked. */
  upscaleTargetScaleEnabled = $state(false);
  upscaleTargetScale = $state(2.0);
  upscaleDenoise = $state(0.4);
  upscaleSteps = $state(15);
  upscaleTileSize = $state(1024);
  upscaleTiling = $state(true);
  upscaleFastRefine = $state(false);
  upscaleSoftGuidance = $state(true);
  upscaleSoftGuidanceMultiplier = $state(0.4);
  /** Advanced: also save the base image before the upscale chain runs. */
  savePreUpscaleImage = $state(false);
  /**
   * img2img only: skip the base img2img sampling pass and feed the input image
   * directly into the upscale/refine chain (SwarmUI "Refine Image" semantics).
   */
  refineOnly = $state(false);
  /** Moody Moss 4K HD two-pass sampling for Moody Moss Mix (see
   *  `moodyMossHdActive`). On by default: it is the author's own workflow. */
  moodyMossHd = $state(true);
  /** Ask for a transparent background (Ming-Image Design, see
   *  `transparentBackgroundActive`). */
  transparentBackground = $state(false);
  /** Enable iterative SenseNova U1.6 self-correction passes (`selfCorrectionActive`). */
  selfCorrection = $state(false);
  /** The rest of the Moody Moss workflow (detailers, skin contrast, SeedVR2 final). */
  moodyMoss = $state<MoodyMossSettings>({ ...MOODY_MOSS_FINISH_DEFAULTS });
  smartGuidance = $state(false);
  /** RescaleCFG for v-pred models: rescales the guidance vector each step so
   *  v-pred checkpoints don't oversaturate/burn at normal CFG. Only sent to the
   *  backend when the active model is detected as v-pred. */
  vpredRescaleCfg = $state(true);
  vpredRescaleCfgMultiplier = $state(0.7);
  /** NAG (Normalized Attention Guidance): attention-level negative guidance
   *  that keeps the negative prompt effective. SDXL-family only. */
  nagEnabled = $state(false);
  nagScale = $state(5.0);
  /** APG (Adaptive Projected Guidance): projects the CFG update onto its
   *  perpendicular component so high CFG stops oversaturating. SDXL only. */
  apgEnabled = $state(false);
  apgEta = $state(1.0);
  apgNormThreshold = $state(5.0);
  apgMomentum = $state(0.0);
  sparseAttention = $state<SparseAttentionMode>("");
  sparseAttentionKeepPercent = $state(20);
  sparseAttentionTau = $state(1.3);
  sparseAttentionRefOnly = $state(false);
  easycacheEnabled = $state(false);
  easycacheThreshold = $state(0.2);
  easycacheStart = $state(0.15);
  easycacheEnd = $state(0.95);
  torchCompileEnabled = $state(false);
  torchCompileBackend = $state<TorchCompileBackend>("inductor");
  seamlessTiling = $state<SeamlessTilingMode>("off");
  /**
   * FluxGuidance value (used by Flux Dev / Flux 2 Klein family). Replaces
   * CFG for those models since they're guidance-distilled and ignore CFG.
   * Range: 0-10, sweet spot 2-4. Default matches ComfyUI's FluxGuidance node.
   */
  fluxGuidance = $state(3.5);
  /** Krea 2: prefer an installed abliterated (uncensored) Qwen3-VL-4B text
   *  encoder over the stock one. See utils/krea2Encoder.ts. */
  krea2UncensoredEncoder = $state(false);
  useSplitModel = $state(false);
  diffusionModel = $state<string | null>(null);
  /**
   * Folder the active model physically lives in when it doesn't match what the
   * model actually is (a split-file model dropped into `checkpoints/`, or a full
   * checkpoint in `diffusion_models/`). `null` when the file is where it belongs.
   *
   * Detection flips `useSplitModel` silently; this records the physical folder so
   * metadata lookups keep using the real path and the backend can resolve an
   * absolute path for the Mooshie path-based loader nodes (ComfyUI's stock
   * loaders only accept filenames from their own folder listing).
   */
  modelSourceCategory = $state<string | null>(null);
  /**
   * Picks holding the wrong kind of file, from the files' own tensor layout:
   * a text encoder or VAE chosen as the model, or a text encoder / model chosen
   * as the VAE, and so on. Null when the pick fits or its kind is unknown.
   * Not persisted: re-derived from the files on every pick.
   */
  mainModelWrongKind = $state<ModelKind | null>(null);
  /**
   * True when the selected model's tensor keys carry a baked text encoder and
   * VAE (an all-in-one checkpoint). Families that normally ship split, such as
   * Anima fine-tunes on CivitAI, are sometimes packed this way and load fine
   * through CheckpointLoaderSimple. Not persisted: re-derived on every pick.
   */
  mainModelIsFullCheckpoint = $state(false);
  /**
   * True when the selected model carries a VAE but no text encoders, as
   * Stability's own SD3 / SD3.5 release files do. Not persisted.
   */
  mainModelHasBakedVae = $state(false);
  vaeWrongKind = $state<ModelKind | null>(null);
  clipWrongKind = $state<ModelKind | null>(null);
  private componentKindCache = new Map<string, ModelKind | null>();
  clipModel = $state<string | null>(null);
  clipType = $state<string | null>(null);
  /** Extra files a registered architecture loads, keyed by its model slot
   *  (`architecture_files`; picked and downloaded by ModelSelector). */
  architectureFiles = $state<Record<string, string>>({});
  stylePreset = $state<StylePresetId>("none");
  stylePresetsEnabled = $state(false);
  controlnetSlots = $state<ControlNetSlot[]>([createControlNetSlot()]);

  private ensurePrimaryControlNetSlot(): ControlNetSlot {
    if (this.controlnetSlots.length === 0) {
      this.controlnetSlots = [createControlNetSlot()];
    }
    return this.controlnetSlots[0];
  }

  get controlnetEnabled(): boolean {
    return this.controlnetSlots.some((s) => s.enabled);
  }
  set controlnetEnabled(value: boolean) {
    if (value) {
      if (!this.controlnetSlots.some((s) => s.enabled)) {
        this.ensurePrimaryControlNetSlot().enabled = true;
      }
    } else {
      for (const slot of this.controlnetSlots) {
        slot.enabled = false;
      }
    }
  }

  get controlnetMode(): "preset" | "custom" {
    return this.controlnetSlots[0]?.mode ?? "preset";
  }
  set controlnetMode(value: "preset" | "custom") {
    this.ensurePrimaryControlNetSlot().mode = value === "custom" ? "custom" : "preset";
  }

  get controlnetPreset(): string | null {
    return this.controlnetSlots[0]?.preset ?? null;
  }
  set controlnetPreset(value: string | null) {
    this.ensurePrimaryControlNetSlot().preset = value;
  }

  get controlnetModel(): string | null {
    return this.controlnetSlots[0]?.model ?? null;
  }
  set controlnetModel(value: string | null) {
    this.ensurePrimaryControlNetSlot().model = value;
  }

  get controlnetPreprocessor(): string | null {
    return this.controlnetSlots[0]?.preprocessor ?? null;
  }
  set controlnetPreprocessor(value: string | null) {
    this.ensurePrimaryControlNetSlot().preprocessor = value;
  }

  get controlnetImage(): string | null {
    return this.controlnetSlots[0]?.image ?? null;
  }
  set controlnetImage(value: string | null) {
    this.ensurePrimaryControlNetSlot().image = value;
  }

  get controlnetImagePreviewUrl(): string | null {
    return this.controlnetSlots[0]?.imagePreviewUrl ?? null;
  }
  set controlnetImagePreviewUrl(value: string | null) {
    this.ensurePrimaryControlNetSlot().imagePreviewUrl = value;
  }

  get controlnetStrength(): number {
    return this.controlnetSlots[0]?.strength ?? 1.0;
  }
  set controlnetStrength(value: number) {
    this.ensurePrimaryControlNetSlot().strength = value;
  }

  get controlnetStartPercent(): number {
    return this.controlnetSlots[0]?.startPercent ?? 0.0;
  }
  set controlnetStartPercent(value: number) {
    this.ensurePrimaryControlNetSlot().startPercent = value;
  }

  get controlnetEndPercent(): number {
    return this.controlnetSlots[0]?.endPercent ?? 1.0;
  }
  set controlnetEndPercent(value: number) {
    this.ensurePrimaryControlNetSlot().endPercent = value;
  }

  addControlNetSlot(initial: Partial<ControlNetSlot> = {}): ControlNetSlot | null {
    if (this.controlnetSlots.length >= MAX_CONTROLNET_SLOTS) return null;
    const slot = createControlNetSlot({ enabled: true, ...initial });
    this.controlnetSlots.push(slot);
    return slot;
  }

  removeControlNetSlot(index: number): void {
    const slot = this.controlnetSlots[index];
    if (!slot) return;
    if (slot.imagePreviewUrl && slot.imagePreviewUrl.startsWith("blob:")) {
      URL.revokeObjectURL(slot.imagePreviewUrl);
    }
    if (this.controlnetSlots.length <= 1) {
      this.controlnetSlots[0] = createControlNetSlot({ enabled: false });
      return;
    }
    this.controlnetSlots.splice(index, 1);
  }

  setControlNetSlotImage(
    index: number,
    name: string | null,
    previewUrl: string | null = null,
  ) {
    const slot = index === 0 ? this.ensurePrimaryControlNetSlot() : this.controlnetSlots[index];
    if (!slot) return;
    if (
      slot.imagePreviewUrl &&
      slot.imagePreviewUrl !== previewUrl &&
      slot.imagePreviewUrl.startsWith("blob:")
    ) {
      URL.revokeObjectURL(slot.imagePreviewUrl);
    }
    slot.image = name;
    slot.imagePreviewUrl = previewUrl;
  }

  setControlNetImage(name: string | null, previewUrl: string | null = null) {
    this.setControlNetSlotImage(0, name, previewUrl);
  }

  private activeControlNetPayloads() {
    return this.controlnetEnabled ? toActiveControlNetPayloads(this.controlnetSlots) : [];
  }

  styleTransferEnabled = $state(false);
  styleReferenceImage = $state<string | null>(null);
  /** Image Edit mode reference images; slot 0 primary, slots 1-2 Qwen Edit Plus extras. */
  editReferenceImages = $state<(string | null)[]>(Array(EDIT_REFERENCE_SLOTS).fill(null));
  /** Anima ReStyler reference adherence: 1.0 sticks to the reference, lower restyles harder. */
  editReferenceStrength = $state(1.0);
  /** Anima ReStyler drastic restyle: original split-screen inpaint recipe (stronger style change, ~2x generation area). */
  editSplitScreen = $state(false);
  /** Krea 2 Image Edit recipe: General Edit, Identity Edit or Style Reference (utils/krea2Edit.ts). */
  krea2EditMethod = $state<Krea2EditMethod>("general");
  /** Krea 2 Identity/General Edit reference fidelity (ref_boost); null uses the method's default. */
  krea2EditRefBoost = $state<number | null>(null);
  /** Krea 2 Identity/General Edit: place the person beside the canvas so they can be restaged freely. */
  krea2EditBeside = $state(true);
  /** Ideogram 4.6 Image Edit: restore unchanged pixels from the first reference after decode. */
  ideogramSnapback = $state(true);
  /** Qwen Edit Plus camera angle: prepends a Multiple-Angles LoRA shot phrase to the prompt. */
  cameraAngleEnabled = $state(false);
  /** Index into CAMERA_AZIMUTHS (0 = front, clockwise in 45 degree steps). */
  cameraAzimuth = $state(0);
  /** Index into CAMERA_ELEVATIONS (1 = eye level). */
  cameraElevation = $state(1);
  /** Index into CAMERA_DISTANCES (1 = medium shot). */
  cameraDistance = $state(1);
  animaCameraEnabled = $state(false);
  animaCamera = $state(normalizeAnimaCamera());
  styleTransferLowScaleEnd = $state(1.5);
  styleTransferHighScaleStart = $state(1.0);
  styleTransferBeta = $state(50);
  styleTransferAdainStrength = $state(0.5);
  styleTransferRfMode = $state("rf_gamma_rk2");
  styleTransferGamma = $state(0.5);
  styleTransferGammaCurve = $state(2);
  styleTransferNormStrength = $state(1);
  styleTransferPmiAlpha = $state(0.5);
  styleTransferMegapixels = $state(1.05);
  styleTransferBlocks = $state("0-999");
  /** Anima TeaCache: reuses the previous step's DiT output while the
   *  accumulated input delta stays under threshold. MooshieUI-authored node,
   *  always available (no lazy install, unlike video's H3 TeaCache). */
  animaTeacacheEnabled = $state(false);
  // --- Style Reference (IP-Adapter / Flux Redux) ---
  styleRefEnabled = $state(false);
  styleRefImage = $state<string | null>(null);
  styleRefStrength = $state(0.6);
  styleRefWeightType = $state("linear");
  styleRefStart = $state(0.0);
  styleRefEnd = $state(1.0);
  styleRefReduxModel = $state<string | null>(null);
  styleRefClipVision = $state<string | null>(null);
  /** txt2img guide image: steers the early steps toward this image's layout and colours (any family). */
  guideImageEnabled = $state(false);
  guideImage = $state<string | null>(null);
  /** 0 leaves each step alone, 1 replaces its prediction with the guide. */
  guideStrength = $state(0.6);
  /** Fraction of the schedule the guide runs for, from the start. */
  guideEndPercent = $state(0.35);
  /** Anima character reference: optional second character (right side). */
  styleRefImage2 = $state<string | null>(null);
  animaRefMethod = $state<"anima_ref_adapter" | "snapref" | "role_ref_kv" | "art_style">("anima_ref_adapter");
  /** Anima art style: how far each block's channel statistics move towards the picture's (0 to 1). */
  animaArtStyleMatch = $state(0.6);
  /** Anima art style: leave the first quarter of the steps alone to keep the prompt's composition. */
  animaArtStyleRestyle = $state(true);
  /** Anima art style: area the picture is shrunk to first, in megapixels (0.5 to 4). */
  animaArtStyleMegapixels = $state(1);
  snaprefAdapter = $state<string | null>(null);
  snaprefMode = $state<"Character & Style" | "Character" | "Style" | "Mix">("Character & Style");
  snaprefFidelity = $state(1);
  snaprefTwoCharacters = $state(false);
  snaprefReferences = $state<{ image: string | null; strength: number; role?: "cs" | "char" | "style" }[]>([
    { image: null, strength: 1 }, { image: null, strength: 1 },
  ]);
  roleRefKvAdapter = $state<string | null>(null);
  roleRefKvStrength = $state(1);
  animaRefGuidance = $state(4.5);
  animaRefCorrection = $state("apg");
  facefixEnabled = $state(false);
  facefixDetector = $state<string | null>(null);
  facefixDenoise = $state(0.4);
  facefixSteps = $state(20);
  facefixGuideSize = $state(1024);
  facefixMaxFaces = $state(8);
  facefixAutoPrompt = $state(false);
  outputBitDepth = $state<"8bit" | "16bit">("8bit");
  /** WebP is lossless VP8L and always 8-bit (no 16-bit VP8L variant exists). */
  outputFormat = $state<"png" | "jxl" | "webp">("png");
  metadataMode = $state<"both">("both");
  /** Weave an invisible TrustMark ID into saved images (see src-tauri/src/watermark). */
  invisibleWatermark = $state(false);
  autoQualityTags = $state(true);
  /** UI-reveal toggle for the custom quality tags editor (values apply based on autoQualityTags). */
  customQualityTagsEnabled = $state(false);
  customAnimaPositiveQuality = $state(DEFAULT_ANIMA_POSITIVE_QUALITY);
  customAnimaNegativeQuality = $state(DEFAULT_ANIMA_NEGATIVE_QUALITY);
  customIllustriousPositiveQuality = $state(DEFAULT_ILLUSTRIOUS_POSITIVE_QUALITY);
  customIllustriousNegativeQuality = $state(DEFAULT_ILLUSTRIOUS_NEGATIVE_QUALITY);
  customPonyPositiveQuality = $state(DEFAULT_PONY_POSITIVE_QUALITY);
  customPonyNegativeQuality = $state(DEFAULT_PONY_NEGATIVE_QUALITY);
  customNanosaurPositiveQuality = $state(DEFAULT_NANOSAUR_POSITIVE_QUALITY);
  customNanosaurNegativeQuality = $state(DEFAULT_NANOSAUR_NEGATIVE_QUALITY);
  promptHistory = $state<PromptHistoryEntry[]>([]);
  /** When true, OS (system) notifications fire for generation completion and errors. */
  osNotificationsEnabled = $state(false);
  /** When true, OS notifications only fire when the app window is not focused. */
  osNotifyOnlyWhenUnfocused = $state(true);
  /** Plays a short chime when a generation finishes. */
  finishSound = $state(false);
  /** Continuous generation: how many runs one Generate click starts. 1 is a
   *  normal single run, 0 keeps going until stopped. */
  repeatCount = $state(1);
  /** Seconds to wait between continuous runs. */
  repeatDelaySec = $state(0);
  /** When true, a failed run ends a continuous run instead of moving on. */
  repeatStopOnError = $state(true);
  /** When true, images are NOT auto-saved to the internal gallery — user saves manually. */
  manualSaveMode = $state(false);
  /** Directories to auto-save images to when manualSaveMode is enabled. */
  autoSaveDirs = $state<string[]>([]);
  /** When true, swapping checkpoints no longer auto-applies per-model generation params
   *  (steps/cfg/sampler/scheduler/dimensions). Family/metadata detection still runs.
   *  The first-ever preset application (while `modelPresetAppliedKey` is still unset) is
   *  exempt so a fresh profile still gets sane defaults; every later swap preserves. */
  advancedMode = $state(false);
  /** When true, checkpoint/model swaps never overwrite width/height, regardless of advancedMode. */
  resolutionLocked = $state(false);
  /** When true, saves and restores generation parameters + LoRAs per model. */
  rememberModelParams = $state(true);
  private _modelParamMemory: ModelParamMemoryMap = {};
  private _restoredMemoryModelKey: string | null = null;
  private _memoryRestoredListeners = new Set<
    (info: { key: string; modelName: string; prunedLoras: string[] }) => void
  >();
  regionalPrompts = $state<RegionalPromptSelection[]>([]);
  /** SDXL/Illustrious: conditioning areas vs sequential inpaint. Anima always uses inpaint chain. */
  regionalPromptStrategy = $state<RegionalPromptStrategy>("conditioning");

  // --- Video mode (MiniMax H3) ---
  /** "fl2va" (first/last frame, also plain text-to-video) or "ref2va" (reference images). */
  videoVariant = $state<VideoVariant>("fl2va");
  /** Requested duration; the backend snaps it to the nearest 17n+5 frame count at 24 fps. */
  videoDurationSeconds = $state(5);
  /** Pixel budget the backend turns into width/height together with the aspect ratio. */
  videoMegapixels = $state(0.4);
  videoAspectRatio = $state<VideoAspectRatio>("16:9");
  /** fl2va first/last frame slots (ComfyUI input filenames); both optional. */
  videoFirstFrame = $state<string | null>(null);
  videoLastFrame = $state<string | null>(null);
  /** True pixel dimensions of the uploaded frames as `"W:H"`, recorded at upload
   *  time so the `"auto"` aspect ratio can reproduce the source framing. The
   *  upload is downscaled uniformly, so the ratio survives even though the
   *  numbers are the original image's. */
  videoFirstFrameAspect = $state<string | null>(null);
  videoLastFrameAspect = $state<string | null>(null);
  /** Submit the first frame as the last frame too, so the clip ends where it
   *  started. Kept separate from `videoLastFrame` rather than overwriting it, so
   *  a separately uploaded last frame survives toggling this off again. */
  videoFirstFrameAsLast = $state(false);
  /** ref2va reference image slots (ComfyUI input filenames); at most 9, holes allowed. */
  videoRefImages = $state<(string | null)[]>(Array(H3_MAX_REF_IMAGES).fill(null));
  /** ref2va reference video slots (ComfyUI input filenames); at most 3, holes allowed. */
  videoRefVideos = $state<(string | null)[]>(Array(H3_MAX_REF_VIDEOS).fill(null));
  /** Pass each reference video's audio track to MiniMaxH3ReferenceToVideo as <Audio N>. */
  videoRefVideoAudio = $state<boolean>(true);
  /** RIFE 2x frame interpolation. Only ever true once the lazy install has put
   *  the pack and its checkpoint on disk. */
  videoRifeEnabled = $state(false);
  /** RIFE factor: output plays at 24 x this. Capped at 4, see utils/rife.ts. */
  videoRifeMultiplier = $state(2);
  /** RIFE flow scale: one of 0.25, 0.5, 1, 2, 4. Lower needs less memory. */
  videoRifeScaleFactor = $state(1);
  videoRifeFastMode = $state(true);
  videoRifeEnsemble = $state(true);
  /** VFI model: "rife" (fast, default) or "gmfss" (GMFSS Fortuna — slower,
   *  better on anime line art). Both come from the same node pack install. */
  videoInterpEngine = $state<"rife" | "gmfss">("rife");
  /** MiniMax-H3 Turbo LoRA: distilled few-step sampling. Only ever true once the
   *  lazy install has put the node pack and the adapter on disk. */
  videoAcceleration = $state<VideoAcceleration>("standard");
  videoTurboPreset = $state<VideoTurboPreset>("larryvrh");
  videoPresetLora = $state<string | null>(null);
  videoVdnPrecision = $state<VideoVdnPrecision>("bf16");
  videoSaveDraft = $state(false);
  videoDraftNodesReady = $state(false);
  get videoDraftFits() { const { width, height } = this.videoDimensions; return width * height * 4 <= 2_200_000; }
  get effectiveVideoTurboPreset() { return h3TurboPreset(this.videoTurboPreset, this.videoVariant); }
  get videoTurboEnabled(): boolean { return this.videoAcceleration === "turbo"; }
  set videoTurboEnabled(enabled: boolean) {
    this.videoAcceleration = enabled ? "turbo" : "standard";
  }
  /** Installation runs across panel remounts without allowing new generations. */
  videoAccelerationInstalling = $state(false);
  videoAccelerationReady = $state(false);
  /** Sampling steps while Turbo is on; clamped to 4..8 by the backend too. */
  videoTurboSteps = $state(H3_TURBO_DEFAULT_STEPS);
  /** TeaCache: reuses the previous step's model output while the accumulated
   *  input delta stays under threshold. Only ever true once the lazy install
   *  has put the node pack on disk. */
  videoTeacacheEnabled = $state(false);
  /** Animated live previews while H3 samples, decoded with taeh3. Only ever
   *  true once the 23 MB taeh3 file is in models/vae_approx. */
  videoLivePreview = $state(false);
  /** Active H3 tier id, including "custom" for user-supplied model files. */
  videoModelTier = $state("int8");
  /** Turbo LoRA filename inside `models/loras/`. Defaults to the recommended
   *  checkpoint; the custom tier lets users swap in any installed LoRA. */
  videoTurboLora = $state(H3_TURBO_LORA.filename);
  /** The user's own MiniMax H3 LoRAs (style, character, camera, ...), kept
   *  apart from `loras`, which belong to the image model. Model-only: only
   *  `strength_model` is used, and `strength_clip` mirrors it. */
  videoLoras = $state<LoraEntry[]>([]);
  /** KSamplerSelect override for the custom tier. Null means preset default
   *  (res_multistep). Ignored when Turbo is on (Turbo ships its own sampler). */
  videoSampler = $state<string | null>(null);
  /** BasicScheduler override for the custom tier. Null means preset default
   *  (simple). Ignored when Turbo is on. */
  videoScheduler = $state<string | null>(null);
  videoDiffusionModel = $state<string | null>(null);
  videoClipModel = $state<string | null>(null);
  videoVaeModel = $state<string | null>(null);
  videoAudioVaeModel = $state<string | null>(null);
  videoEngine = $state<VideoEngine>("minimax_h3");
  videoLowNoiseModel = $state<string | null>(null);
  videoLowNoiseLoras = $state<LoraEntry[]>([]);
  videoLatentUpscaler = $state<string | null>(null);
  videoTwoStageUpscale = $state(true);
  videoWanDualExpert = $state(true);
  videoWanMode = $state<VideoWanMode>("t2v");
  videoContextWindows = $state(false);
  videoContextLength = $state<number | null>(null);
  videoContextOverlap = $state<number | null>(null);
  videoAudioInput = $state<string | null>(null);
  videoAudioEncoder = $state<string | null>(null);
  /** Non-persisted preview URLs populated from Extend Video / Scene handoff. */
  videoFirstFramePreviewUrl = $state<string | null>(null);
  videoAudioPreviewUrl = $state<string | null>(null);
  /** Gallery video clip waiting to offer a 1-click merge once the next extended video lands. */
  videoExtendSourceFilename = $state<string | null>(null);
  videoExtendPendingPromptIds = $state<Record<string, string>>({});

  bindExtendPrompt(promptId: string, sourceFilename: string): void {
    this.videoExtendPendingPromptIds = {
      ...this.videoExtendPendingPromptIds,
      [promptId]: sourceFilename,
    };
  }

  consumeExtendSource(promptId: string): string | null {
    const source = this.videoExtendPendingPromptIds[promptId] ?? null;
    if (source !== null) {
      const next = { ...this.videoExtendPendingPromptIds };
      delete next[promptId];
      this.videoExtendPendingPromptIds = next;
    }
    return source;
  }
  /** Whether MiniMax H3 video runs via Comfy Cloud (Comfy Credits partner nodes). */
  videoUseComfyCloud = $state(false);
  videoComfyModel = $state<ComfyH3Model>(DEFAULT_COMFY_VIDEO_MODEL);
  videoComfyResolution = $state<string>("768P");
  videoComfyAudio = $state<boolean>(true);
  comfyPartnerQuality = $state<string>("");
  comfyPartnerResolution = $state<string>("");
  comfyPartnerAspectRatio = $state<string>("1:1");

  setVideoUseComfyCloud(enabled: boolean): void {
    this.videoUseComfyCloud = enabled;
    this.coerceComfyVideoSettings();
    this.saveSettings();
  }

  setVideoComfyModel(model: ComfyH3Model): void {
    this.videoComfyModel = model;
    if (!comfyVideoModelSpec(model).supportsRef2va && this.videoVariant === "ref2va") {
      this.videoVariant = "fl2va";
    }
    this.coerceComfyVideoSettings();
    this.saveSettings();
  }

  coerceComfyVideoSettings(): void {
    this.videoComfyModel = this.videoUseComfyCloud
      ? coerceComfyVideoModelForVariant(this.videoComfyModel, this.videoVariant)
      : comfyVideoModelSpec(this.videoComfyModel).id;
    this.videoComfyResolution = normalizeComfyVideoResolution(
      this.videoComfyModel,
      this.videoComfyResolution,
    );
    if (this.videoUseComfyCloud) {
      const spec = comfyVideoModelSpec(this.videoComfyModel);
      this.videoDurationSeconds = snapComfyVideoDuration(
        this.videoComfyModel,
        this.videoDurationSeconds,
      );
      if (
        this.videoAspectRatio !== "auto" &&
        !spec.aspectRatios.includes(this.videoAspectRatio)
      ) {
        this.videoAspectRatio = spec.aspectRatios[0] ?? "16:9";
      }
    }
  }

  coerceComfyPartnerSettings(): void {
    const spec = this.comfyPartnerModel;
    if (!spec) return;
    const norm = normalizePartnerImageOptions(
      spec,
      this.comfyPartnerResolution,
      this.comfyPartnerQuality,
      this.comfyPartnerAspectRatio,
    );
    this.comfyPartnerResolution = norm.resolution;
    this.comfyPartnerQuality = norm.quality;
    this.comfyPartnerAspectRatio = norm.aspectRatio;
  }

  setSparseAttention(mode: SparseAttentionMode): void {
    const prev = this.sparseAttention;
    this.sparseAttention = mode;
    if (mode === "vsa" && prev !== "vsa" && this.sparseAttentionKeepPercent === 20) {
      this.sparseAttentionKeepPercent = 10;
    } else if (mode === "spark-attn" && prev === "vsa" && this.sparseAttentionKeepPercent === 10) {
      this.sparseAttentionKeepPercent = 20;
    }
    this.saveSettings();
  }

  /** Native frame rate for the selected local video engine (`16` for Wan 2.2, `24` for H3/LTX-2.5). */
  get videoFps(): number {
    return nativeVideoFps(this.videoEngine);
  }

  /** Frame count the backend will use for the current engine & duration. */
  get videoFrameLength(): number {
    return computeVideoFrameLength(this.videoEngine, this.videoDurationSeconds);
  }

  /** `"W:H"` of the frame the clip should be framed after, or null when there is
   *  nothing to match. Only fl2va sends frames for H3; LTX-2.5, Wan 2.2 I2V/TI2V,
   *  and PAN 2 match when a keyframe is uploaded. */
  get videoFrameAspect(): string | null {
    if (this.videoEngine === "minimax_h3" && this.videoVariant !== "fl2va") return null;
    if (this.videoEngine === "wan22" && this.videoWanMode === "t2v") return null;
    if (this.videoEngine === "pan2") return this.videoFirstFrameAspect;
    return this.videoFirstFrameAspect ?? this.videoLastFrameAspect;
  }

  /** The ratio actually sent to the backend: `"auto"` becomes the uploaded
   *  frame's own `"W:H"`, or 16:9 when there is no frame to match. */
  get resolvedVideoAspectRatio(): string {
    if (this.videoAspectRatio !== "auto") return this.videoAspectRatio;
    return this.videoFrameAspect ?? "16:9";
  }

  /** Width/height the backend will derive from the current engine, ratio and megapixels. */
  get videoDimensions(): { width: number; height: number } {
    return computeVideoDimensions(
      this.videoEngine,
      this.resolvedVideoAspectRatio,
      this.videoMegapixels,
      this.videoWanMode,
    );
  }

  /** Filename actually submitted as the fl2va/ltx/wan last frame, honouring the
   *  "use the first frame as the last frame" toggle. */
  get videoEffectiveLastFrame(): string | null {
    return this.videoFirstFrameAsLast ? this.videoFirstFrame : this.videoLastFrame;
  }

  /** Non-empty ref2va reference filenames, in slot order. */
  get videoRefImageFilenames(): string[] {
    return this.videoRefImages.filter((v): v is string => !!v && !!v.trim());
  }

  /** Non-empty ref2va reference video filenames, in slot order. */
  get videoRefVideoFilenames(): string[] {
    return this.videoRefVideos.filter((v): v is string => !!v && !!v.trim());
  }

  /** Whether the required model files for the active local video engine are selected. */
  get videoModelsReady(): boolean {
    if (this.videoEngine === "pan2") {
      return [
        this.videoDiffusionModel,
        this.videoClipModel,
        this.videoVaeModel,
      ].every((v) => !!v && !!v.trim());
    }
    if (this.videoEngine === "wan22") {
      const baseReady = [
        this.videoDiffusionModel,
        this.videoClipModel,
        this.videoVaeModel,
      ].every((v) => !!v && !!v.trim());
      if (!baseReady) return false;
      if (this.videoWanMode === "s2v") {
        return !!(this.videoAudioEncoder && this.videoAudioEncoder.trim());
      }
      if (this.videoWanDualExpert && this.videoWanMode !== "ti2v_5b") {
        return !!(this.videoLowNoiseModel && this.videoLowNoiseModel.trim());
      }
      return true;
    }
    return [
      this.videoDiffusionModel,
      this.videoClipModel,
      this.videoVaeModel,
      this.videoAudioVaeModel,
    ].every((v) => !!v && !!v.trim());
  }

  /** Whether the diffusion model file looks like the selected variant's H3 weights. */
  get videoDiffusionModelMatchesVariant(): boolean {
    const name = (this.videoDiffusionModel ?? "").toLowerCase();
    if (!name) return true;
    const other = this.videoVariant === "fl2va" ? "ref2va" : "fl2va";
    return !name.includes(other);
  }

  /** Whether the diffusion model file carries a MiniMax H3 fingerprint. */
  get videoDiffusionModelLooksLikeH3(): boolean {
    const name = (this.videoDiffusionModel ?? "").toLowerCase();
    if (!name) return true;
    return H3_DIFFUSION_MARKERS.some((marker) => name.includes(marker));
  }

  /** Whether the video mode has everything it needs to submit a generation. */
  get videoReady(): boolean {
    if (this.videoEngine === "minimax_h3" && this.videoUseComfyCloud) {
      if (!this.positivePrompt.trim()) return false;
      if (this.videoVariant === "ref2va" && this.videoRefImageFilenames.length === 0) {
        return false;
      }
      return true;
    }
    if (this.videoEngine === "ltx25" || this.videoEngine === "pan2") {
      return this.videoModelsReady;
    }
    if (this.videoEngine === "wan22") {
      if (!this.videoModelsReady) return false;
      if (this.videoWanMode === "i2v" && !(this.videoFirstFrame && this.videoFirstFrame.trim())) {
        return false;
      }
      if (this.videoWanMode === "s2v" && !(this.videoAudioInput && this.videoAudioInput.trim())) {
        return false;
      }
      return true;
    }
    if (this.videoSaveDraft && (!this.videoDraftFits || !this.videoDraftNodesReady)) return false;
    if (this.videoAccelerationInstalling) return false;
    if (this.videoAcceleration !== "standard" && !this.videoAccelerationReady) return false;
    if (this.videoAcceleration !== "standard" && this.videoAcceleration !== "turbo") return false;
    if (!this.videoModelsReady) return false;
    if (!this.videoDiffusionModelLooksLikeH3) return false;
    if (!this.videoDiffusionModelMatchesVariant) return false;
    // The timeline supplies its own references (shot stills, cast photos), so
    // the settings panel's slots are only mandatory when it is not driving.
    if (
      this.videoVariant === "ref2va" &&
      this.videoRefImageFilenames.length === 0 &&
      this.videoRefVideoFilenames.length === 0 &&
      !isTimelineActive()
    ) {
      return false;
    }
    return true;
  }

  /** Whether the active mode has the models and nodes needed to submit. */
  get canGenerate(): boolean {
    return this.mode === "video"
      ? this.videoReady
      : this.useSplitModel
        ? !!(this.diffusionModel || this.checkpoint)
        : !!this.checkpoint;
  }

  /** Whether the developer mode section in Settings has been unlocked (10 version taps). Not persisted. */
  devModeUnlocked = $state(false);
  /** Developer mode: bypasses checkpoint selector restrictions. Not persisted. */
  devMode = $state(false);

  /** Raw ModelSpec prediction type signal (e.g. "v", "epsilon"). */
  modelspecPredictionType = $state<string | null>(null);
  /** Alternate ModelSpec predict key used by some files. */
  modelspecPredictKey = $state<string | null>(null);
  /** True when the safetensors header has a top-level `v_pred` entry. */
  modelspecHeaderVPred = $state(false);
  /** Model family resolved by the backend from sidecars/CivitAI. */
  modelFamily = $state<ModelFamily>("unknown");
  /** Backend-resolved SDXL-like family bucket. */
  modelIsSdxlLike = $state(false);
  /** Backend-resolved turbo/lightning/lcm/hyper/dmd model variant. */
  modelTurboVariant = $state<TurboModelVariant>("none");
  /** Identity of the model the family preset was last applied for. Persisted so a
   *  generation-page remount (tab switch) or app restart doesn't re-apply model
   *  defaults over the user's tweaked settings. */
  modelPresetAppliedKey = $state<string | null>(null);
  /** Backend-resolved recommended VAE for split-model pipelines. */
  modelRecommendedVae = $state<string | null>(null);
  /** Backend-resolved recommended text encoder for split-model pipelines. */
  modelRecommendedClipModel = $state<string | null>(null);
  /** Backend-resolved CLIPLoader type for split-model pipelines. */
  modelRecommendedClipType = $state<string | null>(null);
  /** Manual per-model family override keyed by `category::filename`. */
  modelFamilyOverrides = $state<Record<string, ModelFamily>>({});
  /** True while a read_modelspec call is in flight for the current model. */
  isModelMetadataLoading = $state(false);
  /** ModelSpec for the current model, or null when it carries no display fields. */
  modelSpec = $state<ModelSpec | null>(null);
  /** True when the backend returned no usable spec for the current model. */
  modelSpecUnavailable = $state(false);
  /** `category::filename` the metadata above was resolved for. */
  private _loadedModelMetadataKey = "";
  /** Guards against out-of-order read_modelspec responses. */
  private _latestModelMetadataRequestId = 0;
  get mode(): GenerationMode {
    return this._mode;
  }

  set mode(mode: GenerationMode) {
    this.setMode(mode);
  }

  setMode(mode: GenerationMode): void {
    if (mode !== "video") this.lastImageMode = mode;
    if (mode === this._mode) return;
    const modeSampling = (m: GenerationMode) => !!registeredMode(this.modelFamily, m)?.sampling;
    const swapsSampling = modeSampling(this._mode) || modeSampling(mode);

    this.modeToggles = {
      ...this.modeToggles,
      [this._mode]: this.readModeToggleState(),
    };

    const from = promptBucketFor(this._mode);
    const to = promptBucketFor(mode);
    if (from !== to) {
      this.promptBuckets = { ...this.promptBuckets, [from]: this.readPromptBucket() };
      this.applyPromptBucket(this.promptBuckets[to] ?? emptyPromptBucket());
    }

    this._mode = mode;
    this.applyModeToggleState(this.modeToggles[mode] ?? defaultModeToggleState());
    // Leaving the inpaint canvas abandons the painted edit; the paused run
    // itself stays until discarded.
    if (mode !== "inpainting") this.pausedEditArmed = false;
    // A registered mode with its own sampling (MOSS-Image's edit LoRA) swaps
    // the sampler settings in and out of that mode, keeping the size.
    if (swapsSampling && !this.isNovelAi && !this.isComfyPartner) this.applyModelSpecificPreset(true);
  }

  readPromptBucket(): PromptBucket {
    return {
      positivePrompt: this.positivePrompt,
      negativePrompt: this.negativePrompt,
      extraPositiveBoxes: this.extraPositiveBoxes,
      extraNegativeBoxes: this.extraNegativeBoxes,
    };
  }

  applyPromptBucket(bucket: PromptBucket): void {
    this.positivePrompt = bucket.positivePrompt;
    this.negativePrompt = bucket.negativePrompt;
    this.extraPositiveBoxes = bucket.extraPositiveBoxes;
    this.extraNegativeBoxes = bucket.extraNegativeBoxes;
  }

  /** Buckets with the live fields folded back into the active side, for persisting. */
  promptBucketsWithCurrent(): PromptBuckets {
    return {
      ...this.promptBuckets,
      [promptBucketFor(this._mode)]: this.readPromptBucket(),
    };
  }

  readModeToggleState(): ModeToggleState {
    return {
      differentialDiffusion: this.differentialDiffusion,
      upscaleEnabled: this.upscaleEnabled,
      controlnetEnabled: this.controlnetEnabled,
      facefixEnabled: this.facefixEnabled,
      smartGuidance: this.smartGuidance,
    };
  }

  modeTogglesWithCurrent(): ModeToggleStates {
    return {
      ...this.modeToggles,
      [this._mode]: this.readModeToggleState(),
    };
  }

  applyModeToggleState(state: ModeToggleState): void {
    this.differentialDiffusion = state.differentialDiffusion;
    this.upscaleEnabled = state.upscaleEnabled;
    this.controlnetEnabled = state.controlnetEnabled;
    this.facefixEnabled = state.facefixEnabled;
    this.smartGuidance = state.smartGuidance;
  }

  /** Active upscale method for the current backend. NovelAI Enhance is only valid
   *  in NovelAI mode; switching to a local model falls back to algorithmic without
   *  clobbering the saved NovelAI preference. */
  get effectiveUpscaleMethod(): "algorithmic" | "model" | "seedvr2" | "kandinsky_sr" | "novelai_enhance" {
    return this.upscaleMethod === NOVELAI_ENHANCE_UPSCALE_METHOD && !this.isNovelAi
      ? "algorithmic"
      : this.upscaleMethod;
  }

  /** True when the Refiner panel is armed to chain NovelAI Enhance after generating. */
  get isNovelAiEnhanceRefiner(): boolean {
    return (
      this.isNovelAi &&
      this.upscaleEnabled &&
      this.upscaleMethod === NOVELAI_ENHANCE_UPSCALE_METHOD &&
      this.mode !== "inpainting" &&
      this.mode !== "image_edit" &&
      this.mode !== "video"
    );
  }

  /** Ratio applied after model-based upscaling to cap the effective scale below the
   *  model's native factor (e.g. 0.5 to bring a 4x model's output down to 2x).
   *  1.0 (no-op) when the cap is off, no model is selected, or its scale can't be
   *  detected from the filename. */
  get upscaleModelDownscaleRatio(): number {
    if (!this.upscaleTargetScaleEnabled || this.upscaleMethod !== "model" || !this.upscaleModel) {
      return 1.0;
    }
    const nativeScale = extractScaleFromModel(this.upscaleModel);
    if (!nativeScale || nativeScale <= 0) return 1.0;
    return Math.min(this.upscaleTargetScale / nativeScale, 1.0);
  }

  /** True when the selected model is an Anima variant (split diffusion model). */
  get isAnima(): boolean {
    return this.modelFamily === "anima";
  }

  /**
   * True for Anima Aesthetic. It was fine-tuned with quality tags stripped from
   * its captions, and score_* tags push it too hard, so they are left out of
   * the injected Anima quality tags.
   */
  get isAnimaAesthetic(): boolean {
    if (!this.isAnima) return false;
    const filename = (this.useSplitModel ? this.diffusionModel : this.checkpoint) ?? "";
    return filename.toLowerCase().includes("aesthetic");
  }

  /**
   * True for Anima Light Lavender (Johnny-Z), a Base v1.0 fine-tune trained on
   * structured natural-language captions. Upstream recommends euler/simple at
   * 25 steps, no quality words and an empty negative, so Anima quality tags are
   * not injected for it.
   */
  get isAnimaLightLavender(): boolean {
    if (!this.isAnima) return false;
    const filename = (this.useSplitModel ? this.diffusionModel : this.checkpoint) ?? "";
    return filename.toLowerCase().includes("light-lavender");
  }

  /**
   * True for Moody Moss Mix (catlover1937), a MOSS-Image fine-tune whose
   * author publishes a two-pass "Moody Moss 4K HD" ComfyUI workflow for it.
   * Matched by filename, as the tensors are plain MOSS-Image.
   */
  get isMoodyMossMix(): boolean {
    if (this.modelFamily !== "mossimage" && this.modelFamily !== "mossimagebase") return false;
    return isMoodyMossFilename(this.useSplitModel ? this.diffusionModel : this.checkpoint);
  }

  /** Whether the model can be asked for a transparent background. */
  get supportsTransparentBackground(): boolean {
    return this.modelFamily === "mingimage" || this.modelFamily === "mingimage02";
  }

  /** Whether the next generation asks for a transparent background. */
  get transparentBackgroundActive(): boolean {
    return this.supportsTransparentBackground && this.transparentBackground;
  }

  /** Whether the active model supports SenseNova U1.6 self-correction passes. */
  get supportsSelfCorrection(): boolean {
    return this.modelFamily === "sensenova_u16";
  }

  /** Whether the next generation enables iterative self-correction. */
  get selfCorrectionActive(): boolean {
    return this.supportsSelfCorrection && this.selfCorrection;
  }

  /** Whether the next generation runs the Moody Moss 4K HD two passes (txt2img only). */
  get moodyMossHdActive(): boolean {
    return this.isMoodyMossMix && this.moodyMossHd && this.mode === "txt2img";
  }

  /** Whether the next inpaint is the Moody Moss "Detail Anything" pass. */
  get moodyMossAreaDetailActive(): boolean {
    return this.isMoodyMossMix && this.moodyMoss.areaDetail && this.mode === "inpainting";
  }

  /** True when auto quality tags use the Anima tag set for the selected model. */
  get usesAnimaQualityTags(): boolean {
    return this.isAnima && !this.isAnimaLightLavender;
  }

  /** Anima quality tags actually injected for the selected model. */
  get animaPositiveQuality(): string {
    return this.isAnimaAesthetic ? stripScoreTags(this.customAnimaPositiveQuality) : this.customAnimaPositiveQuality;
  }

  get animaNegativeQuality(): string {
    return this.isAnimaAesthetic ? stripScoreTags(this.customAnimaNegativeQuality) : this.customAnimaNegativeQuality;
  }

  /** True when the selected model is an Illustrious/NoobAI family variant. */
  get isIllustrious(): boolean {
    return this.modelFamily === "illustrious";
  }

  /** True when the selected model is an SD3/SD3.5 variant. */
  get isSd3(): boolean {
    // Every family of the registered SD3 architecture (SD3, SD3.5 Large Turbo).
    return findFamily(this.modelFamily)?.arch.id === "sd3";
  }

  /** True when the selected model is a Flux-family variant. */
  get isFlux(): boolean {
    return [
      "flux",
      "flux1d",
      "flux1s",
      "flux1krea",
      "chroma",
    ].includes(this.modelFamily);
  }

  /** True when the selected model is a Flux.2-family variant. */
  get isFlux2(): boolean {
    return [
      "flux2d",
      "flux2klein9b",
      "flux2klein9bbase",
      "flux2klein4b",
      "flux2klein4bbase",
    ].includes(this.modelFamily);
  }

  /** True when the selected model is FLUX 3 Image Klein (distilled or base). */
  get isFlux3(): boolean {
    return this.modelFamily === "flux3klein" || this.modelFamily === "flux3kleinbase";
  }

  /** True when the selected model is a Z-Image Base variant. */
  get isZib(): boolean {
    return this.modelFamily === "zib";
  }

  /** True when the selected model is a Z-Image Turbo variant. */
  get isZit(): boolean {
    return this.modelFamily === "zit";
  }

  /**
   * Wan 2.2 A14B: the installed low-noise expert that finishes the selected
   * high-noise model. Null for every other model, or when none is installed.
   */
  get wanLowNoisePartner(): string | null {
    if (!this.isWan || !this.useSplitModel || wanVariant(this.diffusionModel) !== "a14bHigh") return null;
    // The same-name partner first; else the model panel's slot pick, when it
    // is a text-to-video low-noise file that is still installed.
    const slotPick = this.architectureFiles[WAN_LOW_NOISE_SLOT];
    return (
      findWanLowNoisePartner(this.diffusionModel, models.diffusionModels) ??
      (slotPick && wanVariant(slotPick) === "a14bLow" && models.diffusionModels.includes(slotPick) ? slotPick : null)
    );
  }

  /** True when the selected model is a Wan variant (Wan 2.1, 2.2 A14B, 2.2 TI2V 5B). */
  get isWan(): boolean {
    return findFamily(this.modelFamily)?.arch.id === "wan";
  }

  /** True when the selected model is a Qwen variant. */
  get isQwen(): boolean {
    return this.modelFamily === "qwen";
  }

  /** True when the selected model is Krea 2 (Raw, Turbo or a fine-tune). */
  get isKrea2(): boolean {
    return this.modelFamily === "krea2";
  }

  /** Krea 2 edit fidelity in effect: the user's value or the method's model-card default. */
  get krea2EditRefBoostEffective(): number {
    return this.krea2EditRefBoost ?? KREA2_EDIT_LORAS[this.krea2EditMethod].defaultRefBoost;
  }

  /** Switch the Krea 2 edit recipe and reset its dials to the model card's defaults. */
  setKrea2EditMethod(method: Krea2EditMethod): void {
    this.krea2EditMethod = method;
    this.krea2EditRefBoost = null;
    this.krea2EditBeside = KREA2_EDIT_LORAS[method].defaultBeside;
    this.saveSettings();
  }

  /** True when the selected model is Qwen Image Edit (single reference image). */
  get isQwenEdit(): boolean {
    return this.modelFamily === "qwen_edit";
  }

  /** True when the selected model is Qwen Image Edit Plus (up to 3 reference images). */
  get isQwenEditPlus(): boolean {
    return this.modelFamily === "qwen_edit_plus";
  }

  /** True when the camera angle phrase (and its LoRA, if installed) goes out with the next edit. */
  get cameraAngleActive(): boolean {
    return this._mode === "image_edit" && this.isQwenEditPlus && this.cameraAngleEnabled;
  }

  get supportsAnimaCamera(): boolean {
    return this.isAnima && ["txt2img", "img2img", "inpainting"].includes(this._mode);
  }

  get animaCameraPrompt(): string {
    return animaCameraPrompt(this.animaCamera);
  }

  /** The shot phrase the next edit will carry, with the LoRA trigger when the LoRA is installed. */
  get cameraAnglePrompt(): string {
    return cameraAnglePhrase(
      this.cameraAzimuth,
      this.cameraElevation,
      this.cameraDistance,
      installedMultiAngleLora(models.loras) !== null,
    );
  }

  /** True when the selected model is Flux.1 Kontext (image edit). Kept out of isFlux. */
  get isFluxKontext(): boolean {
    return this.modelFamily === "flux1kontext";
  }

  /** True when the model family supports style reference (IP-Adapter, Flux Redux or Anima). */
  get supportsStyleRef(): boolean {
    return [
      "flux1d",
      "flux1s",
      "flux1krea",
      "sd15",
      "sdxl",
      "illustrious",
      "pony",
      "anima",
    ].includes(this.modelFamily);
  }

  /** True when the active style ref is the Anima character reference (Reference Adapter). */
  get styleRefIsAnima(): boolean {
    return this.modelFamily === "anima";
  }

  /** True when the active style ref is Flux Redux (Flux.1 family). */
  get styleRefIsRedux(): boolean {
    return ["flux1d", "flux1s", "flux1krea"].includes(this.modelFamily);
  }

  /** True when the active style ref is IP-Adapter (SD1.5 or SDXL family). */
  get styleRefIsIPAdapter(): boolean {
    return ["sd15", "sdxl", "illustrious", "pony"].includes(this.modelFamily);
  }

  /** True when the selected model is an Image Edit family (or Anima / Comfy Partner Edit). */
  get supportsImageEditMode(): boolean {
    if (this.isComfyPartner) return this.comfyPartnerModel?.supportsEdit ?? false;
    // A registered architecture (src-tauri/src/architectures) says so itself.
    if (findFamily(this.modelFamily)) return registeredMode(this.modelFamily, "image_edit") !== null;
    return (
      this.isQwenEdit ||
      this.isQwenEditPlus ||
      this.isFluxKontext ||
      this.isFlux3 ||
      this.isAnima ||
      this.isKrea2
    );
  }

  /**
   * Number of reference-image slots the current edit family accepts: 10 for
   * FLUX 3 Klein (KLEIN_MAX_REFERENCES in templates/image_edit.rs), 3 for
   * Qwen Edit Plus, 2 for Krea 2 (scene + person, or two style references),
   * else 1. Registered families and Comfy Partner models declare their own.
   */
  get editReferenceSlotCount(): number {
    if (this.isComfyPartner) {
      return Math.max(
        1,
        Math.min(EDIT_REFERENCE_SLOTS, this.comfyPartnerModel?.maxRefImages ?? 1),
      );
    }
    const registered = registeredMode(this.modelFamily, "image_edit");
    if (registered) return Math.max(1, Math.min(EDIT_REFERENCE_SLOTS, registered.max_references));
    if (this.isFlux3) return EDIT_REFERENCE_SLOTS;
    if (this.isKrea2) return KREA2_EDIT_MAX_REFERENCES;
    return this.isQwenEditPlus ? 3 : 1;
  }

  /** True when the selected model is a Pony Diffusion variant. */
  get isPony(): boolean {
    return this.modelFamily === "pony";
  }

  /** True when the selected model is AuraFlow. */
  get isAuraFlow(): boolean {
    return this.modelFamily === "auraflow";
  }

  /** In img2img/inpainting/outpainting/image_edit, the loaded source image owns width/height. */
  get hasAuthoritativeEditSource(): boolean {
    if (this._mode === "image_edit") return !!this.editReferenceImages[0];
    return (
      (this._mode === "img2img" || this._mode === "inpainting" || this._mode === "outpainting") &&
      !!this.inputImage
    );
  }

  /** True when the selected model is HunyuanDiT. */
  get isHunyuanDit(): boolean {
    return this.modelFamily === "hunyuandit";
  }

  /** True when the selected model is Stable Cascade. */
  get isCascade(): boolean {
    return this.modelFamily === "cascade";
  }

  /** True when the selected model is Mugen (SDXL with Flux2 VAE + rectified flow). */
  get isMugen(): boolean {
    return this.modelFamily === "mugen";
  }

  /** True when the selected model is Nanosaur (custom 1.2B DiT with DINOv3 VAE). */
  get isNanosaur(): boolean {
    return this.modelFamily === "nanosaur";
  }

  /** True when the model belongs to the SDXL-like family bucket. */
  get isSdxlLike(): boolean {
    return this.modelIsSdxlLike;
  }

  /** True when metadata or filename marks the active model as v-prediction. */
  get isVpredModel(): boolean {
    return this.isSdxlLike && signalsIndicateVPred(this.modelFamilySignals());
  }

  /** True when the selected model uses a fast/turbo-style variant preset. */
  get hasTurboModelVariant(): boolean {
    return this.modelTurboVariant !== "none";
  }

  /**
   * True when the selected model ignores negative prompts.
   *
   * Video is unconditional here rather than family-keyed: the H3 workflow guides
   * with `BasicGuider`, which has one conditioning input and no negative branch
   * at all, so nothing typed in that box could reach ComfyUI whatever checkpoint
   * the image side happens to have loaded.
   */
  get disablesNegativePrompt(): boolean {
    if (this.mode === "video") return true;
    const registered = findFamily(this.modelFamily);
    if (registered) return !registered.arch.negative_prompt;
    return [
      "flux1d",
      "flux1s",
      "flux1krea",
      "zit",
      "flux3klein",
    ].includes(this.modelFamily);
  }

  /**
   * True when the selected model runs on NovelAI rather than local ComfyUI.
   *
   * This is the switch the whole NovelAI mode hangs off: the UI uses it to hide
   * controls ComfyUI owns, and prompt building uses it for NovelAI's syntax.
   *
   * Video never runs on NovelAI (it has no video endpoint) and loads its own
   * model trio from the `video_*` fields, so a NovelAI image checkpoint left
   * selected does not put Video into NovelAI mode. `requestGeneration` applies
   * the same rule when it picks the backend.
   */
  get isNovelAi(): boolean {
    return this._mode !== "video" && isNovelAiModel(this.checkpoint);
  }

  get isComfyPartner(): boolean {
    return this._mode !== "video" && isComfyPartnerImageModel(this.checkpoint);
  }

  get comfyPartnerModel() {
    return findComfyPartnerImageModel(this.checkpoint) ?? null;
  }

  /**
   * How prompts for the active model are written: Danbooru tags, NovelAI's
   * tag dialect (Danbooru plus V5 tokens, `artist:`, `source#` and prose
   * lines), or natural language. An undetected family counts as tags, since
   * an unrecognised checkpoint is usually an SDXL merge.
   */
  get promptStyle(): "tags" | "novelai" | "prose" {
    if (this._mode === "video" || this.isComfyPartner) return "prose";
    if (this.isNovelAi) return "novelai";
    if (this.modelFamily === "unknown" || familyUsesTagPrompts(this.modelFamily)) return "tags";
    return "prose";
  }

  /** Capability flags for the selected NovelAI model, or null outside NovelAI mode. */
  get novelAiModel() {
    return findNovelAiModel(this.checkpoint) ?? null;
  }

  /** Effective capability flags after action-based model substitution (e.g. V5 Curated infill -> V4.5 Curated). */
  get effectiveNovelAiModel() {
    return effectiveNovelAiModelForAction(this.novelAiModel, this.isNovelAiInfill) ?? null;
  }

  /** True when the current UI mode sends NovelAI `action: "infill"`. */
  get isNovelAiInfill(): boolean {
    return this._mode === "inpainting" || this._mode === "outpainting";
  }

  /** Number of Precise Reference entries that will actually be sent for the current model/mode. */
  get novelAiActiveDirectorReferenceCount(): number {
    return novelAiActiveDirectorReferenceCount(
      this.novelAiModel,
      this.novelaiSettings.director_references,
      this.isNovelAiInfill,
    );
  }

  /** True when active Precise References override V5 Full Medium effort back to High. */
  get novelAiEffortForcedByPreciseReference(): boolean {
    return novelAiEffortForcedByPreciseReference(
      this.novelAiModel,
      this.novelaiSettings.director_references,
      this.isNovelAiInfill,
    );
  }

  /**
   * True when this generation runs on V5 Full's Medium effort checkpoint. The
   * stored pick is kept on other models and while Precise References force High,
   * so Medium comes back once the references are removed.
   */
  get novelAiMediumEffort(): boolean {
    return novelAiUsesMediumEffort(
      this.novelAiModel,
      this.novelaiSettings.effort,
      this.novelAiEffortForcedByPreciseReference,
    );
  }

  /**
   * Steps the NovelAI request will run. Medium effort pins its own count
   * whatever the slider says; the slider itself is left alone so High gets its
   * value back.
   */
  get novelAiSteps(): number {
    return this.novelAiMediumEffort ? NOVELAI_MEDIUM_EFFORT.steps : this.steps;
  }

  /** True when the model takes per-character prompts. */
  get supportsNovelAiCharacters(): boolean {
    return this.novelAiModel?.v4Prompt ?? false;
  }

  /**
   * True when Precise Reference (also called character reference) is available.
   *
   * Mutually exclusive with vibe transfer: NovelAI rejects a request carrying
   * both, so the UI must let only one be active at a time.
   */
  get supportsNovelAiPreciseReference(): boolean {
    return this.novelAiModel?.preciseReference ?? false;
  }

  get supportsNovelAiVibeTransfer(): boolean {
    return this.novelAiModel?.vibeTransfer ?? false;
  }

  /**
   * True when the model can return a transparent background.
   *
   * Only V5's VAE carries an alpha channel, so on anything older the toggle
   * would spend Anlas on a picture of a checkerboard. The Rust payload builder
   * gates the tag on the same flag, so a stale setting cannot leak through.
   */
  get supportsNovelAiTransparency(): boolean {
    return this.effectiveNovelAiModel?.alpha ?? false;
  }

  /**
   * The sigil to put in front of an artist tag when inserting it into a
   * prompt or copying it to the clipboard.
   *
   * ComfyUI mode keeps the `@artist` convention. NovelAI mode inserts the
   * tag bare, because there `@` is the prompt-chunk reference sigil
   * (`@[chunk name]`) and a stray one would read as a broken chunk
   * reference rather than an artist.
   *
   * Every feature that writes an artist tag goes through this so the
   * convention is decided in one place. Matching and removal must agree,
   * which is why `isArtistTagToken()` takes the same prefix.
   */
  get artistTagPrefix(): string {
    return this.isNovelAi ? "" : "@";
  }

  /**
   * The sigil the *saved style* form uses, which is a narrower rule than
   * `artistTagPrefix`: only Anima-family checkpoints were trained on
   * `@artist`, so a style built for SDXL/Pony/Illustrious stores the bare
   * danbooru name.
   *
   * NovelAI is excluded explicitly rather than relying on the family test.
   * A NovelAI model id is not a safetensors file, so no family metadata is
   * ever resolved for it, and leaning on `isAnima` alone would depend on
   * that clearing having happened.
   */
  get animaArtistTagPrefix(): string {
    return !this.isNovelAi && !this.isComfyPartner && this.isAnima ? "@" : "";
  }

  /**
   * Normalise a raw tag and prefix it for the current mode: underscores
   * become spaces (danbooru convention), unescaped parens and any trailing
   * `+`/`-` run are escaped so the prompt round-trips through the scheduler
   * and the emphasis translator, and any sigil the caller already supplied is
   * replaced rather than doubled.
   */
  formatArtistTag(tag: string): string {
    return this.artistTagPrefix + artistTagPromptBody(tag, { escapeParens: !this.isNovelAi });
  }

  /** Character prompts that would actually be sent. */
  get activeNovelAiCharacters(): NovelAiCharacter[] {
    return this.novelaiSettings.characters.filter(
      (c) => c.enabled && c.prompt.trim() !== "",
    );
  }

  /** True when the model uses rectified flow scheduling (SD3, Flux, AuraFlow, Mugen, Nanosaur). */
  get usesRectifiedFlow(): boolean {
    return this.isSd3 || this.isFlux || this.isAuraFlow || this.isMugen || this.isNanosaur;
  }

  private modelFamilySignals() {
    return {
      filename: this.diffusionModel ?? this.checkpoint,
      modelspecPredictionType: this.modelspecPredictionType,
      modelspecPredictKey: this.modelspecPredictKey,
      headerVPred: this.modelspecHeaderVPred,
      modelFamily: this.modelFamily,
    };
  }

  /**
   * Apply runtime metadata after async load and refresh autocomplete tags.
   */
  applyModelMetadata(meta: {
    modelspecPredictionType?: string | null;
    modelspecPredictKey?: string | null;
    modelspecHeaderVPred?: boolean;
    modelFamily?: ModelFamily | null;
    modelIsSdxlLike?: boolean;
    modelTurboVariant?: TurboModelVariant | null;
    modelRecommendedVae?: string | null;
    modelRecommendedClipModel?: string | null;
    modelRecommendedClipType?: string | null;
  }) {
    if (meta.modelspecPredictionType !== undefined) {
      this.modelspecPredictionType = meta.modelspecPredictionType;
    }
    if (meta.modelspecPredictKey !== undefined) {
      this.modelspecPredictKey = meta.modelspecPredictKey;
    }
    if (meta.modelspecHeaderVPred !== undefined) {
      this.modelspecHeaderVPred = meta.modelspecHeaderVPred;
    }
    if (meta.modelFamily !== undefined) {
      this.modelFamily = meta.modelFamily ?? "unknown";
    }
    if (meta.modelIsSdxlLike !== undefined) {
      this.modelIsSdxlLike = meta.modelIsSdxlLike;
    }
    if (meta.modelTurboVariant !== undefined) {
      this.modelTurboVariant = meta.modelTurboVariant ?? "none";
    }
    if (meta.modelRecommendedVae !== undefined) {
      this.modelRecommendedVae = meta.modelRecommendedVae ?? null;
    }
    if (meta.modelRecommendedClipModel !== undefined) {
      this.modelRecommendedClipModel = meta.modelRecommendedClipModel ?? null;
    }
    if (meta.modelRecommendedClipType !== undefined) {
      this.modelRecommendedClipType = meta.modelRecommendedClipType ?? null;
    }
    // Autocomplete tag-set sync is handled by an $effect in App.svelte that
    // watches the model family (stores must not import each other).
  }

  setModelFamilyOverride(modelKey: string, family: ModelFamily | null): void {
    const next = { ...this.modelFamilyOverrides };
    if (!family) {
      delete next[modelKey];
    } else {
      next[modelKey] = family;
    }
    this.modelFamilyOverrides = next;
    this.saveSettings();
  }

  /**
   * `category::filename` identifying the currently selected model, keyed on the
   * folder the file physically lives in. Using the physical folder matters after a
   * silent reclassification: the loaded-metadata key and the manual family
   * override key must both survive a restart that restores `useSplitModel: true`
   * for a model that still sits in `checkpoints/`.
   */
  currentModelMetadataKey(): string {
    if (this.useSplitModel && this.diffusionModel) {
      return `${this.modelSourceCategory ?? "diffusion_models"}::${this.diffusionModel}`;
    }
    if (this.checkpoint) return `${this.modelSourceCategory ?? "checkpoints"}::${this.checkpoint}`;
    return "";
  }

  /** Reset every model signal to its unknown-model default. */
  clearModelMetadata(): void {
    this._latestModelMetadataRequestId += 1;
    this._loadedModelMetadataKey = "";
    this.isModelMetadataLoading = false;
    this.modelSpec = null;
    this.modelSpecUnavailable = false;
    this.modelSourceCategory = null;
    this.mainModelWrongKind = null;
    this.mainModelIsFullCheckpoint = false;
    this.mainModelHasBakedVae = false;
    this.applyModelMetadata(UNKNOWN_MODEL_METADATA);
  }

  /**
   * Record a manual family override as the resolved metadata for `cacheKey` so
   * the App-level effect treats it as loaded instead of re-running detection.
   */
  prepareManualOverride(cacheKey: string): void {
    this._latestModelMetadataRequestId += 1;
    this._loadedModelMetadataKey = cacheKey;
    this.isModelMetadataLoading = false;
    this.modelSpec = null;
    this.modelSpecUnavailable = false;
    this.mainModelIsFullCheckpoint = false;
    this.mainModelHasBakedVae = false;
  }

  /** Drop the cached key so the next fetch re-runs backend detection. */
  invalidateModelMetadataCache(): void {
    this._latestModelMetadataRequestId += 1;
    this._loadedModelMetadataKey = "";
    this.isModelMetadataLoading = false;
  }

  /**
   * Resolve and apply family/spec metadata for the selected model. Driven by an
   * $effect in App.svelte rather than ModelSelector: that component is unmounted
   * whenever the Model panel is collapsed, and quality-tag injection in
   * toParams() keys off modelFamily, so it was silently skipped in that state.
   */
  async fetchAndApplyModelMetadata(
    category: string,
    filename: string,
    options: { applyPreset?: boolean } = {},
  ): Promise<void> {
    // GGUF carries no safetensors header, but the backend still resolves
    // family/turbo/recommended-encoder info from the filename and sidecars.
    const supportsSpec =
      filename.endsWith(".safetensors") || filename.toLowerCase().endsWith(".gguf");
    if (!filename || !supportsSpec) {
      this.clearModelMetadata();
      return;
    }

    const metadataKey = `${category}::${filename}`;
    const manualOverride = this.modelFamilyOverrides[metadataKey] ?? null;
    if (manualOverride) {
      this.prepareManualOverride(metadataKey);
      this.applyModelMetadata({
        ...UNKNOWN_MODEL_METADATA,
        modelFamily: manualOverride,
        modelIsSdxlLike: familyIsSdxlLike(manualOverride),
      });
      if (options.applyPreset !== false) this.applyModelSpecificPreset();
      return;
    }

    if (metadataKey === this._loadedModelMetadataKey && this.modelFamily !== "unknown") return;

    const requestId = ++this._latestModelMetadataRequestId;
    this.isModelMetadataLoading = true;
    this.mainModelWrongKind = null;
    this.mainModelIsFullCheckpoint = false;
    this.mainModelHasBakedVae = false;
    try {
      const spec = await readModelSpec(category, filename);
      if (requestId !== this._latestModelMetadataRequestId) return;
      if (this.currentModelMetadataKey() !== metadataKey) return;

      this.modelSpec = MODEL_SPEC_DISPLAY_FIELDS.some((field) => !!spec?.[field]) ? spec : null;
      this.modelSpecUnavailable = !this.modelSpec;

      const family = (spec?.family as ModelFamily | undefined) ?? "unknown";
      this._loadedModelMetadataKey = metadataKey;
      this.isModelMetadataLoading = false;
      this.applyModelMetadata({
        modelspecPredictionType: spec?.prediction_type ?? null,
        modelspecPredictKey: spec?.predict_key ?? null,
        modelspecHeaderVPred: spec?.header_v_pred === "true",
        modelFamily: family,
        modelIsSdxlLike: spec?.is_sdxl_like === "true",
        modelTurboVariant: toTurboModelVariant(spec?.turbo_model_variant),
        modelRecommendedVae: spec?.recommended_vae ?? null,
        modelRecommendedClipModel: spec?.recommended_clip_model ?? null,
        modelRecommendedClipType: spec?.recommended_clip_type ?? null,
      });
      this.applyDetectedModelKind(category, filename, spec?.model_kind ?? null);
      this.mainModelHasBakedVae = spec?.baked_vae === "true";
      this.ensureRecommendedSplitClip(models.textEncoders);
      this.ensureRecommendedSplitVae(models.vaes);
      if (options.applyPreset !== false) this.applyModelSpecificPreset();
      // Nothing resolved — clear the key so a later selection retries detection.
      if (family === "unknown") this._loadedModelMetadataKey = "";
    } catch {
      if (requestId !== this._latestModelMetadataRequestId) return;
      if (this.currentModelMetadataKey() !== metadataKey) return;

      this._loadedModelMetadataKey = "";
      this.isModelMetadataLoading = false;
      this.modelSpec = null;
      this.modelSpecUnavailable = true;
      this.applyModelMetadata(UNKNOWN_MODEL_METADATA);
    }
  }

  /**
   * Silently switch loader mode when detection says the file isn't what its folder
   * claims. Backend `model_kind` comes from safetensors tensor keys (baked CLIP/VAE
   * trees mean a full checkpoint, diffusion-only keys mean a split file), from the
   * container for GGUF, or from the resolved family as a fallback.
   *
   * No dialog, no banner: the user picked a file and it just works. `modelSourceCategory`
   * keeps pointing at the physical folder so the backend can load it by absolute path.
   */
  private applyDetectedModelKind(
    category: string,
    filename: string,
    modelKind: string | null,
  ): void {
    this.mainModelIsFullCheckpoint = modelKind === "checkpoint";
    // A text encoder or VAE picked as the model cannot load as one; the model
    // panel and toParams() say so instead of letting ComfyUI fail on it.
    this.mainModelWrongKind = modelKind === "text_encoder" || modelKind === "vae" ? modelKind : null;
    if (this.mainModelWrongKind) {
      this.modelSourceCategory = null;
      return;
    }

    // GGUF stays on the existing error path: UnetLoaderGGUF is a third-party node
    // with no absolute-path input, so a misplaced .gguf can't be loaded anyway.
    if (!modelKind || filename.toLowerCase().endsWith(".gguf")) {
      this.modelSourceCategory = null;
      return;
    }

    if (modelKind === "diffusion_model" && category === "checkpoints") {
      this.modelSourceCategory = "checkpoints";
      // Order matters: diffusionModel must be set before useSplitModel so no
      // reactive effect ever observes split mode with an unresolved model.
      this.diffusionModel = filename;
      this.useSplitModel = true;
      return;
    }

    if (modelKind === "checkpoint" && category === "diffusion_models") {
      this.modelSourceCategory = "diffusion_models";
      this.checkpoint = filename;
      this.useSplitModel = false;
      this.diffusionModel = null;
      this.clipModel = null;
      this.clipType = null;
      return;
    }

    this.modelSourceCategory = null;
  }

  ensureRecommendedSplitClip(encoders: string[], save = false): void {
    if (!this.useSplitModel) return;

    const recommendedModel = this.modelRecommendedClipModel?.trim();
    const recommendedType = this.modelRecommendedClipType?.trim();
    if (!recommendedType) return;

    const currentModel = this.clipModel?.trim() ?? "";
    const currentType = this.clipType?.trim() ?? "";

    // Krea 2 has a stock and an uncensored encoder; honour the user's choice
    // over the backend's first filename match. Null (none installed, or the
    // inventory not loaded) falls through to the generic handling below.
    if (recommendedType === "krea2") {
      const picked = pickKrea2Encoder(encoders, this.clipModel, this.krea2UncensoredEncoder);
      if (picked) {
        if (currentModel !== picked || currentType !== recommendedType) {
          this.clipModel = picked;
          this.clipType = recommendedType;
          if (save) this.saveSettings();
        }
        return;
      }
    }

    // The backend knows the family's loader type but found no installed encoder
    // whose filename it recognizes. Strict families (Anima, Z-Image, Krea 2,
    // Ideogram 4) report it this way rather than guess, and a fine-tune that
    // ships its own encoder (e.g. "pieModelsAnima_cottage_txt") always lands
    // here. Before this branch existed, clipType stayed null and generation
    // failed with "Split model text encoder type is still loading." (#725).
    if (!recommendedModel) {
      // The loader type belongs to the family, so apply it regardless. Keep the
      // user's encoder file (it is often the fine-tune's own), dropping it only
      // once it is no longer installed. An empty list means the inventory has
      // not loaded yet, not that nothing is installed.
      const staleModel =
        !!currentModel && encoders.length > 0 && !encoders.includes(currentModel);
      if (currentType !== recommendedType || staleModel) {
        this.clipType = recommendedType;
        if (staleModel) this.clipModel = null;
        if (save) this.saveSettings();
      }
      return;
    }

    const currentMissing = !!currentModel && !encoders.includes(currentModel);

    if (!currentModel || currentMissing || currentType !== recommendedType) {
      this.clipModel = recommendedModel;
      this.clipType = recommendedType;
      if (save) this.saveSettings();
    }
  }

  /**
   * Stability's SD3 / SD3.5 release files hold the VAE but no encoders. Sitting
   * in `checkpoints/`, they decode with that VAE unless the user picks an SD3 one
   * (the backend loads MODEL and VAE from one checkpoint loader, see
   * `templates/sd3.rs`), so an empty VAE is the right setting for them.
   */
  get splitVaeFromModelFile(): boolean {
    return (
      this.useSplitModel &&
      this.isSd3 &&
      this.mainModelHasBakedVae &&
      this.modelSourceCategory === "checkpoints"
    );
  }

  ensureRecommendedSplitVae(vaes: string[], save = false): void {
    if (!this.useSplitModel) return;

    if (this.splitVaeFromModelFile) {
      // Keep an installed SD3 VAE the user picked; drop anything else (an SDXL
      // VAE left over from the last model) so the file's own VAE is used.
      const current = this.vae.trim();
      if (current && !shouldKeepSplitVae(current, this.modelFamily, vaes)) {
        this.vae = "";
        if (save) this.saveSettings();
      }
      return;
    }

    const recommended = this.modelRecommendedVae?.trim();
    if (!recommended) return;

    const current = this.vae.trim();
    if (current === recommended) return;
    // Keep a pick that is installed and decodes this family's latents, such as a
    // sharpened Qwen Image VAE on Anima or Krea 2. Only an empty, missing or
    // mismatched VAE (an SDXL VAE left over on Anima, say) gets replaced.
    if (shouldKeepSplitVae(current, this.modelFamily, vaes)) return;
    this.vae = recommended;
    if (save) this.saveSettings();
  }

  /** SDXL-style area conditioning (ConditioningSetArea). */
  get supportsRegionalConditioning(): boolean {
    if (this.mode !== "txt2img") return false;
    // Both regional strategies are ComfyUI graph rewrites. Remote APIs take a
    // finished prompt over HTTP, so neither can apply there.
    if (this.isNovelAi || this.isComfyPartner) return false;
    return this.isSdxlLike;
  }

  /** Sequential masked inpaint per region (works on Anima + optional SDXL). */
  get supportsRegionalInpaintChain(): boolean {
    if (this.isNovelAi || this.isComfyPartner) return false;
    return this.mode === "txt2img" && (this.isAnima || this.supportsRegionalConditioning);
  }

  get effectiveRegionalStrategy(): RegionalPromptStrategy {
    if (!this.supportsRegionalInpaintChain && !this.supportsRegionalConditioning) {
      return "conditioning";
    }
    if (this.isAnima) return "inpaint_chain";
    if (this.supportsRegionalConditioning && this.regionalPromptStrategy === "conditioning") {
      return "conditioning";
    }
    return "inpaint_chain";
  }

  get canChooseRegionalStrategy(): boolean {
    return this.supportsRegionalConditioning && this.supportsRegionalInpaintChain && !this.isAnima;
  }

  /** txt2img regional prompting (GUI regions + <region> tags). */
  get supportsRegionalPrompting(): boolean {
    return this.supportsRegionalConditioning || this.supportsRegionalInpaintChain;
  }

  /** GUI + inline `<region>` tags with valid geometry and prompt text (for inpaint chain). */
  getValidRegionalSelectionsForInpaint(): RegionalPromptSelection[] {
    const fromGui = this.regionalPrompts.filter(
      (r) => r.text.trim() && r.width > 0 && r.height > 0,
    );
    if (fromGui.length > 0) {
      const seen = new Set<string>();
      return fromGui.filter((r) => {
        const key = r.id || `${r.x},${r.y},${r.width},${r.height},${r.text.trim()}`;
        if (seen.has(key)) return false;
        seen.add(key);
        return true;
      });
    }
    const parsed = parseRegionalPrompt(this.positivePrompt);
    return parsed.regions.map((region, index) => ({
      id: `region-tag-${index}`,
      shape: "box" as const,
      text: region.text,
      strength: 1,
      x: region.x,
      y: region.y,
      width: region.width,
      height: region.height,
    }));
  }

  private _storeReady = false;

  constructor() {
    this.loadPromptHistory();
    this._modelParamMemory = readModelParamMemoryFromStorage();
  }

  get stylePresetOptions(): StylePreset[] {
    return STYLE_PRESETS;
  }

  /**
   * Merge a system tag fragment (quality tags, style preset, Artist Style,
   * Prompt Chunk) into a prompt. ComfyUI prompts are flat tag lists, so
   * `mergeComfyTags` may re-tokenize them on commas. NovelAI prompts carry
   * layout that matters (a `Text:` block on its own line, blank lines between
   * rendered strings, prose lines), so they go through `mergeNovelAiTags`,
   * which splices the new tags in ahead of the `Text:` block and leaves the
   * rest untouched. Both only dedupe the incoming tags, never the prompt's own.
   */
  private mergeIntoPrompt(prompt: string, tags: string, where: "before" | "after"): string {
    if (this.isNovelAi) return mergeNovelAiTags(prompt, tags, where);
    return mergeComfyTags(prompt, tags, where);
  }

  private loadPromptHistory() {
    try {
      const raw = localStorage.getItem(userScopedKey(PROMPT_HISTORY_KEY));
      if (!raw) return;
      const parsed = JSON.parse(raw) as PromptHistoryEntry[];
      if (!Array.isArray(parsed)) return;
      this.promptHistory = parsed
        .filter((entry) => !!entry?.id)
        .slice(0, MAX_PROMPT_HISTORY);
    } catch (e) {
      console.error("Failed to load prompt history:", e);
    }
  }

  private savePromptHistory() {
    try {
      localStorage.setItem(userScopedKey(PROMPT_HISTORY_KEY), JSON.stringify(this.promptHistory.slice(0, MAX_PROMPT_HISTORY)));
      triggerSync();
    } catch (e) {
      console.error("Failed to save prompt history:", e);
    }
  }

  saveCurrentPromptToHistory() {
    // Snapshot the full concatenated prompt (main box + extra boxes) so history
    // entries stay self-contained — restoring one replays everything the user saw.
    const positivePrompt = joinPromptBoxes([
      this.positivePrompt,
      ...this.extraPositiveBoxes.map((b) => b.content),
    ]);
    const negativePrompt = joinPromptBoxes([
      this.negativePrompt,
      ...this.extraNegativeBoxes.map((b) => b.content),
    ]);
    if (!positivePrompt && !negativePrompt) return;

    const existing = this.promptHistory.find(
      (entry) =>
        entry.positivePrompt === positivePrompt &&
        entry.negativePrompt === negativePrompt &&
        entry.mode === this.mode &&
        entry.stylePreset === this.stylePreset
    );

    const nextEntry: PromptHistoryEntry = {
      id: existing?.id ?? (crypto.randomUUID?.() || `${Date.now()}-${Math.random().toString(36).slice(2)}`),
      positivePrompt,
      negativePrompt,
      mode: this.mode,
      stylePreset: this.stylePreset,
      createdAt: Date.now(),
      favorite: existing?.favorite ?? false,
    };

    this.promptHistory = [
      nextEntry,
      ...this.promptHistory.filter((entry) => entry.id !== nextEntry.id),
    ].slice(0, MAX_PROMPT_HISTORY);

    this.savePromptHistory();
    this.saveCurrentModelMemory();
  }

  togglePromptFavorite(id: string) {
    this.promptHistory = this.promptHistory.map((entry) =>
      entry.id === id ? { ...entry, favorite: !entry.favorite } : entry
    );
    this.savePromptHistory();
  }

  removePromptHistoryEntry(id: string) {
    this.promptHistory = this.promptHistory.filter((entry) => entry.id !== id);
    this.savePromptHistory();
  }

  applyPromptHistoryEntry(id: string) {
    const entry = this.promptHistory.find((item) => item.id === id);
    if (!entry) return;

    // Mode first: crossing the image/video boundary swaps the prompt buckets, so
    // writing the prompt before the switch would park it in the bucket we are
    // leaving and then overwrite it with the one we arrive in.
    this.mode = entry.mode;
    this.positivePrompt = entry.positivePrompt;
    this.negativePrompt = entry.negativePrompt;
    // The stored prompt already includes any extra-box content (concatenated at
    // save time), so clear the boxes to avoid duplicating it back on top.
    this.extraPositiveBoxes = [];
    this.extraNegativeBoxes = [];
    this.stylePreset = entry.stylePreset;

    this.promptHistory = [
      { ...entry, createdAt: Date.now() },
      ...this.promptHistory.filter((item) => item.id !== entry.id),
    ];
    this.savePromptHistory();
    this.saveSettings();
  }

  private newBoxId(): string {
    return newBoxId();
  }

  addPositiveBox() {
    this.extraPositiveBoxes = [
      ...this.extraPositiveBoxes,
      { id: this.newBoxId(), name: "", content: "" },
    ];
    this.saveSettings();
  }

  removePositiveBox(id: string) {
    this.extraPositiveBoxes = this.extraPositiveBoxes.filter((b) => b.id !== id);
    this.saveSettings();
  }

  updatePositiveBox(id: string, patch: Partial<Pick<ExtraPromptBox, "name" | "content">>) {
    this.extraPositiveBoxes = this.extraPositiveBoxes.map((b) =>
      b.id === id ? { ...b, ...patch } : b
    );
    this.saveSettings();
  }

  addNegativeBox() {
    this.extraNegativeBoxes = [
      ...this.extraNegativeBoxes,
      { id: this.newBoxId(), name: "", content: "" },
    ];
    this.saveSettings();
  }

  removeNegativeBox(id: string) {
    this.extraNegativeBoxes = this.extraNegativeBoxes.filter((b) => b.id !== id);
    this.saveSettings();
  }

  updateNegativeBox(id: string, patch: Partial<Pick<ExtraPromptBox, "name" | "content">>) {
    this.extraNegativeBoxes = this.extraNegativeBoxes.map((b) =>
      b.id === id ? { ...b, ...patch } : b
    );
    this.saveSettings();
  }

  private resolveAvailableOption(options: string[], preferred: string, fallback: string): string {
    if (options.includes(preferred)) return preferred;
    if (options.includes(fallback)) return fallback;
    return options[0] ?? preferred;
  }

  /** True when ComfyUI lists RES4LYF's beta57 scheduler. */
  get beta57Available(): boolean {
    return models.schedulers.includes(BETA57_SCHEDULER);
  }

  /**
   * Switch the Anima painterly preset on or off. Only the scheduler changes:
   * steps, CFG and sampler stay on whatever the Anima variant (Base, Turbo,
   * Light Lavender) set, since beta57 is a texture choice, not a new recipe.
   * Off returns to the scheduler the Anima preset uses for this variant.
   */
  setBeta57Scheduler(on: boolean) {
    if (on) {
      if (this.beta57Available) this.scheduler = BETA57_SCHEDULER;
      return;
    }
    const preferred = this.isAnimaLightLavender ? "simple" : "sgm_uniform";
    this.scheduler = this.resolveAvailableOption(models.schedulers, preferred, "normal");
  }

  private applyResolvedPreset(preset: ModelPreset, keepSize = false) {
    this.steps = preset.steps;
    this.cfg = preset.cfg;
    this.samplerName = this.resolveAvailableOption(models.samplers, preset.samplerName, preset.samplerFallback ?? "euler");
    this.scheduler = this.resolveAvailableOption(models.schedulers, preset.scheduler, "normal");
    if (!keepSize && !this.hasAuthoritativeEditSource && !this.resolutionLocked) {
      this.width = preset.width;
      this.height = preset.height;
    }
    this.facefixGuideSize = Math.max(preset.width, preset.height) <= 512 ? 512 : 1024;
    this.facefixSteps =
      preset.steps <= 12
        ? Math.max(4, Math.ceil(preset.steps / 2))
        : Math.max(15, Math.round(preset.steps * 0.75));
    this.upscaleSteps = Math.ceil(preset.steps / 3);
    if (preset.upscaleDenoise !== undefined) {
      this.upscaleDenoise = preset.upscaleDenoise;
    }
    if (preset.fluxGuidance !== undefined) {
      this.fluxGuidance = preset.fluxGuidance;
    }
  }

  currentParamMemoryKey(): string | null {
    return modelMemoryKey({
      checkpoint: this.checkpoint,
      useSplitModel: this.useSplitModel,
      diffusionModel: this.diffusionModel,
    });
  }

  snapshotCurrentModelParams(): Omit<ModelParamSnapshot, "updatedAt"> {
    return {
      steps: this.steps,
      cfg: this.cfg,
      sampler: this.isNovelAi ? this.novelaiSettings.sampler : this.samplerName,
      scheduler: this.scheduler,
      width: this.width,
      height: this.height,
      fluxGuidance: this.fluxGuidance,
      vpredRescaleCfg: this.vpredRescaleCfg,
      vpredRescaleCfgMultiplier: this.vpredRescaleCfgMultiplier,
      smartGuidance: this.smartGuidance,
      nagEnabled: this.nagEnabled,
      apgEnabled: this.apgEnabled,
      easycacheEnabled: this.easycacheEnabled,
      loras: this.loras.map((l) => ({
        name: l.name,
        strength_model: l.strength_model,
        strength_clip: l.strength_clip,
        enabled: l.enabled,
      })),
    };
  }

  saveCurrentModelMemory(): void {
    if (!this.rememberModelParams || !this._storeReady) return;
    const key = this.currentParamMemoryKey();
    if (!key) return;
    this._modelParamMemory = upsertModelParamSnapshot(
      this._modelParamMemory,
      key,
      this.snapshotCurrentModelParams(),
    );
    writeModelParamMemoryToStorage(this._modelParamMemory);
  }

  onModelMemoryRestored(
    listener: (info: { key: string; modelName: string; prunedLoras: string[] }) => void,
  ): () => void {
    this._memoryRestoredListeners.add(listener);
    return () => {
      this._memoryRestoredListeners.delete(listener);
    };
  }

  restoreModelMemoryForCurrent(options: { notify?: boolean } = {}): boolean {
    this._restoredMemoryModelKey = null;
    if (!this.rememberModelParams) return false;
    const key = this.currentParamMemoryKey();
    const snap = getModelParamSnapshot(this._modelParamMemory, key);
    if (!key || !snap) return false;

    this.steps = snap.steps;
    this.cfg = snap.cfg;
    if (this.isNovelAi) {
      this.novelaiSettings = {
        ...this.novelaiSettings,
        sampler: toNovelAiSampler(snap.sampler),
      };
      this.scheduler = snap.scheduler;
      this.width = snapNovelAiDimension(snap.width);
      this.height = snapNovelAiDimension(snap.height);
    } else {
      this.samplerName =
        models.samplers.length > 0
          ? this.resolveAvailableOption(models.samplers, snap.sampler, "euler")
          : snap.sampler;
      this.scheduler =
        models.schedulers.length > 0
          ? this.resolveAvailableOption(models.schedulers, snap.scheduler, "normal")
          : snap.scheduler;
      this.width = snap.width;
      this.height = snap.height;
    }

    this.fluxGuidance = snap.fluxGuidance;
    this.vpredRescaleCfg = snap.vpredRescaleCfg;
    this.vpredRescaleCfgMultiplier = snap.vpredRescaleCfgMultiplier;
    this.smartGuidance = snap.smartGuidance;
    this.nagEnabled = snap.nagEnabled;
    this.apgEnabled = snap.apgEnabled;
    this.easycacheEnabled = snap.easycacheEnabled;

    let prunedLoras: string[] = [];
    if (this.isNovelAi || this.isComfyPartner) {
      this.loras = [];
    } else {
      const result = pruneMissingLoras(snap.loras, models.loras);
      prunedLoras = result.pruned;
      this.loras = result.loras.map((l) => ({
        name: l.name,
        strength_model: l.strength_model,
        strength_clip: l.strength_clip,
        enabled: l.enabled,
      }));
    }

    this._restoredMemoryModelKey = key;
    if (options.notify !== false) {
      const modelName =
        this.useSplitModel && this.diffusionModel ? this.diffusionModel : this.checkpoint;
      for (const listener of this._memoryRestoredListeners) {
        listener({ key, modelName, prunedLoras });
      }
    }
    return true;
  }

  applyPresetOrRestoreModelMemory(
    keepSize = false,
    options: { notify?: boolean } = {},
  ): boolean {
    if (this.restoreModelMemoryForCurrent(options)) {
      this.saveSettings();
      return true;
    }
    this.applyModelSpecificPreset(keepSize);
    this.saveSettings();
    return false;
  }

  resetCurrentModelMemory(): void {
    const key = this.currentParamMemoryKey();
    if (key) {
      this._modelParamMemory = deleteModelParamSnapshot(this._modelParamMemory, key);
      writeModelParamMemoryToStorage(this._modelParamMemory);
    }
    this._restoredMemoryModelKey = null;
    this.modelPresetAppliedKey = "";
    this.smartGuidance = false;
    this.nagEnabled = false;
    this.apgEnabled = false;
    this.easycacheEnabled = false;
    this.vpredRescaleCfg = true;
    this.vpredRescaleCfgMultiplier = 0.7;
    this.fluxGuidance = 3.5;
    this.loras = [];
    if (this.isNovelAi && this.checkpoint) {
      this.selectNovelAiModel(this.checkpoint, { skipSavePrevious: true, restoreMemory: false });
      return;
    }
    if (this.isComfyPartner && this.checkpoint) {
      this.selectComfyPartnerModel(this.checkpoint, { skipSavePrevious: true, restoreMemory: false });
      return;
    }
    this.applyModelSpecificPreset();
    this.saveSettings();
  }

  selectLocalCheckpoint(
    name: string,
    options: { notify?: boolean } = {},
  ): void {
    this.saveCurrentModelMemory();
    this.useSplitModel = false;
    this.diffusionModel = null;
    this.modelSourceCategory = null;
    this.clipModel = null;
    this.clipType = null;
    this.checkpoint = name;
    this.applyModelMetadata(UNKNOWN_MODEL_METADATA);
    this.applyPresetOrRestoreModelMemory(false, { notify: options.notify });
  }

  async selectLocalDiffusionModel(
    filename: string,
    options: { notify?: boolean } = {},
  ): Promise<void> {
    this.saveCurrentModelMemory();
    this.useSplitModel = true;
    this.diffusionModel = filename;
    this.checkpoint = filename;
    this.modelSourceCategory = null;
    const restored = this.restoreModelMemoryForCurrent({ notify: options.notify });
    await this.fetchAndApplyModelMetadata("diffusion_models", filename, {
      applyPreset: !restored,
    });
    if (!restored) {
      this.applyModelSpecificPreset();
    }
    this.saveSettings();
  }

  /**
   * Switch to a NovelAI model.
   *
   * NovelAI models have no file on disk, so none of the metadata detection that
   * `selectCheckpoint` triggers applies. This clears the local-model state that
   * would otherwise linger and applies NovelAI's own recommended sampling
   * settings, which differ sharply from any local model's.
   */
  selectNovelAiModel(
    id: string,
    options: { skipSavePrevious?: boolean; restoreMemory?: boolean; notify?: boolean } = {},
  ) {
    if (!options.skipSavePrevious) {
      this.saveCurrentModelMemory();
    }
    this.useSplitModel = false;
    this.diffusionModel = null;
    this.modelSourceCategory = null;
    this.clipModel = null;
    this.clipType = null;
    this.vae = "";
    this.loras = [];
    this.checkpoint = id;
    this.applyModelMetadata(UNKNOWN_MODEL_METADATA);
    this.novelaiSettings = {
      ...this.novelaiSettings,
      sampler: toNovelAiSampler(this.novelaiSettings.sampler),
    };
    // Applied unconditionally rather than through `applyModelSpecificPreset`:
    // its Advanced Mode escape hatch preserves the user's params on a swap, and
    // a local model's steps and CFG are simply wrong for NovelAI.
    this.steps = NOVELAI_DEFAULTS.steps;
    this.cfg = NOVELAI_DEFAULTS.cfg;
    // NovelAI rejects any dimension off a 64px grid. Snapping here rather than
    // only in DimensionControls covers the panel being collapsed or unmounted,
    // and a local model is happy on the coarser grid too.
    this.width = snapNovelAiDimension(this.width);
    this.height = snapNovelAiDimension(this.height);
    // Keyed as applied so a later switch back to a local model still re-presets.
    this.modelPresetAppliedKey = `cp:${id}|novelai|none`;
    if (options.restoreMemory !== false) {
      this.restoreModelMemoryForCurrent({ notify: options.notify });
    }
    this.saveSettings();
  }

  selectComfyPartnerModel(
    id: string,
    options: { skipSavePrevious?: boolean; restoreMemory?: boolean; notify?: boolean } = {},
  ) {
    if (!options.skipSavePrevious) {
      this.saveCurrentModelMemory();
    }
    this.useSplitModel = false;
    this.diffusionModel = null;
    this.modelSourceCategory = null;
    this.clipModel = null;
    this.clipType = null;
    this.vae = "";
    this.loras = [];
    this.checkpoint = id;
    this.applyModelMetadata(UNKNOWN_MODEL_METADATA);
    this.coerceComfyPartnerSettings();
    this.modelPresetAppliedKey = `cp:${id}|comfy-partner|none`;
    if (options.restoreMemory !== false) {
      this.restoreModelMemoryForCurrent({ notify: options.notify });
    }
    this.saveSettings();
  }

  /**
   * Patch NovelAI's wire settings.
   *
   * Spread-replaced rather than mutated in place so the object the persisted
   * snapshot captures is a new one, and persisted immediately: these are
   * request fields, and a lost write silently changes what NovelAI is asked for.
   */
  updateNovelAiSettings(patch: Partial<NovelAiSettings>) {
    this.novelaiSettings = { ...this.novelaiSettings, ...patch };
    this.saveSettings();
  }

  /** Patch the nested face-detail block without the panel spreading it by hand. */
  updateNovelAiFaceDetail(patch: Partial<NovelAiFaceDetail>) {
    this.updateNovelAiSettings({
      face_detail: { ...this.novelaiSettings.face_detail, ...patch },
    });
  }

  /** Patch the nested multi-character Precise Reference block. */
  updateNovelAiMultiCharPr(patch: Partial<NovelAiMultiCharPr>) {
    this.updateNovelAiSettings({
      multi_char_pr: { ...this.novelaiSettings.multi_char_pr, ...patch },
    });
  }

  /** Patch the nested queued NovelAI Enhance refiner block. */
  updateNovelAiEnhance(patch: Partial<NovelAiEnhance>) {
    this.updateNovelAiSettings({
      enhance: { ...this.novelaiSettings.enhance, ...patch },
    });
  }

  /**
   * Steps the face detailer actually runs at.
   *
   * Resolved on read rather than mirrored into `face_detail.steps` by an
   * effect, so there is no duplicated state to drift out of sync.
   * `setNovelAiFaceDetailSteps` breaks the link and the `steps` setter restores
   * it, which makes a hand-set detailer count an override of the current main
   * value rather than a permanent divorce from it.
   */
  get novelAiFaceDetailSteps(): number {
    const face = this.novelaiSettings.face_detail;
    return face.steps_linked ? this.steps : face.steps;
  }

  /**
   * Pin the detailer's steps to an explicit value, overriding the main slider
   * until that slider next moves. Only the detailer's own controls call this.
   */
  setNovelAiFaceDetailSteps(steps: number) {
    this.updateNovelAiFaceDetail({ steps, steps_linked: false });
  }

  /**
   * Pick the local model the free post-process pass samples with.
   *
   * Architecture, v-pred and loader mode travel with that model, not with the
   * selected one: `checkpoint` names a NovelAI model in this mode, so the usual
   * metadata pass has nothing to say about the refiner and the spec has to be
   * read separately. Passing null clears the lot together, since a stale
   * architecture or text encoder would be applied to whatever is picked next.
   *
   * Split-file models are offered alongside checkpoints and carry no text
   * encoder or VAE of their own, so the companions are resolved here from the
   * spec's recommendations. `encoders` and `vaes` are passed in rather than
   * read from the models store: this store must not import feature stores.
   */
  async setNovelAiLocalCheckpoint(
    filename: string | null,
    category = "checkpoints",
    encoders: string[] = [],
    vaes: string[] = [],
  ) {
    if (!filename) {
      this.updateNovelAiSettings({
        local_checkpoint: null,
        local_architecture: null,
        local_is_vpred: false,
        local_model_category: null,
        local_use_split_model: false,
        local_clip_model: null,
        local_clip_type: null,
        local_vae: null,
        local_architecture_files: {},
        local_sampler: null,
        local_scheduler: null,
        local_cfg: null,
      });
      return;
    }
    this.updateNovelAiSettings({
      local_checkpoint: filename,
      local_model_category: category,
    });
    let spec: ModelSpec | null = null;
    try {
      spec = await readModelSpec(category, filename);
    } catch {
      spec = null;
    }
    // A later pick may have landed while the spec read was in flight.
    if (this.novelaiSettings.local_checkpoint !== filename) return;

    // Detection wins over the folder it was listed under: a split file dropped
    // into checkpoints/ still needs the UNET loaders, and a full checkpoint
    // filed under diffusion_models/ still needs CheckpointLoaderSimple. GGUF is
    // left on the folder's word, as UnetLoaderGGUF has no absolute-path input.
    const modelKind = filename.toLowerCase().endsWith(".gguf")
      ? null
      : (spec?.model_kind ?? null);
    const useSplit =
      modelKind === "diffusion_model"
        ? true
        : modelKind === "checkpoint"
          ? false
          : category === "diffusion_models";

    // The sampler has to be settled here, not at send time: the top-level
    // sampler and CFG belong to the NovelAI request, whose sampler names
    // ComfyUI does not share, and the sampler panel is hidden in NovelAI mode
    // so nothing else fills them. Steps and denoise are left alone, because
    // the upscale and face-fix panels own those. Falling back to a generic
    // middle rather than to nothing, because the local pass has to put some
    // sampler in the graph.
    const rec = localPassSamplingFor(filename, spec);

    this.updateNovelAiSettings({
      local_architecture: spec?.family ?? null,
      local_is_vpred: signalsIndicateVPred({
        filename,
        modelspecPredictionType: spec?.prediction_type ?? null,
        modelspecPredictKey: spec?.predict_key ?? null,
        headerVPred: spec?.header_v_pred === "true",
      }),
      local_use_split_model: useSplit,
      local_clip_model: useSplit
        ? matchInstalledModel(spec?.recommended_clip_model, encoders)
        : null,
      local_clip_type: useSplit ? (spec?.recommended_clip_type ?? null) : null,
      local_vae: useSplit ? matchInstalledModel(spec?.recommended_vae, vaes) : null,
      local_architecture_files: useSplit ? localSlotFiles(spec?.family ?? null, encoders, vaes) : {},
      ...(this.novelaiSettings.local_sampling_override
        ? {}
        : {
            local_sampler: rec.samplerName,
            local_scheduler: rec.scheduler,
            local_cfg: rec.cfg,
          }),
    });
  }

  /**
   * Re-derive the local pass sampler from the saved local model.
   *
   * Those fields are settled when the model is picked and never shown, so a
   * pick made before the table knew its family keeps the generic fallback
   * forever. Krea 2 picked that way ran its refine at CFG 6, which a
   * guidance-distilled Turbo burns at. Reading the spec again on load lets a
   * table update reach settings that are already saved; the next save keeps it.
   */
  async refreshNovelAiLocalSampling() {
    if (this.novelaiSettings.local_sampling_override) return;
    const { local_checkpoint: filename, local_model_category: category } = this.novelaiSettings;
    if (!filename) return;
    let spec: ModelSpec | null = null;
    try {
      spec = await readModelSpec(category ?? "checkpoints", filename);
    } catch {
      return;
    }
    if (this.novelaiSettings.local_checkpoint !== filename) return;
    const rec = localPassSamplingFor(filename, spec);
    const current = this.novelaiSettings;
    if (
      current.local_sampler === rec.samplerName &&
      current.local_scheduler === rec.scheduler &&
      current.local_cfg === rec.cfg
    ) {
      return;
    }
    this.updateNovelAiSettings({
      local_sampler: rec.samplerName,
      local_scheduler: rec.scheduler,
      local_cfg: rec.cfg,
    });
  }

  /** Append a blank character prompt, up to the limit NovelAI's own UI offers. */
  addNovelAiCharacter() {
    if (this.novelaiSettings.characters.length >= novelAiMaxCharacters(this.checkpoint)) return;
    this.updateNovelAiSettings({
      characters: [...this.novelaiSettings.characters, createNovelAiCharacter()],
    });
  }

  updateNovelAiCharacter(index: number, patch: Partial<NovelAiCharacter>) {
    this.updateNovelAiSettings({
      characters: this.novelaiSettings.characters.map((c, i) =>
        i === index ? { ...c, ...patch } : c,
      ),
    });
  }

  removeNovelAiCharacter(index: number) {
    this.updateNovelAiSettings({
      characters: this.novelaiSettings.characters.filter((_, i) => i !== index),
    });
  }

  /**
   * Add a vibe from a base64 PNG.
   *
   * Vibe transfer and Precise Reference cannot both be sent: the payload
   * builder drops vibes as soon as a director reference is present, so adding
   * one here clears the other outright rather than leaving a panel populated
   * with settings that are silently ignored.
   */
  addNovelAiVibe(image: string) {
    if (this.novelaiSettings.vibes.length >= NOVELAI_MAX_VIBES) return;
    this.updateNovelAiSettings({
      vibes: [
        ...this.novelaiSettings.vibes,
        {
          image,
          encoding: null,
          encoded_model: null,
          encoded_information_extracted: null,
          strength: 0.6,
          information_extracted: 1.0,
        },
      ],
      director_references: [],
    });
  }

  updateNovelAiVibe(index: number, patch: Partial<NovelAiVibe>) {
    this.updateNovelAiSettings({
      vibes: this.novelaiSettings.vibes.map((v, i) => (i === index ? { ...v, ...patch } : v)),
    });
  }

  /**
   * Store the `.naiv4vibe` tokens the backend minted for these vibes.
   *
   * NovelAI charges 2 Anlas per encode, so keeping the token next to the
   * image it came from is what stops a re-run, or a restart, from paying
   * again. The model and extraction level travel with it: the backend
   * re-encodes when either no longer matches.
   */
  applyNovelAiVibeEncodings(entries: NovelAiVibeEncoding[]) {
    const byIndex = new Map(entries.map((e) => [e.index, e]));
    if (byIndex.size === 0) return;
    this.updateNovelAiSettings({
      vibes: this.novelaiSettings.vibes.map((vibe, index) => {
        const entry = byIndex.get(index);
        if (!entry) return vibe;
        return {
          ...vibe,
          encoding: entry.encoding,
          encoded_model: entry.encoded_model ?? null,
          encoded_information_extracted: entry.encoded_information_extracted ?? null,
        };
      }),
    });
  }

  removeNovelAiVibe(index: number) {
    this.updateNovelAiSettings({
      vibes: this.novelaiSettings.vibes.filter((_, i) => i !== index),
    });
  }

  /** Add a Precise Reference, clearing vibes for the same reason as above. */
  addNovelAiDirectorReference(
    image: string,
    description = "character",
    opts?: {
      strength?: number;
      fidelity?: number;
      enabled?: boolean;
      sourceCharacterId?: string;
      sourceRefId?: string;
      autoAttached?: boolean;
    },
  ) {
    if (this.novelaiSettings.director_references.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) return;
    const strengthMax = this.novelAiModel?.preciseReferenceStrengthMax ?? 1;
    const rawStrength = typeof opts?.strength === "number" && Number.isFinite(opts.strength) ? opts.strength : 1.0;
    const rawFidelity = typeof opts?.fidelity === "number" && Number.isFinite(opts.fidelity) ? opts.fidelity : 1.0;
    this.updateNovelAiSettings({
      director_references: [
        ...this.novelaiSettings.director_references,
        {
          image,
          description,
          strength: Math.max(0, Math.min(strengthMax, rawStrength)),
          fidelity: Math.max(0, Math.min(1, rawFidelity)),
          enabled: opts?.enabled ?? true,
          ...(opts?.sourceCharacterId ? { source_character_id: opts.sourceCharacterId } : {}),
          ...(opts?.sourceRefId ? { source_ref_id: opts.sourceRefId } : {}),
          ...(opts?.autoAttached !== undefined ? { auto_attached: opts.autoAttached } : {}),
        },
      ],
      vibes: [],
    });
  }

  clearNovelAiDirectorReferences() {
    if (this.novelaiSettings.director_references.length === 0) return;
    this.updateNovelAiSettings({ director_references: [] });
  }

  updateNovelAiDirectorReference(index: number, patch: Partial<NovelAiDirectorReference>) {
    this.updateNovelAiSettings({
      director_references: this.novelaiSettings.director_references.map((r, i) =>
        i === index ? { ...r, ...patch } : r,
      ),
    });
  }

  removeNovelAiDirectorReference(index: number) {
    this.updateNovelAiSettings({
      director_references: this.novelaiSettings.director_references.filter((_, i) => i !== index),
    });
  }

  /** Restore NovelAI's own recommended sampling settings. */
  applyNovelAiRecommendedSampling() {
    this.steps = NOVELAI_DEFAULTS.steps;
    this.cfg = NOVELAI_DEFAULTS.cfg;
    this.updateNovelAiSettings({
      sampler: NOVELAI_DEFAULTS.sampler,
      noise_schedule: NOVELAI_DEFAULTS.noiseSchedule,
      cfg_rescale: NOVELAI_DEFAULTS.cfgRescale,
    });
  }

  /**
   * The Enhance modal's "Curate it": V5 Full with cleaner, Curated-leaning
   * settings, plus extra avoids appended to the undesired content box. Prompt
   * content is left to whatever the rewrite wrote.
   */
  applyNovelAiCurate() {
    if (this.checkpoint !== NOVELAI_CURATE.model) this.selectNovelAiModel(NOVELAI_CURATE.model);
    this.steps = NOVELAI_CURATE.steps;
    this.cfg = NOVELAI_CURATE.cfg;
    // The size is kept as the user set it, only snapped onto NovelAI's grid
    // (which `selectNovelAiModel` already does when it switches models).
    this.width = snapNovelAiDimension(this.width);
    this.height = snapNovelAiDimension(this.height);
    this.batchSize = NOVELAI_CURATE.batchSize;
    this.negativePrompt = appendNovelAiCurateUc(this.negativePrompt ?? "");
    this.updateNovelAiSettings({
      effort: NOVELAI_CURATE.effort,
      quality_toggle: true,
      quality_preset: NOVELAI_CURATE.qualityPreset,
      uc_preset: NOVELAI_CURATE.ucPreset,
      sampler: NOVELAI_CURATE.sampler,
      noise_schedule: NOVELAI_CURATE.noiseSchedule,
      cfg_rescale: NOVELAI_CURATE.cfgRescale,
      variety_plus: false,
    });
  }

  /**
   * `keepSize` is set on a mode switch: only the sampling changes, the size
   * the user has in that mode stays.
   */
  applyModelSpecificPreset(keepSize = false) {
    // Autocomplete tag-set sync on model-family change is handled by an
    // $effect in App.svelte (stores must not import each other).

    // Only apply defaults when the selected model actually changed. Metadata
    // reloads for the same model (page remount on tab switch, app restart)
    // must not clobber settings the user has tweaked since.
    const presetKey = [
      this.useSplitModel && this.diffusionModel ? `dm:${this.diffusionModel}` : `cp:${this.checkpoint}`,
      this.modelFamily,
      this.modelTurboVariant,
      // A registered mode with its own sampling (an edit LoRA) re-applies
      // when the user switches into or out of that mode. Absent otherwise, so
      // every other model keeps the key it already saved.
      registeredMode(this.modelFamily, this._mode)?.sampling ? `mode:${this._mode}` : null,
    ]
      .filter((part) => part !== null)
      .join("|");
    if (presetKey === this.modelPresetAppliedKey) return;
    if (
      !keepSize &&
      this.rememberModelParams &&
      this._restoredMemoryModelKey &&
      this.currentParamMemoryKey() === this._restoredMemoryModelKey
    ) {
      this.modelPresetAppliedKey = presetKey;
      return;
    }
    const isFirstPresetApplication = !this.modelPresetAppliedKey;
    // Advanced Mode: after the first-ever application, preserve the user's generation
    // params on checkpoint swaps. Family/metadata detection runs separately in
    // applyModelMetadata(); only the param writes below are skipped.
    // Record the key only once the preset is actually applied (below) — recording
    // it here would let the idempotency guard suppress the preset forever if the
    // user later disables Advanced Mode on the same model.
    if (this.advancedMode && !isFirstPresetApplication) return;

    this.modelPresetAppliedKey = presetKey;

    // Moody Moss Mix, a MOSS-Image fine-tune, follows its author's 4K HD
    // workflow outside Image Edit: Euler on simple at 25 steps and CFG 3, from
    // a 2:3 base of about 1 MP that the second pass takes to 1.5x, and the
    // workflow's negative prompt when the box is empty.
    if (this.isMoodyMossMix && this._mode !== "image_edit") {
      if (!this.negativePrompt.trim()) this.negativePrompt = MOODY_MOSS_NEGATIVE;
      this.applyResolvedPreset({ ...MOODY_MOSS_SAMPLING, ...MOODY_MOSS_BASE_SIZE }, keepSize);
      return;
    }

    // A registered architecture declares its own defaults (per mode when the
    // mode wants other settings, e.g. an edit LoRA).
    const registered = registeredSampling(this.modelFamily, this._mode);
    if (registered) {
      this.applyResolvedPreset({
        steps: registered.steps,
        cfg: registered.cfg,
        samplerName: registered.sampler,
        scheduler: registered.scheduler,
        width: registered.width,
        height: registered.height,
      }, keepSize);
      return;
    }

    let preset: ModelPreset;
    switch (this.modelFamily) {
      // Nanosaur uses a custom DiT/VAE combo and prefers a taller default canvas.
      case "nanosaur":
        preset = {
          steps: 40,
          cfg: 7,
          samplerName: "euler",
          scheduler: "simple",
          width: 896,
          height: 1152,
          upscaleDenoise: 0.5,
        };
        break;

      // Flux is guidance-distilled, so keep CFG low and scheduler simple.
      case "flux1d":
        preset = {
          steps: 20,
          cfg: 1.0,
          samplerName: "euler",
          scheduler: "simple",
          width: 1024,
          height: 1024,
        };
        break;

      // Flux flux1krea and chroma.
      case "flux1krea":
      case "chroma":
        preset = {
          steps: 20,
          cfg: 3.0,
          samplerName: "euler",
          scheduler: "simple",
          width: 1024,
          height: 1024,
        };
        break;

      // Flux.1 Schnell is a separate distilled family.
      case "flux1s":
        preset = {
          steps: 4,
          cfg: 1.0,
          samplerName: "euler",
          scheduler: "simple",
          width: 1024,
          height: 1024,
        };
        break;

      // Flux.2 Dev.
      case "flux2d":
        preset = {
          steps: 20,
          cfg: 4.0,
          samplerName: "euler",
          scheduler: "simple",
          width: 1024,
          height: 1024,
        };
        break;

      // FLUX 3 Klein: Black Forest Labs' defaults (distilled 16 steps without
      // guidance, base 50 steps at CFG 3.5), Euler on the simple schedule as
      // in ComfyUI's bundled templates.
      case "flux3klein":
        preset = {
          steps: 16,
          cfg: 1.0,
          samplerName: "euler",
          scheduler: "simple",
          width: 1024,
          height: 1024,
        };
        break;
      case "flux3kleinbase":
        preset = {
          steps: 50,
          cfg: 3.5,
          samplerName: "euler",
          scheduler: "simple",
          width: 1024,
          height: 1024,
        };
        break;

      // Z-Image Base defaults.
      case "zib":
        preset = {
          steps: 30,
          cfg: 4.0,
          samplerName: "euler",
          scheduler: "normal",
          width: 1024,
          height: 1024,
        };
        break;

      // Z-Image Turbo defaults.
      case "zit":
        preset = {
          steps: 8,
          cfg: 1.0,
          samplerName: "euler",
          scheduler: "simple",
          width: 1024,
          height: 1024,
        };
        break;

      // AuraFlow defaults target rectified-flow style inference.
      case "auraflow":
        preset = {
          steps: 28,
          cfg: 3.5,
          samplerName: "euler",
          scheduler: "normal",
          width: 1024,
          height: 1024,
        };
        break;

      // HunyuanDiT benefits from a higher step/count CFG preset.
      case "hunyuandit":
        preset = {
          steps: 30,
          cfg: 6.0,
          samplerName: "euler",
          scheduler: "normal",
          width: 1024,
          height: 1024,
        };
        break;

      // SD 1.5 keeps the smaller canvas and classic DPM++/Karras combo.
      case "sd15":
        preset = {
          steps: this.hasTurboModelVariant ? 8 : 20,
          cfg: this.hasTurboModelVariant ? 1.5 : 5.0,
          samplerName: this.hasTurboModelVariant ? "euler" : "dpmpp_2m",
          scheduler: this.hasTurboModelVariant ? "normal" : "karras",
          width: 512,
          height: 512,
        };
        break;


      case "pony":
        preset = {
          steps: this.hasTurboModelVariant ? 10 : 25,
          cfg: this.hasTurboModelVariant ? 1.0 : 6.0,
          samplerName: this.hasTurboModelVariant ? "euler" : "euler_a",
          scheduler: "normal",
          width: 1024,
          height: 1024,
        };
        break;

      case "illustrious":
        preset = {
          steps: this.hasTurboModelVariant ? 10 : 20,
          // euler_ancestral_cfg_pp is a CFG++ sampler tuned for low CFG (~1.5-2.2);
          // CFG 2.0 keeps it inside its band. Falls back to plain euler_ancestral
          // on older ComfyUI builds that lack the cfg_pp variant.
          cfg: this.hasTurboModelVariant ? 1.0 : 2.0,
          samplerName: this.hasTurboModelVariant ? "euler" : "euler_ancestral_cfg_pp",
          samplerFallback: this.hasTurboModelVariant ? "euler" : "euler_ancestral",
          scheduler: this.hasTurboModelVariant ? "normal" : "sgm_uniform",
          width: 1024,
          height: 1024,
        };
        break;

      // Anima, Wan, and Qwen share the same 16-channel latent workflow bucket.
      // Anima Turbo is distilled, so it runs at CFG 1 and 8-12 steps.
      case "anima":
        preset = this.isAnimaLightLavender
          ? {
              steps: 25,
              cfg: 4.0,
              samplerName: "euler",
              scheduler: "simple",
              width: 1024,
              height: 1024,
            }
          : {
              steps: this.hasTurboModelVariant ? 10 : 30,
              cfg: this.hasTurboModelVariant ? 1.0 : 4.0,
              samplerName: this.hasTurboModelVariant ? "euler" : "er_sde",
              scheduler: "sgm_uniform",
              width: 1024,
              height: 1024,
            };
        break;

      case "qwen":
        preset = {
          steps: 30,
          cfg: 4.0,
          samplerName: "er_sde",
          scheduler: "sgm_uniform",
          width: 1024,
          height: 1024,
        };
        break;

      // Qwen Image Edit / Edit Plus reuse the Qwen sampler preset.
      case "qwen_edit":
      case "qwen_edit_plus":
        preset = {
          steps: 30,
          cfg: 4.0,
          samplerName: "er_sde",
          scheduler: "sgm_uniform",
          width: 1024,
          height: 1024,
        };
        break;

      // Flux.1 Kontext is guidance-distilled; low CFG with FluxGuidance in the template.
      case "flux1kontext":
        preset = {
          steps: 28,
          cfg: 1.0,
          samplerName: "euler",
          scheduler: "simple",
          width: 1024,
          height: 1024,
          fluxGuidance: 2.5,
        };
        break;

      case "ideogram4":
        preset = {
          steps: 20,
          cfg: 4.0,
          samplerName: "euler",
          scheduler: "simple",
          width: 1024,
          height: 1024,
        };
        break;

      case "krea2":
        preset = {
          steps: this.hasTurboModelVariant ? 8 : 30,
          cfg: this.hasTurboModelVariant ? 1.0 : 4.0,
          samplerName: this.hasTurboModelVariant ? "euler" : "er_sde",
          scheduler: this.hasTurboModelVariant ? "simple" : "sgm_uniform",
          width: 1024,
          height: 1024,
        };
        break;

      case "sdxl":
      case "mugen":
      case "unknown":
      default:
        preset = {
          steps: this.hasTurboModelVariant ? 10 : 20,
          cfg: this.hasTurboModelVariant ? 1.0 : 5.0,
          samplerName: this.hasTurboModelVariant ? "euler" : "euler_cfg_pp",
          scheduler: this.hasTurboModelVariant ? "normal" : "sgm_uniform",
          width: 1024,
          height: 1024,
        };
        break;
    }

    this.applyResolvedPreset(preset, keepSize);
  }

  async loadSettings() {
    try {
      const saved = await ipcStore.get<Record<string, any>>(STORE_KEY);
      if (saved) {
        this.applySettingsSnapshot(saved);
        // Migrate: old default was "text_chunk", new default is "both" (stealth + text)
        if (!localStorage.getItem("mooshieui.metadataMode.v2")) {
          this.metadataMode = "both";
          localStorage.setItem("mooshieui.metadataMode.v2", "1");
        }
        console.log("Loaded saved settings, checkpoint:", this.checkpoint);
        // Autocomplete tag-set sync with the restored model is handled by an
        // $effect in App.svelte (stores must not import each other).
      }
    } catch (e) {
      console.error("Failed to load settings:", e);
    } finally {
      // Must stay after the awaited read: saveSettings() is a no-op until this
      // flips, so a keystroke during startup can't persist defaults over the
      // restored values. Set on the error path too, or saves break for good.
      this._storeReady = true;
    }
  }

  /**
   * Write a settings blob onto the live fields. Shared by the startup load and
   * by generation tabs, which swap whole snapshots in and out. A key missing
   * from `saved` leaves its field untouched, which is how tabs keep app-wide
   * preferences out of their snapshots.
   */
  applySettingsSnapshot(saved: Record<string, any>) {
    const savedMode = isGenerationMode(saved.mode) ? saved.mode : this._mode;
    // typeof rather than truthiness so a tab with no model or an empty prompt
    // clears the field instead of keeping the previous tab's value.
    if (typeof saved.checkpoint === "string") this.checkpoint = saved.checkpoint;
    if (saved.modelPresetAppliedKey !== undefined) this.modelPresetAppliedKey = saved.modelPresetAppliedKey;
    if (saved.vae !== undefined) this.vae = saved.vae;
    if (saved.samplerName) this.samplerName = saved.samplerName;
    if (saved.scheduler) this.scheduler = saved.scheduler;
    if (saved.steps) this.steps = saved.steps;
    if (saved.cfg !== undefined) this.cfg = saved.cfg;
    // String(...) coerces seeds persisted as numbers by older versions.
    if (saved.seed !== undefined) this.seed = String(saved.seed);
    if (saved.width) this.width = saved.width;
    if (saved.height) this.height = saved.height;
    if (saved.batchSize) this.batchSize = saved.batchSize;
    if (saved.denoise !== undefined) this.denoise = saved.denoise;
    if (saved.outpaintTop !== undefined) this.outpaintTop = Number(saved.outpaintTop) || 0;
    if (saved.outpaintBottom !== undefined) this.outpaintBottom = Number(saved.outpaintBottom) || 0;
    if (saved.outpaintLeft !== undefined) this.outpaintLeft = Number(saved.outpaintLeft) || 0;
    if (saved.outpaintRight !== undefined) this.outpaintRight = Number(saved.outpaintRight) || 0;
    if (saved.outpaintFeather !== undefined) this.outpaintFeather = Number(saved.outpaintFeather) || 0;
    if (saved.differentialDiffusion !== undefined) this.differentialDiffusion = saved.differentialDiffusion;
    // The parked bucket. The active one is loaded from the flat fields below,
    // which also carries a pre-split store forward: its single prompt lands
    // on whichever side the saved mode was on, and the other starts empty.
    if (saved.promptBuckets) this.promptBuckets = normalizePromptBuckets(saved.promptBuckets);
    if (typeof saved.positivePrompt === "string") this.positivePrompt = saved.positivePrompt;
    if (typeof saved.negativePrompt === "string") this.negativePrompt = saved.negativePrompt;
    if (Array.isArray(saved.extraPositiveBoxes)) {
      this.extraPositiveBoxes = sanitizePromptBoxes(saved.extraPositiveBoxes);
    }
    if (Array.isArray(saved.extraNegativeBoxes)) {
      this.extraNegativeBoxes = sanitizePromptBoxes(saved.extraNegativeBoxes);
    }
    if (Array.isArray(saved.loras)) {
      this.loras = saved.loras.map((l: any) => ({
        name: l.name || "",
        strength_model: l.strength_model ?? 1.0,
        strength_clip: l.strength_clip ?? 1.0,
        enabled: l.enabled ?? true,
        // Kept so words inserted from trigger chips still leave the prompt
        // when the LoRA is switched off after a restart.
        insertedWords: Array.isArray(l.insertedWords)
          ? l.insertedWords.filter((w: unknown): w is string => typeof w === "string" && w.trim() !== "")
          : undefined,
      }));
    }
    if (saved.upscaleEnabled !== undefined) this.upscaleEnabled = saved.upscaleEnabled;
    if (
      saved.upscaleMethod === "algorithmic" ||
      saved.upscaleMethod === "model" ||
      saved.upscaleMethod === "seedvr2" ||
      saved.upscaleMethod === "kandinsky_sr" ||
      saved.upscaleMethod === "novelai_enhance"
    ) {
      this.upscaleMethod = saved.upscaleMethod;
    }
    if (saved.upscaleModel !== undefined) this.upscaleModel = saved.upscaleModel;
    if (saved.upscaleScale !== undefined) this.upscaleScale = saved.upscaleScale;
    if (typeof saved.upscaleCreativity === "number" && Number.isFinite(saved.upscaleCreativity)) {
      this.upscaleCreativity = Math.max(0, Math.min(8, saved.upscaleCreativity));
    }
    if (saved.upscaleTargetScaleEnabled !== undefined)
      this.upscaleTargetScaleEnabled = saved.upscaleTargetScaleEnabled;
    if (saved.upscaleTargetScale !== undefined) this.upscaleTargetScale = saved.upscaleTargetScale;
    if (saved.upscaleDenoise !== undefined) this.upscaleDenoise = saved.upscaleDenoise;
    if (saved.upscaleSteps !== undefined) this.upscaleSteps = saved.upscaleSteps;
    if (saved.upscaleTileSize !== undefined) this.upscaleTileSize = saved.upscaleTileSize;
    if (saved.upscaleTiling !== undefined) this.upscaleTiling = saved.upscaleTiling;
    if (saved.upscaleFastRefine !== undefined) this.upscaleFastRefine = saved.upscaleFastRefine;
    if (saved.upscaleSoftGuidance !== undefined) this.upscaleSoftGuidance = saved.upscaleSoftGuidance;
    if (saved.upscaleSoftGuidanceMultiplier !== undefined) this.upscaleSoftGuidanceMultiplier = saved.upscaleSoftGuidanceMultiplier;
    if (saved.refineOnly !== undefined) this.refineOnly = saved.refineOnly;
    if (saved.savePreUpscaleImage !== undefined) this.savePreUpscaleImage = saved.savePreUpscaleImage;
    if (saved.smartGuidance !== undefined) this.smartGuidance = saved.smartGuidance;
    if (saved.vpredRescaleCfg !== undefined) this.vpredRescaleCfg = saved.vpredRescaleCfg;
    if (saved.moodyMossHd !== undefined) this.moodyMossHd = saved.moodyMossHd;
    if (saved.transparentBackground !== undefined) this.transparentBackground = saved.transparentBackground;
    if (saved.selfCorrection !== undefined) this.selfCorrection = saved.selfCorrection;
    if (saved.moodyMoss !== undefined) this.moodyMoss = restoreMoodyMossSettings(saved.moodyMoss);
    if (saved.vpredRescaleCfgMultiplier !== undefined) this.vpredRescaleCfgMultiplier = saved.vpredRescaleCfgMultiplier;
    if (saved.nagEnabled !== undefined) this.nagEnabled = saved.nagEnabled;
    if (saved.nagScale !== undefined) this.nagScale = saved.nagScale;
    if (saved.apgEnabled !== undefined) this.apgEnabled = saved.apgEnabled;
    if (saved.apgEta !== undefined) this.apgEta = saved.apgEta;
    if (saved.apgNormThreshold !== undefined) this.apgNormThreshold = saved.apgNormThreshold;
    if (saved.apgMomentum !== undefined) this.apgMomentum = saved.apgMomentum;
    if (saved.sparseAttention === "spark-attn" || saved.sparseAttention === "sol-attn" || saved.sparseAttention === "vsa") {
      this.sparseAttention = saved.sparseAttention;
    } else if (saved.sparseAttention !== undefined) {
      this.sparseAttention = "";
    }
    if (typeof saved.sparseAttentionKeepPercent === "number" && Number.isFinite(saved.sparseAttentionKeepPercent)) {
      this.sparseAttentionKeepPercent = Math.max(0.5, Math.min(95, saved.sparseAttentionKeepPercent));
    }
    if (typeof saved.sparseAttentionTau === "number" && Number.isFinite(saved.sparseAttentionTau)) {
      this.sparseAttentionTau = Math.max(0, Math.min(4, saved.sparseAttentionTau));
    }
    if (typeof saved.sparseAttentionRefOnly === "boolean") {
      this.sparseAttentionRefOnly = saved.sparseAttentionRefOnly;
    }
    if (typeof saved.easycacheEnabled === "boolean") {
      this.easycacheEnabled = saved.easycacheEnabled;
    }
    if (typeof saved.easycacheThreshold === "number" && Number.isFinite(saved.easycacheThreshold)) {
      this.easycacheThreshold = Math.max(0.0, Math.min(3.0, saved.easycacheThreshold));
    }
    if (typeof saved.easycacheStart === "number" && Number.isFinite(saved.easycacheStart)) {
      this.easycacheStart = Math.max(0.0, Math.min(1.0, saved.easycacheStart));
    }
    if (typeof saved.easycacheEnd === "number" && Number.isFinite(saved.easycacheEnd)) {
      this.easycacheEnd = Math.max(0.0, Math.min(1.0, saved.easycacheEnd));
    }
    if (typeof saved.torchCompileEnabled === "boolean") {
      this.torchCompileEnabled = saved.torchCompileEnabled;
    }
    if (saved.torchCompileBackend === "inductor" || saved.torchCompileBackend === "cudagraphs") {
      this.torchCompileBackend = saved.torchCompileBackend;
    } else if (saved.torchCompileBackend !== undefined) {
      this.torchCompileBackend = "inductor";
    }
    if (
      saved.seamlessTiling === "off" ||
      saved.seamlessTiling === "both" ||
      saved.seamlessTiling === "x" ||
      saved.seamlessTiling === "y"
    ) {
      this.seamlessTiling = saved.seamlessTiling;
    } else if (saved.seamlessTiling !== undefined) {
      this.seamlessTiling = "off";
    }
    if (saved.fluxGuidance !== undefined) this.fluxGuidance = saved.fluxGuidance;
    if (saved.krea2UncensoredEncoder !== undefined) this.krea2UncensoredEncoder = saved.krea2UncensoredEncoder;
    if (saved.useSplitModel !== undefined) this.useSplitModel = saved.useSplitModel;
    if (saved.diffusionModel !== undefined) this.diffusionModel = saved.diffusionModel;
    if (saved.modelSourceCategory !== undefined)
      this.modelSourceCategory = saved.modelSourceCategory;
    if (saved.clipModel !== undefined) this.clipModel = saved.clipModel;
    if (saved.clipType !== undefined) this.clipType = saved.clipType;
    if (saved.stylePreset !== undefined) this.stylePreset = saved.stylePreset;
    if (saved.stylePresetsEnabled !== undefined) this.stylePresetsEnabled = !!saved.stylePresetsEnabled;
    if (Array.isArray(saved.controlnetSlots) && saved.controlnetSlots.length > 0) {
      this.controlnetSlots = normalizeControlNetSlots(saved.controlnetSlots);
    } else if (
      saved.controlnetEnabled !== undefined ||
      saved.controlnetMode !== undefined ||
      saved.controlnetPreset !== undefined ||
      saved.controlnetModel !== undefined ||
      saved.controlnetPreprocessor !== undefined ||
      saved.controlnetStrength !== undefined ||
      saved.controlnetStartPercent !== undefined ||
      saved.controlnetEndPercent !== undefined
    ) {
      this.controlnetSlots = normalizeControlNetSlots(null, {
        enabled: saved.controlnetEnabled ?? this.controlnetEnabled,
        mode: saved.controlnetMode ?? this.controlnetMode,
        preset: saved.controlnetPreset !== undefined ? saved.controlnetPreset : this.controlnetPreset,
        model: saved.controlnetModel !== undefined ? saved.controlnetModel : this.controlnetModel,
        preprocessor:
          saved.controlnetPreprocessor !== undefined
            ? saved.controlnetPreprocessor
            : this.controlnetPreprocessor,
        strength: saved.controlnetStrength ?? this.controlnetStrength,
        startPercent: saved.controlnetStartPercent ?? this.controlnetStartPercent,
        endPercent: saved.controlnetEndPercent ?? this.controlnetEndPercent,
      });
    }
    if (saved.styleTransferEnabled !== undefined) this.styleTransferEnabled = saved.styleTransferEnabled;
    if (saved.styleReferenceImage !== undefined) this.styleReferenceImage = saved.styleReferenceImage;
    if (Array.isArray(saved.editReferenceImages)) {
      const slots = saved.editReferenceImages
        .slice(0, EDIT_REFERENCE_SLOTS)
        .map((v: unknown) => (typeof v === "string" && v ? v : null));
      while (slots.length < EDIT_REFERENCE_SLOTS) slots.push(null);
      this.editReferenceImages = slots;
    }
    if (saved.editReferenceStrength !== undefined)
      this.editReferenceStrength = saved.editReferenceStrength;
    if (saved.editSplitScreen !== undefined)
      this.editSplitScreen = saved.editSplitScreen;
    if (saved.krea2EditMethod !== undefined)
      this.krea2EditMethod = parseKrea2EditMethod(saved.krea2EditMethod);
    if (saved.krea2EditRefBoost !== undefined)
      this.krea2EditRefBoost =
        typeof saved.krea2EditRefBoost === "number" ? saved.krea2EditRefBoost : null;
    if (saved.krea2EditBeside !== undefined) this.krea2EditBeside = !!saved.krea2EditBeside;
    if (saved.ideogramSnapback !== undefined) this.ideogramSnapback = !!saved.ideogramSnapback;
    if (saved.cameraAngleEnabled !== undefined)
      this.cameraAngleEnabled = !!saved.cameraAngleEnabled;
    if (saved.cameraAzimuth !== undefined) this.cameraAzimuth = clampAzimuth(saved.cameraAzimuth);
    if (saved.cameraElevation !== undefined)
      this.cameraElevation = clampElevation(saved.cameraElevation);
    if (saved.cameraDistance !== undefined)
      this.cameraDistance = clampDistance(saved.cameraDistance);
    this.animaCameraEnabled = saved.animaCameraEnabled === true;
    this.animaCamera = normalizeAnimaCamera(saved.animaCamera);
    if (saved.videoVariant === "fl2va" || saved.videoVariant === "ref2va")
      this.videoVariant = saved.videoVariant;
    if (saved.videoDurationSeconds !== undefined)
      this.videoDurationSeconds = saved.videoDurationSeconds;
    // Clamped rather than taken as-is: settings written before the pixel
    // budget became a slider can hold values off the current range/step.
    if (saved.videoMegapixels !== undefined)
      this.videoMegapixels = clampH3Megapixels(saved.videoMegapixels);
    if (saved.videoAspectRatio !== undefined) this.videoAspectRatio = saved.videoAspectRatio;
    if (saved.videoFirstFrame !== undefined) this.videoFirstFrame = saved.videoFirstFrame;
    if (saved.videoLastFrame !== undefined) this.videoLastFrame = saved.videoLastFrame;
    if (saved.videoFirstFrameAspect !== undefined)
      this.videoFirstFrameAspect = saved.videoFirstFrameAspect;
    if (saved.videoLastFrameAspect !== undefined)
      this.videoLastFrameAspect = saved.videoLastFrameAspect;
    if (saved.videoFirstFrameAsLast !== undefined)
      this.videoFirstFrameAsLast = saved.videoFirstFrameAsLast;
    if (Array.isArray(saved.videoRefImages)) {
      const slots = saved.videoRefImages
        .slice(0, H3_MAX_REF_IMAGES)
        .map((v: unknown) => (typeof v === "string" && v ? v : null));
      while (slots.length < H3_MAX_REF_IMAGES) slots.push(null);
      this.videoRefImages = slots;
    }
    if (Array.isArray(saved.videoRefVideos)) {
      const slots = saved.videoRefVideos
        .slice(0, H3_MAX_REF_VIDEOS)
        .map((v: unknown) => (typeof v === "string" && v ? v : null));
      while (slots.length < H3_MAX_REF_VIDEOS) slots.push(null);
      this.videoRefVideos = slots;
    }
    if (saved.videoRefVideoAudio !== undefined) {
      this.videoRefVideoAudio = saved.videoRefVideoAudio !== false;
    }
    if (saved.videoRifeEnabled !== undefined) this.videoRifeEnabled = saved.videoRifeEnabled;
    if (saved.videoRifeMultiplier !== undefined)
      this.videoRifeMultiplier = saved.videoRifeMultiplier;
    if (saved.videoRifeScaleFactor !== undefined)
      this.videoRifeScaleFactor = saved.videoRifeScaleFactor;
    if (saved.videoRifeFastMode !== undefined) this.videoRifeFastMode = saved.videoRifeFastMode;
    if (saved.videoRifeEnsemble !== undefined) this.videoRifeEnsemble = saved.videoRifeEnsemble;
    if (saved.videoInterpEngine !== undefined) this.videoInterpEngine = saved.videoInterpEngine;
    this.videoAcceleration = resolveVideoAcceleration(saved.videoAcceleration, saved.videoTurboEnabled);
    this.videoTurboPreset = h3TurboPreset(saved.videoTurboPreset, this.videoVariant).id;
    this.videoVdnPrecision = saved.videoVdnPrecision === "int8" ? "int8" : "bf16";
    this.videoSaveDraft = saved.videoSaveDraft === true;
    if (saved.videoTeacacheEnabled !== undefined)
      this.videoTeacacheEnabled = saved.videoTeacacheEnabled;
    if (saved.videoLivePreview !== undefined)
      this.videoLivePreview = saved.videoLivePreview;
    if (saved.videoTurboSteps !== undefined)
      this.videoTurboSteps = Math.min(
        H3_TURBO_MAX_STEPS,
        Math.max(H3_TURBO_MIN_STEPS, Math.round(saved.videoTurboSteps)),
      );
    if (saved.videoModelTier !== undefined) this.videoModelTier = saved.videoModelTier;
    if (saved.videoTurboLora !== undefined) this.videoTurboLora = saved.videoTurboLora;
    if (Array.isArray(saved.videoLoras)) {
      this.videoLoras = saved.videoLoras
        .filter((l: any) => l && typeof l.name === "string")
        .map((l: any) => {
          const strength = Number.isFinite(l.strength_model) ? l.strength_model : 1.0;
          return { name: l.name, strength_model: strength, strength_clip: strength, enabled: l.enabled ?? true };
        });
    }
    if (saved.videoSampler !== undefined) this.videoSampler = saved.videoSampler;
    if (saved.videoScheduler !== undefined) this.videoScheduler = saved.videoScheduler;
    if (saved.videoDiffusionModel !== undefined)
      this.videoDiffusionModel = saved.videoDiffusionModel;
    if (saved.videoClipModel !== undefined) this.videoClipModel = saved.videoClipModel;
    if (saved.videoVaeModel !== undefined) this.videoVaeModel = saved.videoVaeModel;
    if (saved.videoAudioVaeModel !== undefined)
      this.videoAudioVaeModel = saved.videoAudioVaeModel;
    if (
      saved.videoEngine === "minimax_h3" ||
      saved.videoEngine === "ltx25" ||
      saved.videoEngine === "wan22" ||
      saved.videoEngine === "pan2"
    ) {
      this.videoEngine = saved.videoEngine;
    }
    if (saved.videoLowNoiseModel !== undefined)
      this.videoLowNoiseModel = saved.videoLowNoiseModel;
    if (Array.isArray(saved.videoLowNoiseLoras)) {
      this.videoLowNoiseLoras = saved.videoLowNoiseLoras
        .filter((l: any) => l && typeof l.name === "string")
        .map((l: any) => {
          const strength = Number.isFinite(l.strength_model) ? l.strength_model : 1.0;
          return { name: l.name, strength_model: strength, strength_clip: strength, enabled: l.enabled ?? true };
        });
    }
    if (saved.videoLatentUpscaler !== undefined)
      this.videoLatentUpscaler = saved.videoLatentUpscaler;
    if (saved.videoTwoStageUpscale !== undefined)
      this.videoTwoStageUpscale = Boolean(saved.videoTwoStageUpscale);
    if (saved.videoWanDualExpert !== undefined)
      this.videoWanDualExpert = Boolean(saved.videoWanDualExpert);
    if (
      saved.videoWanMode === "t2v" ||
      saved.videoWanMode === "i2v" ||
      saved.videoWanMode === "ti2v_5b" ||
      saved.videoWanMode === "s2v"
    ) {
      this.videoWanMode = saved.videoWanMode;
    }
    if (saved.videoContextWindows !== undefined)
      this.videoContextWindows = Boolean(saved.videoContextWindows);
    if (saved.videoContextLength !== undefined)
      this.videoContextLength = saved.videoContextLength;
    if (saved.videoContextOverlap !== undefined)
      this.videoContextOverlap = saved.videoContextOverlap;
    if (saved.videoAudioEncoder !== undefined)
      this.videoAudioEncoder = saved.videoAudioEncoder;
    if (saved.videoAudioInput !== undefined)
      this.videoAudioInput = saved.videoAudioInput;
    if (saved.videoUseComfyCloud !== undefined)
      this.videoUseComfyCloud = Boolean(saved.videoUseComfyCloud);
    const savedComfyModel = COMFY_VIDEO_MODELS.find((m) => m.id === saved.videoComfyModel);
    if (savedComfyModel) {
      this.videoComfyModel = savedComfyModel.id;
    }
    if (typeof saved.videoComfyResolution === "string")
      this.videoComfyResolution = saved.videoComfyResolution;
    if (saved.videoComfyAudio !== undefined)
      this.videoComfyAudio = Boolean(saved.videoComfyAudio);
    if (typeof saved.comfyPartnerQuality === "string")
      this.comfyPartnerQuality = saved.comfyPartnerQuality;
    if (typeof saved.comfyPartnerResolution === "string")
      this.comfyPartnerResolution = saved.comfyPartnerResolution;
    if (typeof saved.comfyPartnerAspectRatio === "string")
      this.comfyPartnerAspectRatio = saved.comfyPartnerAspectRatio;
    this.coerceComfyVideoSettings();
    this.coerceComfyPartnerSettings();
    // Merged over the defaults rather than assigned, so a settings blob
    // written by an older build still gets every field NovelAI now needs.
    if (saved.novelaiSettings !== undefined) {
      const merged = {
        ...createDefaultNovelAiSettings(),
        ...(saved.novelaiSettings as Partial<NovelAiSettings>),
      };
      // The merge above is shallow, so references saved before Fidelity
      // existed arrive without it and would render as `undefined` on the
      // slider. Full strength is what those builds effectively sent.
      this.novelaiSettings = {
        ...merged,
        inpaint_strength:
          typeof merged.inpaint_strength === "number" &&
          Number.isFinite(merged.inpaint_strength) &&
          merged.inpaint_strength > 0
            ? Math.min(1, Math.max(0.01, merged.inpaint_strength))
            : 1.0,
        focused_inpainting: merged.focused_inpainting ?? false,
        outpaint_max_resolution: merged.outpaint_max_resolution ?? false,
        // Same shallow-merge problem one level down: a blob written before
        // a face-detail field existed would leave that field undefined.
        face_detail: {
          ...createDefaultNovelAiFaceDetail(),
          ...(merged.face_detail ?? {}),
        },
        multi_char_pr: {
          ...createDefaultNovelAiMultiCharPr(),
          ...(merged.multi_char_pr ?? {}),
        },
        enhance: {
          ...createDefaultNovelAiEnhance(),
          ...(merged.enhance ?? {}),
          scale: isEnhanceScaleChoice(merged.enhance?.scale) ? merged.enhance.scale : "1x",
          magnitude:
            typeof merged.enhance?.magnitude === "number"
              ? clampMagnitude(merged.enhance.magnitude)
              : MAGNITUDE_DEFAULT,
          use_advanced: Boolean(merged.enhance?.use_advanced),
          strength:
            typeof merged.enhance?.strength === "number"
              ? clampEnhanceStrength(merged.enhance.strength)
              : 0.5,
          noise:
            typeof merged.enhance?.noise === "number"
              ? clampEnhanceNoise(merged.enhance.noise)
              : 0,
        },
        director_references: (merged.director_references ?? []).map((reference) => ({
          ...reference,
          strength: reference.strength ?? 1.0,
          fidelity: reference.fidelity ?? 1.0,
          enabled: reference.enabled ?? true,
        })),
      };
      void this.refreshNovelAiLocalSampling();
    }
    if (saved.showNovelaiUsage !== undefined)
      this.showNovelaiUsage = saved.showNovelaiUsage;
    if (saved.naiEnhanceLanguage !== undefined)
      this.naiEnhanceLanguage = saved.naiEnhanceLanguage;
    if (saved.naiEnhanceKeepArtists !== undefined)
      this.naiEnhanceKeepArtists = saved.naiEnhanceKeepArtists;
    if (isEnhanceScaleChoice(saved.naiEnhanceScaleChoice))
      this.naiEnhanceScaleChoice = saved.naiEnhanceScaleChoice;
    if (typeof saved.naiEnhanceMagnitude === "number")
      this.naiEnhanceMagnitude = clampMagnitude(saved.naiEnhanceMagnitude);
    if (saved.styleTransferLowScaleEnd !== undefined) this.styleTransferLowScaleEnd = saved.styleTransferLowScaleEnd;
    if (saved.styleTransferHighScaleStart !== undefined) this.styleTransferHighScaleStart = saved.styleTransferHighScaleStart;
    if (saved.styleTransferBeta !== undefined) this.styleTransferBeta = saved.styleTransferBeta;
    if (saved.styleTransferAdainStrength !== undefined) this.styleTransferAdainStrength = saved.styleTransferAdainStrength;
    if (saved.styleTransferRfMode !== undefined) this.styleTransferRfMode = saved.styleTransferRfMode;
    if (saved.styleTransferGamma !== undefined) this.styleTransferGamma = saved.styleTransferGamma;
    if (saved.styleTransferGammaCurve !== undefined) this.styleTransferGammaCurve = saved.styleTransferGammaCurve;
    if (saved.styleTransferNormStrength !== undefined) this.styleTransferNormStrength = saved.styleTransferNormStrength;
    if (saved.styleTransferPmiAlpha !== undefined) this.styleTransferPmiAlpha = saved.styleTransferPmiAlpha;
    if (saved.styleTransferMegapixels !== undefined) this.styleTransferMegapixels = saved.styleTransferMegapixels;
    if (saved.styleTransferBlocks !== undefined) this.styleTransferBlocks = saved.styleTransferBlocks;
    if (saved.animaTeacacheEnabled !== undefined)
      this.animaTeacacheEnabled = saved.animaTeacacheEnabled;
    if (saved.styleRefEnabled !== undefined) this.styleRefEnabled = saved.styleRefEnabled;
    if (saved.styleRefImage !== undefined) this.styleRefImage = saved.styleRefImage;
    if (saved.styleRefStrength !== undefined) this.styleRefStrength = saved.styleRefStrength;
    if (saved.styleRefWeightType) this.styleRefWeightType = saved.styleRefWeightType;
    if (saved.styleRefStart !== undefined) this.styleRefStart = saved.styleRefStart;
    if (saved.styleRefEnd !== undefined) this.styleRefEnd = saved.styleRefEnd;
    if (saved.styleRefReduxModel !== undefined) this.styleRefReduxModel = saved.styleRefReduxModel;
    if (saved.styleRefClipVision !== undefined) this.styleRefClipVision = saved.styleRefClipVision;
    if (saved.guideImageEnabled !== undefined) this.guideImageEnabled = !!saved.guideImageEnabled;
    if (saved.guideImage !== undefined) this.guideImage = saved.guideImage;
    if (saved.guideStrength !== undefined) this.guideStrength = saved.guideStrength;
    if (saved.guideEndPercent !== undefined) this.guideEndPercent = saved.guideEndPercent;
    if (saved.styleRefImage2 !== undefined) this.styleRefImage2 = saved.styleRefImage2;
    this.animaRefMethod =
      saved.animaRefMethod === "snapref" ||
      saved.animaRefMethod === "role_ref_kv" ||
      saved.animaRefMethod === "art_style"
        ? saved.animaRefMethod
        : "anima_ref_adapter";
    if (typeof saved.animaArtStyleMatch === "number") this.animaArtStyleMatch = Math.max(0, Math.min(1, saved.animaArtStyleMatch));
    if (typeof saved.animaArtStyleRestyle === "boolean") this.animaArtStyleRestyle = saved.animaArtStyleRestyle;
    if (typeof saved.animaArtStyleMegapixels === "number") this.animaArtStyleMegapixels = Math.max(0.5, Math.min(4, saved.animaArtStyleMegapixels));
    if (saved.snaprefAdapter !== undefined) this.snaprefAdapter = saved.snaprefAdapter;
    if (
      saved.snaprefMode === "Character" ||
      saved.snaprefMode === "Character & Style" ||
      saved.snaprefMode === "Style" ||
      saved.snaprefMode === "Mix"
    ) {
      this.snaprefMode = saved.snaprefMode;
    }
    if (typeof saved.snaprefFidelity === "number") this.snaprefFidelity = Math.max(0, Math.min(1, saved.snaprefFidelity));
    if (typeof saved.snaprefTwoCharacters === "boolean") this.snaprefTwoCharacters = saved.snaprefTwoCharacters;
    if (Array.isArray(saved.snaprefReferences)) {
      this.snaprefReferences = saved.snaprefReferences.slice(0, 8).map((r: any) => ({
        image: typeof r?.image === "string" ? r.image : null,
        strength: typeof r?.strength === "number" ? Math.max(0, Math.min(2, r.strength)) : 1,
        ...(r?.role === "cs" || r?.role === "char" || r?.role === "style" ? { role: r.role } : {}),
      }));
      while (this.snaprefReferences.length < 2) this.snaprefReferences = [...this.snaprefReferences, { image: null, strength: 1 }];
    }
    if (saved.roleRefKvAdapter !== undefined) this.roleRefKvAdapter = saved.roleRefKvAdapter;
    if (typeof saved.roleRefKvStrength === "number") this.roleRefKvStrength = Math.max(0, Math.min(2, saved.roleRefKvStrength));
    if (saved.animaRefGuidance !== undefined) this.animaRefGuidance = saved.animaRefGuidance;
    if (saved.animaRefCorrection) this.animaRefCorrection = saved.animaRefCorrection;
    if (saved.facefixEnabled !== undefined) this.facefixEnabled = saved.facefixEnabled;
    if (saved.facefixDetector !== undefined) this.facefixDetector = saved.facefixDetector;
    if (saved.facefixDenoise !== undefined) this.facefixDenoise = saved.facefixDenoise;
    if (saved.facefixSteps !== undefined) this.facefixSteps = saved.facefixSteps;
    if (saved.facefixGuideSize !== undefined) this.facefixGuideSize = saved.facefixGuideSize;
    if (saved.facefixMaxFaces !== undefined) this.facefixMaxFaces = saved.facefixMaxFaces;
    if (saved.facefixAutoPrompt !== undefined) this.facefixAutoPrompt = saved.facefixAutoPrompt;
    if (saved.modeToggles !== undefined) {
      this.modeToggles = normalizeModeToggles(saved.modeToggles);
    } else {
      this.modeToggles = {
        ...createDefaultModeToggles(),
        [savedMode]: this.readModeToggleState(),
      };
    }
    this._mode = savedMode;
    if (savedMode !== "video") this.lastImageMode = savedMode;
    this.applyModeToggleState(this.modeToggles[savedMode] ?? defaultModeToggleState());
    if (saved.outputBitDepth) this.outputBitDepth = saved.outputBitDepth;
    if (saved.outputFormat === "png" || saved.outputFormat === "jxl" || saved.outputFormat === "webp") this.outputFormat = saved.outputFormat;
    this.metadataMode = "both";
    if (saved.invisibleWatermark !== undefined) this.invisibleWatermark = saved.invisibleWatermark;
    if (saved.autoQualityTags !== undefined) this.autoQualityTags = saved.autoQualityTags;
    if (saved.customQualityTagsEnabled !== undefined) this.customQualityTagsEnabled = saved.customQualityTagsEnabled;
    if (saved.customAnimaPositiveQuality !== undefined) this.customAnimaPositiveQuality = saved.customAnimaPositiveQuality;
    if (saved.customAnimaNegativeQuality !== undefined) this.customAnimaNegativeQuality = saved.customAnimaNegativeQuality;
    if (saved.customIllustriousPositiveQuality !== undefined) this.customIllustriousPositiveQuality = saved.customIllustriousPositiveQuality;
    if (saved.customIllustriousNegativeQuality !== undefined) this.customIllustriousNegativeQuality = saved.customIllustriousNegativeQuality;
    if (saved.customPonyPositiveQuality !== undefined) this.customPonyPositiveQuality = saved.customPonyPositiveQuality;
    if (saved.customPonyNegativeQuality !== undefined) this.customPonyNegativeQuality = saved.customPonyNegativeQuality;
    if (saved.customNanosaurPositiveQuality !== undefined) this.customNanosaurPositiveQuality = saved.customNanosaurPositiveQuality;
    if (saved.customNanosaurNegativeQuality !== undefined) this.customNanosaurNegativeQuality = saved.customNanosaurNegativeQuality;
    if (saved.modelFamilyOverrides && typeof saved.modelFamilyOverrides === "object") {
      this.modelFamilyOverrides = Object.fromEntries(
        Object.entries(saved.modelFamilyOverrides as Record<string, unknown>).filter(
          // Any family id: settings load before the architecture registry,
          // so an override to a registered family must not be dropped here.
          ([key, value]) => !!key && typeof value === "string" && !!value && value !== "unknown",
        ),
      ) as Record<string, ModelFamily>;
    }
    if (saved.osNotificationsEnabled !== undefined) this.osNotificationsEnabled = saved.osNotificationsEnabled;
    if (saved.osNotifyOnlyWhenUnfocused !== undefined) this.osNotifyOnlyWhenUnfocused = saved.osNotifyOnlyWhenUnfocused;
    if (saved.finishSound !== undefined) this.finishSound = saved.finishSound;
    if (typeof saved.repeatCount === "number" && Number.isFinite(saved.repeatCount)) {
      this.repeatCount = Math.max(0, Math.min(999, Math.round(saved.repeatCount)));
    }
    if (typeof saved.repeatDelaySec === "number" && Number.isFinite(saved.repeatDelaySec)) {
      this.repeatDelaySec = Math.max(0, Math.min(3600, saved.repeatDelaySec));
    }
    if (saved.repeatStopOnError !== undefined) this.repeatStopOnError = saved.repeatStopOnError;
    if (saved.manualSaveMode !== undefined) this.manualSaveMode = saved.manualSaveMode;
    if (saved.advancedMode !== undefined) this.advancedMode = saved.advancedMode;
    if (saved.resolutionLocked !== undefined) this.resolutionLocked = saved.resolutionLocked;
    if (typeof saved.rememberModelParams === "boolean") {
      this.rememberModelParams = saved.rememberModelParams;
    }
    if (Array.isArray(saved.autoSaveDirs)) this.autoSaveDirs = saved.autoSaveDirs;
    if (saved.regionalPromptStrategy === "conditioning" || saved.regionalPromptStrategy === "inpaint_chain") {
      this.regionalPromptStrategy = saved.regionalPromptStrategy;
    }
    if (Array.isArray(saved.regionalPrompts)) {
      this.regionalPrompts = saved.regionalPrompts
        .filter((item: unknown) => !!item && typeof item === "object")
        .map((item: any) => ({
          id: typeof item.id === "string" && item.id ? item.id : (crypto.randomUUID?.() || `${Date.now()}-${Math.random().toString(36).slice(2)}`),
          shape: item.shape === "circle" || item.shape === "lasso" ? item.shape : "box",
          text: typeof item.text === "string" ? item.text : "",
          strength: typeof item.strength === "number" ? item.strength : 1.0,
          x: typeof item.x === "number" ? item.x : 0,
          y: typeof item.y === "number" ? item.y : 0,
          width: typeof item.width === "number" ? item.width : 0,
          height: typeof item.height === "number" ? item.height : 0,
          points: Array.isArray(item.points)
            ? item.points
                .filter((point: unknown) => !!point && typeof point === "object")
                .map((point: any) => ({
                  x: typeof point.x === "number" ? point.x : 0,
                  y: typeof point.y === "number" ? point.y : 0,
                }))
            : undefined,
        }));
    }
  }

  async saveSettings() {
    if (!this._storeReady) return;
    try {
      const modeToggles = this.modeTogglesWithCurrent();
      this.modeToggles = modeToggles;
      await ipcStore.set(STORE_KEY, {
        mode: this.mode,
        modeToggles,
        promptBuckets: this.promptBucketsWithCurrent(),
        // The active bucket is also written flat, both for older builds reading
        // this store and as the load-time source for the live fields.
        positivePrompt: this.positivePrompt,
        negativePrompt: this.negativePrompt,
        extraPositiveBoxes: this.extraPositiveBoxes,
        extraNegativeBoxes: this.extraNegativeBoxes,
        checkpoint: this.checkpoint,
        modelPresetAppliedKey: this.modelPresetAppliedKey,
        vae: this.vae,
        loras: this.loras,
        samplerName: this.samplerName,
        scheduler: this.scheduler,
        steps: this.steps,
        cfg: this.cfg,
        seed: this.seed,
        width: this.width,
        height: this.height,
        batchSize: this.batchSize,
        denoise: this.denoise,
        outpaintTop: this.outpaintTop,
        outpaintBottom: this.outpaintBottom,
        outpaintLeft: this.outpaintLeft,
        outpaintRight: this.outpaintRight,
        outpaintFeather: this.outpaintFeather,
        differentialDiffusion: this.differentialDiffusion,
        upscaleEnabled: this.upscaleEnabled,
        upscaleMethod: this.upscaleMethod,
        upscaleModel: this.upscaleModel,
        upscaleScale: this.upscaleScale,
        upscaleCreativity: this.upscaleCreativity,
        upscaleTargetScaleEnabled: this.upscaleTargetScaleEnabled,
        upscaleTargetScale: this.upscaleTargetScale,
        upscaleDenoise: this.upscaleDenoise,
        upscaleSteps: this.upscaleSteps,
        upscaleTileSize: this.upscaleTileSize,
        upscaleTiling: this.upscaleTiling,
        upscaleFastRefine: this.upscaleFastRefine,
        upscaleSoftGuidance: this.upscaleSoftGuidance,
        upscaleSoftGuidanceMultiplier: this.upscaleSoftGuidanceMultiplier,
        refineOnly: this.refineOnly,
        savePreUpscaleImage: this.savePreUpscaleImage,
        smartGuidance: this.smartGuidance,
        moodyMossHd: this.moodyMossHd,
        transparentBackground: this.transparentBackground,
        selfCorrection: this.selfCorrection,
        moodyMoss: $state.snapshot(this.moodyMoss),
        vpredRescaleCfg: this.vpredRescaleCfg,
        vpredRescaleCfgMultiplier: this.vpredRescaleCfgMultiplier,
        nagEnabled: this.nagEnabled,
        nagScale: this.nagScale,
        apgEnabled: this.apgEnabled,
        apgEta: this.apgEta,
        apgNormThreshold: this.apgNormThreshold,
        apgMomentum: this.apgMomentum,
        sparseAttention: this.sparseAttention,
        sparseAttentionKeepPercent: this.sparseAttentionKeepPercent,
        sparseAttentionTau: this.sparseAttentionTau,
        sparseAttentionRefOnly: this.sparseAttentionRefOnly,
        easycacheEnabled: this.easycacheEnabled,
        easycacheThreshold: this.easycacheThreshold,
        easycacheStart: this.easycacheStart,
        easycacheEnd: this.easycacheEnd,
        torchCompileEnabled: this.torchCompileEnabled,
        torchCompileBackend: this.torchCompileBackend,
        seamlessTiling: this.seamlessTiling,
        fluxGuidance: this.fluxGuidance,
        krea2UncensoredEncoder: this.krea2UncensoredEncoder,
        useSplitModel: this.useSplitModel,
        diffusionModel: this.diffusionModel,
        modelSourceCategory: this.modelSourceCategory,
        clipModel: this.clipModel,
        clipType: this.clipType,
        stylePreset: this.stylePreset,
        stylePresetsEnabled: this.stylePresetsEnabled,
        controlnetEnabled: this.controlnetEnabled,
        controlnetMode: this.controlnetMode,
        controlnetPreset: this.controlnetPreset,
        controlnetModel: this.controlnetModel,
        controlnetPreprocessor: this.controlnetPreprocessor,
        controlnetStrength: this.controlnetStrength,
        controlnetStartPercent: this.controlnetStartPercent,
        controlnetEndPercent: this.controlnetEndPercent,
        controlnetSlots: serializeControlNetSlots(this.controlnetSlots),
        styleTransferEnabled: this.styleTransferEnabled,
        styleReferenceImage: this.styleReferenceImage,
        editReferenceImages: this.editReferenceImages,
        editReferenceStrength: this.editReferenceStrength,
        editSplitScreen: this.editSplitScreen,
        krea2EditMethod: this.krea2EditMethod,
        krea2EditRefBoost: this.krea2EditRefBoost,
        krea2EditBeside: this.krea2EditBeside,
        ideogramSnapback: this.ideogramSnapback,
        cameraAngleEnabled: this.cameraAngleEnabled,
        cameraAzimuth: this.cameraAzimuth,
        cameraElevation: this.cameraElevation,
        cameraDistance: this.cameraDistance,
        animaCameraEnabled: this.animaCameraEnabled,
        animaCamera: this.animaCamera,
        styleTransferLowScaleEnd: this.styleTransferLowScaleEnd,
        styleTransferHighScaleStart: this.styleTransferHighScaleStart,
        styleTransferBeta: this.styleTransferBeta,
        styleTransferAdainStrength: this.styleTransferAdainStrength,
        styleTransferRfMode: this.styleTransferRfMode,
        styleTransferGamma: this.styleTransferGamma,
        styleTransferGammaCurve: this.styleTransferGammaCurve,
        styleTransferNormStrength: this.styleTransferNormStrength,
        styleTransferPmiAlpha: this.styleTransferPmiAlpha,
        styleTransferMegapixels: this.styleTransferMegapixels,
        styleTransferBlocks: this.styleTransferBlocks,
        animaTeacacheEnabled: this.animaTeacacheEnabled,
        styleRefEnabled: this.styleRefEnabled,
        styleRefImage: this.styleRefImage,
        styleRefStrength: this.styleRefStrength,
        styleRefWeightType: this.styleRefWeightType,
        styleRefStart: this.styleRefStart,
        styleRefEnd: this.styleRefEnd,
        styleRefReduxModel: this.styleRefReduxModel,
        styleRefClipVision: this.styleRefClipVision,
        guideImageEnabled: this.guideImageEnabled,
        guideImage: this.guideImage,
        guideStrength: this.guideStrength,
        guideEndPercent: this.guideEndPercent,
        styleRefImage2: this.styleRefImage2,
        animaRefMethod: this.animaRefMethod,
        animaArtStyleMatch: this.animaArtStyleMatch,
        animaArtStyleRestyle: this.animaArtStyleRestyle,
        animaArtStyleMegapixels: this.animaArtStyleMegapixels,
        snaprefAdapter: this.snaprefAdapter,
        snaprefMode: this.snaprefMode,
        snaprefFidelity: this.snaprefFidelity,
        snaprefTwoCharacters: this.snaprefTwoCharacters,
        snaprefReferences: this.snaprefReferences,
        roleRefKvAdapter: this.roleRefKvAdapter,
        roleRefKvStrength: this.roleRefKvStrength,
        animaRefGuidance: this.animaRefGuidance,
        animaRefCorrection: this.animaRefCorrection,
        facefixEnabled: this.facefixEnabled,
        facefixDetector: this.facefixDetector,
        facefixDenoise: this.facefixDenoise,
        facefixSteps: this.facefixSteps,
        facefixGuideSize: this.facefixGuideSize,
        facefixMaxFaces: this.facefixMaxFaces,
        facefixAutoPrompt: this.facefixAutoPrompt,
        outputBitDepth: this.outputBitDepth,
        outputFormat: this.outputFormat,
        metadataMode: this.metadataMode,
        invisibleWatermark: this.invisibleWatermark,
        autoQualityTags: this.autoQualityTags,
        customQualityTagsEnabled: this.customQualityTagsEnabled,
        customAnimaPositiveQuality: this.customAnimaPositiveQuality,
        customAnimaNegativeQuality: this.customAnimaNegativeQuality,
        customIllustriousPositiveQuality: this.customIllustriousPositiveQuality,
        customIllustriousNegativeQuality: this.customIllustriousNegativeQuality,
        customPonyPositiveQuality: this.customPonyPositiveQuality,
        customPonyNegativeQuality: this.customPonyNegativeQuality,
        customNanosaurPositiveQuality: this.customNanosaurPositiveQuality,
        customNanosaurNegativeQuality: this.customNanosaurNegativeQuality,
        modelFamilyOverrides: this.modelFamilyOverrides,
        osNotificationsEnabled: this.osNotificationsEnabled,
        osNotifyOnlyWhenUnfocused: this.osNotifyOnlyWhenUnfocused,
        finishSound: this.finishSound,
        repeatCount: this.repeatCount,
        repeatDelaySec: this.repeatDelaySec,
        repeatStopOnError: this.repeatStopOnError,
        manualSaveMode: this.manualSaveMode,
        advancedMode: this.advancedMode,
        resolutionLocked: this.resolutionLocked,
        rememberModelParams: this.rememberModelParams,
        autoSaveDirs: this.autoSaveDirs,
        regionalPrompts: this.regionalPrompts,
        regionalPromptStrategy: this.regionalPromptStrategy,
        videoVariant: this.videoVariant,
        videoDurationSeconds: this.videoDurationSeconds,
        videoMegapixels: this.videoMegapixels,
        videoAspectRatio: this.videoAspectRatio,
        videoFirstFrame: this.videoFirstFrame,
        videoLastFrame: this.videoLastFrame,
        videoFirstFrameAspect: this.videoFirstFrameAspect,
        videoLastFrameAspect: this.videoLastFrameAspect,
        videoFirstFrameAsLast: this.videoFirstFrameAsLast,
        videoRefImages: this.videoRefImages,
        videoRefVideos: this.videoRefVideos,
        videoRefVideoAudio: this.videoRefVideoAudio,
        videoRifeEnabled: this.videoRifeEnabled,
        videoRifeMultiplier: this.videoRifeMultiplier,
        videoRifeScaleFactor: this.videoRifeScaleFactor,
        videoRifeFastMode: this.videoRifeFastMode,
        videoRifeEnsemble: this.videoRifeEnsemble,
        videoInterpEngine: this.videoInterpEngine,
        videoAcceleration: this.videoAcceleration,
      videoTurboPreset: this.effectiveVideoTurboPreset.id,
      videoVdnPrecision: this.videoVdnPrecision,
      videoSaveDraft: this.videoSaveDraft,
      videoTurboEnabled: this.videoTurboEnabled,
        videoTurboSteps: this.videoTurboSteps,
        videoTeacacheEnabled: this.videoTeacacheEnabled,
        videoLivePreview: this.videoLivePreview,
        videoModelTier: this.videoModelTier,
        videoTurboLora: this.videoTurboLora,
        videoLoras: this.videoLoras,
        videoSampler: this.videoSampler,
        videoScheduler: this.videoScheduler,
        videoDiffusionModel: this.videoDiffusionModel,
        videoClipModel: this.videoClipModel,
        videoVaeModel: this.videoVaeModel,
        videoAudioVaeModel: this.videoAudioVaeModel,
        videoEngine: this.videoEngine,
        videoLowNoiseModel: this.videoLowNoiseModel,
        videoLowNoiseLoras: this.videoLowNoiseLoras,
        videoLatentUpscaler: this.videoLatentUpscaler,
        videoTwoStageUpscale: this.videoTwoStageUpscale,
        videoWanDualExpert: this.videoWanDualExpert,
        videoWanMode: this.videoWanMode,
        videoContextWindows: this.videoContextWindows,
        videoContextLength: this.videoContextLength,
        videoContextOverlap: this.videoContextOverlap,
        videoAudioEncoder: this.videoAudioEncoder,
        videoAudioInput: this.videoAudioInput,
        videoUseComfyCloud: this.videoUseComfyCloud,
        videoComfyModel: this.videoComfyModel,
        videoComfyResolution: this.videoComfyResolution,
        videoComfyAudio: this.videoComfyAudio,
        comfyPartnerQuality: this.comfyPartnerQuality,
        comfyPartnerResolution: this.comfyPartnerResolution,
        comfyPartnerAspectRatio: this.comfyPartnerAspectRatio,
        novelaiSettings: this.novelaiSettings,
        showNovelaiUsage: this.showNovelaiUsage,
        naiEnhanceLanguage: this.naiEnhanceLanguage,
        naiEnhanceKeepArtists: this.naiEnhanceKeepArtists,
        naiEnhanceScaleChoice: this.naiEnhanceScaleChoice,
        naiEnhanceMagnitude: this.naiEnhanceMagnitude,
      });
      triggerSync();
    } catch (e) {
      console.error("Failed to save settings:", e);
    }
  }

  /** Collect generation settings for server-side sync. */
  collectPrefs(): Record<string, unknown> {
    const modeToggles = this.modeTogglesWithCurrent();
    return {
      mode: this.mode,
      modeToggles,
      promptBuckets: this.promptBucketsWithCurrent(),
      positivePrompt: this.positivePrompt,
      negativePrompt: this.negativePrompt,
      extraPositiveBoxes: this.extraPositiveBoxes,
      extraNegativeBoxes: this.extraNegativeBoxes,
      checkpoint: this.checkpoint,
      modelPresetAppliedKey: this.modelPresetAppliedKey,
      vae: this.vae,
      loras: this.loras,
      samplerName: this.samplerName,
      scheduler: this.scheduler,
      steps: this.steps,
      cfg: this.cfg,
      seed: this.seed,
      width: this.width,
      height: this.height,
      batchSize: this.batchSize,
      denoise: this.denoise,
      outpaintTop: this.outpaintTop,
      outpaintBottom: this.outpaintBottom,
      outpaintLeft: this.outpaintLeft,
      outpaintRight: this.outpaintRight,
      outpaintFeather: this.outpaintFeather,
      refineOnly: this.refineOnly,
      differentialDiffusion: this.differentialDiffusion,
      upscaleEnabled: this.upscaleEnabled,
      upscaleMethod: this.upscaleMethod,
      upscaleModel: this.upscaleModel,
      upscaleScale: this.upscaleScale,
      upscaleCreativity: this.upscaleCreativity,
      upscaleTargetScaleEnabled: this.upscaleTargetScaleEnabled,
      upscaleTargetScale: this.upscaleTargetScale,
      upscaleDenoise: this.upscaleDenoise,
      upscaleSteps: this.upscaleSteps,
      upscaleTileSize: this.upscaleTileSize,
      upscaleTiling: this.upscaleTiling,
      upscaleFastRefine: this.upscaleFastRefine,
      upscaleSoftGuidance: this.upscaleSoftGuidance,
      upscaleSoftGuidanceMultiplier: this.upscaleSoftGuidanceMultiplier,
      savePreUpscaleImage: this.savePreUpscaleImage,
      smartGuidance: this.smartGuidance,
      moodyMossHd: this.moodyMossHd,
      transparentBackground: this.transparentBackground,
      selfCorrection: this.selfCorrection,
      moodyMoss: $state.snapshot(this.moodyMoss),
      vpredRescaleCfg: this.vpredRescaleCfg,
      vpredRescaleCfgMultiplier: this.vpredRescaleCfgMultiplier,
      nagEnabled: this.nagEnabled,
      nagScale: this.nagScale,
      apgEnabled: this.apgEnabled,
      apgEta: this.apgEta,
      apgNormThreshold: this.apgNormThreshold,
      apgMomentum: this.apgMomentum,
      sparseAttention: this.sparseAttention,
      sparseAttentionKeepPercent: this.sparseAttentionKeepPercent,
      sparseAttentionTau: this.sparseAttentionTau,
      sparseAttentionRefOnly: this.sparseAttentionRefOnly,
      easycacheEnabled: this.easycacheEnabled,
      easycacheThreshold: this.easycacheThreshold,
      easycacheStart: this.easycacheStart,
      easycacheEnd: this.easycacheEnd,
      torchCompileEnabled: this.torchCompileEnabled,
      torchCompileBackend: this.torchCompileBackend,
      seamlessTiling: this.seamlessTiling,
      fluxGuidance: this.fluxGuidance,
      krea2UncensoredEncoder: this.krea2UncensoredEncoder,
      useSplitModel: this.useSplitModel,
      diffusionModel: this.diffusionModel,
      modelSourceCategory: this.modelSourceCategory,
      clipModel: this.clipModel,
      clipType: this.clipType,
      stylePreset: this.stylePreset,
      stylePresetsEnabled: this.stylePresetsEnabled,
      controlnetEnabled: this.controlnetEnabled,
      controlnetMode: this.controlnetMode,
      controlnetPreset: this.controlnetPreset,
      controlnetModel: this.controlnetModel,
      controlnetPreprocessor: this.controlnetPreprocessor,
      controlnetStrength: this.controlnetStrength,
      controlnetStartPercent: this.controlnetStartPercent,
      controlnetEndPercent: this.controlnetEndPercent,
      controlnetSlots: serializeControlNetSlots(this.controlnetSlots),
      styleTransferEnabled: this.styleTransferEnabled,
      styleReferenceImage: this.styleReferenceImage,
      editReferenceImages: this.editReferenceImages,
      editReferenceStrength: this.editReferenceStrength,
      editSplitScreen: this.editSplitScreen,
      krea2EditMethod: this.krea2EditMethod,
      krea2EditRefBoost: this.krea2EditRefBoost,
      krea2EditBeside: this.krea2EditBeside,
      ideogramSnapback: this.ideogramSnapback,
      cameraAngleEnabled: this.cameraAngleEnabled,
      cameraAzimuth: this.cameraAzimuth,
      cameraElevation: this.cameraElevation,
      cameraDistance: this.cameraDistance,
      animaCameraEnabled: this.animaCameraEnabled,
      animaCamera: this.animaCamera,
      styleTransferLowScaleEnd: this.styleTransferLowScaleEnd,
      styleTransferHighScaleStart: this.styleTransferHighScaleStart,
      styleTransferBeta: this.styleTransferBeta,
      styleTransferAdainStrength: this.styleTransferAdainStrength,
      styleTransferRfMode: this.styleTransferRfMode,
      styleTransferGamma: this.styleTransferGamma,
      styleTransferGammaCurve: this.styleTransferGammaCurve,
      styleTransferNormStrength: this.styleTransferNormStrength,
      styleTransferPmiAlpha: this.styleTransferPmiAlpha,
      styleTransferMegapixels: this.styleTransferMegapixels,
      styleTransferBlocks: this.styleTransferBlocks,
      animaTeacacheEnabled: this.animaTeacacheEnabled,
      styleRefEnabled: this.styleRefEnabled,
      styleRefImage: this.styleRefImage,
      styleRefStrength: this.styleRefStrength,
      styleRefWeightType: this.styleRefWeightType,
      styleRefStart: this.styleRefStart,
      styleRefEnd: this.styleRefEnd,
      styleRefReduxModel: this.styleRefReduxModel,
      styleRefClipVision: this.styleRefClipVision,
      guideImageEnabled: this.guideImageEnabled,
      guideImage: this.guideImage,
      guideStrength: this.guideStrength,
      guideEndPercent: this.guideEndPercent,
      styleRefImage2: this.styleRefImage2,
      animaRefMethod: this.animaRefMethod,
      animaArtStyleMatch: this.animaArtStyleMatch,
      animaArtStyleRestyle: this.animaArtStyleRestyle,
      animaArtStyleMegapixels: this.animaArtStyleMegapixels,
      snaprefAdapter: this.snaprefAdapter,
      snaprefMode: this.snaprefMode,
      snaprefFidelity: this.snaprefFidelity,
      snaprefTwoCharacters: this.snaprefTwoCharacters,
      snaprefReferences: this.snaprefReferences,
      roleRefKvAdapter: this.roleRefKvAdapter,
      roleRefKvStrength: this.roleRefKvStrength,
      animaRefGuidance: this.animaRefGuidance,
      animaRefCorrection: this.animaRefCorrection,
      facefixEnabled: this.facefixEnabled,
      facefixDetector: this.facefixDetector,
      facefixDenoise: this.facefixDenoise,
      facefixSteps: this.facefixSteps,
      facefixGuideSize: this.facefixGuideSize,
      facefixMaxFaces: this.facefixMaxFaces,
      facefixAutoPrompt: this.facefixAutoPrompt,
      outputBitDepth: this.outputBitDepth,
      outputFormat: this.outputFormat,
      metadataMode: this.metadataMode,
      invisibleWatermark: this.invisibleWatermark,
      autoQualityTags: this.autoQualityTags,
      customQualityTagsEnabled: this.customQualityTagsEnabled,
      customAnimaPositiveQuality: this.customAnimaPositiveQuality,
      customAnimaNegativeQuality: this.customAnimaNegativeQuality,
      customIllustriousPositiveQuality: this.customIllustriousPositiveQuality,
      customIllustriousNegativeQuality: this.customIllustriousNegativeQuality,
      customPonyPositiveQuality: this.customPonyPositiveQuality,
      customPonyNegativeQuality: this.customPonyNegativeQuality,
      customNanosaurPositiveQuality: this.customNanosaurPositiveQuality,
      customNanosaurNegativeQuality: this.customNanosaurNegativeQuality,
      osNotificationsEnabled: this.osNotificationsEnabled,
      osNotifyOnlyWhenUnfocused: this.osNotifyOnlyWhenUnfocused,
      finishSound: this.finishSound,
      repeatCount: this.repeatCount,
      repeatDelaySec: this.repeatDelaySec,
      repeatStopOnError: this.repeatStopOnError,
      manualSaveMode: this.manualSaveMode,
      advancedMode: this.advancedMode,
      resolutionLocked: this.resolutionLocked,
      rememberModelParams: this.rememberModelParams,
      autoSaveDirs: this.autoSaveDirs,
      regionalPrompts: this.regionalPrompts,
      regionalPromptStrategy: this.regionalPromptStrategy,
      modelFamilyOverrides: this.modelFamilyOverrides,
      videoVariant: this.videoVariant,
      videoDurationSeconds: this.videoDurationSeconds,
      videoMegapixels: this.videoMegapixels,
      videoAspectRatio: this.videoAspectRatio,
      videoFirstFrame: this.videoFirstFrame,
      videoLastFrame: this.videoLastFrame,
      videoFirstFrameAspect: this.videoFirstFrameAspect,
      videoLastFrameAspect: this.videoLastFrameAspect,
      videoFirstFrameAsLast: this.videoFirstFrameAsLast,
      videoRefImages: this.videoRefImages,
      videoRefVideos: this.videoRefVideos,
      videoRefVideoAudio: this.videoRefVideoAudio,
      videoRifeEnabled: this.videoRifeEnabled,
      videoRifeMultiplier: this.videoRifeMultiplier,
      videoRifeScaleFactor: this.videoRifeScaleFactor,
      videoRifeFastMode: this.videoRifeFastMode,
      videoRifeEnsemble: this.videoRifeEnsemble,
      videoInterpEngine: this.videoInterpEngine,
      videoAcceleration: this.videoAcceleration,
      videoTurboPreset: this.effectiveVideoTurboPreset.id,
      videoVdnPrecision: this.videoVdnPrecision,
      videoSaveDraft: this.videoSaveDraft,
      videoTurboEnabled: this.videoTurboEnabled,
      videoTurboSteps: this.videoTurboSteps,
      videoTeacacheEnabled: this.videoTeacacheEnabled,
      videoLivePreview: this.videoLivePreview,
      videoModelTier: this.videoModelTier,
      videoTurboLora: this.videoTurboLora,
      videoLoras: this.videoLoras,
      videoSampler: this.videoSampler,
      videoScheduler: this.videoScheduler,
      videoDiffusionModel: this.videoDiffusionModel,
      videoClipModel: this.videoClipModel,
      videoVaeModel: this.videoVaeModel,
      videoAudioVaeModel: this.videoAudioVaeModel,
      videoEngine: this.videoEngine,
      videoLowNoiseModel: this.videoLowNoiseModel,
      videoLowNoiseLoras: this.videoLowNoiseLoras,
      videoLatentUpscaler: this.videoLatentUpscaler,
      videoTwoStageUpscale: this.videoTwoStageUpscale,
      videoWanDualExpert: this.videoWanDualExpert,
      videoWanMode: this.videoWanMode,
      videoUseComfyCloud: this.videoUseComfyCloud,
      videoComfyModel: this.videoComfyModel,
      videoComfyResolution: this.videoComfyResolution,
      videoComfyAudio: this.videoComfyAudio,
      comfyPartnerQuality: this.comfyPartnerQuality,
      comfyPartnerResolution: this.comfyPartnerResolution,
      comfyPartnerAspectRatio: this.comfyPartnerAspectRatio,
      novelaiSettings: this.novelaiSettings,
      showNovelaiUsage: this.showNovelaiUsage,
      naiEnhanceLanguage: this.naiEnhanceLanguage,
      naiEnhanceKeepArtists: this.naiEnhanceKeepArtists,
      naiEnhanceScaleChoice: this.naiEnhanceScaleChoice,
      naiEnhanceMagnitude: this.naiEnhanceMagnitude,
    };
  }

  /** Record what an Enhance was just sent with, so the next one opens on it. */
  rememberNaiEnhance(scale: EnhanceScaleChoice, magnitude: number): void {
    this.naiEnhanceScaleChoice = scale;
    this.naiEnhanceMagnitude = clampMagnitude(magnitude);
    this.saveSettings();
  }

  /** Collect prompt history for server-side sync. */
  collectPromptHistory(): unknown[] {
    return this.promptHistory.slice(0, MAX_PROMPT_HISTORY);
  }

  /** Apply generation settings from the server. Writes to ipcStore and re-hydrates. */
  async applyServerPrefs(data: Record<string, any>): Promise<void> {
    try {
      await ipcStore.set(STORE_KEY, data);
      await this.loadSettings();
    } catch (e) {
      console.error("generation: applyServerPrefs failed", e);
    }
  }

  /** Apply prompt history from the server. */
  applyPromptHistory(entries: any[]): void {
    try {
      const valid = entries
        .filter((e) => !!e?.id)
        .slice(0, MAX_PROMPT_HISTORY) as PromptHistoryEntry[];
      localStorage.setItem(userScopedKey(PROMPT_HISTORY_KEY), JSON.stringify(valid));
      this.promptHistory = valid;
    } catch (e) {
      console.error("generation: applyPromptHistory failed", e);
    }
  }

  /**
   * The NovelAI half of the request, or null for an ordinary local generation.
   *
   * `model` and `action` are derived here rather than stored: the model is
   * whatever checkpoint is selected, and the action follows the generation
   * mode. Rust's `normalise_action()` degrades an action back down when the
   * image or mask it needs is missing, so a stale mode cannot burn Anlas on a
   * request NovelAI would reject.
   *
   * Both `local_*` prompts stay null. The top-level prompt goes out in the
   * syntax the user wrote, and Rust translates it each way it is needed:
   * `to_novelai` while building the NovelAI payload, `from_novelai` for the
   * free local pass (`upscale_standalone::build_params`).
   */
  private novelAiParams(characters: NovelAiCharacter[]): NovelAiParams | null {
    if (!this.isNovelAi) return null;
    const action =
      this.mode === "inpainting" || this.mode === "outpainting"
        ? "infill"
        : this.mode === "img2img"
          ? "img2img"
          : "generate";
    return {
      ...this.novelaiSettings,
      director_references: this.novelaiSettings.director_references.map(
        ({
          image,
          description,
          strength,
          fidelity,
          enabled,
          target_character_index,
          sheet_x,
          sheet_y,
          sheet_scale,
        }) => ({
          image,
          description,
          strength,
          fidelity,
          enabled,
          target_character_index:
            typeof target_character_index === "number" && target_character_index >= 0
              ? target_character_index
              : null,
          sheet_x: typeof sheet_x === "number" && Number.isFinite(sheet_x) ? sheet_x : null,
          sheet_y: typeof sheet_y === "number" && Number.isFinite(sheet_y) ? sheet_y : null,
          sheet_scale:
            typeof sheet_scale === "number" && Number.isFinite(sheet_scale) ? sheet_scale : null,
        }),
      ),
      face_detail: {
        ...this.novelaiSettings.face_detail,
        steps: this.novelAiFaceDetailSteps,
      },
      multi_char_pr: { ...this.novelaiSettings.multi_char_pr },
      enhance: { ...this.novelaiSettings.enhance },
      characters: characters.map(({ prompt, negative_prompt, center, enabled }) => ({
        prompt: translatePromptWeightSyntax(prompt, "novelai"),
        negative_prompt: translatePromptWeightSyntax(negative_prompt, "novelai"),
        center,
        enabled,
      })),
      model: this.checkpoint,
      action,
      outpaint_upscale_2x: false,
      local_positive_prompt: null,
      local_negative_prompt: null,
    };
  }

  /**
   * Inline chunk resolution for the NovelAI per-character prompt boxes.
   *
   * They are prompt fields like any other, so `@[Chunk]` has to mean there
   * what it means in the main box. Without this the token travels to NovelAI
   * as literal text and silently becomes part of the character's prompt.
   *
   * Returns the rewritten characters plus the chunk ids consumed, so a chunk
   * spliced in inline is not appended a second time by the active-chunk pass.
   */
  private resolveNovelAiCharacters(fixedChoices?: ReadonlyMap<string, string>): {
    characters: NovelAiCharacter[];
    inlineIds: Set<string>;
  } {
    const inlineIds = new Set<string>();
    const characters = (this.novelaiSettings.characters ?? []).map((character) => {
      const prompt = stripPromptComments(character.prompt);
      const characterNegative = stripPromptComments(character.negative_prompt);
      const promptIds = promptPresets.inlinePresetIds(prompt);
      for (const id of promptIds) inlineIds.add(id);
      for (const id of promptPresets.inlinePresetIds(characterNegative)) {
        inlineIds.add(id);
      }
      // A chunk used in this character's prompt brings its UC to this
      // character's UC, not the image's.
      const negative = promptPresets.resolveInline(characterNegative, { fixedChoices });
      const uc = promptPresets.negativeFor(promptIds);
      return {
        ...character,
        prompt: promptPresets.resolveInline(prompt, { fixedChoices }),
        negative_prompt: uc ? this.mergeIntoPrompt(negative, uc, "after") : negative,
      };
    });
    return { characters, inlineIds };
  }

  /** Step the paused run stopped at, or 0 when nothing is paused. */
  get pausedEndStep(): number {
    const last = this.pausedStages[this.pausedStages.length - 1];
    return last?.params.pause_at_step ?? 0;
  }

  get isPaused(): boolean {
    return this.pausedStages.length > 0;
  }

  /**
   * Whether the next generation pauses or resumes. Style transfer and Anima
   * TeaCache are switched off for such runs (see `toParams`).
   */
  get pauseResumeActive(): boolean {
    return this.resumeAppliesToMode && (this.isPaused || this.effectivePauseAtStep > 0);
  }

  /**
   * Whether the current mode takes part in pause and resume: txt2img always,
   * inpainting only while it is being used to paint a correction into the
   * paused preview.
   */
  get resumeAppliesToMode(): boolean {
    return !this.isNovelAi && !this.isComfyPartner && (
      this._mode === "txt2img" || (this._mode === "inpainting" && this.isPaused && this.pausedEditArmed)
    );
  }

  /**
   * The pause step the next request will actually send: it has to fall after
   * the step a paused run stopped at and before the schedule ends, otherwise
   * it is dropped and the run completes.
   */
  get effectivePauseAtStep(): number {
    // Stable Cascade samples in two separate stages, which can't pause.
    if (this.isCascade) return 0;
    const step = Math.floor(this.pauseAtStep);
    if (!Number.isFinite(step) || step <= this.pausedEndStep || step >= this.steps) return 0;
    return step;
  }

  /**
   * Remember a stage that just finished sampling partway so the next Generate
   * continues it. Called from the completion handler with the params the
   * stage was submitted with (seed already resolved by the backend).
   */
  recordPausedStage(params: GenerationParams, promptId: string, workerId?: number) {
    if (isNovelAiModel(params.checkpoint) || isComfyPartnerImageModel(params.checkpoint) || params.mode !== "txt2img" || !params.pause_at_step) return;
    // Queued runs may finish after another run has changed the panel's history.
    // Reconstruct this request's lineage instead of appending to unrelated stages.
    const { resume_stages: history = [], ...stageParams } = params;
    this.pausedStages = [
      ...history.map((stage): PausedStage => ({
        params: stage.params,
        seed: stage.seed,
        promptId: "",
        workerId: stage.worker_id ?? undefined,
      })),
      { params: stageParams, seed: params.seed, promptId, workerId },
    ];
    // A pause is a one-off: the resume runs to the end unless a new, later
    // pause step is chosen.
    this.pauseAtStep = 0;
  }

  /** Forget the paused run; the next Generate starts a fresh image. */
  discardPausedRun() {
    this.pausedStages = [];
    this.pausedEditArmed = false;
  }

  /**
   * LoRAs sent with a generation: the enabled list, plus Krea 2's
   * refusal-reduction LoRA while uncensored mode is on. Added here rather than
   * to `loras` so it follows the model family instead of lingering in the list
   * after a switch to another architecture.
   */
  private outgoingLoras(): { name: string; strength_model: number; strength_clip: number }[] {
    const loras = this.loras
      .filter((l) => l.enabled && l.name)
      .map(({ name, strength_model, strength_clip }) => ({ name, strength_model, strength_clip }));
    const refusalLora = krea2RefusalLoraToApply(
      this.modelFamily,
      this.krea2UncensoredEncoder,
      models.loras,
      loras.map((l) => l.name),
    );
    const angleLora = multiAngleLoraToApply(
      this.cameraAngleActive,
      models.loras,
      loras.map((l) => l.name),
    );
    return [
      ...loras,
      ...(refusalLora
        ? [
            {
              name: refusalLora,
              strength_model: KREA2_REFUSAL_LORA_STRENGTH,
              strength_clip: KREA2_REFUSAL_LORA_STRENGTH,
            },
          ]
        : []),
      ...(angleLora
        ? [
            {
              name: angleLora,
              strength_model: MULTI_ANGLE_LORA.strength,
              strength_clip: MULTI_ANGLE_LORA.strength,
            },
          ]
        : []),
    ];
  }

  /**
   * Re-check what the selected VAE and text encoder files really are. Run from
   * an App-level effect on every pick; results are cached per file, and a
   * result that lands after the pick changed again is dropped.
   */
  async checkComponentKinds(): Promise<void> {
    const vae = this.vae || null;
    const clip = this.useSplitModel ? this.clipModel || null : null;
    const [vaeKind, clipKind] = await Promise.all([
      vae ? this.cachedModelKind("vae", vae) : null,
      clip ? this.cachedModelKind("text_encoders", clip) : null,
    ]);
    if ((this.vae || null) === vae) {
      this.vaeWrongKind = vaeKind && vaeKind !== "vae" ? vaeKind : null;
    }
    if ((this.useSplitModel ? this.clipModel || null : null) === clip) {
      this.clipWrongKind = clipKind && clipKind !== "text_encoder" ? clipKind : null;
    }
  }

  private async cachedModelKind(category: string, filename: string): Promise<ModelKind | null> {
    const key = `${category}::${filename}`;
    if (this.componentKindCache.has(key)) return this.componentKindCache.get(key) ?? null;
    let kind: ModelKind | null = null;
    try {
      kind = await detectModelKind(category, filename);
    } catch {
      // Unreadable or remote: no evidence of a wrong pick, so stay silent.
    }
    this.componentKindCache.set(key, kind);
    return kind;
  }

  /** What is wrong with a pick of the wrong kind of file, or null when it fits. */
  wrongKindMessage(slot: "model" | "vae" | "clip"): string | null {
    const file =
      slot === "vae"
        ? this.vae
        : slot === "clip"
          ? this.clipModel
          : this.useSplitModel
            ? this.diffusionModel
            : this.checkpoint;
    const kind =
      slot === "vae" ? this.vaeWrongKind : slot === "clip" ? this.clipWrongKind : this.mainModelWrongKind;
    if (!kind || !file) return null;
    const isModel = kind === "checkpoint" || kind === "diffusion_model";
    const key =
      slot === "model"
        ? `generation.model.wrong_kind.model_is_${kind}`
        : `generation.model.wrong_kind.${slot}_is_${isModel ? "model" : kind}`;
    return locale.t(key, { file });
  }

  private assertGenerationInputsReady(isVideo: boolean): void {
    // A text encoder, VAE or model in the wrong picker fails deep in ComfyUI
    // with an error that names neither file; say which pick is wrong instead.
    // NovelAI renders remotely and ignores these pickers entirely.
    if (!isVideo && !this.isNovelAi && !this.isComfyPartner) {
      for (const slot of ["model", "vae", "clip"] as const) {
        const message = this.wrongKindMessage(slot);
        if (message) throw new Error(message);
      }
    }

    if (!isVideo && this.useSplitModel) {
      if (!this.diffusionModel) {
        throw new Error("Split model is selected, but no diffusion model is resolved yet.");
      }
      if (!this.clipModel) {
        throw new Error("Split model text encoder is still loading.");
      }
      if (!this.clipType) {
        throw new Error("Split model text encoder type is still loading.");
      }
      if (!this.vae && !this.splitVaeFromModelFile) {
        if (this.isSd3) {
          // GGUFs and bare SD3 diffusion models carry no VAE, and the SD3 VAE
          // sits in Stability's gated repo, so it cannot be auto-downloaded.
          throw new Error(
            "This SD3 file has no VAE of its own. Pick the SD3 VAE under VAE, or download \"SD3.5 VAE (HF access)\" from the Model Hub.",
          );
        }
        throw new Error("Split model VAE is still loading.");
      }
    }

    // Diffusion-only families (Flux, Anima, Wan, Qwen, Chroma, ...) usually
    // carry no text encoder in a single file. If one was placed in
    // `checkpoints/` and loaded via CheckpointLoaderSimple, ComfyUI returns a
    // None CLIP and fails with "clip input is invalid: None". Surface an
    // actionable error, unless the file's own tensor keys show a baked text
    // encoder and VAE (all-in-one fine-tunes such as ColdMilk Anima).
    if (
      !isVideo &&
      !this.useSplitModel &&
      !this.mainModelIsFullCheckpoint &&
      familyRequiresSeparateClip(this.modelFamily)
    ) {
      throw new Error(
        `"${this.checkpoint}" is a ${this.modelFamily} diffusion model with no built-in text encoder. ` +
          `Move it to ComfyUI's diffusion_models/ folder and select it as a diffusion model, ` +
          `or choose a full checkpoint instead.`,
      );
    }
  }

  private resolveRngSeed(options: GenerationToParamsOptions): {
    inPauseFlow: boolean;
    seedSource: string;
    rngSeed: number;
  } {
    // Whether this request pauses or continues the paused run.
    const inPauseFlow = this.resumeAppliesToMode && !options.outsidePausedRun;
    const seedSource = inPauseFlow && this.isPaused
      ? this.pausedStages[0].seed
      : options.seed ?? this.seed;
    const numericSeed = parseInt(seedSource, 10);
    const rngSeed: number =
      !isNaN(numericSeed) && numericSeed !== -1
        ? numericSeed >>> 0
        : (Math.random() * 0x100000000) >>> 0;
    return { inPauseFlow, seedSource, rngSeed };
  }

  private expandUserWildcards(
    inlinePositiveRaw: string,
    inlineNegativeRaw: string,
    characters: NovelAiCharacter[],
    rngSeed: number,
  ): { inlinePositive: string; inlineNegative: string; characters: NovelAiCharacter[] } {
    // Expand random alternation syntax ({a|b|c}, {2$$a|b|c}, etc.).
    // Seeded from the user seed so the same seed always produces the same roll.
    // When seed is -1 (let backend choose), we pick a fresh random integer so
    // the expansion is still deterministic within this submission; the gallery
    // stores the resolved (expanded) prompt so regenerating always reproduces.
    const hasPositiveRandom = hasRandomSyntax(inlinePositiveRaw);
    const hasNegativeRandom = hasRandomSyntax(inlineNegativeRaw);
    // `__name__` file wildcards: expanded before {a|b} (an option may hold
    // alternation) and once more after it (an alternation may hold a wildcard).
    wildcards.beginBuild();
    const expandAll = (text: string, salt: number, randomize: boolean) => {
      let out = wildcards.expand(text, rngSeed + salt).text;
      if (randomize || hasRandomSyntax(out)) out = expandRandomPrompt(out, rngSeed + salt);
      if (out.includes("__")) {
        out = wildcards.expand(out, rngSeed + salt + 7).text;
        if (hasRandomSyntax(out)) out = expandRandomPrompt(out, rngSeed + salt + 7);
      }
      return out;
    };
    return {
      inlinePositive: expandAll(inlinePositiveRaw, 0, hasPositiveRandom),
      inlineNegative: expandAll(inlineNegativeRaw, 1, hasNegativeRandom),
      characters: characters.map((character, i) => ({
        ...character,
        prompt: character.prompt.includes("__")
          ? wildcards.expand(character.prompt, rngSeed + 101 + i * 2).text
          : character.prompt,
        negative_prompt: character.negative_prompt.includes("__")
          ? wildcards.expand(character.negative_prompt, rngSeed + 102 + i * 2).text
          : character.negative_prompt,
      })),
    };
  }

  /**
   * Resolve only the user's own prompt text (main + extra boxes + NovelAI character
   * boxes + prompt chunks + wildcards + `<segment:...>` extraction), WITHOUT any
   * model/parameter/style/quality/camera injections or model-specific sanitization.
   */
  prepareUserPrompts(options: GenerationToParamsOptions = {}): PreparedUserPrompts {
    const isVideo = this._mode === "video";
    this.assertGenerationInputsReady(isVideo);

    const ownPrompts = options.prompts ?? null;
    const rawPositive = ownPrompts
      ? stripPromptComments(ownPrompts.positive)
      : joinPromptBoxes([this.positivePrompt, ...this.extraPositiveBoxes.map((b) => b.content)].map(stripPromptComments));
    const rawNegative = ownPrompts
      ? stripPromptComments(ownPrompts.negative)
      : joinPromptBoxes([this.negativePrompt, ...this.extraNegativeBoxes.map((b) => b.content)].map(stripPromptComments));
    const rawCharacters: NovelAiCharacter[] =
      this.isNovelAi && !ownPrompts
        ? (this.novelaiSettings.characters ?? []).map((c) => ({
            ...c,
            center: { ...c.center },
            prompt: stripPromptComments(c.prompt),
            negative_prompt: stripPromptComments(c.negative_prompt),
          }))
        : [];

    const inlinePositiveIds = promptPresets.inlinePresetIds(rawPositive);
    const inlineNegativeIds = promptPresets.inlinePresetIds(rawNegative);
    const novelAiCharacters =
      this.isNovelAi && !ownPrompts
        ? this.resolveNovelAiCharacters(options.fixedPresetChoices)
        : { characters: [] as NovelAiCharacter[], inlineIds: new Set<string>() };
    const inlinePresetIds = new Set([
      ...inlinePositiveIds,
      ...inlineNegativeIds,
      ...novelAiCharacters.inlineIds,
    ]);
    const inlinePositiveRaw = promptPresets.resolveInline(rawPositive, {
      fixedChoices: options.fixedPresetChoices,
    });
    const inlineNegativeRaw = promptPresets.resolveInline(rawNegative, {
      fixedChoices: options.fixedPresetChoices,
    });

    const { rngSeed } = this.resolveRngSeed(options);
    const expanded = this.expandUserWildcards(
      inlinePositiveRaw,
      inlineNegativeRaw,
      novelAiCharacters.characters,
      rngSeed,
    );

    const parsedSegmentDetails = parseSegmentDetailPrompt(expanded.inlinePositive);
    let userPositive = parsedSegmentDetails.baseText;
    let userNegative = expanded.inlineNegative;

    const preset = ownPrompts
      ? { prepend: "", append: "" }
      : promptPresets.resolve({
          fixedChoices: options.fixedPresetChoices,
          skipIds: inlinePresetIds,
          advanceFixedOrdered: false,
        });
    if (preset.prepend) {
      userPositive = mergeNovelAiTags(userPositive, preset.prepend, "before");
    }
    if (preset.append) {
      userPositive = mergeNovelAiTags(userPositive, preset.append, "after");
    }

    const chunkUcIds = [
      ...(ownPrompts ? [] : promptPresets.activeIdsFor(inlinePresetIds)),
      ...inlinePositiveIds,
    ];
    const chunkUc = promptPresets.negativeFor(chunkUcIds);
    if (chunkUc) {
      userNegative = mergeNovelAiTags(userNegative, chunkUc, "after");
    }

    return {
      rawPositive,
      rawNegative,
      rawCharacters,
      positive: userPositive,
      negative: userNegative,
      characters: expanded.characters,
      detailSegments: parsedSegmentDetails.segments,
    };
  }

  toParams(options: GenerationToParamsOptions = {}) {
    // Video mode loads its own UNet/CLIP/VAE trio from the `video_*` fields and
    // never touches `checkpoint`, so the image-pipeline model guards below would
    // block generation over state video does not use.
    const isVideo = this._mode === "video";
    this.assertGenerationInputsReady(isVideo);

    const style = this.stylePresetsEnabled
      ? (STYLE_PRESETS.find((preset) => preset.id === this.stylePreset) ?? STYLE_PRESETS[0])
      : STYLE_PRESETS[0];

    // Concatenate the main prompt with any extra boxes (chronological order,
    // like chained ComfyUI string-concatenate nodes), then strip BREAK/<break>
    // and layout newlines. This runs before inline preset resolution so that
    // `@preset:` tokens inside extra boxes still flow through the pipeline.
    // NovelAI reads the prompt line by line (a `Text:` line opens the lettering
    // block), so its layout is preserved instead of folded into commas.
    const sanitizeOptions = {
      keepNewlines: this.isNovelAi,
      keepBreak: !this.isNovelAi && !isVideo && familySupportsBreakChunking(this.modelFamily),
    };
    const ownPrompts = options.prompts ?? null;
    const { inPauseFlow, seedSource, rngSeed } = this.resolveRngSeed(options);
    const styleFragment = options.skipActiveStyles ? "" : styles.buildPromptFragment(this.isNovelAi);

    let positivePrompt: string;
    let negativePrompt: string;
    let novelAiCharacters: { characters: NovelAiCharacter[] };
    let parsedSegmentDetails: { segments: ReturnType<typeof parseSegmentDetailPrompt>["segments"] };

    if (options.preparedPrompts) {
      const prepared = options.preparedPrompts;
      novelAiCharacters = { characters: prepared.characters };
      parsedSegmentDetails = { segments: prepared.detailSegments };
      positivePrompt = this.mergeIntoPrompt(
        sanitizePromptForSend(prepared.positive, sanitizeOptions),
        style.positive,
        "after",
      );
      negativePrompt = this.mergeIntoPrompt(
        sanitizePromptForSend(prepared.negative, sanitizeOptions),
        style.negative,
        "after",
      );
      if (styleFragment) {
        positivePrompt = this.mergeIntoPrompt(positivePrompt, styleFragment, "after");
      }
      if (options.extraPositive) {
        positivePrompt = this.mergeIntoPrompt(positivePrompt, options.extraPositive, "after");
      }
      const ucParts = [
        options.skipActiveStyles ? "" : styles.buildNegativeFragment(),
        options.extraNegative?.trim() ?? "",
      ].filter(Boolean);
      if (ucParts.length > 0) {
        negativePrompt = this.mergeIntoPrompt(negativePrompt, ucParts.join(", "), "after");
      }
    } else {
      // `//` comments come off each box before the boxes are joined, so a
      // comment at the end of one box cannot swallow the next box's text.
      const effectivePositive = sanitizePromptForSend(
        ownPrompts
          ? stripPromptComments(ownPrompts.positive)
          : joinPromptBoxes([this.positivePrompt, ...this.extraPositiveBoxes.map((b) => b.content)].map(stripPromptComments)),
        sanitizeOptions
      );
      const effectiveNegative = sanitizePromptForSend(
        ownPrompts
          ? stripPromptComments(ownPrompts.negative)
          : joinPromptBoxes([this.negativePrompt, ...this.extraNegativeBoxes.map((b) => b.content)].map(stripPromptComments)),
        sanitizeOptions
      );

      // Expand inline `@preset:<slug>` directives in the user-typed prompts
      // first, so wildcard rolls happen before any merging/dedup logic. Each
      // occurrence rolls independently.
      const inlinePositiveIds = promptPresets.inlinePresetIds(effectivePositive);
      const inlineNegativeIds = promptPresets.inlinePresetIds(effectiveNegative);
      const resolvedChars = ownPrompts
        ? { characters: [] as NovelAiCharacter[], inlineIds: new Set<string>() }
        : this.resolveNovelAiCharacters(options.fixedPresetChoices);
      const inlinePresetIds = new Set([
        ...inlinePositiveIds,
        ...inlineNegativeIds,
        ...resolvedChars.inlineIds,
      ]);
      const inlinePositiveRaw = promptPresets.resolveInline(effectivePositive, {
        fixedChoices: options.fixedPresetChoices,
      });
      const inlineNegativeRaw = promptPresets.resolveInline(effectiveNegative, {
        fixedChoices: options.fixedPresetChoices,
      });

      const expanded = this.expandUserWildcards(
        inlinePositiveRaw,
        inlineNegativeRaw,
        resolvedChars.characters,
        rngSeed,
      );
      novelAiCharacters = { characters: expanded.characters };

      // Parse <segment:...> auto-refinement tags from the user-typed prompt before
      // system fragments (style presets, artist styles, preset appends, quality
      // tags) are merged in — a trailing-form segment must not swallow them.
      const parsedSegments = parseSegmentDetailPrompt(expanded.inlinePositive);
      parsedSegmentDetails = { segments: parsedSegments.segments };

      // Every merge below goes through mergeIntoPrompt: in NovelAI mode the
      // comma re-tokenizer would fold `1girl, rain,\nText:\nMumei` into
      // `1girl, rain, Text:, Mumei` the moment any style or chunk is active.
      positivePrompt = this.mergeIntoPrompt(
        parsedSegments.baseText,
        style.positive,
        "after",
      );
      negativePrompt = this.mergeIntoPrompt(expanded.inlineNegative, style.negative, "after");

      // Inject tags contributed by any currently-active Artist Styles. These are
      // not visible in the prompt textbox — they flow straight into the payload
      // so the user sees badges in the UI instead.
      // NovelAI mode strips the `@` a style may have stored: a style built
      // while an Anima checkpoint was selected holds `@artist`, and `@` is
      // the prompt-chunk sigil on NovelAI, not an artist marker.
      if (styleFragment) {
        positivePrompt = this.mergeIntoPrompt(positivePrompt, styleFragment, "after");
      }
      if (options.extraPositive) {
        positivePrompt = this.mergeIntoPrompt(positivePrompt, options.extraPositive, "after");
      }

      // Inject active Prompt Presets (prepend / append / wildcard). Wildcards
      // pick a random choice per generation — mergeComfyTags dedupes them against
      // whatever the user has already typed.
      const preset = ownPrompts
        ? { prepend: "", append: "" }
        : promptPresets.resolve({
            fixedChoices: options.fixedPresetChoices,
            skipIds: inlinePresetIds,
            advanceFixedOrdered: false,
          });
      if (preset.prepend) {
        positivePrompt = this.mergeIntoPrompt(positivePrompt, preset.prepend, "before");
      }
      if (preset.append) {
        positivePrompt = this.mergeIntoPrompt(positivePrompt, preset.append, "after");
      }

      // UC carried by styles and chunks goes to the negative prompt: active
      // styles, the chunks the pass above applied, and chunks used inline in
      // the positive prompt. A chunk used only in the negative box is already
      // negative text there, so its UC is not added again.
      const chunkUcIds = [
        ...(ownPrompts ? [] : promptPresets.activeIdsFor(inlinePresetIds)),
        ...inlinePositiveIds,
      ];
      const ucParts = [
        options.skipActiveStyles ? "" : styles.buildNegativeFragment(),
        promptPresets.negativeFor(chunkUcIds),
        options.extraNegative?.trim() ?? "",
      ].filter(Boolean);
      if (ucParts.length > 0) {
        negativePrompt = this.mergeIntoPrompt(negativePrompt, ucParts.join(", "), "after");
      }
    }

    // The Multiple-Angles LoRA wants its shot phrase first. Prepended as-is
    // rather than through mergeIntoPrompt, which would re-tokenize the edit
    // instruction (usually prose) on commas.
    if (this.cameraAngleActive && !ownPrompts) {
      const phrase = this.cameraAnglePrompt;
      const rest = positivePrompt.trim();
      if (!rest.toLowerCase().includes(phrase.toLowerCase())) {
        positivePrompt = rest ? `${phrase}, ${rest}` : phrase;
      }
    }

    if (this.supportsAnimaCamera && this.animaCameraEnabled && !ownPrompts) {
      positivePrompt = appendAnimaCameraPrompt(positivePrompt, this.animaCameraPrompt);
    }

    // Auto-apply quality tags for supported model families.
    //
    // Skipped in video mode: the family getters read `modelFamily`, which comes
    // from the image checkpoint and stays selected while video is active, so
    // without this guard H3 prose picks up `masterpiece, best quality` and
    // friends from whatever SDXL model happens to be loaded.
    //
    // Skipped in NovelAI mode for the same reason, stated rather than relied
    // on: these tags are tuned for local SDXL derivatives and mean nothing to
    // NovelAI's models, which carry their own quality vocabulary. Every entry
    // into NovelAI mode does clear `modelFamily` to "unknown" today, so the
    // getters below are already false -- but that is a property of four
    // separate call sites, and one of them regressing would silently start
    // billing Anlas for `score_9, score_8_up` in the prompt.
    if (!isVideo && !this.isNovelAi && this.autoQualityTags) {
      // Anima models (positive before, negative after)
      if (this.usesAnimaQualityTags) {
        positivePrompt = mergeComfyTags(positivePrompt, this.animaPositiveQuality, "before");
        negativePrompt = mergeComfyTags(negativePrompt, this.animaNegativeQuality, "after");
      }

      // Illustrious/NoobAI family (positive before, negative after)
      if (this.isIllustrious) {
        positivePrompt = mergeComfyTags(positivePrompt, this.customIllustriousPositiveQuality, "before");
        negativePrompt = mergeComfyTags(negativePrompt, this.customIllustriousNegativeQuality, "after");
      }

      // Pony Diffusion (score-based quality tags)
      if (this.isPony) {
        positivePrompt = mergeComfyTags(positivePrompt, this.customPonyPositiveQuality, "before");
        negativePrompt = mergeComfyTags(negativePrompt, this.customPonyNegativeQuality, "after");
      }

      // Nanosaur (newest/oldest quality tags)
      if (this.isNanosaur) {
        positivePrompt = mergeComfyTags(positivePrompt, this.customNanosaurPositiveQuality, "before");
        negativePrompt = mergeComfyTags(negativePrompt, this.customNanosaurNegativeQuality, "after");
      }
    }

    // Build quality-only prompts for tiled upscale (reduces tile seam artifacts)
    let upscalePositivePrompt: string | null = null;
    let upscaleNegativePrompt: string | null = null;
    const upscaleUsesTiling =
      this.upscaleEnabled &&
      !this.upscaleFastRefine &&
      (this.upscaleTiling || this.useSplitModel);
    if (!isVideo && !this.isNovelAi && upscaleUsesTiling && this.autoQualityTags) {
      if (this.usesAnimaQualityTags) {
        upscalePositivePrompt = this.animaPositiveQuality;
        upscaleNegativePrompt = this.animaNegativeQuality;
      } else if (this.isIllustrious) {
        upscalePositivePrompt = this.customIllustriousPositiveQuality;
        upscaleNegativePrompt = this.customIllustriousNegativeQuality;
      } else if (this.isPony) {
        upscalePositivePrompt = this.customPonyPositiveQuality;
        upscaleNegativePrompt = this.customPonyNegativeQuality;
      } else if (this.isNanosaur) {
        upscalePositivePrompt = this.customNanosaurPositiveQuality;
        upscaleNegativePrompt = this.customNanosaurNegativeQuality;
      }
    } else if (
      !isVideo &&
      this.isNovelAi &&
      !!this.novelaiSettings.local_checkpoint &&
      this.autoQualityTags
    ) {
      const localUsesTiling =
        this.upscaleEnabled &&
        this.effectiveUpscaleMethod !== NOVELAI_ENHANCE_UPSCALE_METHOD &&
        !this.upscaleFastRefine &&
        (this.upscaleTiling || this.novelaiSettings.local_use_split_model);
      if (localUsesTiling) {
        const localArch = (this.novelaiSettings.local_architecture ?? "").toLowerCase();
        if (localArch === "anima") {
          upscalePositivePrompt = this.animaPositiveQuality;
          upscaleNegativePrompt = this.animaNegativeQuality;
        } else if (localArch === "illustrious" || localArch === "noobai") {
          upscalePositivePrompt = this.customIllustriousPositiveQuality;
          upscaleNegativePrompt = this.customIllustriousNegativeQuality;
        } else if (localArch === "pony") {
          upscalePositivePrompt = this.customPonyPositiveQuality;
          upscaleNegativePrompt = this.customPonyNegativeQuality;
        } else if (localArch === "nanosaur") {
          upscalePositivePrompt = this.customNanosaurPositiveQuality;
          upscaleNegativePrompt = this.customNanosaurNegativeQuality;
        }
      }
    }

    const regionalPromptingSupported = this.supportsRegionalPrompting;
    const configuredRegionCount = this.regionalPrompts.filter(
      (r) => r.text.trim() && r.width > 0 && r.height > 0,
    ).length;
    if (configuredRegionCount > 0 && !regionalPromptingSupported) {
      console.warn(
        "[regional] Dropping",
        configuredRegionCount,
        "GUI region(s): unsupported for",
        this.modelFamily,
        "mode",
        this.mode,
        "checkpoint",
        this.checkpoint,
      );
    }
    // Parse syntax-first regional prompting tags before schedule parsing, but only
    // when the current model/mode supports regional prompting. Otherwise keep
    // tags in the main prompt text so user intent is not silently dropped.
    const parsedRegions = regionalPromptingSupported
      ? parseRegionalPrompt(positivePrompt)
      : { baseText: positivePrompt, regions: [] as Array<{ text: string; x: number; y: number; width: number; height: number }> };
    positivePrompt = parsedRegions.baseText;
    const guiRegions = regionalPromptingSupported
      ? this.regionalPrompts
        .map((region) => {
          const x = Math.max(0, Math.min(1, region.x));
          const y = Math.max(0, Math.min(1, region.y));
          const maxWidth = Math.max(0, 1 - x);
          const maxHeight = Math.max(0, 1 - y);
          const width = Math.max(0, Math.min(maxWidth, region.width));
          const height = Math.max(0, Math.min(maxHeight, region.height));
          const text = region.text.trim();
          if (!text || width <= 0 || height <= 0) return null;
          return {
            text,
            x,
            y,
            width,
            height,
            strength: Number.isFinite(region.strength) ? Math.max(0, Math.min(2, region.strength)) : 1.0,
          };
        })
        .filter((region): region is NonNullable<typeof region> => region !== null)
      : [];

    if (this.disablesNegativePrompt) {
      negativePrompt = "";
    }

    // Parse timestep scheduling tags from prompts before NAI weight translation.
    const parsedPositive = parseScheduledPrompt(positivePrompt);
    const parsedNegative = parseScheduledPrompt(negativePrompt);

    // The base prompts are what a NovelAI request sends, so in NovelAI mode
    // they keep the NovelAI weight syntax the user wrote (`1.2::tag::`,
    // `{tag}`) instead of being converted to ComfyUI's and back again in
    // Rust. Segments and detail prompts below are only ever read by ComfyUI.
    const baseSyntax = this.isNovelAi ? "novelai" : "comfyui";
    const translatedPositiveBase = translatePromptWeightSyntax(parsedPositive.baseText, baseSyntax);
    const translatedPositiveSegments = parsedPositive.segments.map((s) => ({
      text: translatePromptWeightSyntax(s.text),
      start: s.start,
      end: s.end,
    }));
    const regionalContext = regionalPromptingSupported
      ? buildRegionalContextPrompt(
          translatedPositiveBase,
          this.loras.filter((l) => l.enabled && l.name),
        )
      : "";

    const mergeRegionText = (localText: string): string =>
      regionalPromptingSupported
        ? mergeRegionalPromptText(regionalContext, localText)
        : localText;

    const includeConditioningRegions =
      regionalPromptingSupported &&
      (options.includeConditioningRegions ??
        this.effectiveRegionalStrategy === "conditioning");

    const builtRegions = includeConditioningRegions
      ? parsedRegions.regions.map((region) => ({
          text: mergeRegionText(region.text),
          x: region.x,
          y: region.y,
          width: region.width,
          height: region.height,
          strength: 1.0,
        })).concat(
          guiRegions.map((region) => ({
            text: mergeRegionText(region.text),
            x: region.x,
            y: region.y,
            width: region.width,
            height: region.height,
            strength: region.strength,
          })),
        )
      : [];

    // Compiled H3 Director timeline, or null when the timeline is off or empty
    // - the backend then builds the plain native H3 graph. Routed through a
    // registration seam so this hub store never imports the feature store
    // (see `utils/timelineProvider.ts`).
    const timeline = isVideo ? compileTimeline(translatedPositiveBase) : null;

    const params: GenerationParams = {
      mode: this.mode,
      positive_prompt: translatedPositiveBase,
      negative_prompt: translatePromptWeightSyntax(parsedNegative.baseText, baseSyntax),
      positive_segments: translatedPositiveSegments,
      negative_segments: parsedNegative.segments.map((s) => ({
        text: translatePromptWeightSyntax(s.text),
        start: s.start,
        end: s.end,
      })),
      detail_segments: parsedSegmentDetails.segments.map((s) => ({
        target: s.target,
        prompt: translatePromptWeightSyntax(s.prompt),
        creativity: s.creativity,
        threshold: s.threshold,
      })),
      positive_regions: builtRegions,
      checkpoint: this.checkpoint,
      vae: this.vae || null,
      loras: this.outgoingLoras(),
      sampler_name: this.samplerName,
      scheduler: this.scheduler,
      steps: this.steps,
      cfg: this.cfg,
      seed: seedSource,
      width: this.width,
      height: this.height,
      batch_size: this.batchSize,
      denoise: this.denoise,
      differential_diffusion: this.differentialDiffusion,
      input_image: this.inputImage,
      mask_image: this.maskImage,
      grow_mask_by: this.growMaskBy,
      outpaint_top: this.outpaintTop,
      outpaint_bottom: this.outpaintBottom,
      outpaint_left: this.outpaintLeft,
      outpaint_right: this.outpaintRight,
      outpaint_feather: this.outpaintFeather,
      upscale_enabled: this.upscaleEnabled,
      upscale_method: this.effectiveUpscaleMethod,
      upscale_model: this.upscaleModel,
      upscale_scale: this.upscaleScale,
      upscale_model_downscale_ratio: this.upscaleModelDownscaleRatio,
      upscale_creativity: this.upscaleCreativity,
      upscale_denoise: this.upscaleDenoise,
      upscale_steps: this.upscaleSteps,
      upscale_tile_size: this.upscaleTileSize,
      upscale_tiling: this.upscaleTiling,
      upscale_fast_refine: this.upscaleFastRefine,
      upscale_soft_guidance: this.upscaleSoftGuidance,
      upscale_soft_guidance_multiplier: this.upscaleSoftGuidanceMultiplier,
      refine_only:
        this.mode === "img2img" &&
        this.upscaleEnabled &&
        this.effectiveUpscaleMethod !== NOVELAI_ENHANCE_UPSCALE_METHOD &&
        this.refineOnly,
      save_pre_upscale_image: this.savePreUpscaleImage,
      smart_guidance: this.smartGuidance,
      moody_moss_hd: this.moodyMossHdActive,
      transparent_background: this.transparentBackgroundActive,
      self_correction: this.selfCorrectionActive,
      moody_moss: this.isMoodyMossMix ? moodyMossFinishPayload(this.moodyMoss) : undefined,
      vpred_rescale_cfg: this.vpredRescaleCfg,
      vpred_rescale_cfg_multiplier: this.vpredRescaleCfgMultiplier,
      nag_enabled: this.nagEnabled,
      nag_scale: this.nagScale,
      apg_enabled: this.apgEnabled,
      apg_eta: this.apgEta,
      apg_norm_threshold: this.apgNormThreshold,
      apg_momentum: this.apgMomentum,
      sparse_attention: this.sparseAttention,
      sparse_attention_keep_percent: this.sparseAttentionKeepPercent,
      sparse_attention_tau: this.sparseAttentionTau,
      sparse_attention_ref_only: this.sparseAttentionRefOnly,
      easycache_enabled: this.easycacheEnabled,
      easycache_threshold: this.easycacheThreshold,
      easycache_start: this.easycacheStart,
      easycache_end: this.easycacheEnd,
      torch_compile_enabled: this.torchCompileEnabled,
      torch_compile_backend: this.torchCompileBackend,
      seamless_tiling: this.seamlessTiling,
      flux_guidance: this.fluxGuidance,
      upscale_positive_prompt: upscalePositivePrompt,
      upscale_negative_prompt: upscaleNegativePrompt,
      use_split_model: this.useSplitModel,
      diffusion_model: this.diffusionModel,
      clip_model: this.clipModel,
      clip_type: this.clipType,
      model_source_category: this.modelSourceCategory,
      controlnet: this.activeControlNetPayloads()[0] ?? null,
      controlnets: this.activeControlNetPayloads(),
      facefix_enabled: this.facefixEnabled,
      facefix_detector: this.facefixDetector,
      facefix_denoise: this.facefixDenoise,
      facefix_steps: this.facefixSteps,
      facefix_guide_size: this.facefixGuideSize,
      facefix_max_faces: this.facefixMaxFaces,
      facefix_auto_prompt: this.facefixAutoPrompt,
      model_architecture: this.modelFamily,
      is_sdxl_like: this.isSdxlLike,
      is_vpred_model: signalsIndicateVPred(this.modelFamilySignals()),
      output_bit_depth: this.outputBitDepth,
      output_format: this.outputFormat,
      style_transfer_enabled: this.styleTransferEnabled,
      style_reference_image: this.styleReferenceImage,
      style_transfer_low_scale_end: this.styleTransferLowScaleEnd,
      style_transfer_high_scale_start: this.styleTransferHighScaleStart,
      style_transfer_beta: this.styleTransferBeta,
      style_transfer_adain_strength: this.styleTransferAdainStrength,
      style_transfer_rf_mode: this.styleTransferRfMode,
      style_transfer_gamma: this.styleTransferGamma,
      style_transfer_gamma_curve: this.styleTransferGammaCurve,
      style_transfer_norm_strength: this.styleTransferNormStrength,
      style_transfer_pmi_alpha: this.styleTransferPmiAlpha,
      style_transfer_megapixels: this.styleTransferMegapixels,
      style_transfer_blocks: this.styleTransferBlocks,
      style_ref_enabled: this.styleRefEnabled,
      style_ref_image: this.styleRefImage,
      style_ref_strength: this.styleRefStrength,
      style_ref_weight_type: this.styleRefWeightType,
      style_ref_start: this.styleRefStart,
      style_ref_end: this.styleRefEnd,
      style_ref_redux_model: this.styleRefReduxModel,
      style_ref_clip_vision: this.styleRefClipVision,
      guide_image_enabled: this.guideImageEnabled && this._mode === "txt2img" && !!this.guideImage,
      guide_image: this.guideImage,
      guide_strength: this.guideStrength,
      guide_end_percent: this.guideEndPercent,
      style_ref_image_2: this.styleRefImage2,
      anima_ref_method: this.animaRefMethod,
      anima_art_style_match: this.animaArtStyleMatch,
      anima_art_style_restyle: this.animaArtStyleRestyle,
      anima_art_style_megapixels: this.animaArtStyleMegapixels,
      snapref_adapter: this.snaprefAdapter,
      snapref_mode: this.snaprefMode,
      snapref_fidelity: this.snaprefFidelity,
      snapref_two_characters: this.snaprefTwoCharacters,
      snapref_references: this.snaprefReferences,
      role_ref_kv_adapter: this.roleRefKvAdapter,
      role_ref_kv_strength: this.roleRefKvStrength,
      anima_ref_guidance: this.animaRefGuidance,
      anima_ref_correction: this.animaRefCorrection,
      anima_teacache_enabled: this.animaTeacacheEnabled,
      // Only the slots the current family shows: a FLUX 3 session's extra
      // references must not ride along once a 1- or 3-slot model is picked.
      edit_reference_images: this.editReferenceImages
        .slice(0, this.editReferenceSlotCount)
        .filter((v): v is string => !!v),
      // Only the current family's slots, so another family's files never ride along.
      architecture_files: {
        ...Object.fromEntries(
          (findFamily(this.modelFamily)?.arch.model_slots ?? [])
            .map((slot) => [slot.key, this.architectureFiles[slot.key] ?? ""] as const)
            .filter(([, file]) => !!file),
        ),
        // Wan 2.2 A14B pairs the high-noise model with its own low-noise file.
        ...(this.wanLowNoisePartner ? { [WAN_LOW_NOISE_SLOT]: this.wanLowNoisePartner } : {}),
      },
      edit_reference_strength: this.editReferenceStrength,
      edit_split_screen: this.editSplitScreen,
      ideogram_snapback: this.ideogramSnapback,
      ...(this._mode === "image_edit" && this.isKrea2
        ? {
            krea2_edit_method: this.krea2EditMethod,
            krea2_edit_lora: installedKrea2EditLora(models.loras, this.krea2EditMethod) ?? "",
            krea2_edit_ref_boost: this.krea2EditRefBoost ?? undefined,
            krea2_edit_beside: this.krea2EditBeside,
          }
        : {}),
      video_variant: this.videoVariant,
      video_duration_seconds: this.videoDurationSeconds,
      video_megapixels: this.videoMegapixels,
      // "auto" is UI-only: resolve it to the uploaded frame's own W:H so the
      // backend always receives a numeric ratio it can parse.
      video_aspect_ratio: this.resolvedVideoAspectRatio,
      // fl2va's frame slots are optional (no frames = text-to-video), so a
      // stale ref2va-only state must not leak first/last frames and vice versa.
      video_first_frame:
        this.videoEngine === "minimax_h3" && this.videoVariant !== "fl2va"
          ? null
          : this.videoEngine === "wan22" && this.videoWanMode === "t2v"
            ? null
            : this.videoFirstFrame,
      video_last_frame:
        (this.videoEngine === "minimax_h3" && this.videoVariant !== "fl2va") ||
        (this.videoEngine === "wan22" && this.videoWanMode !== "i2v") ||
        this.videoEngine === "pan2"
          ? null
          : this.videoEffectiveLastFrame,
      video_ref_images:
        this.videoEngine === "minimax_h3" && this.videoVariant === "ref2va"
          ? this.videoRefImageFilenames
          : [],
      video_ref_videos:
        this.videoEngine === "minimax_h3" &&
        this.videoVariant === "ref2va" &&
        !this.videoUseComfyCloud
          ? this.videoRefVideoFilenames
          : [],
      video_ref_video_audio: this.videoRefVideoAudio,
      video_rife_enabled: this.videoRifeEnabled,
      video_rife_multiplier: this.videoRifeMultiplier,
      video_rife_scale_factor: this.videoRifeScaleFactor,
      video_rife_fast_mode: this.videoRifeFastMode,
      video_rife_ensemble: this.videoRifeEnsemble,
      video_interp_engine: this.videoInterpEngine,
      video_acceleration: resolveVideoAcceleration(this.videoAcceleration, this.videoTurboEnabled),
      video_turbo_preset: this.effectiveVideoTurboPreset.id,
      video_vdn_precision: this.videoVdnPrecision,
      video_save_draft: this.videoSaveDraft,
      video_turbo_enabled: this.videoTurboEnabled,
      video_turbo_steps: this.effectiveVideoTurboPreset.steps ?? this.videoTurboSteps,
      video_turbo_lora: this.videoTurboEnabled ? (this.effectiveVideoTurboPreset.id === "larryvrh" ? this.videoTurboLora : (this.videoPresetLora ?? this.effectiveVideoTurboPreset.file.filename)) : null,
      video_loras: this.videoLoras
        .filter((l) => l.enabled && l.name)
        .map(({ name, strength_model }) => ({ name, strength_model, strength_clip: strength_model })),
      video_teacache_enabled: this.videoTeacacheEnabled,
      video_live_preview: this.videoLivePreview,
      video_model_tier: this.videoModelTier,
      video_sampler: this.videoSampler || null,
      video_scheduler: this.videoScheduler || null,
      video_diffusion_model: this.videoDiffusionModel,
      video_clip_model: this.videoClipModel,
      video_vae_model: this.videoVaeModel,
      video_audio_vae_model: this.videoAudioVaeModel,
      video_engine: this.videoEngine,
      video_low_noise_model: this.videoLowNoiseModel,
      video_low_noise_loras: this.videoLowNoiseLoras
        .filter((l) => l.enabled && l.name)
        .map(({ name, strength_model }) => ({ name, strength_model, strength_clip: strength_model })),
      video_latent_upscaler: this.videoLatentUpscaler,
      video_two_stage_upscale: this.videoTwoStageUpscale,
      video_wan_dual_expert: this.videoWanDualExpert,
      video_wan_mode: this.videoWanMode,
      video_context_windows: this.videoContextWindows,
      video_context_length: this.videoContextWindows ? this.videoContextLength : null,
      video_context_overlap: this.videoContextWindows ? this.videoContextOverlap : null,
      video_audio_input:
        this.videoEngine === "wan22" && this.videoWanMode === "s2v"
          ? this.videoAudioInput
          : null,
      video_audio_encoder:
        this.videoEngine === "wan22" && this.videoWanMode === "s2v"
          ? this.videoAudioEncoder
          : null,
      video_timeline_data: timeline?.data ?? null,
      // Node widgets rather than `timeline_data` keys, so they travel beside it.
      video_timeline_custom_motion: timeline?.useCustomMotion ?? false,
      video_timeline_custom_audio: timeline?.useCustomAudio ?? false,
      video_comfy_cloud_enabled: this.videoEngine === "minimax_h3" && this.videoUseComfyCloud,
      video_comfy_model: this.videoComfyModel,
      video_comfy_resolution: this.videoComfyResolution,
      video_comfy_audio: this.videoComfyAudio,
      comfy_partner_quality: this.comfyPartnerQuality,
      comfy_partner_resolution: this.comfyPartnerResolution,
      comfy_partner_aspect_ratio: this.comfyPartnerAspectRatio,
      // Null for every local generation, so the backend's NovelAI branch is
      // never reachable from one.
      novelai: this.novelAiParams(novelAiCharacters.characters),
      pause_at_step: inPauseFlow && this.effectivePauseAtStep > 0
        ? this.effectivePauseAtStep
        : null,
      resume_stages: inPauseFlow && this.isPaused
        ? this.pausedStages.map(
            (stage): ResumeStage => ({
              params: stage.params,
              seed: stage.seed,
              worker_id: stage.workerId ?? null,
            }),
          )
        : [],
      target_worker: this.isNovelAi || this.isComfyPartner ? null : this.targetWorker,
    };

    // Style transfer samples through its own graph with no start/end step,
    // and Anima TeaCache carries a step counter across stages, so neither can
    // take part in a paused run. The backend drops them too; clearing them
    // here keeps the sent params honest about what will run.
    if (params.pause_at_step != null || (params.resume_stages?.length ?? 0) > 0) {
      params.style_transfer_enabled = false;
      params.anima_teacache_enabled = false;
    }

    if (options.overrides) {
      Object.assign(params, options.overrides);
    }
    return params;
  }

  private appendVideoLora(list: LoraEntry[], name = ""): LoraEntry[] {
    if (name) {
      const idx = list.findIndex((l) => l.name === name);
      if (idx >= 0) {
        return list.map((l, i) => (i === idx ? { ...l, enabled: true } : l));
      }
    }
    return [...list, { name, strength_model: 1.0, strength_clip: 1.0, enabled: true }];
  }

  private patchVideoLoraList(
    list: LoraEntry[],
    index: number,
    patch: { name?: string; strength?: number; enabled?: boolean },
  ): LoraEntry[] {
    if (!list[index]) return list;
    return list.map((l, i) => {
      if (i !== index) return l;
      const strength = patch.strength ?? l.strength_model;
      return {
        ...l,
        name: patch.name ?? l.name,
        enabled: patch.enabled ?? l.enabled,
        strength_model: strength,
        strength_clip: strength,
      };
    });
  }

  /** Add a video LoRA row, switched on, or switch on the row it already has. */
  addVideoLora(name = "") {
    this.videoLoras = this.appendVideoLora(this.videoLoras, name);
  }

  removeVideoLora(index: number) {
    this.videoLoras = this.videoLoras.filter((_, i) => i !== index);
  }

  /** Patch one video LoRA row; strength is written to both fields. */
  updateVideoLora(index: number, patch: { name?: string; strength?: number; enabled?: boolean }) {
    this.videoLoras = this.patchVideoLoraList(this.videoLoras, index, patch);
  }

  /** Add a Wan 2.2 low-noise expert LoRA row, switched on, or re-enable an existing row. */
  addVideoLowNoiseLora(name = "") {
    this.videoLowNoiseLoras = this.appendVideoLora(this.videoLowNoiseLoras, name);
  }

  removeVideoLowNoiseLora(index: number) {
    this.videoLowNoiseLoras = this.videoLowNoiseLoras.filter((_, i) => i !== index);
  }

  /** Patch one Wan 2.2 low-noise expert LoRA row; strength is written to both fields. */
  updateVideoLowNoiseLora(
    index: number,
    patch: { name?: string; strength?: number; enabled?: boolean },
  ) {
    this.videoLowNoiseLoras = this.patchVideoLoraList(this.videoLowNoiseLoras, index, patch);
  }

  addLora() {
    this.loras = [
      ...this.loras,
      { name: "", strength_model: 1.0, strength_clip: 1.0, enabled: true },
    ];
  }

  removeLora(index: number) {
    this.setLoras(this.loras.filter((_, i) => i !== index));
  }

  /**
   * Flip a LoRA on or off. Its custom trigger and the trigger words inserted
   * from its chips go into the prompt when it comes on and out when it goes
   * off (see `setLoras`).
   */
  toggleLora(index: number) {
    if (!this.loras[index]) return;
    this.setLoras(this.loras.map((l, i) => (i === index ? { ...l, enabled: !l.enabled } : l)));
  }

  /** Point a LoRA row at another file, swapping the old file's trigger for the new one's. */
  setLoraName(index: number, name: string) {
    if (!this.loras[index]) return;
    this.setLoras(
      this.loras.map((l, i) => (i === index ? { ...l, name, insertedWords: undefined } : l)),
    );
  }

  /** Switch a LoRA on by file name, adding a row for it when there is none. */
  enableLoraByName(name: string) {
    if (!name) return;
    const idx = this.loras.findIndex((l) => l.name === name);
    if (idx >= 0) {
      if (!this.loras[idx].enabled) this.toggleLora(idx);
      return;
    }
    this.setLoras([...this.loras, { name, strength_model: 1.0, strength_clip: 1.0, enabled: true }]);
  }

  /**
   * Replace the LoRA list the way a user action does, keeping the prompt in
   * step: every LoRA that stops being active (switched off, removed, renamed
   * away) has its custom trigger and its chip-inserted words taken out of the
   * positive prompt, and every LoRA that becomes active gets them put in.
   *
   * Words a user edited or deleted are no longer found, so they stop being
   * tracked and are not put back later. Restoring settings, presets of other
   * features and metadata imports assign `loras` directly instead, because
   * their prompt already says what it should.
   */
  setLoras(next: LoraEntry[]) {
    const active = (list: LoraEntry[]) => {
      const map = new Map<string, LoraEntry>();
      for (const l of list) if (l.enabled && l.name && !map.has(l.name)) map.set(l.name, l);
      return map;
    };
    const before = active(this.loras);
    const after = active(next);
    let prompt = this.positivePrompt;
    const kept = new Map<string, string[]>();

    for (const [name, lora] of before) {
      if (after.has(name)) continue;
      const trigger = loraTriggers.get(name);
      if (trigger) prompt = removeTrigger(prompt, trigger);
      const words: string[] = [];
      for (const word of lora.insertedWords ?? []) {
        const removed = removeTrigger(prompt, word);
        if (removed !== prompt) words.push(word);
        prompt = removed;
      }
      kept.set(name, words);
    }
    for (const [name, lora] of after) {
      if (before.has(name)) continue;
      for (const word of [...(lora.insertedWords ?? [])].reverse()) prompt = insertTrigger(prompt, word);
      const trigger = loraTriggers.get(name);
      if (trigger) prompt = insertTrigger(prompt, trigger);
    }

    this.loras = next.map((l) => {
      const words = kept.get(l.name);
      if (!words || l.enabled) return l;
      return { ...l, insertedWords: words.length ? words : undefined };
    });
    if (prompt !== this.positivePrompt) this.positivePrompt = prompt;
  }

  /**
   * A LoRA's custom trigger was edited: if that LoRA is on, swap the old text
   * in the prompt for the new one (or add it, when the old one is gone).
   */
  replaceLoraTrigger(name: string, oldTrigger: string, newTrigger: string) {
    if (!this.loras.some((l) => l.enabled && l.name === name)) return;
    let prompt = this.positivePrompt;
    if (oldTrigger) prompt = removeTrigger(prompt, oldTrigger);
    if (newTrigger) prompt = insertTrigger(prompt, newTrigger);
    if (prompt !== this.positivePrompt) this.positivePrompt = prompt;
  }

  /** Record a trigger word inserted into the prompt via a LoRA's trigger-word chip, so it can be removed on deselect. */
  recordInsertedLoraWord(loraName: string, word: string) {
    this.loras = this.loras.map((l) =>
      l.name === loraName && !(l.insertedWords ?? []).includes(word)
        ? { ...l, insertedWords: [...(l.insertedWords ?? []), word] }
        : l
    );
  }

  /** Put a trigger-word chip's word into the prompt and remember it belongs to that LoRA. */
  insertLoraWord(loraName: string, word: string) {
    const prompt = insertTrigger(this.positivePrompt, word);
    if (prompt !== this.positivePrompt) this.positivePrompt = prompt;
    this.recordInsertedLoraWord(loraName, word);
  }

  /** Apply defaults if no checkpoint is selected yet (first run). */
  applyDefaultsIfNeeded(checkpoints: string[], vaes: string[]) {
    // Always fix empty VAE for split-model users — VAELoader requires a real file.
    // This covers existing users whose saved settings pre-date the VAE field.
    // Pick a VAE that matches the diffusion model's latent channel layout, NOT
    // the SDXL 4-channel VAE (which would crash VAEDecode with a channel
    // mismatch on Anima/Qwen/Flux split models that produce 16-channel latents).
    this.ensureRecommendedSplitVae(vaes, true);
    if (this.checkpoint || (this.useSplitModel && this.diffusionModel)) return;

    if (checkpoints.length > 0) {
      this.checkpoint = checkpoints[0];
    }

    this.saveSettings();
  }
}

export const generation = new GenerationStore();
