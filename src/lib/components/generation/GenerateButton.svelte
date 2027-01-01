<script lang="ts">
  import { onDestroy } from "svelte";
  import { generation } from "../../stores/generation.svelte.js";
  import { progress } from "../../stores/progress.svelte.js";
  import { canvas } from "../../stores/canvas.svelte.js";
  import { compare } from "../../stores/compare.svelte.js";
  import {
    generate,
    interruptGeneration,
    deleteQueueItem,
    installPipPackage,
    downloadModel,
    checkPythonImport,
    reconnectGpuWorker,
    startComfyui,
    getCachedConfig,
    getConfig,
  } from "../../utils/api.js";
  import { models } from "../../stores/models.svelte.js";
  import { architectures } from "../../stores/architectures.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { shortcuts } from "../../stores/shortcuts.svelte.js";
  import ActivePreciseRefsStrip from "./ActivePreciseRefsStrip.svelte";
  import NovelAiUsage from "./NovelAiUsage.svelte";
  import ComfyCreditsUsage from "./ComfyCreditsUsage.svelte";
  import { novelai } from "../../stores/novelai.svelte.js";
  import { comfyCredits } from "../../stores/comfyCredits.svelte.js";
  import { estimateComfyH3CostUsd } from "../../utils/comfyVideo.js";
  import { estimateComfyImageUsd } from "../../utils/comfyImageModels.js";
  import { formatUsd } from "../../utils/openrouterUi.js";
  import { connection } from "../../stores/connection.svelte.js";
  import { savedCharacters } from "../../stores/savedCharacters.svelte.js";
  import { summarizeMultiCharPrPlan } from "../../utils/characterPreciseRefLogic.js";
  import { estimateCurrentNovelAiCost } from "../../utils/novelaiCurrentCost.js";
  import { promptPresets } from "../../stores/promptPresets.svelte.js";
  import { isBrowserMode } from "../../utils/ipc.js";
  import type { GenerationParams } from "../../types/index.js";
  import { hasOutpaintPadding } from "../../utils/outpaintCanvas.js";
  import { runRegionalInpaintChain } from "../../utils/regionalInpaintChain.js";
  import {
    suppressRegionalChainGallerySave,
    clearAllRegionalChainGallerySuppress,
  } from "../../utils/regionalChainGallery.js";
  import { checkStyleTransferNodesReady } from "../../utils/styleTransferNodes.js";
  import { ensureUpscalerInstalled } from "../../utils/upscalerInstall.js";
  import {
    downloadSizeGb,
    missingMoodyMossFiles,
    moodyMossRequiredFiles,
  } from "../../utils/moodyMoss.js";
  import { classifyGenerationError } from "../../utils/generationErrors.js";
  import { parseSegmentDetailPrompt, yoloTargetFilename } from "../../utils/promptSegmentDetail.js";
  import { requestGeneration, trackGeneration, submitGeneration } from "../../utils/generationSubmit.js";
  import { buildParamsWithActiveRecipes } from "../../utils/recipeGenerateApply.js";
  import { enhanceRecipes } from "../../stores/enhanceRecipes.svelte.js";
  import { beginPausedEdit, uploadPausedEditImage } from "../../utils/pausedEdit.js";
  import { queue } from "../../stores/queue.svelte.js";
  import QueuePanel from "../ui/QueuePanel.svelte";
  import { portal } from "../../utils/portal.js";
  import {
    evaluateGenerateBlockers,
    type GenerateBlocker,
  } from "../../utils/generateBlockers.js";

  interface Props {
    canvasEditorRef?: { getRasterComposite: () => HTMLCanvasElement | null; getMaskCanvas: () => HTMLCanvasElement | null };
    /** Phone dock: tighter gaps so Generate keeps its width beside the panel buttons. */
    compact?: boolean;
    onOpenPreciseReferences?: () => void;
  }

  let { canvasEditorRef, compact = false, onOpenPreciseReferences }: Props = $props();
  let errorMsg = $state<string | null>(null);
  let isSubmitting = $state(false);
  let orderedRunPromptIds = $state<string[]>([]);
  let orderedRunCancelRequested = $state(false);
  let regionalChainCancelRequested = $state(false);
  let submitRunToken = 0;
  let orderedRunToken = 0;
  let regionalChainToken = 0;
  const orderedWildcardRun = $derived(promptPresets.orderedWildcardRun);
  const orderedWildcardRunCount = $derived(compare.active && compare.cellCount > 1 ? 0 : (orderedWildcardRun?.count ?? 0));
  const pendingOrderedRunIds = $derived(orderedRunPromptIds.filter((id) => progress.pendingPrompts.some((prompt) => prompt.promptId === id)));

  // Continuous generation: one click runs the normal single-image path again
  // and again, waiting for each image before starting the next.
  const repeatActive = $derived(generation.repeatCount !== 1 && generation.mode !== "video");
  let repeatRunning = $state(false);
  let repeatDone = $state(0);
  let repeatTotal = $state(0);
  let repeatCancelRequested = false;
  let repeatRunToken = 0;
  let repeatMenuOpen = $state(false);
  let queueButtonEl = $state<HTMLButtonElement | null>(null);
  let generateButtonEl = $state<HTMLButtonElement | null>(null);
  let blockerPopoverOpen = $state(false);
  let dismissedTurboKey = $state<string | null>(null);
  let downloadingBlockerKey = $state<string | null>(null);
  let blockerActionError = $state<string | null>(null);
  let autoStartPending = $state(false);
  let autoStartTimer: ReturnType<typeof setTimeout> | null = null;
  let canAutoStartLocal = $state(!models.remote);
  let blockerAnchor = $state<{ left: number; right: number; top: number; bottom: number } | null>(null);
  let blockerViewportWidth = $state(typeof window !== "undefined" ? window.innerWidth : 1280);
  let blockerViewportHeight = $state(typeof window !== "undefined" ? window.innerHeight : 800);
  /** A continuous run gives up after this many failures in a row, even when
   *  set to keep going, so a dead connection or empty Anlas balance does not
   *  loop forever. */
  const REPEAT_MAX_CONSECUTIVE_FAILURES = 3;

  // NovelAI: the last request sent, so an identical paid request (same fixed
  // seed, same everything) asks for a second click instead of spending Anlas
  // on the same image twice.
  let lastNovelAiFingerprint: string | null = null;
  let duplicateWarning = $state(false);

  const generateButtonTitle = $derived.by(() => {
    if (orderedWildcardRunCount > 1) {
      return locale.t("generation.generate_ordered_tip", {
        count: orderedWildcardRunCount,
        name: orderedWildcardRun?.presetName ?? "",
      });
    }
    if (progress.isGenerating) {
      return locale.t("generation.generate_queue_tip", { count: progress.queueCount });
    }
    return locale.t("generation.generate_tip");
  });

  async function ensureFacefixPythonDependency() {
    if (isBrowserMode || models.remote) return;
    if (await checkPythonImport("ultralytics")) return;
    await installPipPackage("ultralytics==8.4.34");
    const importOk = await checkPythonImport("ultralytics");
    if (!importOk) {
      throw new Error(locale.t("generation.facefix.dep_check_failed"));
    }
  }

  const DETECTOR_META: Record<string, { url: string; sha256?: string }> = {
    "Anzhc Face seg 640 v4 y11n.pt": {
      url: "https://huggingface.co/Anzhc/Anzhcs_YOLOs/resolve/0319daeae9ae40752c2fb3904069cb35cc61d2ec/Anzhc%20Face%20seg%20640%20v4%20y11n.pt",
      sha256: "1e77ad7bd349babd8a4a90478bfc965348642b63a8d95d3b43ee13db42fd0a64",
    },
    "person_yolov8m-seg.pt": {
      url: "https://huggingface.co/Bingsu/adetailer/resolve/53cc19de382014514d9d4038601d261a7faa9b7b/person_yolov8m-seg.pt",
      sha256: "c8ab26f517173b1fe8342d336a09f443eb61cb08dcbfc78d53fff4c2547ae81e",
    },
    "person_yolov8s-seg.pt": {
      url: "https://huggingface.co/Bingsu/adetailer/resolve/53cc19de382014514d9d4038601d261a7faa9b7b/person_yolov8s-seg.pt",
      sha256: "53c54aec2239355faffc6c5b70d0f3d05042f386f956cbec39cec46ad456f050",
    },
    "person_yolov8n-seg.pt": {
      url: "https://huggingface.co/Bingsu/adetailer/resolve/53cc19de382014514d9d4038601d261a7faa9b7b/person_yolov8n-seg.pt",
      sha256: "38fc8aaae97cb6e70be4ec44770005b26ed473471362afcda62a0037d7ccf432",
    },
  };

  /** Download a YOLO detector into models/ultralytics if missing, then ensure the python dep. */
  async function ensureUltralyticsDetector(detector: string, toastKey: string): Promise<void> {
    if (models.remote) return;
    if (!models.ultralyticsModels.includes(detector)) {
      gallery.showToast(locale.t(toastKey), "info");
      const meta = DETECTOR_META[detector];
      const url = meta?.url ?? `https://huggingface.co/Bingsu/adetailer/resolve/main/${detector}`;
      await downloadModel(url, "ultralytics", detector, undefined, meta?.sha256);
      await models.refresh();
    }
    await ensureFacefixPythonDependency();
  }

  function finishSubmitRun(runToken: number) {
    if (runToken === submitRunToken) {
      isSubmitting = false;
      progress.setRegionalChainStatus(null);
    }
  }

  function setRegionalChainStep(phase: "base" | "region" | "wait", index: number, total: number) {
    if (phase === "wait") {
      progress.setRegionalChainStatus(locale.t("generation.regional.inpaint_chain_waiting"));
      return;
    }
    const key =
      phase === "base"
        ? "generation.regional.inpaint_chain_base"
        : "generation.regional.inpaint_chain_region";
    progress.setRegionalChainStatus(
      locale.t(key, {
        current: String(index + 1),
        total: String(total),
      }),
    );
  }

  function willRunRegionalInpaintChain(): boolean {
    return (
      generation.supportsRegionalPrompting &&
      generation.effectiveRegionalStrategy === "inpaint_chain" &&
      generation.getValidRegionalSelectionsForInpaint().length > 0
    );
  }

  function isSequentialGenerateRun(): boolean {
    if (compare.active && compare.cellCount > 1) return true;
    if (orderedWildcardRunCount > 1) return true;
    if (repeatActive && !generation.isPaused) return true;
    return willRunRegionalInpaintChain();
  }

  /** The upscaler model this generation will load, or null when none will run.
   *  NovelAI mode upscales only through the local pass, which needs a local model
   *  unless running checkpoint-free (`seedvr2` or `denoise === 0`). */
  function upscalerModelInUse(): string | null {
    if (generation.mode === "video" || !generation.upscaleEnabled || generation.isComfyPartner) return null;
    if (generation.effectiveUpscaleMethod !== "model" || !generation.upscaleModel) return null;
    const localFacesArmed =
      generation.novelaiSettings.face_detail.enabled &&
      generation.novelaiSettings.face_detail.detailer_engine === "local";
    const needsCkpt = localFacesArmed || generation.upscaleDenoise > 0.001;
    if (
      generation.isNovelAi &&
      !(
        generation.novelaiSettings.local_post_process &&
        (!needsCkpt || generation.novelaiSettings.local_checkpoint)
      )
    ) {
      return null;
    }
    return generation.upscaleModel;
  }

  async function handleEditPausedImage() {
    errorMsg = null;
    try {
      if (!(await beginPausedEdit())) {
        gallery.showToast(locale.t("generation.pause.edit_unavailable"), "error");
      }
    } catch (e) {
      console.error("Edit paused image failed:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  function clearAutoStartTimer() {
    if (autoStartTimer !== null) {
      clearTimeout(autoStartTimer);
      autoStartTimer = null;
    }
  }

  function cancelAutoStartComfyui() {
    clearAutoStartTimer();
    autoStartPending = false;
  }

  onDestroy(() => {
    clearAutoStartTimer();
  });

  async function handleGenerate(fromKeyboard = false) {
    // Keyboard shortcuts reach this handler even when the button is disabled.
    if (enhanceRecipes.isApplyingAtGenerate || stitchingPr) return;
    if (blockerReport.blockers.length > 0) {
      if (!repeatRunning) {
        blockerActionError = null;
        blockerPopoverOpen = fromKeyboard ? true : !blockerPopoverOpen;
      }
      return;
    }
    if (!canGenerate) return;

    const sequential = isSequentialGenerateRun();
    if (sequential && isSubmitting) return;
    const runToken = ++submitRunToken;
    if (sequential) isSubmitting = true;
    errorMsg = null;

    const hasSelectedModel = generation.useSplitModel
      ? !!(generation.diffusionModel || generation.checkpoint)
      : !!generation.checkpoint;
    if (generation.mode !== "video" && !hasSelectedModel) {
      errorMsg = locale.t('generation.error_no_checkpoint');
      if (sequential) finishSubmitRun(runToken);
      return;
    }

    // Check style transfer only when it will actually be sent: an armed or
    // paused run clears it in toParams(), except the regional inpaint chain,
    // which builds its params outside the paused run and keeps it on the base
    // pass (a paused run is continued instead, so the chain never runs then).
    const styleTransferWillRun =
      generation.mode !== "video" &&
      !generation.isComfyPartner &&
      generation.styleTransferEnabled &&
      (!generation.pauseResumeActive || (!generation.isPaused && willRunRegionalInpaintChain()));
    if (styleTransferWillRun) {
      if (!generation.styleReferenceImage?.trim()) {
        errorMsg = locale.t("generation.style_transfer.no_reference");
        gallery.showToast(locale.t("generation.style_transfer.no_reference"), "error");
        if (sequential) finishSubmitRun(runToken);
        return;
      }
      const nodesReady = await checkStyleTransferNodesReady();
      if (!nodesReady) {
        errorMsg = locale.t("generation.style_transfer.nodes_missing_generate");
        gallery.showToast(locale.t("generation.style_transfer.nodes_missing_generate"), "error");
        if (sequential) finishSubmitRun(runToken);
        return;
      }
    }

    const upscaler = upscalerModelInUse();
    if (upscaler && !(await ensureUpscalerInstalled(upscaler))) {
      if (sequential) finishSubmitRun(runToken);
      return;
    }

    try {
      // Continuing a paused run: the remaining steps sample from the paused
      // latent with the current prompt, CFG, sampler and LoRAs. Grid, ordered
      // wildcard and regional chains all start fresh images, so they do not
      // apply here.
      if (generation.resumeAppliesToMode && generation.isPaused && generation.mode === "txt2img") {
        generation.saveCurrentPromptToHistory();
        await submitGeneration(await buildParamsWithActiveRecipes());
        generation.saveSettings();
        return;
      }

      // Continuing a paused run with a painted correction: the inpaint canvas
      // holds the paused preview, the user's paint and a mask. The paint is
      // composited onto the preview and blended into the paused latent under
      // the mask before the remaining steps run.
      if (generation.resumeAppliesToMode && generation.isPaused && generation.pausedEditArmed && generation.mode === "inpainting") {
        if (!canvasEditorRef) {
          throw new Error(locale.t("canvas.editor_not_ready"));
        }
        await canvas.syncToGeneration(
          () => canvasEditorRef.getRasterComposite(),
          () => canvasEditorRef.getMaskCanvas()
        );
        if (!generation.maskImage) {
          errorMsg = locale.t("generation.pause.edit_needs_mask");
          return;
        }
        const editImage = await uploadPausedEditImage(canvasEditorRef.getRasterComposite());
        if (!editImage) {
          errorMsg = locale.t("generation.error_no_image");
          return;
        }
        generation.saveCurrentPromptToHistory();
        await submitGeneration(
          await buildParamsWithActiveRecipes({
            overrides: {
              mode: "txt2img",
              resume_edit_image: editImage,
              resume_edit_mask: generation.maskImage,
            },
          }),
        );
        generation.saveSettings();
        // Back to the text-to-image view; the paused run stays until discarded.
        generation.pausedEditArmed = false;
        generation.mode = "txt2img";
        canvas.isCanvasMode = false;
        return;
      }

      // If compare grid has multiple cells, generate all cells
      if (compare.active && compare.cellCount > 1) {
        await handleGridGenerate();
        return;
      }

      // If canvas mode is active, export canvas content before generating
      if (canvas.isCanvasMode) {
        if (!canvasEditorRef) {
          throw new Error(locale.t("canvas.editor_not_ready"));
        }
        await canvas.syncToGeneration(
          () => canvasEditorRef.getRasterComposite(),
          () => canvasEditorRef.getMaskCanvas()
        );
      }

      if (generation.mode === "img2img" && !generation.inputImage) {
        errorMsg = locale.t('generation.error_no_image');
        return;
      }

      if (generation.mode === "inpainting") {
        if (!generation.inputImage) {
          errorMsg = locale.t('generation.error_no_image');
          return;
        }
        if (!generation.maskImage) {
          errorMsg = locale.t('generation.error_no_mask');
          return;
        }
      }

      if (generation.mode === "outpainting") {
        if (!generation.inputImage) {
          errorMsg = locale.t('generation.error_no_image');
          return;
        }
        if (
          !hasOutpaintPadding({
            top: generation.outpaintTop,
            bottom: generation.outpaintBottom,
            left: generation.outpaintLeft,
            right: generation.outpaintRight,
            feather: generation.outpaintFeather,
          })
        ) {
          errorMsg = locale.t('generation.error_no_outpaint_padding');
          return;
        }
      }

      // Ensure face fix dependencies are ready when enabled
      if (generation.facefixEnabled) {
        const detector = generation.facefixDetector || "Anzhc Face seg 640 v4 y11n.pt";
        await ensureUltralyticsDetector(detector, "generation.downloading_facefix");
        generation.facefixDetector = detector;
      }

      // Moody Moss finishing steps load their own models (face detector,
      // SeedVR2, the 4x blend upscaler); fetch the missing ones first.
      if (!models.remote && generation.isMoodyMossMix && generation.mode === "txt2img") {
        const missing = missingMoodyMossFiles(moodyMossRequiredFiles(generation.moodyMoss), models);
        if (missing.length > 0) {
          gallery.showToast(
            locale.t("generation.sampler.moody_moss_downloading", { size: downloadSizeGb(missing) }),
            "info",
          );
          for (const file of missing) {
            await downloadModel(file.url, file.category, file.filename, undefined, file.sha256);
          }
          await models.refresh();
        }
        if (generation.moodyMoss.faceDetail) await ensureFacefixPythonDependency();
      }

      // Ensure YOLO detectors referenced by <segment:yolo-...> tags are ready
      // (deduplicated so each detector is checked once). Unknown models that
      // fail to download are skipped with a warning — the segment node passes
      // through unchanged when its model is missing.
      const segmentDetectors = new Set(
        parseSegmentDetailPrompt(generation.positivePrompt)
          .segments.map((s) => yoloTargetFilename(s.target))
          .filter((name): name is string => name !== null),
      );
      for (const detector of segmentDetectors) {
        try {
          await ensureUltralyticsDetector(detector, "generation.segment.downloading_detector");
        } catch (e) {
          console.warn("[segment] detector unavailable:", detector, e);
          gallery.showToast(
            locale.t("generation.segment.detector_unavailable", { name: detector }),
            "warning",
          );
        }
      }

      if (
        novelai.experimentalMultiCharPr &&
        generation.isNovelAi &&
        generation.novelaiSettings.multi_char_pr.enabled
      ) {
        const mc = generation.novelaiSettings.multi_char_pr;
        const mcStrategy = mc.strategy ?? "sheet";
        const mcUsesPasses = mcStrategy === "passes" || mcStrategy === "hybrid";
        const mcUsesSheet = mcStrategy === "sheet" || mcStrategy === "hybrid";
        const mcTransparency =
          generation.novelaiSettings.transparent_background &&
          generation.supportsNovelAiTransparency;
        const mcNeedsPassesDetector =
          mcUsesPasses &&
          generation.mode === "txt2img" &&
          generation.batchSize <= 1 &&
          !mcTransparency &&
          mc.locator !== "coords";
        const mcNeedsSheetCutoutDetector =
          mcUsesSheet &&
          (generation.mode === "txt2img" || generation.mode === "img2img") &&
          !generation.isNovelAiInfill &&
          mc.sheet_cutout &&
          connection.connected;

        if (mcNeedsPassesDetector || mcNeedsSheetCutoutDetector) {
          const isolationPlan = summarizeMultiCharPrPlan(
            generation.novelAiModel,
            generation.novelaiSettings.director_references,
            generation.novelaiSettings.characters,
            savedCharacters.characters,
            generation.isNovelAiInfill,
            true,
            mcStrategy,
          );
          if (isolationPlan.active) {
            const detector = mc.detector_model || "person_yolov8m-seg.pt";
            try {
              await ensureUltralyticsDetector(
                detector,
                "generation.novelai.reference.downloading_person_detector",
              );
              generation.novelaiSettings.multi_char_pr.detector_model = detector;
            } catch (e) {
              console.warn("[novelai] multi-char person detector unavailable:", detector, e);
              gallery.showToast(
                locale.t("generation.novelai.reference.isolate_detector_unavailable", {
                  name: detector,
                }),
                "warning",
              );
            }
          }
        }
      }

      // Anima models produce poor results below 1024, so clamp to a 1024² area
      // preserving the aspect ratio. Lock resolution means the user chose this
      // size on purpose, so a locked size is generated as is.
      if (
        generation.isAnima &&
        !generation.resolutionLocked &&
        (generation.width < 1024 || generation.height < 1024)
      ) {
        const ratio = generation.width / generation.height;
        const area = 1024 * 1024;
        generation.width = Math.round(Math.sqrt(area * ratio) / 8) * 8;
        generation.height = Math.round(Math.sqrt(area / ratio) / 8) * 8;
      }

      if (orderedWildcardRunCount > 1) {
        await handleOrderedWildcardGenerate(orderedWildcardRunCount);
        return;
      }

      const regionalPromptingSupported = generation.supportsRegionalPrompting;
      const useRegionalInpaintChain =
        regionalPromptingSupported &&
        generation.effectiveRegionalStrategy === "inpaint_chain";
      const validRegions = useRegionalInpaintChain
        ? generation.getValidRegionalSelectionsForInpaint()
        : generation.regionalPrompts.filter(
            (r) => r.text.trim() && r.width > 0 && r.height > 0,
          );
      const configuredRegions = validRegions.length;

      if (configuredRegions > 0 && !regionalPromptingSupported) {
        gallery.showToast(locale.t("generation.regional.dropped_warning"), "warning");
        console.warn(
          "[regional] Generate skipped",
          configuredRegions,
          "GUI region(s); architecture=",
          generation.modelFamily,
        );
      }

      const skippedEmpty = generation.regionalPrompts.length - configuredRegions;
      if (skippedEmpty > 0 && configuredRegions > 0) {
        gallery.showToast(
          locale.t("generation.regional.empty_skipped_warning", { count: String(skippedEmpty) }),
          "warning",
        );
      }

      console.log(
        "[generate] output_format:",
        generation.outputFormat,
        "output_bit_depth:",
        generation.outputBitDepth,
        "regional:",
        generation.effectiveRegionalStrategy,
      );
      generation.saveCurrentPromptToHistory();

      if (useRegionalInpaintChain && configuredRegions > 0) {
        const chainToken = ++regionalChainToken;
        regionalChainCancelRequested = false;
        gallery.showToast(locale.t("generation.regional.inpaint_chain_started"), "info");
        clearAllRegionalChainGallerySuppress();
        try {
          const chainResult = await runRegionalInpaintChain(validRegions, {
            submit: async (chainParams, ctx) => {
              const result = await requestGeneration(chainParams);
              if (!ctx.isFinalOutput) {
                suppressRegionalChainGallerySave(result.prompt_id);
              }
              trackGeneration(chainParams, result);
              return { promptId: result.prompt_id, seed: result.seed };
            },
            onStep: ({ phase, index, total }) => {
              setRegionalChainStep(phase, index, total);
              if (phase === "base") {
                gallery.showToast(
                  locale.t("generation.regional.inpaint_chain_base", {
                    current: "1",
                    total: String(total),
                  }),
                  "info",
                );
              } else {
                gallery.showToast(
                  locale.t("generation.regional.inpaint_chain_region", {
                    current: String(index + 1),
                    total: String(total),
                  }),
                  "info",
                );
              }
            },
            onWaitingForOutput: () => setRegionalChainStep("wait", 0, 0),
            shouldCancel: () =>
              regionalChainCancelRequested || chainToken !== regionalChainToken,
          });
          console.log(
            "[regional] Inpaint chain finished:",
            chainResult.regionCount,
            "region(s)",
          );
        } catch (chainError) {
          if (regionalChainCancelRequested || chainToken !== regionalChainToken) {
            console.log("[regional] Inpaint chain cancelled");
          } else {
            throw chainError;
          }
        } finally {
          clearAllRegionalChainGallerySuppress();
        }
      } else if (repeatActive) {
        await runRepeat();
      } else {
        const params = await buildParamsWithActiveRecipes();
        const sentRegions = params.positive_regions?.length ?? 0;
        if (sentRegions > 0) {
          console.log("[regional] Sending", sentRegions, "region(s) via conditioning");
        }
        let fingerprint: string | null = null;
        if (generation.isNovelAi && params.seed !== "-1") {
          fingerprint = JSON.stringify(params);
          if (fingerprint === lastNovelAiFingerprint && !duplicateWarning) {
            duplicateWarning = true;
            return;
          }
        }
        duplicateWarning = false;
        const promptId = await submitGeneration(params);
        if (params.mode === "video" && generation.videoExtendSourceFilename) {
          const extendSource = generation.videoExtendSourceFilename;
          generation.videoExtendSourceFilename = null;
          generation.bindExtendPrompt(promptId, extendSource);
        }
        lastNovelAiFingerprint = fingerprint;
      }
      generation.saveSettings();
    } catch (e) {
      if (runToken === submitRunToken) {
        console.error("Generation failed:", e);
        const message = e instanceof Error ? e.message : String(e);
        // Classify submission failures (stale model cache, incompatible VAE,
        // OOM, missing node, etc.) into actionable guidance. Fall back to the
        // raw message only when nothing matched.
        const classified = classifyGenerationError(message);
        errorMsg =
          classified.messageKey === "generation.toast.failed"
            ? locale.t("generation.error_failed_message", { message })
            : locale.t(classified.messageKey, classified.params);
      }
    } finally {
      if (sequential) finishSubmitRun(runToken);
    }
  }

  /** Resolves after `ms`, or early with false once `stopped()` turns true. */
  function waitOrStop(ms: number, stopped: () => boolean): Promise<boolean> {
    return new Promise((resolve) => {
      const end = Date.now() + ms;
      const tick = () => {
        if (stopped()) return resolve(false);
        if (Date.now() >= end) return resolve(true);
        setTimeout(tick, Math.min(250, end - Date.now()));
      };
      tick();
    });
  }

  /** Waits until `promptId` leaves the queue. */
  async function waitForPrompt(promptId: string, stopped: () => boolean): Promise<"done" | "failed" | "stopped"> {
    while (progress.pendingPrompts.some((p) => p.promptId === promptId)) {
      if (!(await waitOrStop(250, stopped))) return "stopped";
    }
    return progress.takeFailed(promptId) ? "failed" : "done";
  }

  async function runRepeat() {
    const token = ++repeatRunToken;
    const stopped = () => repeatCancelRequested || token !== repeatRunToken;
    repeatCancelRequested = false;
    repeatTotal = generation.repeatCount;
    repeatDone = 0;
    repeatRunning = true;
    let failuresInARow = 0;
    try {
      while (!stopped() && (repeatTotal === 0 || repeatDone < repeatTotal)) {
        if (repeatDone > 0) {
          // A failure waits at least a few seconds, so a rate limit has room to clear.
          const delayMs = Math.max(generation.repeatDelaySec * 1000, failuresInARow > 0 ? 3000 : 0);
          if (delayMs > 0 && !(await waitOrStop(delayMs, stopped))) break;
        }
        let outcome: "done" | "failed" | "stopped";
        try {
          // Fresh params each run, so random seeds and wildcards reroll.
          const params = await buildParamsWithActiveRecipes();
          const promptId = await submitGeneration(params);
          outcome = await waitForPrompt(promptId, stopped);
        } catch (e) {
          if (stopped()) break;
          console.error("[repeat] run failed to start:", e);
          const message = e instanceof Error ? e.message : String(e);
          errorMsg = locale.t("generation.error_failed_message", { message });
          outcome = "failed";
        }
        if (outcome === "stopped") break;
        repeatDone++;
        if (outcome === "failed") {
          failuresInARow++;
          if (generation.repeatStopOnError || failuresInARow >= REPEAT_MAX_CONSECUTIVE_FAILURES) break;
        } else {
          failuresInARow = 0;
        }
      }
    } finally {
      if (token === repeatRunToken) repeatRunning = false;
    }
  }

  function stopRepeat() {
    repeatCancelRequested = true;
    repeatRunToken++;
    repeatRunning = false;
  }

  function setRepeatCount(value: number) {
    generation.repeatCount = Number.isFinite(value) ? Math.max(1, Math.min(999, Math.round(value))) : 1;
    generation.saveSettings();
  }

  async function handleOrderedWildcardGenerate(count: number) {
    const run = orderedWildcardRun;
    if (!run) return;
    const choices = promptPresets.wildcardChoices(run.presetId);
    if (choices.length === 0) return;

    generation.saveCurrentPromptToHistory();
    const runToken = ++orderedRunToken;
    orderedRunPromptIds = [];
    orderedRunCancelRequested = false;
    for (let i = 0; i < count; i++) {
      if (orderedRunCancelRequested || runToken !== orderedRunToken) break;
      const choiceIndex = (run.nextIndex + i) % choices.length;
      const fixedPresetChoices = new Map([[run.presetId, choices[choiceIndex]]]);
      const params = await buildParamsWithActiveRecipes({ fixedPresetChoices });
      console.log(
        "[generate] ordered_wildcard:",
        `${i + 1}/${count}`,
        "output_format:",
        params.output_format,
        "output_bit_depth:",
        params.output_bit_depth,
      );
      let result: Awaited<ReturnType<typeof requestGeneration>>;
      try {
        result = await requestGeneration(params);
      } catch (e) {
        if (orderedRunCancelRequested || runToken !== orderedRunToken) break;
        throw e;
      }
      if (orderedRunCancelRequested || runToken !== orderedRunToken) {
        try { await interruptGeneration(result.prompt_id); } catch { /* already gone */ }
        break;
      }
      const promptId = trackGeneration(params, result);
      orderedRunPromptIds = [...orderedRunPromptIds, promptId];
      if (orderedRunCancelRequested || runToken !== orderedRunToken) {
        await cancelPromptIds([promptId], true);
        break;
      }
      promptPresets.setOrderedWildcardIndex(run.presetId, choiceIndex + 1);
    }
    if (runToken === orderedRunToken) {
      generation.saveSettings();
    }
  }

  /** Left-click: skip the current ordered item, otherwise cancel the current generation. */
  async function handleCancelCurrent() {
    if (repeatRunning) stopRepeat();
    if (pendingOrderedRunIds.length > 0) {
      await handleSkipOrderedPrompt();
      return;
    }
    const promptId = progress.activePromptId ?? progress.pendingPrompts[0]?.promptId;
    // Stopping a continuous run during its pause between images has nothing to interrupt.
    if (!promptId && !progress.isGenerating) return;
    await interruptGeneration(promptId ?? undefined);
    if (promptId) progress.removePrompt(promptId);
  }

  async function handleSkipOrderedPrompt() {
    const promptId = progress.activePromptId && pendingOrderedRunIds.includes(progress.activePromptId)
      ? progress.activePromptId
      : pendingOrderedRunIds[0];
    if (!promptId) return;
    await cancelPromptIds([promptId], true);
  }

  async function cancelPromptIds(idsToCancel: string[], interruptActive = false) {
    if (idsToCancel.length === 0) return;
    const activePromptId = progress.activePromptId && idsToCancel.includes(progress.activePromptId)
      ? progress.activePromptId
      : null;

    if (interruptActive && activePromptId) {
      await interruptGeneration(activePromptId);
    }
    for (const promptId of idsToCancel) {
      if (promptId === activePromptId) continue;
      try { await deleteQueueItem(promptId); } catch { /* already removed */ }
    }
    for (const promptId of idsToCancel) {
      progress.removePrompt(promptId);
    }
    orderedRunPromptIds = orderedRunPromptIds.filter((id) => !idsToCancel.includes(id));
  }

  /** Right-click: cancel current + clear the entire queue. */
  async function handleCancelAll(e: MouseEvent) {
    e.preventDefault();
    stopRepeat();
    orderedRunCancelRequested = true;
    submitRunToken++;
    orderedRunToken++;
    progress.cancelAll();
    orderedRunPromptIds = [];
    compare.clearGridBatch();
    try {
      await interruptGeneration();
    } catch (e) {
      console.error("Failed to cancel queued generations:", e);
    } finally {
      isSubmitting = false;
    }
  }

  /** Generate all grid cells sequentially with a shared seed, then stitch into a grid. */
  async function handleGridGenerate() {
    compare.saveActiveCell();
    const savedIndex = compare.activeIndex;

    // Resolve one seed for all cells that have random (-1) seed
    const sharedSeed = Math.floor(Math.random() * Number.MAX_SAFE_INTEGER);
    const failedCells: number[] = [];

    // Sort cells by model to minimize expensive ComfyUI model swaps
    const cellOrder = compare.cells.map((cell, i) => ({ cell, index: i }));
    cellOrder.sort((a, b) => {
      const modelA = a.cell.diffusionModel ?? a.cell.checkpoint;
      const modelB = b.cell.diffusionModel ?? b.cell.checkpoint;
      return modelA.localeCompare(modelB);
    });

    // Track results by original cell index so the grid stitches in the right order
    const resultsByIndex = new Map<number, { promptId: string; cell: typeof compare.cells[0] }>();

    for (const { cell, index } of cellOrder) {
      compare.applyToGeneration(cell);

      const params = await buildParamsWithActiveRecipes();

      // Anima models produce poor results below 1024 — clamp to 1024² area
      // preserving aspect ratio. The single-image path does this on the store;
      // the grid path builds params per cell, so mirror it here.
      if (generation.isAnima && (params.width < 1024 || params.height < 1024)) {
        const ratio = params.width / params.height;
        const area = 1024 * 1024;
        params.width = Math.round(Math.sqrt(area * ratio) / 8) * 8;
        params.height = Math.round(Math.sqrt(area / ratio) / 8) * 8;
      }

      // Use shared seed for random seeds so the grid is consistent
      if (params.seed === "-1") {
        params.seed = String(sharedSeed);
      }

      try {
        const result = await generate(params);
        params.seed = result.seed;
        progress.enqueue(result.prompt_id, params.upscale_enabled, params.mode, params);
        resultsByIndex.set(index, { promptId: result.prompt_id, cell });
      } catch (e) {
        console.error(`Grid cell ${index + 1} failed:`, e);
        failedCells.push(index);
      }
    }

    // Build arrays in original cell order for correct grid stitching
    const promptIds: string[] = [];
    const successSnapshots: typeof compare.cells = [];
    for (let i = 0; i < compare.cellCount; i++) {
      const entry = resultsByIndex.get(i);
      if (entry) {
        promptIds.push(entry.promptId);
        successSnapshots.push(entry.cell);
      }
    }

    if (promptIds.length >= 2) {
      compare.startGridBatch(promptIds, compare.rows, compare.cols, successSnapshots, failedCells);
    }

    // Restore active cell params
    const activeSnap = compare.cells[savedIndex];
    if (activeSnap) compare.applyToGeneration(activeSnap);

    if (failedCells.length > 0) {
      errorMsg = locale.t('compare.grid_cells_failed', { cells: failedCells.map(i => i + 1).join(', ') });
    }

    generation.saveSettings();
  }

  const showComfyCloudVideoOption = $derived(
    generation.mode === "video" &&
      generation.videoEngine === "minimax_h3" &&
      (comfyCredits.eligible || generation.videoUseComfyCloud),
  );
  const canGenerate = $derived(
    generation.canGenerate &&
      (!(
        generation.mode === "video" &&
        generation.videoEngine === "minimax_h3" &&
        generation.videoUseComfyCloud
      ) ||
        comfyCredits.eligible) &&
      (!generation.isComfyPartner || (comfyCredits.eligible && !!generation.positivePrompt.trim())),
  );

  const blockerReport = $derived(
    evaluateGenerateBlockers({
      mode: generation.mode,
      isNovelAi: generation.isNovelAi,
      isComfyPartner: generation.isComfyPartner,
      novelAiApiKeyConfigured: novelai.apiKeyConfigured,
      connected: connection.connected,
      useSplitModel: generation.useSplitModel,
      checkpoint: generation.checkpoint,
      diffusionModel: generation.diffusionModel ?? "",
      modelFamily: generation.modelFamily,
      clipModel: generation.clipModel ?? "",
      vae: generation.vae ?? "",
      splitVaeFromModelFile: generation.splitVaeFromModelFile,
      architectureFiles: generation.architectureFiles,
      inputImage: generation.inputImage,
      editReferenceImages: generation.editReferenceImages,
      isCanvasMode: canvas.isCanvasMode,
      isPaused: generation.isPaused,
      pausedEditArmed: generation.pausedEditArmed,
      loras: generation.loras,
      cfg: generation.cfg,
      architectures: architectures.list,
    }),
  );

  const hasBlockers = $derived(blockerReport.blockers.length > 0);
  const stitchingPr = $derived(novelai.stitchPrJob !== null);
  const buttonDisabled = $derived((!canGenerate && !hasBlockers) || enhanceRecipes.isApplyingAtGenerate || stitchingPr);

  const activeTurboWarning = $derived.by(() => {
    const w = blockerReport.warnings[0] ?? null;
    if (!w) return null;
    const key = `${w.loraName}::${w.currentCfg}`;
    return dismissedTurboKey === key ? null : w;
  });

  function syncBlockerPosition() {
    if (typeof window !== "undefined") {
      blockerViewportWidth = window.innerWidth;
      blockerViewportHeight = window.innerHeight;
    }
    if (generateButtonEl) {
      const r = generateButtonEl.getBoundingClientRect();
      if (r.width > 0 || r.height > 0) {
        blockerAnchor = { left: r.left, right: r.right, top: r.top, bottom: r.bottom };
      }
    }
  }

  const blockerPopoverStyle = $derived.by(() => {
    const margin = 12;
    const width = Math.min(340, Math.max(240, blockerViewportWidth - margin * 2));
    if (!blockerAnchor) {
      return `width: ${width}px; left: 16px; bottom: 72px;`;
    }
    const left = Math.max(margin, Math.min(blockerAnchor.left, blockerViewportWidth - width - margin));
    const bottom = Math.max(
      margin,
      Math.min(blockerViewportHeight - blockerAnchor.top + 8, blockerViewportHeight - margin - 120),
    );
    return `width: ${width}px; left: ${Math.round(left)}px; bottom: ${Math.round(bottom)}px;`;
  });

  $effect(() => {
    if (models.remote) {
      canAutoStartLocal = false;
      return;
    }
    const cached = getCachedConfig();
    if (cached) {
      canAutoStartLocal = cached.server_mode !== "remote";
      return;
    }
    void getConfig()
      .then((cfg) => {
        canAutoStartLocal = cfg.server_mode !== "remote";
      })
      .catch(() => {});
  });

  $effect(() => {
    if (!blockerPopoverOpen) return;
    syncBlockerPosition();
    const onUpdate = () => syncBlockerPosition();
    window.addEventListener("resize", onUpdate);
    window.addEventListener("scroll", onUpdate, true);
    return () => {
      window.removeEventListener("resize", onUpdate);
      window.removeEventListener("scroll", onUpdate, true);
    };
  });

  $effect(() => {
    if (blockerReport.blockers.length === 0 && !autoStartPending && blockerPopoverOpen) {
      blockerPopoverOpen = false;
    }
  });

  $effect(() => {
    if (!autoStartPending || !connection.connected) return;
    cancelAutoStartComfyui();
    blockerPopoverOpen = false;
    queueMicrotask(() => {
      if (blockerReport.blockers.length === 0) {
        void handleGenerate();
      }
    });
  });

  function blockerKey(b: GenerateBlocker): string {
    return b.slotKey ? `${b.id}:${b.slotKey}` : b.id;
  }

  function blockerMessage(b: GenerateBlocker): string {
    switch (b.id) {
      case "comfyui_disconnected":
        return locale.t("generation.blocker.comfyui_disconnected");
      case "no_model":
        return locale.t("generation.blocker.no_model");
      case "missing_strict_encoder":
        return locale.t("generation.blocker.missing_strict_encoder", {
          expected: b.expected ?? "",
        });
      case "missing_strict_vae":
        return locale.t("generation.blocker.missing_strict_vae", {
          expected: b.expected ?? "",
        });
      case "missing_required_slot":
        return locale.t("generation.blocker.missing_required_slot", {
          slot: b.slotLabel ?? b.slotKey ?? "",
        });
      case "missing_input_image":
        return locale.t("generation.blocker.missing_input_image");
      case "missing_novelai_key":
        return locale.t("generation.blocker.missing_novelai_key");
    }
  }

  async function handleStartComfyuiAndGenerate() {
    if (autoStartPending) return;
    blockerActionError = null;
    autoStartPending = true;
    clearAutoStartTimer();
    autoStartTimer = setTimeout(() => {
      autoStartTimer = null;
      if (autoStartPending) {
        autoStartPending = false;
        blockerActionError = locale.t("generation.blocker.start_timeout");
      }
    }, 90_000);

    try {
      const res = await startComfyui();
      if (res === "skipped") {
        cancelAutoStartComfyui();
        blockerActionError = locale.t("generation.blocker.start_remote_unsupported");
        return;
      }
      if (connection.connected) {
        cancelAutoStartComfyui();
        blockerPopoverOpen = false;
        if (blockerReport.blockers.length === 0) {
          void handleGenerate();
        }
      }
    } catch (e) {
      cancelAutoStartComfyui();
      blockerActionError = e instanceof Error ? e.message : String(e);
    }
  }

  async function handleDownloadBlockerFile(b: GenerateBlocker) {
    const file = b.download;
    if (!file || downloadingBlockerKey) return;
    const key = blockerKey(b);
    downloadingBlockerKey = key;
    blockerActionError = null;
    try {
      await downloadModel(
        file.url,
        file.category,
        file.filename,
        undefined,
        file.sha256 ?? undefined,
        generation.targetWorker ?? undefined,
      );
      await models.refresh(generation.targetWorker);
      if (b.id === "missing_strict_encoder") {
        generation.clipModel = file.filename;
        if (b.clipType) generation.clipType = b.clipType;
      } else if (b.id === "missing_strict_vae") {
        generation.vae = file.filename;
      } else if (b.id === "missing_required_slot" && b.slotKey) {
        generation.architectureFiles = {
          ...generation.architectureFiles,
          [b.slotKey]: file.filename,
        };
      }
      generation.saveSettings();
      gallery.showToast(
        locale.t("generation.blocker.downloaded", { filename: file.filename }),
        "success",
      );
    } catch (e) {
      blockerActionError = e instanceof Error ? e.message : String(e);
    } finally {
      if (downloadingBlockerKey === key) downloadingBlockerKey = null;
    }
  }

  function applyTurboRecommendation() {
    const w = activeTurboWarning;
    if (!w) return;
    generation.cfg = w.recommendedCfg;
    generation.steps = w.recommendedSteps;
    generation.saveSettings();
  }

  /**
   * Anlas the pending request is expected to cost, or null outside NovelAI mode.
   *
   * Computed here rather than in the generation store because the estimate
   * needs the Opus flag from the NovelAI store, and the hub store may not
   * import a feature store. The number is an estimate, hence the leading `~`.
   */
  // The estimate needs the Opus flag, and the account record it comes from is
  // only fetched on demand. The usage readout fetches it too, but that readout
  // sits behind a display toggle, so without this the badge quotes the full
  // price of a generation Opus covers whenever the toggle is off.
  $effect(() => {
    if (generation.isNovelAi && novelai.apiKeyConfigured) void novelai.ensureSubscription();
  });

  $effect(() => {
    if (generation.mode !== "video" && !generation.isComfyPartner) return;
    void comfyCredits.ensureLoaded();
    if (
      comfyCredits.checked &&
      !comfyCredits.eligible &&
      generation.mode === "video" &&
      generation.videoEngine === "minimax_h3" &&
      generation.videoUseComfyCloud
    ) {
      generation.setVideoUseComfyCloud(false);
    }
  });

  $effect(() => {
    const wid = generation.targetWorker;
    if (wid == null || models.workers.length === 0) return;
    const match = models.workers.find((w) => w.id === wid && w.status !== "disabled");
    if (!match) {
      const fallback = models.hasLocalWorker ? null : (models.enabledWorkers[0]?.id ?? null);
      generation.setTargetWorker(fallback);
      void models.refresh(fallback);
    }
  });

  const anlasEstimate = $derived(estimateCurrentNovelAiCost());
  const comfyVideoCostBadge = $derived.by(() => {
    if (
      generation.mode !== "video" ||
      generation.videoEngine !== "minimax_h3" ||
      !generation.videoUseComfyCloud ||
      !comfyCredits.eligible
    ) {
      return null;
    }
    const usd = estimateComfyH3CostUsd(
      generation.videoComfyModel,
      generation.videoComfyResolution,
      generation.videoDurationSeconds,
      generation.videoVariant,
      generation.videoRefImageFilenames.length,
      generation.videoComfyAudio,
    );
    return usd !== null
      ? locale.t("generation.video.comfy_cost_estimate", { amount: formatUsd(usd) })
      : locale.t("generation.video.comfy_cost_gpu_sec");
  });
  const comfyImageCostBadge = $derived.by(() => {
    if (!generation.isComfyPartner || !comfyCredits.eligible) return null;
    const usd = estimateComfyImageUsd(
      generation.checkpoint,
      generation.comfyPartnerResolution,
      generation.comfyPartnerQuality,
      generation.batchSize,
    );
    return usd !== null
      ? locale.t("generation.video.comfy_cost_estimate", { amount: formatUsd(usd) })
      : locale.t("generation.video.comfy_cost_gpu_sec");
  });
  const targetGpuValue = $derived(
    generation.mode === "video" &&
      generation.videoEngine === "minimax_h3" &&
      generation.videoUseComfyCloud
      ? "__comfy_cloud__"
      : generation.targetWorker === null
        ? ""
        : String(generation.targetWorker),
  );

  $effect(() => {
    const onGenerate = () => {
      void handleGenerate(true);
    };
    const onCancel = () => {
      void handleCancelCurrent();
    };
    window.addEventListener("mooshie:palette-generate", onGenerate);
    window.addEventListener("mooshie:palette-cancel", onCancel);
    return () => {
      window.removeEventListener("mooshie:palette-generate", onGenerate);
      window.removeEventListener("mooshie:palette-cancel", onCancel);
    };
  });

  /**
   * Ctrl+Enter generates -- but only when nothing is sitting on top of the
   * panel.
   *
   * The listener is on the window, so it hears the press even while a modal
   * has focus, and a modal's own Ctrl+Enter (confirm the enhance, run the
   * tool) used to fire a background generation alongside it.  Two guards,
   * because they catch different cases: `defaultPrevented` covers a handler
   * closer to the target that already claimed the press, and the overlay
   * check covers a modal whose own listener is on the window too, where which
   * of the two runs first is decided by mount order rather than by what is on
   * top.
   *
   * `[data-modal-open]` is the opt-in: a modal that owns the keyboard while it
   * is up marks its overlay with it.
   */
  function handleKeydown(e: KeyboardEvent) {
    if (blockerPopoverOpen && e.key === "Escape") {
      blockerPopoverOpen = false;
      return;
    }
    if (!shortcuts.matches("generate.submit", e)) return;
    if (e.defaultPrevented) return;
    if (document.querySelector("[data-modal-open]")) return;
    e.preventDefault();
    void handleGenerate(true);
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if generation.showNovelaiUsage}
  <NovelAiUsage />
{/if}

<ComfyCreditsUsage />

<ActivePreciseRefsStrip {compact} onJumpToPreciseRef={onOpenPreciseReferences} />

{#if !generation.isNovelAi && !generation.isComfyPartner && (models.hasSelectableWorkers || showComfyCloudVideoOption)}
  <div class="mb-2 flex items-center justify-between gap-2 text-xs">
    <label
      class="shrink-0 text-neutral-400"
      for="target-gpu-select"
      title={locale.t("generation.target_gpu_tip")}
    >
      {locale.t("generation.target_gpu")}
    </label>
    <select
      id="target-gpu-select"
      title={locale.t("generation.target_gpu_tip")}
      value={targetGpuValue}
      onchange={async (e) => {
        const raw = (e.currentTarget as HTMLSelectElement).value;
        if (raw === "__comfy_cloud__") {
          generation.setVideoUseComfyCloud(true);
          return;
        }
        if (generation.videoUseComfyCloud) {
          generation.setVideoUseComfyCloud(false);
        }
        const nextId = raw === "" ? null : Number(raw);
        if (nextId !== null && !Number.isFinite(nextId)) return;
        generation.setTargetWorker(nextId);
        if (nextId !== null) {
          const w = models.workers.find((item) => item.id === nextId);
          if (w?.is_remote && (w.status === "error" || w.status === "stopped")) {
            await reconnectGpuWorker(nextId).catch(() => null);
          }
        }
        await models.refresh(nextId);
      }}
      class="min-w-0 max-w-[70%] flex-1 truncate rounded-lg border border-neutral-700 bg-neutral-800/90 px-2.5 py-1 text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none"
    >
      {#if models.hasLocalWorker || !models.hasSelectableWorkers}
        <option value="">{locale.t("generation.target_gpu_auto")}</option>
      {/if}
      {#if models.hasSelectableWorkers}
        {#each models.enabledWorkers as w (w.id)}
          <option value={String(w.id)}>
            {w.label}{w.provider === "colab"
              ? ` (${locale.t("settings.gpu.colab.badge")})`
              : w.on_demand
                ? ` (${locale.t("generation.target_gpu_on_demand_tag")})`
                : ""}{w.status === "error" || w.status === "stopped" ? ` [${locale.t("generation.target_gpu_offline_tag")}]` : ""}
          </option>
        {/each}
      {/if}
      {#if showComfyCloudVideoOption}
        <option value="__comfy_cloud__">{locale.t("generation.video.comfy_cloud_gpu_option")}</option>
      {/if}
    </select>
  </div>
{/if}

{#if activeTurboWarning}
  <div class="mb-2 flex items-center gap-2 rounded-lg border border-amber-500/35 bg-amber-950/35 px-2.5 py-1.5 text-[11px] text-amber-200">
    <span class="min-w-0 flex-1 truncate" title={activeTurboWarning.loraName}>
      {locale.t("generation.turbo_lora.high_cfg", { cfg: String(activeTurboWarning.currentCfg) })}
    </span>
    <button
      type="button"
      onclick={applyTurboRecommendation}
      class="shrink-0 rounded bg-amber-500/20 px-2 py-0.5 font-medium text-amber-100 transition-colors hover:bg-amber-500/35"
    >
      {locale.t("generation.turbo_lora.apply", {
        cfg: String(activeTurboWarning.recommendedCfg),
        steps: String(activeTurboWarning.recommendedSteps),
      })}
    </button>
    <button
      type="button"
      onclick={() => {
        dismissedTurboKey = `${activeTurboWarning.loraName}::${activeTurboWarning.currentCfg}`;
      }}
      class="shrink-0 rounded px-1 text-amber-300/70 transition-colors hover:bg-amber-500/20 hover:text-amber-100"
      aria-label={locale.t("common.close")}
      title={locale.t("common.close")}
    >
      ×
    </button>
  </div>
{/if}

<div class="relative flex items-center {compact ? 'gap-1.5' : 'gap-2'}">
  {#if !compact && generation.mode !== "video"}
    <!-- Batch size, the same value as the Sampler section's Batch slider. -->
    <div class="flex h-11 shrink-0 items-center rounded-xl border border-neutral-700" role="group" aria-label={locale.t('generation.sampler.batch')} title={locale.t('generation.sampler.batch')}>
      <button
        type="button"
        class="flex h-full w-7 items-center justify-center rounded-l-xl text-neutral-400 transition-colors hover:bg-neutral-800 hover:text-neutral-100 disabled:opacity-30 disabled:hover:bg-transparent"
        aria-label={locale.t('generation.batch_fewer')}
        disabled={generation.batchSize <= 1}
        onclick={() => (generation.batchSize = Math.max(1, generation.batchSize - 1))}
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round"><path d="M5 12h14"/></svg>
      </button>
      <span class="w-5 text-center font-mono text-sm tabular-nums text-neutral-100">{generation.batchSize}</span>
      <button
        type="button"
        class="flex h-full w-7 items-center justify-center rounded-r-xl text-neutral-400 transition-colors hover:bg-neutral-800 hover:text-neutral-100 disabled:opacity-30 disabled:hover:bg-transparent"
        aria-label={locale.t('generation.batch_more')}
        disabled={generation.batchSize >= 8}
        onclick={() => (generation.batchSize = Math.min(8, generation.batchSize + 1))}
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round"><path d="M5 12h14"/><path d="M12 5v14"/></svg>
      </button>
    </div>

    <!-- Continuous generation: how many runs one click starts. -->
    <div class="relative shrink-0">
      <button
        type="button"
        onclick={() => (repeatMenuOpen = !repeatMenuOpen)}
        class="flex h-11 items-center gap-1 rounded-xl border px-2 text-sm transition-colors
          {repeatActive
            ? 'border-indigo-500/60 bg-indigo-500/10 text-indigo-200 hover:bg-indigo-500/20'
            : 'border-neutral-700 text-neutral-400 hover:bg-neutral-800 hover:text-neutral-100'}"
        title={locale.t('generation.repeat.title')}
        aria-label={locale.t('generation.repeat.title')}
        aria-expanded={repeatMenuOpen}
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/></svg>
        {#if repeatActive}
          <span class="font-mono text-xs tabular-nums">{generation.repeatCount === 0 ? "∞" : `×${generation.repeatCount}`}</span>
        {/if}
      </button>

      {#if repeatMenuOpen}
        <!-- portal-exempt: click-catcher for the anchored menu below; it must stay its sibling. -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="fixed inset-0 z-40"
          onmousedown={() => (repeatMenuOpen = false)}
          onkeydown={(e) => { if (e.key === "Escape") repeatMenuOpen = false; }}
        ></div>
        <div
          class="absolute bottom-full left-0 z-50 mb-2 w-60 space-y-3 rounded-xl border border-neutral-700 bg-neutral-900 p-3 shadow-2xl"
          role="dialog"
          aria-label={locale.t('generation.repeat.title')}
        >
          <div class="flex items-center justify-between gap-2">
            <label class="text-xs text-neutral-300" for="repeat-count">{locale.t('generation.repeat.runs')}</label>
            <input
              id="repeat-count"
              type="number"
              min="1"
              max="999"
              disabled={generation.repeatCount === 0}
              value={generation.repeatCount === 0 ? "" : generation.repeatCount}
              onchange={(e) => setRepeatCount(Number((e.target as HTMLInputElement).value))}
              class="w-20 rounded-md border border-neutral-700 bg-neutral-800 px-2 py-1 text-right text-xs text-neutral-100 disabled:opacity-40"
            />
          </div>
          <label class="flex cursor-pointer select-none items-center gap-2 text-xs text-neutral-300">
            <input
              type="checkbox"
              class="h-3.5 w-3.5 rounded accent-indigo-500"
              checked={generation.repeatCount === 0}
              onchange={(e) => {
                generation.repeatCount = (e.target as HTMLInputElement).checked ? 0 : 1;
                generation.saveSettings();
              }}
            />
            {locale.t('generation.repeat.until_stopped')}
          </label>
          <div class="flex items-center justify-between gap-2">
            <label class="text-xs text-neutral-300" for="repeat-delay">{locale.t('generation.repeat.delay')}</label>
            <input
              id="repeat-delay"
              type="number"
              min="0"
              max="3600"
              step="1"
              value={generation.repeatDelaySec}
              onchange={(e) => {
                const v = Number((e.target as HTMLInputElement).value);
                generation.repeatDelaySec = Number.isFinite(v) ? Math.max(0, Math.min(3600, v)) : 0;
                generation.saveSettings();
              }}
              class="w-20 rounded-md border border-neutral-700 bg-neutral-800 px-2 py-1 text-right text-xs text-neutral-100"
            />
          </div>
          <label class="flex cursor-pointer select-none items-center gap-2 text-xs text-neutral-300" title={locale.t('generation.repeat.stop_on_error_tip')}>
            <input
              type="checkbox"
              class="h-3.5 w-3.5 rounded accent-indigo-500"
              checked={generation.repeatStopOnError}
              onchange={(e) => {
                generation.repeatStopOnError = (e.target as HTMLInputElement).checked;
                generation.saveSettings();
              }}
            />
            {locale.t('generation.repeat.stop_on_error')}
          </label>
          {#if repeatActive}
            <button
              type="button"
              class="text-[11px] text-neutral-400 underline underline-offset-2 hover:text-neutral-100"
              onclick={() => setRepeatCount(1)}
            >
              {locale.t('generation.repeat.off')}
            </button>
          {/if}
        </div>
      {/if}
    </div>
  {/if}

  {#if !compact && (progress.isGenerating || repeatRunning)}
    <!-- Stop: click skips the current image, right-click cancels everything. -->
    <button
      onclick={handleCancelCurrent}
      oncontextmenu={handleCancelAll}
      class="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-red-700 text-white shadow-lg shadow-red-700/20 transition-colors hover:bg-red-600"
      title={locale.t('generation.cancel_hint')}
      aria-label={locale.t('generation.cancel_hint')}
    >
      <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="6" width="12" height="12" rx="1.5"/></svg>
    </button>
  {/if}

  <button
    bind:this={generateButtonEl}
    onclick={() => { void handleGenerate(false); }}
    disabled={buttonDisabled}
    title={hasBlockers ? locale.t('generation.blocker.button_tip') : generateButtonTitle}
    aria-expanded={hasBlockers ? blockerPopoverOpen : undefined}
    class="min-w-0 flex-1 rounded-xl transition-colors {compact ? 'py-3 px-2 truncate font-semibold text-sm' : 'h-11 px-3 font-bold text-[15px]'}
      {!buttonDisabled && !hasBlockers
        ? 'bg-indigo-600 hover:bg-indigo-500 text-white shadow-lg shadow-indigo-600/20'
        : hasBlockers && !enhanceRecipes.isApplyingAtGenerate && !stitchingPr
          ? 'bg-neutral-800 hover:bg-neutral-700/80 border border-amber-500/40 text-amber-200 cursor-pointer'
          : 'bg-neutral-800 text-neutral-500 cursor-not-allowed'}"
  >
    {#if enhanceRecipes.isApplyingAtGenerate}
      {locale.t('prompt_assistant.recipe_applying')}
    {:else if novelai.stitchPrJob}
      <span class="tabular-nums">
        {novelai.stitchPrJob.phase === "stitching"
          ? locale.t("generation.novelai.reference.stitch_combining")
          : locale.t("generation.novelai.reference.stitch_busy_button", {
              current: String(novelai.stitchPrJob.current),
              total: String(novelai.stitchPrJob.total),
            })}
      </span>
    {:else if autoStartPending}
      {locale.t('generation.blocker.starting_comfyui')}
    {:else if repeatRunning}
      {locale.t('generation.repeat.running', {
        current: String(Math.min(repeatDone + 1, repeatTotal || Infinity)),
        total: repeatTotal === 0 ? "∞" : String(repeatTotal),
      })}
    {:else if progress.queueCount > 0}
      {locale.t('generation.generate_queue', { count: progress.queueCount })}
    {:else if generation.resumeAppliesToMode && generation.isPaused && generation.mode === "txt2img"}
      {locale.t('generation.pause.continue', { step: String(generation.pausedEndStep), total: String(generation.steps) })}
    {:else if generation.resumeAppliesToMode && generation.isPaused && generation.pausedEditArmed && generation.mode === "inpainting"}
      {locale.t('generation.pause.continue_edit', { step: String(generation.pausedEndStep), total: String(generation.steps) })}
    {:else if orderedWildcardRunCount > 1}
      {locale.t('generation.generate_ordered', { count: orderedWildcardRunCount })}
    {:else}
      {locale.t('generation.generate')}
    {/if}
    {#if hasBlockers && !autoStartPending}
      <span class="ml-1.5 inline-flex h-4 min-w-4 items-center justify-center rounded-full bg-amber-500/25 px-1 align-middle text-[10px] font-bold text-amber-200">
        {blockerReport.blockers.length}
      </span>
    {/if}
    {#if anlasEstimate !== null}
      <span class="ml-2 rounded-md bg-black/15 px-1.5 py-0.5 align-middle text-[11px] font-semibold" title={locale.t('generation.novelai.cost_tip')}>
        {locale.t('generation.novelai.cost_badge', { anlas: anlasEstimate })}
      </span>
    {:else if comfyVideoCostBadge !== null}
      <span class="ml-2 rounded-md bg-black/15 px-1.5 py-0.5 align-middle text-[11px] font-semibold" title={locale.t('generation.video.comfy_cost_tip')}>
        {comfyVideoCostBadge}
      </span>
    {:else if comfyImageCostBadge !== null}
      <span class="ml-2 rounded-md bg-black/15 px-1.5 py-0.5 align-middle text-[11px] font-semibold" title={locale.t('generation.comfy_partner.cost_tip')}>
        {comfyImageCostBadge}
      </span>
    {/if}
  </button>

  {#if progress.queueCount > 0}
    <button
      bind:this={queueButtonEl}
      type="button"
      onclick={() => queue.togglePanel()}
      title={locale.t("queue.panel.title")}
      aria-label={locale.t("queue.panel.title")}
      aria-expanded={queue.panelOpen}
      class="{compact ? 'py-3' : 'h-11'} px-3 rounded-xl font-semibold text-sm bg-neutral-800 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors relative"
    >
      <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/><line x1="8" y1="18" x2="21" y2="18"/>
        <line x1="3" y1="6" x2="3.01" y2="6"/><line x1="3" y1="12" x2="3.01" y2="12"/><line x1="3" y1="18" x2="3.01" y2="18"/>
      </svg>
      {#if progress.queueCount > 1}
        <span class="absolute -top-1.5 -right-1.5 min-w-4 h-4 rounded-full bg-indigo-600 text-[9px] font-bold text-white flex items-center justify-center px-0.5 pointer-events-none">
          {progress.queueCount}
        </span>
      {/if}
    </button>
  {/if}

  {#if compact}
    {#if progress.isGenerating || repeatRunning}
      <button
        onclick={handleCancelCurrent}
        oncontextmenu={handleCancelAll}
        class="{compact ? 'px-3.5' : 'px-5'} py-3 rounded-xl font-semibold text-sm bg-red-700 hover:bg-red-600 text-white transition-colors"
        title={locale.t('generation.cancel_hint')}
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
          <line x1="18" y1="6" x2="6" y2="18"></line>
          <line x1="6" y1="6" x2="18" y2="18"></line>
        </svg>
      </button>
    {:else}
      <button
        disabled
        title={locale.t('generation.cancel_hint')}
        class="{compact ? 'px-3.5' : 'px-5'} py-3 rounded-xl font-semibold text-sm bg-neutral-800 text-neutral-600 cursor-not-allowed transition-colors"
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
          <line x1="18" y1="6" x2="6" y2="18"></line>
          <line x1="6" y1="6" x2="18" y2="18"></line>
        </svg>
      </button>
    {/if}
  {/if}
</div>

<QueuePanel anchorEl={queueButtonEl} />

{#if blockerPopoverOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-50"
    onmousedown={(e) => { if (e.target === e.currentTarget) blockerPopoverOpen = false; }}
  >
    <div
      style={blockerPopoverStyle}
      role="dialog"
      aria-label={locale.t('generation.blocker.title')}
      class="fixed rounded-xl border border-neutral-700 bg-neutral-900 p-3 shadow-2xl text-xs text-neutral-200 space-y-2"
    >
      <div class="flex items-center justify-between gap-2 border-b border-neutral-800 pb-1.5">
        <span class="font-semibold text-amber-300">{locale.t('generation.blocker.title')}</span>
        <button
          type="button"
          onclick={() => { blockerPopoverOpen = false; }}
          class="rounded px-1 text-neutral-400 hover:bg-neutral-800 hover:text-neutral-100"
          aria-label={locale.t('common.close')}
        >
          ×
        </button>
      </div>

      <ul class="space-y-2">
        {#each blockerReport.blockers as b (blockerKey(b))}
          <li class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-2 space-y-1.5">
            <div class="text-neutral-200">{blockerMessage(b)}</div>
            {#if b.id === "comfyui_disconnected" && canAutoStartLocal}
              <div class="flex items-center gap-2">
                {#if autoStartPending}
                  <span class="text-[11px] text-amber-300 flex items-center gap-1.5">
                    <span class="inline-block h-3 w-3 animate-spin rounded-full border border-amber-300 border-t-transparent"></span>
                    {locale.t('generation.blocker.starting_comfyui')}
                  </span>
                  <button
                    type="button"
                    onclick={cancelAutoStartComfyui}
                    class="ml-auto rounded bg-neutral-800 px-2 py-1 text-[11px] text-neutral-200 hover:bg-neutral-700"
                  >
                    {locale.t('common.cancel')}
                  </button>
                {:else}
                  <button
                    type="button"
                    onclick={() => { void handleStartComfyuiAndGenerate(); }}
                    class="rounded bg-indigo-600 px-2.5 py-1 text-[11px] font-medium text-white transition-colors hover:bg-indigo-500"
                  >
                    {locale.t('generation.blocker.start_and_generate')}
                  </button>
                {/if}
              </div>
            {:else if b.download && !models.remote}
              <button
                type="button"
                disabled={downloadingBlockerKey !== null}
                onclick={() => { void handleDownloadBlockerFile(b); }}
                class="rounded bg-indigo-600 px-2.5 py-1 text-[11px] font-medium text-white transition-colors hover:bg-indigo-500 disabled:opacity-50"
              >
                {downloadingBlockerKey === blockerKey(b)
                  ? locale.t('generation.blocker.downloading')
                  : locale.t('generation.blocker.download')}
              </button>
            {/if}
          </li>
        {/each}
      </ul>

      {#if blockerActionError}
        <div class="rounded border border-red-500/30 bg-red-950/30 px-2 py-1 text-[11px] text-red-300">
          {blockerActionError}
        </div>
      {/if}
    </div>
  </div>
{/if}

{#if generation.isPaused && !generation.isNovelAi && !generation.isComfyPartner}
  <div class="mt-2 rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-[11px] text-amber-200">
    <p class="font-medium">
      {locale.t('generation.pause.banner', { step: String(generation.pausedEndStep), total: String(generation.steps) })}
    </p>
    <p class="mt-0.5 text-amber-200/70">{locale.t('generation.pause.locked_hint')}</p>
    <p class="mt-0.5 text-amber-200/70">{locale.t('generation.pause.retry_hint')}</p>
    {#if generation.pausedEditArmed && generation.mode === "inpainting"}
      <p class="mt-0.5 text-amber-100">{locale.t('generation.pause.edit_hint')}</p>
    {/if}
    <div class="mt-1 flex flex-wrap gap-3">
      {#if !(generation.pausedEditArmed && generation.mode === "inpainting")}
        <button
          type="button"
          onclick={handleEditPausedImage}
          class="underline underline-offset-2 hover:text-white transition-colors"
          title={locale.t('generation.pause.edit_tip')}
        >
          {locale.t('generation.pause.edit')}
        </button>
      {/if}
      <button
        type="button"
        onclick={() => generation.discardPausedRun()}
        class="underline underline-offset-2 hover:text-white transition-colors"
        title={locale.t('generation.pause.discard_tip')}
      >
        {locale.t('generation.pause.discard')}
      </button>
    </div>
  </div>
{/if}

{#if duplicateWarning}
  <p class="text-xs text-amber-300 text-center mt-1">{locale.t('generation.duplicate_warning')}</p>
{/if}

{#if errorMsg}
  <p class="text-xs text-red-400 text-center mt-1">{errorMsg}</p>
{/if}
