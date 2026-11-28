/**
 * Pure filename and byte-decoding helpers for exporting saved character
 * portraits, sheets, and Precise Reference images.
 *
 * Leaf util with zero store imports so Node tests can bundle and run it directly.
 */

export type CharacterImageExportKind = "portrait" | "reference" | "sheet";

const PNG_MAGIC_BYTES = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a] as const;

/** Max length matches encoded linked-folder tokens from `linked_folders.rs`. */
const MAX_GALLERY_FILENAME_LENGTH = 2048;

/** Turn a character name into a safe cross-platform filename stem, preserving non-Latin scripts. */
export function sanitizeCharacterExportSlug(name: string | null | undefined): string {
  const cleaned = (name ?? "")
    .trim()
    .replace(/[<>:"/\\|?*\x00-\x1f]+/g, " ")
    .replace(/[()[\]{}]+/g, " ")
    .replace(/[\s_-]+/g, "-")
    .replace(/^[.-]+|[.-]+$/g, "")
    .replace(/[A-Z]/g, (ch) => ch.toLowerCase())
    .slice(0, 64)
    .replace(/^[.-]+|[.-]+$/g, "");
  return cleaned || "character";
}

/** Build a descriptive `.png` filename for an exported character portrait, sheet, or reference. */
export function characterImageExportFilename(opts: {
  name?: string | null;
  kind: CharacterImageExportKind;
  index?: number | null;
  fallbackPrefix?: string;
}): string {
  const hasName = Boolean(opts.name?.trim());
  const stem = hasName
    ? sanitizeCharacterExportSlug(opts.name)
    : opts.fallbackPrefix?.trim()
      ? sanitizeCharacterExportSlug(opts.fallbackPrefix)
      : "character";
  const indexPart =
    typeof opts.index === "number" && Number.isInteger(opts.index) && opts.index >= 1
      ? `-${Math.floor(opts.index)}`
      : "";
  return `${stem}-${opts.kind}${indexPart}.png`;
}

/** True when `bytes` begins with the 8-byte PNG file signature. */
export function isPngMagicBytes(bytes: ArrayLike<number>): boolean {
  if (bytes.length < PNG_MAGIC_BYTES.length) return false;
  for (let i = 0; i < PNG_MAGIC_BYTES.length; i++) {
    if (bytes[i] !== PNG_MAGIC_BYTES[i]) return false;
  }
  return true;
}

/** Decode a bare base64 string into bytes, returning null when empty or malformed. */
export function decodeBareBase64Bytes(base64: string): Uint8Array | null {
  const clean = base64.replace(/\s+/g, "");
  if (!clean || !/^[A-Za-z0-9+/]*={0,2}$/.test(clean)) return null;
  try {
    if (typeof atob === "function") {
      const binary = atob(clean);
      if (!binary.length) return null;
      const bytes = new Uint8Array(binary.length);
      for (let i = 0; i < binary.length; i++) {
        bytes[i] = binary.charCodeAt(i);
      }
      return bytes;
    }
    const nodeBuffer = (
      globalThis as { Buffer?: { from(input: string, encoding: string): ArrayLike<number> } }
    ).Buffer;
    if (!nodeBuffer) return null;
    const buf = nodeBuffer.from(clean, "base64");
    return buf.length > 0 ? new Uint8Array(buf) : null;
  } catch {
    return null;
  }
}

/** Decode a `data:image/png;base64,...` URL into raw PNG bytes when valid, else null. */
export function decodeBase64PngDataUrl(src: string): Uint8Array | null {
  const match = /^data:image\/png;base64,([\s\S]+)$/i.exec(src.trim());
  if (!match) return null;
  const bytes = decodeBareBase64Bytes(match[1]);
  return bytes && isPngMagicBytes(bytes) ? bytes : null;
}

/** Validate a persisted gallery filename or linked-folder token (no path traversal or separators). */
export function sanitizeGalleryFilename(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  if (!trimmed || trimmed.length > MAX_GALLERY_FILENAME_LENGTH) return undefined;
  if (
    trimmed.includes("/") ||
    trimmed.includes("\\") ||
    trimmed.includes("..") ||
    trimmed.includes("\0")
  ) {
    return undefined;
  }
  return trimmed;
}
