import { stripArtistSigil } from "../utils/artistTag.js";
import { estimateNovelAiCost } from "../utils/novelaiCost.js";
import {
  NAI_EFFORT_HIGH,
  NAI_EFFORT_MEDIUM,
  NAI_QUALITY_STANDARD,
  NAI_UC_HEAVY,
  NOVELAI_DEFAULTS,
  NOVELAI_MEDIUM_EFFORT,
  NOVELAI_MODELS,
  naiV5Variant,
  novelAiUsesMediumEffort,
  type NovelAiModelInfo,
} from "../utils/novelaiModels.js";

/**
 * The exact recipe every CDN artist preview was rendered with.
 *
 * Two consumers:
 *   - the "Preview Generation Parameters" modal, which displays it verbatim
 *   - the local "generate this preview yourself" action on placeholder cards
 *     for artists the CDN index has no image for (issue #527)
 *
 * Changing a value here silently makes locally generated previews look
 * different from the shipped set. Keep it in sync with the dataset pipeline.
 */
export const ARTIST_PREVIEW_RECIPE = {
  unet: "anima-base-v1.0.safetensors",
  textEncoder: "qwen_3_06b_base.safetensors",
  clipType: "wan",
  vae: "qwen_image_vae.safetensors",
  /** Matches `generation.modelFamily` for Anima; the backend picks the workflow from it. */
  architecture: "anima",
  sampler: "er_sde",
  scheduler: "sgm_uniform",
  steps: 25,
  cfg: 4.0,
  denoise: 1.0,
  /** Fixed across the whole set. Decimal string: 63-bit seeds exceed JS's safe-integer range. */
  seed: "7243057331061028000",
  width: 896,
  height: 1152,
  negativePrompt:
    "worst quality, low quality, score_1, score_2, score_3, blurry, jpeg artifacts, sepia, sensitive, nsfw, explicit",
  /** One positive prompt per variant. `{artist_tag}` is the substitution marker. */
  positivePrompts: [
    "{artist_tag}, year 2025, newest, masterpiece, best quality, score_9, score_8, highres, safe, 1girl, hatsune miku, straight-on, cowboy shot, school, serafuku, fence, long sleeves, outdoors, hamburger, eating, blue sky, plant",
    "{artist_tag}, year 2025, newest, masterpiece, best quality, score_9, score_8, highres, safe, 1girl, solo, umbrella, standing, holding umbrella, mouse girl, mouse ears, mouse tail, raincoat, yellow raincoat, rubber boots, yellow footwear, street, rain, raining, cowboy shot, black hair, long hair, blunt bangs, blunt ends, blue eyes, straight-on",
  ],
  /**
   * How the CDN copy is encoded for delivery. Display-only: a locally
   * generated preview is saved at full `width` x `height` in the user's
   * configured output format.
   */
  delivery: { format: "AVIF", width: 720, height: 926, quality: "80 (4:2:0)" },
} as const;

/**
 * NovelAI Diffusion preview recipe used when a NovelAI model is selected or
 * when the local Anima stack is missing and a NovelAI API key is configured.
 * Dimensions and step count fit within the Opus 1 MP / 28-step free window.
 */
export const NOVELAI_ARTIST_PREVIEW_RECIPE = {
  width: 832,
  height: 1216,
  steps: NOVELAI_DEFAULTS.steps,
  cfg: 5.0,
  sampler: NOVELAI_DEFAULTS.sampler,
  noiseSchedule: NOVELAI_DEFAULTS.noiseSchedule,
  cfgRescale: NOVELAI_DEFAULTS.cfgRescale,
  qualityToggle: true,
  qualityPreset: NAI_QUALITY_STANDARD,
  ucPreset: NAI_UC_HEAVY,
  /** `7243057331061028000 mod 2^32`, matching NovelAI's `resolve_seed` fold. */
  seed: "1773040800",
  negativePrompt: "nsfw, explicit, sensitive",
  positivePrompts: [
    "{artist_tag}, 1girl, solo, hatsune miku, straight-on, cowboy shot, school, serafuku, fence, long sleeves, outdoors, hamburger, eating, blue sky, plant, rating:general",
    "{artist_tag}, 1girl, solo, umbrella, standing, holding umbrella, mouse girl, mouse ears, mouse tail, raincoat, yellow raincoat, rubber boots, yellow footwear, street, rain, raining, cowboy shot, black hair, long hair, blunt bangs, blunt ends, blue eyes, straight-on, rating:general",
  ],
} as const;

export type ArtistPreviewVariant = 1 | 2;

export interface ArtistPreviewStatus {
  state: "idle" | "running" | "ready" | "unavailable";
  /** Displayable object URL. Set only when `state === "ready"`. */
  src?: string;
  /** Recipe model filenames that are not installed. Set only when `state === "unavailable"`. */
  missing?: string[];
  /** Backend that will handle `⚡ Generate` when `state === "idle"`. */
  backend?: "anima" | "novelai";
  /** Human-readable NovelAI model label when `backend === "novelai"`. */
  modelLabel?: string;
  /** Estimated Anlas cost when `backend === "novelai"`. */
  estimatedAnlas?: number;
  /** True when Opus covers the NovelAI preview at zero Anlas. */
  freeOnOpus?: boolean;
  /** True when a NovelAI model is selected without an API key and local Anima is missing. */
  needsNovelAiKey?: boolean;
}

export interface ResolveArtistPreviewBackendInput {
  selectedNovelAiModel: NovelAiModelInfo | null;
  hasNovelAiKey: boolean;
  missingAnimaModels: string[];
  novelAiEffort: string;
  isOpus: boolean;
  opusAllowanceEmpty: boolean;
}

export type ArtistPreviewBackend =
  | { kind: "anima" }
  | {
      kind: "novelai";
      model: NovelAiModelInfo;
      effort: typeof NAI_EFFORT_HIGH | typeof NAI_EFFORT_MEDIUM;
      steps: number;
      fallback: boolean;
      estimatedAnlas: number;
      freeOnOpus: boolean;
    }
  | {
      kind: "unavailable";
      missing: string[];
      needsNovelAiKey: boolean;
    };

/**
 * Substitute the artist tag into a variant's positive prompt.
 *
 * Uses the RAW underscored tag with any leading "@" stripped, NOT
 * `artistInsert.normalizeArtistTag()`, which turns underscores into spaces.
 * The CDN previews were rendered with underscores; spaces tokenise
 * differently and would produce a different image.
 */
export function artistPreviewPrompt(tag: string, variant: ArtistPreviewVariant): string {
  const raw = tag.replace(/^@+/, "");
  return ARTIST_PREVIEW_RECIPE.positivePrompts[variant - 1].replace("{artist_tag}", raw);
}

/**
 * Format an artist tag for NovelAI preview prompts: strip any leading `@`,
 * unescape Danbooru punctuation backslashes, and turn underscores into spaces.
 */
export function formatNovelAiArtistPreviewTag(tag: string): string {
  return stripArtistSigil(tag.trim())
    .replace(/\\([()[\]+-])/g, "$1")
    .replace(/_/g, " ")
    .trim();
}

/** Substitute the NovelAI-formatted artist tag into a variant's positive prompt. */
export function novelAiArtistPreviewPrompt(
  tag: string,
  variant: ArtistPreviewVariant,
): string {
  const formatted = formatNovelAiArtistPreviewTag(tag);
  return NOVELAI_ARTIST_PREVIEW_RECIPE.positivePrompts[variant - 1].replace(
    "{artist_tag}",
    formatted,
  );
}

/**
 * Pick which backend handles Artist Gallery preview generation:
 * active NovelAI model (with key) -> local Anima recipe -> NovelAI V5 Full
 * fallback (when local Anima files are missing and a key is set) -> unavailable.
 */
export function resolveArtistPreviewBackend(
  input: ResolveArtistPreviewBackendInput,
): ArtistPreviewBackend {
  const buildNovelAi = (model: NovelAiModelInfo, fallback: boolean): ArtistPreviewBackend => {
    const mediumEffort = novelAiUsesMediumEffort(model, input.novelAiEffort);
    const effort = mediumEffort ? NAI_EFFORT_MEDIUM : NAI_EFFORT_HIGH;
    const steps = mediumEffort
      ? NOVELAI_MEDIUM_EFFORT.steps
      : NOVELAI_ARTIST_PREVIEW_RECIPE.steps;
    const opusExhausted = naiV5Variant(model.id) !== null && input.opusAllowanceEmpty;
    const estimatedAnlas = estimateNovelAiCost({
      width: NOVELAI_ARTIST_PREVIEW_RECIPE.width,
      height: NOVELAI_ARTIST_PREVIEW_RECIPE.height,
      steps,
      nSamples: 1,
      strength: 1,
      isOpus: input.isOpus,
      opusExhausted,
      vibeEncodes: 0,
      mediumEffort,
      preciseReferences: 0,
    });
    return {
      kind: "novelai",
      model,
      effort,
      steps,
      fallback,
      estimatedAnlas,
      freeOnOpus: estimatedAnlas === 0 && input.isOpus,
    };
  };

  if (input.selectedNovelAiModel && input.hasNovelAiKey) {
    return buildNovelAi(input.selectedNovelAiModel, false);
  }
  if (input.missingAnimaModels.length === 0) {
    return { kind: "anima" };
  }
  if (input.hasNovelAiKey) {
    return buildNovelAi(NOVELAI_MODELS[0], true);
  }
  return {
    kind: "unavailable",
    missing: input.missingAnimaModels,
    needsNovelAiKey: input.selectedNovelAiModel !== null,
  };
}

/** Build the tooltip text for an Artist Gallery `⚡ Generate` button. */
export function artistPreviewTooltip(
  st: ArtistPreviewStatus,
  t: (key: string, params?: Record<string, string | number>) => string,
): string {
  if (st.state === "unavailable") {
    const key = st.needsNovelAiKey
      ? "artist_gallery.generate_preview_missing_key"
      : "artist_gallery.generate_preview_missing";
    return t(key, { models: (st.missing ?? []).join(", ") });
  }
  if (st.state === "idle" && st.backend === "novelai") {
    const model = st.modelLabel ?? "NovelAI";
    if (st.freeOnOpus) {
      return t("artist_gallery.generate_preview_title_novelai_free", { model });
    }
    return t("artist_gallery.generate_preview_title_novelai_cost", {
      model,
      anlas: String(st.estimatedAnlas ?? 0),
    });
  }
  return t("artist_gallery.generate_preview_title");
}

function basename(filename: string): string {
  const normalized = filename.replace(/\\/g, "/");
  const slash = normalized.lastIndexOf("/");
  return slash >= 0 ? normalized.slice(slash + 1) : normalized;
}

/**
 * Recipe model files that are not installed, matched on basename because the
 * model lists carry a folder prefix (`diffusion_models/...`, `unet/...`).
 * An empty array means the recipe can run.
 */
export function missingRecipeModels(available: {
  diffusionModels: string[];
  textEncoders: string[];
  vaes: string[];
}): string[] {
  const has = (list: string[], want: string) => list.some((f) => basename(f) === want);
  const missing: string[] = [];
  if (!has(available.diffusionModels, ARTIST_PREVIEW_RECIPE.unet)) {
    missing.push(ARTIST_PREVIEW_RECIPE.unet);
  }
  if (!has(available.textEncoders, ARTIST_PREVIEW_RECIPE.textEncoder)) {
    missing.push(ARTIST_PREVIEW_RECIPE.textEncoder);
  }
  if (!has(available.vaes, ARTIST_PREVIEW_RECIPE.vae)) {
    missing.push(ARTIST_PREVIEW_RECIPE.vae);
  }
  return missing;
}
