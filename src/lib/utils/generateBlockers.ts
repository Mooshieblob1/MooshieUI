import {
  allArchitectures,
  encoderMatches,
  slotMatches,
  vaeMatches,
  type ArchitectureModelFile,
  type ArchitectureSpec,
} from "./architectures.js";

export type GenerateBlockerId =
  | "comfyui_disconnected"
  | "no_model"
  | "missing_strict_encoder"
  | "missing_strict_vae"
  | "missing_required_slot"
  | "missing_input_image"
  | "missing_novelai_key";

export interface GenerateBlocker {
  id: GenerateBlockerId;
  slotKey?: string;
  slotLabel?: string;
  expected?: string;
  clipType?: string;
  download?: ArchitectureModelFile | null;
}

export interface TurboLoraHighCfgWarning {
  id: "turbo_lora_high_cfg";
  loraName: string;
  currentCfg: number;
  recommendedCfg: number;
  recommendedSteps: number;
}

export interface GenerateBlockerReport {
  blockers: GenerateBlocker[];
  warnings: TurboLoraHighCfgWarning[];
}

export interface GenerateBlockerLora {
  name: string;
  enabled?: boolean;
  strength_model?: number;
}

export interface GenerateBlockerContext {
  mode: string;
  isNovelAi: boolean;
  isComfyPartner: boolean;
  novelAiApiKeyConfigured: boolean;
  connected: boolean;
  useSplitModel: boolean;
  checkpoint: string;
  diffusionModel: string;
  modelFamily: string;
  clipModel: string;
  vae: string;
  splitVaeFromModelFile?: boolean;
  architectureFiles?: Record<string, string>;
  inputImage?: string | null;
  editReferenceImages?: (string | null)[];
  isCanvasMode?: boolean;
  isPaused?: boolean;
  pausedEditArmed?: boolean;
  loras?: readonly GenerateBlockerLora[];
  cfg: number;
  architectures?: readonly ArchitectureSpec[];
}

const TURBO_LORA_RE =
  /(?:^|[\s/\\._-])(turbo|lightning|lcm|dmd2?|hyper|4[-_]?steps?|8[-_]?steps?)(?=$|[\s/\\._-])/i;
const FOUR_STEP_LORA_RE =
  /(?:^|[\s/\\._-])(4[-_]?steps?|lightning|dmd2?|lcm)(?=$|[\s/\\._-])/i;

function findFamilySpec(
  familyId: string | null | undefined,
  specs: readonly ArchitectureSpec[],
) {
  if (!familyId) return null;
  for (const arch of specs) {
    const family = arch.families.find((f) => f.family === familyId);
    if (family) return { arch, family };
  }
  return null;
}

function hasAnyInputImage(ctx: GenerateBlockerContext): boolean {
  if (ctx.mode === "image_edit") {
    return Boolean(ctx.editReferenceImages?.some((img) => !!img && img.trim() !== ""));
  }
  if (ctx.mode === "img2img" || ctx.mode === "inpainting" || ctx.mode === "outpainting") {
    if (ctx.isCanvasMode || ctx.isPaused || ctx.pausedEditArmed) {
      return true;
    }
    return Boolean(ctx.inputImage && ctx.inputImage.trim() !== "");
  }
  return true;
}

export function detectTurboLoraWarning(
  ctx: Pick<GenerateBlockerContext, "mode" | "isNovelAi" | "isComfyPartner" | "loras" | "cfg">,
): TurboLoraHighCfgWarning | null {
  if (ctx.isNovelAi || ctx.isComfyPartner || ctx.mode === "video") return null;
  if (!(ctx.cfg > 1.5)) return null;

  for (const lora of ctx.loras ?? []) {
    if (lora.enabled === false) continue;
    const rawName = lora.name?.trim();
    if (!rawName) continue;
    const baseName = rawName.split(/[\\/]/).pop() ?? rawName;
    if (!TURBO_LORA_RE.test(baseName)) continue;

    return {
      id: "turbo_lora_high_cfg",
      loraName: rawName,
      currentCfg: ctx.cfg,
      recommendedCfg: 1.0,
      recommendedSteps: FOUR_STEP_LORA_RE.test(baseName) ? 4 : 8,
    };
  }
  return null;
}

export function evaluateGenerateBlockers(ctx: GenerateBlockerContext): GenerateBlockerReport {
  const blockers: GenerateBlocker[] = [];
  const specs = ctx.architectures ?? allArchitectures();

  if (ctx.isNovelAi) {
    if (!ctx.novelAiApiKeyConfigured) {
      blockers.push({ id: "missing_novelai_key" });
    }
  } else if (!ctx.isComfyPartner) {
    if (!ctx.connected) {
      blockers.push({ id: "comfyui_disconnected" });
    }

    if (ctx.mode !== "video") {
      const hasCheckpoint = ctx.checkpoint.trim() !== "";
      const hasDiffusion = ctx.diffusionModel.trim() !== "";
      const hasModel = ctx.useSplitModel ? (hasDiffusion || hasCheckpoint) : hasCheckpoint;

      if (!hasModel) {
        blockers.push({ id: "no_model" });
      } else {
        const found = findFamilySpec(ctx.modelFamily, specs);
        if (found) {
          if (ctx.useSplitModel) {
            const enc = found.family.text_encoder ?? found.arch.text_encoder;
            if (enc?.strict) {
              const clip = ctx.clipModel.trim();
              if (!clip || !encoderMatches(enc, clip)) {
                blockers.push({
                  id: "missing_strict_encoder",
                  expected: enc.download?.filename ?? enc.clip_type,
                  clipType: enc.clip_type,
                  download: enc.download,
                });
              }
            }
          }

          const vaeSpec = found.family.vae ?? found.arch.vae;
          if (vaeSpec?.strict) {
            const requiresSeparateVae =
              (ctx.useSplitModel && !ctx.splitVaeFromModelFile) || found.arch.split_only;
            const trimmedVae = ctx.vae.trim();
            const vaeInvalid = trimmedVae
              ? !vaeMatches(vaeSpec, trimmedVae)
              : requiresSeparateVae;
            if (vaeInvalid) {
              blockers.push({
                id: "missing_strict_vae",
                expected: vaeSpec.download?.filename ?? vaeSpec.basenames[0] ?? "",
                download: vaeSpec.download,
              });
            }
          }

          if (ctx.useSplitModel) {
            for (const slot of found.arch.model_slots) {
              if (!slot.strict) continue;
              const picked = (ctx.architectureFiles?.[slot.key] ?? "").trim();
              if (!picked || !slotMatches(slot, picked)) {
                blockers.push({
                  id: "missing_required_slot",
                  slotKey: slot.key,
                  slotLabel: slot.label,
                  expected: slot.download?.filename ?? slot.label,
                  download: slot.download,
                });
              }
            }
          }
        }
      }
    }
  }

  if (!hasAnyInputImage(ctx)) {
    blockers.push({ id: "missing_input_image" });
  }

  const warnings: TurboLoraHighCfgWarning[] = [];
  const turboWarning = detectTurboLoraWarning(ctx);
  if (turboWarning) {
    warnings.push(turboWarning);
  }

  return { blockers, warnings };
}
