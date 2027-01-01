/**
 * Pure helper logic for Enhance multi-character stitched Precise Reference
 * (`Stitch PR`): character-to-box binding, left-to-right composition ordering,
 * neutral white-background full-body shot prompt construction, and Anlas estimation.
 *
 * Leaf util with zero store imports so Node tests can bundle and verify it directly.
 */
import { matchCharacterCardsInText } from "./characterPreciseRefLogic.js";
import type { DetectCard } from "./galleryCharacters.js";
import { bareTag, fieldTags, isProseLine, outfitTags, tagKind } from "./naiOutfits.js";
import { estimateNovelAiCost } from "./novelaiCost.js";
import { isExpressionTag } from "./portraitExpression.js";
import { splitCountTags } from "./portraitCharacterBox.js";
import { splitTopLevel } from "./portraitFilter.js";

/** Saved card shape needed for Stitch PR character resolution and prompt building. */
export interface StitchSavedCharacterLike extends DetectCard {
  name: string;
  prompt: string;
  negative: string;
  parentId: string | null;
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
 * Estimate total Anlas cost across all temporary `832x1216` neutral shots
 * required to build the stitched Precise Reference image.
 */
export function estimateStitchPrAnlas(opts: {
  guideRefCounts: readonly number[];
  steps: number;
  isOpus: boolean;
  opusExhausted: boolean;
}): number {
  const clampedSteps = Math.max(1, Math.min(28, Math.floor(opts.steps || 23)));
  let total = 0;
  for (const refs of opts.guideRefCounts) {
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
