/**
 * The user's saved NovelAI characters, as a block of the V5 rewrite's system
 * prompt, so "an image of Julie" means the saved Julie Evergreen rather than
 * whoever the model would otherwise make up.
 *
 * Every saved character fits when the library is within `NAI_SAVED_CHARACTER_LIMIT`.
 * When a library is larger than that cap, characters referenced in the current
 * message, earlier session turns, prompt context, or active Precise References
 * are prioritized first, and remaining slots are filled by recency so the
 * prompt budget is respected without silently dropping older characters that
 * the user asked for.
 *
 * Leaf util, like `naiPrompt.ts`: it takes plain data and imports no store.
 */

import { normalizeTag } from "./characterDetect.js";
import { learnMemoryRule } from "./characterMemory.js";
import { namesCharacter } from "./contentSafety.js";

/**
 * Which side wins when a saved canon character's card disagrees with canon:
 * the saved details (the default) or the canon look. The user picks after
 * seeing the differences the first rewrite lists in its CANON field.
 */
export type NaiCanonPriority = "saved" | "canon";

export interface NaiSavedCharacter {
  id?: string;
  name: string;
  prompt: string;
  negative: string;
  /** Name of the character this is a variant of (another look), if any. */
  variantOf?: string;
  /** Parent card id when this entry is a variant of another saved character. */
  parentId?: string | null;
  /**
   * The character's memory notes (personality, story, relationships), already
   * cut to size, for the characters the request refers to. Empty or missing
   * for the rest.
   */
  notes?: string;
}

export interface NaiSavedCharacterSelectionOptions {
  /** Current user message (highest priority). */
  currentText?: string;
  /** Earlier user messages from the active conversation. */
  earlierUserTexts?: readonly string[];
  /** Passive context (existing/live prompt boxes, earlier assistant turns). */
  contextTexts?: readonly string[];
  /** Saved character ids currently attached as Precise References. */
  activeCharacterIds?: ReadonlySet<string> | readonly string[];
  /** Maximum number of characters to return (defaults to `NAI_SAVED_CHARACTER_LIMIT`). */
  limit?: number;
}

/** Most saved characters sent per request. */
export const NAI_SAVED_CHARACTER_LIMIT = 40;

/** Longest saved prompt or UC sent per character, in characters. */
const FIELD_LIMIT = 800;

/** Common words excluded from fuzzy name-token matching so generic prose does not trigger false positives. */
const FUZZY_STOPWORDS = new Set([
  "the", "and", "for", "are", "but", "not", "you", "all", "can", "had", "her",
  "was", "one", "our", "out", "day", "get", "has", "him", "his", "how", "man",
  "new", "now", "old", "see", "two", "way", "who", "boy", "did", "its", "let",
  "put", "say", "she", "too", "use", "von", "van", "der", "den", "del", "des",
  "mrs", "miss", "little", "young", "big", "girl", "lady", "kid", "child",
  "that", "with", "have", "this", "will", "your", "from", "they", "been",
  "were", "what", "when", "make", "like", "time", "just", "know",
  "take", "into", "year", "good", "some", "them", "than", "then", "look",
  "only", "come", "over", "also", "back", "work", "well", "even", "want",
  "give", "most", "very", "much", "such", "here", "more", "same", "keep",
  "stay", "fill", "rest", "dark", "warm", "cold", "cool", "high", "long",
  "short", "left", "right", "side", "full", "near", "next", "hair", "eyes",
  "face", "hand", "body", "head", "bar", "ramen", "sitting", "standing",
]);

/** Generic Danbooru tags skipped when scoring appearance-tag overlap. */
const GENERIC_APPEARANCE_TAGS = new Set([
  "1girl", "girl", "girls", "2girls", "3girls", "multiple girls",
  "1boy", "boy", "boys", "2boys", "3boys", "multiple boys",
  "1other", "other", "others", "solo", "solo focus", "no humans",
  "long hair", "short hair", "medium hair", "very long hair",
  "black hair", "brown hair", "blonde hair", "pink hair", "blue hair", "white hair",
  "blue eyes", "red eyes", "brown eyes", "green eyes", "yellow eyes", "purple eyes",
  "smile", "blush", "open mouth", "closed mouth", "looking at viewer",
  "standing", "sitting", "lying", "kneeling",
  "white background", "simple background", "transparent background",
  "school uniform", "white shirt", "shirt", "skirt", "pleated skirt", "ribbon",
  "upper body", "portrait", "full body", "cowboy shot",
  "high complexity", "depthness", "medium shot",
]);

function clip(text: string): string {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length > FIELD_LIMIT ? `${flat.slice(0, FIELD_LIMIT).trimEnd()} …` : flat;
}

function normalizeText(text: string): string {
  return text.normalize("NFKC").toLowerCase().replace(/[’‘]/g, "'").replace(/_/g, " ");
}

function stripVariantQualifier(name: string): { bare: string; qualifier: string } {
  const match = /^(.+?)\s*\(([^)]+)\)\s*$/.exec(name.trim());
  if (!match) return { bare: name.trim(), qualifier: "" };
  return { bare: match[1].trim(), qualifier: match[2].trim() };
}

function isPureNonLatin(phrase: string): boolean {
  return /[^\x00-\x7F]/u.test(phrase) && !/[a-z0-9]/i.test(phrase);
}

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function containsWholePhrase(normalizedText: string, phrase: string): boolean {
  const cleanPhrase = normalizeText(phrase).trim();
  if (!cleanPhrase) return false;
  if (isPureNonLatin(cleanPhrase)) {
    return normalizedText.includes(cleanPhrase);
  }
  if (cleanPhrase.length < 2) return false;
  const parts = cleanPhrase.split(/[\s-]+/).filter(Boolean);
  if (parts.length === 0 || !parts.every((part) => normalizedText.includes(part))) {
    return false;
  }
  const body = parts.map(escapeRegExp).join("[\\s_-]+");
  const pattern = new RegExp(`(?<![\\p{L}\\p{N}])${body}(?![\\p{L}\\p{N}])`, "iu");
  return pattern.test(normalizedText);
}

function extractWords(text: string): string[] {
  return normalizeText(text)
    .split(/[^\p{L}\p{N}]+/u)
    .filter((w) => w.length >= 3 && !FUZZY_STOPWORDS.has(w));
}

/** Optimal String Alignment (restricted Damerau-Levenshtein) edit distance. */
function osaDistance(a: string, b: string): number {
  const m = a.length;
  const n = b.length;
  if (m === 0) return n;
  if (n === 0) return m;
  const dp: number[][] = Array.from({ length: m + 1 }, () => new Array<number>(n + 1).fill(0));
  for (let i = 0; i <= m; i++) dp[i][0] = i;
  for (let j = 0; j <= n; j++) dp[0][j] = j;
  for (let i = 1; i <= m; i++) {
    for (let j = 1; j <= n; j++) {
      const cost = a[i - 1] === b[j - 1] ? 0 : 1;
      let best = Math.min(
        dp[i - 1][j] + 1,
        dp[i][j - 1] + 1,
        dp[i - 1][j - 1] + cost,
      );
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
        best = Math.min(best, dp[i - 2][j - 2] + 1);
      }
      dp[i][j] = best;
    }
  }
  return dp[m][n];
}

function hasFuzzyTokenMatch(nameWords: readonly string[], requestTokens: readonly string[]): boolean {
  if (nameWords.length === 0 || requestTokens.length === 0) return false;
  for (const nw of nameWords) {
    for (const rw of requestTokens) {
      if ((rw.length >= 3 && nw.startsWith(rw)) || (nw.length >= 4 && rw.startsWith(nw))) {
        return true;
      }
      if (nw.length >= 4 && rw.length >= 4 && Math.abs(nw.length - rw.length) <= 2) {
        const maxDist = nw.length >= 7 && rw.length >= 7 ? 2 : 1;
        if (osaDistance(nw, rw) <= maxDist) return true;
      }
    }
  }
  return false;
}

function distinctivePromptTags(prompt: string): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const raw of prompt.split(",")) {
    const tag = normalizeTag(raw);
    if (tag.length < 4 || GENERIC_APPEARANCE_TAGS.has(tag) || seen.has(tag)) continue;
    seen.add(tag);
    out.push(tag);
  }
  return out;
}

function appearanceTagScore(
  tags: readonly string[],
  normalizedTexts: readonly string[],
  perMatch: number,
  cap: number,
): number {
  if (tags.length === 0 || normalizedTexts.length === 0) return 0;
  let total = 0;
  for (const tag of tags) {
    if (normalizedTexts.some((t) => containsWholePhrase(t, tag))) {
      total += perMatch;
      if (total >= cap) return cap;
    }
  }
  return total;
}

/**
 * Pick the saved characters sent to NovelAI V5 Enhance, up to `limit` (40).
 * When everything fits, returns all eligible cards in their original order.
 * When the library exceeds `limit`, characters referenced in the request,
 * session, prompt context, memory notes, or active Precise References rank
 * ahead of unrelated recent cards.
 */
export function selectNaiSavedCharacters<T extends NaiSavedCharacter>(
  characters: readonly T[],
  options: NaiSavedCharacterSelectionOptions = {},
): T[] {
  const limit = Math.max(0, options.limit ?? NAI_SAVED_CHARACTER_LIMIT);
  if (limit === 0) return [];

  const eligible = characters.filter((c) => c.name.trim() && c.prompt.trim());
  if (eligible.length <= limit) return eligible;

  const currentText = options.currentText?.trim() ?? "";
  const normalizedCurrent = currentText ? normalizeText(currentText) : "";
  const earlierUserTexts = (options.earlierUserTexts ?? []).filter((t) => t.trim());
  const normalizedEarlier = earlierUserTexts.map(normalizeText);
  const contextTexts = (options.contextTexts ?? []).filter((t) => t.trim());
  const normalizedContext = contextTexts.map(normalizeText);
  const activeIdSet = options.activeCharacterIds instanceof Set
    ? options.activeCharacterIds
    : new Set(options.activeCharacterIds ?? []);

  const currentTokens = currentText ? extractWords(currentText) : [];
  const earlierTokens = Array.from(new Set(earlierUserTexts.flatMap(extractWords)));
  const secondaryTagTexts = [...normalizedEarlier, ...normalizedContext];

  const topLevelKeyByBare = new Map<string, string>();
  for (const card of eligible) {
    if (card.parentId || card.variantOf) continue;
    const bareKey = normalizeText(stripVariantQualifier(card.name).bare);
    if (bareKey && !topLevelKeyByBare.has(bareKey)) {
      topLevelKeyByBare.set(bareKey, card.id || `name:${bareKey}`);
    }
  }

  const scored = eligible.map((card, order) => {
    const { bare, qualifier } = stripVariantQualifier(card.name);
    const bareNorm = normalizeText(bare);
    const isTopLevel = !card.parentId && !card.variantOf;
    const nTokens = bare ? extractWords(bare) : [];
    let score = 0;

    if (normalizedCurrent) {
      const qualifierMatch = Boolean(qualifier && containsWholePhrase(normalizedCurrent, qualifier));
      if (bare && containsWholePhrase(normalizedCurrent, bare)) {
        score += 1200 + (qualifierMatch ? 100 : 0) + (isTopLevel ? 10 : 0);
      } else if (namesCharacter(card.name, currentText)) {
        score += 1000 + (qualifierMatch ? 100 : 0) + (isTopLevel ? 10 : 0);
      } else if (hasFuzzyTokenMatch(nTokens, currentTokens)) {
        score += 280 + (qualifierMatch ? 40 : 0) + (isTopLevel ? 5 : 0);
      }
    }

    if (normalizedEarlier.length > 0) {
      const qualifierMatch = Boolean(
        qualifier && normalizedEarlier.some((t) => containsWholePhrase(t, qualifier)),
      );
      if (bare && normalizedEarlier.some((t) => containsWholePhrase(t, bare))) {
        score += 900 + (qualifierMatch ? 50 : 0) + (isTopLevel ? 5 : 0);
      } else if (earlierUserTexts.some((t) => namesCharacter(card.name, t))) {
        score += 750 + (qualifierMatch ? 50 : 0) + (isTopLevel ? 5 : 0);
      } else if (hasFuzzyTokenMatch(nTokens, earlierTokens)) {
        score += 180 + (isTopLevel ? 5 : 0);
      }
    }

    if (card.id && activeIdSet.has(card.id)) {
      score += 700;
    }

    if (card.notes?.trim()) {
      score += 600;
    }

    if (normalizedContext.length > 0) {
      const cleanPrompt = normalizeText(card.prompt).replace(/\s+/g, " ").trim();
      const matchedBareOrPrompt =
        (bare && normalizedContext.some((t) => containsWholePhrase(t, bare))) ||
        (cleanPrompt.length >= 8 && normalizedContext.some((t) => t.includes(cleanPrompt)));
      if (matchedBareOrPrompt) {
        score += 500 + (isTopLevel ? 5 : 0);
      } else if (contextTexts.some((t) => namesCharacter(card.name, t))) {
        score += 400 + (isTopLevel ? 5 : 0);
      }
    }

    const tags = distinctivePromptTags(card.prompt);
    const currentTagScore = normalizedCurrent
      ? appearanceTagScore(tags, [normalizedCurrent], 20, 80)
      : 0;
    const secondaryTagScore = secondaryTagTexts.length > 0
      ? appearanceTagScore(tags, secondaryTagTexts, 10, 40)
      : 0;
    score += Math.min(90, currentTagScore + secondaryTagScore);

    let familyKey: string;
    if (card.parentId) {
      familyKey = card.parentId;
    } else if (card.variantOf) {
      const variantParentBare = normalizeText(stripVariantQualifier(card.variantOf).bare);
      familyKey = topLevelKeyByBare.get(variantParentBare) ?? `name:${variantParentBare}`;
    } else {
      familyKey = card.id || `name:${bareNorm}`;
    }

    return { card, order, score, familyKey };
  });

  const strongFamilies = new Set<string>();
  for (const item of scored) {
    if (item.score >= 400 && item.familyKey) {
      strongFamilies.add(item.familyKey);
    }
  }
  if (strongFamilies.size > 0) {
    for (const item of scored) {
      if (strongFamilies.has(item.familyKey) && item.score < 350) {
        item.score = 350;
      }
    }
  }

  scored.sort((a, b) => b.score - a.score || a.order - b.order);
  return scored.slice(0, limit).map((item) => item.card);
}

/** The SAVED CHARACTERS block, or "" when there are none to send. */
export function naiSavedCharacterDirective(
  characters: NaiSavedCharacter[],
  canonPriority: NaiCanonPriority = "saved",
  selection?: NaiSavedCharacterSelectionOptions,
): string {
  const roster = selectNaiSavedCharacters(characters, selection);
  if (roster.length === 0) return "";
  const entries = roster
    .map((c) => {
      const lines = [
        `- Name: ${c.name.trim()}${c.variantOf ? ` (a variant of ${c.variantOf.trim()})` : ""}`,
        `  Appearance: ${clip(c.prompt)}`,
      ];
      if (c.negative.trim()) lines.push(`  Avoid: ${clip(c.negative)}`);
      const notes = c.notes?.trim();
      if (notes) lines.push(`  Memory:\n${notes.split("\n").map((l) => `    ${l}`).join("\n")}`);
      return lines.join("\n");
    })
    .join("\n");
  const memoryRule = roster.some((c) => c.notes?.trim())
    ? "\n- Memory is the user's notes on who a saved character is: personality, story, relationships, habits. It exists only to help you write the prompt for that character. When they are in the image, turn what fits the scene into things a picture can show where the request leaves room, such as their expression, how they hold themselves, an item they always carry, or a companion who belongs in the scene. It never overrides the request or the saved appearance, a story fact goes in only when the scene calls for it and as something visible, and it never brings in someone the text does not refer to. Memory never decides where a character is, what they sit at or stand behind, or which parts of them show; the request and the layout rules do. Leave out notes about their position relative to people or things, clothing this scene would hide, and transparent, see-through, ghostly or glass-like looks, unless the user's text asks for them."
    : "";
  return `SAVED CHARACTERS
The user has saved these characters of their own. Each has a name, the prompt text that draws them, and things to avoid when drawing them${memoryRule ? ", and some have memory notes" : ""}.
${entries}

- When the user's text refers to a person by a saved character's full name, by part of it (a first name or a surname alone), or by a close approximation of it (a nickname, a short form, a misspelling), that person is the saved character. Use them; do not ask and do not invent someone new.
- The exception is text that plainly means someone else: a series, a surname or a description that does not fit the saved character ("Julie from Persona" is not a saved Julie Evergreen whose saved text has nothing to do with Persona). Context that fits the saved character, such as the series their name or saved text belongs to, still means the saved character ("Brock from Pokemon" is a saved Brock who is the Pokemon Brock). A bare name with no such context always means the saved character.
- If more than one saved character could fit, pick the closest match on the name. Never merge two saved characters into one.
- A variant is another look of the character it belongs to (another outfit or style), not a different person. A reference to the character uses the character's own entry, unless the text asks for what a variant's name describes, such as "Julie in her swimsuit" for a variant named "Julie Evergreen (swimsuit)". Either way the CHAR block names the character, not the variant label.
- A saved character the text refers to gets their own CHAR block. Its identity section uses the saved name, then the saved appearance. Rewrite the appearance into the CHAR block's sections and V5 form as you go, but keep every detail it gives: hair, eyes, body, features and outfit, except parts of the outfit the framing or an object in front of them hides in this image.
- Some saved characters are canon characters you already know, such as Brock from Pokemon: their name or saved text matches a known character. For those, use both. Write their danbooru character and series tags and draw on your own knowledge of their canon look, and add the saved details on top. ${
    canonPriority === "saved"
      ? "Where the saved text and canon differ, the saved text wins, because the user saved it on purpose."
      : "Where the saved text and canon differ, canon wins: the user asked for the canon look over their saved details. Saved details canon says nothing about still apply."
  }
- Whenever a saved canon character is in the image and their saved text disagrees with canon on something (hair, eyes, build, outfit, features), list every disagreement in a CANON field after the CHAR blocks and before any NOTE line: the label CANON: on its own line, then one line per difference in the form <name>: <what> (saved: <saved detail>; canon: <canon detail>). List them whichever side won. Leave the field out when nothing differs.
- A saved character you do not recognise is the user's original. Their appearance comes only from the saved text, never from a canon character who happens to share the name.
- The user's text wins over both the saved text and canon where it changes something. If they ask for her in a swimsuit, the swimsuit replaces the saved outfit; everything else saved still holds.
- Add a saved character's avoid list to UC, skipping anything already there and anything that would rule out another character in the image or something the user asked for.
- A saved character's appearance counts as something the user gave you, so it is not invention.
- Never bring in a saved character the text does not refer to. This list is reference, not a cast.${memoryRule}${
    memoryRule
      ? `\n${learnMemoryRule("Put facts to save in a MEMORY field after the CHAR blocks and any CANON field, before any NOTE line: the label MEMORY: on its own line, then the facts.")}`
      : ""
  }`;
}
