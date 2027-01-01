/**
 * Frontend orchestrator for generating sequential temporary neutral character
 * shots on a white background and stitching them into a single `Character`
 * Precise Reference image on Enhance Apply.
 */
import { gallery } from "../stores/gallery.svelte.js";
import { generation } from "../stores/generation.svelte.js";
import { locale } from "../stores/locale.svelte.js";
import { novelai } from "../stores/novelai.svelte.js";
import type { SavedCharacter } from "../stores/savedCharacters.svelte.js";
import type {
  NovelAiDirectorReference,
  StitchCharacterPrRequest,
  StitchCharacterShot,
  StitchPrStatusEvent,
} from "../types/index.js";
import {
  novelaiCancelStitchPr,
  novelaiStitchCharacterPrs,
  novelaiTakeStitchPrResult,
} from "./api.js";
import {
  effectiveCharacterPreciseReferences,
  normalizeCharacterReferenceDescription,
  clampCharacterReferenceFidelity,
  clampCharacterReferenceStrength,
} from "./characterPreciseRefLogic.js";
import { characterReferenceBase64 } from "./characterThumbnail.js";
import { buildNeutralFullBodyShotPrompt } from "./enhanceStitchPrLogic.js";
import { ipcListen } from "./ipc.js";
import {
  NAI_REF_CHARACTER,
  NAI_REF_STYLE,
  NOVELAI_MAX_DIRECTOR_REFERENCES,
  novelAiReferenceBaseType,
} from "./novelaiModels.js";

export interface StitchPrSlotInput {
  label: string;
  boxPrompt: string;
  boxNegative: string;
  card: SavedCharacter | null;
  useGuidePr: boolean;
}

let activeUnlisten: (() => void) | null = null;

function stopListening(): void {
  if (activeUnlisten) {
    activeUnlisten();
    activeUnlisten = null;
  }
}

function nextStitchId(): string {
  return `stitch-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

async function encodeSlotGuideRefs(
  card: SavedCharacter,
  hasSceneOutfit: boolean,
): Promise<NovelAiDirectorReference[]> {
  const model = generation.novelAiModel;
  const supportsOutfits = model?.outfitReferences ?? false;
  const strengthMax = model?.preciseReferenceStrengthMax ?? 1;
  const refs = effectiveCharacterPreciseReferences(card);
  const out: NovelAiDirectorReference[] = [];
  for (const ref of refs) {
    const image = await characterReferenceBase64({
      thumbnail: ref.thumbnail,
      reference: ref.reference,
    });
    if (!image) continue;
    const baseDesc = hasSceneOutfit ? NAI_REF_CHARACTER : ref.description;
    out.push({
      image,
      description: normalizeCharacterReferenceDescription(baseDesc, {
        supportsOutfits,
        supportsSameOutfit: supportsOutfits,
      }),
      strength: clampCharacterReferenceStrength(ref.strength, strengthMax),
      fidelity: clampCharacterReferenceFidelity(ref.fidelity),
      enabled: true,
    });
  }
  return out;
}

/** Cancel any active Stitch PR generation job cleanly. */
export function cancelActiveStitchPr(): void {
  const active = novelai.stitchPrJob;
  stopListening();
  novelai.stitchPrJob = null;
  if (active) {
    void novelaiCancelStitchPr(active.id).catch(() => {});
  }
}

async function startStitchRequest(params: {
  request: StitchCharacterPrRequest;
  characterIds: (string | null)[];
  labels: string[];
  tabId: string | null;
  isTabStillActive?: () => boolean;
  onAttachImage?: (image: string) => void;
}): Promise<boolean> {
  cancelActiveStitchPr();

  const stitchId = params.request.stitch_id;
  const total = params.request.shots.length;
  novelai.stitchPrJob = {
    id: stitchId,
    tabId: params.tabId,
    phase: "generating",
    current: 1,
    total,
    currentLabel: params.labels[0] ?? "",
    labels: params.labels,
  };
  novelai.lastStitchPrReplay = {
    request: params.request,
    characterIds: params.characterIds,
    labels: params.labels,
    tabId: params.tabId,
  };

  let settled = false;
  const cleanup = () => {
    if (settled) return;
    settled = true;
    stopListening();
    if (novelai.stitchPrJob?.id === stitchId) {
      novelai.stitchPrJob = null;
    }
  };

  try {
    activeUnlisten = await ipcListen("novelai:stitch_pr_status", (event) => {
      const payload = event.payload as StitchPrStatusEvent | undefined;
      if (!payload || payload.stitch_id !== stitchId) return;
      if (novelai.stitchPrJob?.id !== stitchId) return;

      if (payload.phase === "generating") {
        novelai.stitchPrJob = {
          ...novelai.stitchPrJob,
          phase: "generating",
          current: payload.current,
          total: payload.total,
          currentLabel: payload.label,
        };
        return;
      }

      if (payload.phase === "stitching") {
        novelai.stitchPrJob = {
          ...novelai.stitchPrJob,
          phase: "stitching",
          current: payload.total,
          total: payload.total,
          currentLabel: "",
        };
        return;
      }

      if (payload.phase === "cancelled") {
        cleanup();
        return;
      }

      if (payload.phase === "error") {
        const msg = payload.error || locale.t("common.unknown_error");
        cleanup();
        gallery.showToast(
          locale.t("generation.novelai.reference.stitch_failed", { error: msg }),
          "error",
        );
        return;
      }

      if (payload.phase === "done") {
        void (async () => {
          try {
            const res = await novelaiTakeStitchPrResult(stitchId);
            if (novelai.stitchPrJob?.id !== stitchId) return;
            cleanup();
            if (params.isTabStillActive && !params.isTabStillActive()) {
              return;
            }
            if (!generation.isNovelAi || !generation.supportsNovelAiPreciseReference) {
              return;
            }
            const kept = generation.novelaiSettings.director_references.filter(
              (r) =>
                !r.stitched_temporary &&
                (r.source_character_id === undefined ||
                  novelAiReferenceBaseType(r.description) === NAI_REF_STYLE),
            );
            const stitchedEntry: NovelAiDirectorReference = {
              image: res.image,
              description: NAI_REF_CHARACTER,
              strength: 1.0,
              fidelity: 1.0,
              enabled: true,
              auto_attached: true,
              stitched_temporary: true,
              stitched_character_ids: params.characterIds,
              stitched_character_labels: params.labels,
            };
            const nextRefs = [...kept, stitchedEntry].slice(0, NOVELAI_MAX_DIRECTOR_REFERENCES);
            generation.updateNovelAiSettings({
              director_references: nextRefs,
              vibes: [],
            });
            generation.saveSettings();
            params.onAttachImage?.(res.image);
            gallery.showToast(
              locale.t("generation.novelai.reference.stitch_ready", {
                names: params.labels.join(", "),
              }),
              "success",
            );
          } catch (err) {
            cleanup();
            gallery.showToast(
              locale.t("generation.novelai.reference.stitch_failed", {
                error: err instanceof Error ? err.message : String(err),
              }),
              "error",
            );
          }
        })();
      }
    });

    await novelaiStitchCharacterPrs(params.request);
    return true;
  } catch (err) {
    cleanup();
    gallery.showToast(
      locale.t("generation.novelai.reference.stitch_failed", {
        error: err instanceof Error ? err.message : String(err),
      }),
      "error",
    );
    return false;
  }
}

/**
 * Build neutral full-body shot requests for `slots` (ordered left-to-right),
 * invoke the backend stitcher, and attach the combined temporary `Character`
 * Precise Reference image upon completion.
 */
export async function runEnhanceStitchPr(params: {
  slots: readonly StitchPrSlotInput[];
  tabId: string | null;
  isTabStillActive?: () => boolean;
  onAttachImage?: (image: string) => void;
}): Promise<boolean> {
  if (params.slots.length < 2) return false;
  if (!generation.isNovelAi || !generation.supportsNovelAiPreciseReference) return false;
  const model = generation.novelAiModel;
  if (!model) return false;

  const useCharacterBox = Boolean(model.v4Prompt);
  const shots: StitchCharacterShot[] = [];
  const characterIds: (string | null)[] = [];
  const labels: string[] = [];

  for (const slot of params.slots) {
    const built = buildNeutralFullBodyShotPrompt({
      boxPrompt: slot.boxPrompt,
      boxNegative: slot.boxNegative,
      savedCard: slot.card
        ? { prompt: slot.card.prompt, negative: slot.card.negative }
        : null,
      useCharacterBox,
    });
    const guideRefs =
      slot.card && slot.useGuidePr
        ? await encodeSlotGuideRefs(slot.card, built.hasSceneOutfit)
        : [];
    shots.push({
      label: slot.label,
      positive_prompt: built.positive,
      negative_prompt: built.negative,
      character_prompt: useCharacterBox ? built.characterPrompt : null,
      character_negative: useCharacterBox ? built.characterNegative : null,
      guide_references: guideRefs,
    });
    characterIds.push(slot.card?.id ?? null);
    labels.push(slot.label);
  }

  const stitchId = nextStitchId();
  const nai = generation.novelaiSettings;
  const request: StitchCharacterPrRequest = {
    stitch_id: stitchId,
    model: generation.checkpoint,
    steps: Math.max(1, Math.min(28, Math.round(generation.steps))),
    cfg: generation.cfg,
    sampler: nai.sampler,
    noise_schedule: nai.noise_schedule,
    cfg_rescale: nai.cfg_rescale,
    quality_toggle: nai.quality_toggle,
    quality_preset: nai.quality_preset,
    uc_preset: nai.uc_preset,
    legacy_uc: nai.legacy_uc,
    shots,
  };

  return await startStitchRequest({
    request,
    characterIds,
    labels,
    tabId: params.tabId,
    isTabStillActive: params.isTabStillActive,
    onAttachImage: params.onAttachImage,
  });
}

/** Regenerate fresh neutral shots and stitch a brand-new temporary PR from the last Stitch PR run. */
export async function restitchLastPr(opts?: {
  tabId?: string | null;
  isTabStillActive?: () => boolean;
}): Promise<boolean> {
  const replay = novelai.lastStitchPrReplay;
  if (!replay || novelai.stitchPrJob !== null) return false;
  if (!generation.isNovelAi || !generation.supportsNovelAiPreciseReference) return false;
  const freshRequest: StitchCharacterPrRequest = {
    ...replay.request,
    stitch_id: nextStitchId(),
  };
  return await startStitchRequest({
    request: freshRequest,
    characterIds: replay.characterIds,
    labels: replay.labels,
    tabId: opts?.tabId ?? replay.tabId,
    isTabStillActive: opts?.isTabStillActive,
  });
}
