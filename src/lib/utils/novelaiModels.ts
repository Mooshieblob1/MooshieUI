/**
 * The NovelAI model table, mirroring `src-tauri/src/novelai/models.rs`.
 *
 * Duplicated rather than fetched because the UI has to know a model's
 * capabilities the moment it is selected, before any request is made. Keep the
 * two tables in step: the Rust side is authoritative for what the API accepts,
 * this side only decides what the UI offers.
 *
 * This is a leaf util. It must not import any store, or the generation store
 * that needs it would form a cycle.
 */

export interface NovelAiModelInfo {
  id: string;
  label: string;
  /** Checkpoint swapped in for `action: "infill"`. */
  inpaintingId: string;
  /** Uses the V4+ structured prompt block (characters, per-character UC). */
  v4Prompt: boolean;
  /** Precise Reference, also called character reference. */
  preciseReference: boolean;
  /** Supports Precise Reference during inpainting / outpainting (`action: "infill"`). */
  preciseReferenceInpainting: boolean;
  /** Exposes the Fidelity slider (V4.5); V5 removed Fidelity and pins it to 1.0. */
  preciseReferenceFidelity: boolean;
  /** Max value on the Precise Reference Strength slider (1 on V4.5, 5 on V5). */
  preciseReferenceStrengthMax: number;
  /** Supports Outfit references ("costume") and "Prefer same outfit" modes. */
  outfitReferences: boolean;
  vibeTransfer: boolean;
  characterNegatives: boolean;
  /**
   * The VAE emits a real alpha channel, so a transparent background can be
   * asked for. V5's custom VAE is the first to carry one.
   */
  alpha: boolean;
  /**
   * Quoted prompt text is auto-formatted into a trailing `Text:` block, the
   * way NovelAI's own V5 frontend does it. The transform itself runs in the
   * Rust payload builder; this flag only mirrors it for the UI.
   */
  autoText: boolean;
  /**
   * Character slots the UI offers, mirroring NovelAI's own client. V5's free
   * positioning was demonstrated with up to 22 characters; V4/V4.5 stop at 6.
   */
  maxCharacters: number;
  /** Trained on NovelAI's full dataset, NSFW included: the model picker marks it 18+. */
  adult: boolean;
  /** Offers the Light quality stack. Mirrors `presets::quality_tags`. */
  lightQuality: boolean;
  /**
   * Undesired content presets the model offers, as stored `uc_preset` values in
   * the order NovelAI's own client lists them. Mirrors `presets::uc_preset`.
   */
  ucPresets: readonly number[];
  /**
   * Offers NovelAI's effort toggle. Medium is a separate distilled checkpoint
   * (`nai-diffusion-5-full-medium`) the backend swaps in. Mirrors
   * `models::MediumEffort`.
   */
  mediumEffort: boolean;
  /** Supports Variety+ (`skip_cfg_above_sigma`). V4 and V4.5 only; V5 omits it. */
  varietyPlus: boolean;
}

/** Stored `uc_preset` values (MooshieUI's numbering, not NovelAI's). */
export const NAI_UC_HEAVY = 0;
export const NAI_UC_LIGHT = 1;
export const NAI_UC_HUMAN_FOCUS = 2;
export const NAI_UC_NONE = 3;
export const NAI_UC_FURRY_FOCUS = 4;

/** Stored `effort` values. */
export const NAI_EFFORT_HIGH = "high";
export const NAI_EFFORT_MEDIUM = "medium";

/**
 * What Medium effort pins, from the `fixedSettings` NovelAI's client applies to
 * the medium checkpoint. The backend enforces the same in `with_medium_effort`;
 * these only let the UI show what will be sent.
 */
export const NOVELAI_MEDIUM_EFFORT = {
  steps: 14,
  sampler: "k_euler_ancestral",
  ucPreset: NAI_UC_HEAVY,
} as const;

/** Is Medium effort in force for this model and stored setting? */
export function novelAiUsesMediumEffort(
  model: NovelAiModelInfo | null | undefined,
  effort: string | null | undefined,
  forcedHigh = false,
): boolean {
  return !!model?.mediumEffort && !forcedHigh && effort === NAI_EFFORT_MEDIUM;
}

/** Stored `quality_preset` values. */
export const NAI_QUALITY_STANDARD = 0;
export const NAI_QUALITY_LIGHT = 1;

const ALL_UC_PRESETS: readonly number[] = [
  NAI_UC_HEAVY,
  NAI_UC_LIGHT,
  NAI_UC_FURRY_FOCUS,
  NAI_UC_HUMAN_FOCUS,
  NAI_UC_NONE,
];

/**
 * Ordered newest-first, which is the order the model dropdown shows them in.
 *
 * V5 supports Precise Reference (with outfits, strength up to 5, no Fidelity
 * slider, and no inpainting support yet); Vibe Transfer remains off until
 * NovelAI ships it for V5.
 */
export const NOVELAI_MODELS: readonly NovelAiModelInfo[] = [
  {
    id: "nai-diffusion-5-full",
    adult: true,
    label: "NovelAI V5 Full",
    inpaintingId: "nai-diffusion-5-full-inpainting",
    v4Prompt: true,
    preciseReference: true,
    preciseReferenceInpainting: false,
    preciseReferenceFidelity: false,
    preciseReferenceStrengthMax: 5,
    outfitReferences: true,
    vibeTransfer: false,
    characterNegatives: true,
    alpha: true,
    autoText: true,
    maxCharacters: 22,
    lightQuality: true,
    ucPresets: ALL_UC_PRESETS,
    mediumEffort: true,
    varietyPlus: false,
  },
  {
    id: "nai-diffusion-5-curated",
    adult: false,
    label: "NovelAI V5 Curated",
    // V5 Curated's own inpainting model is still training upstream, and
    // NovelAI's client substitutes V4.5 Curated's in the meantime. Point back
    // at `nai-diffusion-5-curated-inpainting` once it ships.
    inpaintingId: "nai-diffusion-4-5-curated-inpainting",
    v4Prompt: true,
    preciseReference: true,
    preciseReferenceInpainting: false,
    preciseReferenceFidelity: false,
    preciseReferenceStrengthMax: 5,
    outfitReferences: true,
    vibeTransfer: false,
    characterNegatives: true,
    alpha: true,
    autoText: true,
    maxCharacters: 22,
    lightQuality: true,
    ucPresets: ALL_UC_PRESETS,
    mediumEffort: false,
    varietyPlus: false,
  },
  {
    id: "nai-diffusion-4-5-full",
    adult: true,
    label: "NovelAI V4.5 Full",
    inpaintingId: "nai-diffusion-4-5-full-inpainting",
    v4Prompt: true,
    preciseReference: true,
    preciseReferenceInpainting: true,
    preciseReferenceFidelity: true,
    preciseReferenceStrengthMax: 1,
    outfitReferences: false,
    vibeTransfer: true,
    characterNegatives: true,
    alpha: false,
    autoText: false,
    maxCharacters: 6,
    lightQuality: false,
    ucPresets: ALL_UC_PRESETS,
    mediumEffort: false,
    varietyPlus: true,
  },
  {
    id: "nai-diffusion-4-full",
    adult: true,
    label: "NovelAI V4 Full",
    inpaintingId: "nai-diffusion-4-full-inpainting",
    v4Prompt: true,
    preciseReference: false,
    preciseReferenceInpainting: false,
    preciseReferenceFidelity: false,
    preciseReferenceStrengthMax: 1,
    outfitReferences: false,
    vibeTransfer: true,
    characterNegatives: true,
    alpha: false,
    autoText: false,
    maxCharacters: 6,
    lightQuality: false,
    // No focus presets on V4 Full.
    ucPresets: [NAI_UC_HEAVY, NAI_UC_LIGHT, NAI_UC_NONE],
    mediumEffort: false,
    varietyPlus: true,
  },
] as const;

export function findNovelAiModel(id: string): NovelAiModelInfo | undefined {
  return NOVELAI_MODELS.find((m) => m.id === id);
}

/**
 * Effective capability flags for the active request action.
 *
 * Mirrors `models::effective_for_action`: while `nai-diffusion-5-curated`
 * routes `infill` to `nai-diffusion-4-5-curated-inpainting`, the UI hides
 * V5-only capabilities (Light quality, transparency, 22-character cap, Precise
 * Reference) during inpainting and outpainting so the panel matches what is sent.
 */
export function effectiveNovelAiModelForAction(
  model: NovelAiModelInfo | null | undefined,
  isInfill: boolean,
): NovelAiModelInfo | null | undefined {
  if (!model || !isInfill) return model;
  if (model.id === "nai-diffusion-5-curated" && !model.inpaintingId.startsWith("nai-diffusion-5-")) {
    return {
      ...model,
      preciseReference: false,
      preciseReferenceInpainting: false,
      preciseReferenceFidelity: true,
      preciseReferenceStrengthMax: 1,
      outfitReferences: false,
      vibeTransfer: false,
      alpha: false,
      autoText: false,
      maxCharacters: 6,
      lightQuality: false,
      varietyPlus: true,
    };
  }
  return model;
}

/**
 * The quality preset that applies on this model. Light only exists from V5 on;
 * older models fall back to Standard, as the backend does.
 */
export function effectiveNovelAiQualityPreset(
  model: NovelAiModelInfo | null | undefined,
  preset: number,
): number {
  return preset === NAI_QUALITY_LIGHT && model?.lightQuality ? NAI_QUALITY_LIGHT : NAI_QUALITY_STANDARD;
}

/**
 * The UC preset that applies on this model. A preset the model lacks falls
 * back the way NovelAI's client does (a focus preset to Heavy, then Light),
 * which is also what the backend writes into the request.
 */
export function effectiveNovelAiUcPreset(
  model: NovelAiModelInfo | null | undefined,
  preset: number,
): number {
  // An unknown stored value adds no hidden text, matching `UcPreset::from_index`.
  if (!ALL_UC_PRESETS.includes(preset)) return NAI_UC_NONE;
  const offered = model?.ucPresets ?? ALL_UC_PRESETS;
  if (offered.includes(preset)) return preset;
  for (const fallback of [NAI_UC_HEAVY, NAI_UC_LIGHT]) {
    if (offered.includes(fallback)) return fallback;
  }
  return NAI_UC_NONE;
}

/**
 * Is this checkpoint name a NovelAI model?
 *
 * This is the single switch that routes a generation to the NovelAI backend, so
 * it matches on the exact id rather than a prefix: a local checkpoint file that
 * happened to be named `nai-diffusion-something.safetensors` must still go to
 * ComfyUI.
 */
export function isNovelAiModel(id: string | null | undefined): boolean {
  return !!id && NOVELAI_MODELS.some((m) => m.id === id);
}

/**
 * Which V5 variant a checkpoint is, or null for anything else.
 *
 * The V5 prompt enhance is gated on this and nothing else. V4.5 and V4 take the
 * danbooru tag enhance they always took: their prompt format is a different
 * shape, and rewriting them to the V5 specification makes their output worse.
 * Inpainting checkpoints are matched too, because the prompt does not change
 * when the action does.
 */
export function naiV5Variant(id: string | null | undefined): "full" | "curated" | null {
  if (!id) return null;
  if (id.startsWith("nai-diffusion-5-full")) return "full";
  if (id.startsWith("nai-diffusion-5-curated")) return "curated";
  return null;
}

/**
 * NovelAI accepts only dimensions that are a multiple of 64, and its own UI
 * steps the side length on that grid (1024 -> 1088 -> 1152). Local backends are
 * happy on an 8px grid, so this applies to NovelAI mode only.
 */
export const NOVELAI_DIMENSION_STEP = 64;

/** NovelAI API hard ceiling on generation/infill dimensions: any multiple-of-64
 * resolution whose pixel count stays within 3 MP (`3,145,728` px, max side 4096). */
export const NOVELAI_MAX_SIDE = 4096;
export const NOVELAI_MAX_PIXELS = 3_145_728;

/** Round a pixel dimension onto NovelAI's grid, never below one full step. */
export function snapNovelAiDimension(px: number): number {
  return Math.max(
    NOVELAI_DIMENSION_STEP,
    Math.round(px / NOVELAI_DIMENSION_STEP) * NOVELAI_DIMENSION_STEP,
  );
}

/**
 * Solve the highest-resolution 64px-grid NovelAI canvas `(width, height)` for
 * aspect ratio `aw:ah` within `maxPixels` while minimizing aspect distortion.
 *
 * Mirrors `infill::max_resolution_for_aspect` in `src-tauri/src/novelai/infill.rs`.
 */
export function maxNovelAiResolutionForAspect(
  aw: number,
  ah: number,
  maxPixels = NOVELAI_MAX_PIXELS,
): { width: number; height: number } {
  const safeW = Math.max(1, Number.isFinite(aw) ? aw : 1);
  const safeH = Math.max(1, Number.isFinite(ah) ? ah : 1);
  const target = safeW / safeH;
  const tilePx = NOVELAI_DIMENSION_STEP * NOVELAI_DIMENSION_STEP;
  const maxTiles = Math.max(1, Math.floor(maxPixels / tilePx));
  const maxK = Math.floor(NOVELAI_MAX_SIDE / NOVELAI_DIMENSION_STEP);

  let bestKw = 1;
  let bestKh = 1;
  let bestScore = Number.POSITIVE_INFINITY;
  let bestTiles = 0;
  let bestRatioErr = Number.POSITIVE_INFINITY;
  const consider = (kw: number, kh: number) => {
    if (kw < 1 || kh < 1 || kw > maxK || kh > maxK) return;
    const tiles = kw * kh;
    if (tiles > maxTiles) return;
    const ratioErr = Math.abs(Math.log(kw / kh / target));
    const areaLoss = 1 - tiles / maxTiles;
    const score = ratioErr + 0.35 * areaLoss;
    if (
      score < bestScore - 1e-12 ||
      (Math.abs(score - bestScore) <= 1e-12 &&
        (tiles > bestTiles || (tiles === bestTiles && ratioErr < bestRatioErr)))
    ) {
      bestKw = kw;
      bestKh = kh;
      bestScore = score;
      bestTiles = tiles;
      bestRatioErr = ratioErr;
    }
  };

  for (let kw = 1; kw <= maxK; kw++) {
    const khMax = Math.min(maxK, Math.floor(maxTiles / kw));
    if (khMax < 1) continue;
    consider(kw, khMax);
    const khExact = Math.max(1, Math.min(khMax, Math.round(kw / target)));
    consider(kw, khExact);
    if (khExact > 1) consider(kw, khExact - 1);
    if (khExact < khMax) consider(kw, khExact + 1);
  }

  for (let kh = 1; kh <= maxK; kh++) {
    const kwMax = Math.min(maxK, Math.floor(maxTiles / kh));
    if (kwMax < 1) continue;
    consider(kwMax, kh);
    const kwExact = Math.max(1, Math.min(kwMax, Math.round(kh * target)));
    consider(kwExact, kh);
    if (kwExact > 1) consider(kwExact - 1, kh);
    if (kwExact < kwMax) consider(kwExact + 1, kh);
  }

  return {
    width: bestKw * NOVELAI_DIMENSION_STEP,
    height: bestKh * NOVELAI_DIMENSION_STEP,
  };
}

/**
 * Fit a canvas size into NovelAI's API ceiling (`<= 3,145,728` px, max side
 * `4096`, multiples of 64) while preserving aspect ratio.
 *
 * Mirrors `infill::fit_infill_dimensions`.
 */
export function fitNovelAiInfillDimensions(
  width: number,
  height: number,
): { width: number; height: number } {
  const w = Math.max(1, Math.round(Number.isFinite(width) ? width : 0));
  const h = Math.max(1, Math.round(Number.isFinite(height) ? height : 0));
  const snappedW = snapNovelAiDimension(w);
  const snappedH = snapNovelAiDimension(h);
  if (
    snappedW <= NOVELAI_MAX_SIDE &&
    snappedH <= NOVELAI_MAX_SIDE &&
    snappedW * snappedH <= NOVELAI_MAX_PIXELS
  ) {
    return { width: snappedW, height: snappedH };
  }
  return maxNovelAiResolutionForAspect(w, h, NOVELAI_MAX_PIXELS);
}

/** NovelAI's recommended sampling settings, applied when a NAI model is picked. */
export const NOVELAI_DEFAULTS = {
  steps: 23,
  cfg: 7.0,
  sampler: "k_euler_ancestral",
  noiseSchedule: "karras",
  cfgRescale: 0,
} as const;

/**
 * What the Enhance modal's "Curate it" box applies alongside the rewrite: V5
 * Full tuned toward Curated's cleaner look. Guidance sits below NovelAI's
 * default on purpose, since Full grains and oversharpens at 7. Effort is High
 * because Medium would pin its own step count over these 25. Width and height
 * are left alone, so the aspect ratio stays whatever the user set.
 */
export const NOVELAI_CURATE = {
  model: "nai-diffusion-5-full",
  effort: NAI_EFFORT_HIGH,
  qualityPreset: NAI_QUALITY_STANDARD,
  ucPreset: NAI_UC_HEAVY,
  cfg: 5.0,
  steps: 25,
  sampler: "k_euler_ancestral",
  noiseSchedule: "karras",
  cfgRescale: 0,
  batchSize: 1,
} as const;

/** Avoids "Curate it" appends to the undesired content, on top of the Heavy preset. */
export const NOVELAI_CURATE_UC = [
  "{worst quality}",
  "{bad quality}",
  "{very displeasing}",
  "{artistic error}",
  "{jpeg artifacts}",
  "{film grain}",
  "{scan artifacts}",
  "{chromatic aberration}",
  "{dithering}",
  "{halftone}",
  "{screentone}",
  "{rough}",
  "{messy}",
] as const;

/**
 * Append the "Curate it" avoids to an undesired content string. A tag already
 * there in the same form is not added twice, so applying twice is a no-op.
 */
export function appendNovelAiCurateUc(uc: string): string {
  const current = uc.trim().replace(/,\s*$/, "");
  const have = new Set(
    current
      .split(",")
      .map((t) => t.trim().toLowerCase())
      .filter((t) => t !== ""),
  );
  const extra = NOVELAI_CURATE_UC.filter((t) => !have.has(t));
  if (extra.length === 0) return uc;
  return current ? `${current}, ${extra.join(", ")}` : extra.join(", ");
}

/** Samplers NovelAI accepts, in the order its own UI lists them. */
export const NOVELAI_SAMPLERS = [
  { value: "k_euler_ancestral", label: "Euler Ancestral" },
  { value: "k_euler", label: "Euler" },
  { value: "k_dpmpp_2s_ancestral", label: "DPM++ 2S Ancestral" },
  { value: "k_dpmpp_2m_sde", label: "DPM++ 2M SDE" },
  { value: "k_dpmpp_2m", label: "DPM++ 2M" },
  { value: "k_dpmpp_sde", label: "DPM++ SDE" },
  { value: "ddim_v3", label: "DDIM" },
] as const;

export const NOVELAI_NOISE_SCHEDULES = [
  { value: "karras", label: "Karras" },
  { value: "exponential", label: "Exponential" },
  { value: "polyexponential", label: "Polyexponential" },
  { value: "native", label: "Native" },
] as const;

/** ComfyUI sampler name -> the nearest NovelAI sampler. */
const SAMPLER_ALIASES: Record<string, string> = {
  euler: "k_euler",
  euler_ancestral: "k_euler_ancestral",
  euler_ancestral_cfg_pp: "k_euler_ancestral",
  dpmpp_2m: "k_dpmpp_2m",
  dpmpp_2m_sde: "k_dpmpp_2m_sde",
  dpmpp_sde: "k_dpmpp_sde",
  dpmpp_2s_ancestral: "k_dpmpp_2s_ancestral",
  ddim: "ddim_v3",
};

/**
 * Coerce a sampler name into one NovelAI accepts.
 *
 * NovelAI keeps its own sampler field, but the value carried over from the
 * ComfyUI dropdown is the natural starting point when a NovelAI model is picked.
 * An unrecognised name would be rejected by the API, so anything without a
 * mapping falls back to NovelAI's own recommended sampler.
 */
export function toNovelAiSampler(name: string): string {
  if (NOVELAI_SAMPLERS.some((s) => s.value === name)) return name;
  return SAMPLER_ALIASES[name] ?? NOVELAI_DEFAULTS.sampler;
}

/**
 * Character slots the UI offers for a given checkpoint.
 *
 * Per-model because V5 raised the ceiling to 22 while V4/V4.5 keep NovelAI's
 * old limit of 6. Inpainting checkpoints and unknown ids fall back to the
 * conservative 6 rather than erroring: the cap gates a button, not a request.
 */
export function novelAiMaxCharacters(id: string | null | undefined): number {
  if (naiV5Variant(id) !== null) return 22;
  return findNovelAiModel(id ?? "")?.maxCharacters ?? 6;
}

/**
 * How many of each reference input the UI offers.
 *
 * These mirror NovelAI's own client rather than a hard API limit: the API
 * accepts more, but going past what NovelAI itself allows is untested and
 * costs Anlas to discover.
 */
export const NOVELAI_MAX_VIBES = 4;
export const NOVELAI_MAX_DIRECTOR_REFERENCES = 8;

export const NAI_REF_CHARACTER = "character";
export const NAI_REF_CHARACTER_MAIN_OUTFIT = "character_mainoutfit";
export const NAI_REF_STYLE = "style";
export const NAI_REF_OUTFIT = "costume";
export const NAI_REF_CHARACTER_STYLE = "character&style";
export const NAI_REF_CHARACTER_STYLE_ANY_OUTFIT = "character&style_anyoutfit";

/** What a Precise Reference is allowed to take from its image. */
export const NOVELAI_REFERENCE_DESCRIPTIONS = [
  { value: NAI_REF_CHARACTER, labelKey: "generation.novelai.reference.desc_character" },
  { value: NAI_REF_STYLE, labelKey: "generation.novelai.reference.desc_style" },
  { value: NAI_REF_CHARACTER_STYLE, labelKey: "generation.novelai.reference.desc_character_style" },
] as const;

export const NOVELAI_OUTFIT_REFERENCE_OPTION = {
  value: NAI_REF_OUTFIT,
  labelKey: "generation.novelai.reference.desc_outfit",
} as const;

const REF_LABEL_KEY_BY_BASE: Record<string, string> = {
  [NAI_REF_CHARACTER]: "generation.novelai.reference.desc_character",
  [NAI_REF_STYLE]: "generation.novelai.reference.desc_style",
  [NAI_REF_CHARACTER_STYLE]: "generation.novelai.reference.desc_character_style",
  [NAI_REF_OUTFIT]: "generation.novelai.reference.desc_outfit",
};

/** Locale key for the human label of any stored Precise Reference description value. */
export function novelAiReferenceLabelKey(description: string): string {
  return (
    REF_LABEL_KEY_BY_BASE[novelAiReferenceBaseType(description)] ??
    "generation.novelai.reference.desc_character"
  );
}

/** Map a stored description wire value to its dropdown base type. */
export function novelAiReferenceBaseType(description: string): string {
  if (description === NAI_REF_CHARACTER_MAIN_OUTFIT) return NAI_REF_CHARACTER;
  if (description === NAI_REF_CHARACTER_STYLE_ANY_OUTFIT) return NAI_REF_CHARACTER_STYLE;
  return description;
}

/** True for Character and Character & Style modes, which carry "Prefer same outfit" on V5. */
export function novelAiReferenceSupportsSameOutfit(description: string): boolean {
  const base = novelAiReferenceBaseType(description);
  return base === NAI_REF_CHARACTER || base === NAI_REF_CHARACTER_STYLE;
}

/** Whether "Prefer same outfit" is currently active for this description wire value. */
export function novelAiReferencePreferSameOutfit(description: string): boolean {
  return (
    description === NAI_REF_CHARACTER_MAIN_OUTFIT ||
    description === NAI_REF_CHARACTER_STYLE
  );
}

/** Apply the "Prefer same outfit" toggle while keeping the base reference type intact. */
export function novelAiSetPreferSameOutfit(description: string, prefer: boolean): string {
  const base = novelAiReferenceBaseType(description);
  if (base === NAI_REF_CHARACTER) {
    return prefer ? NAI_REF_CHARACTER_MAIN_OUTFIT : NAI_REF_CHARACTER;
  }
  if (base === NAI_REF_CHARACTER_STYLE) {
    return prefer ? NAI_REF_CHARACTER_STYLE : NAI_REF_CHARACTER_STYLE_ANY_OUTFIT;
  }
  return description;
}

export interface ActiveDirectorReferenceSummary {
  count: number;
  /** Deduplicated base/outfit wire values (`character`, `style`, `character&style`, `costume`) in slot order. */
  modes: string[];
}

/** Collect active Precise References (`count` and deduplicated modes) for the given model and action. */
export function novelAiActiveDirectorReferenceSummary(
  model: NovelAiModelInfo | null | undefined,
  references: readonly { image?: string; description: string; enabled?: boolean }[],
  isInfill: boolean,
): ActiveDirectorReferenceSummary {
  if (!model?.preciseReference || (isInfill && !model.preciseReferenceInpainting)) {
    return { count: 0, modes: [] };
  }
  let count = 0;
  const modes: string[] = [];
  for (const r of references) {
    if (r.enabled === false) continue;
    if (r.image !== undefined && r.image.length === 0) continue;
    if (!model.outfitReferences && r.description === NAI_REF_OUTFIT) continue;
    count += 1;
    const base = novelAiReferenceBaseType(r.description);
    if (base && !modes.includes(base)) modes.push(base);
  }
  return { count, modes };
}

/** Count references that will actually be sent for the given model and action. */
export function novelAiActiveDirectorReferenceCount(
  model: NovelAiModelInfo | null | undefined,
  references: readonly { image?: string; description: string; enabled?: boolean }[],
  isInfill: boolean,
): number {
  return novelAiActiveDirectorReferenceSummary(model, references, isInfill).count;
}

/** True when active Precise References force High effort on a Medium-effort-capable model. */
export function novelAiEffortForcedByPreciseReference(
  model: NovelAiModelInfo | null | undefined,
  references: readonly { image?: string; description: string; enabled?: boolean }[],
  isInfill: boolean,
): boolean {
  return (
    !!model?.mediumEffort &&
    novelAiActiveDirectorReferenceCount(model, references, isInfill) > 0
  );
}

/**
 * How close two character centres may sit before NovelAI calls them stacked.
 *
 * Taken from NovelAI's own client, which flags any pair less than 0.1 apart
 * (Euclidean, in the same normalised 0..1 canvas space we store) and warns
 * that overlapping characters degrade the result. Mirrored rather than
 * guessed so our canvas agrees with theirs instead of inventing a stricter
 * or looser rule.
 */
export const NOVELAI_OVERLAP_DISTANCE = 0.1;

/**
 * Indices of the characters sitting on top of another one.
 *
 * Both members of every too-close pair land in the set, so the UI can mark
 * each offending circle rather than guessing which one should move. Callers
 * pass only the placements that are actually on the canvas: a disabled
 * character has no circle to turn red.
 */
export function novelAiOverlappingCharacters(
  centers: readonly { x: number; y: number }[],
  threshold: number = NOVELAI_OVERLAP_DISTANCE,
): Set<number> {
  const overlapping = new Set<number>();
  for (let i = 0; i < centers.length; i++) {
    for (let j = i + 1; j < centers.length; j++) {
      const a = centers[i];
      const b = centers[j];
      if (Math.hypot(a.x - b.x, a.y - b.y) < threshold) {
        overlapping.add(i);
        overlapping.add(j);
      }
    }
  }
  return overlapping;
}
