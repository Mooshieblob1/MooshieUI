/**
 * Type-First ControlNet Intent Resolver.
 *
 * Maps high-level guidance intents (Pose, Depth, Edges, Line Art, Soft Edge,
 * Tile / Detail, Inpaint) to the default preprocessor node and best matching
 * installed ControlNet / ModelPatch weight for the active model family.
 */

export type ControlNetIntent =
  | "pose"
  | "depth"
  | "canny"
  | "lineart"
  | "softedge"
  | "tile"
  | "inpaint";

export interface ControlNetIntentDefinition {
  id: ControlNetIntent;
  labelKey: string;
  preprocessor: string;
  presetId: string | null;
}

export const CONTROLNET_INTENTS: readonly ControlNetIntentDefinition[] = [
  { id: "pose", labelKey: "generation.controlnet.intent_pose", preprocessor: "OpenposePreprocessor", presetId: "openpose" },
  { id: "depth", labelKey: "generation.controlnet.intent_depth", preprocessor: "DepthAnythingV2Preprocessor", presetId: "depth" },
  { id: "canny", labelKey: "generation.controlnet.intent_canny", preprocessor: "CannyEdgePreprocessor", presetId: "canny" },
  { id: "lineart", labelKey: "generation.controlnet.intent_lineart", preprocessor: "LineArtPreprocessor", presetId: "lineart" },
  { id: "softedge", labelKey: "generation.controlnet.intent_softedge", preprocessor: "HEDPreprocessor", presetId: "softedge" },
  { id: "tile", labelKey: "generation.controlnet.intent_tile", preprocessor: "none", presetId: null },
  { id: "inpaint", labelKey: "generation.controlnet.intent_inpaint", preprocessor: "none", presetId: "inpainting" },
] as const;

export const CONTROLNET_PREPROCESSOR_OPTIONS: readonly string[] = [
  "OpenposePreprocessor",
  "DWPreprocessor",
  "DepthAnythingV2Preprocessor",
  "DepthAnythingPreprocessor",
  "Zoe-DepthMapPreprocessor",
  "CannyEdgePreprocessor",
  "LineArtPreprocessor",
  "AnimeLineArtPreprocessor",
  "HEDPreprocessor",
  "ScribblePreprocessor",
  "FakeScribblePreprocessor",
] as const;

export interface ControlNetIntentResolution {
  intent: ControlNetIntent;
  preprocessor: string;
  matchedModel: string | null;
  isModelPatch: boolean;
  suggestedModelHint: string;
}

const INTENT_KEYWORDS: Record<ControlNetIntent, readonly string[]> = {
  pose: ["openpose", "dwpose", "pose"],
  depth: ["depth", "zoe", "midas"],
  canny: ["canny", "edge"],
  lineart: ["lineart", "line_art", "line-art", "anime_line", "sketch"],
  softedge: ["softedge", "soft_edge", "soft-edge", "hed", "pidi"],
  tile: ["tile", "detail", "upscale"],
  inpaint: ["inpaint"],
};

function isFlux2Family(family: string): boolean {
  return family.startsWith("flux2");
}

function isFlux1Family(family: string): boolean {
  return (
    family === "flux" ||
    family.startsWith("flux1")
  );
}

function isQwenFamily(family: string): boolean {
  return family.startsWith("qwen");
}

function isSdxlFamily(family: string): boolean {
  return (
    family === "sdxl" ||
    family === "illustrious" ||
    family === "pony" ||
    family === "mugen"
  );
}

function isSd3Family(family: string): boolean {
  return family === "sd3" || family === "sd3turbo";
}

function isAnimaFamily(family: string): boolean {
  return family === "anima";
}

function hasAny(lower: string, markers: readonly string[]): boolean {
  return markers.some((m) => lower.includes(m));
}

function isFlux2Name(lower: string): boolean {
  return (
    lower.includes("flux2") ||
    lower.includes("flux.2") ||
    lower.includes("flux-2") ||
    lower.includes("flux_2") ||
    lower.includes("klein")
  );
}

function isFlux3Name(lower: string): boolean {
  return (
    lower.includes("flux3") ||
    lower.includes("flux.3") ||
    lower.includes("flux-3") ||
    lower.includes("flux_3")
  );
}

function isFlux1Name(lower: string): boolean {
  return lower.includes("flux") && !isFlux2Name(lower) && !isFlux3Name(lower);
}

function isSd15Name(lower: string): boolean {
  return (
    lower.includes("sd15") ||
    lower.includes("sd1.5") ||
    lower.includes("sd_15") ||
    lower.includes("sd-15") ||
    lower.includes("v11") ||
    lower.includes("v1-1") ||
    lower.includes("sd1_")
  );
}

function isSdxlName(lower: string): boolean {
  return (
    lower.includes("sdxl") ||
    lower.includes("_xl") ||
    lower.includes("-xl") ||
    lower.includes("xl_") ||
    lower.includes("xl-") ||
    lower.includes("noob") ||
    lower.includes("illustrious") ||
    lower.includes("pony") ||
    lower.includes("xinsir") ||
    lower.includes("promax")
  );
}

function isUnionName(lower: string): boolean {
  return (
    lower.includes("union") ||
    lower.includes("promax") ||
    lower.includes("xinsir") ||
    lower.includes("anytest") ||
    lower.includes("any-test")
  );
}

function pickBestCandidate(
  candidates: readonly string[],
  scoreFn: (filename: string, lower: string) => number,
): string | null {
  let best: string | null = null;
  let bestScore = 0;
  for (const candidate of candidates) {
    const lower = candidate.toLowerCase();
    const score = scoreFn(candidate, lower);
    if (score > bestScore) {
      bestScore = score;
      best = candidate;
    }
  }
  return best;
}

function defaultSuggestedHint(intent: ControlNetIntent, family: string): string {
  if (isAnimaFamily(family)) {
    if (intent === "depth") return "anima-lllite-depth-1.safetensors";
    if (intent === "inpaint") return "anima-lllite-inpainting-v1.safetensors";
    return "anima-lllite-any-test-like-1-step2000.safetensors";
  }
  if (isFlux2Family(family)) {
    return "FLUX.2-dev-Fun-Controlnet-Union.safetensors";
  }
  if (isQwenFamily(family)) {
    return "Qwen-Image-ControlNet-Union.safetensors";
  }
  if (isFlux1Family(family)) {
    if (intent === "canny") return "flux-canny-controlnet-v3.safetensors";
    if (intent === "depth") return "flux-depth-controlnet-v3.safetensors";
    return "FLUX.1-dev-Controlnet-Union-Pro.safetensors";
  }
  if (isSd3Family(family)) {
    if (intent === "canny") return "sd3.5_large_controlnet_canny.safetensors";
    if (intent === "depth") return "sd3.5_large_controlnet_depth.safetensors";
    if (intent === "tile") return "sd3.5_large_controlnet_blur.safetensors";
    return "sd3.5_large_controlnet_canny.safetensors";
  }
  if (family === "illustrious") {
    switch (intent) {
      case "pose":
        return "noob_openpose.safetensors";
      case "depth":
        return "noob_sdxl_controlnet_depth.fp16.safetensors";
      case "canny":
        return "noob_sdxl_controlnet_canny.fp16.safetensors";
      case "lineart":
        return "noob_sdxl_controlnet_lineart_anime.fp16.safetensors";
      case "softedge":
        return "noob_sdxl_controlnet_softedge_hed.fp16.safetensors";
      default:
        return "controlnet-union-sdxl-1.0-promax.safetensors";
    }
  }
  if (isSdxlFamily(family)) {
    switch (intent) {
      case "pose":
        return "thibaud_xl_openpose.safetensors";
      case "depth":
        return "diffusers_xl_depth_full.safetensors";
      case "canny":
        return "diffusers_xl_canny_full.safetensors";
      default:
        return "controlnet-union-sdxl-1.0-promax.safetensors";
    }
  }
  if (family === "sd15") {
    switch (intent) {
      case "pose":
        return "control_v11p_sd15_openpose_fp16.safetensors";
      case "depth":
        return "control_v11f1p_sd15_depth_fp16.safetensors";
      case "canny":
        return "control_v11p_sd15_canny_fp16.safetensors";
      case "lineart":
        return "control_v11p_sd15_lineart_fp16.safetensors";
      case "softedge":
        return "control_v11p_sd15_softedge_fp16.safetensors";
      case "tile":
        return "control_v11f1e_sd15_tile_fp16.safetensors";
      case "inpaint":
        return "control_v11p_sd15_inpaint_fp16.safetensors";
    }
  }
  return "controlnet-union-sdxl-1.0-promax.safetensors";
}

export function resolveControlNetIntent(
  intent: ControlNetIntent,
  modelFamily: string,
  installedControlNets: readonly string[],
  installedModelPatches: readonly string[],
): ControlNetIntentResolution {
  const def = CONTROLNET_INTENTS.find((item) => item.id === intent) ?? CONTROLNET_INTENTS[0];
  const family = (modelFamily || "").toLowerCase();
  const intentKeywords = INTENT_KEYWORDS[intent];
  const suggestedModelHint = defaultSuggestedHint(intent, family);

  if (isAnimaFamily(family)) {
    const matchedModel = pickBestCandidate(installedModelPatches, (_name, lower) => {
      if (!lower.includes("anima") && !lower.includes("lllite")) return 0;
      const matchesIntent = hasAny(lower, intentKeywords);
      const isAnyTest = lower.includes("anytest") || lower.includes("any-test");
      if (intent === "inpaint") {
        return matchesIntent ? 200 : 0;
      }
      if (matchesIntent) return 200;
      if (isAnyTest) {
        let score = 120;
        if (lower.includes("step2000")) score += 10;
        else if (lower.includes("step1000")) score += 5;
        return score;
      }
      return 0;
    });

    return {
      intent,
      preprocessor: def.preprocessor,
      matchedModel,
      isModelPatch: true,
      suggestedModelHint,
    };
  }

  let matchedModel: string | null = null;

  if (isFlux2Family(family)) {
    matchedModel = pickBestCandidate(installedControlNets, (_name, lower) => {
      if (!isFlux2Name(lower)) return 0;
      let score = 50;
      if (hasAny(lower, intentKeywords)) score += 100;
      if (lower.includes("fun-controlnet") || lower.includes("fun_controlnet") || isUnionName(lower)) {
        score += 40;
      }
      return score;
    });
  } else if (isQwenFamily(family)) {
    matchedModel = pickBestCandidate(installedControlNets, (_name, lower) => {
      if (!lower.includes("qwen")) return 0;
      let score = 50;
      if (hasAny(lower, intentKeywords)) score += 100;
      if (lower.includes("instantx") || isUnionName(lower)) score += 40;
      return score;
    });
  } else if (isFlux1Family(family)) {
    matchedModel = pickBestCandidate(installedControlNets, (_name, lower) => {
      if (!isFlux1Name(lower)) return 0;
      const matchesIntent = hasAny(lower, intentKeywords);
      const union = isUnionName(lower);
      if (!matchesIntent && !union) return 0;
      let score = 60;
      if (matchesIntent) score += 100;
      if (union) score += 40;
      if (lower.includes("pro")) score += 5;
      return score;
    });
  } else if (isSd3Family(family)) {
    matchedModel = pickBestCandidate(installedControlNets, (_name, lower) => {
      if (!lower.includes("sd3")) return 0;
      const matchesIntent = hasAny(lower, intentKeywords);
      const union = isUnionName(lower);
      if (!matchesIntent && !union) return 0;
      return (matchesIntent ? 150 : 90) + (lower.includes("3.5") ? 10 : 0);
    });
  } else if (isSdxlFamily(family)) {
    matchedModel = pickBestCandidate(installedControlNets, (_name, lower) => {
      if (
        isSd15Name(lower) ||
        isFlux1Name(lower) ||
        isFlux2Name(lower) ||
        lower.includes("qwen") ||
        lower.includes("sd3") ||
        lower.includes("anima")
      ) {
        return 0;
      }
      if (!isSdxlName(lower) && !isUnionName(lower)) return 0;
      const matchesIntent = hasAny(lower, intentKeywords);
      const union = isUnionName(lower);
      if (!matchesIntent && !union) return 0;
      let score = 50;
      if (matchesIntent) score += 100;
      if (union) score += 35;
      if (family === "illustrious" && (lower.includes("noob") || lower.includes("illustrious"))) {
        score += 25;
      } else if (family === "pony" && lower.includes("pony")) {
        score += 25;
      } else if (lower.includes("sdxl") || lower.includes("_xl") || lower.includes("-xl")) {
        score += 10;
      }
      return score;
    });
  } else if (family === "sd15") {
    matchedModel = pickBestCandidate(installedControlNets, (_name, lower) => {
      if (
        isSdxlName(lower) ||
        isFlux1Name(lower) ||
        isFlux2Name(lower) ||
        lower.includes("qwen") ||
        lower.includes("sd3") ||
        lower.includes("anima")
      ) {
        return 0;
      }
      if (!hasAny(lower, intentKeywords)) return 0;
      let score = 100;
      if (isSd15Name(lower)) score += 50;
      if (lower.includes("fp16")) score += 5;
      return score;
    });
  } else {
    matchedModel = pickBestCandidate(installedControlNets, (_name, lower) => {
      if (hasAny(lower, intentKeywords)) return 100;
      if (isUnionName(lower)) return 60;
      return 0;
    });
  }

  return {
    intent,
    preprocessor: def.preprocessor,
    matchedModel,
    isModelPatch: false,
    suggestedModelHint,
  };
}
