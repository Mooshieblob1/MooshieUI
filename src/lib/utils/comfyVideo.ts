import type { ComfyH3Model, VideoAspectRatio, VideoVariant } from "../types/index.js";

export interface ComfyVideoModelSpec {
  id: ComfyH3Model;
  label: string;
  resolutions: readonly string[];
  defaultResolution: string;
  minDuration: number;
  maxDuration: number;
  durationOptions?: readonly number[];
  aspectRatios: readonly VideoAspectRatio[];
  supportsLastFrame: boolean;
  supportsRef2va: boolean;
  maxRefImages: number;
  supportsAudio: boolean;
  supportsNegative: boolean;
  /** USD per output second by lowercase resolution key (`null` = GPU-second rate). */
  ratePerSecondUsd: Record<string, number> | null;
  rateMultiplier?: number;
  audioRatePerSecondUsd?: Record<string, number>;
}

const STANDARD_VIDEO_RATIOS: readonly VideoAspectRatio[] = [
  "16:9",
  "9:16",
  "1:1",
  "4:3",
  "3:4",
  "21:9",
];

const WIDE_VIDEO_RATIOS: readonly VideoAspectRatio[] = [
  "16:9",
  "9:16",
  "1:1",
  "4:3",
  "3:4",
  "3:2",
  "2:3",
  "21:9",
];

export const COMFY_VIDEO_MODELS: readonly ComfyVideoModelSpec[] = [
  {
    id: "minimax_h3",
    label: "MiniMax H3",
    resolutions: ["768P", "2K"],
    defaultResolution: "768P",
    minDuration: 4,
    maxDuration: 15,
    aspectRatios: STANDARD_VIDEO_RATIOS,
    supportsLastFrame: true,
    supportsRef2va: true,
    maxRefImages: 9,
    supportsAudio: false,
    supportsNegative: false,
    ratePerSecondUsd: { "768p": 0.1287, "2k": 0.1859 },
  },
  {
    id: "minimax_h3_max",
    label: "MiniMax H3 Max",
    resolutions: ["480P", "768P"],
    defaultResolution: "768P",
    minDuration: 5,
    maxDuration: 15,
    aspectRatios: STANDARD_VIDEO_RATIOS,
    supportsLastFrame: true,
    supportsRef2va: true,
    maxRefImages: 9,
    supportsAudio: false,
    supportsNegative: false,
    ratePerSecondUsd: { "480p": 0.0715, "768p": 0.1144 },
  },
  {
    id: "minimax_h3_max_turbo",
    label: "MiniMax H3 Max Turbo",
    resolutions: ["480P", "768P"],
    defaultResolution: "768P",
    minDuration: 5,
    maxDuration: 15,
    aspectRatios: STANDARD_VIDEO_RATIOS,
    supportsLastFrame: true,
    supportsRef2va: false,
    maxRefImages: 0,
    supportsAudio: false,
    supportsNegative: false,
    ratePerSecondUsd: { "480p": 0.03575, "768p": 0.0572 },
  },
  {
    id: "comfy_cloud_h3",
    label: "Comfy Cloud H3 [Beta]",
    resolutions: ["480p", "720p"],
    defaultResolution: "480p",
    minDuration: 5,
    maxDuration: 15,
    aspectRatios: WIDE_VIDEO_RATIOS,
    supportsLastFrame: true,
    supportsRef2va: false,
    maxRefImages: 0,
    supportsAudio: false,
    supportsNegative: false,
    ratePerSecondUsd: null,
  },
  {
    id: "veo_3_1",
    label: "Google Veo 3.1",
    resolutions: ["720p", "1080p", "4k"],
    defaultResolution: "720p",
    minDuration: 4,
    maxDuration: 8,
    durationOptions: [4, 6, 8],
    aspectRatios: ["16:9", "9:16"],
    supportsLastFrame: true,
    supportsRef2va: false,
    maxRefImages: 0,
    supportsAudio: true,
    supportsNegative: true,
    ratePerSecondUsd: { "720p": 0.2, "1080p": 0.2, "4k": 0.4 },
    audioRatePerSecondUsd: { "720p": 0.4, "1080p": 0.4, "4k": 0.6 },
  },
  {
    id: "veo_3_1_fast",
    label: "Google Veo 3.1 Fast",
    resolutions: ["720p", "1080p", "4k"],
    defaultResolution: "720p",
    minDuration: 4,
    maxDuration: 8,
    durationOptions: [4, 6, 8],
    aspectRatios: ["16:9", "9:16"],
    supportsLastFrame: true,
    supportsRef2va: false,
    maxRefImages: 0,
    supportsAudio: true,
    supportsNegative: true,
    ratePerSecondUsd: { "720p": 0.08, "1080p": 0.1, "4k": 0.25 },
    audioRatePerSecondUsd: { "720p": 0.1, "1080p": 0.12, "4k": 0.3 },
  },
  {
    id: "veo_3_1_lite",
    label: "Google Veo 3.1 Lite",
    resolutions: ["720p", "1080p"],
    defaultResolution: "720p",
    minDuration: 4,
    maxDuration: 8,
    durationOptions: [4, 6, 8],
    aspectRatios: ["16:9", "9:16"],
    supportsLastFrame: true,
    supportsRef2va: false,
    maxRefImages: 0,
    supportsAudio: true,
    supportsNegative: true,
    ratePerSecondUsd: { "720p": 0.03, "1080p": 0.05 },
    audioRatePerSecondUsd: { "720p": 0.05, "1080p": 0.08 },
  },
  {
    id: "grok_video_1_5",
    label: "Grok Video 1.5",
    resolutions: ["480p", "720p", "1080p"],
    defaultResolution: "720p",
    minDuration: 1,
    maxDuration: 15,
    aspectRatios: WIDE_VIDEO_RATIOS,
    supportsLastFrame: false,
    supportsRef2va: true,
    maxRefImages: 7,
    supportsAudio: false,
    supportsNegative: false,
    ratePerSecondUsd: { "480p": 0.08, "720p": 0.14, "1080p": 0.25 },
    rateMultiplier: 1.43,
  },
  {
    id: "grok_video_1_5_lite",
    label: "Grok Video 1.5 Lite",
    resolutions: ["480p", "720p", "1080p"],
    defaultResolution: "720p",
    minDuration: 1,
    maxDuration: 15,
    aspectRatios: WIDE_VIDEO_RATIOS,
    supportsLastFrame: false,
    supportsRef2va: false,
    maxRefImages: 0,
    supportsAudio: false,
    supportsNegative: false,
    ratePerSecondUsd: { "480p": 0.02, "720p": 0.03, "1080p": 0.14 },
    rateMultiplier: 1.43,
  },
  {
    id: "ltx_2_5_fast",
    label: "LTX 2.5 Fast",
    resolutions: ["720p", "1080p", "1440p", "2160p"],
    defaultResolution: "1080p",
    minDuration: 6,
    maxDuration: 10,
    durationOptions: [6, 8, 10],
    aspectRatios: ["16:9", "9:16"],
    supportsLastFrame: true,
    supportsRef2va: false,
    maxRefImages: 0,
    supportsAudio: true,
    supportsNegative: false,
    ratePerSecondUsd: { "720p": 0.1287, "1080p": 0.1859, "1440p": 0.2717, "2160p": 0.429 },
  },
  {
    id: "ltx_2_5_pro",
    label: "LTX 2.5 Pro",
    resolutions: ["720p", "1080p"],
    defaultResolution: "1080p",
    minDuration: 6,
    maxDuration: 10,
    durationOptions: [6, 8, 10],
    aspectRatios: ["16:9", "9:16"],
    supportsLastFrame: true,
    supportsRef2va: false,
    maxRefImages: 0,
    supportsAudio: true,
    supportsNegative: false,
    ratePerSecondUsd: { "720p": 0.1716, "1080p": 0.2431 },
  },
  {
    id: "flux_3_video",
    label: "FLUX 3 Video",
    resolutions: ["720p", "1080p", "1440p", "2160p"],
    defaultResolution: "720p",
    minDuration: 5,
    maxDuration: 20,
    aspectRatios: WIDE_VIDEO_RATIOS,
    supportsLastFrame: true,
    supportsRef2va: false,
    maxRefImages: 0,
    supportsAudio: true,
    supportsNegative: false,
    ratePerSecondUsd: { "720p": 0.2431, "1080p": 0.4147, "1440p": 0.572, "2160p": 1.144 },
  },
  {
    id: "flux_3_1_video",
    label: "FLUX 3.1 Video",
    resolutions: ["720p", "1080p", "1440p", "2160p"],
    defaultResolution: "720p",
    minDuration: 5,
    maxDuration: 20,
    aspectRatios: WIDE_VIDEO_RATIOS,
    supportsLastFrame: false,
    supportsRef2va: true,
    maxRefImages: 8,
    supportsAudio: false,
    supportsNegative: false,
    ratePerSecondUsd: { "720p": 0.1716, "1080p": 0.3146, "1440p": 0.4004, "2160p": 0.5863 },
  },
  {
    id: "flux_3_1_video_fast",
    label: "FLUX 3.1 Video Fast",
    resolutions: ["720p", "1080p", "1440p", "2160p"],
    defaultResolution: "720p",
    minDuration: 5,
    maxDuration: 20,
    aspectRatios: WIDE_VIDEO_RATIOS,
    supportsLastFrame: false,
    supportsRef2va: true,
    maxRefImages: 8,
    supportsAudio: false,
    supportsNegative: false,
    ratePerSecondUsd: { "720p": 0.143, "1080p": 0.286, "1440p": 0.3718, "2160p": 0.5577 },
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

export function snapComfyVideoDuration(model: ComfyH3Model, durationSeconds: number): number {
  const spec = comfyVideoModelSpec(model);
  const clamped = Math.max(
    spec.minDuration,
    Math.min(spec.maxDuration, Math.round(durationSeconds || spec.minDuration)),
  );
  if (!spec.durationOptions || spec.durationOptions.length === 0) return clamped;
  return spec.durationOptions.reduce((best, opt) =>
    Math.abs(opt - clamped) <= Math.abs(best - clamped) ? opt : best,
  );
}

export function estimateComfyH3CostUsd(
  model: ComfyH3Model,
  resolution: string,
  durationSeconds: number,
  variant: VideoVariant,
  refImageCount = 0,
  audioEnabled = true,
): number | null {
  const spec = comfyVideoModelSpec(model);
  if (!spec.ratePerSecondUsd) return null;
  const resolvedRes = normalizeComfyVideoResolution(model, resolution).toLowerCase();
  const table =
    spec.supportsAudio && audioEnabled && spec.audioRatePerSecondUsd
      ? spec.audioRatePerSecondUsd
      : spec.ratePerSecondUsd;
  const rate = table[resolvedRes];
  if (!rate) return null;
  const dur = snapComfyVideoDuration(model, durationSeconds);
  const base = dur * rate * (spec.rateMultiplier ?? 1);
  const extraRefs =
    model === "minimax_h3" && variant === "ref2va" && refImageCount > 5
      ? (refImageCount - 5) * 0.0572
      : 0;
  return base + extraRefs;
}
