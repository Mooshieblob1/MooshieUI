import type { VideoAspectRatio } from "../types/index.js";

export const COMFY_PARTNER_PREFIX = "comfy-partner:";

export type ComfyPartnerImageId =
  | "comfy-partner:nano-banana-2.1"
  | "comfy-partner:nano-banana-pro"
  | "comfy-partner:nano-banana-3"
  | "comfy-partner:flux-3-image"
  | "comfy-partner:flux-3.1-image"
  | "comfy-partner:gpt-image-2.6"
  | "comfy-partner:seedream-5.5"
  | "comfy-partner:grok-image-2.0"
  | "comfy-partner:minimax-h3-image"
  | "comfy-partner:qwen-image-3-pro"
  | "comfy-partner:krea-3-image"
  | "comfy-partner:cloud-flux-2"
  | "comfy-partner:cloud-z-image-turbo"
  | "comfy-partner:cloud-mage-flow"
  | "comfy-partner:cloud-mage-flow-turbo";

export interface ComfyPartnerImageSpec {
  id: ComfyPartnerImageId;
  label: string;
  beta: boolean;
  supportsEdit: boolean;
  maxRefImages: number;
  supportsNegative: boolean;
  supportsSeed: boolean;
  supportsBatch: boolean;
  supportsRefTags: boolean;
  qualities: readonly string[];
  defaultQuality: string;
  resolutions: readonly string[];
  defaultResolution: string;
  aspectRatios: readonly VideoAspectRatio[];
  defaultAspectRatio: VideoAspectRatio;
  /** Approximate USD cost per output image by lowercase resolution (or fixed when scalar), null = GPU-second rate. */
  estimateUsd: Record<string, number> | number | null;
}

const STANDARD_RATIOS: readonly VideoAspectRatio[] = [
  "1:1",
  "16:9",
  "9:16",
  "4:3",
  "3:4",
  "3:2",
  "2:3",
];

const WIDE_RATIOS_WITH_AUTO: readonly VideoAspectRatio[] = [
  "auto",
  "1:1",
  "16:9",
  "9:16",
  "4:3",
  "3:4",
  "3:2",
  "2:3",
  "21:9",
];

export const COMFY_PARTNER_IMAGE_MODELS: readonly ComfyPartnerImageSpec[] = [
  {
    id: "comfy-partner:nano-banana-2.1",
    label: "Nano Banana 2.1",
    beta: false,
    supportsEdit: true,
    maxRefImages: 14,
    supportsNegative: false,
    supportsSeed: false,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: [],
    defaultQuality: "",
    resolutions: ["1K", "2K", "4K"],
    defaultResolution: "1K",
    aspectRatios: WIDE_RATIOS_WITH_AUTO,
    defaultAspectRatio: "auto",
    estimateUsd: { "1k": 0.048048, "2k": 0.072072, "4k": 0.162162 },
  },
  {
    id: "comfy-partner:nano-banana-pro",
    label: "Nano Banana Pro",
    beta: false,
    supportsEdit: true,
    maxRefImages: 14,
    supportsNegative: false,
    supportsSeed: false,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: [],
    defaultQuality: "",
    resolutions: ["1K", "2K", "4K"],
    defaultResolution: "1K",
    aspectRatios: WIDE_RATIOS_WITH_AUTO,
    defaultAspectRatio: "auto",
    estimateUsd: { "1k": 0.0835, "2k": 0.1217, "4k": 0.1848 },
  },
  {
    id: "comfy-partner:nano-banana-3",
    label: "Nano Banana 3",
    beta: false,
    supportsEdit: true,
    maxRefImages: 14,
    supportsNegative: false,
    supportsSeed: false,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: ["minimal", "medium", "high"],
    defaultQuality: "medium",
    resolutions: ["1K", "2K", "4K", "8K"],
    defaultResolution: "1K",
    aspectRatios: WIDE_RATIOS_WITH_AUTO,
    defaultAspectRatio: "auto",
    estimateUsd: {
      "minimal:1k": 0.048048,
      "minimal:2k": 0.072072,
      "minimal:4k": 0.162162,
      "minimal:8k": 0.486486,
      "medium:1k": 0.058773,
      "medium:2k": 0.082797,
      "medium:4k": 0.172887,
      "medium:8k": 0.497211,
      "high:1k": 0.06574425,
      "high:2k": 0.08976825,
      "high:4k": 0.17985825,
      "high:8k": 0.50418225,
    },
  },
  {
    id: "comfy-partner:flux-3-image",
    label: "FLUX 3 Image",
    beta: false,
    supportsEdit: true,
    maxRefImages: 10,
    supportsNegative: false,
    supportsSeed: false,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: [],
    defaultQuality: "",
    resolutions: ["768sq", "1K", "1.5K", "2K", "4K"],
    defaultResolution: "1K",
    aspectRatios: WIDE_RATIOS_WITH_AUTO,
    defaultAspectRatio: "1:1",
    estimateUsd: { "768sq": 0.03, "1k": 0.04, "1.5k": 0.06, "2k": 0.09, "4k": 0.22 },
  },
  {
    id: "comfy-partner:flux-3.1-image",
    label: "FLUX 3.1 Image",
    beta: false,
    supportsEdit: true,
    maxRefImages: 10,
    supportsNegative: false,
    supportsSeed: false,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: ["fast", "quality"],
    defaultQuality: "quality",
    resolutions: ["1K", "1.5K", "2K", "2.5K", "3.5K", "4K"],
    defaultResolution: "1K",
    aspectRatios: WIDE_RATIOS_WITH_AUTO,
    defaultAspectRatio: "auto",
    estimateUsd: {
      "fast:1k": 0.02145,
      "fast:1.5k": 0.03432,
      "fast:2k": 0.0572,
      "fast:2.5k": 0.09438,
      "fast:3.5k": 0.12727,
      "fast:4k": 0.1573,
      "quality:1k": 0.0429,
      "quality:1.5k": 0.06006,
      "quality:2k": 0.0858,
      "quality:2.5k": 0.1859,
      "quality:3.5k": 0.29029,
      "quality:4k": 0.4004,
    },
  },
  {
    id: "comfy-partner:gpt-image-2.6",
    label: "GPT Image 2.6",
    beta: false,
    supportsEdit: true,
    maxRefImages: 16,
    supportsNegative: false,
    supportsSeed: false,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: ["low", "medium", "high"],
    defaultQuality: "medium",
    resolutions: ["1K", "2K"],
    defaultResolution: "1K",
    aspectRatios: ["1:1", "16:9", "9:16"],
    defaultAspectRatio: "1:1",
    estimateUsd: { low: 0.012, medium: 0.042, high: 0.17 },
  },
  {
    id: "comfy-partner:seedream-5.5",
    label: "Seedream 5.5",
    beta: false,
    supportsEdit: true,
    maxRefImages: 10,
    supportsNegative: false,
    supportsSeed: true,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: [],
    defaultQuality: "",
    resolutions: ["2K", "4K"],
    defaultResolution: "2K",
    aspectRatios: ["1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3", "21:9"],
    defaultAspectRatio: "1:1",
    estimateUsd: { "2k": 0.05005, "4k": 0.11297 },
  },
  {
    id: "comfy-partner:grok-image-2.0",
    label: "Grok Image 2.0",
    beta: false,
    supportsEdit: true,
    maxRefImages: 3,
    supportsNegative: false,
    supportsSeed: true,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: ["low", "medium"],
    defaultQuality: "medium",
    resolutions: ["1K", "2K"],
    defaultResolution: "1K",
    aspectRatios: WIDE_RATIOS_WITH_AUTO,
    defaultAspectRatio: "1:1",
    estimateUsd: { "1k": 0.02, "2k": 0.05 },
  },
  {
    id: "comfy-partner:minimax-h3-image",
    label: "MiniMax H3 Image",
    beta: false,
    supportsEdit: true,
    maxRefImages: 16,
    supportsNegative: false,
    supportsSeed: false,
    supportsBatch: true,
    supportsRefTags: true,
    qualities: [],
    defaultQuality: "",
    resolutions: ["2K", "4K"],
    defaultResolution: "2K",
    aspectRatios: ["1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3", "21:9"],
    defaultAspectRatio: "1:1",
    estimateUsd: { "2k": 0.035, "4k": 0.06 },
  },
  {
    id: "comfy-partner:qwen-image-3-pro",
    label: "Qwen Image 3 Pro",
    beta: false,
    supportsEdit: true,
    maxRefImages: 3,
    supportsNegative: true,
    supportsSeed: true,
    supportsBatch: true,
    supportsRefTags: true,
    qualities: [],
    defaultQuality: "",
    resolutions: ["1K", "2K"],
    defaultResolution: "1K",
    aspectRatios: ["1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3", "21:9"],
    defaultAspectRatio: "1:1",
    estimateUsd: { "1k": 0.0572, "2k": 0.0858 },
  },
  {
    id: "comfy-partner:krea-3-image",
    label: "Krea 3 Image",
    beta: false,
    supportsEdit: true,
    maxRefImages: 8,
    supportsNegative: false,
    supportsSeed: true,
    supportsBatch: true,
    supportsRefTags: true,
    qualities: [],
    defaultQuality: "",
    resolutions: ["1K", "2K"],
    defaultResolution: "1K",
    aspectRatios: WIDE_RATIOS_WITH_AUTO,
    defaultAspectRatio: "auto",
    estimateUsd: { "1k": 0.03, "2k": 0.06 },
  },
  {
    id: "comfy-partner:cloud-flux-2",
    label: "Comfy Cloud Flux 2 [Beta]",
    beta: true,
    supportsEdit: false,
    maxRefImages: 0,
    supportsNegative: false,
    supportsSeed: true,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: ["standard", "turbo"],
    defaultQuality: "standard",
    resolutions: ["1K", "2K"],
    defaultResolution: "1K",
    aspectRatios: STANDARD_RATIOS,
    defaultAspectRatio: "1:1",
    estimateUsd: null,
  },
  {
    id: "comfy-partner:cloud-z-image-turbo",
    label: "Comfy Cloud Z-Image Turbo [Beta]",
    beta: true,
    supportsEdit: false,
    maxRefImages: 0,
    supportsNegative: false,
    supportsSeed: true,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: [],
    defaultQuality: "",
    resolutions: ["1K", "2K"],
    defaultResolution: "1K",
    aspectRatios: STANDARD_RATIOS,
    defaultAspectRatio: "1:1",
    estimateUsd: null,
  },
  {
    id: "comfy-partner:cloud-mage-flow",
    label: "Comfy Cloud Mage Flow [Beta]",
    beta: true,
    supportsEdit: false,
    maxRefImages: 0,
    supportsNegative: true,
    supportsSeed: true,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: [],
    defaultQuality: "",
    resolutions: ["1K", "2K"],
    defaultResolution: "1K",
    aspectRatios: STANDARD_RATIOS,
    defaultAspectRatio: "1:1",
    estimateUsd: null,
  },
  {
    id: "comfy-partner:cloud-mage-flow-turbo",
    label: "Comfy Cloud Mage Flow Turbo [Beta]",
    beta: true,
    supportsEdit: false,
    maxRefImages: 0,
    supportsNegative: true,
    supportsSeed: true,
    supportsBatch: true,
    supportsRefTags: false,
    qualities: [],
    defaultQuality: "",
    resolutions: ["1K", "2K"],
    defaultResolution: "1K",
    aspectRatios: STANDARD_RATIOS,
    defaultAspectRatio: "1:1",
    estimateUsd: null,
  },
];

export type ComfyPartnerMusicId =
  | "comfy-partner:minimax-music-3"
  | "comfy-partner:sonilo-music-1.5";

export interface ComfyPartnerMusicSpec {
  id: ComfyPartnerMusicId;
  label: string;
  beta: boolean;
  supportsLyrics: boolean;
  minDuration: number;
  maxDuration: number;
  ratePerSecondUsd: number | null;
}

export const COMFY_PARTNER_MUSIC_MODELS: readonly ComfyPartnerMusicSpec[] = [
  {
    id: "comfy-partner:minimax-music-3",
    label: "MiniMax Music 3 [Beta]",
    beta: true,
    supportsLyrics: true,
    minDuration: 10,
    maxDuration: 240,
    ratePerSecondUsd: null,
  },
  {
    id: "comfy-partner:sonilo-music-1.5",
    label: "Sonilo Music 1.5",
    beta: false,
    supportsLyrics: false,
    minDuration: 10,
    maxDuration: 360,
    ratePerSecondUsd: 0.0032175,
  },
];

export function isComfyPartnerImageModel(checkpoint: string | null | undefined): boolean {
  return !!checkpoint && COMFY_PARTNER_IMAGE_MODELS.some((m) => m.id === checkpoint);
}

export function findComfyPartnerImageModel(
  checkpoint: string | null | undefined,
): ComfyPartnerImageSpec | undefined {
  return checkpoint ? COMFY_PARTNER_IMAGE_MODELS.find((m) => m.id === checkpoint) : undefined;
}

export function normalizePartnerImageOptions(
  spec: ComfyPartnerImageSpec,
  resolution: string,
  quality: string,
  aspectRatio: string,
): { resolution: string; quality: string; aspectRatio: VideoAspectRatio } {
  const resNorm =
    spec.resolutions.find((r) => r.toLowerCase() === resolution.trim().toLowerCase()) ??
    spec.defaultResolution;
  const qualNorm =
    spec.qualities.find((q) => q.toLowerCase() === quality.trim().toLowerCase()) ??
    spec.defaultQuality;
  const ratioNorm =
    spec.aspectRatios.find((a) => a === aspectRatio) ?? spec.defaultAspectRatio;
  return { resolution: resNorm, quality: qualNorm, aspectRatio: ratioNorm };
}

export function estimateComfyImageUsd(
  checkpoint: string | null | undefined,
  resolution: string,
  quality: string,
  batchSize = 1,
): number | null {
  const spec = findComfyPartnerImageModel(checkpoint);
  if (!spec || spec.estimateUsd === null) return null;
  const count = Math.max(1, Math.min(4, Math.round(batchSize || 1)));
  if (typeof spec.estimateUsd === "number") return spec.estimateUsd * count;
  const keyQ = quality.trim().toLowerCase();
  const keyR = resolution.trim().toLowerCase();
  const composite = keyQ && keyR ? `${keyQ}:${keyR}` : "";
  const unit =
    (composite ? spec.estimateUsd[composite] : undefined) ??
    (keyQ ? spec.estimateUsd[keyQ] : undefined) ??
    (keyR ? spec.estimateUsd[keyR] : undefined) ??
    Object.values(spec.estimateUsd)[0];
  return typeof unit === "number" ? unit * count : null;
}

export function isComfyPartnerMusicModel(checkpoint: string | null | undefined): boolean {
  return !!checkpoint && COMFY_PARTNER_MUSIC_MODELS.some((m) => m.id === checkpoint);
}

export function findComfyPartnerMusicModel(
  checkpoint: string | null | undefined,
): ComfyPartnerMusicSpec | undefined {
  return checkpoint ? COMFY_PARTNER_MUSIC_MODELS.find((m) => m.id === checkpoint) : undefined;
}

export function estimateComfyMusicUsd(
  checkpoint: string | null | undefined,
  durationSeconds: number,
): number | null {
  const spec = findComfyPartnerMusicModel(checkpoint);
  if (!spec || spec.ratePerSecondUsd === null) return null;
  const clamped = Math.max(
    spec.minDuration,
    Math.min(spec.maxDuration, Math.round(durationSeconds || spec.minDuration)),
  );
  return clamped * spec.ratePerSecondUsd;
}
