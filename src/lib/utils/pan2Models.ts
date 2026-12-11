/**
 * Local PAN 2 / Fast PAN 2 video catalog (`https://huggingface.co/Comfy-Org/PAN2`,
 * Apache 2.0, ungated).
 */

export const PAN2_MODEL_PAGE_URL = "https://huggingface.co/Comfy-Org/PAN2";

const PAN2_REPO = "https://huggingface.co/Comfy-Org/PAN2/resolve/main";

export type Pan2ModelCategory = "diffusion_models" | "text_encoders" | "vae";

export interface Pan2ModelFile {
  filename: string;
  url: string;
  category: Pan2ModelCategory;
  sizeBytes: number;
  sha256: string;
}

export type Pan2PresetId = "fast_int8" | "base_int8" | "base_bf16" | "custom";

export interface Pan2StackPreset {
  id: Exclude<Pan2PresetId, "custom">;
  labelKey: string;
  isFast: boolean;
  defaultSteps: number;
  defaultCfg: number;
  diffusion: Pan2ModelFile;
  textEncoder: Pan2ModelFile;
  vae: Pan2ModelFile;
}

export const PAN2_DIFFUSION_FAST_INT8: Pan2ModelFile = {
  filename: "fastpan2_int8_convrot.safetensors",
  url: `${PAN2_REPO}/diffusion_models/fastpan2_int8_convrot.safetensors`,
  category: "diffusion_models",
  sizeBytes: 27_466_522_060,
  sha256: "885b5f00a06b9489a0a6a9de75b0809772e1103a311bbccb6452b27dc64437f2",
};

export const PAN2_DIFFUSION_BASE_INT8: Pan2ModelFile = {
  filename: "pan2_int8_convrot.safetensors",
  url: `${PAN2_REPO}/diffusion_models/pan2_int8_convrot.safetensors`,
  category: "diffusion_models",
  sizeBytes: 26_680_974_884,
  sha256: "a906882e609f91be1cbe8ca26365d6c3d10535c998b0a99b92e462f92be57327",
};

export const PAN2_DIFFUSION_BASE_BF16: Pan2ModelFile = {
  filename: "pan2_bf16.safetensors",
  url: `${PAN2_REPO}/diffusion_models/pan2_bf16.safetensors`,
  category: "diffusion_models",
  sizeBytes: 67_369_650_976,
  sha256: "07f59594371c7716db9a7cf348c914f5442e64ac97323a31987e5723289fa951",
};

export const PAN2_TEXT_ENCODER_INT8: Pan2ModelFile = {
  filename: "qwen3.5_9b_int8_convrot.safetensors",
  url: `${PAN2_REPO}/text_encoders/qwen3.5_9b_int8_convrot.safetensors`,
  category: "text_encoders",
  sizeBytes: 9_748_121_532,
  sha256: "32e3787472f708fa5f83624acbf5ef23f7fc89c439e05065ea57cfe5a97f025a",
};

export const PAN2_TEXT_ENCODER_BF16: Pan2ModelFile = {
  filename: "qwen3.5_9b_bf16.safetensors",
  url: `${PAN2_REPO}/text_encoders/qwen3.5_9b_bf16.safetensors`,
  category: "text_encoders",
  sizeBytes: 19_306_312_328,
  sha256: "7e6e9f08d598f829cb940e60ac0c698e1f1c27a47daffd7e598cd78c78b4cc53",
};

export const PAN2_VAE: Pan2ModelFile = {
  filename: "wan2.2_vae.safetensors",
  url: `${PAN2_REPO}/vae/wan2.2_vae.safetensors`,
  category: "vae",
  sizeBytes: 1_409_400_960,
  sha256: "e40321bd36b9709991dae2530eb4ac303dd168276980d3e9bc4b6e2b75fed156",
};

export const PAN2_STACK_PRESETS: readonly Pan2StackPreset[] = [
  {
    id: "fast_int8",
    labelKey: "generation.video.pan2_stack_fast_int8",
    isFast: true,
    defaultSteps: 8,
    defaultCfg: 1.0,
    diffusion: PAN2_DIFFUSION_FAST_INT8,
    textEncoder: PAN2_TEXT_ENCODER_INT8,
    vae: PAN2_VAE,
  },
  {
    id: "base_int8",
    labelKey: "generation.video.pan2_stack_base_int8",
    isFast: false,
    defaultSteps: 50,
    defaultCfg: 2.5,
    diffusion: PAN2_DIFFUSION_BASE_INT8,
    textEncoder: PAN2_TEXT_ENCODER_INT8,
    vae: PAN2_VAE,
  },
  {
    id: "base_bf16",
    labelKey: "generation.video.pan2_stack_base_bf16",
    isFast: false,
    defaultSteps: 50,
    defaultCfg: 2.5,
    diffusion: PAN2_DIFFUSION_BASE_BF16,
    textEncoder: PAN2_TEXT_ENCODER_BF16,
    vae: PAN2_VAE,
  },
];

export const PAN2_DEFAULT_PRESET: Pan2PresetId = "fast_int8";

export function pan2StackFiles(
  presetId: Pan2PresetId,
): { roleKey: string; slot: "diffusion" | "text_encoder" | "vae"; file: Pan2ModelFile }[] {
  const preset = PAN2_STACK_PRESETS.find((p) => p.id === presetId);
  if (!preset) return [];
  return [
    { roleKey: "generation.video.role_diffusion", slot: "diffusion", file: preset.diffusion },
    { roleKey: "generation.video.role_text_encoder", slot: "text_encoder", file: preset.textEncoder },
    { roleKey: "generation.video.role_video_vae", slot: "vae", file: preset.vae },
  ];
}

export function isPan2DiffusionFilename(filename: string | null | undefined): boolean {
  const lower = (filename ?? "").toLowerCase();
  return lower.includes("pan2") || lower.includes("pan_2") || lower.includes("pan-2");
}

export function isFastPan2Filename(filename: string | null | undefined): boolean {
  const lower = (filename ?? "").toLowerCase();
  return lower.includes("fastpan2") || lower.includes("fast_pan2") || lower.includes("fast-pan2");
}

export function isPan2TextEncoderFilename(filename: string | null | undefined): boolean {
  const lower = (filename ?? "").toLowerCase();
  if (lower.includes("qwen_image")) return false;
  return (
    lower.includes("qwen3.5_9b") ||
    lower.includes("qwen3.5-9b") ||
    lower.includes("qwen35_9b") ||
    lower.includes("qwen3_5_9b")
  );
}

export function pan2PresetForDiffusion(filename: string | null | undefined): Pan2PresetId | null {
  if (!filename) return null;
  const base = filename.replace(/\\/g, "/").split("/").pop()?.toLowerCase() ?? "";
  return PAN2_STACK_PRESETS.find((p) => p.diffusion.filename.toLowerCase() === base)?.id ?? null;
}
