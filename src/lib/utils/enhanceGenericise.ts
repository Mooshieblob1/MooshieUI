/**
 * Prompt genericisation for Enhance (NovelAI V5 and general image models).
 *
 * Strips character-specific identity, appearance, and outfit details while
 * keeping scene composition, pose, expression, lighting, camera framing,
 * art style, artists, and lettering intact so users can swap Precise
 * References without rewriting prompts for each character.
 *
 * Leaf util with zero store imports so unit tests can bundle and run it in Node.
 */

import { naiVocabularyBlock } from "./contentSafety.js";
import type { ContentRating } from "./contentSafety.js";
import { CHAT_CLAUSE } from "./enhanceChat.js";
import { naiKeptArtistsDirective } from "./naiArtists.js";
import { naiLanguageDirective } from "./naiLanguage.js";
import type { NaiLanguage } from "./naiLanguage.js";
import { NAI_VARIANT_BUDGET } from "./naiPrompt.js";
import type { NaiExistingPrompt, NaiVariant } from "./naiPrompt.js";

export interface GenericiseCurrentPrompt {
  base: string;
  uc: string;
  characters: string[];
  characterUcs: string[];
}

export interface GenericiseExchangeLike {
  at: number;
  prompt: string;
  applied?: boolean;
  hasLiveMeta?: boolean;
}

export type GenericiseSource =
  | { kind: "answer"; prompt: string }
  | { kind: "current" }
  | { kind: "references"; includeCurrent: boolean }
  | { kind: "input"; text: string };

export type GeneralGenericiseStyle = "tags" | "anima" | "prose";

export interface NaiGenericiseSystemContext {
  variant: NaiVariant;
  ucPreset: number;
  language: NaiLanguage;
  rating?: ContentRating;
  minorRule?: boolean;
  keptArtists?: string[];
  references: string[];
  structuredJson?: boolean;
  chat?: boolean;
}

export interface NaiGenericiseUserInput {
  existing: NaiExistingPrompt | null;
  rawText?: string;
  extraNote?: string;
  references: string[];
  structuredJson?: boolean;
}

export interface GeneralGenericiseContext {
  style: GeneralGenericiseStyle;
  family: string;
  references: string[];
  chat?: boolean;
}

export interface GeneralGenericiseUserInput {
  sourcePrompt: string | null;
  extraNote?: string;
  references: string[];
}

const UC_PRESET_NAMES: Record<number, string> = {
  0: "Heavy",
  1: "Light",
  2: "Human Focus",
  3: "None",
  4: "Furry Focus",
};

const REFERENCE_RULES = (references: string[]): string => {
  if (references.length === 0) return "";
  const n = references.length;
  return `REFERENCE IMAGES
- ${n} reference image${n === 1 ? " is" : "s are"} attached. Extract ONLY the scene, composition, framing, camera angle, pose, expression, interaction, props, lighting, background, and overall medium/style.
- Deliberately ignore and leave out any depicted character's hair colour/style, eye colour, skin tone, body identity features (ears, tails, wings, horns, scars), clothing, outfit, footwear, and identity.
- Describe subjects generically by count/gender (1girl, 1boy, 2girls, etc.) and placement so any Precise Reference character can drop cleanly into the scene.
- Never mention "the image" or "the reference" in the output prompt.`;
};

const CORE_REMOVE_KEEP_RULES = `WHAT TO REMOVE (unless the user's extra note explicitly asks to keep an item)
- All character names, OC names, and series/copyright/fandom tags in both tag lines and prose. Replace named people in prose with neutral wording matching the cast (such as a girl, the girl, she, the boy, or the girl on the left).
- All hair colour, hair length, and hairstyle tags or prose (keep only generic wind or wetness motion if tied to scene weather, without hair colour, length, or style).
- All eye colour, iris/pupil details, heterochromia, and fixed facial identity marks (freckles, beauty marks, scars, character-signature eyewear).
- All skin tone, character-specific body proportions/build, and species or character identity traits (animal ears, tails, horns, wings, halos, tattoos, fangs, prosthetics).
- All character-specific clothing, outfits, uniforms, costumes, legwear, footwear, headwear, jewellery, and signature character accessories.
- In multi-character BASE prose, distinguish characters by frame position, pose, or action (such as "the girl on the left") instead of hair or clothes.

WHAT TO KEEP
- Subject count and broad slot tags (1girl, solo, 2girls, 1boy, 1other, and leading girl, boy, or other inside each character box).
- Facial expressions, emotion, and gaze (smile, blush, tears, looking at viewer, looking at another, closed eyes).
- Pose, gesture, posture, actions, held scene props, and character interactions (hugging, holding hands, fighting, sitting, leaning).
- Camera angle, shot and framing, composition, depth of field, and spatial layout (behind table, table in foreground, Dutch angle).
- Setting, background, environment objects, time of day, weather, lighting, atmosphere, and mood.
- Art style, medium, artist tags (with their exact weights), V5 utility tokens, and any rendered Text: lettering verbatim.`;

/** True when the live generation prompt boxes contain prompt text to genericise. */
export function hasCurrentPromptContent(
  flow: "nai" | "general",
  current: GenericiseCurrentPrompt,
): boolean {
  if (current.base.trim() !== "") return true;
  return flow === "nai" && current.characters.some((c) => c.trim() !== "");
}

/**
 * Decide which source the Genericise action should strip and rewrite:
 * explicit answer button > attached references > ticked current prompt >
 * typed composer prompt > newest unapplied chat answer > current prompt >
 * newest chat answer.
 */
export function resolveGenericiseSource(opts: {
  flow: "nai" | "general";
  explicitAnswerPrompt?: string | null;
  referenceCount: number;
  includeExisting: boolean;
  current: GenericiseCurrentPrompt;
  latestPromptExchange: GenericiseExchangeLike | null;
  composerInput: string;
}): GenericiseSource | null {
  if (opts.explicitAnswerPrompt?.trim()) {
    return { kind: "answer", prompt: opts.explicitAnswerPrompt };
  }
  const hasCurrent = hasCurrentPromptContent(opts.flow, opts.current);
  if (opts.referenceCount > 0) {
    return { kind: "references", includeCurrent: opts.includeExisting && hasCurrent };
  }
  if (opts.includeExisting && hasCurrent) {
    return { kind: "current" };
  }
  const typed = opts.composerInput.trim();
  if (typed) {
    return { kind: "input", text: typed };
  }
  const latest = opts.latestPromptExchange;
  if (latest && latest.prompt.trim() && latest.hasLiveMeta === true && !latest.applied) {
    return { kind: "answer", prompt: latest.prompt };
  }
  if (hasCurrent) {
    return { kind: "current" };
  }
  if (latest && latest.prompt.trim()) {
    return { kind: "answer", prompt: latest.prompt };
  }
  return null;
}

/**
 * Re-attach the original `Text:` block if a genericise rewrite dropped it.
 */
export function preserveNaiTextBlock(sourceBase: string, outputBase: string): string {
  const match = (sourceBase ?? "").match(/(?:^|\n)[ \t]*(Text[ \t]*:[\s\S]*)$/i);
  if (!match) return outputBase;
  if (/^\s*Text\s*:/im.test(outputBase)) return outputBase;
  const textBlock = match[1].trimStart();
  const cleanOutput = (outputBase ?? "").trim();
  return cleanOutput ? `${cleanOutput}\n\n${textBlock}` : textBlock;
}

function formatReferenceManifest(references: string[]): string {
  if (references.length === 0) return "";
  const listed = references
    .map((label, i) => {
      const name = label.trim();
      return name ? `image ${i + 1} (${name})` : `image ${i + 1}`;
    })
    .join(", ");
  const n = references.length;
  return `\n\n${n} reference image${n === 1 ? "" : "s"} attached, in this order: ${listed}.`;
}

function formatNaiFields(existing: NaiExistingPrompt): string {
  const mark = (text: string) => text.trim() || "(empty)";
  const boxes = existing.characters
    .map((box, i) => {
      const uc = existing.characterUcs?.[i]?.trim();
      return `CHAR ${i + 1}:\n${mark(box)}${uc ? `\n\nCHAR ${i + 1} UC:\n${uc}` : ""}`;
    })
    .join("\n\n");
  return `BASE:\n${mark(existing.base)}\n\nUC:\n${mark(existing.uc)}${boxes ? `\n\n${boxes}` : ""}`;
}

/** System prompt for genericising a NovelAI Diffusion V5 prompt for Precise Reference swapping. */
export function naiGenericiseSystemPrompt(ctx: NaiGenericiseSystemContext): string {
  const variantLabel = ctx.variant === "curated" ? "V5 Curated" : "V5 Full";
  const budget = NAI_VARIANT_BUDGET[ctx.variant];
  const presetName = UC_PRESET_NAMES[ctx.ucPreset] ?? "default";
  const proseGuidance =
    ctx.variant === "curated"
      ? "Keep the BASE natural language body concise (1-3 sentences)."
      : "Keep the BASE natural language body rich for scene light, composition, and action.";

  const ucRule =
    ctx.ucPreset === 3
      ? "UC preset is None: keep non-character scene/composition negatives if needed, skip quality boilerplate (worst quality, lowres, jpeg artifacts), and strip all character names, hair/eye/body negatives, and garment/opposite-outfit negatives."
      : `UC preset is ${presetName}: keep custom scene/framing/text negatives if needed, never repeat preset boilerplate, and strip all character names, displaced-canon hair/eye/body negatives, and garment/opposite-outfit negatives (leave UC and CHAR n UC empty when only character or outfit negatives remain).`;

  const v5FormatRules = `NOVELAI V5 GENERICISATION RULES
- Your job is to turn the user's prompt (and any attached reference images) into a character-generic NovelAI V5 scene template ready for swapping Precise Reference characters without character bleed.
- Unlike an ordinary edit, you MUST generalize named subjects away and remove character appearance and clothing traits.
- V5 format: BASE opens with a comma-separated Danbooru tag line (count tags, complexity such as high complexity or ultra complexity, framing/shot, location/time, artists, misc scene/style tags), then a blank line, then natural-language prose for camera, layout, action, lighting, and mood, plus any Text: block last.
- Character counts (1girl, 2girls, 1boy, 1other, solo) belong in BASE only, never inside CHAR n.
- If the input has CHAR blocks, return the exact same number of CHAR blocks in the same order. Each CHAR block starts with bare girl, boy, or other (never 1girl or Character 1), and keeps only expression, gaze, pose, action, interaction tags (source#action, target#action, mutual#action), and frame placement (on the left, on the right, in the center). Never invent extra CHAR blocks for a single-subject prompt that had none.
- Never write quality filler (masterpiece, best quality, amazing quality, great quality, very aesthetic, aesthetic, absurdres, high quality, beautiful detailed eyes, no text).
- ${ucRule}
- Never use em dashes or en dashes anywhere. Use ASCII hyphens, commas, colons, or periods. Close every weight span (::) and put digit-ending artist names (such as as109) first inside any numeric span.
- Variant target: ${variantLabel} (stay within ~${budget} tokens total). ${proseGuidance}`;

  const outputContract = ctx.structuredJson
    ? `OUTPUT FORMAT (JSON ONLY)
Return one valid JSON object and nothing else (no markdown fences, no preamble):
{
  "base_tags": "count, complexity, framing, setting, artists, scene tags",
  "base_prose": "Generic natural language scene description.",
  "text": "",
  "uc": "",
  "characters": [{ "prompt": "girl, expression, gaze, pose, side", "uc": "" }],
  "note": "",
  "reply": ""
}
Rules:
- Omit entries in "characters" (use []) only when the input had no character boxes and none are needed.
- Leave "uc" and per-character "uc" as "" when empty. Preserve any Text: lettering in "text".
- ${ctx.chat ? 'Put a brief 1-2 sentence summary in "reply" (in the user\'s language).' : 'Leave "reply" as "".'}`
    : `OUTPUT FORMAT
Answer with labelled fields and nothing else (no markdown fences):
BASE:
<generic tag line>

<generic natural language prose>

UC:
<scene negatives only, or empty>

CHAR 1:
<girl/boy/other, expression, pose, interaction, placement>

CHAR 1 UC:
<leave empty or omit unless non-character scene UC applies>${ctx.chat ? `\n\n${CHAT_CLAUSE}` : ""}`;

  return [
    v5FormatRules,
    CORE_REMOVE_KEEP_RULES,
    naiVocabularyBlock(ctx.rating ?? "sfw", ctx.minorRule ?? true),
    naiKeptArtistsDirective(ctx.keptArtists),
    REFERENCE_RULES(ctx.references),
    naiLanguageDirective(ctx.language),
    outputContract,
  ]
    .filter((block) => block !== "")
    .join("\n\n");
}

/** User prompt for genericising a NovelAI V5 prompt, raw text, or attached reference images. */
export function naiGenericiseUserPrompt(input: NaiGenericiseUserInput): string {
  const note = input.extraNote?.trim();
  const noteBlock = note
    ? `\n\nAdditional user note (honour this if it asks to keep or adjust something specific):\n${note}`
    : "";
  const refs = formatReferenceManifest(input.references);
  const contractReminder = input.structuredJson
    ? 'Return the genericised prompt in the JSON output format. Leave empty fields as "" rather than writing placeholders like "(empty)", "none", or "N/A".'
    : 'Return the genericised prompt in the labelled BASE / UC / CHAR output format. Never echo "(empty)" or write placeholders like "none" or "N/A" in any field; leave empty fields blank.';

  if (input.existing) {
    return `Genericise this NovelAI V5 prompt so any Precise Reference character can be swapped in cleanly. Strip character names, series tags, hair/eyes/body traits, and outfits while keeping scene, pose, expression, camera, lighting, background, style, artists, and Text: intact. ${contractReminder}

${formatNaiFields(input.existing)}${noteBlock}${refs}`;
  }

  if (input.rawText?.trim()) {
    return `Genericise this prompt idea into a character-generic NovelAI V5 prompt so any Precise Reference character can be swapped in cleanly. Strip character names, series tags, hair/eyes/body traits, and outfits while keeping scene, pose, expression, camera, lighting, background, and style intact. ${contractReminder}

${input.rawText.trim()}${noteBlock}${refs}`;
  }

  return `Create a character-generic NovelAI V5 scene prompt from the attached reference image(s), stripping character identity, hair, eyes, body traits, and outfits while keeping pose, expression, framing, camera, lighting, background, and style intact. ${contractReminder}${noteBlock}${refs}`;
}

/** System prompt for genericising a non-V5 image prompt (Danbooru tags, Anima, or prose). */
export function generalGenericiseSystemPrompt(ctx: GeneralGenericiseContext): string {
  const familyLabel = ctx.family.trim() || "image";
  const formatRule =
    ctx.style === "tags"
      ? `FORMAT (${familyLabel} - Danbooru tags)
- Output ONLY a comma-separated list of lowercase Danbooru tags. No prose sentences, no headings, no quotes, no explanations.
- Keep existing weight syntax ((tag:1.2), {tag}, 1.2::tag::), artist tags, and <lora:...> tags intact unless they are character LoRAs/triggers.`
      : ctx.style === "anima"
        ? `FORMAT (Anima - tags plus one sentence)
- Put generic tags first as one comma-separated section, then finish with one grammatically complete natural-language sentence on the same single line describing scene layout, action, lighting, and mood.
- Keep @artist tags intact. No headings, no labels like 'tags:', no em dashes.`
        : `FORMAT (${familyLabel} - natural language prose)
- Output flowing, grammatically complete English sentences in a single paragraph, describing subject count/type, expression, pose, camera framing, setting, lighting, mood, and art style cleanly without character-specific appearance or clothing.
- No tag lists, no headings, no labels like 'prompt:', no quotes, no em dashes or en dashes.`;

  return [
    `You are rewriting an image prompt (or reading reference images) into a character-generic template for swapping reference characters cleanly on ${familyLabel}.`,
    `Strip character names, series names, hair/eyes/skin/body traits, and outfits while keeping scene, pose, expression, composition, lighting, background, and style intact.`,
    CORE_REMOVE_KEEP_RULES,
    formatRule,
    REFERENCE_RULES(ctx.references),
    ctx.chat ? CHAT_CLAUSE : "",
  ]
    .filter((block) => block !== "")
    .join("\n\n");
}

/** User prompt for genericising a non-V5 image prompt or attached reference images. */
export function generalGenericiseUserPrompt(input: GeneralGenericiseUserInput): string {
  const note = input.extraNote?.trim();
  const noteBlock = note
    ? `\n\nAdditional user note (honour this if it asks to keep or adjust something specific):\n${note}`
    : "";
  const refs = formatReferenceManifest(input.references);

  if (input.sourcePrompt?.trim()) {
    return `Genericise this prompt by removing character identity, appearance, and clothing while keeping the scene, pose, expression, camera, lighting, background, and style:

Current prompt:
${input.sourcePrompt.trim()}${noteBlock}${refs}`;
  }

  return `Create a character-generic prompt from the attached reference image(s), describing only pose, expression, camera framing, lighting, background, and style without character identity, hair, eyes, body traits, or clothing.${noteBlock}${refs}`;
}
