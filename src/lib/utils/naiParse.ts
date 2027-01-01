/**
 * Parse, normalize and validate the labelled-field response from the V5 rewrite.
 *
 * The rewrite is asked for `BASE:` / `UC:` / `CHAR n:` blocks and nothing else.
 * Local models ignore that some of the time, so this file is written to salvage
 * a usable answer from a sloppy one rather than to reject it: fences get
 * stripped, a preamble before the first label gets dropped, and an unclosed
 * weight span gets closed. Only what cannot be salvaged becomes a validator
 * problem, and a problem buys exactly one retry.
 *
 * Leaf util. It must not import any store.
 */

import { NAI_PRESET_UC_JUNK, NAI_QUALITY_FILLER } from "./naiPrompt.js";
import { fieldTags, isProseLine, removeTag, tagKind } from "./naiOutfits.js";
import { layoutProseProblems, tidyNaiLayout } from "./naiLayout.js";
import { splitReply } from "./enhanceChat.js";
import { isEmptyPlaceholder, stripEmptyPlaceholder } from "./emptyPlaceholder.js";

/** What one full rewrite turn (attempt plus optional retry) produced. */
export interface NaiRewriteResult {
  parsed: NaiParsedResponse;
  /** Validator problems that survived the retry. Advisory: the modal still opens. */
  problems: string[];
}

export interface NaiParsedResponse {
  base: string;
  uc: string;
  /** One entry per `CHAR n:` block, in the order the model returned them. */
  characters: string[];
  /**
   * The `CHAR n UC:` line of each box, aligned with `characters`: that box's
   * own undesired content, or null when the rewrite wrote none for it.
   */
  characterUcs: (string | null)[];
  /** Optional saved MooshieUI character name bound per character box (`CHAR n SAVED:`). */
  characterSavedNames?: (string | null)[];
  /** Optional direct canon character flags per box (`CHAR n CANON: true` / JSON `canon_character`). */
  characterCanonFlags?: (boolean | null)[];
  /** A trailing `NOTE:` line, shown in the modal banner. Empty when absent. */
  note: string;
  /**
   * The `CANON:` field: one line per way a saved canon character's card
   * differs from canon, so the modal can ask which side should win. Empty
   * when absent.
   */
  canon: string[];
  /**
   * The `MEMORY:` field: facts about saved characters to save to their memory
   * files, one `name | file.md | fact` line each. Empty when absent.
   */
  memory: string[];
}

/**
 * Write prompt fields back out in the labelled shape a rewrite answers in.
 *
 * The session records this instead of the model's raw answer, so that a later
 * turn revises the prompt the user actually applied: the raw text still holds
 * whatever the cleanup after parsing took out, and its MEMORY, CANON and NOTE
 * lines are one-off remarks that should not be replayed as history. Empty
 * boxes are left out, which is how the format says a character is absent.
 */
export function serializeNaiFields(fields: {
  base: string;
  uc: string;
  characters: readonly string[];
  characterUcs?: readonly (string | null | undefined)[];
}): string {
  const base = fields.base.trim();
  if (!base) return "";
  const parts = [`BASE:\n${base}`, `UC:\n${fields.uc.trim()}`.trimEnd()];
  let n = 0;
  fields.characters.forEach((box, i) => {
    const text = box.trim();
    if (!text) return;
    n += 1;
    parts.push(`CHAR ${n}:\n${text}`);
    const uc = fields.characterUcs?.[i]?.trim();
    if (uc) parts.push(`CHAR ${n} UC:\n${uc}`);
  });
  return parts.join("\n\n");
}

/** Em dash and en dash. NovelAI treats both as prompt poison. */
const LONG_DASHES = /[–—]/;

const FENCE_LINE = /^\s*```/;

type Field = "base" | "uc" | "char" | "charUc" | "charSaved" | "charCanon" | "note" | "canon" | "memory" | null;

function compileFieldMatchers(
  field: Exclude<Field, null>,
  bodyPattern: string,
): { field: Exclude<Field, null>; patterns: [RegExp, RegExp, RegExp] } {
  return {
    field,
    patterns: [
      new RegExp(
        `^\\s*(?:#{1,6}\\s+)?(?:\\*\\*)?(?:${bodyPattern})(?:\\*\\*)?\\s*:\\s*(?:\\*\\*\\s*)?`,
        "i",
      ),
      new RegExp(
        `^\\s*#{1,6}\\s+(?:\\*\\*)?(?:${bodyPattern})(?:\\*\\*)?\\s*$`,
        "i",
      ),
      new RegExp(`^\\s*\\*\\*(?:${bodyPattern})\\*\\*\\s*$`, "i"),
    ],
  };
}

/** `CHAR n UC:` and `CHAR n SAVED:` must stay ahead of `CHAR n:` so their suffixes are not swallowed. */
const FIELD_MATCHERS = [
  compileFieldMatchers("base", String.raw`base(?:\s*prompt)?`),
  compileFieldMatchers("uc", String.raw`(?:uc|undesired(?:\s*content)?|negative(?:\s*prompt)?)`),
  compileFieldMatchers(
    "charUc",
    String.raw`char(?:acter)?\s*(\d*)\s*(?:uc|undesired(?:\s*content)?|negative(?:\s*prompt)?)`,
  ),
  compileFieldMatchers(
    "charSaved",
    String.raw`char(?:acter)?\s*(\d*)\s*(?:saved|card|character[_\s]*name)`,
  ),
  compileFieldMatchers(
    "charCanon",
    String.raw`char(?:acter)?\s*(\d*)\s*canon`,
  ),
  compileFieldMatchers("char", String.raw`char(?:acter)?\s*\d*`),
  compileFieldMatchers("note", String.raw`note`),
  compileFieldMatchers("canon", String.raw`canon(?:\s*conflicts?)?`),
  compileFieldMatchers("memory", String.raw`memory`),
] as const;

function parseLabelLine(
  line: string,
): { field: Exclude<Field, null>; charNum: string; rest: string } | null {
  for (const matcher of FIELD_MATCHERS) {
    for (let i = 0; i < matcher.patterns.length; i++) {
      const m = line.match(matcher.patterns[i]);
      if (m) {
        return {
          field: matcher.field,
          charNum: m[1] ?? "",
          rest: i === 0 ? line.slice(m[0].length) : "",
        };
      }
    }
  }
  return null;
}

/**
 * Normalize Markdown-formatted `Text:` sub-block headings inside `BASE`
 * (e.g. `**Text:**`, `### Text:`) back to plain `Text:` so `splitTextBlock`
 * and `validateNaiResponse` treat them consistently.
 */
function normalizeTextSubheading(text: string): string {
  if (!text) return text;
  return text
    .split("\n")
    .map((line) => {
      const m = line.match(
        /^\s*(?:#{1,6}\s+(?:\*\*)?text(?:\*\*)?(?:\s*:\s*(?:\*\*)?|\s*$)|\*\*\s*text(?:\*\*)?\s*:\s*(?:\*\*)?|\*\*text\*\*\s*$)(.*)$/i,
      );
      if (!m) return line;
      const rest = (m[1] ?? "").trim();
      return rest ? `Text: ${rest}` : "Text:";
    })
    .join("\n");
}

/**
 * Pull the labelled fields out of a raw completion.
 *
 * Text before the first recognised label is normally discarded, which is what
 * makes a chatty "Sure, here you go" preamble harmless. It is kept in one case:
 * no BASE label anywhere and nothing else captured as base. A reasoning model
 * routinely emits the scene body first and only labels the character boxes
 * after it, so dropping that preamble drops the whole rewrite. Text with no
 * label anywhere is treated as a bare base prompt, because that is what a model
 * that ignored the output contract almost always produced.
 */
const THINK_BLOCK = /<(?:think|thought)>[\s\S]*?<\/(?:think|thought)>/gi;

function stripThinkBlocks(raw: string): string {
  return (raw ?? "").replace(THINK_BLOCK, "").trim();
}

export interface NaiParsedEnvelope {
  parsed: NaiParsedResponse;
  reply: string;
}

function unwrapJsonFence(raw: string): string {
  const trimmed = raw.trim();
  const fence = trimmed.match(/^```(?:json)?\s*\n?([\s\S]*?)\n?\s*```$/i);
  return fence ? fence[1].trim() : trimmed;
}

function asStringList(val: unknown): string[] {
  if (Array.isArray(val)) {
    return val
      .map((x) => (typeof x === "string" ? stripEmptyPlaceholder(x) : ""))
      .filter(Boolean);
  }
  if (typeof val === "string") {
    return canonLines(val.split(/\r?\n/));
  }
  return [];
}

function tryParseNaiJson(body: string): NaiParsedEnvelope | null {
  const unwrapped = unwrapJsonFence(body);
  const start = unwrapped.indexOf("{");
  const end = unwrapped.lastIndexOf("}");
  if (start === -1 || end <= start) return null;
  let obj: unknown;
  try {
    obj = JSON.parse(unwrapped.slice(start, end + 1));
  } catch {
    return null;
  }
  if (!obj || typeof obj !== "object" || Array.isArray(obj)) return null;
  const r = obj as Record<string, unknown>;
  const hasKnownKey =
    "base" in r ||
    "base_tags" in r ||
    "base_prose" in r ||
    "characters" in r ||
    "uc" in r ||
    "reply" in r;
  if (!hasKnownKey) return null;

  let base = typeof r.base === "string" ? stripEmptyPlaceholder(r.base) : "";
  if (!base) {
    const tags = typeof r.base_tags === "string" ? stripEmptyPlaceholder(r.base_tags) : "";
    const prose = typeof r.base_prose === "string" ? stripEmptyPlaceholder(r.base_prose) : "";
    base = [tags, prose].filter(Boolean).join("\n\n");
  }
  const textBlock = typeof r.text === "string" ? stripEmptyPlaceholder(r.text) : "";
  if (textBlock && !/^\s*Text\s*:/im.test(base)) {
    base = base ? `${base}\n\nText:\n${textBlock}` : `Text:\n${textBlock}`;
  }

  const rawChars = Array.isArray(r.characters) ? r.characters : [];
  const characters: string[] = [];
  const characterUcs: (string | null)[] = [];
  const characterSavedNames: (string | null)[] = [];
  const characterCanonFlags: (boolean | null)[] = [];
  for (const entry of rawChars) {
    if (typeof entry === "string") {
      const cleaned = stripEmptyPlaceholder(entry);
      if (cleaned) {
        characters.push(cleaned);
        characterUcs.push(null);
        characterSavedNames.push(null);
        characterCanonFlags.push(null);
      }
      continue;
    }
    if (entry && typeof entry === "object" && !Array.isArray(entry)) {
      const rec = entry as Record<string, unknown>;
      const prompt = typeof rec.prompt === "string" ? stripEmptyPlaceholder(rec.prompt) : "";
      if (!prompt) continue;
      const boxUcRaw =
        typeof rec.uc === "string"
          ? rec.uc
          : typeof rec.negative_prompt === "string"
            ? rec.negative_prompt
            : null;
      const savedRaw =
        typeof rec.saved_character === "string"
          ? rec.saved_character
          : typeof rec.savedCharacter === "string"
            ? rec.savedCharacter
            : typeof rec.character_name === "string"
              ? rec.character_name
              : null;
      const savedCleaned = savedRaw !== null ? stripEmptyPlaceholder(savedRaw) || null : null;
      const rawCanon = rec.canon_character ?? rec.canonCharacter;
      const canonFlag = typeof rawCanon === "boolean" ? rawCanon : null;
      characters.push(prompt);
      characterUcs.push(boxUcRaw !== null ? stripEmptyPlaceholder(boxUcRaw) : null);
      characterSavedNames.push(savedCleaned);
      characterCanonFlags.push(canonFlag);
    }
  }

  const reply = typeof r.reply === "string" ? r.reply.trim() : "";
  return {
    parsed: {
      base,
      uc: typeof r.uc === "string" ? stripEmptyPlaceholder(r.uc) : "",
      characters,
      characterUcs,
      characterSavedNames,
      characterCanonFlags,
      note: typeof r.note === "string" ? stripEmptyPlaceholder(r.note) : "",
      canon: asStringList(r.canon),
      memory: asStringList(r.memory),
    },
    reply,
  };
}

/**
 * Parse a completion into NovelAI fields plus any optional chat reply,
 * supporting JSON objects, `<think>`-stripped outputs, and labelled text.
 */
export function parseNaiEnvelope(raw: string, chat = false): NaiParsedEnvelope {
  const clean = stripThinkBlocks(raw);
  if (!clean) {
    return { parsed: parseNaiResponse(""), reply: "" };
  }
  if (chat) {
    const split = splitReply(clean);
    if (!split.prompt.trim() && split.reply) {
      return { parsed: parseNaiResponse(""), reply: split.reply };
    }
    const json = tryParseNaiJson(split.prompt);
    if (json) {
      const reply = [split.reply, json.reply].filter(Boolean).join("\n\n").trim();
      return { parsed: json.parsed, reply };
    }
    return { parsed: parseNaiResponse(split.prompt), reply: split.reply };
  }
  const json = tryParseNaiJson(clean);
  if (json) return json;
  return { parsed: parseNaiResponse(clean), reply: "" };
}

export function parseNaiResponse(raw: string): NaiParsedResponse {
  const clean = stripThinkBlocks(raw);
  const json = tryParseNaiJson(clean);
  if (json) return json.parsed;
  const lines = clean.replace(/\r\n/g, "\n").split("\n");
  const base: string[] = [];
  const uc: string[] = [];
  const chars: string[][] = [];
  // Keyed by the box it belongs to, so a UC line written after the wrong box
  // or numbered out of order still lands on its own character.
  const charUcs = new Map<number, string[]>();
  const charSaved = new Map<number, string[]>();
  const charCanon = new Map<number, string[]>();
  let ucTarget = -1;
  let savedTarget = -1;
  let canonTarget = -1;
  const note: string[] = [];
  const canon: string[] = [];
  const memory: string[] = [];

  let field: Field = null;
  let sawLabel = false;
  let sawBaseLabel = false;
  const preamble: string[] = [];

  for (const line of lines) {
    if (FENCE_LINE.test(line)) continue;

    const label = parseLabelLine(line);
    if (label) {
      field = label.field;
      sawLabel = true;
      switch (label.field) {
        case "base":
          sawBaseLabel = true;
          if (label.rest.trim()) base.push(label.rest);
          break;
        case "uc":
          if (label.rest.trim()) uc.push(label.rest);
          break;
        case "charUc": {
          const n = Number.parseInt(label.charNum, 10);
          ucTarget = Number.isFinite(n) && n > 0 ? n - 1 : chars.length - 1;
          if (!charUcs.has(ucTarget)) charUcs.set(ucTarget, []);
          if (label.rest.trim()) charUcs.get(ucTarget)!.push(label.rest);
          break;
        }
        case "charSaved": {
          const n = Number.parseInt(label.charNum, 10);
          savedTarget = Number.isFinite(n) && n > 0 ? n - 1 : chars.length - 1;
          if (!charSaved.has(savedTarget)) charSaved.set(savedTarget, []);
          if (label.rest.trim()) charSaved.get(savedTarget)!.push(label.rest);
          break;
        }
        case "charCanon": {
          const n = Number.parseInt(label.charNum, 10);
          canonTarget = Number.isFinite(n) && n > 0 ? n - 1 : chars.length - 1;
          if (!charCanon.has(canonTarget)) charCanon.set(canonTarget, []);
          if (label.rest.trim()) charCanon.get(canonTarget)!.push(label.rest);
          break;
        }
        case "char":
          chars.push([]);
          if (label.rest.trim()) chars[chars.length - 1].push(label.rest);
          break;
        case "note":
          if (label.rest.trim()) note.push(label.rest);
          break;
        case "canon":
          if (label.rest.trim()) canon.push(label.rest);
          break;
        case "memory":
          if (label.rest.trim()) memory.push(label.rest);
          break;
      }
      continue;
    }

    if (!sawLabel) {
      preamble.push(line);
      continue;
    }
    switch (field) {
      case "base":
        base.push(line);
        break;
      case "uc":
        uc.push(line);
        break;
      case "char":
        if (chars.length > 0) chars[chars.length - 1].push(line);
        break;
      case "charUc":
        charUcs.get(ucTarget)?.push(line);
        break;
      case "charSaved":
        charSaved.get(savedTarget)?.push(line);
        break;
      case "charCanon":
        charCanon.get(canonTarget)?.push(line);
        break;
      case "note":
        note.push(line);
        break;
      case "canon":
        canon.push(line);
        break;
      case "memory":
        memory.push(line);
        break;
      default:
        break;
    }
  }

  if (!sawLabel) {
    const bare = clean.replace(/^\s*```[^\n]*\n?|```\s*$/g, "").trim();
    return {
      base: normalizeTextSubheading(stripEmptyPlaceholder(bare)),
      uc: "",
      characters: [],
      characterUcs: [],
      characterSavedNames: [],
      characterCanonFlags: [],
      note: "",
      canon: [],
      memory: [],
    };
  }

  const joinedBase = joinField(base);
  const parseCanonBool = (lines: string[] | undefined): boolean | null => {
    const val = lines ? joinField(lines).trim().toLowerCase() : "";
    if (!val) return null;
    if (/^(?:true|yes|1)\b/.test(val)) return true;
    if (/^(?:false|no|0)\b/.test(val)) return false;
    return null;
  };
  const boxes = chars
    .map((c, i) => {
      const uc = charUcs.get(i);
      const saved = charSaved.get(i);
      return {
        prompt: joinField(c),
        uc: uc ? stripEmptyPlaceholder(joinField(uc)) : null,
        saved: saved ? stripEmptyPlaceholder(joinField(saved)) || null : null,
        canon: parseCanonBool(charCanon.get(i)),
      };
    })
    .filter((c) => !isEmptyPlaceholder(c.prompt));
  return {
    // The preamble is the base prompt whenever the model never labelled one:
    // it wrote the scene body first and started labelling at CHAR 1.
    base: normalizeTextSubheading(
      stripEmptyPlaceholder(joinedBase || (sawBaseLabel ? "" : joinField(stripLeadIn(preamble)))),
    ),
    uc: stripEmptyPlaceholder(joinField(uc)),
    characters: boxes.map((c) => c.prompt),
    characterUcs: boxes.map((c) => c.uc),
    characterSavedNames: boxes.map((c) => c.saved),
    characterCanonFlags: boxes.map((c) => c.canon),
    note: stripEmptyPlaceholder(joinField(note)),
    canon: canonLines(canon),
    memory: canonLines(memory),
  };
}

/** One difference per line, bullets, blanks, and placeholders dropped. */
function canonLines(lines: string[]): string[] {
  return lines
    .map((l) => stripEmptyPlaceholder(l.replace(/^\s*(?:[-*•]|\d+[.)])\s*/, "").trim()))
    .filter(Boolean);
}

/**
 * Drop the leading junk from a recovered preamble.
 *
 * A model whose label was swallowed upstream leaves the punctuation behind: a
 * bare `:` line where `BASE:` should have been. That is noise in a prompt, and
 * removing it here is safer than loosening `LABEL_BASE` to match a lone colon.
 */
function stripLeadIn(lines: string[]): string[] {
  let i = 0;
  while (i < lines.length && /^[\s:*#>-]*$/.test(lines[i])) i++;
  return lines.slice(i);
}

/** Collapse a captured block, keeping deliberate paragraph breaks in the body. */
function joinField(lines: string[]): string {
  return lines
    .join("\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/**
 * Close a weight span the model left hanging.
 *
 * `1.5::rain` with no closing `::` applies that weight to everything after it,
 * which is a silent quality cliff rather than an error. An odd count is always
 * a missing close, never a spurious open, because the opener carries the number.
 */
export function normalizeWeightSpans(text: string): string {
  const trimmed = (text ?? "").trim();
  if (!trimmed) return "";
  const count = (trimmed.match(/::/g) ?? []).length;
  return count % 2 === 0 ? trimmed : `${trimmed}::`;
}

/** True when a span token would make novelai.net treat `::` as part of the name. */
function endsInDigit(token: string): boolean {
  return /\d$/.test(token.trim());
}

/**
 * Put digit-suffix names first inside numeric weight spans.
 *
 * NovelAI's website parser reads trailing digits on the last token of a
 * `n::...::` span as the start of an unclosed weight, so `1.2::rain, as109::`
 * breaks when pasted into novelai.net. Generation through the API is fine;
 * users still copy prompts out. If every token ends in a digit, a trailing
 * comma is the remaining fix: `1.2::as109, pigeon666,::`.
 */
export function normalizeNumericSpans(text: string): string {
  if (!text) return text;
  return text.replace(/(-?\d+(?:\.\d+)?)::((?:(?!::)[\s\S])*?)::/g, (_m, weight: string, inner: string) => {
    const tokens = inner
      .split(",")
      .map((t) => t.trim())
      .filter((t) => t !== "");
    // An empty span is not this function's problem; leave it as the model wrote it.
    if (tokens.length === 0) return _m;
    const head = tokens.filter(endsInDigit);
    const rest = tokens.filter((t) => !endsInDigit(t));
    const ordered = [...head, ...rest];
    let body = ordered.join(", ");
    if (ordered.length > 0 && endsInDigit(ordered[ordered.length - 1])) body += ",";
    return `${weight}::${body}::`;
  });
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Split a field at its Text: block. The newline(s) that precede the label stay
 * with the tail, so a caller can trim the head and concatenate the two without
 * gluing the last prompt line onto `Text:`.
 */
function splitTextBlock(text: string): { head: string; tail: string } {
  const match = text.match(/(^|\n)(\s*Text\s*:)/i);
  if (!match || match.index === undefined) return { head: text, tail: "" };
  return { head: text.slice(0, match.index), tail: text.slice(match.index) };
}

/**
 * Comma- or span-bounded tag match. The `m` flag lets `^`/`$` stand in for a
 * newline, so the pattern never has to write one into a string constructor.
 */
function listedTagPattern(tag: string, flags: string): RegExp {
  return new RegExp("(^|,|::)\\s*" + escapeRegExp(tag) + "\\s*(?=,|$|::)", flags);
}

/**
 * Strip listed tags from one line. Returns the line untouched when nothing
 * matched, `null` when the strip emptied it, and otherwise the line with only
 * the delimiters the removal orphaned repaired. Anything the model wrote
 * correctly, including a deliberate trailing comma, is left alone.
 */
function stripTagsFromLine(line: string, tags: readonly string[]): string | null {
  let out = line;
  for (const tag of tags) {
    const re = listedTagPattern(tag, "gi");
    let prev = "";
    while (prev !== out) {
      prev = out;
      out = out.replace(re, "$1");
    }
  }
  if (out === line) return line;
  const hadTrailingComma = /,\s*$/.test(line);
  out = out
    // The removed item was first inside a span: `1.2::, rain::`.
    .replace(/(-?\d+(?:\.\d+)?)::\s*,\s*/g, "$1::")
    // The removed item was last inside a span: `1.2::rain,::`.
    .replace(/,\s*::/g, "::")
    // The span held nothing but filler.
    .replace(/-?\d+(?:\.\d+)?::::/g, "")
    // The removed item sat between two others.
    .replace(/,(?:\s*,)+/g, ",")
    // The removed item was first on the line.
    .replace(/^\s*,\s*/, "")
    .trim();
  if (!hadTrailingComma) out = out.replace(/,\s*$/, "");
  return out === "" ? null : out;
}

/**
 * Drop listed tags as comma (or span) delimited items, leaving the Text: block
 * untouched. Used for quality filler and preset UC junk the model still emits.
 *
 * Works line by line so that a line the strip never touched comes back
 * byte-for-byte, and a line it emptied disappears along with its newline.
 */
export function stripListedTags(text: string, tags: readonly string[]): string {
  if (!text || tags.length === 0) return text;
  const { head, tail } = splitTextBlock(text);
  const lines = head
    .split("\n")
    .map((line) => stripTagsFromLine(line, tags))
    .filter((line): line is string => line !== null);
  const out = lines
    .join("\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
  return out === "" ? tail.trimStart() : `${out}${tail}`;
}

function fieldContainsListedTag(text: string, tags: readonly string[]): string[] {
  const { head } = splitTextBlock(text);
  return tags.filter((tag) => listedTagPattern(tag, "im").test(head));
}

/** Em dash and en dash break NovelAI gens. A comma is the prescribed substitute. */
export function replaceLongDashes(text: string): string {
  if (!text) return text;
  const { head, tail } = splitTextBlock(text);
  const cleaned = head
    .replace(/[ \t]*[–—][ \t]*/g, ", ")
    .replace(/,(?:[ \t]*,)+/g, ",")
    .replace(/[ \t]+$/gm, "")
    .trim();
  return `${cleaned}${tail}`;
}

/**
 * Salvage the two ways a model numbers a character box.
 *
 * Counts belong in BASE; a leading `1girl` or `Character 1:` is a formatting
 * miss, not a different character, and is cheaper to repair than to retry.
 */
export function normalizeCharIdentity(box: string): string {
  let text = (box ?? "").trim();
  if (!text) return "";
  text = text.replace(/^(?:character|char)\s*\d+\s*[:,.\-–—]?\s*/i, "");
  text = text.replace(
    /^(\d+)\s*(girls?|boys?|others?)\b/i,
    (_m, _n: string, noun: string) => {
      const lower = noun.toLowerCase();
      if (lower.startsWith("girl")) return "girl";
      if (lower.startsWith("boy")) return "boy";
      return "other";
    },
  );
  return text.trim();
}

/**
 * Close unmatched `{...}` / `[...]` emphasis markers and drop orphan closers
 * on non-prose lines, leaving `Text:` untouched.
 */
export function balanceEmphasisBrackets(text: string): string {
  if (!text) return text;
  const { head, tail } = splitTextBlock(text);
  const lines = head.split("\n").map((line) => {
    if (isProseLine(line)) return line;
    let curly = 0;
    let square = 0;
    let out = "";
    for (let i = 0; i < line.length; i++) {
      const ch = line[i];
      if (ch === "{") {
        curly++;
        out += ch;
      } else if (ch === "}") {
        if (curly > 0) {
          curly--;
          out += ch;
        }
      } else if (ch === "[") {
        square++;
        out += ch;
      } else if (ch === "]") {
        if (square > 0) {
          square--;
          out += ch;
        }
      } else {
        out += ch;
      }
    }
    if (curly > 0) out += "}".repeat(curly);
    if (square > 0) out += "]".repeat(square);
    return out;
  });
  const out = lines.join("\n").trim();
  return out === "" ? tail.trimStart() : `${out}${tail}`;
}

/**
 * Strip per-character clothing, hair, and eye tags restated on the BASE tag
 * line when 2+ character boxes are present (prose and `Text:` stay untouched).
 */
export function stripRestatedBoxTagsFromBase(base: string, boxes: readonly string[]): string {
  if (!base || boxes.length < 2) return base;
  const boxTraits = new Set<string>();
  for (const box of boxes) {
    for (const tag of fieldTags(box)) {
      const kind = tagKind(tag.norm);
      if (kind === "clothing" || kind === "hair" || (kind === "body" && /\beyes?\b/.test(tag.norm))) {
        boxTraits.add(tag.norm);
      }
    }
  }
  if (boxTraits.size === 0) return base;
  let out = base;
  for (const tag of new Set(fieldTags(base).map((t) => t.norm))) {
    if (boxTraits.has(tag)) out = removeTag(out, tag);
  }
  return out;
}

/**
 * One field through every repair, in dependency order: dashes become commas,
 * a hanging span is closed, filler comes out, unmatched emphasis brackets are
 * balanced, and only then are digit-suffix names reordered, so the trailing
 * comma that step may add is never mistaken for a strip artefact and removed again.
 */
function normalizeField(text: string, extraTags: readonly string[] = []): string {
  return normalizeNumericSpans(
    balanceEmphasisBrackets(
      stripListedTags(normalizeWeightSpans(replaceLongDashes(normalizeTextSubheading(text))), [
        ...NAI_QUALITY_FILLER,
        ...extraTags,
      ]),
    ),
  );
}

/**
 * Run the normalizer over every field of a parsed response, then the layout
 * cleanup across fields (`tidyNaiLayout`): object-relative tags out of the
 * boxes, assertions such as `opaque` out of every field, and no UC that
 * negates an object the scene contains.
 */
export function normalizeNaiResponse(parsed: NaiParsedResponse): NaiParsedResponse {
  const layout = tidyNaiLayout({
    base: normalizeField(parsed.base),
    uc: normalizeField(parsed.uc, NAI_PRESET_UC_JUNK),
    boxes: parsed.characters.map((box) => normalizeField(normalizeCharIdentity(box))),
    ucs: parsed.characterUcs.map((uc) => (uc === null ? null : normalizeField(uc, NAI_PRESET_UC_JUNK))),
  });
  return {
    base: layout.base,
    uc: layout.uc,
    characters: layout.boxes,
    characterUcs: layout.ucs,
    ...(parsed.characterSavedNames ? { characterSavedNames: parsed.characterSavedNames } : {}),
    note: parsed.note.trim(),
    canon: parsed.canon,
    memory: parsed.memory,
  };
}

/** A count tag that belongs in the base prompt and nowhere else. */
const COUNT_TAG = /(?:^|[,\s])(\d+\s*(?:girls?|boys?|others?))(?:$|[,\s])/i;
/** The model numbering a box instead of typing it. */
const NUMBERED_BOX = /^\s*(?:character|char)\s*\d/i;

/**
 * Everything worth spending a retry on.
 *
 * Anything the normalizer already fixed is deliberately absent here: a validator
 * problem means the response is wrong in a way no local edit can repair.
 */
export function validateNaiResponse(parsed: NaiParsedResponse): string[] {
  const problems: string[] = [];
  const all = [parsed.base, parsed.uc, ...parsed.characters];

  if (!parsed.base.trim()) {
    problems.push("The BASE field was empty. Return a BASE: field with the full base prompt.");
  }

  if (all.some((t) => LONG_DASHES.test(t))) {
    problems.push(
      "A field contained an em dash or an en dash. Remove every one of them and use commas or periods.",
    );
  }

  if (/```/.test(parsed.base) || /```/.test(parsed.uc)) {
    problems.push("The answer contained a markdown fence. Return the labelled fields as plain text.");
  }

  for (const [i, box] of parsed.characters.entries()) {
    if (COUNT_TAG.test(box)) {
      problems.push(
        `CHAR ${i + 1} contained a count tag such as 1girl. Counts belong in BASE only. Start the box with girl, boy or other.`,
      );
    }
    if (NUMBERED_BOX.test(box)) {
      problems.push(
        `CHAR ${i + 1} started with a numbered label. Start the box with girl, boy or other instead.`,
      );
    }
  }

  // Unconditional: the model is never the one who writes the quality stack.
  // With NovelAI's toggle on this would double it, and with the toggle off the
  // user has asked for no stack at all. Checked on every field because models
  // also dump filler into UC and character boxes.
  const fillerFields: Array<[string, string]> = [
    ["BASE", parsed.base],
    ["UC", parsed.uc],
    ...parsed.characters.map((box, i): [string, string] => [`CHAR ${i + 1}`, box]),
  ];
  for (const [label, text] of fillerFields) {
    const filler = fieldContainsListedTag(text, NAI_QUALITY_FILLER);
    if (filler.length > 0) {
      problems.push(
        `${label} contained quality filler (${filler.join(", ")}). NovelAI's quality toggle owns that stack, so remove it.`,
      );
    }
  }

  const ucJunk = fieldContainsListedTag(parsed.uc, NAI_PRESET_UC_JUNK);
  if (ucJunk.length > 0) {
    problems.push(
      `UC restated the preset (${ucJunk.join(", ")}). Keep custom motif undesirables only.`,
    );
  }

  // A blank line inside a Text: block starts a second string rather than ending
  // the block, so "is there anything after it" is not a question the shape can
  // answer. What it can answer is whether a later segment is prompt rather than
  // lettering: weight spans, emphasis markers and count tags never appear in
  // words that are meant to be rendered into the image.
  const textIndex = parsed.base.search(/(?:^|\n)\s*Text\s*:/i);
  if (textIndex !== -1) {
    const trailing = parsed.base
      .slice(textIndex)
      .split(/\n\s*\n/)
      .slice(1);
    if (trailing.some((segment) => /::|[{}[\]]|\b\d+(?:girls?|boys?|others?)\b/i.test(segment))) {
      problems.push(
        "Prompt content followed the Text: block in BASE. Everything after Text: is rendered as lettering, so that block must come last.",
      );
    }
  }

  const script = [
    ["BASE", parsed.base] as const,
    ...parsed.characters.map((box, i) => [`CHAR ${i + 1}`, box] as const),
  ].flatMap(([label, field]) => scriptLetteringProblem(label, field, parsed.base));
  problems.push(...script);

  problems.push(...outfitIsolationProblems(parsed));

  const negations = layoutProseProblems(parsed.base);
  if (negations.length > 0) {
    problems.push(
      `BASE prose says what the layout is not (${negations.map((n) => `"${n}"`).join(", ")}). Naming a failure such as transparency or sitting on the table invites it. Delete that wording and state only the layout you want, in one short present-tense sentence.`,
    );
  }

  if (!balanced(parsed.base, "{", "}") || !balanced(parsed.base, "[", "]")) {
    problems.push("BASE had unbalanced { } or [ ] emphasis brackets. Close every one you open.");
  }

  return problems;
}

/** A comic script's page or panel heading, which would be drawn as lettering. */
const SCRIPT_HEADING = /^\s*(?:page|panel)\s*\d+\b/i;
/**
 * A line opened by a speaker label: one to three capitalised words (or a CJK
 * name), an optional parenthetical such as (whispering), then a colon.
 */
const SPEAKER_LABEL =
  /^\s*((?:\p{Lu}[\p{L}'’.-]*(?:\s+\p{Lu}[\p{L}'’.-]*){0,2})|[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\u30fb\u30fc]{1,8})\s*(?:[(（][^)）]*[)）]\s*)?[:：]\s*\S/u;

/**
 * A Text: block written as a comic script.
 *
 * Everything after Text: is drawn into the image, so `Ronnie: Wait up!` puts
 * the name inside the bubble and `Page 2` gets a bubble of its own. Headings
 * are never lettering. A speaker label is flagged when two or more lines carry
 * one, or when a single one names someone the prose talks about in an image
 * with speech bubbles; a lone `Warning: wet floor` sign is left alone.
 */
function scriptLetteringProblem(label: string, field: string, base: string): string[] {
  const { tail } = splitTextBlock(field);
  if (!tail) return [];
  const lines = tail
    .replace(/^\s*Text\s*:/i, "")
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");
  const headings = lines.filter((line) => SCRIPT_HEADING.test(line));
  const speakers = lines
    .map((line) => line.match(SPEAKER_LABEL)?.[1])
    .filter((name): name is string => !!name && !SCRIPT_HEADING.test(name));
  const baseHead = splitTextBlock(base).head;
  const prose = baseHead.split("\n").filter(isProseLine).join(" ");
  const bubbles = /(?:^|,)\s*\{*(?:speech|thought) bubbles?\}*\s*(?=,|$)/im.test(baseHead);
  const named =
    speakers.length === 1 &&
    bubbles &&
    new RegExp(`(^|[^\\p{L}])${escapeRegExp(speakers[0])}(?=$|[^\\p{L}])`, "iu").test(prose);
  const labelled = speakers.length >= 2 || named;
  if (headings.length === 0 && !labelled) return [];

  const shown = labelled ? [...new Set(speakers)].slice(0, 2).map((name) => `${name}:`) : [];
  const found = [...shown, ...headings.slice(0, 1)];
  return [
    `The Text: block in ${label} reads like a comic script (${found.join(", ")}). Everything after Text: is drawn into the image, so speaker labels and page or panel headings end up inside the speech bubbles. Keep only the spoken words there, one bubble per string with a blank line between them, in reading order. Say who speaks each line in the BASE prose instead, by quoting the line in the sentence that describes its panel, and call panels panels rather than pages.`,
  ];
}

/**
 * Interactions the base prose can describe that V5 binds with `source#` /
 * `target#` / `mutual#` tags. Kept to clear, physical ones: a validator problem
 * costs a retry, so a vague verb is not worth one.
 */
const INTERACTION_WORDS =
  /\b(?:hug(?:s|ging|ged)?|embrac(?:e|es|ing)|kiss(?:es|ing|ed)?|hold(?:s|ing)? hands|holding (?:her|his|their) hand|headpat|pat(?:s|ting)? (?:her|his|their|the other'?s?) head|carr(?:y|ies|ying) (?:her|him|them)|piggyback|princess carry|feed(?:s|ing) (?:her|him|them)|high five|point(?:s|ing) at (?:her|him|them)|pok(?:e|es|ing) (?:her|his|their) cheek|lap pillow|slap(?:s|ping)? (?:her|him|them)|punch(?:es|ing)? (?:her|him|them))\b/i;

/**
 * The outfit isolation rules that can be checked without a judgement call.
 *
 * - The BASE tag line restating a garment or hair tag that a CHAR box holds.
 *   The base belongs to nobody in particular, so an outfit there is free for
 *   any character to wear. The prose is not checked: one placing sentence per
 *   character may name a garment to tell them apart.
 * - A clear interaction in the prose with no interaction tags in any box.
 * - A `source#` with no `target#` partner, or the other way round.
 */
function outfitIsolationProblems(parsed: NaiParsedResponse): string[] {
  const problems: string[] = [];
  if (parsed.characters.length < 2) return problems;

  const boxTags = parsed.characters.map((box) => new Set(fieldTags(box).map((t) => t.norm)));
  const restated: string[] = [];
  for (const tag of fieldTags(parsed.base)) {
    const kind = tagKind(tag.norm);
    if (kind !== "clothing" && kind !== "hair") continue;
    if (restated.includes(tag.norm)) continue;
    if (boxTags.some((set) => set.has(tag.norm))) restated.push(tag.norm);
  }
  if (restated.length > 0) {
    problems.push(
      `BASE restated character details that belong in a CHAR block (${restated.join(", ")}). Take them out of the BASE tag line and keep them only in the box of the character they describe.`,
    );
  }

  const prose = parsed.base
    .split(/(?:^|\n)\s*Text\s*:/i)[0]
    .split("\n")
    .filter(isProseLine)
    .join(" ");
  const tagged = parsed.characters.some((box) => /\b(?:source|target|mutual)#/i.test(box));
  const action = prose.match(INTERACTION_WORDS);
  if (action && !tagged) {
    problems.push(
      `BASE describes an interaction (${action[0]}) but no CHAR block has interaction tags. Put source#action in the actor's box and target#action in the recipient's, or mutual#action in both.`,
    );
  }

  const sources = new Set<string>();
  const targets = new Set<string>();
  for (const box of parsed.characters) {
    for (const m of box.matchAll(/\b(source|target)#([^,\n:{}[\]]+)/gi)) {
      (m[1].toLowerCase() === "source" ? sources : targets).add(m[2].trim().toLowerCase());
    }
  }
  const unpaired = [
    ...[...sources].filter((a) => !targets.has(a)).map((a) => `source#${a}`),
    ...[...targets].filter((a) => !sources.has(a)).map((a) => `target#${a}`),
  ];
  if (unpaired.length > 0) {
    problems.push(
      `${unpaired.join(", ")} had no partner tag. Every source#action needs target#action in the other character's box.`,
    );
  }
  return problems;
}

function balanced(text: string, open: string, close: string): boolean {
  let depth = 0;
  for (const ch of text) {
    if (ch === open) depth++;
    else if (ch === close) depth--;
    if (depth < 0) return false;
  }
  return depth === 0;
}

/** The corrective turn appended to the user message for the single retry. */
export function naiRetryInstruction(problems: string[], structuredJson = false): string {
  const closing = structuredJson
    ? "Correct that answer: fix every one of these and change nothing else. Return the whole prompt again as one valid JSON object matching the schema, with no markdown fences or extra text."
    : "Correct that answer: fix every one of these and change nothing else. Return the whole prompt again, every field, with the labelled fields only.";
  return `Your previous answer had these problems:

${problems.map((p) => `- ${p}`).join("\n")}

${closing}`;
}
