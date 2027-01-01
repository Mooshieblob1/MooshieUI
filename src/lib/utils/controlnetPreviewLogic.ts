/**
 * Pure helpers for ControlNet preprocessor source resolution, depth extraction
 * preprocessor selection, and depth map filenames/metadata.
 * Kept free of DOM/window/store imports so Node test runners can test it directly.
 */

export const DEPTH_PREPROCESSOR_CANDIDATES = [
  "DepthAnythingV2Preprocessor",
  "DepthAnythingPreprocessor",
  "MiDaS-DepthMapPreprocessor",
] as const;

export function pickAvailableDepthPreprocessor(
  available: Record<string, boolean>,
): string | null {
  for (const candidate of DEPTH_PREPROCESSOR_CANDIDATES) {
    if (available[candidate]) return candidate;
  }
  return null;
}

export function resolveControlNetPrepareSource(
  slotImage: string | null,
  slotPreprocessor: string | null,
  presetPreprocessor: string | null,
  prev?: { sourceImage: string | null; preprocessor: string | null } | null,
): { inputImage: string | null; preprocessor: string | null } {
  const inputImage =
    prev?.sourceImage && prev.sourceImage.trim()
      ? prev.sourceImage
      : slotImage && slotImage.trim()
        ? slotImage
        : null;

  const cleanSlotPrep =
    slotPreprocessor && slotPreprocessor.trim() && slotPreprocessor.trim().toLowerCase() !== "none"
      ? slotPreprocessor.trim()
      : null;
  const cleanPresetPrep =
    presetPreprocessor && presetPreprocessor.trim() && presetPreprocessor.trim().toLowerCase() !== "none"
      ? presetPreprocessor.trim()
      : null;
  const cleanPrevPrep =
    prev?.preprocessor && prev.preprocessor.trim() && prev.preprocessor.trim().toLowerCase() !== "none"
      ? prev.preprocessor.trim()
      : null;

  const preprocessor = cleanPrevPrep ?? cleanPresetPrep ?? cleanSlotPrep ?? null;
  return { inputImage, preprocessor };
}

export function buildDepthMapFilename(
  sourceFilename?: string | null,
  now = Date.now(),
): string {
  const raw = (sourceFilename ?? "").trim().split(/[\\/]/).pop() ?? "";
  const stem = raw.replace(/\.[a-z0-9]+$/i, "").trim();
  if (!stem) return `depth_${now}.png`;
  return /_depth$/i.test(stem) ? `${stem}.png` : `${stem}_depth.png`;
}

export function buildDepthMapMetadata(
  sourceFilename: string | null,
  preprocessor: string,
): Record<string, string> {
  const meta: Record<string, string> = {
    depth_preprocessor: preprocessor,
  };
  if (sourceFilename && sourceFilename.trim()) {
    meta.mooshie_depth_from = sourceFilename.trim();
  }
  return meta;
}

export function isControlNetMapBypassed(
  slotPreprocessor: string | null,
  previewStatus?: string,
  edited?: boolean,
): boolean {
  const prep = slotPreprocessor?.trim().toLowerCase() ?? "";
  const bypassed = prep === "" || prep === "none";
  return bypassed && (previewStatus === "ready" || Boolean(edited));
}
