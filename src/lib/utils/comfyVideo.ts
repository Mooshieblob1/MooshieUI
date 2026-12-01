import type { ComfyH3Model, VideoVariant } from "../types/index.js";

export interface ComfyVideoModelSpec {
  id: ComfyH3Model;
  label: string;
  resolutions: readonly string[];
  defaultResolution: string;
  minDuration: number;
  maxDuration: number;
  supportsRef2va: boolean;
  /** USD per output second by lowercase resolution key (`null` = GPU-second rate). */
  ratePerSecondUsd: Record<string, number> | null;
}

export const COMFY_VIDEO_MODELS: readonly ComfyVideoModelSpec[] = [
  {
    id: "minimax_h3",
    label: "MiniMax H3",
    resolutions: ["768P", "2K"],
    defaultResolution: "768P",
    minDuration: 4,
    maxDuration: 15,
    supportsRef2va: true,
    ratePerSecondUsd: { "768p": 0.1287, "2k": 0.1859 },
  },
  {
    id: "minimax_h3_max",
    label: "MiniMax H3 Max",
    resolutions: ["480P", "768P"],
    defaultResolution: "768P",
    minDuration: 5,
    maxDuration: 15,
    supportsRef2va: true,
    ratePerSecondUsd: { "480p": 0.0715, "768p": 0.1144 },
  },
  {
    id: "minimax_h3_max_turbo",
    label: "MiniMax H3 Max Turbo",
    resolutions: ["480P", "768P"],
    defaultResolution: "768P",
    minDuration: 5,
    maxDuration: 15,
    supportsRef2va: false,
    ratePerSecondUsd: { "480p": 0.03575, "768p": 0.0572 },
  },
  {
    id: "comfy_cloud_h3",
    label: "Comfy Cloud H3 [Beta]",
    resolutions: ["480p", "720p"],
    defaultResolution: "480p",
    minDuration: 5,
    maxDuration: 15,
    supportsRef2va: false,
    ratePerSecondUsd: null,
  },
];

export const DEFAULT_COMFY_VIDEO_MODEL: ComfyH3Model = "minimax_h3";

export function comfyVideoModelSpec(id: string | null | undefined): ComfyVideoModelSpec {
  return COMFY_VIDEO_MODELS.find((m) => m.id === id) ?? COMFY_VIDEO_MODELS[0];
}

export function coerceComfyVideoModelForVariant(
  model: string | null | undefined,
  variant: VideoVariant,
): ComfyH3Model {
  const spec = comfyVideoModelSpec(model);
  if (variant === "ref2va" && !spec.supportsRef2va) {
    return DEFAULT_COMFY_VIDEO_MODEL;
  }
  return spec.id;
}

export function normalizeComfyVideoResolution(
  model: ComfyH3Model,
  resolution: string | null | undefined,
): string {
  const spec = comfyVideoModelSpec(model);
  const raw = (resolution ?? "").trim().toLowerCase();
  const match = spec.resolutions.find((r) => r.toLowerCase() === raw);
  return match ?? spec.defaultResolution;
}

export function estimateComfyH3CostUsd(
  model: ComfyH3Model,
  resolution: string,
  durationSeconds: number,
  variant: VideoVariant,
  refImageCount = 0,
): number | null {
  const spec = comfyVideoModelSpec(model);
  if (!spec.ratePerSecondUsd) return null;
  const resolvedRes = normalizeComfyVideoResolution(model, resolution).toLowerCase();
  const rate = spec.ratePerSecondUsd[resolvedRes];
  if (!rate) return null;
  const dur = Math.max(spec.minDuration, Math.min(spec.maxDuration, Math.round(durationSeconds || spec.minDuration)));
  const extraRefs =
    model === "minimax_h3" && variant === "ref2va" && refImageCount > 5
      ? (refImageCount - 5) * 0.0572
      : 0;
  return dur * rate + extraRefs;
}
