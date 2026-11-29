/**
 * Empty-field placeholder detection for LLM prompt/character/recipe outputs.
 *
 * Prompts sent to LLMs often mark unset fields with `(empty)` or `(none)`, and
 * models routinely echo those sentinels back (or emit variants like `N/A`,
 * `[empty]`, `—`, or `no custom UC`). If stored verbatim, image/character models
 * treat the placeholder text as a real prompt tag.
 *
 * Leaf util with zero store imports so unit tests can run it directly in Node.
 */

const OUTER_PAIRS: ReadonlyArray<readonly [string, string]> = [
  ["**", "**"],
  ["__", "__"],
  ["(", ")"],
  ["[", "]"],
  ["<", ">"],
  ["{", "}"],
  ['"', '"'],
  ["'", "'"],
  ["\u201c", "\u201d"],
  ["\u2018", "\u2019"],
  ["`", "`"],
  ["*", "*"],
  ["_", "_"],
];

const PUNCTUATION_ONLY = /^[\s.\-*_•–—―~]+$/u;

const EMPTY_SENTINELS = new Set<string>([
  "empty",
  "none",
  "nil",
  "null",
  "n/a",
  "na",
  "n.a.",
  "n.a",
  "blank",
  "nothing",
  "omitted",
  "omit",
  "removed",
  "deleted",
  "unused",
  "void",
  "tbd",
  "empty string",
  "none needed",
  "none required",
  "none applicable",
  "not needed",
  "not required",
  "not applicable",
  "no need",
  "not used",
  "leave empty",
  "left empty",
  "leave blank",
  "left blank",
  "leave this field empty",
  "leave this line out",
  "leave empty if none",
  "leave blank if none",
  "leave blank when none",
  "leave empty when none",
  "no uc",
  "no custom uc",
  "no undesired content",
  "no custom undesired content",
  "no negative",
  "no negatives",
  "no negative prompt",
  "no custom negative",
  "no custom negatives",
  "no avoids",
  "no lettering",
  "no notes",
  "no note",
  "no character",
  "no characters",
  "no character boxes",
  "no canon",
  "no memory",
]);

function unwrapOuter(raw: string): string {
  let s = (raw ?? "").trim();
  for (let pass = 0; pass < 6 && s; pass++) {
    const before = s;
    s = s.replace(/[.:]+$/u, "").trim();
    for (const [open, close] of OUTER_PAIRS) {
      if (s.length >= open.length + close.length && s.startsWith(open) && s.endsWith(close)) {
        s = s.slice(open.length, s.length - close.length).trim();
        break;
      }
    }
    if (s === before) break;
  }
  return s.replace(/[.:]+$/u, "").trim();
}

/**
 * True when a model's field value is an empty-field placeholder rather than real
 * prompt content. Deliberately leaves `"unchanged"`, `"same"`, `"keep"`, and
 * real prompt tags like `"empty room"`, `"blank stare"`, or `"no humans"` alone.
 */
export function isEmptyPlaceholder(raw: string): boolean {
  const s = unwrapOuter(raw);
  if (!s || PUNCTUATION_ONLY.test(s)) return true;
  const norm = s.replace(/\s+/g, " ").toLowerCase();
  return EMPTY_SENTINELS.has(norm);
}

/** Return `""` when `raw` is an empty-field placeholder, otherwise `raw.trim()`. */
export function stripEmptyPlaceholder(raw: string): string {
  const trimmed = (raw ?? "").trim();
  return isEmptyPlaceholder(trimmed) ? "" : trimmed;
}
