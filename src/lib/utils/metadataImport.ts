import { generation } from "../stores/generation.svelte.js";
import type { NovelAiSettings } from "../stores/generation.svelte.js";
import { readImageMetadataBytes, readImageMetadataPath } from "./api.js";
import { gallery } from "../stores/gallery.svelte.js";
import { locale } from "../stores/locale.svelte.js";
import { readPngMetadataClientSide } from "./pngMetadata.js";
import { isBrowserMode } from "./ipc.js";
import { parseSegmentDetailPrompt } from "./promptSegmentDetail.js";
import { matchInstalledModel, parseLoraField } from "./imageInfoFields.js";
import { models } from "../stores/models.svelte.js";
import type { NovelAiCharacter } from "../types/index.js";
import {
  NAI_EFFORT_HIGH,
  NAI_EFFORT_MEDIUM,
  findNovelAiModel,
  novelAiMaxCharacters,
  isNovelAiModel,
} from "./novelaiModels.js";
import {
  NOVELAI_ENHANCE_UPSCALE_METHOD,
  clampEnhanceNoise,
  clampEnhanceStrength,
  clampMagnitude,
  isEnhanceScaleChoice,
} from "./novelaiEnhance.js";
import { novelaiImport } from "../stores/novelaiImport.svelte.js";
import {
  cleanNovelAiNegativePrompt,
  cleanNovelAiPositivePrompt,
} from "./novelaiImportClean.js";
import type { ModelFamily } from "./modelFamily.js";
import { autoQualityTagsForImport, inferQualityFamilyFromModelName } from "./promptQualityStrip.js";
import type {
  NovelAiImportSelection,
  NovelAiImportSource,
} from "../stores/novelaiImport.svelte.js";

/** The newest NovelAI model that supports Vibe Transfer. */
export const NOVELAI_REFERENCE_FALLBACK_MODEL = "nai-diffusion-4-5-full";
/** The newest NovelAI model that supports Precise Reference. */
export const NOVELAI_PRECISE_REFERENCE_FALLBACK_MODEL = "nai-diffusion-5-full";

/** Section IDs that accept metadata drops */
export type DroppableSectionId =
  | "prompts"
  | "sampler"
  | "dimensions"
  | "model"
  | "upscaleHistory"
  | "facefix";

const DROPPABLE_SECTIONS = new Set<string>([
  "prompts", "sampler", "dimensions", "model", "upscaleHistory", "facefix",
]);

export function isDroppableSection(sectionId: string): boolean {
  return DROPPABLE_SECTIONS.has(sectionId);
}

/** Human-readable label for what was imported */
function sectionLabel(sectionId: DroppableSectionId | "all"): string {
  switch (sectionId) {
    case "prompts": return "prompts";
    case "sampler": return "sampler settings";
    case "dimensions": return "dimensions";
    case "model": return "model settings";
    case "upscaleHistory": return "upscale settings";
    case "facefix": return "face fix settings";
    case "all": return "all parameters";
  }
}

/** Build the auto-injected quality tag set for the active/imported family and side. */
function buildAutoQualityTagSet(
  side: "positive" | "negative",
  familyOverride?: ModelFamily,
): Set<string> {
  const family = familyOverride ?? generation.modelFamily;
  const usesAnima =
    familyOverride !== undefined ? familyOverride === "anima" : generation.usesAnimaQualityTags;
  return autoQualityTagsForImport(
    family,
    side,
    generation.autoQualityTags,
    {
      animaPositive: generation.animaPositiveQuality,
      animaNegative: generation.animaNegativeQuality,
      illustriousPositive: generation.customIllustriousPositiveQuality,
      illustriousNegative: generation.customIllustriousNegativeQuality,
      ponyPositive: generation.customPonyPositiveQuality,
      ponyNegative: generation.customPonyNegativeQuality,
      nanosaurPositive: generation.customNanosaurPositiveQuality,
      nanosaurNegative: generation.customNanosaurNegativeQuality,
    },
    usesAnima,
  );
}

/**
 * Strip unsupported SwarmUI inline syntax tags from a prompt string.
 * Matches patterns like `<random:...>`, `<preset:...>`, `<wildcard:...>`, etc.
 * LoRA tags `<lora:name:strength>` are also stripped since MooshieUI handles LoRAs separately.
 * Handles URL-encoded values and nested `//` parameters.
 */
const SWARMUI_TAG_RE = /<[a-zA-Z_-]+:[^>]*>/g;

/**
 * Inline syntaxes MooshieUI supports natively — preserved on import so they
 * keep working (`<segment:...>` refinement, `<from/to/range:...>` scheduling,
 * `<region:...>` regional prompts). `<fromto[...]:...>` never matched the
 * strip regex (the `[` breaks the name pattern) and survives on its own.
 */
const SUPPORTED_TAG_RE = /^<(?:segment|from|to|range|region):/i;

function stripSwarmUITags(prompt: string): string {
  return prompt
    .replace(SWARMUI_TAG_RE, (tag) => (SUPPORTED_TAG_RE.test(tag) ? tag : ""))
    .replace(/,\s*,/g, ",")
    .replace(/^\s*,\s*/, "")
    .replace(/\s*,\s*$/, "")
    .trim();
}

function appendCommaSeparatedPromptParts(text: string, parts: string[]): void {
  for (const part of text.split(",")) {
    const trimmed = part.trim();
    if (trimmed) parts.push(trimmed);
  }
}

function splitQualityTagCandidates(prompt: string): string[] {
  const ranges = parseSegmentDetailPrompt(prompt).ranges;
  if (ranges.length === 0) {
    return prompt.split(",").map((t) => t.trim()).filter(Boolean);
  }

  const parts: string[] = [];
  let cursor = 0;
  for (const range of ranges) {
    appendCommaSeparatedPromptParts(prompt.slice(cursor, range.start), parts);
    const segment = prompt.slice(range.start, range.end).trim();
    if (segment) parts.push(segment);
    cursor = range.end;
  }
  appendCommaSeparatedPromptParts(prompt.slice(cursor), parts);
  return parts;
}

/** Remove auto-applied quality tags and SwarmUI syntax from a prompt string. */
function stripQualityTags(
  prompt: string,
  side: "positive" | "negative",
  extraTags: readonly string[] = [],
  familyOverride?: ModelFamily,
): string {
  const autoTags = buildAutoQualityTagSet(side, familyOverride);
  for (const tag of extraTags) autoTags.add(tag.toLowerCase());
  const cleaned = stripSwarmUITags(prompt);
  const tags = splitQualityTagCandidates(cleaned);
  const filtered = tags.filter((t) => !autoTags.has(t.toLowerCase()));
  return filtered.join(", ");
}

/**
 * The prompt text an import writes into the panel.
 *
 * `clean` is the import dialog's "Clean Imports" switch, and matches what every
 * other import path has always done: drop the quality tags this app appends on
 * its own so they are not baked in twice, and drop inline syntax no backend
 * here understands. Turning it off imports the prompt exactly as the image
 * carries it.
 */
function promptForImport(
  text: string,
  clean: boolean,
  side: "positive" | "negative",
  extraTags: readonly string[] = [],
  familyOverride?: ModelFamily,
): string {
  return clean ? stripQualityTags(text, side, extraTags, familyOverride) : text.trim();
}

function applyPositivePrompt(
  meta: Record<string, string>,
  clean = true,
  familyOverride?: ModelFamily,
): { applied: boolean; matchedQuality: { toggle: true; preset: number } | null } {
  if (meta.positive_prompt === undefined) {
    return { applied: false, matchedQuality: null };
  }
  let matchedQuality: { toggle: true; preset: number } | null = null;
  if (isNovelAiMeta(meta)) {
    if (clean) {
      const cleaned = cleanNovelAiPositivePrompt(meta.positive_prompt, meta);
      generation.positivePrompt = cleaned.prompt;
      matchedQuality = cleaned.matchedQuality;
    } else {
      generation.positivePrompt = meta.positive_prompt.trim();
    }
  } else {
    generation.positivePrompt = promptForImport(
      meta.positive_prompt,
      clean,
      "positive",
      [],
      familyOverride,
    );
  }
  generation.extraPositiveBoxes = [];
  // The imported prompt already carries any generated camera tags.
  generation.animaCameraEnabled = false;
  return { applied: true, matchedQuality };
}

function applyNegativePrompt(
  meta: Record<string, string>,
  clean = true,
  familyOverride?: ModelFamily,
): { applied: boolean; matchedUcPreset: number | null } {
  if (meta.negative_prompt === undefined) {
    return { applied: false, matchedUcPreset: null };
  }
  let matchedUcPreset: number | null = null;
  if (isNovelAiMeta(meta)) {
    if (clean) {
      const cleaned = cleanNovelAiNegativePrompt(meta.negative_prompt, meta);
      generation.negativePrompt = cleaned.negative;
      matchedUcPreset = cleaned.matchedUcPreset;
    } else {
      generation.negativePrompt = meta.negative_prompt.trim();
    }
  } else {
    generation.negativePrompt = promptForImport(
      meta.negative_prompt,
      clean,
      "negative",
      [],
      familyOverride,
    );
  }
  generation.extraNegativeBoxes = [];
  return { applied: true, matchedUcPreset };
}

function applyPrompts(meta: Record<string, string>, familyOverride?: ModelFamily): boolean {
  // Both sides are applied: `||` would short-circuit past the negative.
  const positive = applyPositivePrompt(meta, true, familyOverride).applied;
  const negative = applyNegativePrompt(meta, true, familyOverride).applied;
  return positive || negative;
}

/**
 * Was this image made by NovelAI?
 *
 * Set by our own writer for anything generated against the NovelAI backend,
 * and by the Rust reader for an image copied straight off novelai.net, so both
 * routes into the panel land here.
 */
export function isNovelAiMetadata(meta: Record<string, string>): boolean {
  return meta.mooshie_backend === "novelai";
}

/** Local alias, so the call sites inside this module read as they did. */
const isNovelAiMeta = isNovelAiMetadata;

/** Does this image carry a character list the Characters box could import? */
export function hasNovelAiCharacters(meta: Record<string, string>): boolean {
  return parseNovelAiCharacters(meta).length > 0;
}

/**
 * Was this image made by NovelAI's img2img endpoint?
 *
 * The metadata records the endpoint but not the source image, so nothing here
 * can reproduce the result: importing the settings starts a fresh generation
 * from whatever the panel is holding. The dialog warns about that.
 */
export function isNovelAiImg2ImgMetadata(meta: Record<string, string>): boolean {
  const requestType = (meta.mooshie_novelai_request_type ?? "").toLowerCase();
  return requestType.includes("img2img") || requestType.includes("infill");
}

function metaBool(value: string | undefined): boolean | undefined {
  if (value === undefined) return undefined;
  return value.trim().toLowerCase() === "true";
}

function metaNumber(value: string | undefined): number | undefined {
  if (value === undefined) return undefined;
  const parsed = parseFloat(value);
  return isNaN(parsed) ? undefined : parsed;
}

/**
 * Restore the NovelAI half of an image's settings.
 *
 * NovelAI's sampler and noise schedule are not the top-level `samplerName` and
 * `scheduler`: those stay ComfyUI values for the local post-process pass, and
 * writing a NovelAI sampler into them would leave the local pass asking ComfyUI
 * for a sampler it does not have. Everything NovelAI-specific goes through the
 * one settings patch instead, which persists on write.
 */
function applyNovelAiSettings(meta: Record<string, string>, withCharacters = true): void {
  const patch: Partial<NovelAiSettings> = {};
  if (meta.sampler) patch.sampler = meta.sampler;
  if (meta.scheduler) patch.noise_schedule = meta.scheduler;
  const effort = meta.mooshie_novelai_effort?.trim().toLowerCase();
  if (effort === NAI_EFFORT_MEDIUM || effort === NAI_EFFORT_HIGH) patch.effort = effort;

  const numbers: [string, keyof NovelAiSettings][] = [
    ["mooshie_novelai_cfg_rescale", "cfg_rescale"],
    ["mooshie_novelai_uncond_scale", "uncond_scale"],
    ["mooshie_novelai_quality_preset", "quality_preset"],
    ["mooshie_novelai_uc_preset", "uc_preset"],
    ["mooshie_novelai_strength", "strength"],
    ["mooshie_novelai_noise", "noise"],
  ];
  for (const [key, field] of numbers) {
    const value = metaNumber(meta[key]);
    if (value !== undefined) (patch as Record<string, unknown>)[field] = value;
  }

  const inpaintStrength = metaNumber(meta.mooshie_novelai_inpaint_strength);
  if (inpaintStrength !== undefined && inpaintStrength > 0) {
    patch.inpaint_strength = Math.min(1, Math.max(0.01, inpaintStrength));
  }

  const booleans: [string, keyof NovelAiSettings][] = [
    ["mooshie_novelai_dynamic_thresholding", "dynamic_thresholding"],
    ["mooshie_novelai_variety_plus", "variety_plus"],
    ["mooshie_novelai_transparent_background", "transparent_background"],
    ["mooshie_novelai_use_coords", "use_coords"],
    ["mooshie_novelai_quality_toggle", "quality_toggle"],
    ["mooshie_novelai_legacy_uc", "legacy_uc"],
    ["mooshie_novelai_focused_inpainting", "focused_inpainting"],
  ];
  for (const [key, field] of booleans) {
    const value = metaBool(meta[key]);
    if (value !== undefined) (patch as Record<string, unknown>)[field] = value;
  }

  if (withCharacters) {
    const characters = parseNovelAiCharacters(meta);
    if (characters.length > 0) patch.characters = characters;
  }

  generation.updateNovelAiSettings(patch);
}

/** Read the character list an image carries, or an empty list if it has none. */
function parseNovelAiCharacters(meta: Record<string, string>): NovelAiCharacter[] {
  if (!meta.mooshie_novelai_characters) return [];
  try {
    const parsed = JSON.parse(meta.mooshie_novelai_characters);
    if (!Array.isArray(parsed)) return [];
    return parsed.map((c: any) => ({
      prompt: typeof c?.prompt === "string" ? c.prompt : "",
      negative_prompt: typeof c?.negative_prompt === "string" ? c.negative_prompt : "",
      center: {
        x: typeof c?.center?.x === "number" ? c.center.x : 0.5,
        y: typeof c?.center?.y === "number" ? c.center.y : 0.5,
      },
      enabled: c?.enabled !== false,
    }));
  } catch {
    // A character list we cannot read is dropped; the rest still applies.
    return [];
  }
}

/**
 * Import an image's characters, either on top of the panel's own or in place of
 * them.
 *
 * Appending is capped the same way the character panel caps itself, so a busy
 * image dropped onto a busy panel cannot push the list past what the backend
 * accepts.
 */
function applyNovelAiCharacters(meta: Record<string, string>, append: boolean): boolean {
  const incoming = parseNovelAiCharacters(meta);
  if (incoming.length === 0) return false;
  const existing = append ? (generation.novelaiSettings.characters ?? []) : [];
  generation.updateNovelAiSettings({
    characters: [...existing, ...incoming].slice(0, novelAiMaxCharacters(generation.checkpoint)),
  });
  return true;
}

/**
 * Empty the character panel.
 *
 * An image with no characters of its own writes nothing, so the panel keeps
 * whoever was already in it. This is how a drop says "this image has no
 * characters, and neither should the panel".
 */
function clearNovelAiCharacters(): boolean {
  if ((generation.novelaiSettings.characters ?? []).length === 0) return false;
  generation.updateNovelAiSettings({ characters: [] });
  return true;
}

/**
 * Restore the seed.
 *
 * Kept as a string all the way through: `parseInt` rounds the 63-bit seeds
 * NovelAI hands out past 2^53, which silently produces a different image.
 */
function applySeed(meta: Record<string, string>): boolean {
  if (!meta.seed) return false;
  const trimmed = meta.seed.trim();
  if (!/^\d+$/.test(trimmed)) return false;
  generation.seed = trimmed;
  return true;
}

function applySampler(
  meta: Record<string, string>,
  options: { seed?: boolean; characters?: boolean } = {}
): boolean {
  const { seed = true, characters = true } = options;
  let applied = false;
  if (isNovelAiMeta(meta)) {
    applyNovelAiSettings(meta, characters);
    applied = true;
  } else {
    if (meta.sampler) { generation.samplerName = meta.sampler; applied = true; }
    if (meta.scheduler) { generation.scheduler = meta.scheduler; applied = true; }
  }
  if (meta.steps) {
    const v = parseInt(meta.steps, 10);
    if (!isNaN(v)) { generation.steps = v; applied = true; }
  }
  if (meta.cfg) {
    const v = parseFloat(meta.cfg);
    if (!isNaN(v)) { generation.cfg = v; applied = true; }
  }
  if (meta.denoise) {
    const v = parseFloat(meta.denoise);
    if (!isNaN(v)) { generation.denoise = v; applied = true; }
  }
  if (seed && applySeed(meta)) applied = true;
  return applied;
}

// Only reached by the explicit drop onto the Dimensions section. The whole-
// image import and the NovelAI settings pass leave the resolution alone: it is
// the user's setting, and an imported image is fitted to it rather than the
// other way round.
function applyDimensions(meta: Record<string, string>): boolean {
  if (!meta.size) return false;
  const match = meta.size.match(/^(\d+)x(\d+)$/);
  if (!match) return false;
  const w = parseInt(match[1], 10);
  const h = parseInt(match[2], 10);
  if (isNaN(w) || isNaN(h)) return false;
  generation.width = w;
  generation.height = h;
  return true;
}

function applyModel(meta: Record<string, string>): boolean {
  // A video's `model` is the H3 DiT and its `loras` are H3 LoRAs: neither
  // belongs in the image model's fields, so they go to the video LoRA stack.
  if (meta.mode === "video") {
    if (!meta.loras) return false;
    generation.videoLoras = parseLoraField(meta.loras).map((l) => ({
      name: l.name,
      strength_model: l.model ?? 1.0,
      strength_clip: l.model ?? 1.0,
      enabled: true,
    }));
    return generation.videoLoras.length > 0;
  }
  let applied = false;
  if (meta.model) {
    const matched = matchInstalledModel(meta.model, models.checkpoints);
    generation.checkpoint = matched;
    if (!isNovelAiMeta(meta)) {
      void generation.fetchAndApplyModelMetadata("checkpoints", matched, { applyPreset: false });
    }
    applied = true;
  }
  if (meta.vae) { generation.vae = meta.vae; applied = true; }
  if (meta.loras) {
    try {
      const raw = meta.loras.trim();
      if (raw.startsWith("[")) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed)) {
          generation.loras = parsed
            .map((l: unknown) => {
              if (typeof l === "string") {
                const name = l.trim();
                return {
                  name: name ? matchInstalledModel(name, models.loras) : "",
                  strength_model: 1.0,
                  strength_clip: 1.0,
                  enabled: true,
                };
              }
              const obj = l && typeof l === "object" ? (l as Record<string, unknown>) : {};
              const rawName = typeof obj.name === "string" ? obj.name.trim() : "";
              const modelWeight = Number(obj.strength_model);
              const clipWeight = Number(obj.strength_clip);
              const strengthModel =
                obj.strength_model !== undefined && obj.strength_model !== null && Number.isFinite(modelWeight)
                  ? modelWeight
                  : 1.0;
              const strengthClip =
                obj.strength_clip !== undefined && obj.strength_clip !== null && Number.isFinite(clipWeight)
                  ? clipWeight
                  : strengthModel;
              return {
                name: rawName ? matchInstalledModel(rawName, models.loras) : "",
                strength_model: strengthModel,
                strength_clip: strengthClip,
                enabled: true,
              };
            })
            .filter((entry) => entry.name !== "");
          applied = true;
        }
      } else if (raw) {
        const entries = raw.split(",").map((s) => s.trim()).filter(Boolean);
        generation.loras = entries.map((entry) => {
          const [name, str] = entry.split(":");
          const strength = parseFloat(str) || 1.0;
          return {
            name: matchInstalledModel(name.trim(), models.loras),
            strength_model: strength,
            strength_clip: strength,
            enabled: true,
          };
        });
        applied = true;
      }
    } catch {
      // Ignore parse errors for loras
    }
  }
  return applied;
}

function applyUpscale(meta: Record<string, string>): boolean {
  if (meta.upscale_model === "NovelAI Enhance") {
    generation.upscaleEnabled = true;
    generation.upscaleMethod = NOVELAI_ENHANCE_UPSCALE_METHOD;
    const patch: Partial<NovelAiSettings["enhance"]> = {};
    if (isEnhanceScaleChoice(meta.upscale_scale)) {
      patch.scale = meta.upscale_scale;
    }
    const useAdvanced = meta.mooshie_novelai_enhance_advanced === "true";
    patch.use_advanced = useAdvanced;
    if (meta.mooshie_novelai_enhance_magnitude !== undefined) {
      const mag = parseFloat(meta.mooshie_novelai_enhance_magnitude);
      if (Number.isFinite(mag)) patch.magnitude = clampMagnitude(mag);
    }
    if (meta.upscale_denoise !== undefined) {
      const str = parseFloat(meta.upscale_denoise);
      if (Number.isFinite(str)) patch.strength = clampEnhanceStrength(str);
    }
    if (meta.mooshie_novelai_enhance_noise !== undefined) {
      const noise = parseFloat(meta.mooshie_novelai_enhance_noise);
      if (Number.isFinite(noise)) patch.noise = clampEnhanceNoise(noise);
    }
    generation.updateNovelAiEnhance(patch);
    return true;
  }

  let applied = false;
  
  if (meta.upscale_model) { 
    generation.upscaleModel = meta.upscale_model; 
    applied = true;
    
    // Auto-detect scale from model name (e.g., "OmniSR_X4_DIV2K" → 4x)
    const match = meta.upscale_model.match(/_X(\d+)[_\.]/i) || meta.upscale_model.match(/[_-](\d+)x[_\.]/i);
    if (match) {
      generation.upscaleScale = parseInt(match[1], 10);
    }
  }
  
  if (meta.upscale_scale) {
    const v = parseFloat(meta.upscale_scale);
    if (!isNaN(v)) { generation.upscaleScale = v; applied = true; }
  }
  if (meta.upscale_denoise) {
    const v = parseFloat(meta.upscale_denoise);
    if (!isNaN(v)) { generation.upscaleDenoise = v; applied = true; }
  }
  return applied;
}

/** Apply metadata for a specific section. Returns true if any values were applied. */
export function applyMetadataToSection(
  meta: Record<string, string>,
  sectionId: DroppableSectionId
): boolean {
  switch (sectionId) {
    case "prompts": return applyPrompts(meta);
    case "sampler": return applySampler(meta);
    case "dimensions": return applyDimensions(meta);
    case "model": return applyModel(meta);
    case "upscaleHistory": return applyUpscale(meta);
    case "facefix": return false;
  }
}

/** Apply all applicable metadata. Returns list of section names that were applied. */
export function applyAllMetadata(meta: Record<string, string>): string[] {
  const prevCheckpoint = generation.checkpoint;
  const importedFamily: ModelFamily | undefined =
    meta.model && !isNovelAiMeta(meta) && meta.mode !== "video"
      ? (() => {
          const matched = matchInstalledModel(meta.model, models.checkpoints);
          return matched === prevCheckpoint && generation.modelFamily !== "unknown"
            ? generation.modelFamily
            : inferQualityFamilyFromModelName(matched);
        })()
      : undefined;

  const applied: string[] = [];
  if (applyModel(meta)) applied.push("model");
  if (applyPrompts(meta, importedFamily)) applied.push("prompts");
  if (applySampler(meta)) applied.push("sampler");
  if (applyUpscale(meta)) applied.push("upscale");
  return applied;
}

/**
 * Point the panel at the model that made the image.
 *
 * Coming from a local checkpoint this has to go through `selectNovelAiModel`,
 * which clears the split-model and LoRA state a local checkpoint leaves behind.
 * That also resets steps and CFG to NovelAI's defaults, so it runs before the
 * rest of the import and the image's own values land on top.
 */
function applyNovelAiModel(meta: Record<string, string>): boolean {
  const model = meta.model;
  if (!model || !isNovelAiModel(model)) return false;
  if (generation.checkpoint === model) return false;
  if (isNovelAiModel(generation.checkpoint)) {
    generation.checkpoint = model;
  } else {
    generation.selectNovelAiModel(model);
  }
  return true;
}

/**
 * Apply exactly what the import dialog's checkboxes asked for.
 *
 * Returns the list of section names that changed, for the confirmation toast.
 * The order matters: the model switch resets steps and CFG, so it goes first,
 * and characters are written after the settings patch that would otherwise
 * carry its own copy of them.
 */
export function applyNovelAiSelection(
  meta: Record<string, string>,
  selection: NovelAiImportSelection,
): string[] {
  const applied: string[] = [];

  if (selection.settings) {
    let settingsApplied = applyNovelAiModel(meta);
    // Characters and the seed are their own checkboxes, so they are held back
    // from the settings pass whatever it would otherwise have written.
    if (applySampler(meta, { seed: false, characters: false })) settingsApplied = true;
    if (settingsApplied) applied.push("settings");
  }

  // Clearing runs first so ticking it alongside Append still ends up as a
  // replace rather than an append onto stale characters.
  let charactersChanged = false;
  if (selection.clearCharacters && clearNovelAiCharacters()) charactersChanged = true;
  if (selection.characters && applyNovelAiCharacters(meta, selection.appendCharacters)) {
    charactersChanged = true;
  }
  if (charactersChanged) applied.push("characters");
  const posResult = selection.prompt ? applyPositivePrompt(meta, selection.clean) : null;
  if (posResult?.applied) applied.push("prompt");
  const negResult = selection.undesired ? applyNegativePrompt(meta, selection.clean) : null;
  if (negResult?.applied) applied.push("undesired");

  if (!selection.clean) {
    // An un-clean import keeps NovelAI's quality stack and preset text exactly
    // as the image carries them, so the toggles that would append a second copy
    // go off for it.
    const patch: Partial<NovelAiSettings> = {};
    if (selection.prompt && meta.positive_prompt !== undefined) patch.quality_toggle = false;
    if (selection.undesired && meta.negative_prompt !== undefined) patch.uc_preset = 3;
    if (Object.keys(patch).length > 0) generation.updateNovelAiSettings(patch);
  } else {
    // When importing prompt/UC cleanly without Settings (or when the image had
    // no tag_hint_* fields), keep the toggles in sync with what was stripped
    // or explicitly off so regeneration matches the source image.
    const patch: Partial<NovelAiSettings> = {};
    if (selection.prompt && meta.positive_prompt !== undefined) {
      const hasExplicitQt = meta.mooshie_novelai_quality_toggle !== undefined;
      if (!selection.settings || !hasExplicitQt) {
        if (posResult?.matchedQuality) {
          patch.quality_toggle = true;
          patch.quality_preset = posResult.matchedQuality.preset;
        } else if (meta.mooshie_novelai_quality_toggle === "false") {
          patch.quality_toggle = false;
        }
      }
    }
    if (selection.undesired && meta.negative_prompt !== undefined) {
      const hasExplicitUc = meta.mooshie_novelai_uc_preset !== undefined;
      if (!selection.settings || !hasExplicitUc) {
        if (negResult && negResult.matchedUcPreset !== null) {
          patch.uc_preset = negResult.matchedUcPreset;
        } else if (meta.mooshie_novelai_uc_preset === "3") {
          patch.uc_preset = 3;
        }
      }
    }
    if (Object.keys(patch).length > 0) generation.updateNovelAiSettings(patch);
  }
  if (selection.seed && applySeed(meta)) applied.push("seed");

  if (applied.length > 0) generation.saveSettings();
  return applied;
}

/**
 * Switch to a model that supports the requested reference system.
 *
 * V5 supports Precise Reference but not Vibe Transfer, so picking Vibe Transfer
 * on V5 moves to V4.5 Full while Precise Reference moves non-supporting models
 * to V5 Full. A model that already supports the feature is left alone. Returns
 * the new model's label when switched, or null when left unchanged.
 */
export function ensureNovelAiReferenceModel(kind: "vibe" | "precise"): string | null {
  const supported =
    kind === "vibe"
      ? generation.supportsNovelAiVibeTransfer
      : generation.supportsNovelAiPreciseReference;
  if (supported) return null;
  const target =
    kind === "precise"
      ? NOVELAI_PRECISE_REFERENCE_FALLBACK_MODEL
      : NOVELAI_REFERENCE_FALLBACK_MODEL;
  if (isNovelAiModel(generation.checkpoint)) {
    generation.checkpoint = target;
    generation.saveSettings();
  } else {
    generation.selectNovelAiModel(target);
  }
  return findNovelAiModel(target)?.label ?? target;
}

/** Extract PNG bytes from a File or DataTransferItem. */
async function fileToPngBytes(file: File): Promise<number[]> {
  const buffer = await file.arrayBuffer();
  return Array.from(new Uint8Array(buffer));
}

function isImageFile(file: File): boolean {
  if (file.type && file.type.startsWith("image/")) return true;
  // mp4 and avif carry generation parameters too, and neither reports an
  // image/* MIME type: mp4 is video/mp4 and avif is often reported as empty.
  return /\.(png|jpe?g|webp|bmp|gif|mp4|avif)$/i.test(file.name);
}

/** Extract image file from a DragEvent's dataTransfer. */
function getImageFile(dt: DataTransfer): File | null {
  for (const file of Array.from(dt.files)) {
    if (isImageFile(file)) return file;
  }

  for (const item of Array.from(dt.items || [])) {
    if (item.kind !== "file") continue;
    const file = item.getAsFile();
    if (file && isImageFile(file)) return file;
  }
  return null;
}

/** Extract image file from a ClipboardEvent's clipboardData. */
function getClipboardImageFile(e: ClipboardEvent): File | null {
  if (!e.clipboardData) return null;
  for (const item of Array.from(e.clipboardData.items)) {
    if (item.type.startsWith("image/")) {
      const file = item.getAsFile();
      if (file) return file;
    }
  }
  return null;
}

/**
 * Handle a metadata import from a dropped/pasted image file.
 * @param file The image file
 * @param target "all" for preview area, or a DroppableSectionId
 */
export async function handleMetadataImport(
  file: File,
  target: DroppableSectionId | "all"
): Promise<void> {
  try {
    if (isBrowserMode) {
      // Client-side: read metadata directly from the file without server round-trip
      const buf = await file.arrayBuffer();
      const meta = await readPngMetadataClientSide(buf);
      applyParsedMetadata(meta, target, { kind: "file", file });
    } else {
      const bytes = await fileToPngBytes(file);
      await handleMetadataImportBytes(bytes, target, { kind: "file", file });
    }
  } catch (err) {
    console.error("Metadata import failed:", err);
    gallery.showToast(locale.t("metadata.toast.read_failed"), "error");
  }
}

/**
 * Apply parsed metadata to the appropriate section(s) and show toast feedback.
 *
 * A NovelAI image is the one exception: nothing is applied, and the import
 * dialog opens instead so the user picks what to take. Section targeting is
 * dropped along with it, because the dialog covers every section a drop could
 * have aimed at.
 */
/** Key Rust adds to metadata it recovered for a stripped image. */
const RECOVERED_KEY = "mooshie_recovered";

function applyParsedMetadata(
  meta: Record<string, string> | null,
  target: DroppableSectionId | "all",
  source: NovelAiImportSource
): void {
  if (!meta || Object.keys(meta).length === 0) {
    gallery.showToast(locale.t("metadata.toast.no_metadata"), "info");
    return;
  }

  // The file had no metadata of its own; Rust found its gallery original by
  // watermark or fingerprint (src-tauri/src/watermark).
  const recovered = meta[RECOVERED_KEY];
  if (recovered !== undefined) {
    meta = { ...meta };
    delete meta[RECOVERED_KEY];
    if (recovered === "watermark_foreign" || Object.keys(meta).length === 0) {
      gallery.showToast(locale.t("metadata.toast.made_with_mooshieui"), "info");
      return;
    }
  }

  if (isNovelAiMetadata(meta)) {
    novelaiImport.open(meta, source);
    return;
  }

  if (target === "all") {
    const applied = applyAllMetadata(meta);
    if (applied.length > 0) {
      const key =
        recovered === "watermark"
          ? "metadata.toast.recovered_watermark"
          : recovered === "fingerprint"
            ? "metadata.toast.recovered_fingerprint"
            : "metadata.toast.applied_all";
      gallery.showToast(locale.t(key, { fields: applied.join(", ") }), "success");
      generation.saveSettings();
    } else {
      gallery.showToast(locale.t("metadata.toast.no_applicable"), "info");
    }
  } else {
    const applied = applyMetadataToSection(meta, target);
    if (applied) {
      gallery.showToast(locale.t("metadata.toast.applied_section", { section: sectionLabel(target) }), "success");
      generation.saveSettings();
    } else {
      gallery.showToast(locale.t("metadata.toast.no_section", { section: sectionLabel(target) }), "info");
    }
  }
}

/**
 * Handle a metadata import from raw image bytes (e.g. from Tauri file read).
 * @param bytes The image file bytes as number[]
 * @param target "all" for preview area, or a DroppableSectionId
 */
export async function handleMetadataImportBytes(
  bytes: number[],
  target: DroppableSectionId | "all",
  source?: NovelAiImportSource
): Promise<void> {
  gallery.showToast(locale.t("metadata.toast.reading"), "info");
  try {
    const meta = await readImageMetadataBytes(bytes);
    applyParsedMetadata(meta, target, source ?? { kind: "bytes", bytes, filename: "image.png" });
  } catch (err) {
    console.error("Metadata import failed:", err);
    gallery.showToast(locale.t("metadata.toast.read_failed"), "error");
  }
}

/**
 * Handle a metadata import from an OS file path (native drops).
 * Sends only the path string over IPC — Rust reads the file directly from disk.
 */
export async function handleMetadataImportPath(
  filePath: string,
  target: DroppableSectionId | "all"
): Promise<void> {
  gallery.showToast(locale.t("metadata.toast.reading"), "info");
  try {
    const meta = await readImageMetadataPath(filePath);
    applyParsedMetadata(meta, target, { kind: "path", path: filePath });
  } catch (err) {
    console.error("Metadata import failed:", err);
    gallery.showToast(locale.t("metadata.toast.read_failed"), "error");
  }
}

export { getImageFile, getClipboardImageFile };
