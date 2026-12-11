/**
 * Pure byte/base64/URL helpers (shared across background, content, popup, and tests).
 */

export function bytesToBase64(bytes: Uint8Array): string {
  const chunkSize = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

export function base64ToBytes(raw: string): Uint8Array {
  const comma = raw.indexOf(";base64,");
  const clean = (comma >= 0 ? raw.slice(comma + 8) : raw).trim();
  const binary = atob(clean);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

export function inferFilenameFromUrl(url: string, fallback = "image.png"): string {
  if (url.startsWith("data:") || url.startsWith("blob:")) return fallback;
  try {
    const parsed = new URL(url);
    const segment = parsed.pathname.split("/").filter(Boolean).pop();
    if (segment && segment.length <= 120) {
      const decoded = decodeURIComponent(segment);
      if (/\.(png|jpe?g|webp|gif|jxl|avif|bmp|mp3|wav|ogg|flac|m4a|mp4|webm|mov)$/i.test(decoded)) {
        return decoded;
      }
      if (decoded.trim()) return `${decoded.slice(0, 64)}.png`;
    }
  } catch {
    // Fall back below.
  }
  return fallback;
}

export function isLoopbackBridgeUrl(raw: string): boolean {
  try {
    const parsed = new URL(raw.trim());
    if (parsed.protocol !== "http:") return false;
    return parsed.hostname === "127.0.0.1" || parsed.hostname === "localhost" || parsed.hostname === "[::1]";
  } catch {
    return false;
  }
}

export function normalizeBridgeUrl(raw: string): string | null {
  try {
    const parsed = new URL(raw.trim());
    if (parsed.protocol !== "http:") return null;
    if (parsed.hostname !== "127.0.0.1" && parsed.hostname !== "localhost" && parsed.hostname !== "[::1]") {
      return null;
    }
    return parsed.origin;
  } catch {
    return null;
  }
}
