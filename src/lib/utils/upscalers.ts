/** Curated upscale models offered in Upscale settings (auto-downloaded on
 *  first selection). Shared with the preview Refine button, which defaults to
 *  OmniSR 2x when the user hasn't picked a model upscaler. */

export interface RecommendedUpscaleModel {
  label: string;
  filename: string;
  url: string;
  description: string;
}

const HF_BASE = "https://huggingface.co/AshtakaOOf/safetensored-upscalers/resolve/main";

/** Default model upscaler used by the preview Refine button. */
export const DEFAULT_REFINE_UPSCALER = "OmniSR_X2_DIV2K.safetensors";
export const DEFAULT_REFINE_UPSCALER_SCALE = 2;

/** Extract scale factor from upscaler model names (e.g., "OmniSR_X4_DIV2K" → 4, "2x_Modern..." → 2) */
export function extractScaleFromModel(filename: string): number | null {
  const match =
    filename.match(/_X(\d+)[_.]/i) ||
    filename.match(/[_-](\d+)x[_.]/i) ||
    filename.match(/^(\d+)x[_A-Z]/i);
  return match ? parseInt(match[1], 10) : null;
}

export const recommendedUpscaleModels: RecommendedUpscaleModel[] = [
  // SPAN — fast, sharp, excellent general-purpose upscaler
  {
    label: "SPAN 2x — Spanimation",
    filename: "2x_ModernSpanimationV1.safetensors",
    url: `${HF_BASE}/span/2x_ModernSpanimationV1.safetensors`,
    description: "Fast 2x with clean lines and vivid colours. Great for anime and illustration.",
  },
  {
    label: "SPAN 4x — NomosUni",
    filename: "4xNomosUni_span_multijpg.safetensors",
    url: `${HF_BASE}/span/4xNomosUni_span_multijpg.safetensors`,
    description: "Fast 4x all-rounder. Handles photos, art, and JPEG artifacts well.",
  },
  // OmniSR — lightweight, reliable, good balance of speed and quality
  {
    label: "OmniSR 2x",
    filename: "OmniSR_X2_DIV2K.safetensors",
    url: `${HF_BASE}/omnisr/OmniSR_X2_DIV2K.safetensors`,
    description: "Tiny model (~1.6 MB). Quick and artifact-free 2x upscale.",
  },
  {
    label: "OmniSR 3x",
    filename: "OmniSR_X3_DIV2K.safetensors",
    url: `${HF_BASE}/omnisr/OmniSR_X3_DIV2K.safetensors`,
    description: "Tiny model (~1.7 MB). Balanced 3x upscale when 2x isn't enough and 4x is too much.",
  },
  {
    label: "OmniSR 4x",
    filename: "OmniSR_X4_DIV2K.safetensors",
    url: `${HF_BASE}/omnisr/OmniSR_X4_DIV2K.safetensors`,
    description: "Tiny model (~1.7 MB). Quick 4x upscale with solid detail for its size.",
  },
  // DAT — slow but highest quality, best for final output
  {
    label: "DAT 4x — IllustrationJaNai",
    filename: "4x_IllustrationJaNai_V1_DAT2_190k.safetensors",
    url: `${HF_BASE}/dat/4x_IllustrationJaNai_V1_DAT2_190k.safetensors`,
    description: "Slow but excellent quality. Best for illustrations and anime final prints (~140 MB).",
  },
];

export interface PinnedModelDownloadSpec {
  filename: string;
  url: string;
  sizeBytes?: number;
  sha256: string;
  category: "diffusion_models" | "vae";
}

export const KANDINSKY_SR_MODEL_SPEC: PinnedModelDownloadSpec = {
  filename: "Kandinsky-ImageSR-2.0-INT8-ConvRot.safetensors",
  url: "https://huggingface.co/kandinskylab/Kandinsky-ImageSR-2.0-INT8-ConvRot/resolve/5e70a96166b13154cad9f773d1fc3d66a27f3946/Kandinsky-ImageSR-2.0-INT8-ConvRot.safetensors",
  sizeBytes: 4_002_479_920,
  sha256: "0235bdb16fa3c6c1169975b247f70f52127ceecae76b58399955a2172ddaf084",
  category: "diffusion_models",
};

export const AE_VAE_MODEL_SPEC: PinnedModelDownloadSpec = {
  filename: "ae.safetensors",
  url: "https://huggingface.co/Comfy-Org/z_image_turbo/resolve/main/split_files/vae/ae.safetensors",
  sha256: "afc8e28272cd15db3919bacdb6918ce9c1ed22e96cb12c4d5ed0fba823529e38",
  category: "vae",
};

export const KANDINSKY_SR_REQUIRED_FILES: readonly PinnedModelDownloadSpec[] = [
  KANDINSKY_SR_MODEL_SPEC,
  AE_VAE_MODEL_SPEC,
];

function filenameBaseLower(path: string): string {
  return (path.split(/[\\/]/).pop() ?? path).toLowerCase();
}

export function hasKandinskySrUnet(diffusionModels: readonly string[]): boolean {
  return diffusionModels.some((m) => {
    const base = filenameBaseLower(m);
    return (
      base === KANDINSKY_SR_MODEL_SPEC.filename.toLowerCase() ||
      (base.includes("kandinsky") &&
        (base.includes("imagesr") || base.includes("-sr") || base.includes("_sr")))
    );
  });
}

export function hasKandinskySrVae(vaes: readonly string[]): boolean {
  return vaes.some((m) => {
    const base = filenameBaseLower(m);
    return (
      base === "ae.safetensors" ||
      ((base.startsWith("ae.") || base.startsWith("ae_") || base.includes("flux")) &&
        base.endsWith(".safetensors"))
    );
  });
}

export function hasKandinskySrModels(
  diffusionModels: readonly string[],
  vaes: readonly string[],
): boolean {
  return hasKandinskySrUnet(diffusionModels) && hasKandinskySrVae(vaes);
}
