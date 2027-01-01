/**
 * The Anlas estimate for the current generation settings.
 *
 * This is the number the Generate button's badge shows, lifted out of the
 * component so the Style Creator can price a round without duplicating the
 * Opus and V5 rules. `nSamples` defaults to the batch size, so a caller that
 * submits one image at a time passes 1.
 *
 * `forceTxt2ImgStrength` defaults to false so the Generate button's caller is
 * unaffected. Pass true for a caller (Style Creator) whose request forces
 * `mode: "txt2img"` regardless of the app's current mode, so the estimate
 * does not under-price the request while the app itself sits in img2img.
 *
 * Returns null outside NovelAI mode, where Anlas do not apply.
 */
import { generation } from "../stores/generation.svelte.js";
import { novelai } from "../stores/novelai.svelte.js";
import { savedCharacters } from "../stores/savedCharacters.svelte.js";
import { summarizeMultiCharPrPlan } from "./characterPreciseRefLogic.js";
import { OPUS_FREE_STEPS, estimateNovelAiCost } from "./novelaiCost.js";
import { resolveEnhanceDenoise, resolveEnhanceScaleOptions } from "./novelaiEnhance.js";
import {
  NOVELAI_MEDIUM_EFFORT,
  fitNovelAiInfillDimensions,
  maxNovelAiResolutionForAspect,
  naiV5Variant,
  novelAiActiveDirectorReferenceCount,
  novelAiEffortForcedByPreciseReference,
  novelAiUsesMediumEffort,
} from "./novelaiModels.js";

function estimateQueuedEnhanceCost(
  baseWidth: number,
  baseHeight: number,
  nSamples: number,
  opusExhausted: boolean,
): number {
  const nai = generation.novelaiSettings;
  const model = generation.novelAiModel;
  const activeRefs = novelAiActiveDirectorReferenceCount(model, nai.director_references, false);
  const forcedHigh = novelAiEffortForcedByPreciseReference(model, nai.director_references, false);
  const mediumEffort = novelAiUsesMediumEffort(model, nai.effort, forcedHigh);
  const steps = mediumEffort ? NOVELAI_MEDIUM_EFFORT.steps : generation.steps;
  const { targetSize } = resolveEnhanceScaleOptions(baseWidth, baseHeight, nai.enhance.scale);
  if (!(targetSize.width > 0 && targetSize.height > 0)) return 0;
  const denoise = resolveEnhanceDenoise(nai.enhance);
  const perImage = estimateNovelAiCost({
    width: targetSize.width,
    height: targetSize.height,
    steps,
    mediumEffort,
    nSamples: 1,
    strength: denoise.strength,
    isOpus: novelai.isOpus,
    opusExhausted,
    vibeEncodes: 0,
    preciseReferences: activeRefs,
  });
  return perImage * Math.max(1, Math.floor(nSamples));
}

export function estimateCurrentNovelAiCost(
  nSamples: number = generation.batchSize,
  forceTxt2ImgStrength = false,
  overrideDims?: { width: number; height: number },
  includeQueuedEnhance = true,
): number | null {
  if (!generation.isNovelAi) return null;
  const nai = generation.novelaiSettings;
  const model = generation.novelAiModel;
  const effectiveModel = forceTxt2ImgStrength ? model : generation.effectiveNovelAiModel;
  const isInfill = !forceTxt2ImgStrength && generation.isNovelAiInfill;
  const resolvedCheckpoint = isInfill ? (model?.inpaintingId ?? generation.checkpoint) : generation.checkpoint;
  const opusExhausted = naiV5Variant(resolvedCheckpoint) !== null && novelai.opusAllowanceEmpty;
  const transparency = nai.transparent_background && generation.supportsNovelAiTransparency;
  const pendingVibeEncodes = effectiveModel?.vibeTransfer
    ? nai.vibes.filter((v) => !v.encoding).length
    : 0;

  const strategy = nai.multi_char_pr.strategy ?? "sheet";
  const usesPasses = strategy === "passes" || strategy === "hybrid";
  const usesSheet = strategy === "sheet" || strategy === "hybrid";
  const modeAllowed = usesPasses
    ? generation.mode === "txt2img" && nSamples === 1 && !transparency
    : (generation.mode === "txt2img" || generation.mode === "img2img") && !isInfill;

  if (
    novelai.experimentalMultiCharPr &&
    nai.multi_char_pr.enabled &&
    !forceTxt2ImgStrength &&
    modeAllowed
  ) {
    const plan = summarizeMultiCharPrPlan(
      model,
      nai.director_references,
      nai.characters,
      savedCharacters.characters,
      isInfill,
      true,
      strategy,
    );
    if (plan.active) {
      const baseRefsList = nai.director_references.filter((_, i) => plan.resolvedTargets[i] === null);
      const forcedHigh =
        usesSheet || novelAiEffortForcedByPreciseReference(model, baseRefsList, isInfill);
      const mediumEffort = novelAiUsesMediumEffort(model, nai.effort, forcedHigh);
      const baseSteps = mediumEffort ? NOVELAI_MEDIUM_EFFORT.steps : generation.steps;
      let total = estimateNovelAiCost({
        width: generation.width,
        height: generation.height,
        steps: baseSteps,
        mediumEffort,
        nSamples: usesPasses ? 1 : nSamples,
        strength: generation.mode === "txt2img" ? 1 : nai.strength,
        isOpus: novelai.isOpus,
        opusExhausted,
        vibeEncodes: pendingVibeEncodes,
        preciseReferences: plan.baseRefCount + (usesSheet ? 1 : 0),
      });
      if (usesPasses) {
        const cropSteps =
          nai.multi_char_pr.anlas_policy === "allow_paid"
            ? Math.max(1, generation.steps)
            : Math.min(Math.max(1, generation.steps), OPUS_FREE_STEPS);
        const cropStrength = Math.min(1, Math.max(0.05, nai.multi_char_pr.strength));
        for (const group of plan.groups) {
          total += estimateNovelAiCost({
            width: 1024,
            height: 1024,
            steps: cropSteps,
            mediumEffort: false,
            nSamples: 1,
            strength: cropStrength,
            isOpus: novelai.isOpus,
            opusExhausted,
            vibeEncodes: 0,
            preciseReferences: group.refCount,
          });
        }
      }
      if (!forceTxt2ImgStrength && includeQueuedEnhance && generation.isNovelAiEnhanceRefiner) {
        total += estimateQueuedEnhanceCost(
          generation.width,
          generation.height,
          usesPasses ? 1 : nSamples,
          opusExhausted,
        );
      }
      return total;
    }
  }

  const activeRefs = novelAiActiveDirectorReferenceCount(
    model,
    nai.director_references,
    isInfill,
  );
  const forcedHigh = novelAiEffortForcedByPreciseReference(
    model,
    nai.director_references,
    isInfill,
  );
  const mediumEffort = novelAiUsesMediumEffort(model, nai.effort, forcedHigh);
  const steps = mediumEffort ? NOVELAI_MEDIUM_EFFORT.steps : generation.steps;
  const isFocusedInpaint = generation.mode === "inpainting" && nai.focused_inpainting && !forceTxt2ImgStrength;
  let estWidth = generation.width;
  let estHeight = generation.height;
  if (!forceTxt2ImgStrength && overrideDims) {
    estWidth = overrideDims.width;
    estHeight = overrideDims.height;
  } else if (isFocusedInpaint) {
    estWidth = 1024;
    estHeight = 1024;
  } else if (!forceTxt2ImgStrength && generation.mode === "outpainting") {
    const outW = generation.width + generation.outpaintLeft + generation.outpaintRight;
    const outH = generation.height + generation.outpaintTop + generation.outpaintBottom;
    const fitted = nai.outpaint_max_resolution
      ? maxNovelAiResolutionForAspect(outW, outH)
      : fitNovelAiInfillDimensions(outW, outH);
    estWidth = fitted.width;
    estHeight = fitted.height;
  } else if (!forceTxt2ImgStrength && generation.mode === "inpainting") {
    const fitted = fitNovelAiInfillDimensions(generation.width, generation.height);
    estWidth = fitted.width;
    estHeight = fitted.height;
  }
  const estStrength = forceTxt2ImgStrength || generation.mode === "txt2img"
    ? 1
    : isInfill
      ? nai.inpaint_strength
      : nai.strength;
  const baseCost = estimateNovelAiCost({
    width: estWidth,
    height: estHeight,
    steps,
    mediumEffort,
    nSamples,
    strength: estStrength,
    isOpus: novelai.isOpus,
    // V5 has no Opus unlimited: with the allowance drained it bills in full.
    opusExhausted,
    vibeEncodes: pendingVibeEncodes,
    preciseReferences: activeRefs,
  });
  if (!forceTxt2ImgStrength && includeQueuedEnhance && generation.isNovelAiEnhanceRefiner) {
    return baseCost + estimateQueuedEnhanceCost(estWidth, estHeight, nSamples, opusExhausted);
  }
  return baseCost;
}
