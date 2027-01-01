/**
 * Local Wan 2.2 video catalog (`Comfy-Org/Wan_2.2_ComfyUI_Repackaged`, ungated)
 * plus high/low-noise expert pairing helpers for 14B dual-expert & TI2V-5B video.
 */

import type { VideoWanMode } from "../types/index.js";

const WAN22_REPO = "https://huggingface.co/Comfy-Org/Wan_2.2_ComfyUI_Repackaged/resolve/main";
const WAN22_S2V_PINNED_REPO =
  "https://huggingface.co/Comfy-Org/Wan_2.2_ComfyUI_Repackaged/resolve/5df3a4a3ed0628002308022198249dbbbd045d09";

export type WanVideoModelCategory =
  | "diffusion_models"
  | "text_encoders"
  | "vae"
  | "loras"
  | "audio_encoders";

export interface WanVideoModelFile {
  filename: string;
  url: string;
  category: WanVideoModelCategory;
  sizeBytes: number;
  sha256: string;
}

export const WAN_TEXT_ENCODER: WanVideoModelFile = {
  filename: "umt5_xxl_fp8_e4m3fn_scaled.safetensors",
  url: `${WAN22_REPO}/split_files/text_encoders/umt5_xxl_fp8_e4m3fn_scaled.safetensors`,
  category: "text_encoders",
  sizeBytes: 6_735_906_897,
  sha256: "c3355d30191f1f066b26d93fba017ae9809dce6c627dda5f6a66eaa651204f68",
};

export const WAN_14B_VAE: WanVideoModelFile = {
  filename: "wan_2.1_vae.safetensors",
  url: `${WAN22_REPO}/split_files/vae/wan_2.1_vae.safetensors`,
  category: "vae",
  sizeBytes: 253_815_318,
  sha256: "2fc39d31359a4b0a64f55876d8ff7fa8d780956ae2cb13463b0223e15148976b",
};

export const WAN_5B_VAE: WanVideoModelFile = {
  filename: "wan2.2_vae.safetensors",
  url: `${WAN22_REPO}/split_files/vae/wan2.2_vae.safetensors`,
  category: "vae",
  sizeBytes: 1_409_400_960,
  sha256: "e40321bd36b9709991dae2530eb4ac303dd168276980d3e9bc4b6e2b75fed156",
};

export const WAN_T2V_HIGH_14B: WanVideoModelFile = {
  filename: "wan2.2_t2v_high_noise_14B_fp8_scaled.safetensors",
  url: `${WAN22_REPO}/split_files/diffusion_models/wan2.2_t2v_high_noise_14B_fp8_scaled.safetensors`,
  category: "diffusion_models",
  sizeBytes: 14_293_923_632,
  sha256: "cad711ae211c8b23455ec68cd6a190a33a3d874234a77eb57266d73f8f0e6c9f",
};

export const WAN_T2V_LOW_14B: WanVideoModelFile = {
  filename: "wan2.2_t2v_low_noise_14B_fp8_scaled.safetensors",
  url: `${WAN22_REPO}/split_files/diffusion_models/wan2.2_t2v_low_noise_14B_fp8_scaled.safetensors`,
  category: "diffusion_models",
  sizeBytes: 14_293_923_632,
  sha256: "e71b96d7c82e638694c5e7fb98fac4bfb0e4ddc5fbbb4b1df40da8f0f1278a97",
};

export const WAN_I2V_HIGH_14B: WanVideoModelFile = {
  filename: "wan2.2_i2v_high_noise_14B_fp8_scaled.safetensors",
  url: `${WAN22_REPO}/split_files/diffusion_models/wan2.2_i2v_high_noise_14B_fp8_scaled.safetensors`,
  category: "diffusion_models",
  sizeBytes: 14_294_742_832,
  sha256: "6122e79d55e0f235698d11d657f3b196c5273c830da00b2b013c5a048d5e6a42",
};

export const WAN_I2V_LOW_14B: WanVideoModelFile = {
  filename: "wan2.2_i2v_low_noise_14B_fp8_scaled.safetensors",
  url: `${WAN22_REPO}/split_files/diffusion_models/wan2.2_i2v_low_noise_14B_fp8_scaled.safetensors`,
  category: "diffusion_models",
  sizeBytes: 14_294_742_832,
  sha256: "5471a457b6ac404202a5fbe6c11595a3d5641fc766b00f38763f72303fffc21e",
};

export const WAN_TI2V_5B: WanVideoModelFile = {
  filename: "wan2.2_ti2v_5B_fp16.safetensors",
  url: `${WAN22_REPO}/split_files/diffusion_models/wan2.2_ti2v_5B_fp16.safetensors`,
  category: "diffusion_models",
  sizeBytes: 9_999_658_848,
  sha256: "456f901338bd9eadbded3828b819109a9b68e8a525ca5cf8d0049a69fcfeca1e",
};

export const WAN_S2V_14B: WanVideoModelFile = {
  filename: "wan2.2_s2v_14B_fp8_scaled.safetensors",
  url: `${WAN22_S2V_PINNED_REPO}/split_files/diffusion_models/wan2.2_s2v_14B_fp8_scaled.safetensors`,
  category: "diffusion_models",
  sizeBytes: 16_394_832_474,
  sha256: "140e75af5534ac3d91e710d9df756f7032addd64b341ba2c1c70e3e6da9aa216",
};

export const WAN_S2V_AUDIO_ENCODER: WanVideoModelFile = {
  filename: "wav2vec2_large_english_fp16.safetensors",
  url: `${WAN22_S2V_PINNED_REPO}/split_files/audio_encoders/wav2vec2_large_english_fp16.safetensors`,
  category: "audio_encoders",
  sizeBytes: 630_997_322,
  sha256: "f0017a43ea57ef6b3d4866be607844bbd8cada6d30966f7d70044ed0d63d3f9e",
};

export const WAN_T2V_LIGHTX2V_HIGH_LORA: WanVideoModelFile = {
  filename: "wan2.2_t2v_lightx2v_4steps_lora_v1.1_high_noise.safetensors",
  url: `${WAN22_REPO}/split_files/loras/wan2.2_t2v_lightx2v_4steps_lora_v1.1_high_noise.safetensors`,
  category: "loras",
  sizeBytes: 1_226_977_424,
  sha256: "698321cb86bd30c4af06c9b84e656a1048c8cb54e06d50694536fb5de37fde41",
};

export const WAN_T2V_LIGHTX2V_LOW_LORA: WanVideoModelFile = {
  filename: "wan2.2_t2v_lightx2v_4steps_lora_v1.1_low_noise.safetensors",
  url: `${WAN22_REPO}/split_files/loras/wan2.2_t2v_lightx2v_4steps_lora_v1.1_low_noise.safetensors`,
  category: "loras",
  sizeBytes: 1_226_977_424,
  sha256: "ec95216e614b3c132c11bfb387b11feedf62163150ccc9068bca8a189771e75a",
};

export const WAN_I2V_LIGHTX2V_HIGH_LORA: WanVideoModelFile = {
  filename: "wan2.2_i2v_lightx2v_4steps_lora_v1_high_noise.safetensors",
  url: `${WAN22_REPO}/split_files/loras/wan2.2_i2v_lightx2v_4steps_lora_v1_high_noise.safetensors`,
  category: "loras",
  sizeBytes: 1_226_977_424,
  sha256: "d176c808d6fc461999b68e321efcb7501b20b8c3797523ed0df14f7d1deff11e",
};

export const WAN_I2V_LIGHTX2V_LOW_LORA: WanVideoModelFile = {
  filename: "wan2.2_i2v_lightx2v_4steps_lora_v1_low_noise.safetensors",
  url: `${WAN22_REPO}/split_files/loras/wan2.2_i2v_lightx2v_4steps_lora_v1_low_noise.safetensors`,
  category: "loras",
  sizeBytes: 1_226_977_424,
  sha256: "024f21de095bc8fad9809ded3e9e49a2e170dcf27075da8145ba7d60d8aab7f9",
};

export interface WanVideoStackEntry {
  roleKey: string;
  slot:
    | "diffusion"
    | "low_noise"
    | "text_encoder"
    | "vae"
    | "audio_encoder"
    | "lora_high"
    | "lora_low";
  file: WanVideoModelFile;
  optional?: boolean;
}

export function wanVideoStackEntries(mode: VideoWanMode, dualExpert = true): WanVideoStackEntry[] {
  if (mode === "ti2v_5b") {
    return [
      { roleKey: "generation.video.role_diffusion", slot: "diffusion", file: WAN_TI2V_5B },
      { roleKey: "generation.video.role_text_encoder", slot: "text_encoder", file: WAN_TEXT_ENCODER },
      { roleKey: "generation.video.role_video_vae", slot: "vae", file: WAN_5B_VAE },
    ];
  }
  if (mode === "s2v") {
    return [
      { roleKey: "generation.video.role_diffusion", slot: "diffusion", file: WAN_S2V_14B },
      { roleKey: "generation.video.wan_role_audio_encoder", slot: "audio_encoder", file: WAN_S2V_AUDIO_ENCODER },
      { roleKey: "generation.video.role_text_encoder", slot: "text_encoder", file: WAN_TEXT_ENCODER },
      { roleKey: "generation.video.role_video_vae", slot: "vae", file: WAN_14B_VAE },
    ];
  }
  const high = mode === "i2v" ? WAN_I2V_HIGH_14B : WAN_T2V_HIGH_14B;
  const low = mode === "i2v" ? WAN_I2V_LOW_14B : WAN_T2V_LOW_14B;
  const entries: WanVideoStackEntry[] = [
    { roleKey: "generation.video.wan_role_high_noise", slot: "diffusion", file: high },
  ];
  if (dualExpert) {
    entries.push({ roleKey: "generation.video.wan_role_low_noise", slot: "low_noise", file: low });
  }
  entries.push(
    { roleKey: "generation.video.role_text_encoder", slot: "text_encoder", file: WAN_TEXT_ENCODER },
    { roleKey: "generation.video.role_video_vae", slot: "vae", file: WAN_14B_VAE },
  );
  return entries;
}

export function wanLightX2vLoras(mode: VideoWanMode): WanVideoModelFile[] {
  if (mode === "i2v") return [WAN_I2V_LIGHTX2V_HIGH_LORA, WAN_I2V_LIGHTX2V_LOW_LORA];
  if (mode === "t2v") return [WAN_T2V_LIGHTX2V_HIGH_LORA, WAN_T2V_LIGHTX2V_LOW_LORA];
  return [];
}

function basename(path: string): string {
  return path.replace(/\\/g, "/").split("/").pop() ?? path;
}

function nameTokens(path: string): string[] {
  return basename(path).toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
}

export function isWanVideoDiffusionFilename(filename: string | null | undefined): boolean {
  const lower = (filename ?? "").toLowerCase();
  return lower.includes("wan");
}

export function isWanLowNoiseFilename(filename: string | null | undefined): boolean {
  const tokens = nameTokens(filename ?? "");
  return tokens.some((t) => t === "low" || t.includes("lownoise"));
}

export function isWanHighNoiseFilename(filename: string | null | undefined): boolean {
  const tokens = nameTokens(filename ?? "");
  return tokens.some((t) => t === "high" || t.includes("highnoise"));
}

/**
 * Given an installed Wan 2.2 14B high-noise filename, find the matching
 * low-noise expert in `installed` by replacing `high` with `low` in the basename,
 * falling back to the sole matching T2V/I2V low-noise model if unambiguous.
 */
export function findWanVideoLowNoisePartner(
  highNoiseModel: string | null | undefined,
  installed: readonly string[],
): string | null {
  if (!highNoiseModel || !isWanHighNoiseFilename(highNoiseModel)) return null;
  const candidates = installed.filter((name) => isWanLowNoiseFilename(name));
  if (candidates.length === 0) return null;

  const swapped = basename(highNoiseModel).toLowerCase().replace(/high/g, "low");
  const exact = candidates.find((name) => basename(name).toLowerCase() === swapped);
  if (exact) return exact;

  const wantI2v = nameTokens(highNoiseModel).includes("i2v");
  const sameKind = candidates.filter((name) => nameTokens(name).includes("i2v") === wantI2v);
  if (sameKind.length === 1) return sameKind[0];
  return candidates.length === 1 ? candidates[0] : null;
}

/**
 * Infer matching low-noise LoRA filename for a Wan 2.2 high-noise LoRA if installed.
 */
export function findWanLowNoiseLoraPartner(
  highNoiseLora: string | null | undefined,
  installedLoras: readonly string[],
): string | null {
  if (!highNoiseLora || !isWanHighNoiseFilename(highNoiseLora)) return null;
  const swapped = basename(highNoiseLora).toLowerCase().replace(/high/g, "low");
  return installedLoras.find((name) => basename(name).toLowerCase() === swapped) ?? null;
}

export function wanDiffusionChoices(
  diffusionModels: readonly string[],
  mode: VideoWanMode,
  role: "high" | "low",
): string[] {
  const wanOnly = diffusionModels.filter((m) => isWanVideoDiffusionFilename(m));
  const pool = wanOnly.length > 0 ? wanOnly : [...diffusionModels];
  if (mode === "ti2v_5b") {
    const ti2v = pool.filter((m) => {
      const tokens = nameTokens(m);
      return tokens.includes("ti2v") || tokens.includes("5b");
    });
    return ti2v.length > 0 ? ti2v : pool;
  }
  if (mode === "s2v") {
    const s2v = pool.filter((m) => nameTokens(m).includes("s2v"));
    if (s2v.length > 0) return s2v;
  }
  const byExpert = pool.filter((m) => {
    const tokens = nameTokens(m);
    const is5b = tokens.includes("ti2v") || tokens.includes("5b");
    if (is5b) return false;
    return role === "low" ? isWanLowNoiseFilename(m) : !isWanLowNoiseFilename(m);
  });
  const byKind = byExpert.filter((m) => {
    const tokens = nameTokens(m);
    const hasI2v = tokens.includes("i2v") || tokens.includes("flf2v");
    const hasS2v = tokens.includes("s2v");
    if (mode === "s2v") return hasS2v;
    if (hasS2v) return false;
    return mode === "i2v" ? hasI2v || !tokens.includes("t2v") : !hasI2v;
  });
  return byKind.length > 0 ? byKind : byExpert.length > 0 ? byExpert : pool;
}

export function nonH3VideoLoraChoices(
  allLoras: readonly string[],
  h3VideoLoras: readonly string[],
): string[] {
  if (h3VideoLoras.length === 0) return [...allLoras];
  const h3Set = new Set(h3VideoLoras);
  return allLoras.filter((name) => !h3Set.has(name));
}
