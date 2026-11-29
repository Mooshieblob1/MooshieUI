/**
 * Parser and mode-aware formatter for `mooshieui://artist` deep links.
 *
 * Leaf util: must not import any Svelte stores.
 */

import { hasBalancedUnescapedParens, splitWeightedToken } from "./artistTag.js";

export const DEEP_LINK_MAX_TAGS_CHARS = 1024;
export const DEEP_LINK_MAX_TAG_TOKENS = 24;
export const DEEP_LINK_MAX_SOURCE_CHARS = 64;

export interface DeepLinkArtistToken {
  tag: string;
  weight: string | null;
}

export interface ParsedArtistDeepLink {
  tokens: DeepLinkArtistToken[];
  source: string | null;
}

const CONTROL_CHARS_RE = /[\u0000-\u001F\u007F-\u009F]/g;

function stripControlChars(value: string): string {
  return value.replace(CONTROL_CHARS_RE, "");
}

function isDisallowedTagToken(token: string): boolean {
  if (!token) return true;
  if (token.startsWith("<") && token.endsWith(">")) return true;
  return /^@*(?:preset:|\[)/i.test(token);
}

/**
 * Parse a single artist token with optional A1111 `(tag:w)` or NovelAI `w::tag::`
 * weight syntax, enforcing weight bounds and rejecting directives.
 */
export function parseWeightedArtistToken(rawToken: string): DeepLinkArtistToken | null {
  const cleaned = stripControlChars(rawToken).trim();
  if (isDisallowedTagToken(cleaned)) return null;
  if (!hasBalancedUnescapedParens(cleaned)) return null;

  const { body, weightRaw, malformed } = splitWeightedToken(cleaned);
  if (malformed) return null;
  const tag = stripControlChars(body).trim();
  if (isDisallowedTagToken(tag) || tag.includes("::")) return null;

  let weight: string | null = null;
  if (weightRaw !== null) {
    const numeric = Number(weightRaw);
    if (!Number.isFinite(numeric) || numeric === 0 || Math.abs(numeric) > 10) {
      return null;
    }
    if (Math.abs(numeric - 1) >= 1e-6) {
      weight = String(Math.round(numeric * 1000) / 1000);
    }
  }

  return { tag, weight };
}

/**
 * Validate and parse a `mooshieui://artist?tags=...&source=...` deep-link URL.
 *
 * Returns `null` if the URL violates the v1 contract or yields no usable tags.
 */
export function parseArtistDeepLink(rawUrl: string): ParsedArtistDeepLink | null {
  const cleanedUrl = stripControlChars(rawUrl).trim();
  if (!cleanedUrl) return null;

  let parsed: URL;
  try {
    parsed = new URL(cleanedUrl);
  } catch {
    return null;
  }

  if (parsed.protocol !== "mooshieui:") return null;
  if (parsed.hostname.toLowerCase() !== "artist") return null;
  if (parsed.pathname !== "" && parsed.pathname !== "/") return null;
  if (parsed.username !== "" || parsed.password !== "" || parsed.port !== "") return null;

  const rawTags = parsed.searchParams.get("tags");
  if (rawTags === null) return null;

  let cleanedTags = stripControlChars(rawTags).trim();
  if (!cleanedTags) return null;

  if (cleanedTags.length > DEEP_LINK_MAX_TAGS_CHARS) {
    cleanedTags = cleanedTags.slice(0, DEEP_LINK_MAX_TAGS_CHARS);
    const lastComma = cleanedTags.lastIndexOf(",");
    if (lastComma !== -1) {
      cleanedTags = cleanedTags.slice(0, lastComma);
    }
  }

  const tokens: DeepLinkArtistToken[] = [];
  for (const part of cleanedTags.split(",")) {
    if (tokens.length >= DEEP_LINK_MAX_TAG_TOKENS) break;
    const token = parseWeightedArtistToken(part);
    if (token) tokens.push(token);
  }
  if (tokens.length === 0) return null;

  const rawSource = parsed.searchParams.get("source");
  const source = rawSource
    ? stripControlChars(rawSource).trim().slice(0, DEEP_LINK_MAX_SOURCE_CHARS)
    : "";

  return {
    tokens,
    source: source || null,
  };
}

/**
 * Format a parsed deep-link artist token for the active prompt syntax
 * (ComfyUI `(tag:w)` or NovelAI `w::tag::`, with trailing-digit comma guard).
 */
export function formatDeepLinkArtistToken(
  item: DeepLinkArtistToken,
  formatArtistTag: (tag: string) => string,
  isNovelAi: boolean,
): string {
  const formatted = formatArtistTag(item.tag);
  if (!item.weight) return formatted;

  if (isNovelAi) {
    const safe = formatted.replace(/::/g, ":");
    const guard = /\d$/.test(safe) ? "," : "";
    return `${item.weight}::${safe}${guard}::`;
  }

  return `(${formatted}:${item.weight})`;
}
