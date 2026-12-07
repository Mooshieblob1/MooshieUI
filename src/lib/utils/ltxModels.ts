/**
 * Local LTX-2.5 model catalog.
 *
 * Official Lightricks weights (`https://huggingface.co/Lightricks/LTX-2.5`) are
 * gated and require accepting the license on Hugging Face plus configuring an
 * HF token in Settings (`hf_token`). Unsloth's GGUF mirrors
 * (`https://huggingface.co/unsloth/LTX-2.5-GGUF`) are ungated and include the
 * compatible text encoder, video VAE, audio VAE, and x2 spatial upscaler.
 */

export const LTX_MODEL_PAGE_URL = "https://huggingface.co/Lightricks/LTX-2.5";

const LTX_OFFICIAL_REPO = "https://huggingface.co/Lightricks/LTX-2.5/resolve/main";
const LTX_GGUF_REPO = "https://huggingface.co/unsloth/LTX-2.5-GGUF/resolve/main";

export type LtxModelCategory =
  | "diffusion_models"
  | "text_encoders"
  | "vae"
  | "loras"
  | "latent_upscale_models";

export interface LtxModelFile {
  filename: string;
  url: string;
  category: LtxModelCategory;
  sizeBytes: number;
  sha256: string;
  requiresHfAuth?: boolean;
}

export type LtxPresetId = "gguf_q4" | "gguf_q8" | "int8" | "nvfp4" | "bf16" | "custom";

export interface LtxStackPreset {
  id: LtxPresetId;
  labelKey: string;
  requiresHfAuth: boolean;
  diffusion: LtxModelFile;
  textEncoder: LtxModelFile;
  videoVae: LtxModelFile;
  audioVae: LtxModelFile;
  latentUpscaler: LtxModelFile;
}

export const LTX_DIFFUSION_GGUF_Q4: LtxModelFile = {
  filename: "ltx-2.5-22b-distilled-UD-Q4_K_XL.gguf",
  url: `${LTX_GGUF_REPO}/distilled/ltx-2.5-22b-distilled-UD-Q4_K_XL.gguf`,
  category: "diffusion_models",
  sizeBytes: 14_000_234_880,
  sha256: "55442750eb0013d94fffaa4dadb577c5f4dc07107ec04389d41444f6e517d980",
};

export const LTX_DIFFUSION_GGUF_Q8: LtxModelFile = {
  filename: "ltx-2.5-22b-distilled-Q8_0.gguf",
  url: `${LTX_GGUF_REPO}/distilled/ltx-2.5-22b-distilled-Q8_0.gguf`,
  category: "diffusion_models",
  sizeBytes: 22_779_666_816,
  sha256: "110f262ab19e1580613fd6d0cc9a58b91ddfd79b5dc603d137f4ba3b62a874ba",
};

export const LTX_DIFFUSION_INT8: LtxModelFile = {
  filename: "ltx-2.5-22b-distilled-transformer-comfy-int8-convrot.safetensors",
  url: `${LTX_OFFICIAL_REPO}/diffusion_models/ltx-2.5-22b-distilled-transformer-comfy-int8-convrot.safetensors`,
  category: "diffusion_models",
  sizeBytes: 21_504_034_224,
  sha256: "c4279eeff115cbeaca494bd2183e7d768c38fe85a184dc6afbb7159157c44334",
  requiresHfAuth: true,
};

export const LTX_DIFFUSION_NVFP4: LtxModelFile = {
  filename: "ltx-2.5-22b-distilled-transformer-nvfp4.safetensors",
  url: `${LTX_OFFICIAL_REPO}/diffusion_models/ltx-2.5-22b-distilled-transformer-nvfp4.safetensors`,
  category: "diffusion_models",
  sizeBytes: 18_721_548_408,
  sha256: "4b94231e734c1950f8f6826cb8bd8715d94be5b3e04f8256ee060c5bc3886c30",
  requiresHfAuth: true,
};

export const LTX_DIFFUSION_BF16: LtxModelFile = {
  filename: "ltx-2.5-22b-distilled-transformer-bf16.safetensors",
  url: `${LTX_OFFICIAL_REPO}/diffusion_models/ltx-2.5-22b-distilled-transformer-bf16.safetensors`,
  category: "diffusion_models",
  sizeBytes: 42_018_190_584,
  sha256: "31eb3cad89b9e54e99dd3baf286f70825ac4f6c660a70d9184d895be76d7bff4",
  requiresHfAuth: true,
};

export const LTX_TEXT_ENCODER_INT8: LtxModelFile = {
  filename: "gemma4-12b-with-proj-ltx-2.5-comfy-int8-convrot.safetensors",
  url: `${LTX_OFFICIAL_REPO}/text_encoders/gemma4-12b-with-proj-ltx-2.5-comfy-int8-convrot.safetensors`,
  category: "text_encoders",
  sizeBytes: 15_372_969_374,
  sha256: "6ce688a0aa98a5fa36a9f1e6c3f42152a498cc2b53ee8c15674c64244f91487f",
  requiresHfAuth: true,
};

export const LTX_TEXT_ENCODER_BF16: LtxModelFile = {
  filename: "gemma4-12b-with-proj-ltx-2.5-bf16.safetensors",
  url: `${LTX_GGUF_REPO}/text_encoders/gemma4-12b-with-proj-ltx-2.5-bf16.safetensors`,
  category: "text_encoders",
  sizeBytes: 26_263_858_182,
  sha256: "ef7243612fdae7a75cb4d5cee9433e81380675fb6c213bd98ae74a9cd16561d1",
};

export const LTX_VIDEO_VAE_CONV: LtxModelFile = {
  filename: "ltx-2.5-video-vae-conv-bf16.safetensors",
  url: `${LTX_GGUF_REPO}/vae/ltx-2.5-video-vae-conv-bf16.safetensors`,
  category: "vae",
  sizeBytes: 1_452_269_922,
  sha256: "685b06ee3d9b2039647698fc4ea33175112462fc374e2777312c907897dfce8d",
};

export const LTX_VIDEO_VAE: LtxModelFile = {
  filename: "ltx-2.5-video-vae-bf16.safetensors",
  url: `${LTX_OFFICIAL_REPO}/vae/ltx-2.5-video-vae-bf16.safetensors`,
  category: "vae",
  sizeBytes: 1_472_223_346,
  sha256: "847e14ca7f3355debca0cea4eaa24ac0fbcdf0061da054ac89ca638a869ddba3",
  requiresHfAuth: true,
};

export const LTX_AUDIO_VAE: LtxModelFile = {
  filename: "ltx-2.5-audio-vae-bf16.safetensors",
  url: `${LTX_GGUF_REPO}/vae/ltx-2.5-audio-vae-bf16.safetensors`,
  category: "vae",
  sizeBytes: 364_866_540,
  sha256: "c52733d37f6a7fb7949c3dc0fb468c6cb2169e4d836983a73babb9f0d54837a5",
};

export const LTX_LATENT_UPSCALER_X2: LtxModelFile = {
  filename: "ltx-2.5-latent-spatial-upscaler-x2-bf16-1.0.safetensors",
  url: `${LTX_GGUF_REPO}/latent_upscale_models/ltx-2.5-latent-spatial-upscaler-x2-bf16-1.0.safetensors`,
  category: "latent_upscale_models",
  sizeBytes: 995_778_752,
  sha256: "eb5a71fe4068ee87ccdb1c3aa635e547ca76bd2d30ae20ae889f2c325c0677e8",
};

export const LTX_STACK_PRESETS: readonly LtxStackPreset[] = [
  {
    id: "gguf_q4",
    labelKey: "generation.video.ltx_stack_gguf_q4",
    requiresHfAuth: false,
    diffusion: LTX_DIFFUSION_GGUF_Q4,
    textEncoder: LTX_TEXT_ENCODER_BF16,
    videoVae: LTX_VIDEO_VAE_CONV,
    audioVae: LTX_AUDIO_VAE,
    latentUpscaler: LTX_LATENT_UPSCALER_X2,
  },
  {
    id: "gguf_q8",
    labelKey: "generation.video.ltx_stack_gguf_q8",
    requiresHfAuth: false,
    diffusion: LTX_DIFFUSION_GGUF_Q8,
    textEncoder: LTX_TEXT_ENCODER_BF16,
    videoVae: LTX_VIDEO_VAE_CONV,
    audioVae: LTX_AUDIO_VAE,
    latentUpscaler: LTX_LATENT_UPSCALER_X2,
  },
  {
    id: "int8",
    labelKey: "generation.video.ltx_stack_int8",
    requiresHfAuth: true,
    diffusion: LTX_DIFFUSION_INT8,
    textEncoder: LTX_TEXT_ENCODER_INT8,
    videoVae: LTX_VIDEO_VAE,
    audioVae: LTX_AUDIO_VAE,
    latentUpscaler: LTX_LATENT_UPSCALER_X2,
  },
  {
    id: "nvfp4",
    labelKey: "generation.video.ltx_stack_nvfp4",
    requiresHfAuth: true,
    diffusion: LTX_DIFFUSION_NVFP4,
    textEncoder: LTX_TEXT_ENCODER_INT8,
    videoVae: LTX_VIDEO_VAE,
    audioVae: LTX_AUDIO_VAE,
    latentUpscaler: LTX_LATENT_UPSCALER_X2,
  },
  {
    id: "bf16",
    labelKey: "generation.video.ltx_stack_bf16",
    requiresHfAuth: true,
    diffusion: LTX_DIFFUSION_BF16,
    textEncoder: LTX_TEXT_ENCODER_BF16,
    videoVae: LTX_VIDEO_VAE,
    audioVae: LTX_AUDIO_VAE,
    latentUpscaler: LTX_LATENT_UPSCALER_X2,
  },
];

export const LTX_DEFAULT_PRESET: LtxPresetId = "gguf_q4";

export function ltxStackFiles(
  presetId: LtxPresetId,
  includeUpscaler = true,
): { roleKey: string; slot: "diffusion" | "text_encoder" | "video_vae" | "audio_vae" | "upscaler"; file: LtxModelFile }[] {
  const preset = LTX_STACK_PRESETS.find((p) => p.id === presetId);
  if (!preset) return [];
  const list: { roleKey: string; slot: "diffusion" | "text_encoder" | "video_vae" | "audio_vae" | "upscaler"; file: LtxModelFile }[] = [
    { roleKey: "generation.video.role_diffusion", slot: "diffusion", file: preset.diffusion },
    { roleKey: "generation.video.role_text_encoder", slot: "text_encoder", file: preset.textEncoder },
    { roleKey: "generation.video.role_video_vae", slot: "video_vae", file: preset.videoVae },
    { roleKey: "generation.video.role_audio_vae", slot: "audio_vae", file: preset.audioVae },
  ];
  if (includeUpscaler) {
    list.push({
      roleKey: "generation.video.ltx_role_upscaler",
      slot: "upscaler",
      file: preset.latentUpscaler,
    });
  }
  return list;
}

export function isLtxModelFilename(filename: string | null | undefined): boolean {
  const lower = (filename ?? "").toLowerCase();
  return lower.includes("ltx-2") || lower.includes("ltx2") || lower.includes("ltx_2");
}

export function ltxPresetForDiffusion(filename: string | null | undefined): LtxPresetId | null {
  if (!filename) return null;
  const base = filename.replace(/\\/g, "/").split("/").pop()?.toLowerCase() ?? "";
  return LTX_STACK_PRESETS.find((p) => p.diffusion.filename.toLowerCase() === base)?.id ?? null;
}
