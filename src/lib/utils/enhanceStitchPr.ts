/**
 * Frontend orchestrator for generating sequential temporary neutral character
 * shots on a white background and stitching them into a single `Character`
 * Precise Reference image on Enhance Apply.
 */
import { gallery } from "../stores/gallery.svelte.js";
import { generation } from "../stores/generation.svelte.js";
import { locale } from "../stores/locale.svelte.js";
import { novelai } from "../stores/novelai.svelte.js";
import { savedCharacters, type SavedCharacter } from "../stores/savedCharacters.svelte.js";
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
import {
  base64PngToCharacterStitchReference,
  characterReferenceBase64,
} from "./characterThumbnail.js";
import {
  buildNeutralFullBodyShotPrompt,
  buildStitchCacheKey,
  fnv1a64Hex,
  isAllDirectCanonCast,
  resolveCharacterStitchSource,
  type ResolvedCharacterStitchSource,
} from "./enhanceStitchPrLogic.js";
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
  isDirectCanon: boolean;
  canonTag: string | null;
  stitchSource: ResolvedCharacterStitchSource | null;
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

function extractBareBase64(dataUrlOrB64: string): string {
  const trimmed = dataUrlOrB64.trim();
  if (!trimmed.startsWith("data:")) return trimmed;
  const comma = trimmed.indexOf(",");
  return comma === -1 ? trimmed : trimmed.slice(comma + 1).trim();
}

function currentStitchCanvasMode(): "bucket" | "letterbox" {
  return generation.novelAiModel?.preciseReferenceFidelity ? "letterbox" : "bucket";
}

function computeGuideFingerprint(card: SavedCharacter | null, guideEnabled: boolean): string | null {
  if (!card || !guideEnabled) return null;
  const refs = effectiveCharacterPreciseReferences(card);
  if (refs.length === 0) return null;
  return `g:${fnv1a64Hex(refs.map((r) => r.reference || r.thumbnail).join("|"))}`;
}

function computeCacheKeyForSlots(
  slots: readonly StitchPrSlotInput[],
  canvasMode: "bucket" | "letterbox",
): string {
  const byId = new Map(savedCharacters.characters.map((c) => [c.id, c]));
  return buildStitchCacheKey(
    slots.map((slot) => {
      const liveCard = slot.card ? (byId.get(slot.card.id) ?? slot.card) : null;
      const source = liveCard ? resolveCharacterStitchSource(liveCard) : slot.stitchSource;
      return {
        cardId: liveCard?.id ?? null,
        stitchSourceFingerprint: source?.fingerprint ?? null,
        isDirectCanon: slot.isDirectCanon,
        canonTag: slot.canonTag,
        boxPrompt: slot.boxPrompt,
        cardPrompt: liveCard?.prompt ?? null,
        guideEnabled: slot.useGuidePr,
        guideFingerprint: computeGuideFingerprint(liveCard, slot.useGuidePr),
      };
    }),
    canvasMode,
  );
}

function toReplaySlots(slots: readonly StitchPrSlotInput[]) {
  return slots.map((s) => ({
    label: s.label,
    boxPrompt: s.boxPrompt,
    boxNegative: s.boxNegative,
    characterId: s.card?.id ?? null,
    useGuidePr: s.useGuidePr,
    isDirectCanon: s.isDirectCanon,
    canonTag: s.canonTag,
  }));
}

function attachCombinedStitchToGeneration(opts: {
  image: string;
  characterIds: (string | null)[];
  labels: string[];
}): void {
  const kept = generation.novelaiSettings.director_references.filter(
    (r) =>
      !r.stitched_temporary &&
      (r.source_character_id === undefined ||
        novelAiReferenceBaseType(r.description) === NAI_REF_STYLE),
  );
  const stitchedEntry: NovelAiDirectorReference = {
    image: opts.image,
    description: NAI_REF_CHARACTER,
    strength: 1.0,
    fidelity: 1.0,
    enabled: true,
    auto_attached: true,
    stitched_temporary: true,
    stitched_character_ids: opts.characterIds,
    stitched_character_labels: opts.labels,
  };
  const nextRefs = [...kept, stitchedEntry].slice(0, NOVELAI_MAX_DIRECTOR_REFERENCES);
  generation.updateNovelAiSettings({
    director_references: nextRefs,
    vibes: [],
  });
  generation.saveSettings();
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
  slots: readonly StitchPrSlotInput[];
  canvasMode: "bucket" | "letterbox";
  characterIds: (string | null)[];
  labels: string[];
  tabId: string | null;
  isTabStillActive?: () => boolean;
  onAttachImage?: (image: string) => void;
}): Promise<boolean> {
  cancelActiveStitchPr();

  const stitchId = params.request.stitch_id;
  const totalToGenerate = params.request.shots.filter(
    (s) => !s.preexisting_image || !s.preexisting_image.trim(),
  ).length;
  novelai.stitchPrJob = {
    id: stitchId,
    tabId: params.tabId,
    phase: totalToGenerate > 0 ? "generating" : "stitching",
    current: totalToGenerate > 0 ? 1 : params.request.shots.length,
    total: totalToGenerate > 0 ? totalToGenerate : params.request.shots.length,
    currentLabel: totalToGenerate > 0 ? (params.labels[0] ?? "") : "",
    labels: params.labels,
  };
  novelai.lastStitchPrReplay = {
    request: params.request,
    slots: toReplaySlots(params.slots),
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

            // Persist each newly generated individual pre-stitched shot onto its non-canon saved card.
            if (Array.isArray(res.shot_images)) {
              const now = Date.now();
              for (let i = 0; i < params.slots.length; i++) {
                const slot = params.slots[i];
                const shotB64 = res.shot_images[i];
                if (!shotB64 || !slot?.card || slot.isDirectCanon) continue;
                const liveCard = savedCharacters.characters.find((c) => c.id === slot.card!.id);
                if (!liveCard) continue;
                // Keep manual custom stitch references intact unless explicitly replaced/cleared.
                if (liveCard.stitchReference?.source === "manual") continue;
                const imgs = await base64PngToCharacterStitchReference(shotB64);
                if (!imgs) continue;
                savedCharacters.setStitchReference(liveCard.id, {
                  thumbnail: imgs.thumbnail,
                  reference: imgs.reference,
                  source: "generated",
                  updatedAt: now,
                });
              }
            }

            // Store the combined stitch in the position-keyed cache after card stitch references settle.
            const finalCacheKey = computeCacheKeyForSlots(params.slots, params.canvasMode);
            novelai.setCachedStitch({
              key: finalCacheKey,
              image: res.image,
              width: res.width,
              height: res.height,
              characterIds: [...params.characterIds],
              labels: [...params.labels],
              updatedAt: Date.now(),
            });

            if (params.isTabStillActive && !params.isTabStillActive()) {
              return;
            }
            if (!generation.isNovelAi || !generation.supportsNovelAiPreciseReference) {
              return;
            }
            attachCombinedStitchToGeneration({
              image: res.image,
              characterIds: params.characterIds,
              labels: params.labels,
            });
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
 * reuse any cached combined stitch or per-character stitch/frontal references,
 * invoke the backend stitcher when needed, and attach the combined `Character`
 * Precise Reference image upon completion.
 */
export async function runEnhanceStitchPr(params: {
  slots: readonly StitchPrSlotInput[];
  tabId: string | null;
  isTabStillActive?: () => boolean;
  onAttachImage?: (image: string) => void;
  forceFresh?: boolean;
}): Promise<boolean> {
  if (params.slots.length < 2) return false;
  if (isAllDirectCanonCast(params.slots)) return false;
  if (!generation.isNovelAi || !generation.supportsNovelAiPreciseReference) return false;
  const model = generation.novelAiModel;
  if (!model) return false;

  const canvasMode = currentStitchCanvasMode();
  const characterIds = params.slots.map((s) => s.card?.id ?? null);
  const labels = params.slots.map((s) => s.label);
  const cacheKey = computeCacheKeyForSlots(params.slots, canvasMode);

  if (!params.forceFresh) {
    const cached = novelai.getCachedStitch(cacheKey);
    if (cached) {
      if (!params.isTabStillActive || params.isTabStillActive()) {
        attachCombinedStitchToGeneration({
          image: cached.image,
          characterIds,
          labels,
        });
        params.onAttachImage?.(cached.image);
      }
      novelai.lastStitchPrReplay = {
        request: {
          stitch_id: nextStitchId(),
          model: generation.checkpoint,
          steps: Math.max(1, Math.min(28, Math.round(generation.steps))),
          cfg: generation.cfg,
          sampler: generation.novelaiSettings.sampler,
          noise_schedule: generation.novelaiSettings.noise_schedule,
          cfg_rescale: generation.novelaiSettings.cfg_rescale,
          quality_toggle: generation.novelaiSettings.quality_toggle,
          quality_preset: generation.novelaiSettings.quality_preset,
          uc_preset: generation.novelaiSettings.uc_preset,
          legacy_uc: generation.novelaiSettings.legacy_uc,
          shots: [],
        },
        slots: toReplaySlots(params.slots),
        characterIds,
        labels,
        tabId: params.tabId,
      };
      gallery.showToast(
        locale.t("generation.novelai.reference.stitch_reused", {
          names: labels.join(", "),
        }),
        "success",
      );
      return true;
    }
  }

  const useCharacterBox = Boolean(model.v4Prompt);
  const shots: StitchCharacterShot[] = [];

  for (const slot of params.slots) {
    const canReuseSlot = !params.forceFresh && Boolean(slot.stitchSource?.reference);
    if (canReuseSlot && slot.stitchSource) {
      shots.push({
        label: slot.label,
        positive_prompt: "",
        negative_prompt: "",
        character_prompt: null,
        character_negative: null,
        guide_references: [],
        preexisting_image: extractBareBase64(slot.stitchSource.reference),
      });
      continue;
    }

    const built = buildNeutralFullBodyShotPrompt({
      boxPrompt: slot.card?.prompt.trim() || slot.boxPrompt,
      boxNegative: slot.card?.negative || slot.boxNegative,
      savedCard: null,
      useCharacterBox,
    });
    const guideRefs =
      !slot.isDirectCanon && slot.card && slot.useGuidePr
        ? await encodeSlotGuideRefs(slot.card, false)
        : [];
    shots.push({
      label: slot.label,
      positive_prompt: built.positive,
      negative_prompt: built.negative,
      character_prompt: useCharacterBox ? built.characterPrompt : null,
      character_negative: useCharacterBox ? built.characterNegative : null,
      guide_references: guideRefs,
      preexisting_image: null,
    });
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
    slots: params.slots,
    canvasMode,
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

  if (replay.slots && replay.slots.length >= 2) {
    const byId = new Map(savedCharacters.characters.map((c) => [c.id, c]));
    const refreshedSlots: StitchPrSlotInput[] = replay.slots.map((s) => {
      const card = s.characterId ? (byId.get(s.characterId) ?? null) : null;
      return {
        label: s.label,
        boxPrompt: s.boxPrompt,
        boxNegative: s.boxNegative,
        card,
        useGuidePr: s.useGuidePr,
        isDirectCanon: s.isDirectCanon,
        canonTag: s.canonTag,
        stitchSource: card ? resolveCharacterStitchSource(card) : null,
      };
    });
    return await runEnhanceStitchPr({
      slots: refreshedSlots,
      tabId: opts?.tabId ?? replay.tabId,
      isTabStillActive: opts?.isTabStillActive,
      forceFresh: true,
    });
  }

  const freshRequest: StitchCharacterPrRequest = {
    ...replay.request,
    stitch_id: nextStitchId(),
  };
  return await startStitchRequest({
    request: freshRequest,
    slots: [],
    canvasMode: currentStitchCanvasMode(),
    characterIds: replay.characterIds,
    labels: replay.labels,
    tabId: opts?.tabId ?? replay.tabId,
    isTabStillActive: opts?.isTabStillActive,
  });
}
