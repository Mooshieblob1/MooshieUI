/**
 * Pure helpers for the artist-tag sigil.
 *
 * The `@` prefix on an artist tag is mode-dependent, so every feature that
 * inserts, copies, matches or removes one has to agree on the same rules.
 * This module holds the string work; the mode decision itself lives on the
 * generation store as `artistTagPrefix` / `formatArtistTag()`, because only
 * the store knows which checkpoint is selected.
 *
 * Nothing here imports a store, so it stays safe to use from leaf utilities
 * and from the store itself.
 */

import type { ArtistTagIndex } from "../artist-gallery/detection.js";
import { escapeEmphasisMarks, unescapeEmphasisMarks } from "./promptSyntaxEscape.js";

/**
 * Escape any unescaped `(` and `)` in a tag so it round-trips through the
 * prompt scheduler/highlighter without being interpreted as a weight group.
 * Already-escaped parens (preceded by `\`) are left untouched.
 */
export function escapeArtistParens(s: string): string {
  return s.replace(/(\\?)([()])/g, (_, esc, paren) => (esc ? esc + paren : "\\" + paren));
}

/** Drop any leading `@` sigils. Safe on tags that never had one. */
export function stripArtistSigil(tag: string): string {
  return tag.replace(/^@+/, "");
}

/**
 * The comparable body of an artist tag: no sigil, underscores as spaces,
 * unescaped parens escaped, emphasis escapes dropped, trimmed. This is the
 * form `@artist \(x\)`, `artist_(x)` and `neverland\+` all collapse to, so
 * they can be compared or removed regardless of which mode wrote them.
 *
 * Parens are normalised by *adding* the escape and `+`/`-` by *removing* it,
 * because that is the canonical form each one has on the way in: a tag name
 * never carries its own backslash, and `escapeArtistParens()` is what the
 * prompt-facing form already used.
 */
export function artistTagBody(tag: string): string {
  return escapeArtistParens(
    unescapeEmphasisMarks(stripArtistSigil(tag).replace(/_/g, " ").trim()),
  );
}

/**
 * The prompt-facing form of an artist tag: the comparable body with any
 * trailing `+`/`-` run escaped, so an artist whose name ends in one (`k+`,
 * `neverland+`, `grs-`) is not rewritten to `(k:1.10)` by the send-time
 * emphasis translator. Pass `{ escapeParens: false }` for NovelAI, which reads
 * bare parentheses literally. `formatArtistTag()` on the generation store
 * adds the mode's sigil on top of this.
 */
export function artistTagPromptBody(
  tag: string,
  options?: { escapeParens?: boolean },
): string {
  const escapeParens = options?.escapeParens ?? true;
  const body = artistTagBody(tag);
  return escapeEmphasisMarks(
    escapeParens ? body : body.replace(/\\([()])/g, "$1"),
  );
}

/** Case-insensitive comparison of two artist tags, ignoring sigil and spacing. */
export function artistTagBodiesMatch(a: string, b: string): boolean {
  return artistTagBody(a).toLowerCase() === artistTagBody(b).toLowerCase();
}

/**
 * Split a prompt into individual tags. Tags are separated by commas *or*
 * newlines, so detecting/removing artist tags must honour both, otherwise a
 * tag on its own line escapes duplicate detection and toggle-off.
 */
export function splitPromptTags(prompt: string): string[] {
  return prompt
    .split(/[\n,]/)
    .map((s) => s.trim())
    .filter(Boolean);
}

/** The key form `buildArtistTagIndex()` uses: lowercase, underscored, no sigil. */
export function artistIndexKey(tag: string): string {
  return stripArtistSigil(tag)
    .replace(/\\([()[\]+-])/g, "$1")
    .toLowerCase()
    .trim()
    .replace(/\s+/g, "_");
}

/** Resolve a single-artist style to its gallery slug, including imported tags. */
export function singleArtistSlug(
  artists: readonly { tag: string; slug?: string }[],
  index: ArtistTagIndex,
): string | null {
  if (artists.length !== 1) return null;
  const artist = artists[0];
  // Slugs from the gallery are already canonical. Do not invent one from a
  // typed tag: punctuation in a tag need not match the CDN's filesystem slug.
  return artist.slug || index.get(artistIndexKey(artist.tag))?.slug || null;
}

const A1111_WEIGHTED_TOKEN_RE = /^\((.+):\s*(-?(?:\d+(?:\.\d+)?|\.\d+))\)$/;
const NAI_WEIGHTED_TOKEN_RE = /^(-?(?:\d+(?:\.\d+)?|\.\d+))::(.+?)::$/;

function isEscapedChar(s: string, index: number): boolean {
  let slashes = 0;
  for (let j = index - 1; j >= 0 && s[j] === "\\"; j--) slashes++;
  return slashes % 2 === 1;
}

/**
 * True when unescaped `(` and `)` in `s` balance cleanly without dropping
 * below zero (so `(@a:1.2) (@b:1.3)` is not misread as one weighted group).
 */
export function hasBalancedUnescapedParens(s: string): boolean {
  let depth = 0;
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if ((ch === "(" || ch === ")") && !isEscapedChar(s, i)) {
      if (ch === "(") depth++;
      else {
        depth--;
        if (depth < 0) return false;
      }
    }
  }
  return depth === 0;
}

/**
 * Split an A1111 `(tag:w)` or NovelAI `w::tag::` token into its trimmed inner
 * body and optional raw weight string. Unweighted or unbalanced tokens return
 * `{ body: trimmed, weightRaw: null }`, setting `malformed: true` when weight
 * delimiters wrapped unbalanced or multi-span text.
 */
export function splitWeightedToken(token: string): {
  body: string;
  weightRaw: string | null;
  malformed?: boolean;
} {
  const trimmed = token.trim();
  if (!trimmed) return { body: "", weightRaw: null };

  const a1111 = A1111_WEIGHTED_TOKEN_RE.exec(trimmed);
  if (a1111) {
    const inner = a1111[1].trim();
    if (inner && hasBalancedUnescapedParens(inner)) {
      return { body: inner, weightRaw: a1111[2] };
    }
    return { body: trimmed, weightRaw: null, malformed: true };
  }

  const nai = NAI_WEIGHTED_TOKEN_RE.exec(trimmed);
  if (nai) {
    const inner = nai[2].trim().replace(/(\d),\s*$/, "$1");
    if (inner && !inner.includes("::")) {
      return { body: inner, weightRaw: nai[1] };
    }
    return { body: trimmed, weightRaw: null, malformed: true };
  }

  return { body: trimmed, weightRaw: null };
}

/** Extract the inner tag from a weighted A1111 or NovelAI artist token. */
export function unwrapWeightedArtistToken(token: string): string {
  return splitWeightedToken(token).body;
}

/**
 * Is this prompt token an artist tag?
 *
 * With a sigil (ComfyUI mode) the `@` is the whole answer, and `@preset:foo`
 * is excluded because that is the inline prompt-chunk directive rather than an
 * artist. With no sigil (NovelAI mode) a bare artist tag is indistinguishable
 * from any other danbooru tag, so the artist index is the only thing that can
 * tell them apart; when the index has not loaded yet this returns false rather
 * than guessing, which degrades to "add" instead of silently eating a tag the
 * user did not mean to replace.
 */
export function isArtistTagToken(
  token: string,
  prefix: string,
  index?: ArtistTagIndex | null,
): boolean {
  const core = unwrapWeightedArtistToken(token);
  if (prefix) {
    return core.startsWith(prefix) && !/^@+(?:preset:|\[)/i.test(core);
  }
  if (!index || index.size === 0) return false;
  return index.has(artistIndexKey(core));
}

/**
 * Drop the tags `shouldDrop` flags from a prompt while keeping its layout.
 *
 * Lines that hold no dropped tag come back byte for byte, so a NovelAI `Text:`
 * block, blank lines between rendered strings, and prose lines all survive an
 * artist tag toggle. A line that loses tags is rejoined with ", " and keeps a
 * trailing comma if it had one; a line left with nothing is removed.
 */
export function filterPromptTags(prompt: string, shouldDrop: (tag: string) => boolean): string {
  return prompt
    .split("\n")
    .map((line) => {
      const parts = line.split(",");
      if (!parts.some((part) => part.trim() && shouldDrop(part.trim()))) return line;
      const kept = parts.map((part) => part.trim()).filter((part) => part && !shouldDrop(part));
      if (kept.length === 0) return null;
      return kept.join(", ") + (/,\s*$/.test(line) ? "," : "");
    })
    .filter((line): line is string => line !== null)
    .join("\n");
}
