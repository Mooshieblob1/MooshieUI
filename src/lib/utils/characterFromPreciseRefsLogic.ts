/**
 * Pure helpers for creating a saved NovelAI character card and 3-view or 4-view
 * turnaround character sheet from currently active Precise References.
 *
 * Leaf util with zero store or Svelte imports so Node `node:test` can bundle
 * and run it directly.
 */
import type { DirectorRefEntry } from "./characterPreciseRefLogic.js";
import { promptTags } from "./galleryCharacters.js";
import { PRECISE_REFERENCE_COST } from "./novelaiCost.js";
import {
  NAI_REF_OUTFIT,
  NAI_REF_STYLE,
  NOVELAI_MAX_DIRECTOR_REFERENCES,
  type NovelAiModelInfo,
  novelAiReferenceBaseType,
} from "./novelaiModels.js";

/** Filtered active Precise References ready to guide a new character sheet. */
export interface ActiveSheetPreciseRefsResult {
  refs: DirectorRefEntry[];
  hasCharacterRef: boolean;
  anlas: number;
}

/** Derived name, saved card prompts, and genericised sheet generation prompts. */
export interface CharacterFromRefsDraft {
  name: string;
  /** Always non-empty so CharacterEditModal Save and card Use work immediately. */
  prompt: string;
  negative: string;
  /** Generic subject tag (`1girl`/`1boy`/`1other`) or empty string for PR-only sheet posing. */
  sheetPrompt: string;
  sheetNegative: string;
}

const SUBJECT_TAG_RE = /^(\d+\+?\s*)?(girl|boy|other)s?$/;
const PROSE_FEMALE_RE = /\b(?:girl|girls|woman|women|lady|ladies|female)\b/i;
const PROSE_MALE_RE = /\b(?:boy|boys|man|men|male)\b/i;

/**
 * Filter active NovelAI `director_references` eligible to guide creating a
 * character card and turnaround sheet. Pure-Style-only configurations report
 * `hasCharacterRef: false` so style-only setups do not offer character
 * creation, while Character + Style combinations pass all active refs through.
 */
export function selectActivePreciseRefsForCharacterSheet(
  model: NovelAiModelInfo | null | undefined,
  references: readonly DirectorRefEntry[],
  vibeCount = 0,
): ActiveSheetPreciseRefsResult {
  if (!model?.preciseReference || vibeCount > 0) {
    return { refs: [], hasCharacterRef: false, anlas: 0 };
  }

  const refs: DirectorRefEntry[] = [];
  let hasCharacterRef = false;

  for (const r of references) {
    if (refs.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) break;
    if (r.enabled === false) continue;
    if (!r.image || !r.image.trim()) continue;
    if (!model.outfitReferences && r.description === NAI_REF_OUTFIT) continue;
    refs.push(r);
    if (novelAiReferenceBaseType(r.description) !== NAI_REF_STYLE) {
      hasCharacterRef = true;
    }
  }

  return {
    refs,
    hasCharacterRef,
    anlas: refs.length * PRECISE_REFERENCE_COST,
  };
}

/**
 * Partition active Precise References into character/outfit references and
 * Style Precise References (`NAI_REF_STYLE`). Disabled or empty items are skipped.
 */
export function splitSheetPreciseRefs(refs: readonly DirectorRefEntry[]): {
  characterRefs: DirectorRefEntry[];
  styleRefs: DirectorRefEntry[];
} {
  const characterRefs: DirectorRefEntry[] = [];
  const styleRefs: DirectorRefEntry[] = [];
  for (const r of refs) {
    if (r.enabled === false || !r.image || !r.image.trim()) continue;
    if (novelAiReferenceBaseType(r.description) === NAI_REF_STYLE) {
      styleRefs.push(r);
    } else {
      characterRefs.push(r);
    }
  }
  return { characterRefs, styleRefs };
}

/**
 * Combine character Precise References with Style Precise References for a
 * turnaround sheet, keeping character refs first, coercing appended style refs
 * to `NAI_REF_STYLE`, deduplicating repeated style images, and enforcing `max`.
 */
export function mergeSheetPreciseRefs(
  characterRefs: readonly DirectorRefEntry[],
  styleRefs: readonly DirectorRefEntry[],
  max = NOVELAI_MAX_DIRECTOR_REFERENCES,
): DirectorRefEntry[] {
  const limit = Math.max(0, Math.trunc(max));
  const out: DirectorRefEntry[] = [];
  for (const r of characterRefs) {
    if (out.length >= limit) break;
    if (r.enabled === false || !r.image || !r.image.trim()) continue;
    out.push({ ...r });
  }
  const seenStyleImages = new Set<string>();
  for (const r of styleRefs) {
    if (out.length >= limit) break;
    if (r.enabled === false || !r.image || !r.image.trim()) continue;
    if (seenStyleImages.has(r.image)) continue;
    seenStyleImages.add(r.image);
    out.push({
      ...r,
      description: NAI_REF_STYLE,
      enabled: true,
    });
  }
  return out;
}

/**
 * Detect a single unambiguous subject count tag (`1girl`, `1boy`, `1other`)
 * from `prompt` (tags or prose). Returns `null` when zero or multiple
 * distinct genders appear.
 */
export function detectSingleSubjectTag(prompt: string): "1girl" | "1boy" | "1other" | null {
  if (!prompt.trim()) return null;
  const genders = new Set<"girl" | "boy" | "other">();

  for (const tag of promptTags(prompt)) {
    const m = SUBJECT_TAG_RE.exec(tag);
    if (m) {
      genders.add(m[2] as "girl" | "boy" | "other");
      continue;
    }
    if (
      tag === "female" ||
      tag === "woman" ||
      tag === "women" ||
      tag === "lady" ||
      tag === "ladies"
    ) {
      genders.add("girl");
      continue;
    }
    if (tag === "male" || tag === "man" || tag === "men") {
      genders.add("boy");
    }
  }

  if (genders.size === 0) {
    const prose = prompt.replace(/_/g, " ");
    if (PROSE_FEMALE_RE.test(prose)) {
      genders.add("girl");
    }
    if (PROSE_MALE_RE.test(prose)) {
      genders.add("boy");
    }
  }

  if (genders.size !== 1) return null;
  const [only] = genders;
  return only === "girl" ? "1girl" : only === "boy" ? "1boy" : "1other";
}

/**
 * Build initial character card metadata and genericised turnaround-sheet
 * prompts from the currently active Precise References and scene context.
 * Scene, pose, action, prop, and expression text are stripped from the sheet
 * prompt so generation only asks for turnaround views guided by the PRs.
 */
export function buildCharacterDraftFromPreciseRefs(input: {
  activeRefs: readonly DirectorRefEntry[];
  positivePrompt: string;
  negativePrompt: string;
  novelAiCharacters: readonly { prompt: string; negative_prompt: string; enabled: boolean }[];
  savedCharacters: readonly {
    id: string;
    name: string;
    prompt: string;
    negative: string;
    architecture: string;
  }[];
  targetArchitecture: string;
  formatDefaultName: (n: number) => string;
}): CharacterFromRefsDraft {
  const nonStyleRefs = input.activeRefs.filter(
    (r) => novelAiReferenceBaseType(r.description) !== NAI_REF_STYLE,
  );

  let linkedCard:
    | { id: string; name: string; prompt: string; negative: string; architecture: string }
    | null = null;
  if (nonStyleRefs.length > 0) {
    const firstId = nonStyleRefs[0].source_character_id;
    if (firstId && nonStyleRefs.every((r) => r.source_character_id === firstId)) {
      linkedCard = input.savedCharacters.find((c) => c.id === firstId) ?? null;
    }
  }

  let name = "";
  if (linkedCard?.name.trim()) {
    name = linkedCard.name.trim();
  } else {
    const taken = new Set(
      input.savedCharacters
        .filter((c) => c.architecture === input.targetArchitecture)
        .map((c) => c.name.trim().toLowerCase()),
    );
    for (let n = 1; ; n++) {
      const candidate = input.formatDefaultName(n).trim();
      if (!taken.has(candidate.toLowerCase())) {
        name = candidate;
        break;
      }
    }
  }

  // Resolve targeted/single enabled NovelAI character box solely for subject detection.
  const explicitIndices = new Set<number>();
  for (const r of nonStyleRefs) {
    if (
      typeof r.target_character_index === "number" &&
      Number.isInteger(r.target_character_index) &&
      r.target_character_index >= 0 &&
      r.target_character_index < input.novelAiCharacters.length
    ) {
      explicitIndices.add(r.target_character_index);
    }
  }

  let candidateBox: { prompt: string; negative_prompt: string } | null = null;
  if (explicitIndices.size === 1) {
    const [idx] = explicitIndices;
    const box = input.novelAiCharacters[idx];
    if (box && box.enabled && box.prompt.trim()) {
      candidateBox = box;
    }
  } else if (explicitIndices.size === 0) {
    const enabledNonEmpty = input.novelAiCharacters.filter(
      (b) => b.enabled && b.prompt.trim().length > 0,
    );
    if (enabledNonEmpty.length === 1) {
      candidateBox = enabledNonEmpty[0];
    }
  }

  const subject =
    (candidateBox ? detectSingleSubjectTag(candidateBox.prompt) : null) ??
    (linkedCard ? detectSingleSubjectTag(linkedCard.prompt) : null) ??
    detectSingleSubjectTag(input.positivePrompt);

  const sheetPrompt = subject ?? "";
  const sheetNegative = "";

  if (linkedCard?.prompt.trim()) {
    return {
      name,
      prompt: linkedCard.prompt.trim(),
      negative: linkedCard.negative.trim(),
      sheetPrompt,
      sheetNegative,
    };
  }

  return {
    name,
    prompt: subject ?? "character",
    negative: "",
    sheetPrompt,
    sheetNegative,
  };
}
