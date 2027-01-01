/**
 * Pure helper logic for Enhance multi-character stitched Precise Reference
 * (`Stitch PR`): character-to-box binding, left-to-right composition ordering,
 * neutral white-background full-body shot prompt construction, and Anlas estimation.
 *
 * Leaf util with zero store imports so Node tests can bundle and verify it directly.
 */
import {
  matchCharacterCardsInText,
  type CharacterPreciseReferenceData,
} from "./characterPreciseRefLogic.js";
import type { DetectCard } from "./galleryCharacters.js";
import { bareTag, fieldTags, isProseLine, outfitTags, tagKind } from "./naiOutfits.js";
import { estimateNovelAiCost } from "./novelaiCost.js";
import {
  NAI_REF_CHARACTER,
  NAI_REF_CHARACTER_STYLE,
  novelAiReferenceBaseType,
} from "./novelaiModels.js";
import { isExpressionTag } from "./portraitExpression.js";
import { splitCountTags } from "./portraitCharacterBox.js";
import { splitTopLevel } from "./portraitFilter.js";

/** Saved stitch-only individual full-body reference on a character card. */
export interface StitchReferenceDataLike {
  thumbnail: string;
  reference: string;
  source?: "generated" | "manual";
  updatedAt: number;
}

/** Saved card shape needed for Stitch PR character resolution and prompt building. */
export interface StitchSavedCharacterLike extends DetectCard {
  name: string;
  prompt: string;
  negative: string;
  parentId: string | null;
  thumbnail?: string | null;
  reference?: string | null;
  usePreciseReference?: boolean;
  preciseReferences?: readonly CharacterPreciseReferenceData[];
  stitchReference?: StitchReferenceDataLike | null;
}

/** Origin of a character card's reusable individual Stitch PR image. */
export type CharacterStitchSourceKind = "saved_stitch" | "frontal_ref" | "frontal_card";

/** Reusable pre-existing image resolved for one saved character slot. */
export interface ResolvedCharacterStitchSource {
  kind: CharacterStitchSourceKind;
  thumbnail: string;
  reference: string;
  /** Compact stable fingerprint for combined-stitch cache keys. */
  fingerprint: string;
  /** Explicit Precise Reference entry ID when `kind === "frontal_ref"`. */
  refId?: string;
}

/** Resolved 1-to-1 binding between an Enhance character box and a saved character card. */
export interface ResolvedEnhanceBoxCharacter {
  boxIndex: number;
  characterId: string | null;
  characterName: string | null;
  label: string;
}

/** Neutral full-body shot prompt pair ready for `StitchCharacterShot`. */
export interface NeutralShotPrompt {
  positive: string;
  negative: string;
  characterPrompt: string;
  characterNegative: string;
  hasSceneOutfit: boolean;
}

const NEUTRAL_SHOT_MAIN_NEGATIVE =
  "multiple views, split screen, cropped, upper body, portrait, close-up, cowboy shot, sitting, kneeling, lying, from side, from behind, profile, dynamic pose, action pose, detailed background, scenery, props, text, watermark, 2girls, 2boys, multiple girls, multiple boys";

const COUNT_TAG_RE = /^(\d+)\s*(girl|boy|other)s?$/i;
const SUBJECT_NOUN_RE = /^(girl|boy|other)$/i;

const PLACEMENT_RANK_EXACT: Record<string, number> = {
  "first from left": 0.0,
  "1st from left": 0.0,
  "far left": 0.02,
  "on the far left": 0.02,
  "leftmost": 0.02,
  "on the left": 0.15,
  "left side": 0.15,
  "to the left": 0.15,
  "left": 0.15,
  "second from left": 0.30,
  "2nd from left": 0.30,
  "in the center": 0.50,
  "in the centre": 0.50,
  "in the middle": 0.50,
  "center": 0.50,
  "centre": 0.50,
  "middle": 0.50,
  "third from left": 0.65,
  "3rd from left": 0.65,
  "on the right": 0.85,
  "right side": 0.85,
  "to the right": 0.85,
  "right": 0.85,
  "fourth from left": 0.98,
  "4th from left": 0.98,
  "far right": 0.98,
  "on the far right": 0.98,
  "rightmost": 0.98,
  "fifth from left": 1.15,
  "5th from left": 1.15,
  "sixth from left": 1.30,
  "6th from left": 1.30,
};

const ORDINAL_WORDS: Record<string, number> = {
  first: 1,
  second: 2,
  third: 3,
  fourth: 4,
  fifth: 5,
  sixth: 6,
  seventh: 7,
  eighth: 8,
};

const NON_NEUTRAL_EXACT_TAGS = new Set([
  "standing",
  "sitting",
  "kneeling",
  "crouching",
  "squatting",
  "lying",
  "reclining",
  "leaning",
  "walking",
  "running",
  "jumping",
  "floating",
  "flying",
  "falling",
  "sleeping",
  "hugging",
  "hug",
  "kissing",
  "kiss",
  "cuddling",
  "holding hands",
  "carrying",
  "piggyback",
  "princess carry",
  "headpat",
  "waving",
  "pointing",
  "salute",
  "peace sign",
  "double peace",
  "v",
  "thumbs up",
  "arms crossed",
  "crossed arms",
  "crossed legs",
  "hands on hips",
  "hand on hip",
  "hands in pockets",
  "hand in pocket",
  "raised arm",
  "outstretched arm",
  "spread arms",
  "bent over",
  "all fours",
  "seiza",
  "wariza",
  "contrapposto",
  "action pose",
  "dynamic pose",
  "pose",
  "posing",
  "drinking",
  "eating",
  "reading",
  "fighting",
  "dancing",
  "attacking",
  "reaching",
  "portrait",
  "close-up",
  "close up",
  "upper body",
  "lower body",
  "cowboy shot",
  "full body",
  "wide shot",
  "medium shot",
  "long shot",
  "multiple views",
  "character sheet",
  "reference sheet",
  "turnaround",
  "out of frame",
  "cropped",
  "from side",
  "from behind",
  "from above",
  "from below",
  "from front",
  "front view",
  "side view",
  "back view",
  "profile",
  "three quarter view",
  "3/4 view",
  "dutch angle",
  "straight-on",
  "straight on",
  "facing viewer",
  "facing away",
  "facing left",
  "facing right",
  "facing another",
  "looking at viewer",
  "looking away",
  "looking back",
  "looking up",
  "looking down",
  "looking to the side",
  "looking at another",
  "looking ahead",
  "eye contact",
  "white background",
  "simple background",
  "transparent background",
  "alpha transparency",
  "has alpha",
  "foreground",
  "background",
  "in foreground",
  "in background",
  "far side",
  "near side",
  "indoors",
  "outdoors",
  "night",
  "rain",
  "snow",
  "sunlight",
  "backlight",
  "darkness",
]);

const NON_NEUTRAL_PREFIX_RE =
  /^(?:holding|carrying|leaning|sitting|lying|kneeling|looking|facing|reaching|pointing|hugging|kissing|riding|climbing|eating|drinking)\b/i;

function normalizeMatchText(text: string): string {
  return text.normalize("NFKC").toLowerCase().replace(/_/g, " ").replace(/\s+/g, " ").trim();
}

function stripVariantQualifier(name: string): { bare: string; qualifier: string } {
  const match = /^(.+?)\s*\(([^)]+)\)\s*$/.exec(name.trim());
  if (!match) return { bare: name.trim(), qualifier: "" };
  return { bare: match[1].trim(), qualifier: match[2].trim() };
}

function findCardByExplicitName<T extends StitchSavedCharacterLike>(
  savedName: string,
  cards: readonly T[],
  claimedIds: ReadonlySet<string>,
): T | null {
  const target = normalizeMatchText(savedName);
  if (!target) return null;

  const preferUnclaimed = (matches: T[]): T | null =>
    matches.find((c) => !claimedIds.has(c.id)) ?? matches[0] ?? null;

  const exactFull = cards.filter((c) => normalizeMatchText(c.name) === target);
  if (exactFull.length > 0) return preferUnclaimed(exactFull);

  const exactBare = cards.filter(
    (c) => normalizeMatchText(stripVariantQualifier(c.name).bare) === target,
  );
  if (exactBare.length > 0) {
    const topLevel = exactBare.filter((c) => c.parentId === null);
    return preferUnclaimed(topLevel.length > 0 ? topLevel : exactBare);
  }

  const partial = cards.filter((c) => {
    const cn = normalizeMatchText(c.name);
    const bare = normalizeMatchText(stripVariantQualifier(c.name).bare);
    return cn.includes(target) || (bare.length >= 2 && target.includes(bare));
  });
  return partial.length > 0 ? preferUnclaimed(partial) : null;
}

/**
 * Resolve a strict 1-to-1 mapping from each Enhance character box to a saved
 * MooshieUI character card (or `null` with a fallback label for unsaved casts).
 */
export function resolveEnhanceBoxCharacters<T extends StitchSavedCharacterLike>(
  boxes: readonly string[],
  savedNames: readonly (string | null | undefined)[],
  savedCards: readonly T[],
  requestTexts: readonly string[],
  fallbackLabel: (oneBasedIndex: number) => string,
): ResolvedEnhanceBoxCharacter[] {
  const results: (ResolvedEnhanceBoxCharacter | null)[] = new Array(boxes.length).fill(null);
  const claimedIds = new Set<string>();
  const claimedFamilies = new Set<string>();
  const cardById = new Map(savedCards.map((c) => [c.id, c]));
  const familyOf = (c: T): string =>
    c.parentId && cardById.has(c.parentId) ? c.parentId : c.id;

  const assign = (index: number, card: T | null) => {
    if (card) {
      claimedIds.add(card.id);
      claimedFamilies.add(familyOf(card));
      results[index] = {
        boxIndex: index,
        characterId: card.id,
        characterName: card.name,
        label: card.name.trim() || fallbackLabel(index + 1),
      };
    } else {
      results[index] = {
        boxIndex: index,
        characterId: null,
        characterName: null,
        label: fallbackLabel(index + 1),
      };
    }
  };

  // Pass 1: Explicit `CHAR n SAVED:` bindings emitted by Enhance.
  for (let i = 0; i < boxes.length; i++) {
    const explicit = savedNames[i]?.trim();
    if (!explicit) continue;
    const matched = findCardByExplicitName(explicit, savedCards, claimedIds);
    if (matched && !claimedIds.has(matched.id)) {
      assign(i, matched);
    }
  }

  // Pass 2: Greedy 1-to-1 box-only tag/name matching (prefer unclaimed families).
  for (let i = 0; i < boxes.length; i++) {
    if (results[i] !== null) continue;
    const box = boxes[i]?.trim() ?? "";
    if (!box) continue;
    const unclaimedFamilyCards = savedCards.filter(
      (c) => !claimedIds.has(c.id) && !claimedFamilies.has(familyOf(c)),
    );
    let hit = matchCharacterCardsInText(unclaimedFamilyCards, [], {
      base: "",
      characters: [box],
    })[0];
    if (!hit) {
      const unclaimedCards = savedCards.filter((c) => !claimedIds.has(c.id));
      hit = matchCharacterCardsInText(unclaimedCards, [], {
        base: "",
        characters: [box],
      })[0];
    }
    if (hit) assign(i, hit);
  }

  // Pass 3: Request-text assisted match for remaining boxes whose prompt omits the name.
  for (let i = 0; i < boxes.length; i++) {
    if (results[i] !== null) continue;
    const box = boxes[i]?.trim() ?? "";
    if (!box) continue;
    const unclaimedFamilyCards = savedCards.filter(
      (c) => !claimedIds.has(c.id) && !claimedFamilies.has(familyOf(c)),
    );
    const hit = matchCharacterCardsInText(unclaimedFamilyCards, requestTexts, {
      base: "",
      characters: [box],
    })[0];
    assign(i, hit ?? null);
  }

  return results.map(
    (entry, i) =>
      entry ?? {
        boxIndex: i,
        characterId: null,
        characterName: null,
        label: fallbackLabel(i + 1),
      },
  );
}

const PLACEMENT_PHRASE_MATCHERS: readonly [RegExp, number][] = [
  [/\b(?:on the )?far left\b|\bleftmost\b/i, 0.02],
  [/\b(?:on|to) the left\b|\bleft side\b/i, 0.15],
  [/\bin the (?:center|centre|middle)\b/i, 0.5],
  [/\b(?:on|to) the right\b|\bright side\b/i, 0.85],
  [/\b(?:on the )?far right\b|\brightmost\b/i, 0.98],
];

const ORDINAL_PLACEMENT_RE =
  /\b(\d+)(?:st|nd|rd|th)\s+from\s+(left|right)\b|\b(first|second|third|fourth|fifth|sixth|seventh|eighth)\s+from\s+(left|right)\b/i;

/** Parse a horizontal frame-placement rank from a box's tag prompt, or `null` if absent. */
export function parseHorizontalPlacementRank(boxPrompt: string): number | null {
  let best: number | null = null;
  for (const tag of fieldTags(boxPrompt)) {
    const norm = tag.norm;
    if (norm in PLACEMENT_RANK_EXACT) {
      best = PLACEMENT_RANK_EXACT[norm];
      continue;
    }
    const ordMatch = ORDINAL_PLACEMENT_RE.exec(norm);
    if (ordMatch) {
      const num = ordMatch[1]
        ? Number.parseInt(ordMatch[1], 10)
        : ORDINAL_WORDS[(ordMatch[3] ?? "").toLowerCase()] ?? 1;
      const side = (ordMatch[2] ?? ordMatch[4] ?? "left").toLowerCase();
      best = side === "left" ? (num - 1) * 0.25 : 2.0 - (num - 1) * 0.25;
      continue;
    }
    for (const [re, rank] of PLACEMENT_PHRASE_MATCHERS) {
      if (re.test(norm)) {
        best = rank;
        break;
      }
    }
  }
  if (best !== null) return best;

  const cleanText = boxPrompt.replace(/_/g, " ");
  const ordText = ORDINAL_PLACEMENT_RE.exec(cleanText);
  if (ordText) {
    const num = ordText[1]
      ? Number.parseInt(ordText[1], 10)
      : ORDINAL_WORDS[(ordText[3] ?? "").toLowerCase()] ?? 1;
    const side = (ordText[2] ?? ordText[4] ?? "left").toLowerCase();
    return side === "left" ? (num - 1) * 0.25 : 2.0 - (num - 1) * 0.25;
  }
  for (const [re, rank] of PLACEMENT_PHRASE_MATCHERS) {
    if (re.test(cleanText)) return rank;
  }
  return null;
}

/**
 * Return the 0-based indices of `boxes` ordered strictly left-to-right as they
 * appear in the scene composition. Reorders only when explicit horizontal cues
 * (or custom canvas coordinates when `useCoords` is true) provide an unambiguous
 * ordering that differs from the input order.
 */
export function computeLeftToRightOrder<
  T extends { prompt: string; center?: { x: number; y: number } },
>(boxes: readonly T[], useCoords = false): number[] {
  const n = boxes.length;
  const identity = boxes.map((_, i) => i);
  if (n < 2) return identity;

  if (useCoords) {
    const xs = boxes.map((b) => (typeof b.center?.x === "number" ? b.center.x : 0.5));
    const distinct = xs.some((x) => Math.abs(x - xs[0]) > 1e-4);
    if (distinct) {
      return [...identity].sort((a, b) => xs[a] - xs[b] || a - b);
    }
  }

  const ranks = boxes.map((b) => parseHorizontalPlacementRank(b.prompt));
  const rankedPositions: number[] = [];
  const rankValues = new Set<number>();
  for (let i = 0; i < n; i++) {
    const r = ranks[i];
    if (r !== null) {
      rankedPositions.push(i);
      rankValues.add(r);
    }
  }

  if (rankedPositions.length < 2 || rankValues.size < 2) {
    return identity;
  }

  const sortedRanked = [...rankedPositions].sort(
    (a, b) => (ranks[a] as number) - (ranks[b] as number) || a - b,
  );
  const out = [...identity];
  for (let k = 0; k < rankedPositions.length; k++) {
    out[rankedPositions[k]] = sortedRanked[k];
  }
  return out;
}

function stripTextAndProse(prompt: string): string {
  const textAt = prompt.search(/(?:^|\n)\s*Text\s*:/i);
  const head = textAt === -1 ? prompt : prompt.slice(0, textAt);
  return head
    .split("\n")
    .filter((line) => !isProseLine(line))
    .join(", ");
}

function isNonNeutralOrPositionalTag(rawTag: string): boolean {
  const clean = bareTag(rawTag);
  if (!clean) return true;
  if (clean === "solo") return true;
  if (COUNT_TAG_RE.test(clean)) return true;
  if (clean.includes("#")) return true;
  if (clean in PLACEMENT_RANK_EXACT) return true;
  if (
    /^(\d+(?:st|nd|rd|th)|first|second|third|fourth|fifth|sixth|seventh|eighth)\s+from\s+(left|right)$/i.test(
      clean,
    )
  ) {
    return true;
  }
  if (NON_NEUTRAL_EXACT_TAGS.has(clean)) return true;
  if (NON_NEUTRAL_PREFIX_RE.test(clean)) return true;
  if (isExpressionTag(rawTag)) return true;
  return false;
}

function detectSubjectNoun(prompts: readonly string[]): "girl" | "boy" | "other" {
  for (const text of prompts) {
    for (const tag of splitTopLevel(stripTextAndProse(text))) {
      const clean = bareTag(tag);
      const countMatch = COUNT_TAG_RE.exec(clean);
      if (countMatch) {
        const noun = countMatch[2].toLowerCase();
        if (noun === "boy") return "boy";
        if (noun === "other") return "other";
        return "girl";
      }
      if (SUBJECT_NOUN_RE.test(clean)) {
        const noun = clean.toLowerCase();
        if (noun === "boy") return "boy";
        if (noun === "other") return "other";
        return "girl";
      }
    }
  }
  return "girl";
}

function cleanTagsForNeutralShot(rawPrompt: string): { tags: string[]; bareSet: Set<string> } {
  const tags: string[] = [];
  const bareSet = new Set<string>();
  const flat = stripTextAndProse(rawPrompt);
  for (const raw of splitTopLevel(flat)) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const clean = bareTag(trimmed);
    if (!clean || SUBJECT_NOUN_RE.test(clean)) continue;
    if (isNonNeutralOrPositionalTag(trimmed)) continue;
    if (bareSet.has(clean)) continue;
    bareSet.add(clean);
    tags.push(trimmed);
  }
  return { tags, bareSet };
}

function isNegationClashingWithPositive(negTag: string, positiveBareTags: ReadonlySet<string>): boolean {
  const clean = bareTag(negTag);
  if (!clean) return true;
  if (positiveBareTags.has(clean)) return true;
  const negWords = new Set(clean.split(" ").filter(Boolean));
  for (const pos of positiveBareTags) {
    const posWords = new Set(pos.split(" ").filter(Boolean));
    let subset = true;
    for (const w of negWords) {
      if (!posWords.has(w)) {
        subset = false;
        break;
      }
    }
    if (subset) return true;
  }
  return false;
}

/**
 * Build a neutral, straight-on, full-body standing white-background prompt
 * for one character in the stitched PR lineup, keeping the scene outfit from
 * the Enhance character box (falling back to the saved card's outfit when absent).
 */
export function buildNeutralFullBodyShotPrompt(input: {
  boxPrompt: string;
  boxNegative?: string;
  savedCard?: { prompt: string; negative: string } | null;
  useCharacterBox: boolean;
}): NeutralShotPrompt {
  const noun = detectSubjectNoun([input.boxPrompt, input.savedCard?.prompt ?? ""]);
  const countTag = `1${noun}`;

  const cleanedBox = cleanTagsForNeutralShot(input.boxPrompt);
  const sceneOutfits = outfitTags(cleanedBox.tags.join(", "));
  const hasSceneOutfit = sceneOutfits.length > 0;

  const hasHairTag = cleanedBox.tags.some((t) => tagKind(bareTag(t)) === "hair");
  const hasEyeTag = cleanedBox.tags.some((t) => {
    const b = bareTag(t);
    return tagKind(b) === "body" && /\beyes?\b/.test(b);
  });

  const mergedTags = [...cleanedBox.tags];
  const mergedBare = new Set(cleanedBox.bareSet);

  if (input.savedCard?.prompt) {
    const cardClean = cleanTagsForNeutralShot(input.savedCard.prompt);
    for (const tag of cardClean.tags) {
      const clean = bareTag(tag);
      if (!clean || mergedBare.has(clean)) continue;
      const kind = tagKind(clean);
      if (kind === "clothing" && hasSceneOutfit) continue;
      if (kind === "hair" && hasHairTag) continue;
      if (kind === "body" && /\beyes?\b/.test(clean) && hasEyeTag) continue;
      mergedBare.add(clean);
      mergedTags.push(tag);
    }
  }

  const positivePositiveSet = new Set(mergedBare);
  const characterCore = [noun, ...mergedTags].join(", ");
  const framingTail =
    "full body, standing, straight-on, front view, facing viewer, looking at viewer, neutral pose, neutral expression, arms at sides, white background, simple background";

  const combinedNegTags: string[] = [];
  const seenNeg = new Set<string>();
  for (const source of [input.savedCard?.negative ?? "", input.boxNegative ?? ""]) {
    for (const raw of splitTopLevel(source)) {
      const trimmed = raw.trim();
      const clean = bareTag(trimmed);
      if (!clean || seenNeg.has(clean)) continue;
      if (isNegationClashingWithPositive(trimmed, positivePositiveSet)) continue;
      seenNeg.add(clean);
      combinedNegTags.push(trimmed);
    }
  }

  if (input.useCharacterBox) {
    const charBoxPrompt = splitCountTags(
      `${characterCore}, standing, facing viewer, neutral expression`,
    ).look;
    return {
      positive: `${countTag}, solo, ${framingTail}`,
      negative: NEUTRAL_SHOT_MAIN_NEGATIVE,
      characterPrompt: charBoxPrompt,
      characterNegative: combinedNegTags.join(", "),
      hasSceneOutfit,
    };
  }

  return {
    positive: `${countTag}, solo, ${mergedTags.join(", ")}${mergedTags.length > 0 ? ", " : ""}${framingTail}`,
    negative: [NEUTRAL_SHOT_MAIN_NEGATIVE, ...combinedNegTags].filter(Boolean).join(", "),
    characterPrompt: "",
    characterNegative: "",
    hasSceneOutfit,
  };
}

/**
 * Estimate total Anlas cost across temporary `832x1216` neutral shots
 * required to build the stitched Precise Reference image. Slots that reuse a
 * saved stitch reference or manual frontal photo cost 0 Anlas; cached combined
 * stitches or all-canon skipped casts cost 0 Anlas overall.
 */
export function estimateStitchPrAnlas(opts: {
  guideRefCounts: readonly number[];
  reusedSlots?: readonly boolean[];
  skipAll?: boolean;
  steps: number;
  isOpus: boolean;
  opusExhausted: boolean;
}): number {
  if (opts.skipAll) return 0;
  const clampedSteps = Math.max(1, Math.min(28, Math.floor(opts.steps || 23)));
  let total = 0;
  for (let i = 0; i < opts.guideRefCounts.length; i++) {
    if (opts.reusedSlots?.[i]) continue;
    const refs = opts.guideRefCounts[i];
    total += estimateNovelAiCost({
      width: 832,
      height: 1216,
      steps: clampedSteps,
      nSamples: 1,
      strength: 1.0,
      isOpus: opts.isOpus,
      opusExhausted: opts.opusExhausted,
      vibeEncodes: 0,
      preciseReferences: Math.max(0, refs),
    });
  }
  return total;
}

const B64_LOOKUP = (() => {
  const table = new Int16Array(256).fill(-1);
  const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  for (let i = 0; i < chars.length; i++) table[chars.charCodeAt(i)] = i;
  return table;
})();

function decodeBase64Prefix(b64: string, maxBytes: number): Uint8Array | null {
  const clean = b64.replace(/[\r\n\s]/g, "");
  if (clean.length < 16) return null;
  const targetChars = Math.min(clean.length, Math.ceil((maxBytes / 3)) * 4);
  const out = new Uint8Array(Math.floor((targetChars * 3) / 4));
  let outIdx = 0;
  for (let i = 0; i + 3 < targetChars && outIdx < maxBytes; i += 4) {
    const c0 = B64_LOOKUP[clean.charCodeAt(i) & 0xff] ?? -1;
    const c1 = B64_LOOKUP[clean.charCodeAt(i + 1) & 0xff] ?? -1;
    const pad2 = clean[i + 2] === "=";
    const pad3 = clean[i + 3] === "=";
    const c2 = pad2 ? 0 : (B64_LOOKUP[clean.charCodeAt(i + 2) & 0xff] ?? -1);
    const c3 = pad3 ? 0 : (B64_LOOKUP[clean.charCodeAt(i + 3) & 0xff] ?? -1);
    if (c0 < 0 || c1 < 0 || c2 < 0 || c3 < 0) return null;
    if (outIdx < out.length) out[outIdx++] = (c0 << 2) | (c1 >> 4);
    if (!pad2 && outIdx < out.length) out[outIdx++] = ((c1 & 0x0f) << 4) | (c2 >> 2);
    if (!pad3 && outIdx < out.length) out[outIdx++] = ((c2 & 0x03) << 6) | c3;
  }
  return out.subarray(0, outIdx);
}

/**
 * Synchronously parse `{ width, height }` from a `data:image/(png|webp|jpeg);base64,...`
 * header without DOM or `Buffer` dependencies. Returns `null` if unrecognized.
 */
export function parseDataUrlImageDimensions(
  dataUrl: string | null | undefined,
): { width: number; height: number } | null {
  if (typeof dataUrl !== "string") return null;
  const trimmed = dataUrl.trim();
  const comma = trimmed.indexOf(",");
  if (!trimmed.startsWith("data:image/") || comma === -1) return null;
  const meta = trimmed.slice(0, comma).toLowerCase();
  if (!meta.includes(";base64")) return null;
  const b64 = trimmed.slice(comma + 1);
  const head = decodeBase64Prefix(b64, 64);
  if (!head || head.length < 24) return null;

  // PNG: 8-byte signature + IHDR chunk (width u32BE @ 16, height u32BE @ 20).
  if (
    head[0] === 0x89 &&
    head[1] === 0x50 &&
    head[2] === 0x4e &&
    head[3] === 0x47 &&
    head[12] === 0x49 &&
    head[13] === 0x48 &&
    head[14] === 0x44 &&
    head[15] === 0x52
  ) {
    const width =
      ((head[16] << 24) | (head[17] << 16) | (head[18] << 8) | head[19]) >>> 0;
    const height =
      ((head[20] << 24) | (head[21] << 16) | (head[22] << 8) | head[23]) >>> 0;
    return width > 0 && height > 0 ? { width, height } : null;
  }

  // WebP: RIFF....WEBP followed by VP8 / VP8L / VP8X.
  if (
    head.length >= 25 &&
    head[0] === 0x52 &&
    head[1] === 0x49 &&
    head[2] === 0x46 &&
    head[3] === 0x46 &&
    head[8] === 0x57 &&
    head[9] === 0x45 &&
    head[10] === 0x42 &&
    head[11] === 0x50
  ) {
    const c0 = String.fromCharCode(head[12], head[13], head[14], head[15]);
    if (c0 === "VP8 " && head.length >= 30 && head[23] === 0x9d && head[24] === 0x01 && head[25] === 0x2a) {
      const width = (head[26] | (head[27] << 8)) & 0x3fff;
      const height = (head[28] | (head[29] << 8)) & 0x3fff;
      return width > 0 && height > 0 ? { width, height } : null;
    }
    if (c0 === "VP8L" && head[20] === 0x2f) {
      const bits =
        (head[21] | (head[22] << 8) | (head[23] << 16) | (head[24] << 24)) >>> 0;
      const width = (bits & 0x3fff) + 1;
      const height = ((bits >> 14) & 0x3fff) + 1;
      return width > 0 && height > 0 ? { width, height } : null;
    }
    if (c0 === "VP8X" && head.length >= 30) {
      const width = (head[24] | (head[25] << 8) | (head[26] << 16)) + 1;
      const height = (head[27] | (head[28] << 8) | (head[29] << 16)) + 1;
      return width > 0 && height > 0 ? { width, height } : null;
    }
  }

  // JPEG: SOI (FF D8) -> walk SOF0..SOF3 / SOF5..SOF7 / SOF9..SOF11 / SOF13..SOF15.
  if (head[0] === 0xff && head[1] === 0xd8) {
    const full = decodeBase64Prefix(b64, 16384);
    if (!full) return null;
    let i = 2;
    while (i + 3 < full.length) {
      if (full[i] !== 0xff) {
        i += 1;
        continue;
      }
      while (i < full.length && full[i] === 0xff) i += 1;
      if (i >= full.length) break;
      const marker = full[i++];
      if (marker === 0x00 || (marker >= 0xd0 && marker <= 0xd9)) continue;
      if (marker === 0xda) break; // SOS: compressed scan data follows
      if (i + 1 >= full.length) break;
      const segLen = (full[i] << 8) | full[i + 1];
      if (segLen < 2) break;
      if (
        (marker >= 0xc0 && marker <= 0xc3) ||
        (marker >= 0xc5 && marker <= 0xc7) ||
        (marker >= 0xc9 && marker <= 0xcb) ||
        (marker >= 0xcd && marker <= 0xcf)
      ) {
        if (i + 6 < full.length) {
          const height = (full[i + 3] << 8) | full[i + 4];
          const width = (full[i + 5] << 8) | full[i + 6];
          return width > 0 && height > 0 ? { width, height } : null;
        }
        break;
      }
      i += segLen;
    }
  }

  return null;
}

/** Fast deterministic 64-bit FNV-1a hex fingerprint for compact cache keys. */
export function fnv1a64Hex(input: string): string {
  let h1 = 0x811c9dc5;
  let h2 = 0x9e3779b9;
  for (let i = 0; i < input.length; i++) {
    const ch = input.charCodeAt(i);
    h1 ^= ch & 0xff;
    h1 = Math.imul(h1, 0x01000193);
    h2 ^= (ch >>> 8) ^ (ch & 0xff);
    h2 = Math.imul(h2, 0x85ebca6b);
  }
  return (h1 >>> 0).toString(16).padStart(8, "0") + (h2 >>> 0).toString(16).padStart(8, "0");
}

/**
 * Resolve a reusable single-character Stitch PR image already stored on `card`:
 * 1. Explicit/saved `card.stitchReference` (stitch-only saved shot or manual override)
 * 2. Pre-existing manual frontal character photo in `card.preciseReferences`
 *    (excluding turnaround `sheet`, neck-up `portrait`, style/costume refs, and wide sheets)
 * 3. Pre-existing vertical frontal card picture (`card.reference ?? card.thumbnail`)
 *    when `preciseReferences` is empty and aspect ratio is strictly portrait (`<= 0.92`,
 *    so 1:1 neck-up generated portraits are not mistaken for frontal full-body photos).
 */
export function resolveCharacterStitchSource(
  card: StitchSavedCharacterLike | null | undefined,
): ResolvedCharacterStitchSource | null {
  if (!card) return null;

  const savedRef = card.stitchReference?.reference;
  const savedThumb = card.stitchReference?.thumbnail;
  const savedImage = savedRef || savedThumb;
  const savedPreview = savedThumb || savedRef;
  if (savedImage && savedImage.startsWith("data:image/") && savedPreview) {
    return {
      kind: "saved_stitch",
      thumbnail: savedPreview,
      reference: savedImage,
      fingerprint: `sr:${fnv1a64Hex(savedImage)}`,
    };
  }

  const refs = card.preciseReferences ?? [];
  if (refs.length > 0) {
    let best: { rank: number; ref: CharacterPreciseReferenceData; image: string; preview: string } | null =
      null;
    for (const ref of refs) {
      const baseType = novelAiReferenceBaseType(ref.description ?? NAI_REF_CHARACTER);
      if (baseType !== NAI_REF_CHARACTER && baseType !== NAI_REF_CHARACTER_STYLE) {
        continue;
      }
      if (ref.framing === "sheet" || ref.framing === "portrait") continue;
      const image = ref.reference || ref.thumbnail;
      const preview = ref.thumbnail || ref.reference;
      if (!image || !image.startsWith("data:image/") || !preview) continue;
      const dims = parseDataUrlImageDimensions(image);
      const ratio = dims ? dims.width / Math.max(1, dims.height) : null;
      if (ratio !== null && ratio > 1.15) continue;

      let rank = -1;
      if (ref.framing === "full_body") rank = 0;
      else if (ref.framing === undefined && ratio !== null && ratio <= 0.95) rank = 1;
      else if (ref.framing === "upper_body") rank = 2;
      else if (ref.framing === undefined && ratio !== null && ratio <= 1.15) rank = 3;
      if (rank === -1) continue;

      if (!best || rank < best.rank) {
        best = { rank, ref, image, preview };
      }
    }
    if (best) {
      return {
        kind: "frontal_ref",
        thumbnail: best.preview,
        reference: best.image,
        fingerprint: `fr:${fnv1a64Hex(best.image)}`,
        refId: best.ref.id,
      };
    }
    return null;
  }

  const cardImage = card.reference ?? card.thumbnail;
  const cardThumb = card.thumbnail ?? card.reference;
  if (cardImage && cardImage.startsWith("data:image/") && cardThumb) {
    const dims = parseDataUrlImageDimensions(cardImage);
    if (dims && dims.width / Math.max(1, dims.height) <= 0.92) {
      return {
        kind: "frontal_card",
        thumbnail: cardThumb,
        reference: cardImage,
        fingerprint: `fc:${fnv1a64Hex(cardImage)}`,
      };
    }
  }

  return null;
}

const NON_SERIES_QUALIFIERS = new Set([
  "variant", "outfit", "costume", "casual", "swimsuit", "bikini", "maid",
  "gothic", "cyberpunk", "au", "alt", "alternate", "winter", "summer",
  "spring", "autumn", "fall", "dark", "custom", "school", "uniform",
  "armor", "dress", "sleepwear", "pajamas", "formal", "party", "beach",
  "christmas", "halloween", "valentine", "cosplay", "style", "hair",
  "eyes", "young", "adult", "child", "male", "female", "oc", "original",
  "form", "mode", "ver", "version", "battle", "casual_wear",
]);

const VARIANT_COSPLAY_RE =
  /\b(?:cosplay|genderswap|genderbend|rule\s*63|fan\s*design)\b|\((?:cosplay|au|alt|alternate[^)]*)\)/i;

function normalizeLookupTag(raw: string): string {
  return bareTag(raw).replace(/\\/g, "").trim().toLowerCase().replace(/\s+/g, "_");
}

function isCanonDiffMentioningCard(line: string, cardName: string): boolean {
  const colon = line.indexOf(":");
  if (colon === -1) return false;
  const prefix = normalizeMatchText(line.slice(0, colon));
  const full = normalizeMatchText(cardName);
  const bare = normalizeMatchText(stripVariantQualifier(cardName).bare);
  return (
    prefix === full ||
    (bare.length >= 2 && (prefix === bare || prefix.includes(bare) || full.includes(prefix)))
  );
}

export interface ClassifyStitchSlotCanonInput {
  boxPrompt: string;
  basePrompt?: string;
  card: StitchSavedCharacterLike | null;
  explicitCanon?: boolean | null;
  canonDiffs?: readonly string[];
  knownCharacterTags?: ReadonlySet<string>;
  knownCopyrightTags?: ReadonlySet<string>;
}

export interface StitchCanonDetectionResult {
  isDirectCanon: boolean;
  canonTag: string | null;
}

/**
 * Determine whether a Stitch PR character slot represents an established
 * direct canon character using their canonical look (excluding OCs, saved
 * variants, cosplay/AU variants, cards with custom Precise References, and
 * canon-divergent cards).
 */
export function classifyStitchSlotCanon(
  input: ClassifyStitchSlotCanonInput,
): StitchCanonDetectionResult {
  const card = input.card;

  if (card) {
    // Saved variants are excluded by definition.
    if (card.parentId !== null) {
      return { isDirectCanon: false, canonTag: null };
    }
    // Custom visual references mean the user wants reference-guided identity.
    if ((card.preciseReferences?.length ?? 0) > 0) {
      return { isDirectCanon: false, canonTag: null };
    }
    if (card.stitchReference) {
      return { isDirectCanon: false, canonTag: null };
    }
    if (card.usePreciseReference && Boolean(card.reference || card.thumbnail)) {
      return { isDirectCanon: false, canonTag: null };
    }
    if (input.canonDiffs?.some((line) => isCanonDiffMentioningCard(line, card.name))) {
      return { isDirectCanon: false, canonTag: null };
    }
    const { qualifier } = stripVariantQualifier(card.name);
    if (qualifier) {
      const qualNorm = qualifier.toLowerCase().replace(/[\s-]+/g, "_");
      const firstWord = qualNorm.split("_")[0] ?? qualNorm;
      const isKnownCopyright = Boolean(input.knownCopyrightTags?.has(qualNorm));
      if (!isKnownCopyright && (NON_SERIES_QUALIFIERS.has(qualNorm) || NON_SERIES_QUALIFIERS.has(firstWord))) {
        return { isDirectCanon: false, canonTag: null };
      }
    }
  }

  if (VARIANT_COSPLAY_RE.test(input.boxPrompt)) {
    return { isDirectCanon: false, canonTag: null };
  }

  const baseNormTags = new Set<string>();
  for (const raw of splitTopLevel(stripTextAndProse(input.basePrompt ?? ""))) {
    const t = normalizeLookupTag(raw);
    if (t) baseNormTags.add(t);
  }

  const charTags = splitTopLevel(stripTextAndProse(input.boxPrompt));
  let detectedTag: string | null = null;

  for (const raw of charTags) {
    const t = normalizeLookupTag(raw);
    if (!t || SUBJECT_NOUN_RE.test(t) || COUNT_TAG_RE.test(t)) continue;
    if (t.endsWith("_cosplay") || t.includes("_(cosplay)")) {
      return { isDirectCanon: false, canonTag: null };
    }
    if (input.knownCharacterTags?.has(t)) {
      detectedTag = detectedTag ?? t;
    }
  }

  if (!detectedTag) {
    for (const raw of charTags) {
      const clean = bareTag(raw).replace(/\\/g, "");
      const m = /^(.+?)\s*\(([^)]+)\)$/.exec(clean);
      if (!m) continue;
      const seriesNorm = m[2].trim().toLowerCase().replace(/\s+/g, "_");
      if (!seriesNorm || NON_SERIES_QUALIFIERS.has(seriesNorm)) continue;
      if (
        input.knownCopyrightTags?.has(seriesNorm) ||
        baseNormTags.has(seriesNorm)
      ) {
        detectedTag = normalizeLookupTag(clean);
        break;
      }
    }
  }

  if (input.explicitCanon === true) {
    if (detectedTag) {
      return { isDirectCanon: true, canonTag: detectedTag };
    }
    const fallbackIdentity = charTags
      .map(normalizeLookupTag)
      .find(
        (t) =>
          t.length >= 2 &&
          !SUBJECT_NOUN_RE.test(t) &&
          !COUNT_TAG_RE.test(t) &&
          !t.includes("#"),
      );
    const canonTag =
      fallbackIdentity ??
      (card ? normalizeLookupTag(stripVariantQualifier(card.name).bare) : null);
    return { isDirectCanon: true, canonTag: canonTag || null };
  }

  if (detectedTag) {
    return { isDirectCanon: true, canonTag: detectedTag };
  }

  return { isDirectCanon: false, canonTag: null };
}

/** True when a cast of 2+ characters consists solely of direct canon characters. */
export function isAllDirectCanonCast(
  slots: readonly { isDirectCanon: boolean }[],
): boolean {
  return slots.length >= 2 && slots.every((s) => s.isDirectCanon);
}

export interface StitchCacheKeySlot {
  cardId: string | null;
  stitchSourceFingerprint: string | null;
  isDirectCanon: boolean;
  canonTag: string | null;
  boxPrompt: string;
  cardPrompt?: string | null;
  guideEnabled: boolean;
  guideFingerprint?: string | null;
}

/**
 * Build a position-ordered cache key for a combined stitched PR image.
 * Same characters in the same left-to-right order produce the same key across
 * different scenes; swapping sides or changing characters/references produces
 * a different key.
 */
export function buildStitchCacheKey(
  slots: readonly StitchCacheKeySlot[],
  canvasMode: "bucket" | "letterbox",
): string {
  const tokens = slots.map((slot) => {
    if (slot.cardId && slot.stitchSourceFingerprint) {
      return `c:${slot.cardId}:${slot.stitchSourceFingerprint}`;
    }
    if (slot.cardId) {
      const promptBasis = (slot.cardPrompt ?? slot.boxPrompt).trim().toLowerCase();
      const guideToken = slot.guideEnabled ? (slot.guideFingerprint ?? "g1") : "g0";
      return `c:${slot.cardId}:gen:${guideToken}:${fnv1a64Hex(promptBasis)}`;
    }
    if (slot.isDirectCanon && slot.canonTag) {
      return `canon:${slot.canonTag}`;
    }
    const neutral = buildNeutralFullBodyShotPrompt({
      boxPrompt: slot.boxPrompt,
      useCharacterBox: false,
    }).positive.toLowerCase();
    return `adhoc:${fnv1a64Hex(neutral)}`;
  });
  return `v1|${canvasMode}|${tokens.join("|")}`;
}
