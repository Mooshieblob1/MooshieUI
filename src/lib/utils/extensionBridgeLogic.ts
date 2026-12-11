/**
 * Pure TypeScript helpers for browser extension bridge payloads and formatting.
 * Kept free of Svelte/DOM/store imports so Node test runners can import it directly.
 */

export const VALID_EXTENSION_IMAGE_TARGETS = [
  "picker",
  "metadata",
  "img2img",
  "edit",
  "inpaint",
  "outpaint",
  "controlnet",
  "reference",
  "character",
  "style",
  "video_first_frame",
  "video_last_frame",
  "video_reference",
  "model3d",
  "comic",
  "tagger",
  "gallery",
  "editor",
] as const;

export type ExtensionImageTarget = (typeof VALID_EXTENSION_IMAGE_TARGETS)[number];

const TARGET_SET = new Set<string>(VALID_EXTENSION_IMAGE_TARGETS);

/** Normalize and validate an extension image destination target. */
export function sanitizeExtensionImageTarget(raw: string): ExtensionImageTarget | null {
  const normalized = raw.trim().toLowerCase();
  return TARGET_SET.has(normalized) ? (normalized as ExtensionImageTarget) : null;
}

/** Trim and append incoming prompt text cleanly without trailing or duplicate commas. */
export function appendPromptText(existing: string, incoming: string): string {
  const cleanIncoming = incoming.trim().replace(/^,+|,+$/g, "").trim();
  const cleanExisting = existing.trim().replace(/,+$/g, "").trim();
  if (!cleanIncoming) return cleanExisting;
  if (!cleanExisting) return cleanIncoming;
  return `${cleanExisting}, ${cleanIncoming}`;
}

/** Merge booru tags into an existing prompt without case-insensitive duplicates. */
export function mergeBooruTags(existing: string, incomingTags: string[]): string {
  const cleanExisting = existing.trim().replace(/,+$/g, "").trim();
  const seen = new Set(
    cleanExisting
      .split(",")
      .map((part) => part.trim().toLowerCase())
      .filter(Boolean),
  );

  const additions: string[] = [];
  for (const rawTag of incomingTags) {
    const clean = rawTag.replace(/_/g, " ").trim().replace(/^,+|,+$/g, "").trim();
    if (!clean) continue;
    const key = clean.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    additions.push(clean);
  }

  if (additions.length === 0) return cleanExisting;
  if (!cleanExisting) return additions.join(", ");
  return `${cleanExisting}, ${additions.join(", ")}`;
}

/** Build JSON pairing payload pasted into the browser extension popup. */
export function formatPairingJson(url: string, token: string): string {
  return JSON.stringify({ url, token }, null, 2);
}

/** Extract a display hostname from an http(s) URL, or null when invalid. */
export function sourceHostLabel(sourceUrl: string | null | undefined): string | null {
  if (!sourceUrl) return null;
  try {
    const parsed = new URL(sourceUrl.trim());
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
    return parsed.hostname || null;
  } catch {
    return null;
  }
}
