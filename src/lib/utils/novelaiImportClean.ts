/**
 * Lossless NovelAI prompt and UC cleaning for metadata import.
 *
 * Unlike local SDXL/Anima/Illustrious prompts, NovelAI prompts can contain
 * multi-line hybrid prose, `Text:` lettering blocks, and user-written quality
 * tags (`masterpiece`, `aesthetic`, etc.). Global comma-splitting/filtering
 * destroys layout and deletes user tags. These helpers only strip exact NovelAI
 * quality-tag suffixes from the prompt head and exact NovelAI UC preset
 * prefixes (+ optional leading `nsfw` guard) from the negative prompt.
 *
 * Leaf util: no store imports.
 */

export interface CleanQualityResult {
  prompt: string;
  matchedQuality: { toggle: true; preset: number } | null;
}

export interface CleanUcResult {
  negative: string;
  matchedUcPreset: number | null;
}

interface QualityCandidate {
  text: string;
  preset: number;
  models?: readonly string[];
  hasNoText: boolean;
}

const QUALITY_CANDIDATES: readonly QualityCandidate[] = [
  // V4.5 Curated (live novelai.net)
  {
    text: "very aesthetic, masterpiece, no text, -0.8::feet::, rating:general",
    preset: 0,
    models: ["nai-diffusion-4-5-curated", "nai-diffusion-4-5-curated-inpainting"],
    hasNoText: true,
  },
  // V4.5 Curated (without `no text`)
  {
    text: "very aesthetic, masterpiece, -0.8::feet::, rating:general",
    preset: 0,
    models: ["nai-diffusion-4-5-curated", "nai-diffusion-4-5-curated-inpainting"],
    hasNoText: false,
  },
  // V4.5 Curated (legacy MooshieUI)
  {
    text: "location, masterpiece, no text, -0.8::feet::, rating:general",
    preset: 0,
    models: ["nai-diffusion-4-5-curated", "nai-diffusion-4-5-curated-inpainting"],
    hasNoText: true,
  },
  // V4.5 Curated (legacy MooshieUI without `no text`)
  {
    text: "location, masterpiece, -0.8::feet::, rating:general",
    preset: 0,
    models: ["nai-diffusion-4-5-curated", "nai-diffusion-4-5-curated-inpainting"],
    hasNoText: false,
  },
  // V4.5 Full (legacy MooshieUI/docs)
  {
    text: "location, very aesthetic, masterpiece, no text",
    preset: 0,
    models: ["nai-diffusion-4-5-full", "nai-diffusion-4-5-full-inpainting"],
    hasNoText: true,
  },
  {
    text: "location, very aesthetic, masterpiece",
    preset: 0,
    models: ["nai-diffusion-4-5-full", "nai-diffusion-4-5-full-inpainting"],
    hasNoText: false,
  },
  // V4 Curated
  {
    text: "rating:general, best quality, very aesthetic, absurdres",
    preset: 0,
    models: ["nai-diffusion-4-curated-preview", "nai-diffusion-4-curated-inpainting"],
    hasNoText: false,
  },
  // V4 Full
  {
    text: "no text, best quality, very aesthetic, absurdres",
    preset: 0,
    models: ["nai-diffusion-4-full", "nai-diffusion-4-full-inpainting"],
    hasNoText: true,
  },
  {
    text: "best quality, very aesthetic, absurdres",
    preset: 0,
    models: ["nai-diffusion-4-full", "nai-diffusion-4-full-inpainting"],
    hasNoText: false,
  },
  // V5 Light
  {
    text: "very aesthetic, amazing quality, no text",
    preset: 1,
    models: ["nai-diffusion-5-full", "nai-diffusion-5-curated"],
    hasNoText: true,
  },
  {
    text: "very aesthetic, amazing quality",
    preset: 1,
    models: ["nai-diffusion-5-full", "nai-diffusion-5-curated"],
    hasNoText: false,
  },
  // V5 & V4.5 Full Standard
  {
    text: "very aesthetic, masterpiece, no text",
    preset: 0,
    models: [
      "nai-diffusion-5-full",
      "nai-diffusion-5-curated",
      "nai-diffusion-4-5-full",
      "nai-diffusion-4-5-full-inpainting",
    ],
    hasNoText: true,
  },
  {
    text: "very aesthetic, masterpiece",
    preset: 0,
    models: [
      "nai-diffusion-5-full",
      "nai-diffusion-5-curated",
      "nai-diffusion-4-5-full",
      "nai-diffusion-4-5-full-inpainting",
    ],
    hasNoText: false,
  },
];

interface UcCandidate {
  text: string;
  preset: number; // MooshieUI numbering: 0 Heavy, 1 Light, 2 Human Focus, 4 Furry Focus
  models?: readonly string[];
}

const V5_HEAVY =
  "lowres, artistic error, film grain, scan artifacts, worst quality, bad quality, jpeg artifacts, very displeasing, chromatic aberration, dithering, halftone, screentone, multiple views, logo, too many watermarks, negative space, blank page";
const V5_LIGHT =
  "lowres, bad hands, bad anatomy, artistic error, sepia, white haze, worst quality, very displeasing, jpeg artifacts, 0::ai-generated::";
const V5_HUMAN_FOCUS = `${V5_HEAVY}, @_@, mismatched pupils, glowing eyes, bad anatomy`;
const FURRY_FOCUS =
  "{worst quality}, distracting watermark, unfinished, bad quality, {widescreen}, upscale, {sequence}, {{grandfathered content}}, blurred foreground, chromatic aberration, sketch, everyone, [sketch background], simple, [flat colors], ych (character), outline, multiple scenes, [[horror (theme)]], comic";
const V45_LIGHT =
  "lowres, artistic error, scan artifacts, worst quality, bad quality, jpeg artifacts, multiple views, very displeasing, too many watermarks, negative space, blank page";
const V45_CURATED_HEAVY =
  "blurry, lowres, upscaled, artistic error, film grain, scan artifacts, worst quality, bad quality, jpeg artifacts, very displeasing, chromatic aberration, halftone, multiple views, logo, too many watermarks, negative space, blank page";
const V45_CURATED_LIGHT =
  "blurry, lowres, upscaled, artistic error, scan artifacts, jpeg artifacts, logo, too many watermarks, negative space, blank page";
const V45_CURATED_HUMAN_FOCUS_MOOSHIE = `${V45_CURATED_HEAVY}, @_@, mismatched pupils, glowing eyes, bad anatomy`;
const V45_CURATED_HUMAN_FOCUS_NAI =
  "blurry, lowres, upscaled, artistic error, film grain, scan artifacts, bad anatomy, bad hands, worst quality, bad quality, jpeg artifacts, very displeasing, chromatic aberration, halftone, multiple views, logo, too many watermarks, @_@, mismatched pupils, glowing eyes, negative space, blank page";
const V4_HEAVY =
  "blurry, lowres, error, film grain, scan artifacts, worst quality, bad quality, jpeg artifacts, very displeasing, chromatic aberration, multiple views, logo, too many watermarks, white blank page, blank page";
const V4_LIGHT =
  "blurry, lowres, error, worst quality, bad quality, jpeg artifacts, very displeasing, white blank page, blank page";
const V4_CURATED_HEAVY =
  "blurry, lowres, error, film grain, scan artifacts, worst quality, bad quality, jpeg artifacts, very displeasing, chromatic aberration, logo, dated, signature, multiple views, gigantic breasts, white blank page, blank page";
const V4_CURATED_LIGHT =
  "blurry, lowres, error, worst quality, bad quality, jpeg artifacts, very displeasing, logo, dated, signature, white blank page, blank page";

const UC_CANDIDATES: readonly UcCandidate[] = [
  {
    text: V5_HUMAN_FOCUS,
    preset: 2,
    models: ["nai-diffusion-5-full", "nai-diffusion-5-curated", "nai-diffusion-4-5-full"],
  },
  {
    text: V45_CURATED_HUMAN_FOCUS_MOOSHIE,
    preset: 2,
    models: ["nai-diffusion-4-5-curated", "nai-diffusion-4-5-curated-inpainting"],
  },
  {
    text: V45_CURATED_HUMAN_FOCUS_NAI,
    preset: 2,
    models: ["nai-diffusion-4-5-curated", "nai-diffusion-4-5-curated-inpainting"],
  },
  {
    text: FURRY_FOCUS,
    preset: 4,
    models: [
      "nai-diffusion-5-full",
      "nai-diffusion-5-curated",
      "nai-diffusion-4-5-full",
      "nai-diffusion-4-5-curated",
      "nai-diffusion-4-5-curated-inpainting",
    ],
  },
  {
    text: V5_HEAVY,
    preset: 0,
    models: ["nai-diffusion-5-full", "nai-diffusion-5-curated", "nai-diffusion-4-5-full"],
  },
  {
    text: V45_CURATED_HEAVY,
    preset: 0,
    models: ["nai-diffusion-4-5-curated", "nai-diffusion-4-5-curated-inpainting"],
  },
  {
    text: V4_HEAVY,
    preset: 0,
    models: ["nai-diffusion-4-full"],
  },
  {
    text: V4_CURATED_HEAVY,
    preset: 0,
    models: ["nai-diffusion-4-curated-preview", "nai-diffusion-4-curated-inpainting"],
  },
  {
    text: V45_LIGHT,
    preset: 1,
    models: ["nai-diffusion-4-5-full"],
  },
  {
    text: V5_LIGHT,
    preset: 1,
    models: ["nai-diffusion-5-full", "nai-diffusion-5-curated"],
  },
  {
    text: V45_CURATED_LIGHT,
    preset: 1,
    models: ["nai-diffusion-4-5-curated", "nai-diffusion-4-5-curated-inpainting"],
  },
  {
    text: V4_LIGHT,
    preset: 1,
    models: ["nai-diffusion-4-full"],
  },
  {
    text: V4_CURATED_LIGHT,
    preset: 1,
    models: ["nai-diffusion-4-curated-preview", "nai-diffusion-4-curated-inpainting"],
  },
];

/** Matches either a `Text:` line start or an inline `, Text:` / `, teXt:` marker. */
const TEXT_BLOCK_RE = /(^|\n)([ \t]*text\s*:)(?!:)|([ \t]*,[ \t]*)(text\s*:)(?!:)/i;

interface SplitPrompt {
  head: string;
  separator: string;
  textBlock: string;
}

function splitAtTextBlock(prompt: string): SplitPrompt {
  const normalized = prompt.replace(/\r\n?/g, "\n");
  const match = TEXT_BLOCK_RE.exec(normalized);
  if (!match || match.index === undefined) {
    return { head: normalized, separator: "", textBlock: "" };
  }

  // Group 1/2 is line-start `Text:`; group 3/4 is comma-joined `, Text:`.
  if (match[2] !== undefined) {
    const labelStart = match.index + (match[1]?.length ?? 0);
    const rawHead = normalized.slice(0, labelStart);
    const trimmedHead = rawHead.replace(/[ \t\n]+$/, "");
    const wsBetween = rawHead.slice(trimmedHead.length);
    return {
      head: trimmedHead,
      separator: wsBetween,
      textBlock: normalized.slice(labelStart),
    };
  }

  const sep = match[3] ?? ", ";
  const labelStart = match.index + sep.length;
  return {
    head: normalized.slice(0, match.index).replace(/[ \t]+$/, ""),
    separator: sep,
    textBlock: normalized.slice(labelStart),
  };
}

function orderedQualityCandidates(
  model: string | undefined,
  preset: number | undefined,
  hasTextBlock: boolean,
): QualityCandidate[] {
  const allowed = hasTextBlock
    ? QUALITY_CANDIDATES
    : QUALITY_CANDIDATES.filter((c) => c.hasNoText || c.models?.includes("nai-diffusion-4-curated-preview"));

  const score = (c: QualityCandidate): number => {
    let s = 0;
    if (model && c.models?.includes(model)) s += 100;
    if (preset !== undefined && c.preset === preset) s += 50;
    if (hasTextBlock && !c.hasNoText) s += 10;
    return s;
  };

  return [...allowed].sort((a, b) => {
    const diff = score(b) - score(a);
    if (diff !== 0) return diff;
    return b.text.length - a.text.length;
  });
}

function stripTrailingQualitySuffix(head: string, suffix: string): string | null {
  const trimmed = head.trimEnd();
  if (!trimmed) return null;
  const lowerTrimmed = trimmed.toLowerCase();
  const lowerSuffix = suffix.toLowerCase();
  if (!lowerTrimmed.endsWith(lowerSuffix)) return null;

  const before = trimmed.slice(0, trimmed.length - suffix.length);
  if (before.length === 0) return "";
  if (/,\s*$/.test(before)) {
    return before.replace(/,\s*$/, "").replace(/[ \t]+$/, "");
  }
  if (/\n[ \t]*$/.test(before)) {
    return before.replace(/[ \t\n]+$/, "");
  }
  return null;
}

/**
 * Strip an appended NovelAI quality-tag suffix from a NovelAI positive prompt
 * while keeping line structure, `Text:` blocks, and user-typed tags intact.
 */
export function cleanNovelAiPositivePrompt(
  prompt: string,
  meta: Record<string, string>,
): CleanQualityResult {
  const trimmedFull = prompt.trim();
  if (!trimmedFull) {
    return { prompt: "", matchedQuality: null };
  }
  if (meta.mooshie_novelai_quality_toggle?.trim().toLowerCase() === "false") {
    return { prompt: trimmedFull, matchedQuality: null };
  }

  const { head, separator, textBlock } = splitAtTextBlock(prompt);
  const hasTextBlock = textBlock.length > 0;
  const model = meta.model?.trim() || undefined;
  const rawPreset = meta.mooshie_novelai_quality_preset;
  const parsedPreset = rawPreset !== undefined ? Number.parseInt(rawPreset, 10) : NaN;
  const preset = Number.isFinite(parsedPreset) ? parsedPreset : undefined;

  for (const candidate of orderedQualityCandidates(model, preset, hasTextBlock)) {
    const strippedHead = stripTrailingQualitySuffix(head, candidate.text);
    if (strippedHead !== null) {
      let rebuilt: string;
      if (!hasTextBlock) {
        rebuilt = strippedHead;
      } else if (!strippedHead) {
        rebuilt = textBlock.trimStart();
      } else {
        rebuilt = `${strippedHead}${separator}${textBlock}`;
      }
      return {
        prompt: rebuilt.trim(),
        matchedQuality: { toggle: true, preset: candidate.preset },
      };
    }
  }

  return { prompt: trimmedFull, matchedQuality: null };
}

function orderedUcCandidates(
  model: string | undefined,
  preset: number | undefined,
): UcCandidate[] {
  const score = (c: UcCandidate): number => {
    let s = 0;
    if (model && c.models?.includes(model)) s += 100;
    if (preset !== undefined && c.preset === preset) s += 50;
    return s;
  };
  return [...UC_CANDIDATES].sort((a, b) => {
    const diff = score(b) - score(a);
    if (diff !== 0) return diff;
    return b.text.length - a.text.length;
  });
}

function stripLeadingUcPrefix(body: string, prefix: string): string | null {
  const lowerBody = body.toLowerCase();
  const lowerPrefix = prefix.toLowerCase();
  if (!lowerBody.startsWith(lowerPrefix)) return null;
  if (body.length === prefix.length) return "";
  const rest = body.slice(prefix.length);
  if (!/^,\s*/.test(rest)) return null;
  return rest.replace(/^,\s*/, "").trim();
}

/**
 * Strip an active NovelAI UC preset prefix (and its automatic leading `nsfw`
 * guard) from a NovelAI negative prompt while preserving custom user UC tags.
 */
export function cleanNovelAiNegativePrompt(
  negative: string,
  meta: Record<string, string>,
): CleanUcResult {
  const trimmed = negative.trim();
  if (!trimmed) {
    return { negative: "", matchedUcPreset: null };
  }

  const rawPreset = meta.mooshie_novelai_uc_preset;
  const parsedPreset = rawPreset !== undefined ? Number.parseInt(rawPreset, 10) : NaN;
  const preset = Number.isFinite(parsedPreset) ? parsedPreset : undefined;
  if (preset === 3) {
    return { negative: trimmed, matchedUcPreset: null };
  }

  const model = meta.model?.trim() || undefined;
  const nsfwMatch = /^nsfw(?:\s*,\s*|$)/i.exec(trimmed);
  const body = nsfwMatch ? trimmed.slice(nsfwMatch[0].length).trimStart() : trimmed;

  if (body) {
    for (const candidate of orderedUcCandidates(model, preset)) {
      const stripped = stripLeadingUcPrefix(body, candidate.text);
      if (stripped !== null) {
        return { negative: stripped, matchedUcPreset: candidate.preset };
      }
    }
  }

  return { negative: trimmed, matchedUcPreset: null };
}
