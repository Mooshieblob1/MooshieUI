/**
 * Pure helpers for creating a saved NovelAI character card and 3-view
 * turnaround character sheet from currently active Precise References.
 *
 * Leaf util with zero store or Svelte imports so Node `node:test` can bundle
 * and run it directly.
 */
import { boxCharacters } from "./characterExtract.js";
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

/** Derived name, saved card prompts, and sheet generation prompts. */
export interface CharacterFromRefsDraft {
  name: string;
  /** Always non-empty so CharacterEditModal Save and card Use work immediately. */
  prompt: string;
  negative: string;
  /** Passed to `referencePrompts(..., "sheet", ...)`; empty string when purely PR-guided. */
  sheetPrompt: string;
  sheetNegative: string;
}

const SUBJECT_TAG_RE = /^(\d+\+?\s*)?(girl|boy|other)s?$/;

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
 * Detect a single unambiguous subject count tag (`1girl`, `1boy`, `1other`)
 * from `prompt`. Returns `null` when zero or multiple distinct genders appear.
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

  if (genders.size !== 1) return null;
  const [only] = genders;
  return only === "girl" ? "1girl" : only === "boy" ? "1boy" : "1other";
}

/**
 * Build initial character card metadata and turnaround-sheet prompts from the
 * currently active Precise References and scene context.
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

  // Priority 1: matching active NovelAI character box.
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

  if (candidateBox) {
    const cleaned = boxCharacters([
      { prompt: candidateBox.prompt, negative: candidateBox.negative_prompt },
    ]);
    const boxPrompt = cleaned[0]?.prompt.trim() ?? "";
    const boxNegative = cleaned[0]?.negative.trim() ?? "";
    if (boxPrompt) {
      return {
        name,
        prompt: boxPrompt,
        negative: boxNegative,
        sheetPrompt: boxPrompt,
        sheetNegative: boxNegative,
      };
    }
  }

  // Priority 2: single linked saved character.
  if (linkedCard?.prompt.trim()) {
    const prompt = linkedCard.prompt.trim();
    const negative = linkedCard.negative.trim();
    return {
      name,
      prompt,
      negative,
      sheetPrompt: prompt,
      sheetNegative: negative,
    };
  }

  // Priority 3: single subject tag from positive prompt, else PR-guided fallback.
  const subject = detectSingleSubjectTag(input.positivePrompt);
  if (subject) {
    return {
      name,
      prompt: subject,
      negative: "",
      sheetPrompt: subject,
      sheetNegative: "",
    };
  }

  return {
    name,
    prompt: "character",
    negative: "",
    sheetPrompt: "",
    sheetNegative: "",
  };
}
