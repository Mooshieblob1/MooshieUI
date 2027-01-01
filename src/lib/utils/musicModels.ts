import type { AceEditMode, MusicCapabilities, MusicEngine, MusicParams } from "../types/music.js";

export interface MusicModelDownloadFile {
  id: string;
  label: string;
  category: "checkpoints" | "diffusion_models" | "text_encoders" | "vae";
  filename: string;
  url: string;
  sha256: string;
  sizeLabel: string;
}

export const MUSIC_ENGINES: readonly MusicEngine[] = [
  "yue2",
  "ace_music_flash",
  "ace_step_15",
  "minimax_music_3",
];

export const ACE_EDIT_MODES: readonly AceEditMode[] = [
  "generate",
  "cover",
  "repaint",
  "extend",
];

export const ACE_MUSIC_FLASH_DOWNLOAD_FILE: MusicModelDownloadFile = {
  id: "ace_music_flash_int8",
  label: "ace_music_v1_flash_int8_convrot.safetensors",
  category: "checkpoints",
  filename: "ace_music_v1_flash_int8_convrot.safetensors",
  url: "https://huggingface.co/Comfy-Org/ACE-Music-V1-Flash/resolve/1979a25ee34ef091fe5db38db08f4d6ad0649d0f/checkpoints/ace_music_v1_flash_int8_convrot.safetensors",
  sha256: "488199ccb20e60b094a89b4f0a1e3a1d490a474e82eafe81ccb7c8baaa7fa71f",
  sizeLabel: "6.44 GiB",
};

export const YUE2_DOWNLOADS: Record<"int8_convrot" | "bf16", MusicModelDownloadFile> = {
  int8_convrot: {
    id: "yue2_int8",
    label: "yue2_3b_int8_convrot.safetensors",
    category: "checkpoints",
    filename: "yue2_3b_int8_convrot.safetensors",
    url: "https://huggingface.co/Comfy-Org/YuE2/resolve/8e6fcf0f23252ed188b634bd50d44f4b01fba890/checkpoints/yue2_3b_int8_convrot.safetensors",
    sha256: "96fe199377309001ed8cd26a944baeee8cc31a20ba7c36d1d3c0a7e1f4149db6",
    sizeLabel: "3.9 GiB",
  },
  bf16: {
    id: "yue2_bf16",
    label: "yue2_3b_bf16.safetensors",
    category: "checkpoints",
    filename: "yue2_3b_bf16.safetensors",
    url: "https://huggingface.co/Comfy-Org/YuE2/resolve/8e6fcf0f23252ed188b634bd50d44f4b01fba890/checkpoints/yue2_3b_bf16.safetensors",
    sha256: "33765adbf9813c9a50318218760b2fd819a319862460a04884607581961c6fee",
    sizeLabel: "7.5 GiB",
  },
};

const ACE_HF_BASE =
  "https://huggingface.co/Comfy-Org/ace_step_1.5_ComfyUI_files/resolve/main";

export const ACE_STEP_15_AIO_FILE: MusicModelDownloadFile = {
  id: "acestep15_aio",
  label: "ace_step_1.5_turbo_aio.safetensors",
  category: "checkpoints",
  filename: "ace_step_1.5_turbo_aio.safetensors",
  url: `${ACE_HF_BASE}/checkpoints/ace_step_1.5_turbo_aio.safetensors`,
  sha256: "67b0f43aa5c51c840bd0228e6a935d8ff416ec87e5df2fc0637da17a561252bc",
  sizeLabel: "9.3 GiB",
};

export const ACE_STEP_15_SPLIT_TURBO_FILES: readonly MusicModelDownloadFile[] = [
  {
    id: "acestep15_dit_turbo",
    label: "acestep_v1.5_turbo.safetensors",
    category: "diffusion_models",
    filename: "acestep_v1.5_turbo.safetensors",
    url: `${ACE_HF_BASE}/split_files/diffusion_models/acestep_v1.5_turbo.safetensors`,
    sha256: "3f6e0797fad420a39bd33979eb6e840e30989e34a3794e843d23b60ec6e422d7",
    sizeLabel: "4.5 GiB",
  },
  {
    id: "acestep15_te_06b",
    label: "qwen_0.6b_ace15.safetensors",
    category: "text_encoders",
    filename: "qwen_0.6b_ace15.safetensors",
    url: `${ACE_HF_BASE}/split_files/text_encoders/qwen_0.6b_ace15.safetensors`,
    sha256: "fd4590c82153b8ddb67e15a2e7aaa8afa8b83a858c8a9b82a4831063156aa7a7",
    sizeLabel: "1.1 GiB",
  },
  {
    id: "acestep15_te_17b",
    label: "qwen_1.7b_ace15.safetensors",
    category: "text_encoders",
    filename: "qwen_1.7b_ace15.safetensors",
    url: `${ACE_HF_BASE}/split_files/text_encoders/qwen_1.7b_ace15.safetensors`,
    sha256: "ed63e9247d1f55f3ace04fa11e95b085fc82d459c82c5626f0b2e37b91ebd710",
    sizeLabel: "3.5 GiB",
  },
  {
    id: "acestep15_vae",
    label: "ace_1.5_vae.safetensors",
    category: "vae",
    filename: "ace_1.5_vae.safetensors",
    url: `${ACE_HF_BASE}/split_files/vae/ace_1.5_vae.safetensors`,
    sha256: "6de92e3a862acd287e08b024ac90f0783a8635451b728721a33ff03565bcb2bb",
    sizeLabel: "322 MiB",
  },
];

export const ACE_STEP_15_4B_ENCODER_FILE: MusicModelDownloadFile = {
  id: "acestep15_te_4b",
  label: "qwen_4b_ace15.safetensors",
  category: "text_encoders",
  filename: "qwen_4b_ace15.safetensors",
  url: `${ACE_HF_BASE}/split_files/text_encoders/qwen_4b_ace15.safetensors`,
  sha256: "ffe5ffb855086c2ab55e467e9859fb01894781020a0376484dd19de166b79873",
  sizeLabel: "7.8 GiB",
};

const MINIMAX_HF_BASE =
  "https://huggingface.co/Comfy-Org/MiniMax-Music-3/resolve/main";

export const MINIMAX_MUSIC_3_INT8_FILES: readonly MusicModelDownloadFile[] = [
  {
    id: "mm3_dit_int8",
    label: "minimax_music3_dit_int8_convrot.safetensors",
    category: "diffusion_models",
    filename: "minimax_music3_dit_int8_convrot.safetensors",
    url: `${MINIMAX_HF_BASE}/diffusion_models/minimax_music3_dit_int8_convrot.safetensors`,
    sha256: "d6b959633e69899f99f3a92d6741c0fe79f26958a30811e50e372ef978b24d5f",
    sizeLabel: "2.3 GiB",
  },
  {
    id: "mm3_te_int8",
    label: "minimax_music3_text_encoder_pruned_int8_convrot.safetensors",
    category: "text_encoders",
    filename: "minimax_music3_text_encoder_pruned_int8_convrot.safetensors",
    url: `${MINIMAX_HF_BASE}/text_encoders/minimax_music3_text_encoder_pruned_int8_convrot.safetensors`,
    sha256: "010b7416d2336a08c711bc22ee65849c9623069ddb7d89bec011a75699e52014",
    sizeLabel: "8.6 GiB",
  },
  {
    id: "mm3_vae",
    label: "minimax_music3_dav.safetensors",
    category: "vae",
    filename: "minimax_music3_dav.safetensors",
    url: `${MINIMAX_HF_BASE}/vae/minimax_music3_dav.safetensors`,
    sha256: "2a32155b769be01445fcc2a8663b910fc9e1751e18dc1c3ec528064512d9ef0c",
    sizeLabel: "207 MiB",
  },
];

export const MINIMAX_MUSIC_3_FP16_DIT_FILE: MusicModelDownloadFile = {
  id: "mm3_dit_fp16",
  label: "minimax_music3_dit_fp16.safetensors",
  category: "diffusion_models",
  filename: "minimax_music3_dit_fp16.safetensors",
  url: `${MINIMAX_HF_BASE}/diffusion_models/minimax_music3_dit_fp16.safetensors`,
  sha256: "45494a2b6b69af115902ff28eaf54118d19067aa54da01000f3e3efce7ba0e34",
  sizeLabel: "4.6 GiB",
};

export const ACE_TIME_SIGNATURES = ["2", "3", "4", "6"] as const;

const KEY_ROOTS = [
  "C", "C#", "Db", "D", "D#", "Eb", "E", "F", "F#", "Gb", "G", "G#", "Ab", "A", "A#", "Bb", "B",
] as const;

export const ACE_KEYSCALES: readonly string[] = [
  ...KEY_ROOTS.map((r) => `${r} major`),
  ...KEY_ROOTS.map((r) => `${r} minor`),
];

export const ACE_LANGUAGES = [
  "en", "zh", "ja", "ko", "es", "fr", "de", "pt", "it", "ru", "yue", "ar", "az", "bg", "bn", "ca",
  "cs", "da", "el", "fa", "fi", "he", "hi", "hr", "ht", "hu", "id", "is", "la", "lt", "ms", "ne",
  "nl", "no", "pa", "pl", "ro", "sa", "sk", "sr", "sv", "sw", "ta", "te", "th", "tl", "tr", "uk",
  "ur", "vi", "unknown",
] as const;

export function normalizeMusicEngine(engine?: string | null): MusicEngine {
  if (
    engine === "ace_music_flash" ||
    engine === "ace_step_15" ||
    engine === "minimax_music_3"
  ) {
    return engine;
  }
  return "yue2";
}

export function normalizeAceEditMode(mode?: string | null): AceEditMode {
  if (mode === "cover" || mode === "repaint" || mode === "extend") return mode;
  return "generate";
}

export function musicEngineLabel(engine?: string | null): string {
  switch (normalizeMusicEngine(engine)) {
    case "ace_music_flash":
      return "ACE Music V1 Flash";
    case "ace_step_15":
      return "ACE-Step 1.5";
    case "minimax_music_3":
      return "MiniMax Music 3";
    default:
      return "YuE2";
  }
}

export function engineMaxDuration(engine?: string | null): number {
  switch (normalizeMusicEngine(engine)) {
    case "ace_step_15":
      return 1000;
    case "ace_music_flash":
      return 600;
    default:
      return 360;
  }
}

export function defaultStepsForEngine(engine?: string | null, checkpoint = ""): number {
  switch (normalizeMusicEngine(engine)) {
    case "ace_music_flash":
      return 15;
    case "ace_step_15": {
      const lower = checkpoint.toLowerCase();
      return lower.includes("base") || lower.includes("sft") ? 50 : 8;
    }
    case "minimax_music_3":
      return 30;
    default:
      return 32;
  }
}

export function defaultDitCfgForEngine(engine?: string | null, checkpoint = ""): number | undefined {
  switch (normalizeMusicEngine(engine)) {
    case "ace_step_15": {
      const lower = checkpoint.toLowerCase();
      if (lower.includes("base")) return 6.0;
      if (lower.includes("sft")) return 7.0;
      return 1.0;
    }
    case "minimax_music_3":
      return 1.7;
    default:
      return undefined;
  }
}

export function isAceStepAioCheckpoint(
  caps: MusicCapabilities | null,
  checkpoint: string,
): boolean {
  if (!checkpoint) return false;
  if (caps?.ace_step_15_checkpoints?.includes(checkpoint)) return true;
  if (caps?.ace_step_15_diffusion_models?.includes(checkpoint)) return false;
  return checkpoint.toLowerCase().includes("aio");
}

export function pickPreferredAceEncoders(encoders: readonly string[]): {
  primary: string;
  secondary: string;
} {
  if (encoders.length === 0) return { primary: "", secondary: "" };
  const primary =
    encoders.find((e) => e.toLowerCase().includes("0.6b")) ?? encoders[0] ?? "";
  const others = encoders.filter((e) => e !== primary);
  const secondary =
    others.find((e) => e.toLowerCase().includes("1.7b")) ??
    others.find((e) => e.toLowerCase().includes("4b")) ??
    others[0] ??
    "";
  return { primary, secondary };
}

export function pickPreferredMinimaxEncoder(encoders: readonly string[]): string {
  return (
    encoders.find((e) => e.toLowerCase().includes("int8")) ??
    encoders.find((e) => e.toLowerCase().includes("pruned")) ??
    encoders[0] ??
    ""
  );
}

export function aceStepModelOptions(caps: MusicCapabilities | null): string[] {
  if (!caps) return [];
  return [
    ...(caps.ace_step_15_checkpoints ?? []),
    ...(caps.ace_step_15_diffusion_models ?? []),
  ];
}

export function engineMissingNodes(engine: MusicEngine, caps: MusicCapabilities | null): string[] {
  if (!caps) return [];
  switch (engine) {
    case "ace_music_flash":
      return caps.ace_music_flash_missing_nodes ?? [];
    case "ace_step_15":
      return caps.ace_step_15_missing_nodes ?? [];
    case "minimax_music_3":
      return caps.minimax_music_3_missing_nodes ?? [];
    default:
      return caps.missing_nodes ?? [];
  }
}

export function hasFlashYue2Bridge(caps: MusicCapabilities | null): boolean {
  if (!caps) return false;
  if ((caps.ace_flash_yue2_bridge_missing_nodes ?? []).length > 0) return false;
  if ((caps.ace_music_flash_checkpoints ?? []).length === 0 || caps.checkpoints.length === 0) {
    return false;
  }
  if (!caps.workers?.length) return true;
  return caps.workers.some(
    (w) =>
      (w.ace_music_flash_missing_nodes ?? []).length === 0 &&
      (w.ace_music_flash_checkpoints ?? []).length > 0 &&
      (w.ace_flash_yue2_bridge_missing_nodes ?? []).length === 0 &&
      w.checkpoints.length > 0,
  );
}

export function aceStepEditAvailable(caps: MusicCapabilities | null): boolean {
  return !!caps && (caps.ace_step_15_edit_missing_nodes ?? []).length === 0;
}

export function isLocalEngineReady(
  engine: MusicEngine,
  caps: MusicCapabilities | null,
  params: Pick<
    MusicParams,
    | "checkpoint"
    | "text_encoder"
    | "text_encoder_2"
    | "vae"
    | "render_with_yue2"
    | "yue2_checkpoint"
    | "edit_mode"
    | "source_audio"
    | "reference_timbre_audio"
    | "loras"
    | "cover"
  >,
): boolean {
  if (!caps || engineMissingNodes(engine, caps).length > 0) return false;
  if (engine === "yue2") {
    return caps.checkpoints.includes(params.checkpoint);
  }
  if (engine === "ace_music_flash") {
    if (!(caps.ace_music_flash_checkpoints ?? []).includes(params.checkpoint)) return false;
    if (params.render_with_yue2) {
      if ((caps.ace_flash_yue2_bridge_missing_nodes ?? []).length > 0) return false;
      const yue2Ckpt = params.yue2_checkpoint?.trim() ?? "";
      if (!yue2Ckpt || !caps.checkpoints.includes(yue2Ckpt)) return false;
      if (
        caps.workers?.length &&
        !caps.workers.some(
          (w) =>
            (w.ace_music_flash_missing_nodes ?? []).length === 0 &&
            (w.ace_music_flash_checkpoints ?? []).includes(params.checkpoint) &&
            (w.ace_flash_yue2_bridge_missing_nodes ?? []).length === 0 &&
            w.checkpoints.includes(yue2Ckpt),
        )
      ) {
        return false;
      }
    }
    if (params.cover && params.source_audio?.trim()) {
      if ((caps.cover_missing_nodes ?? []).length > 0 || (caps.audio_encoders ?? []).length === 0) {
        return false;
      }
    }
    return true;
  }
  if (engine === "ace_step_15") {
    const mode = normalizeAceEditMode(params.edit_mode);
    const hasTimbre = !!params.reference_timbre_audio?.trim();
    const hasLoras = (params.loras ?? []).some((l) => l.name.trim().length > 0);
    if (mode !== "generate") {
      if (!params.source_audio?.trim()) return false;
      if ((caps.ace_step_15_edit_missing_nodes ?? []).length > 0) return false;
    } else if ((hasTimbre || hasLoras) && (caps.ace_step_15_edit_missing_nodes ?? []).length > 0) {
      return false;
    }
    if (caps.ace_step_15_checkpoints?.includes(params.checkpoint)) return true;
    if (!caps.ace_step_15_diffusion_models?.includes(params.checkpoint)) return false;
    const te1 = params.text_encoder?.trim() ?? "";
    const te2 = params.text_encoder_2?.trim() ?? "";
    const vae = params.vae?.trim() ?? "";
    if (!te1 || !vae) return false;
    if (!(caps.ace_step_15_text_encoders ?? []).includes(te1)) return false;
    if (te2 && !(caps.ace_step_15_text_encoders ?? []).includes(te2)) return false;
    return (caps.ace_step_15_vaes ?? []).includes(vae);
  }
  if (!(caps.minimax_music_3_diffusion_models ?? []).includes(params.checkpoint)) return false;
  const te = params.text_encoder?.trim() ?? "";
  const vae = params.vae?.trim() ?? "";
  return (
    !!te &&
    !!vae &&
    (caps.minimax_music_3_text_encoders ?? []).includes(te) &&
    (caps.minimax_music_3_vaes ?? []).includes(vae)
  );
}
