/**
 * Pure helpers for inspecting the active prompt/character boxes and applying
 * character replacements or additions (both in UI state analysis and plain
 * no-LLM insertion).
 *
 * Leaf util with zero store or Svelte imports so unit tests can bundle and run
 * it directly under Node.
 */

import { matchCharacterCardsInText } from "./characterPreciseRefLogic.js";
import { splitCountTags } from "./portraitCharacterBox.js";
import { splitTopLevel } from "./portraitFilter.js";

export type CharacterGender = "girl" | "boy" | "other";
export type CharacterSceneActionMode = "replace" | "add";

export interface SceneCharacterBoxInput {
  index: number;
  prompt: string;
  enabled: boolean;
}

export interface SceneCharacterBoxSummary {
  index: number;
  displayNumber: number;
  prompt: string;
  label: string;
  enabled: boolean;
  matchedCardId: string | null;
}

export interface SceneCountTag {
  raw: string;
  count: number | null;
  kind: CharacterGender;
}

export interface SceneCharacterState {
  usesBoxes: boolean;
  filledBoxes: SceneCharacterBoxSummary[];
  baseCountTags: SceneCountTag[];
  baseSubjectCount: number | null;
  isNoHumans: boolean;
  isBlank: boolean;
  kind: "empty" | "single" | "multi";
  singleBoxIndex: number | null;
  singleTargetLabel: string;
  canAddBox: boolean;
  maxBoxes: number;
}

export interface ApplyPlainCharacterInsertOptions {
  prompt: string;
  negative: string;
  usesBoxes: boolean;
  boxNegative: boolean;
  boxes: readonly SceneCharacterBoxInput[];
  maxBoxes: number;
  character: { prompt: string; negative: string };
  mode: CharacterSceneActionMode;
  targetBoxIndex?: number | null;
  replaceGender?: CharacterGender | null;
  otherSavedCards?: ReadonlyArray<{ id: string; prompt: string; negative: string }>;
}

export interface ApplyPlainCharacterInsertResult {
  prompt: string;
  negative: string;
  boxWrite: { index: number; prompt: string; negative: string } | null;
}

const COUNT_TAG_RE = /^(\d+)(\+)?\s*(girl|boy|other)s?$/i;
const MULTI_COMPOSITION_TAGS = new Set([
  "multiple girls",
  "multiple boys",
  "multiple others",
  "crowd",
  "group",
  "multiple people",
]);
const PROSE_GENDER_RE = /\b(girl|girls|woman|women|lady|ladies|female|boy|boys|man|men|male)\b/i;
const PROSE_MULTI_RE =
  /\b(?:two|three|four|five|six|several|multiple|couple\s+of|pair\s+of)\s+(?:[\w-]+\s+){0,2}(?:girls?|women|ladies|boys?|men|people|persons|characters|friends|sisters|brothers)\b|\ba\s+couple\b|\btwo\s+of\s+them\b/i;
const PROSE_PAIR_RE =
  /\b(?:a|an|the|one)\s+(?:[\w-]+\s+){0,2}(?:girl|woman|lady|female)\b[\s\S]{0,40}\b(?:and|with)\b[\s\S]{0,40}\b(?:a|an|the|one)\s+(?:[\w-]+\s+){0,2}(?:boy|man|guy|male)\b/i;
const PROSE_SINGLE_RE =
  /\b(?:a|an|the|one|this|solo)\s+(?:[\w-]+\s+){0,3}(?:girl|woman|lady|female|boy|man|guy|male|character|person|witch|knight|mage|student|idol|princess|maid|android)\b/i;

function unwrapTagText(raw: string): string {
  let inner = raw.trim();
  for (;;) {
    const nai = /^-?[\d.]+\s*::([\s\S]+?)::$/.exec(inner);
    if (nai) {
      inner = nai[1].trim();
      continue;
    }
    if (
      (inner.startsWith("(") && inner.endsWith(")")) ||
      (inner.startsWith("[") && inner.endsWith("]")) ||
      (inner.startsWith("{") && inner.endsWith("}"))
    ) {
      inner = inner.slice(1, -1).trim();
      inner = inner.replace(/:\s*-?[\d.]+$/, "").trim();
      continue;
    }
    break;
  }
  return inner.replace(/_/g, " ").replace(/\s+/g, " ").toLowerCase().trim();
}

function splitUnwrappedTokens(prompt: string): string[] {
  const out: string[] = [];
  for (const chunk of splitTopLevel(prompt)) {
    const unwrapped = unwrapTagText(chunk);
    if (!unwrapped) continue;
    for (const part of unwrapped.split(",")) {
      const clean = part.trim();
      if (clean) out.push(clean);
    }
  }
  return out;
}

function parseCountTag(cleanTag: string, raw = cleanTag): SceneCountTag | null {
  const m = COUNT_TAG_RE.exec(cleanTag);
  if (!m) return null;
  const count = m[2] ? null : Number(m[1]);
  if (count !== null && (!Number.isFinite(count) || count <= 0)) return null;
  return {
    raw,
    count,
    kind: m[3].toLowerCase() as CharacterGender,
  };
}

function formatCountTag(count: number | null, gender: CharacterGender): string {
  if (count === null || count >= 6) {
    return gender === "girl" ? "6+girls" : gender === "boy" ? "6+boys" : "6+others";
  }
  if (count <= 1) {
    return gender === "girl" ? "1girl" : gender === "boy" ? "1boy" : "1other";
  }
  return `${count}${gender}s`;
}

function truncateLabel(text: string, maxLen = 36): string {
  const compact = text.trim().replace(/\s+/g, " ");
  if (compact.length <= maxLen) return compact;
  return `${compact.slice(0, maxLen - 1).trimEnd()}…`;
}

function genderFromExactTag(clean: string): CharacterGender | null {
  const count = /^(\d+\+?\s*)?(girl|boy|other)s?$/.exec(clean);
  if (count) return count[2] as CharacterGender;
  if (clean === "female" || clean === "woman" || clean === "women" || clean === "lady" || clean === "ladies") {
    return "girl";
  }
  if (clean === "male" || clean === "man" || clean === "men") {
    return "boy";
  }
  return null;
}

/** Infer whether a character or scene prompt depicts a girl, boy, or other subject. */
export function detectCharacterGender(prompt: string): CharacterGender | null {
  if (!prompt.trim()) return null;
  for (const token of splitUnwrappedTokens(prompt)) {
    const exact = genderFromExactTag(token);
    if (exact) return exact;
  }
  const prose = prompt.replace(/_/g, " ");
  const m = PROSE_GENDER_RE.exec(prose);
  if (!m) return null;
  const word = m[1].toLowerCase();
  if (/^(?:girl|woman|women|lady|ladies|female)/.test(word)) return "girl";
  return "boy";
}

function summarizeBoxLabel(
  prompt: string,
  savedCards: ReadonlyArray<{ id: string; name: string; prompt: string; parentId?: string | null }>,
): { label: string; matchedCardId: string | null } {
  const trimmed = prompt.trim();
  if (!trimmed) return { label: "", matchedCardId: null };
  if (savedCards.length > 0) {
    const normBox = trimmed.toLowerCase();
    const exactMatches = savedCards.filter(
      (c) =>
        c.prompt.trim().toLowerCase() === normBox ||
        normalizeBoxCharacterPrompt(c.prompt).toLowerCase() === normBox,
    );
    if (exactMatches.length === 1) {
      return { label: exactMatches[0].name, matchedCardId: exactMatches[0].id };
    }
    const detectCards = savedCards.map((c) => ({
      id: c.id,
      name: c.name,
      prompt: c.prompt,
      parentId: c.parentId ?? null,
    }));
    const matched = matchCharacterCardsInText(detectCards, [], { base: "", characters: [trimmed] });
    if (matched.length === 1) {
      return { label: matched[0].name, matchedCardId: matched[0].id };
    }
  }
  return { label: truncateLabel(trimmed), matchedCardId: null };
}

/** Analyze the active prompt and NovelAI character boxes to drive split-button UX. */
export function analyzeSceneForCharacter(input: {
  prompt: string;
  usesBoxes: boolean;
  boxes: readonly SceneCharacterBoxInput[];
  maxBoxes: number;
  savedCards?: ReadonlyArray<{ id: string; name: string; prompt: string; parentId?: string | null }>;
}): SceneCharacterState {
  const savedCards = input.savedCards ?? [];
  const filledBoxes: SceneCharacterBoxSummary[] = input.usesBoxes
    ? input.boxes
        .filter((b) => b.enabled && b.prompt.trim() !== "")
        .map((b) => {
          const { label, matchedCardId } = summarizeBoxLabel(b.prompt, savedCards);
          return {
            index: b.index,
            displayNumber: b.index + 1,
            prompt: b.prompt,
            label,
            enabled: b.enabled,
            matchedCardId,
          };
        })
    : [];

  const tokens = splitUnwrappedTokens(input.prompt);
  const baseCountTags: SceneCountTag[] = [];
  let hasSolo = false;
  let isNoHumans = false;
  let hasMultiTag = false;
  for (const token of tokens) {
    if (token === "no humans" || token === "0girls" || token === "0boys" || token === "0others") {
      isNoHumans = true;
      continue;
    }
    if (token === "solo") {
      hasSolo = true;
      continue;
    }
    if (MULTI_COMPOSITION_TAGS.has(token)) {
      hasMultiTag = true;
      continue;
    }
    const parsed = parseCountTag(token);
    if (parsed) {
      baseCountTags.push(parsed);
      if (parsed.count === null || parsed.count >= 2) hasMultiTag = true;
    }
  }

  let baseSubjectCount: number | null = null;
  if (hasMultiTag || baseCountTags.some((t) => t.count === null)) {
    baseSubjectCount = baseCountTags.length > 0 && baseCountTags.every((t) => t.count !== null)
      ? baseCountTags.reduce((acc, t) => acc + (t.count ?? 0), 0)
      : null;
  } else if (baseCountTags.length > 0) {
    baseSubjectCount = baseCountTags.reduce((acc, t) => acc + (t.count ?? 0), 0);
  } else if (hasSolo) {
    baseSubjectCount = 1;
  }

  const cleanProse = input.prompt.replace(/_/g, " ");
  const hasProseCheck =
    !isNoHumans && baseCountTags.length === 0 && !hasSolo && !hasMultiTag && input.prompt.trim() !== "";
  const isMultiProse = hasProseCheck && (PROSE_MULTI_RE.test(cleanProse) || PROSE_PAIR_RE.test(cleanProse));
  const isSingleProse =
    hasProseCheck &&
    !isMultiProse &&
    (PROSE_SINGLE_RE.test(cleanProse) || detectCharacterGender(input.prompt) !== null);

  const isBlank = input.prompt.trim() === "";
  const isMultiBase =
    hasMultiTag || (baseSubjectCount !== null && baseSubjectCount >= 2) || isMultiProse;

  let kind: "empty" | "single" | "multi" = "empty";
  let singleBoxIndex: number | null = null;
  let singleTargetLabel = "";

  if (input.usesBoxes && filledBoxes.length >= 2) {
    kind = "multi";
  } else if (input.usesBoxes && filledBoxes.length === 1) {
    if (isMultiBase) {
      kind = "multi";
    } else {
      kind = "single";
      singleBoxIndex = filledBoxes[0].index;
      singleTargetLabel = filledBoxes[0].label;
    }
  } else if (isBlank || isNoHumans) {
    kind = "empty";
  } else if (isMultiBase) {
    kind = "multi";
  } else if (baseSubjectCount === 1 || isSingleProse) {
    kind = "single";
    singleTargetLabel = baseCountTags[0]?.raw ?? (hasSolo ? "solo" : "");
  } else {
    kind = "empty";
  }

  const canAddBox = input.usesBoxes
    ? input.boxes.length < input.maxBoxes || input.boxes.some((b) => b.prompt.trim() === "")
    : true;

  return {
    usesBoxes: input.usesBoxes,
    filledBoxes,
    baseCountTags,
    baseSubjectCount,
    isNoHumans,
    isBlank,
    kind,
    singleBoxIndex,
    singleTargetLabel,
    canAddBox,
    maxBoxes: input.maxBoxes,
  };
}

function isNonTagLine(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed) return true;
  if (/^#/.test(trimmed)) return true;
  if (/^text\s*:/i.test(trimmed)) return true;
  return false;
}

function lineHasCountOrSubjectTag(line: string): boolean {
  return splitUnwrappedTokens(line).some(
    (t) => t === "solo" || t === "no humans" || parseCountTag(t) !== null,
  );
}

/**
 * Rewrite only the tag line of a possibly multiline prompt (preserving `\n\n`
 * prose paragraphs and `Text:` dialogue blocks verbatim).
 */
function mapTagLine(prompt: string, transform: (tagLine: string) => string): string {
  const newline = prompt.includes("\r\n") ? "\r\n" : "\n";
  const lines = prompt.split(/\r?\n/);
  let targetIdx = lines.findIndex((line) => !isNonTagLine(line) && lineHasCountOrSubjectTag(line));
  if (targetIdx === -1) {
    targetIdx = lines.findIndex((line) => !isNonTagLine(line));
  }
  if (targetIdx === -1) return transform(prompt);
  const updated = transform(lines[targetIdx]);
  const next = [...lines];
  next[targetIdx] = updated;
  return next.join(newline);
}

function splitTagLineItems(line: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let inBlock = false;
  let start = 0;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (ch === "\\") {
      i++;
      continue;
    }
    if (ch === "(" || ch === "[" || ch === "{") depth++;
    else if ((ch === ")" || ch === "]" || ch === "}") && depth > 0) depth--;
    else if (ch === ":" && line[i + 1] === ":") {
      inBlock = inBlock ? false : /-?[\d.]+\s*$/.test(line.slice(start, i));
      i++;
    } else if ((ch === "," || ch === "、" || ch === "，") && depth === 0 && !inBlock) {
      out.push(line.slice(start, i).trim());
      start = i + 1;
    }
  }
  out.push(line.slice(start).trim());
  return out.filter(Boolean);
}

function joinTagLineItems(items: readonly string[]): string {
  return items.filter(Boolean).join(", ");
}

function adjustMultiGenderCounts(
  items: string[],
  targetGender: CharacterGender,
  replaceGender: CharacterGender,
): string[] {
  if (replaceGender === targetGender) return items;
  let next = [...items];
  let insertAnchor = -1;
  let decremented = false;
  for (let i = 0; i < next.length; i++) {
    const parsed = parseCountTag(unwrapTagText(next[i]));
    if (!parsed) continue;
    if (insertAnchor === -1) insertAnchor = i;
    if (!decremented && parsed.kind === replaceGender) {
      decremented = true;
      if (parsed.count !== null) {
        if (parsed.count <= 1) {
          next[i] = "";
        } else {
          next[i] = formatCountTag(parsed.count - 1, replaceGender);
        }
      }
    }
  }

  let incremented = false;
  for (let i = 0; i < next.length; i++) {
    if (!next[i]) continue;
    const parsed = parseCountTag(unwrapTagText(next[i]));
    if (parsed && parsed.kind === targetGender) {
      next[i] = formatCountTag(parsed.count === null ? null : parsed.count + 1, targetGender);
      incremented = true;
      break;
    }
  }
  next = next.filter(Boolean);
  if (!incremented) {
    const addedTag = formatCountTag(1, targetGender);
    if (insertAnchor >= 0 && insertAnchor <= next.length) {
      next.splice(insertAnchor, 0, addedTag);
    } else {
      next.unshift(addedTag);
    }
  }
  return next;
}

/**
 * Rewrite a single-subject (or targeted-gender) count tag for Replace while
 * keeping `solo`, scene tags, and multiline prose/Text blocks intact.
 */
export function replaceSingleCountTag(
  prompt: string,
  targetGender: CharacterGender | null,
  replaceGender?: CharacterGender | null,
): string {
  if (!prompt.trim()) return prompt;
  return mapTagLine(prompt, (line) => {
    let items = splitTagLineItems(line).filter((item) => {
      const clean = unwrapTagText(item);
      return clean !== "no humans" && clean !== "0girls" && clean !== "0boys" && clean !== "0others";
    });
    if (!targetGender) return joinTagLineItems(items);

    if (replaceGender) {
      const hasReplaceGenderTag = items.some(
        (item) => parseCountTag(unwrapTagText(item))?.kind === replaceGender,
      );
      if (hasReplaceGenderTag) {
        return joinTagLineItems(adjustMultiGenderCounts(items, targetGender, replaceGender));
      }
    }

    let replaced = false;
    items = items.map((item) => {
      const parsed = parseCountTag(unwrapTagText(item));
      if (!replaced && parsed) {
        replaced = true;
        return formatCountTag(parsed.count !== null && parsed.count > 1 ? parsed.count : 1, targetGender);
      }
      return item;
    });

    if (!replaced) {
      items.unshift(formatCountTag(1, targetGender));
    }
    return joinTagLineItems(items);
  });
}

/**
 * Increment or add a count tag for Add while removing `solo` and `no humans`
 * and keeping multiline prose/Text blocks intact.
 */
export function bumpCountTagForAdd(
  prompt: string,
  addedGender: CharacterGender | null,
): string {
  if (!prompt.trim()) return prompt;
  return mapTagLine(prompt, (line) => {
    const items = splitTagLineItems(line).filter((item) => {
      const clean = unwrapTagText(item);
      return (
        clean !== "solo" &&
        clean !== "no humans" &&
        clean !== "0girls" &&
        clean !== "0boys" &&
        clean !== "0others"
      );
    });

    const countIndices: number[] = [];
    for (let i = 0; i < items.length; i++) {
      if (parseCountTag(unwrapTagText(items[i])) !== null) countIndices.push(i);
    }

    if (addedGender) {
      const matchIdx = countIndices.find((i) => parseCountTag(unwrapTagText(items[i]))?.kind === addedGender);
      if (matchIdx !== undefined) {
        const parsed = parseCountTag(unwrapTagText(items[matchIdx]))!;
        items[matchIdx] = formatCountTag(parsed.count === null ? null : parsed.count + 1, addedGender);
        return joinTagLineItems(items);
      }
      const newTag = formatCountTag(1, addedGender);
      if (countIndices.length > 0) {
        items.splice(countIndices[countIndices.length - 1] + 1, 0, newTag);
      } else {
        items.unshift(newTag);
      }
      return joinTagLineItems(items);
    }

    if (countIndices.length === 1) {
      const idx = countIndices[0];
      const parsed = parseCountTag(unwrapTagText(items[idx]))!;
      items[idx] = formatCountTag(parsed.count === null ? null : parsed.count + 1, parsed.kind);
    }
    return joinTagLineItems(items);
  });
}

/** Normalize a card prompt for a NovelAI character box (drops `1girl`/`solo`, keeps `girl`/`boy`/`other`). */
export function normalizeBoxCharacterPrompt(prompt: string): string {
  const { look } = splitCountTags(prompt.trim());
  return look.trim() || prompt.trim();
}

/** Strip leading/redundant count and `solo` tags when inserting into a prompt that carries its own counts. */
export function stripLeadingCountAndSolo(prompt: string): string {
  const trimmed = prompt.trim();
  if (!trimmed) return "";
  const kept: string[] = [];
  for (const chunk of splitTopLevel(trimmed)) {
    const clean = unwrapTagText(chunk);
    if (clean === "solo") continue;
    if (parseCountTag(clean) !== null) continue;
    kept.push(chunk);
  }
  return kept.join(", ").trim() || trimmed;
}

function appendNegativeText(currentNegative: string, toAdd: string): string {
  const clean = toAdd.trim();
  if (!clean) return currentNegative;
  if (currentNegative.toLowerCase().includes(clean.toLowerCase())) return currentNegative;
  const base = currentNegative.trim().replace(/,+$/, "").trimEnd();
  return base ? `${base}, ${clean}` : clean;
}

function removeNegativeSubstring(currentNegative: string, toRemove: string): string {
  const needle = toRemove.trim();
  if (!needle || !currentNegative.trim()) return currentNegative;
  const idx = currentNegative.toLowerCase().indexOf(needle.toLowerCase());
  if (idx === -1) return currentNegative;
  const before = currentNegative.slice(0, idx);
  const after = currentNegative.slice(idx + needle.length);
  return `${before}${after}`
    .replace(/,\s*,+/g, ", ")
    .replace(/^\s*,\s*|\s*,\s*$/g, "")
    .trim();
}

function pickEmptyOrNewBox(boxes: readonly SceneCharacterBoxInput[], maxBoxes: number): number | null {
  const empty = boxes.find((b) => b.prompt.trim() === "");
  if (empty) return empty.index;
  if (boxes.length < maxBoxes) return -1;
  return null;
}

function hasAnyCountOrSolo(prompt: string): boolean {
  return splitUnwrappedTokens(prompt).some((t) => t === "solo" || parseCountTag(t) !== null);
}

function insertAfterCountTags(
  prompt: string,
  characterText: string,
  preferredGender?: CharacterGender | null,
): string {
  const cleanChar = characterText.trim();
  if (!cleanChar) return prompt;
  return mapTagLine(prompt, (line) => {
    const items = splitTagLineItems(line);
    if (items.length === 0) return cleanChar;
    let insertAt = 0;
    if (preferredGender) {
      const prefIdx = items.findIndex((item) => parseCountTag(unwrapTagText(item))?.kind === preferredGender);
      if (prefIdx !== -1) {
        insertAt = prefIdx + 1;
        if (insertAt < items.length && unwrapTagText(items[insertAt]) === "solo") {
          insertAt++;
        }
      }
    }
    if (insertAt === 0) {
      while (insertAt < items.length) {
        const clean = unwrapTagText(items[insertAt]);
        if (parseCountTag(clean) !== null || clean === "solo") {
          insertAt++;
        } else {
          break;
        }
      }
    }
    const next = [...items.slice(0, insertAt), cleanChar, ...items.slice(insertAt)];
    return joinTagLineItems(next);
  });
}

function appendToTagLine(prompt: string, text: string): string {
  const clean = text.trim();
  if (!clean) return prompt;
  if (!prompt.trim()) return clean;
  return mapTagLine(prompt, (line) => {
    const base = line.trim().replace(/,+$/, "").trimEnd();
    return base ? `${base}, ${clean}` : clean;
  });
}

function replaceExistingSavedCardInPrompt(
  prompt: string,
  negative: string,
  character: { prompt: string; negative: string },
  otherSavedCards: ReadonlyArray<{ id: string; prompt: string; negative: string }>,
  cardGender: CharacterGender | null,
  replaceGender?: CharacterGender | null,
): { prompt: string; negative: string } | null {
  type Candidate = { needle: string; card: { id: string; prompt: string; negative: string } };
  const candidates: Candidate[] = [];
  for (const card of otherSavedCards) {
    const full = card.prompt.trim();
    const stripped = stripLeadingCountAndSolo(full);
    if (full.length >= 4) candidates.push({ needle: full, card });
    if (stripped.length >= 4 && stripped.toLowerCase() !== full.toLowerCase()) {
      candidates.push({ needle: stripped, card });
    }
  }
  candidates.sort((a, b) => b.needle.length - a.needle.length);

  const lowerPrompt = prompt.toLowerCase();
  for (const cand of candidates) {
    const lowerNeedle = cand.needle.toLowerCase();
    let idx = lowerPrompt.indexOf(lowerNeedle);
    while (idx !== -1) {
      const beforeChar = idx === 0 ? "" : prompt[idx - 1];
      const afterIdx = idx + cand.needle.length;
      const afterChar = afterIdx >= prompt.length ? "" : prompt[afterIdx];
      const leftOk = !beforeChar || /[\s,([{]/.test(beforeChar);
      const rightOk = !afterChar || /[\s,)\]}]/.test(afterChar);
      if (leftOk && rightOk) {
        const needleHasCount = hasAnyCountOrSolo(cand.needle);
        const beforeText = prompt.slice(0, idx);
        const afterText = prompt.slice(afterIdx);
        const outsideHasCount = hasAnyCountOrSolo(`${beforeText} ${afterText}`);
        const replacementText =
          needleHasCount && !outsideHasCount
            ? character.prompt.trim()
            : stripLeadingCountAndSolo(character.prompt);
        let nextPrompt = `${beforeText}${replacementText}${afterText}`;
        const oldGender = detectCharacterGender(cand.card.prompt);
        if (hasAnyCountOrSolo(nextPrompt)) {
          nextPrompt = replaceSingleCountTag(nextPrompt, cardGender, replaceGender ?? oldGender);
        }
        const cleanedNeg = cand.card.negative.trim()
          ? removeNegativeSubstring(negative, cand.card.negative)
          : negative;
        return {
          prompt: nextPrompt,
          negative: appendNegativeText(cleanedNeg, character.negative),
        };
      }
      idx = lowerPrompt.indexOf(lowerNeedle, idx + 1);
    }
  }
  return null;
}

/**
 * Deterministic no-LLM character insert/replace across both NovelAI box mode
 * and standard single-prompt models.
 */
export function applyPlainCharacterInsert(
  opts: ApplyPlainCharacterInsertOptions,
): ApplyPlainCharacterInsertResult {
  const {
    prompt,
    negative,
    usesBoxes,
    boxNegative,
    boxes,
    maxBoxes,
    character,
    mode,
    targetBoxIndex,
    replaceGender,
    otherSavedCards = [],
  } = opts;

  const cardGender = detectCharacterGender(character.prompt);
  const charNeg = character.negative.trim();

  if (usesBoxes) {
    const boxText = normalizeBoxCharacterPrompt(character.prompt);
    if (mode === "replace") {
      if (targetBoxIndex != null && targetBoxIndex >= 0 && targetBoxIndex < boxes.length) {
        const oldGender = detectCharacterGender(boxes[targetBoxIndex].prompt);
        const nextPrompt = prompt.trim()
          ? replaceSingleCountTag(prompt, cardGender, replaceGender ?? oldGender)
          : prompt;
        const nextNeg = boxNegative ? negative : appendNegativeText(negative, charNeg);
        return {
          prompt: nextPrompt,
          negative: nextNeg,
          boxWrite: {
            index: targetBoxIndex,
            prompt: boxText,
            negative: boxNegative ? charNeg : "",
          },
        };
      }

      const boxIdx = pickEmptyOrNewBox(boxes, maxBoxes);
      const nextPrompt = prompt.trim()
        ? replaceSingleCountTag(prompt, cardGender, replaceGender)
        : prompt;
      if (boxIdx !== null) {
        const nextNeg = boxNegative ? negative : appendNegativeText(negative, charNeg);
        return {
          prompt: nextPrompt,
          negative: nextNeg,
          boxWrite: {
            index: boxIdx,
            prompt: boxText,
            negative: boxNegative ? charNeg : "",
          },
        };
      }
      // Fallback when maxBoxes === 0: fall through to non-box prompt replacement below.
    } else {
      const boxIdx = pickEmptyOrNewBox(boxes, maxBoxes);
      const filled = boxes.filter((b) => b.enabled && b.prompt.trim() !== "");
      const hasCountOrSolo = hasAnyCountOrSolo(prompt);
      const hasNoHumans = splitUnwrappedTokens(prompt).includes("no humans");
      let nextPrompt = prompt;
      if (prompt.trim()) {
        if (hasCountOrSolo) {
          nextPrompt = bumpCountTagForAdd(prompt, cardGender);
        } else if (filled.length > 0) {
          // Base prompt omitted count tags while using box(es): synthesize total counts
          // only when genders are clear; otherwise leave base prompt untouched.
          const cast = [...filled.map((b) => detectCharacterGender(b.prompt)), cardGender];
          if (cast.every((g): g is CharacterGender => g !== null)) {
            const counts = { girl: 0, boy: 0, other: 0 };
            for (const g of cast) counts[g]++;
            const countTags = (["girl", "boy", "other"] as const)
              .filter((g) => counts[g] > 0)
              .map((g) => formatCountTag(counts[g], g));
            nextPrompt = mapTagLine(prompt, (line) => joinTagLineItems([...countTags, ...splitTagLineItems(line)]));
          }
        } else if (hasNoHumans) {
          nextPrompt = replaceSingleCountTag(prompt, cardGender);
        }
      }
      if (boxIdx !== null) {
        const nextNeg = boxNegative ? negative : appendNegativeText(negative, charNeg);
        return {
          prompt: nextPrompt,
          negative: nextNeg,
          boxWrite: {
            index: boxIdx,
            prompt: boxText,
            negative: boxNegative ? charNeg : "",
          },
        };
      }
      // Every box slot full: fall through to appending into the main prompt.
    }
  }

  // Non-box mode (or box mode fallback when all slots are full and no box target was replaced)
  if (!prompt.trim()) {
    return {
      prompt: character.prompt.trim(),
      negative: appendNegativeText(negative, charNeg),
      boxWrite: null,
    };
  }

  if (mode === "replace") {
    const swapped = replaceExistingSavedCardInPrompt(
      prompt,
      negative,
      character,
      otherSavedCards,
      cardGender,
      replaceGender,
    );
    if (swapped) {
      return { ...swapped, boxWrite: null };
    }
    const nextPrompt = replaceSingleCountTag(prompt, cardGender, replaceGender);
    const hasCount = hasAnyCountOrSolo(nextPrompt);
    const insertText = hasCount ? stripLeadingCountAndSolo(character.prompt) : character.prompt.trim();
    const withChar = hasCount
      ? insertAfterCountTags(nextPrompt, insertText, cardGender ?? replaceGender)
      : mapTagLine(nextPrompt, (line) => joinTagLineItems([insertText, ...splitTagLineItems(line)]));
    return {
      prompt: withChar,
      negative: appendNegativeText(negative, charNeg),
      boxWrite: null,
    };
  }

  const tokens = splitUnwrappedTokens(prompt);
  const hasSubject =
    hasAnyCountOrSolo(prompt) || tokens.includes("no humans") || detectCharacterGender(prompt) !== null;
  let nextPrompt = prompt;
  let insertText = character.prompt.trim();
  if (hasSubject) {
    nextPrompt = bumpCountTagForAdd(prompt, cardGender);
    if (hasAnyCountOrSolo(nextPrompt)) {
      insertText = stripLeadingCountAndSolo(character.prompt);
    }
  }
  return {
    prompt: appendToTagLine(nextPrompt, insertText),
    negative: appendNegativeText(negative, charNeg),
    boxWrite: null,
  };
}
