<script lang="ts">
  import { portal } from "./lib/utils/portal.js";
  import Spinner from "./lib/components/ui/Spinner.svelte";
  import BgRemovalBanner from "./lib/components/ui/BgRemovalBanner.svelte";
  import DepthMapBanner from "./lib/components/ui/DepthMapBanner.svelte";
  import WorkspaceRecoveryBanner from "./lib/components/ui/WorkspaceRecoveryBanner.svelte";
  import { onMount, onDestroy, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import {
    CHECKERBOARD_CLASS,
    detectImageAlpha,
    isMingLayerFamily,
    isMingLayerImage,
    isTransparentImage,
    mingLayerBadgeInfo,
  } from "./lib/utils/transparentBackdrop.js";
  import { ipcInvoke, ipcListen, isTauri, isBrowserMode, startHeartbeat, getAuthToken, setAuthToken, setAuthUser, authHeaders, wasRememberMe } from "./lib/utils/ipc.js";
  import { setActiveTargetWorkerId } from "./lib/utils/api.js";
  import { useMobileLayout } from "./lib/utils/device.js";
  import { architectures } from "./lib/stores/architectures.svelte.js";
  import SetupWizard from "./lib/components/setup/SetupWizard.svelte";
  import MobileApp from "./lib/components/mobile/MobileApp.svelte";
  import GenerationPage from "./lib/components/generation/GenerationPage.svelte";
  import MusicPage from "./lib/components/music/MusicPage.svelte";
  import Model3DPage from "./lib/components/model3d/Model3DPage.svelte";
  import ScenePage from "./lib/components/scene/ScenePage.svelte";
  import ComicPage from "./lib/components/comic/ComicPage.svelte";
  import MusicBottomPlayer from "./lib/components/music/MusicBottomPlayer.svelte";
  import SettingsPage from "./lib/components/settings/SettingsPage.svelte";
  import GalleryPage from "./lib/components/gallery/GalleryPage.svelte";
  import CompareViewer from "./lib/components/gallery/CompareViewer.svelte";
  import ModelHubPage from "./lib/components/modelhub/ModelHubPage.svelte";
  import TaggerPage from "./lib/components/tagger/TaggerPage.svelte";
  import { tagger } from "./lib/stores/tagger.svelte.js";
  import { ArtistGalleryPage } from "./lib/artist-gallery/index.js";
  import { connection } from "./lib/stores/connection.svelte.js";
  import { startup } from "./lib/stores/startup.svelte.js";
  import { progress } from "./lib/stores/progress.svelte.js";
  import { idle } from "./lib/stores/idle.svelte.js";
  import { gallery, isVideoImage, GALLERY_MAX_RATING } from "./lib/stores/gallery.svelte.js";
  import { semantic } from "./lib/stores/semantic.svelte.js";
  import { bgRemoval } from "./lib/stores/bgRemoval.svelte.js";
  import { depthMap } from "./lib/stores/depthMap.svelte.js";
  import { directorTools, directorToolsAvailable } from "./lib/stores/directorTools.svelte.js";
  import {
    naiImageEnhance,
    naiImageEnhanceAvailable,
    naiPostProcessModalAvailable,
  } from "./lib/stores/naiImageEnhance.svelte.js";
  import { models } from "./lib/stores/models.svelte.js";
  import { novelai } from "./lib/stores/novelai.svelte.js";
  import { comfyCredits } from "./lib/stores/comfyCredits.svelte.js";
  import { needsKrea2RefusalLora } from "./lib/utils/krea2Encoder.js";
  import { notifyKrea2RefusalLoraMissing } from "./lib/utils/krea2UncensoredSetup.js";
  import { BETA57_SCHEDULER } from "./lib/utils/samplingRecommendation.js";
  import { uploadImageBytes, getConfig, updateConfig, readImageMetadata, getQueue, recoverPromptOutputs, readTempImage, setUiResting, takePendingDeepLink } from "./lib/utils/api.js";
  import { formatDeepLinkArtistToken, parseArtistDeepLink } from "./lib/utils/deepLink.js";
  import {
    loadOutputImageForGenerationInput,
    uploadOutputImageForGenerationInput,
    sendImageToVideoFrame,
    addImageToVideoReference,
    videoReferenceSlotsFree,
    addOutputImageAsPreciseReference,
    useOutputImageAsControl,
    useImageUrlAsControl,
  } from "./lib/utils/galleryActions.js";
  import { fileToNovelAiBase64 } from "./lib/utils/novelaiImage.js";
  import {
    NAI_REF_STYLE,
    NOVELAI_MAX_DIRECTOR_REFERENCES,
    isNovelAiModel,
  } from "./lib/utils/novelaiModels.js";
  import { H3_MAX_REF_IMAGES } from "./lib/utils/videoParams.js";
  import {
    NOVELAI_ENHANCE_UPSCALE_METHOD,
    UPSCALE_ACTION,
    resolveEnhanceDenoise,
  } from "./lib/utils/novelaiEnhance.js";
  import { prepareOutputImageForEditMode } from "./lib/utils/editImagePreparation.js";
  import { shouldSuppressRegionalChainGallerySave, clearRegionalChainGallerySuppress } from "./lib/utils/regionalChainGallery.js";
  import { createDefaultNovelAiSettings, generation } from "./lib/stores/generation.svelte.js";
  import { wildcards } from "./lib/stores/wildcards.svelte.js";
  import { generationTabs } from "./lib/stores/generationTabs.svelte.js";
  import { enhanceChat } from "./lib/stores/enhanceChat.svelte.js";
  import { enhancerSessions } from "./lib/stores/enhancerSessions.svelte.js";
  import GenerationTabStrip from "./lib/components/generation/GenerationTabStrip.svelte";
  import { music } from "./lib/stores/music.svelte.js";
  import { model3d } from "./lib/stores/model3d.svelte.js";
  import { musicCover } from "./lib/stores/musicCover.svelte.js";
  import { stopScorePreview } from "./lib/utils/musicPreview.js";
  $effect(() => { const id = musicCover.nativeJob?.prompt_id; if (id) untrack(() => music.rememberPrompt(id)); });
  $effect(() => { if (music.playing) untrack(stopScorePreview); });
  import { autocomplete } from "./lib/stores/autocomplete.svelte.js";
  import { loraKeywords } from "./lib/stores/loraKeywords.svelte.js";
  import { canvas } from "./lib/stores/canvas.svelte.js";
  import { accessibility } from "./lib/stores/accessibility.svelte.js";
  import { locale } from "./lib/stores/locale.svelte.js";
  import { prefsSync } from "./lib/stores/prefsSync.svelte.js";
  import type { ExtensionActionPayload, GenerationMode, GenerationParams, OutputImage, InterrogationResult } from "./lib/types/index.js";
  import UpdateNotification from "./lib/components/updater/UpdateNotification.svelte";
  import WhatsNewModal from "./lib/components/updater/WhatsNewModal.svelte";
  import ComfyUiVersionBadge from "./lib/components/updater/ComfyUiVersionBadge.svelte";
  import { comfyuiUpdate } from "./lib/stores/comfyuiUpdate.svelte.js";
  import { whatsNew } from "./lib/stores/whatsNew.svelte.js";
  import DownloadBanner from "./lib/components/downloads/DownloadBanner.svelte";
  import { downloads } from "./lib/stores/downloads.svelte.js";
  import { compare } from "./lib/stores/compare.svelte.js";
  import { artistInsert } from "./lib/stores/artistInsert.svelte.js";
  import { characterInsert } from "./lib/stores/characterInsert.svelte.js";
  import CharacterInsertModal from "./lib/animadex/components/CharacterInsertModal.svelte";
  import type { AnimadexCharacter } from "./lib/animadex/types.js";
  import { styles as stylesStore, resizeImageToDataUrl } from "./lib/stores/styles.svelte.js";
  import { promptAssistant } from "./lib/stores/promptAssistant.svelte.js";
  import { notifications } from "./lib/stores/notifications.svelte.js";
  import NotificationBell from "./lib/components/ui/NotificationBell.svelte";
  import TerminalLog from "./lib/components/ui/TerminalLog.svelte";
  import { terminalLog } from "./lib/stores/terminalLog.svelte.js";
  import { formatExecutionErrorSummary } from "./lib/utils/terminalLog.js";
  import ShortcutCheatSheetModal from "./lib/components/ui/ShortcutCheatSheetModal.svelte";
  import { shortcuts } from "./lib/stores/shortcuts.svelte.js";
  import { formatCombo, isTypingTarget } from "./lib/utils/shortcuts.js";
  import logoUrl from "./lib/assets/logo.png";
  import { applyTheme, getActiveThemeLogoUrl, onThemeApplied } from "./lib/utils/theme.js";
  import { installRangeProgressSync } from "./lib/utils/rangeProgress.js";
  import { serializeSegmentTags } from "./lib/utils/promptSegmentDetail.js";

  import { lazyThumbnail } from "./lib/utils/lazyThumbnail.js";
  import ContextMenu from "./lib/components/ui/ContextMenu.svelte";
  import type { ContextMenuItem } from "./lib/components/ui/ContextMenu.svelte";
  import VideoPlayer from "./lib/components/video/VideoPlayer.svelte";
  import InterrogateModal from "./lib/components/generation/InterrogateModal.svelte";
  import ExternalComfyModal from "./lib/components/ExternalComfyModal.svelte";
  import PhotopeaEditor from "./lib/components/PhotopeaEditor.svelte";
  import ImageEditor from "./lib/components/editor/ImageEditor.svelte";
  import { imageEditor } from "./lib/stores/imageEditor.svelte.js";
  import { errorModal } from "./lib/stores/errorModal.svelte.js";
  import CommandPaletteModal from "./lib/components/ui/CommandPaletteModal.svelte";
  import GlobalErrorModal from "./lib/components/errors/GlobalErrorModal.svelte";
  import EnhanceChatModal from "./lib/components/generation/EnhanceChatModal.svelte";
  import PromptAssistantSetupModal from "./lib/components/generation/PromptAssistantSetupModal.svelte";
  import DirectorToolsModal from "./lib/components/generation/DirectorToolsModal.svelte";
  import NaiImageEnhanceModal from "./lib/components/generation/NaiImageEnhanceModal.svelte";
  import StyleCreatorLightbox from "./lib/components/generation/StyleCreatorLightbox.svelte";
  import NovelAiPositionModal from "./lib/components/generation/NovelAiPositionModal.svelte";
  import StyleEditor from "./lib/components/generation/StyleEditor.svelte";
  import StyleThumbnailLightbox from "./lib/components/generation/StyleThumbnailLightbox.svelte";
  import PresetEditor from "./lib/components/generation/PresetEditor.svelte";
  import ModelCategoriesModal from "./lib/components/generation/ModelCategoriesModal.svelte";
  import { modelCategories } from "./lib/stores/modelCategories.svelte.js";
  import { styleEditors } from "./lib/stores/styleEditors.svelte.js";
  import ReportErrorModal from "./lib/components/errors/ReportErrorModal.svelte";
  import ErrorGallery from "./lib/components/errors/ErrorGallery.svelte";
  import type { FriendlyError } from "./lib/errors/types.js";
  import {
    interrogateGalleryImage,
    interrogateImage,
    interrogateImagePath,
    interrogateClipboard,
    readClipboardImageSafe,
    saveModelSidecarThumbnail,
    installCustomNode,
    loadGalleryImageDisplay,
    concatGalleryVideos,
  } from "./lib/utils/api.js";
  import {
    ARTIST_PREVIEW_RECIPE,
    NOVELAI_ARTIST_PREVIEW_RECIPE,
    artistPreviewPrompt,
    missingRecipeModels,
    novelAiArtistPreviewPrompt,
    resolveArtistPreviewBackend,
  } from "./lib/artist-gallery/previewRecipe.js";
  import type {
    ArtistPreviewBackend,
    ArtistPreviewStatus,
    ArtistPreviewVariant,
  } from "./lib/artist-gallery/previewRecipe.js";
  import { artistLocalPreviews } from "./lib/stores/artistLocalPreviews.svelte.js";
  import { savedCharacters } from "./lib/stores/savedCharacters.svelte.js";
  import { applyCharacterGeneratedReference, applyCharacterPortrait } from "./lib/utils/characterPortrait.js";
  import { styleCreator } from "./lib/stores/styleCreator.svelte.js";
  import { animeScene } from "./lib/stores/animeScene.svelte.js";
  import { submitGeneration } from "./lib/utils/generationSubmit.js";
  import InterrogateQuickModal from "./lib/components/generation/InterrogateQuickModal.svelte";
  import ExtensionImportModal from "./lib/components/ui/ExtensionImportModal.svelte";
  import {
    dispatchExtensionImageTarget,
    handleExtensionAction,
    type ExtensionPickerRequest,
    type ExtensionPrimaryPage,
  } from "./lib/utils/extensionBridge.js";
  import type { ExtensionImageTarget } from "./lib/utils/extensionBridgeLogic.js";
  import {
    fetchModelPreviewImageBytes,
    uploadModelPreviewImage,
    type ModelPreviewActionDetail,
  } from "./lib/utils/modelPreviewImage.js";
  import {
    checkStyleTransferNodesReady,
  } from "./lib/utils/styleTransferNodes.js";
  import { classifyGenerationError } from "./lib/utils/generationErrors.js";
  import { formatGenerationTime } from "./lib/utils/localeFormat.js";
  import { notifyOs, isWindowUnfocused } from "./lib/utils/osNotify.js";
  import { playFinishChime } from "./lib/utils/finishChime.js";
  import {
    BLOCK_FIELDS,
    DEFAULT_FIELD_ORDER,
    EMPTY_PREFS,
    formatLoraWeight,
    loraDisplayName,
    moveField,
    orderFields,
    parseLoraField,
    sanitizePrefs,
    toggleField,
    visibleFields,
    type ImageInfoPrefs,
  } from "./lib/utils/imageInfoFields.js";
  import {
    parseComfyServerError,
    summarizeStartupError,
    type ComfyServerErrorPayload,
  } from "./lib/utils/comfyStartup.js";

  const appVersion = __APP_VERSION__ ?? "dev";
  const COMFYUI_OUTDATED_NOTIF_TITLE = "notifications.comfyui_outdated.title";
  // The NovelAI face pass never fails a generation (the base image is already
  // paid for), so several distinct backend reasons collapse onto the handful
  // of things a user can actually do something about.
  const NAI_FACE_PASS_BODIES: Record<string, string> = {
    no_faces: "no_faces",
    nothing_painted: "nothing_painted",
    transparency: "transparency",
    batch: "batch",
    run_failed: "run_failed",
    request_rejected: "run_failed",
    generate_failed: "generate_failed",
    empty_result: "generate_failed",
    readback_failed: "generate_failed",
  };
  // The local upscale/refine pass after a NovelAI image falls back the same
  // way, delivering the image without it.
  const NAI_LOCAL_PASS_BODIES: Record<string, string> = {
    transparency: "transparency",
    batch: "batch",
    missing_model: "missing_model",
    run_failed: "run_failed",
  };
  const NAI_ENHANCE_PASS_BODIES: Record<string, string> = {
    insufficient_anlas: "insufficient_anlas",
    run_failed: "run_failed",
  };
  const NAI_OUTPAINT_UPSCALE_BODIES: Record<string, string> = {
    batch: "batch",
    run_failed: "run_failed",
  };
  const NAI_CHAR_PR_PASS_BODIES: Record<string, string> = {
    no_characters: "no_characters",
    few_characters: "few_characters",
    needs_coords: "needs_coords",
    detector_failed: "detector_failed",
    nothing_painted: "nothing_painted",
    transparency: "transparency",
    batch: "batch",
    run_failed: "run_failed",
    request_rejected: "run_failed",
    generate_failed: "generate_failed",
    empty_result: "generate_failed",
    readback_failed: "generate_failed",
  };

  /**
   * Refresh the installed-vs-pinned ComfyUI version and, if it is still behind,
   * leave a notification behind. Reached after the startup auto-update has had
   * its turn, so this only fires for the cases that pass cannot cover: manual
   * start, a failed update, or browser mode.
   *
   * `comfyuiUpdate.updateAvailable` is already false in browser mode — hosted
   * deployments ship ComfyUI baked into the Docker image and update by pulling
   * a newer one, so an "outdated" notification there would be a dead end with
   * no update button. The sidebar badge still shows the fetched version.
   */
  async function checkComfyuiVersion() {
    await comfyuiUpdate.refresh();
    if (!comfyuiUpdate.updateAvailable) return;
    const alreadyNotified = notifications.notifications.some(
      (n) => n.local && n.i18n && n.title === COMFYUI_OUTDATED_NOTIF_TITLE && !n.read,
    );
    if (alreadyNotified) return;
    notifications.addLocalNotification({
      i18n: true,
      title: COMFYUI_OUTDATED_NOTIF_TITLE,
      body: "notifications.comfyui_outdated.body",
      params: {
        installed: comfyuiUpdate.installed ?? locale.t("settings.performance.comfyui_unknown"),
        target: comfyuiUpdate.target,
      },
      kind: "warning",
    });
  }

  // The dyslexia-friendly font follows the accessibility setting, which a
  // save from the other mode (desktop or browser) can change too.
  $effect(() => {
    document.documentElement.classList.toggle("dyslexic-font", accessibility.dyslexicFont);
  });

  // The 3D page is experimental and can be turned off in Settings while it is open.
  $effect(() => {
    if (!model3d.enabled && currentPage === "model3d") currentPage = "generate";
  });

  // Rest the UI while nobody is using it and nothing is generating: CSS
  // animations pause (app.css .app-resting) and the desktop WebView trims its
  // memory. The first input wakes everything again.
  $effect(() => {
    const resting = idle.resting && !progress.isGenerating;
    document.documentElement.classList.toggle("app-resting", resting);
    void setUiResting(resting);
  });

  // Each generation tab keeps its own last output: switching tabs swaps the
  // preview to that tab's image, and closed tabs drop theirs.
  $effect(() => {
    const activeId = generationTabs.activeId;
    const openIds = generationTabs.tabs.map((tab) => tab.id);
    untrack(() => progress.syncTabs(activeId, openIds, generation.mode));
  });

  // Each generation tab keeps its own Enhance chat conversation and draft.
  $effect(() => {
    if (!generationTabs.loaded) return;
    const activeId = generationTabs.activeId;
    const openIds = generationTabs.tabs.map((tab) => tab.id);
    untrack(() => {
      enhancerSessions.syncTabs(activeId, openIds);
      enhanceChat.syncTabs(activeId, openIds);
    });
  });

  // Re-check what the picked VAE and text encoder files really are whenever a
  // pick changes, so the model panel can flag e.g. a text encoder chosen as VAE.
  $effect(() => {
    void generation.vae;
    void generation.clipModel;
    void generation.useSplitModel;
    untrack(() => void generation.checkComponentKinds());
  });

  // Users who set up Krea 2 uncensored mode before the refusal-reduction LoRA
  // joined it have the encoder but not the LoRA: tell them once. Waits for a
  // loaded inventory so an empty list never reads as "LoRA missing".
  $effect(() => {
    if (models.remote || models.loading || !Object.keys(models.serverModels).length) return;
    if (needsKrea2RefusalLora(models.textEncoders, models.loras)) untrack(notifyKrea2RefusalLoraMissing);
  });

  const visionSimClass = $derived(
    accessibility.visionSimulatorMode === "none"
      ? ""
      : `sim-${accessibility.visionSimulatorMode}`
  );

  let lastProgressEventAt = 0;
  let latestPreviewSeq = 0;

  /** Images received via WebSocket during generation, keyed by prompt_id. */
  let pendingOutputImages = new Map<string, Array<{ blob: Blob; url: string; tempFilename?: string; displayTempFilename?: string; width?: number; height?: number }>>();
  /** In-flight output_image fetch promises per prompt_id (for SSE race-condition avoidance). */
  let pendingOutputFetches = new Map<string, Promise<void>[]>();
  /** Wait for pending fetches with a hard time limit to prevent hanging.
   *  Sized to leave room for fetchTempImageWithRetry's backoff (~5.6s) plus the
   *  transfer of a large upscaled/16-bit refined image over a slow remote link. */
  const FETCH_TIMEOUT_MS = 45_000;
  const GENERATION_DONE_TOAST_VISIBLE_MS = 6_000;
  const GENERATION_DONE_TOAST_EXIT_MS = 220;
  type PrimaryPage = "generate" | "music" | "model3d" | "scene" | "comic" | "gallery" | "tagger" | "modelhub" | "artists" | "characters" | "settings";
  type GenerationDoneToast = {
    id: number;
    imageUrl: string;
    leaving: boolean;
  };
  async function awaitFetchesWithTimeout(fetches: Promise<void>[], promptId?: string): Promise<void> {
    let timedOut = false;
    const timeout = new Promise<void>((resolve) =>
      setTimeout(() => { timedOut = true; resolve(); }, FETCH_TIMEOUT_MS)
    );
    await Promise.race([Promise.allSettled(fetches), timeout]);
    if (timedOut) {
      console.warn(
        `[awaitFetchesWithTimeout] output image fetch timed out after ${FETCH_TIMEOUT_MS}ms` +
        (promptId ? ` for prompt ${promptId}` : ""),
      );
    }
  }
  /** Fetch a `_temp_image` URL, retrying a few times with exponential backoff.
   *  A transient failure here (e.g. a 401 while the LAN session token refreshes,
   *  or a slow remote link) would otherwise drop the final output image and
   *  leave the blurry progress preview stuck as the displayed result. The
   *  refined/upscaled image is the largest payload the app ever fetches, so it
   *  is the most likely to need more than one attempt before we give up. */
  async function fetchTempImageWithRetry(url: string, attempts = 4): Promise<Response> {
    let lastResp: Response | null = null;
    for (let i = 0; i < attempts; i++) {
      if (i > 0) {
        // Backoff: 0.8s, 1.6s, 3.2s.
        await new Promise((resolve) => setTimeout(resolve, 800 * 2 ** (i - 1)));
      }
      try {
        const resp = await fetch(url, { headers: authHeaders() });
        if (resp.ok) return resp;
        lastResp = resp;
      } catch {
        // network error — retry
      }
    }
    return lastResp ?? new Response(null, { status: 599, statusText: "fetch failed" });
  }
  let reconcileIntervalId: ReturnType<typeof setInterval> | null = null;
  let sseReconnectHandler: (() => void) | null = null;
  let modelPreviewActionHandler: ((event: Event) => void) | null = null;
  let generationDoneToastTimer: ReturnType<typeof setTimeout> | null = null;
  let generationDoneToastClearTimer: ReturnType<typeof setTimeout> | null = null;
  let generationDoneToastSeq = 0;
  /** Timestamp of the most recent SSE event per prompt — prevents false reconciliation. */
  let promptLastActivity = new Map<string, number>();

  // Lightbox zoom state — only scale needs reactivity (used in template conditionals)
  let lbScale = 1;
  let lbOffsetX = 0;
  let lbOffsetY = 0;
  let lbPanning = $state(false);
  // Pan tracking — plain variables, no reactivity needed
  let lbPanStartX = 0;
  let lbPanStartY = 0;
  let lbPanStartOffsetX = 0;
  let lbPanStartOffsetY = 0;
  let lbImgEl = $state<HTMLImageElement | null>(null);
  let lbRafId = 0;

  function applyLightboxTransform(smooth = false) {
    if (!lbImgEl) return;
    lbImgEl.style.transition = smooth ? 'transform 0.12s ease' : 'none';
    lbImgEl.style.transform = `translate(${lbOffsetX}px, ${lbOffsetY}px) scale(${lbScale})`;
  }

  function resetLightboxZoom() {
    lbScale = 1;
    lbOffsetX = 0;
    lbOffsetY = 0;
    lbPanning = false;
    applyLightboxTransform(true);
  }

  function startLightboxPan(e: MouseEvent) {
    if (e.button !== 0 && e.button !== 1) return;
    lbPanning = true;
    lbPanStartX = e.clientX;
    lbPanStartY = e.clientY;
    lbPanStartOffsetX = lbOffsetX;
    lbPanStartOffsetY = lbOffsetY;
    if (lbImgEl) lbImgEl.style.transition = 'none';
    e.preventDefault();
  }

  function updateLightboxPan(e: MouseEvent) {
    if (!lbPanning) return;
    e.preventDefault();
    lbOffsetX = lbPanStartOffsetX + (e.clientX - lbPanStartX);
    lbOffsetY = lbPanStartOffsetY + (e.clientY - lbPanStartY);
    if (!lbRafId) {
      lbRafId = requestAnimationFrame(() => {
        lbRafId = 0;
        applyLightboxTransform();
      });
    }
  }

  function stopLightboxPan() {
    lbPanning = false;
    if (lbRafId) {
      cancelAnimationFrame(lbRafId);
      lbRafId = 0;
    }
    applyLightboxTransform();
  }

  function zoomLightboxAtCursor(e: WheelEvent) {
    e.preventDefault();
    const img = e.currentTarget as HTMLImageElement;
    const rect = img.getBoundingClientRect();
    // Cursor position relative to the transformed image center
    const cx = rect.left + rect.width / 2;
    const cy = rect.top + rect.height / 2;
    // Cursor offset from center in screen pixels
    const dx = e.clientX - cx;
    const dy = e.clientY - cy;

    const nextScale = Math.min(10, Math.max(0.5, lbScale * (e.deltaY > 0 ? 0.9 : 1.1)));
    if (nextScale === lbScale) return;

    const ratio = 1 - nextScale / lbScale;
    lbOffsetX += dx * ratio;
    lbOffsetY += dy * ratio;
    lbScale = nextScale;

    if (lbScale <= 1) {
      lbOffsetX = 0;
      lbOffsetY = 0;
    }
    applyLightboxTransform();
  }

  function focusOnMount(node: HTMLElement) {
    node.focus();
  }

  // Reset zoom when lightbox opens (only on transition to open)
  let lbWasOpen = false;
  $effect(() => {
    const isOpen = gallery.lightboxOpen;
    if (isOpen && !lbWasOpen) resetLightboxZoom();
    lbWasOpen = isOpen;
  });

  // Cross-store bridge (stores must not import each other; see CLAUDE.md):
  // keep the autocomplete builtin tag set in sync with the active model family.
  // notifyModelChanged is idempotent, so redundant runs are harmless. This
  // supersedes the imperative calls generation used to make into autocomplete.
  $effect(() => {
    autocomplete.notifyModelChanged(
      generation.isAnima || generation.isWan || generation.isQwen,
    );
  });

  // Feed the enabled LoRAs to the keyword store so prompt autocomplete can
  // suggest their trigger words first. setActive ignores unchanged lists, so
  // strength edits (which also reassign generation.loras) cost nothing.
  $effect(() => {
    const names =
      autocomplete.enabled && autocomplete.loraKeywordsEnabled
        ? generation.loras.filter((l) => l.enabled && l.name).map((l) => l.name)
        : [];
    untrack(() => loraKeywords.setActive(names));
  });

  // beta57 comes from the RES4LYF node pack. A saved beta57 scheduler on an
  // install without it (pack removed, or settings synced from another machine)
  // would fail ComfyUI's validation, so fall back once the scheduler list loads.
  $effect(() => {
    if (models.schedulers.length === 0 || generation.scheduler !== BETA57_SCHEDULER) return;
    if (!generation.beta57Available) untrack(() => generation.setBeta57Scheduler(false));
  });

  // Model family/spec detection lives here rather than in ModelSelector, which
  // is unmounted while the Model panel is collapsed. Quality-tag injection keys
  // off generation.modelFamily, so detection has to run panel state aside.
  $effect(() => {
    const checkpoint = generation.checkpoint;
    const diffusionModel = generation.diffusionModel;
    const useSplitModel = generation.useSplitModel;
    // Physical folder when detection reclassified the model (e.g. a Flux unet
    // sitting in checkpoints/); null when the file is where it belongs.
    const sourceCategory = generation.modelSourceCategory;
    // Track connection & model list updates so detection retries once ComfyUI
    // finishes starting/connecting if the initial lookup occurred too early, and
    // re-run when a manual override is cleared. No-op once `modelFamily !== "unknown"`.
    void connection.connected;
    void models.checkpoints;
    void models.diffusionModels;
    void generation.modelFamilyOverrides;

    if (useSplitModel && diffusionModel) {
      void generation.fetchAndApplyModelMetadata(
        sourceCategory ?? "diffusion_models",
        diffusionModel,
      );
    } else if (checkpoint) {
      void generation.fetchAndApplyModelMetadata(sourceCategory ?? "checkpoints", checkpoint);
    } else {
      generation.clearModelMetadata();
    }
  });

  // Document-level keyboard handler for lightbox (fallback for browser focus issues).
  // The compare viewer sits on top of the lightbox and owns Escape/arrows while
  // it is open, so stand down rather than closing the lightbox underneath it.
  // The enhance and Director Tools modals stack on the lightbox the same way
  // and own Escape while open; this document handler would otherwise run first
  // (document before window) and close the lightbox underneath the modal.
  // The Style Creator lightbox is a full-screen overlay of the same kind.
  $effect(() => {
    if (
      !gallery.lightboxOpen ||
      gallery.compareOpen ||
      naiImageEnhance.isOpen ||
      directorTools.isOpen ||
      styleCreator.viewerOpen
    )
      return;
    const handler = (e: KeyboardEvent) => {
      if (e.defaultPrevented || document.querySelector("[data-modal-open]")) return;
      if (shortcuts.matches("lightbox.close", e)) {
        e.preventDefault();
        gallery.closeLightbox();
        return;
      }
      const target = e.target as HTMLElement | null;
      if (isTypingTarget(target) || target?.closest("[data-video-player]")) return;
      if (shortcuts.matches("lightbox.prev", e)) {
        e.preventDefault();
        navigateLightbox("prev");
        return;
      }
      if (shortcuts.matches("lightbox.next", e)) {
        e.preventDefault();
        navigateLightbox("next");
        return;
      }
      rateFromKeyboard(e);
    };
    document.addEventListener("keydown", handler);
    return () => document.removeEventListener("keydown", handler);
  });

  let requestedSettingsTab = $state<{ key: string; seq: number } | null>(null);

  function openShortcutsSettings() {
    shortcuts.closeCheatSheet();
    try {
      localStorage.setItem("mooshieui.settings.activeCategory.v1", "shortcuts");
    } catch {
      /* ignore */
    }
    requestedSettingsTab = { key: "shortcuts", seq: (requestedSettingsTab?.seq ?? 0) + 1 };
    currentPage = "settings";
  }

  function closeAllOverlaysForPalette() {
    if (gallery.lightboxOpen) gallery.closeLightbox();
    if (gallery.compareOpen) gallery.closeCompare();
    shortcuts.closeCheatSheet();
    terminalLog.close();
    semantic.closeImageMap();
    promptAssistant.closeSetupModal();
    artistInsert.dismiss();
    characterInsert.dismiss();
    modelCategories.closeModal();
    styleEditors.closeStyle();
    styleEditors.closePreset();
    imageEditor.close();
    enhanceChat.close();
    directorTools.dismiss();
    naiImageEnhance.dismiss();
    styleCreator.closeViewer();
    errorModal.close();
    if (whatsNew.open) whatsNew.dismiss(appVersion);
    externalComfyOpen = false;
    photopeaOpen = false;
    showInterrogateQuickModal = false;
    if (showInterrogateModal) {
      showInterrogateModal = false;
      interrogateResult = null;
      interrogateSourceImage = null;
      setInterrogatePreview(null);
      interrogateError = null;
    }
    showBugReport = false;
    dirPickerImage = null;
    closeExtensionPicker();
  }

  function openCommandPalette() {
    closeAllOverlaysForPalette();
    shortcuts.openCommandPalette();
  }

  async function toggleThemeFromPalette() {
    try {
      const cfg = await getConfig();
      const nextTheme = cfg.theme === "light" ? "dark" : "light";
      const updated = { ...cfg, theme: nextTheme };
      applyTheme(updated);
      await updateConfig(updated);
    } catch (e) {
      console.warn("Failed to toggle theme:", e);
    }
  }

  function handlePaletteNavigate(page: string, workspace?: "image" | "video") {
    if (page === "generate" && workspace) {
      openGenerationWorkspace(workspace);
      return;
    }
    currentPage = page as PrimaryPage;
  }

  $effect(() => {
    return generation.onModelMemoryRestored(({ modelName, prunedLoras }) => {
      const shortName = modelName.split(/[\\/]/).pop() || modelName;
      const msg =
        prunedLoras.length > 0
          ? locale.t("generation.model.memory_restored_pruned", {
              model: shortName,
              count: String(prunedLoras.length),
            })
          : locale.t("generation.model.memory_restored", { model: shortName });
      gallery.showToast(msg, "info", {
        durationMs: 6000,
        actionLabel: locale.t("generation.model.memory_reset"),
        onAction: () => generation.resetCurrentModelMemory(),
      });
    });
  });

  function handleGlobalShortcutKeydown(e: KeyboardEvent) {
    if (e.defaultPrevented) return;
    if (
      setupComplete === true &&
      !authRequired &&
      !mustChangePassword &&
      shortcuts.matches("global.command_palette", e)
    ) {
      e.preventDefault();
      if (shortcuts.commandPaletteOpen) {
        shortcuts.closeCommandPalette();
      } else {
        openCommandPalette();
      }
      return;
    }
    if (document.querySelector("[data-modal-open]")) return;
    if (isTypingTarget(e.target)) return;
    if (shortcuts.matches("global.cheat_sheet", e)) {
      e.preventDefault();
      shortcuts.openCheatSheet();
      return;
    }
    if (shortcuts.matches("global.terminal_log", e)) {
      if (terminalLog.canView) {
        e.preventDefault();
        terminalLog.toggle();
      }
    }
  }

  /**
   * Lightbox shortcuts for culling: 1 to 5 set the star rating (0 clears it),
   * F toggles favourite, N toggles the NSFW mark. Ignored while typing in a
   * field or with a modifier held, so copy and paste still work.
   */
  function rateFromKeyboard(e: KeyboardEvent) {
    const image = gallery.selectedImage;
    if (!image) return;
    const target = e.target as HTMLElement | null;
    // The video player has its own keys (F is fullscreen there).
    if (isTypingTarget(target) || target?.closest("[data-video-player]")) return;
    for (let rating = 1; rating <= GALLERY_MAX_RATING; rating++) {
      if (shortcuts.matches(`lightbox.rate_${rating}`, e)) {
        gallery.setRating(image, rating);
        e.preventDefault();
        return;
      }
    }
    if (shortcuts.matches("lightbox.rate_clear", e)) {
      gallery.setRating(image, 0);
    } else if (shortcuts.matches("lightbox.favourite", e)) {
      gallery.toggleFavourite(image);
    } else if (shortcuts.matches("lightbox.nsfw", e)) {
      gallery.toggleNsfw(image);
    } else {
      return;
    }
    e.preventDefault();
  }

  /** The image the user chose to see despite the NSFW blur; reset by moving to another image. */
  let lightboxRevealed = $state<OutputImage | null>(null);
  const lightboxHidden = $derived(
    !!gallery.selectedImage && gallery.shouldBlur(gallery.selectedImage) && lightboxRevealed !== gallery.selectedImage,
  );
  let lightboxHasAlpha = $state(false);
  const batchAlphaKeys = new SvelteSet<string>();
  $effect(() => {
    void gallery.lightboxUrl;
    lightboxHasAlpha = false;
  });
  const lightboxIsTransparent = $derived(
    lightboxHasAlpha || isTransparentImage(gallery.selectedImage),
  );

  function startMetadataResize(e: MouseEvent) {
    e.preventDefault();
    metadataResizing = true;
    const startX = e.clientX;
    const startWidth = metadataPanelWidth;
    function onMove(ev: MouseEvent) {
      const delta = ev.clientX - startX;
      metadataPanelWidth = Math.min(METADATA_MAX_WIDTH, Math.max(METADATA_MIN_WIDTH, startWidth + delta));
    }
    function onUp() {
      metadataResizing = false;
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    }
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  }

  type NaiPostProcessInfo = {
    local_refined?: boolean;
    face_detailed?: boolean;
    nai_enhanced?: boolean;
    upscale_enabled?: boolean;
    upscale_method?: string;
    upscale_model?: string | null;
    upscale_scale?: number;
    upscale_denoise?: number;
    local_checkpoint?: string | null;
    local_loras?: { name: string; strength_model: number; strength_clip: number }[];
    face_engine?: string | null;
    pass_order?: string;
  };
  const postProcessInfoByPrompt = new Map<string, NaiPostProcessInfo>();

  /** Pretty-print a metadata key for display */
  function metadataLabel(key: string): string {
    const keyMap: Record<string, string> = {
      positive_prompt: "gallery.meta.prompt",
      negative_prompt: "gallery.meta.negative_prompt",
      model: "gallery.meta.model",
      vae: "gallery.meta.vae",
      seed: "gallery.meta.seed",
      steps: "gallery.meta.steps",
      cfg: "gallery.meta.cfg",
      sampler: "gallery.meta.sampler",
      scheduler: "gallery.meta.scheduler",
      denoise: "gallery.meta.denoise",
      mode: "gallery.meta.mode",
      size: "gallery.meta.size",
      loras: "gallery.meta.loras",
      upscale_model: "gallery.meta.upscale_model",
      upscale_scale: "gallery.meta.upscale_scale",
      upscale_denoise: "gallery.meta.upscale_denoise",
      mooshie_local_refiner: "gallery.meta.mooshie_local_refiner",
      mooshie_local_loras: "gallery.meta.mooshie_local_loras",
      mooshie_face_detail: "gallery.meta.mooshie_face_detail",
      mooshie_local_pass_order: "gallery.meta.mooshie_local_pass_order",
      date: "gallery.meta.date",
      generation_time: "gallery.meta.generation_time",
      source: "gallery.meta.source",
    };
    const tKey = keyMap[key];
    return tKey ? locale.t(tKey) : key;
  }

  function applyFontScale(scale: number) {
    document.documentElement.style.setProperty("--font-scale", String(scale));
  }

  function brandingHidden(): boolean {
    return document.documentElement.dataset.branding === "off";
  }

  function resolveThemeLogoUrl(): string {
    return getActiveThemeLogoUrl() ?? logoUrl;
  }

  let themeLogoUrl = $state(logoUrl);

  $effect(() => {
    themeLogoUrl = resolveThemeLogoUrl();
    return onThemeApplied(() => {
      themeLogoUrl = resolveThemeLogoUrl();
    });
  });

  async function upscaleImage(image: OutputImage) {
    try {
      generation.inputImage = await uploadOutputImageForGenerationInput(image, "refine_input.png", generation.isNovelAi || generation.isComfyPartner);
      generation.mode = "img2img";
      generation.upscaleEnabled = true;
      // Skip the base img2img pass — the user wants to upscale this image
      // as-is, not regenerate it first.
      generation.refineOnly = true;
      currentPage = "generate";
      gallery.closeLightbox();
      gallery.showToast(locale.t("gallery.toast.loaded_upscale"), "success");
    } catch (e) {
      console.error("Failed to set up upscale:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  async function makeVideoFromImage(image: OutputImage) {
    try {
      await sendImageToVideoFrame(image);
      currentPage = "generate";
      gallery.closeLightbox();
      gallery.showToast(locale.t("gallery.toast.loaded_video_frame"), "success");
    } catch (e) {
      console.error("Failed to load image as a video frame:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  async function addImageAsVideoReference(image: OutputImage) {
    if (videoReferenceSlotsFree() === 0) {
      gallery.showToast(
        locale.t("gallery.toast.video_refs_full", { count: H3_MAX_REF_IMAGES }),
        "error",
      );
      return;
    }
    try {
      const slot = await addImageToVideoReference(image);
      currentPage = "generate";
      gallery.closeLightbox();
      gallery.showToast(
        locale.t("gallery.toast.loaded_video_reference", { index: slot }),
        "success",
      );
    } catch (e) {
      console.error("Failed to add image as a video reference:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  async function loadImageForMode(
    image: OutputImage,
    mode: "img2img" | "inpainting",
  ) {
    try {
      const prepared = await prepareOutputImageForEditMode(image, mode);
      const response = await uploadImageBytes(prepared.uploadBytes, prepared.uploadFilename, generation.isNovelAi || generation.isComfyPartner);
      generation.inputImage = response.name;
      canvas.clearMask();
      generation.mode = mode;
      generation.upscaleEnabled = false;
      generation.refineOnly = false;

      if (mode === "inpainting" && prepared.normalized) {
        const normalized = prepared.normalized;
        generation.width = normalized.width;
        generation.height = normalized.height;
        progress.setLastOutputForMode("inpainting", null);

        canvas.setInpaintDrawMode("mask");
        canvas.isCanvasMode = true;
        canvas.clearStaging();
        canvas.setInpaintOriginalSource({
          previewUrl: normalized.previewUrl,
          width: normalized.width,
          height: normalized.height,
          uploadedInputName: response.name,
        });

        if (
          canvas.layers.length === 0 ||
          canvas.canvasWidth !== normalized.width ||
          canvas.canvasHeight !== normalized.height
        ) {
          canvas.initCanvas(normalized.width, normalized.height);
        }
      }

      currentPage = "generate";
      gallery.closeLightbox();

      gallery.showToast(
        mode === "inpainting"
          ? locale.t("gallery.toast.loaded_inpaint")
          : locale.t("gallery.toast.loaded_img2img"),
        "success"
      );
    } catch (e) {
      console.error(`Failed to set up ${mode}:`, e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  async function img2imgImage(image: OutputImage) {
    await loadImageForMode(image, "img2img");
  }

  async function inpaintImage(image: OutputImage) {
    await loadImageForMode(image, "inpainting");
  }

  async function inpaintLightboxPreview() {
    if (!gallery.lightboxUrl) return;
    await loadImageForMode(
      {
        filename: `preview_${Date.now()}.png`,
        subfolder: "",
        type: "output",
        prompt_id: "preview-lightbox",
        url: gallery.lightboxUrl,
      },
      "inpainting",
    );
  }

  /**
   * Source URL for one tile of a batch grid.
   *
   * Same choice the preview panel makes: the gallery copy is preferred because
   * it outlives the session, except when it is JXL, which no browser decodes --
   * there the in-memory blob is the only thing that renders.
   */
  function batchTileSrc(image: OutputImage): string | null {
    const isJxlGallery = image.gallery_filename?.endsWith(".jxl") ?? false;
    if (image.fullImageUrl && !isJxlGallery) return image.fullImageUrl;
    return image.url ?? image.thumbnailUrl ?? null;
  }

  /**
   * Point the lightbox at one tile without leaving the grid.
   *
   * Reopening rather than assigning `selectedImage` is deliberate: it is what
   * refreshes `lightboxUrl` and the metadata side panel, so the panel always
   * describes the highlighted tile.
   */
  function selectBatchTile(image: OutputImage) {
    void gallery.openLightbox(image, true);
  }

  /** Leave the grid and view this one tile full size. */
  function expandBatchTile(image: OutputImage) {
    void gallery.openLightbox(image, false);
  }

  /**
   * Delete one tile of a grid.
   *
   * deleteImage() closes the lightbox when the image being deleted is the
   * selected one, which would take the other three tiles down with it. Moving
   * the selection to a survivor first keeps the grid open, and when there is no
   * survivor the close is the right outcome anyway.
   */
  async function deleteBatchTile(image: OutputImage) {
    if (gallery.selectedImage === image) {
      const survivor = gallery.lightboxBatch.find((i) => i !== image);
      if (survivor) await gallery.openLightbox(survivor, true);
    }
    await gallery.deleteImage(image);
  }

  function navigateLightbox(direction: "prev" | "next") {
    if (!gallery.selectedImage) return;
    // In grid mode the arrows move the highlight inside the open run instead of
    // paging through the gallery: the run is the thing being viewed, so
    // stepping past its edge would silently replace all four tiles at once.
    if (gallery.lightboxGrid) {
      const batch = gallery.lightboxBatch;
      const at = batch.indexOf(gallery.selectedImage);
      if (at === -1 || batch.length < 2) return;
      const step =
        direction === "prev"
          ? (at - 1 + batch.length) % batch.length
          : (at + 1) % batch.length;
      const target = batch[step];
      if (target) void gallery.openLightbox(target, true);
      return;
    }
    const list = lightboxPageList(gallery.selectedImage);
    const idx = list.indexOf(gallery.selectedImage);
    if (idx === -1 || list.length < 2) return;
    const len = list.length;
    const next = direction === "prev" ? (idx - 1 + len) % len : (idx + 1) % len;
    const nextImage = list[next];
    if (nextImage) void gallery.openLightbox(nextImage);
  }

  /** What the gallery page shows, with its filters, search and sort. */
  const visibleGalleryImages = $derived(gallery.visibleImages);

  /** The list the lightbox pages through: the gallery as filtered and sorted, else the bottom panel's session images. */
  function lightboxPageList(image: OutputImage): OutputImage[] {
    return visibleGalleryImages.includes(image) ? visibleGalleryImages : gallery.sessionImages;
  }

  /**
   * Delete the image the lightbox shows and stay open on its neighbour.
   *
   * Steps to the next image, or the previous one when the deleted image was the
   * last, before deleting (as deleteBatchTile does), so images can be culled at
   * full size without reopening the lightbox each time. Closes only when no
   * image is left to show.
   */
  async function deleteLightboxImage() {
    const image = gallery.selectedImage;
    if (!image) return;
    const list = lightboxPageList(image);
    const idx = list.indexOf(image);
    // Culling skips the prompt, but a linked folder's file is the user's own.
    if (image.linked_folder && !confirm(locale.t("gallery.delete_linked_confirm", { folder: image.linked_folder }))) {
      return;
    }
    const neighbour = idx === -1 ? undefined : (list[idx + 1] ?? list[idx - 1]);
    if (neighbour) void gallery.openLightbox(neighbour);
    await gallery.deleteImage(image);
  }

  async function rescanGalleryMetadata() {
    await gallery.rescanMetadata();
  }

  async function sortGalleryByArtist() {
    const result = await gallery.autoSortByArtist(connection.artistGalleryManifestUrl);
    if (result.sorted === 0 && result.scanned > 0) {
      gallery.showToast(locale.t("gallery.sort_by_artist_none"), "info");
    } else if (result.sorted > 0) {
      gallery.showToast(
        locale.t("gallery.sort_by_artist_done", {
          sorted: String(result.sorted),
          boards: String(result.boards.length),
        }),
        "success",
      );
    }
  }

  let setupComplete = $state<boolean | null>(null); // null = loading
  // The open page, shared by both layouts: the phone shell binds to it too, so
  // every "go to Generate" below works there as well.
  let currentPage = $state<PrimaryPage>("generate");
  let generationDoneToast = $state<GenerationDoneToast | null>(null);

  function openGenerationWorkspace(workspace: "image" | "video") {
    // Bring the Generate tab's settings back first, so the mode lands on them
    // and not on the Comic page's own.
    generationTabs.leavePage();
    generation.setMode(workspace === "video" ? "video" : generation.lastImageMode);
    if (workspace === "video") canvas.isCanvasMode = false;
    currentPage = "generate";
  }

  // The Comic page has its own model and settings: a hidden generation tab that
  // is swapped in while the page is open and parked again when it closes. It
  // only ever makes still images, so it never stays in another mode.
  $effect(() => {
    const onComic = currentPage === "comic";
    const livePage = generationTabs.activeTab?.page;
    untrack(() => {
      if (onComic && livePage !== "comic") {
        generationTabs.enterPage("comic");
        if (generation.mode !== "txt2img") generation.setMode("txt2img");
      } else if (!onComic && livePage === "comic") {
        generationTabs.leavePage();
      }
    });
  });

  // Auth gate state (browser mode LAN access)
  let authRequired = $state(false);
  let authChecked = $state(false);
  let userRole = $state<"admin" | "moderator" | "user" | "anonymous">("admin");
  let canUseModelhub = $state(true);

  $effect(() => {
    terminalLog.canView =
      isTauri || (authChecked && (userRole === "admin" || userRole === "moderator"));
  });
  let loginUser = $state("");
  let loginPass = $state("");
  let loginError = $state<string | null>(null);
  let loginBusy = $state(false);
  let rememberMe = $state(wasRememberMe());
  let mustChangePassword = $state(false);
  let newPass1 = $state("");
  let newPass2 = $state("");
  let changePassError = $state<string | null>(null);
  let changePassBusy = $state(false);
  async function checkAuth(): Promise<boolean> {
    if (!isBrowserMode) {
      authChecked = true;
      userRole = "admin";
      canUseModelhub = true;
      return true;
    }
    try {
      const resp = await fetch("/internal-api/_auth/status", {
        headers: getAuthToken() ? { Authorization: `Bearer ${getAuthToken()}` } : {},
      });
      const data = await resp.json();
      userRole = data.role ?? "anonymous";
      canUseModelhub = data.can_use_modelhub ?? false;
      if (data.role === "anonymous" && data.auth_required) {
        authRequired = true;
        authChecked = true;
        return false;
      }
      authRequired = false;
      authChecked = true;
      return true;
    } catch {
      // Can't reach server — proceed without auth gate
      authChecked = true;
      return true;
    }
  }

  /**
   * Finish a sign-in with a page reload rather than starting the app in place.
   * The stores read their per-account storage (`userScopedKey`) once, when
   * first imported, which was before this login, so continuing in place would
   * show the previous occupant of this browser's prompt history, presets and
   * notes, and then save them into the new account. The token survives the
   * reload in whichever storage "Remember me" picked.
   */
  function reloadForSignedInAccount() {
    mustChangePassword = false;
    authRequired = false; // loading spinner until the reload lands
    window.location.reload();
  }

  async function handleLogin() {
    loginBusy = true;
    loginError = null;
    try {
      const resp = await fetch("/internal-api/_auth/login", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ username: loginUser, password: loginPass }),
      });
      const data = await resp.json();
      if (!resp.ok) {
        loginError = data.error ?? locale.t("auth.login_failed");
        return;
      }
      setAuthToken(data.token, rememberMe);
      setAuthUser(loginUser.trim());
      // Re-check auth status to get the actual role (user vs moderator)
      const statusResp = await fetch("/internal-api/_auth/status", {
        headers: { Authorization: `Bearer ${data.token}` },
      });
      const statusData = await statusResp.json();
      userRole = statusData.role ?? "user";
      canUseModelhub = statusData.can_use_modelhub ?? false;

      // If the admin set a temporary password, force a change before proceeding
      if (data.must_change_password) {
        mustChangePassword = true;
        return;
      }

      reloadForSignedInAccount();
    } catch (e) {
      loginError = String(e);
    } finally {
      loginBusy = false;
    }
  }

  async function handleSetNewPassword() {
    if (newPass1.length < 4) {
      changePassError = locale.t("auth.password_min_length");
      return;
    }
    if (newPass1 !== newPass2) {
      changePassError = locale.t("auth.passwords_mismatch");
      return;
    }
    changePassBusy = true;
    changePassError = null;
    try {
      const resp = await fetch("/internal-api/_auth/change_password", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          Authorization: `Bearer ${getAuthToken()}`,
        },
        body: JSON.stringify({ current_password: loginPass, new_password: newPass1 }),
      });
      const data = await resp.json();
      if (!resp.ok) {
        changePassError = data.error ?? locale.t("auth.change_password_failed");
        return;
      }
      // Password changed — proceed normally
      loginPass = "";
      newPass1 = "";
      newPass2 = "";
      reloadForSignedInAccount();
    } catch (e) {
      changePassError = String(e);
    } finally {
      changePassBusy = false;
    }
  }
  let versionTapCount = $state(0);
  function handleVersionTap() {
    if (currentPage !== "settings") return;
    versionTapCount++;
    if (versionTapCount >= 10) {
      versionTapCount = 0;
      if (generation.devModeUnlocked) {
        generation.devModeUnlocked = false;
        generation.devMode = false;
        gallery.showToast(locale.t("app.dev_mode_disabled"), "info");
      } else {
        generation.devModeUnlocked = true;
        gallery.showToast(locale.t("app.dev_mode_unlocked"), "success");
      }
    }
  }

  function handleLightboxAreaKeydown(e: KeyboardEvent) {
    if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) {
      e.preventDefault();
      gallery.closeLightbox();
    }
  }

  let startupStatus = $state<string>("");
  let startupStatusKind = $state<"idle" | "manual" | "starting" | "connecting" | "error">("idle");
  let externalComfyOpen = $state(false);
  let externalComfyPayload = $state<ComfyServerErrorPayload>({ error: "" });
  let comfyServerUrl = $state("http://127.0.0.1:18288");

  let photopeaOpen = $state(false);
  let photopeaImage = $state<OutputImage | null>(null);

  /** Non-reactive guard so the effect below does not re-trigger on its own writes. */
  const artistPreviewRequested = new Set<string>();

  // A store reacting to another store's state belongs here, not as an
  // imperative call between stores.
  $effect(() => {
    for (const [slug, slot] of Object.entries(artistLocalPreviews.previews)) {
      for (const variant of [1, 2] as const) {
        const filename = variant === 1 ? slot.p1 : slot.p2;
        if (!filename) continue;
        // Keyed by filename too, so a re-generated preview re-decodes.
        const guard = `${slug}::p${variant}::${filename}`;
        if (artistPreviewRequested.has(guard)) continue;
        artistPreviewRequested.add(guard);
        void loadGalleryImageDisplay(filename)
          .then((bytes) => {
            const blob = new Blob([new Uint8Array(bytes)], { type: "image/webp" });
            artistLocalPreviews.setSrc(slug, variant, URL.createObjectURL(blob));
          })
          .catch(() => {
            // The file is gone (deleted from the gallery). Drop the mapping so
            // the card falls back to its Generate button.
            artistLocalPreviews.forget(slug, variant);
          });
      }
    }
  });

  function resolveCurrentArtistPreviewBackend(): ArtistPreviewBackend {
    return resolveArtistPreviewBackend({
      selectedNovelAiModel: generation.novelAiModel,
      hasNovelAiKey: novelai.apiKeyConfigured,
      missingAnimaModels: missingRecipeModels(models),
      novelAiEffort: generation.novelaiSettings.effort,
      isOpus: novelai.isOpus,
      opusAllowanceEmpty: novelai.opusAllowanceEmpty,
    });
  }

  function artistPreviewStatus(
    slug: string,
    variant: ArtistPreviewVariant,
  ): ArtistPreviewStatus {
    if (artistLocalPreviews.isRunning(slug, variant)) return { state: "running" };
    const src = artistLocalPreviews.srcOf(slug, variant);
    if (src) return { state: "ready", src };
    const backend = resolveCurrentArtistPreviewBackend();
    if (backend.kind === "unavailable") {
      return {
        state: "unavailable",
        missing: backend.missing,
        needsNovelAiKey: backend.needsNovelAiKey,
      };
    }
    if (backend.kind === "novelai") {
      return {
        state: "idle",
        backend: "novelai",
        modelLabel: backend.model.label,
        estimatedAnlas: backend.estimatedAnlas,
        freeOnOpus: backend.freeOnOpus,
      };
    }
    return { state: "idle", backend: "anima" };
  }

  async function editInPhotopea(image: OutputImage) {
    const filename = await gallery.resolveGalleryFilename(image);
    if (!filename) {
      gallery.showToast(locale.t("gallery.persisted_only_thumb"), "warning");
      return;
    }
    photopeaImage = image.gallery_filename ? image : { ...image, gallery_filename: filename };
    photopeaOpen = true;
  }

  function showComfyStartupIssue(raw: unknown, fallbackMessage = "") {
    // Startup failed — release the lock so the error banner and settings are usable.
    startup.locked = false;
    const parsed = parseComfyServerError(raw, fallbackMessage);
    externalComfyPayload = parsed;
    externalComfyOpen = true;
    const summary = summarizeStartupError(parsed.error ?? fallbackMessage);
    startupStatus = locale.t("app.status.failed_to_start", {
      message: summary || locale.t("app.status.unknown_error"),
    });
    startupStatusKind = "error";
  }

  let lightboxMetadata = $state<Record<string, string> | null>(null);
  let loadingLightboxMetadata = $state(false);

  // Proactive "report a problem" flow: the sidebar bug button opens the same
  // proxy-backed report modal as an error, using a synthetic user-initiated error.
  let showBugReport = $state(false);
  const userInitiatedReport: FriendlyError = {
    code: "user_report",
    title: "",
    what: "",
    why: "",
    fixes: [],
    reportable: true,
    raw: "User-initiated report (no error)",
  };
  let metadataPanelWidth = $state(340);
  let metadataResizing = $state(false);
  let metadataPanelCollapsed = $state(false);
  const METADATA_MIN_WIDTH = 260;
  const METADATA_MAX_WIDTH = 600;

  // Image Info fields: which ones show and in what order. A per-device view
  // preference, so localStorage rather than the synced prefs.
  const IMAGE_INFO_FIELDS_KEY = "mooshieui.gallery.imageInfoFields.v1";
  let imageInfoPrefs = $state<ImageInfoPrefs>(readImageInfoPrefs());
  let imageInfoEditing = $state(false);
  function readImageInfoPrefs(): ImageInfoPrefs {
    try {
      const raw = localStorage.getItem(IMAGE_INFO_FIELDS_KEY);
      return raw ? sanitizePrefs(JSON.parse(raw)) : EMPTY_PREFS;
    } catch {
      return EMPTY_PREFS;
    }
  }
  function setImageInfoPrefs(next: ImageInfoPrefs) {
    imageInfoPrefs = next;
    try { localStorage.setItem(IMAGE_INFO_FIELDS_KEY, JSON.stringify(next)); } catch {}
  }
  /** Every field the editor lists: the known ones plus whatever this image has. */
  const imageInfoEditorFields = $derived(
    orderFields([...DEFAULT_FIELD_ORDER, ...Object.keys(lightboxMetadata ?? {})], imageInfoPrefs),
  );
  /** Dir picker shown when manualSaveMode is on and 2+ dirs are configured. */
  let dirPickerImage = $state<OutputImage | null>(null);

  const WIN_STATE_KEY = "mooshieui.window.state.v1";

  function saveWindowMaximized(maximized: boolean) {
    try { localStorage.setItem(WIN_STATE_KEY, JSON.stringify({ maximized })); } catch {}
  }

  // Context menu state
  let contextMenuImage = $state<OutputImage | null>(null);
  let contextMenuUrl = $state<string | null>(null);
  let contextMenuX = $state(0);
  let contextMenuY = $state(0);
  let showContextMenu = $state(false);
  // Dev-only error gallery, opened with #error-gallery. Guarded so it never ships in production.
  let showErrorGallery = $state(
    import.meta.env.DEV && globalThis.location?.hash === "#error-gallery",
  );

  // Interrogation state (for lightbox + context menu)
  let showInterrogateModal = $state(false);
  let interrogateSourceImage = $state<OutputImage | null>(null);

  // Artist tag insert: the actual replace/append logic lives in the shared
  // `artistInsert` store so the bottom-panel favourites tab can reuse the
  // same modal flow. `artistInsertPending` just mirrors the store for the
  // template below; `handleArtistTagInsert` bridges to the gallery page prop.
  const artistInsertPending = $derived(artistInsert.pending);

  function handleArtistTagInsert(tag: string) {
    artistInsert.request(tag);
    // Keep the existing UX where inserting from the gallery page snaps the
    // user back to the generate view so they can see the prompt update.
    if (!artistInsert.pending) {
      currentPage = "generate";
    }
  }

  function handleCharacterInsert(character: AnimadexCharacter) {
    characterInsert.request(character);
    if (!characterInsert.pending) {
      currentPage = "generate";
    }
  }

  function buildArtistPreviewParams(
    tag: string,
    variant: ArtistPreviewVariant,
    backend: Extract<ArtistPreviewBackend, { kind: "anima" | "novelai" }>,
  ): GenerationParams {
    // Start from the user's current settings so backend-only fields (output
    // format, bit depth, ...) stay valid, then pin every field that can change
    // the image. Fall back cleanly if the local model picker is incomplete.
    //
    // TRADE-OFF: a generation field added in future inherits the user's
    // current value unless it is added below. If a new field can change the
    // image, pin it here.
    let base: GenerationParams;
    try {
      base = generation.toParams({
        outsidePausedRun: true,
        skipActiveStyles: true,
        includeConditioningRegions: false,
        prompts: { positive: "", negative: "" },
      });
    } catch {
      base = {
        mode: "txt2img",
        positive_prompt: "",
        negative_prompt: "",
        positive_segments: [],
        negative_segments: [],
        detail_segments: [],
        checkpoint: "",
        vae: null,
        loras: [],
        sampler_name: "euler",
        scheduler: "normal",
        steps: 20,
        cfg: 7,
        seed: "-1",
        width: 832,
        height: 1216,
        batch_size: 1,
        denoise: 1,
        differential_diffusion: false,
        input_image: null,
        mask_image: null,
        grow_mask_by: null,
        upscale_enabled: false,
        upscale_method: "model",
        upscale_model: null,
        upscale_scale: 1,
        upscale_model_downscale_ratio: 1,
        upscale_denoise: 0,
        upscale_steps: 1,
        upscale_tile_size: 512,
        upscale_tiling: false,
        upscale_soft_guidance: false,
        upscale_soft_guidance_multiplier: 0,
        upscale_positive_prompt: null,
        upscale_negative_prompt: null,
        smart_guidance: false,
        use_split_model: false,
        diffusion_model: null,
        clip_model: null,
        clip_type: null,
        model_source_category: null,
        facefix_enabled: false,
        facefix_detector: null,
        facefix_denoise: 0,
        facefix_steps: 1,
        facefix_guide_size: 512,
        facefix_max_faces: 0,
        facefix_auto_prompt: false,
        controlnet: null,
        model_architecture: "",
        output_bit_depth: generation.outputBitDepth,
        output_format: generation.outputFormat,
      };
    }

    const commonClean: GenerationParams = {
      ...base,
      mode: "txt2img",
      positive_segments: [],
      negative_segments: [],
      detail_segments: [],
      positive_regions: undefined,
      batch_size: 1,
      loras: [],
      controlnet: null,
      controlnets: [],
      upscale_enabled: false,
      upscale_method: "model",
      save_pre_upscale_image: false,
      facefix_enabled: false,
      smart_guidance: false,
      differential_diffusion: false,
      refine_only: false,
      input_image: null,
      mask_image: null,
      grow_mask_by: null,
      style_transfer_enabled: false,
      style_reference_image: null,
      style_ref_enabled: false,
      style_ref_image: null,
      style_ref_image_2: null,
      guide_image_enabled: false,
      guide_image: null,
      anima_teacache_enabled: false,
      edit_reference_images: [],
      architecture_files: {},
      moody_moss_hd: false,
      transparent_background: false,
      self_correction: false,
      moody_moss: undefined,
      vpred_rescale_cfg: false,
      nag_enabled: false,
      apg_enabled: false,
      sparse_attention: "",
      easycache_enabled: false,
      torch_compile_enabled: false,
      seamless_tiling: "off",
      flux_guidance: undefined,
      pause_at_step: null,
      resume_stages: [],
    };

    if (backend.kind === "novelai") {
      const nr = NOVELAI_ARTIST_PREVIEW_RECIPE;
      const baseNai = createDefaultNovelAiSettings();
      return {
        ...commonClean,
        positive_prompt: novelAiArtistPreviewPrompt(tag, variant),
        negative_prompt: nr.negativePrompt,
        use_split_model: false,
        diffusion_model: null,
        clip_model: null,
        clip_type: null,
        vae: "",
        checkpoint: backend.model.id,
        model_source_category: null,
        model_architecture: "",
        is_sdxl_like: false,
        is_vpred_model: false,
        sampler_name: nr.sampler,
        scheduler: nr.noiseSchedule,
        steps: backend.steps,
        cfg: nr.cfg,
        denoise: 1.0,
        seed: nr.seed,
        width: nr.width,
        height: nr.height,
        target_worker: null,
        novelai: {
          ...baseNai,
          model: backend.model.id,
          action: "generate",
          effort: backend.effort,
          sampler: nr.sampler,
          noise_schedule: nr.noiseSchedule,
          cfg_rescale: nr.cfgRescale,
          uncond_scale: 1.0,
          dynamic_thresholding: false,
          variety_plus: false,
          transparent_background: false,
          quality_toggle: nr.qualityToggle,
          quality_preset: nr.qualityPreset,
          uc_preset: nr.ucPreset,
          legacy_uc: false,
          characters: [],
          use_coords: false,
          vibes: [],
          director_references: [],
          local_post_process: false,
          outpaint_upscale_2x: false,
          local_positive_prompt: null,
          local_negative_prompt: null,
          face_detail: { ...baseNai.face_detail, enabled: false },
          multi_char_pr: { ...baseNai.multi_char_pr, enabled: false },
        },
      };
    }

    const r = ARTIST_PREVIEW_RECIPE;
    return {
      ...commonClean,
      positive_prompt: artistPreviewPrompt(tag, variant),
      negative_prompt: r.negativePrompt,
      use_split_model: true,
      diffusion_model: r.unet,
      clip_model: r.textEncoder,
      clip_type: r.clipType,
      vae: r.vae,
      checkpoint: "",
      model_source_category: null,
      model_architecture: r.architecture,
      is_sdxl_like: false,
      is_vpred_model: false,
      sampler_name: r.sampler,
      scheduler: r.scheduler,
      steps: r.steps,
      cfg: r.cfg,
      denoise: r.denoise,
      seed: r.seed,
      width: r.width,
      height: r.height,
      novelai: null,
    };
  }

  async function handleArtistGeneratePreview(
    slug: string,
    tag: string,
    variant: ArtistPreviewVariant,
  ) {
    if (artistLocalPreviews.isRunning(slug, variant)) return;
    const backend = resolveCurrentArtistPreviewBackend();
    if (backend.kind === "unavailable") {
      gallery.showToast(
        locale.t(
          backend.needsNovelAiKey
            ? "artist_gallery.generate_preview_missing_key"
            : "artist_gallery.generate_preview_missing",
          { models: backend.missing.join(", ") },
        ),
        "error",
      );
      return;
    }
    try {
      const promptId = await submitGeneration(buildArtistPreviewParams(tag, variant, backend));
      artistLocalPreviews.attach(promptId, slug, variant);
      gallery.showToast(
        backend.kind === "novelai"
          ? locale.t("artist_gallery.preview_queued_novelai", {
              tag,
              model: backend.model.label,
            })
          : locale.t("artist_gallery.preview_queued", { tag }),
        "info",
      );
    } catch (err) {
      artistLocalPreviews.fail(slug, variant);
      // Same classification GenerateButton uses: turn a raw submission failure
      // (stale model cache, OOM, missing node) into actionable text, falling
      // back to the raw message when nothing matched.
      const message = err instanceof Error ? err.message : String(err);
      const classified = classifyGenerationError(message);
      const detail =
        classified.messageKey === "generation.toast.failed"
          ? message
          : locale.t(classified.messageKey, classified.params);
      gallery.showToast(locale.t("artist_gallery.preview_failed", { error: detail }), "error");
    }
  }

  function finishCharacterInsert() {
    characterInsert.dismiss();
    currentPage = "generate";
  }

  function applyArtistPending(mode: "add" | "replace") {
    artistInsert.applyPending(mode);
    currentPage = "generate";
  }

  function resolveDeepLinkSourceLabel(source: string | null): string | null {
    if (!source) return null;
    if (source.toLowerCase() === "anima-gallery") {
      return locale.t("deep_link.source.anima_gallery");
    }
    return source;
  }

  function showDeepLinkAddedToast(count: number, singleTag: string | null, source: string | null) {
    const sourceLabel = resolveDeepLinkSourceLabel(source);
    if (count === 1 && singleTag) {
      gallery.showToast(
        sourceLabel
          ? locale.t("deep_link.toast.added_one_from", { tag: singleTag, source: sourceLabel })
          : locale.t("deep_link.toast.added_one", { tag: singleTag }),
        "success",
      );
    } else {
      gallery.showToast(
        sourceLabel
          ? locale.t("deep_link.toast.added_many_from", { count, source: sourceLabel })
          : locale.t("deep_link.toast.added_many", { count }),
        "success",
      );
    }
  }

  function handleDeepLinkUrl(rawUrl: string) {
    const parsed = parseArtistDeepLink(rawUrl);
    if (!parsed) return;

    currentPage = "generate";
    if (gallery.lightboxOpen) gallery.closeLightbox();

    if (parsed.tokens.length === 1 && parsed.tokens[0].weight === null) {
      const formattedSingle = generation.formatArtistTag(parsed.tokens[0].tag);
      const outcome = artistInsert.request(parsed.tokens[0].tag, {
        onApplied: () => showDeepLinkAddedToast(1, formattedSingle, parsed.source),
      });
      if (outcome === "removed") {
        gallery.showToast(
          locale.t("deep_link.toast.removed_one", { tag: formattedSingle }),
          "info",
        );
      }
      return;
    }

    const formatted = parsed.tokens.map((tok) =>
      formatDeepLinkArtistToken(tok, (t) => generation.formatArtistTag(t), generation.isNovelAi),
    );
    artistInsert.requestMany(formatted, {
      onApplied: () =>
        showDeepLinkAddedToast(
          formatted.length,
          formatted.length === 1 ? formatted[0] : null,
          parsed.source,
        ),
    });
  }
  let interrogateResult = $state<InterrogationResult | null>(null);
  let interrogateLoading = $state(false);
  let interrogateStage = $state<string | null>(null);
  let interrogateDownloadProgress = $state<{ downloaded: number; total: number; filename: string } | null>(null);
  let interrogateImageUrl = $state<string | null>(null);
  /** Object URL made here for the interrogate preview. Only this one is
   *  revoked: gallery thumbnails and lightbox previews belong to their owners. */
  let ownedInterrogateUrl: string | null = null;

  function setInterrogatePreview(url: string | null, owned = false) {
    if (ownedInterrogateUrl && ownedInterrogateUrl !== url) URL.revokeObjectURL(ownedInterrogateUrl);
    ownedInterrogateUrl = owned ? url : null;
    interrogateImageUrl = url;
  }
  let interrogateError = $state<string | null>(null);

  function openContextMenu(e: MouseEvent, image: OutputImage) {
    e.preventDefault();
    contextMenuImage = image;
    contextMenuX = e.clientX;
    contextMenuY = e.clientY;
    showContextMenu = true;
  }

  async function setGalleryImageAsModelThumb(
    image: OutputImage,
    category: "checkpoints" | "loras",
    filename: string,
  ) {
    if (!image.gallery_filename) {
      gallery.showToast(locale.t("gallery.persisted_only_thumb"), "warning");
      return;
    }
    try {
      await saveModelSidecarThumbnail({
        category,
        filename,
        galleryFilename: image.gallery_filename,
      });
      gallery.showToast(locale.t("checkpoint.sidecar_saved"), "success");
    } catch (e) {
      gallery.showToast(
        locale.t("checkpoint.sidecar_failed", {
          message: e instanceof Error ? e.message : String(e),
        }),
        "error",
      );
    }
  }

  function openLightboxContextMenu(e: MouseEvent) {
    // The lightbox shows either a persisted OutputImage (full menu) or a raw
    // preview URL (save/copy/inpaint only). Restore right-click-to-save that the
    // global native-menu suppressor (#392) took away, in both desktop and browser.
    if (gallery.selectedImage) {
      contextMenuImage = gallery.selectedImage;
      contextMenuUrl = null;
    } else if (gallery.lightboxUrl) {
      contextMenuUrl = gallery.lightboxUrl;
      contextMenuImage = null;
    } else {
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    contextMenuX = e.clientX;
    contextMenuY = e.clientY;
    showContextMenu = true;
  }

  /**
   * One menu entry drives the whole compare flow: pin the first image, then
   * pick a second one (or un-pin the same image to back out).
   */
  function comparePinLabel(image: OutputImage) {
    if (!gallery.comparePin) return locale.t("gallery.compare.pin");
    if (gallery.comparePin === image) return locale.t("gallery.compare.unpin");
    return locale.t("gallery.compare.with_pinned");
  }

  const contextMenuItems = $derived.by((): ContextMenuItem[] => {
    const image = contextMenuImage;
    if (!image) {
      const url = contextMenuUrl;
      if (!url) return [];
      return [
        { label: locale.t("gallery.get_tags"), action: () => void interrogateFromPreviewUrl(url) },
        { label: locale.t("gallery.open_in_tagger"), action: () => { void tagger.openWithImageUrl(url); currentPage = "tagger"; } },
        { label: "", action: () => {}, separator: true },
        { label: locale.t("gallery.inpaint"), action: () => void inpaintLightboxPreview() },
        ...(!generation.isNovelAi && !generation.isComfyPartner
          ? [
              {
                label: locale.t("gallery.use_as_control"),
                action: () =>
                  void useImageUrlAsControl(url).then((ok) => {
                    if (ok) {
                      currentPage = "generate";
                      gallery.closeLightbox();
                    }
                  }),
              },
            ]
          : []),
        { label: locale.t("gallery.edit"), action: () => imageEditor.openUrl(url, `preview_${Date.now()}.png`) },
        { label: "", action: () => {}, separator: true },
        { label: locale.t("gallery.save_as"), action: () => void gallery.saveBlobAs(url, `preview_${Date.now()}.png`) },
        { label: locale.t("gallery.copy"), action: () => void gallery.copyBlobToClipboard(url) },
      ];
    }
    const items: ContextMenuItem[] = [
      { label: locale.t("gallery.get_tags"), action: () => interrogateFromGallery(image) },
      { label: locale.t("gallery.open_in_tagger"), action: () => { void tagger.openWithGalleryImage(image); currentPage = "tagger"; } },
    ];
    if (generation.checkpoint) {
      items.push({
        label: locale.t("gallery.use_as_checkpoint_thumb"),
        action: () => void setGalleryImageAsModelThumb(image, "checkpoints", generation.checkpoint!),
      });
    }
    const thumbLora = generation.loras.find((l) => l.enabled && l.name)?.name;
    if (thumbLora) {
      items.push({
        label: locale.t("gallery.use_as_lora_thumb"),
        action: () => void setGalleryImageAsModelThumb(image, "loras", thumbLora),
      });
    }
    items.push(
      { label: "", action: () => {}, separator: true },
      { label: locale.t("gallery.img2img"), action: () => img2imgImage(image) },
      { label: locale.t("gallery.inpaint"), action: () => inpaintImage(image) },
      ...(!isVideoImage(image) && !generation.isNovelAi && !generation.isComfyPartner
        ? [
            {
              label: locale.t("gallery.use_as_control"),
              action: () =>
                void useOutputImageAsControl(image).then((ok) => {
                  if (ok) {
                    currentPage = "generate";
                    gallery.closeLightbox();
                  }
                }),
            },
          ]
        : []),
      ...(!isVideoImage(image)
        ? [
            { label: locale.t("gallery.edit"), action: () => imageEditor.open(image, image.url ?? null) },
            { label: locale.t("gallery.remove_bg"), action: () => void bgRemoval.runForGalleryImage(image, { openInLightbox: true }) },
            ...(connection.connected
              ? [{ label: locale.t("gallery.extract_depth"), action: () => void depthMap.runForGalleryImage(image, { openInLightbox: true }) }]
              : []),
          ]
        : []),
      ...(!image.is_upscaled ? [{ label: locale.t("gallery.upscale"), action: () => upscaleImage(image) }] : []),
      ...(directorToolsAvailable() && !isVideoImage(image)
        ? [
            {
              label: locale.t("novelai.director.action"),
              action: () => directorTools.open(image, image.thumbnailUrl || image.url || null),
            },
          ]
        : []),
      ...(generation.isNovelAi && generation.supportsNovelAiPreciseReference && !isVideoImage(image)
        ? [
            {
              label: locale.t("generation.novelai.reference.send_to"),
              action: () => void addOutputImageAsPreciseReference(image),
            },
          ]
        : []),
      ...(naiImageEnhanceAvailable() && !isVideoImage(image)
        ? [
            {
              label: locale.t("novelai.enhance.action"),
              action: () => naiImageEnhance.open(image, image.thumbnailUrl || image.url || null),
            },
            // Same modal, opened on a different tab. Listed separately because
            // the three cost wildly different amounts, and a user who wants the
            // one-Anlas upscale should not have to find it behind the one that
            // can spend fifty.
            {
              label: locale.t("novelai.enhance.tab_upscale"),
              action: () =>
                naiImageEnhance.open(image, image.thumbnailUrl || image.url || null, "upscale"),
            },
            {
              label: locale.t("novelai.enhance.tab_variations"),
              action: () =>
                naiImageEnhance.open(image, image.thumbnailUrl || image.url || null, "variations"),
            },
          ]
        : []),
      ...(naiPostProcessModalAvailable() && !isVideoImage(image)
        ? [
            {
              label: locale.t("novelai.enhance.tab_local_refine"),
              action: () =>
                naiImageEnhance.open(image, image.thumbnailUrl || image.url || null, "local_refine"),
            },
            {
              label: locale.t("novelai.enhance.tab_face_detail"),
              action: () =>
                naiImageEnhance.open(image, image.thumbnailUrl || image.url || null, "face_detail"),
            },
          ]
        : []),
      ...(!isVideoImage(image)
        ? [
            { label: locale.t("gallery.make_video"), action: () => makeVideoFromImage(image) },
            {
              label: locale.t("gallery.add_video_reference"),
              action: () => addImageAsVideoReference(image),
            },
          ]
        : []),
      { label: "", action: () => {}, separator: true },
      { label: comparePinLabel(image), action: () => gallery.toggleComparePin(image) },
      { label: "", action: () => {}, separator: true },
      { label: locale.t("gallery.save_as"), action: () => gallery.saveImageAs(image) },
      { label: locale.t("gallery.copy"), action: () => gallery.copyToClipboard(image) },
      { label: "", action: () => {}, separator: true },
      { label: locale.t("gallery.delete"), action: () => gallery.confirmDeleteImage(image), destructive: true },
    );
    return items;
  });

  async function interrogateFromPreviewUrl(url: string) {
    showInterrogateModal = true;
    interrogateSourceImage = null;
    interrogateLoading = true;
    interrogateResult = null;
    interrogateStage = null;
    interrogateDownloadProgress = null;
    interrogateError = null;
    setInterrogatePreview(url.startsWith("data:") || url.startsWith("blob:") ? url : null);

    const unlistenDownload = await ipcListen(
      "interrogator:download_progress",
      (event) => {
        if (event.payload.done) {
          interrogateDownloadProgress = null;
        } else {
          interrogateDownloadProgress = event.payload;
        }
      },
    );

    const unlistenStage = await ipcListen("interrogator:stage", (event) => {
      interrogateStage = event.payload;
    });

    try {
      const { bytes } = await fetchModelPreviewImageBytes(url, "model_preview.png");
      const uint8 = new Uint8Array(bytes);
      if (!interrogateImageUrl) setInterrogatePreview(URL.createObjectURL(new Blob([uint8])), true);
      let binary = "";
      for (let i = 0; i < uint8.length; i++) {
        binary += String.fromCharCode(uint8[i]);
      }
      interrogateResult = await interrogateImage(btoa(binary));
    } catch (e) {
      console.error("Interrogation failed:", e);
      interrogateError = e instanceof Error ? e.message : String(e);
    } finally {
      interrogateLoading = false;
      interrogateStage = null;
      unlistenDownload();
      unlistenStage();
    }
  }

  async function img2imgFromPreviewUrl(url: string) {
    try {
      const name = await uploadModelPreviewImage(url, "model_preview.png");
      generation.inputImage = name;
      canvas.clearMask();
      generation.maskImage = null;
      generation.mode = "img2img";
      currentPage = "generate";
      gallery.showToast(locale.t("gallery.toast.loaded_img2img"), "success");
    } catch (e) {
      console.error("Failed to load preview for img2img:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  async function setStyleReferenceFromPreviewUrl(url: string) {
    if (generation.isNovelAi && generation.supportsNovelAiPreciseReference) {
      if (generation.novelaiSettings.director_references.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) {
        gallery.showToast(
          locale.t("generation.novelai.reference.toast_full", {
            max: String(NOVELAI_MAX_DIRECTOR_REFERENCES),
          }),
          "info",
        );
        return;
      }
      try {
        const { bytes } = await fetchModelPreviewImageBytes(url, "style_reference.png");
        const base64 = await fileToNovelAiBase64(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
        if (!base64) {
          gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
          return;
        }
        if (generation.novelaiSettings.director_references.some((r) => r.image === base64)) {
          gallery.showToast(locale.t("generation.novelai.reference.toast_duplicate"), "info");
          return;
        }
        generation.addNovelAiDirectorReference(base64, NAI_REF_STYLE);
        currentPage = "generate";
        gallery.showToast(locale.t("generation.novelai.reference.style_hub_added"), "success");
      } catch (e) {
        console.error("Failed to load preview as Precise Reference:", e);
        gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
      }
      return;
    }

    try {
      const name = await uploadModelPreviewImage(url, "style_reference.png");
      generation.styleReferenceImage = name;
      generation.styleTransferEnabled = true;
      generation.controlnetEnabled = false;
      generation.upscaleEnabled = false;
      generation.facefixEnabled = false;
      generation.mode = "txt2img";
      if (!["euler_ancestral", "euler_a"].includes(generation.samplerName)) {
        generation.samplerName = "euler_ancestral";
      }
      generation.saveSettings();
      currentPage = "generate";
      gallery.showToast(locale.t("generation.style_transfer.reference_loaded"), "success");

      // Actually ensure style transfer nodes are installed and take action when the
      // feature is activated via a preview "Style" button (e.g. on a LoRA card).
      // This is the path that previously left users with a stuck "generates but no output"
      // state. We check, and if missing we action the git installs for the two required
      // packages (the same ones the backend ensure logic uses on startup).
      try {
        const nodesReady = await checkStyleTransferNodesReady();
        if (!nodesReady) {
          gallery.showToast(locale.t("generation.style_transfer.nodes_install"), "info");
          if (!isBrowserMode) {
            // Action the installs only in desktop mode (clones the repos into the local custom_nodes).
            // In browser/LAN mode the remote ComfyUI must have the nodes pre-installed (via its server build).
            await installCustomNode(
              "https://github.com/BigStationW/ComfyUi-Untwisting-RoPE.git",
              "ComfyUi-Untwisting-RoPE",
            );
            await installCustomNode(
              "https://github.com/BigStationW/ComfyUi-Scale-Image-to-Total-Pixels-Advanced.git",
              "ComfyUi-Scale-Image-to-Total-Pixels-Advanced",
            );
          }
          // Full ComfyUI restart (via Settings or next app launch) is still needed for the
          // nodes to load; the warning banner in the Style Transfer panel will guide the user.
        }
      } catch (ensureErr) {
        console.warn("Style transfer node ensure/install during preview activation:", ensureErr);
      }
    } catch (e) {
      console.error("Failed to load style reference:", e);
      gallery.showToast(locale.t("generation.style_transfer.upload_error"), "error");
    }
  }

  async function handleModelPreviewAction(event: Event) {
    const detail = (event as CustomEvent<ModelPreviewActionDetail>).detail;
    if (!detail?.imageUrl) return;
    if (detail.type === "interrogate") {
      await interrogateFromPreviewUrl(detail.imageUrl);
    } else if (detail.type === "img2img") {
      await img2imgFromPreviewUrl(detail.imageUrl);
    } else if (detail.type === "style_reference") {
      await setStyleReferenceFromPreviewUrl(detail.imageUrl);
    }
  }

  async function interrogateFromGallery(image: OutputImage) {
    showInterrogateModal = true;
    interrogateSourceImage = image;
    interrogateLoading = true;
    interrogateResult = null;
    interrogateStage = null;
    interrogateDownloadProgress = null;
    interrogateError = null;
    setInterrogatePreview(image.thumbnailUrl || image.url || null);

    const unlistenDownload = await ipcListen(
      "interrogator:download_progress",
      (event) => {
        if (event.payload.done) {
          interrogateDownloadProgress = null;
        } else {
          interrogateDownloadProgress = event.payload;
        }
      }
    );

    const unlistenStage = await ipcListen("interrogator:stage", (event) => {
      interrogateStage = event.payload;
    });

    try {
      let result;
      if (image.gallery_filename) {
        result = await interrogateGalleryImage(image.gallery_filename);
      } else {
        // Session images aren't in the gallery DB yet, and their synthetic
        // filename doesn't exist in ComfyUI's output dir — resolve the pixels
        // from the in-memory session blob / temp file instead (issue #397).
        const bytes = await gallery.resolveImagePngBytes(image);
        const uint8 = new Uint8Array(bytes);
        let binary = "";
        for (let i = 0; i < uint8.length; i++) {
          binary += String.fromCharCode(uint8[i]);
        }
        result = await interrogateImage(btoa(binary));
      }
      interrogateResult = result;
    } catch (e) {
      console.error("Interrogation failed:", e);
      interrogateError = e instanceof Error ? e.message : String(e);
    } finally {
      interrogateLoading = false;
      interrogateStage = null;
      unlistenDownload();
      unlistenStage();
    }
  }

  // --- Quick interrogate (sidebar button + compact modal) ---
  let showInterrogateQuickModal = $state(false);
  let interrogateSidebarBtn = $state<HTMLButtonElement | undefined>();

  // One-time speech bubble pointing at the sidebar interrogate button, for
  // users who knew the feature from its pre-v1.6.0 spot in the panel list
  // (issue #488). UI layout pref → localStorage, like the combined-prompt
  // toggle. Using the button also dismisses it: the feature was found.
  const INTERROGATE_HINT_KEY = "mooshieui.hint.interrogate-sidebar.v1";
  let showInterrogateHint = $state(localStorage.getItem(INTERROGATE_HINT_KEY) !== "true");
  function dismissInterrogateHint() {
    showInterrogateHint = false;
    try { localStorage.setItem(INTERROGATE_HINT_KEY, "true"); } catch {}
  }

  /** Shared runner for the quick-interrogate flows: opens the results modal,
   *  wires the progress/stage listeners, then runs the supplied IPC call. */
  async function runQuickInterrogation(previewUrl: string | null, run: () => Promise<InterrogationResult>) {
    showInterrogateQuickModal = false;
    showInterrogateModal = true;
    interrogateSourceImage = null;
    interrogateLoading = true;
    interrogateResult = null;
    interrogateStage = null;
    interrogateDownloadProgress = null;
    interrogateError = null;
    setInterrogatePreview(previewUrl, previewUrl !== null);

    const unlistenDownload = await ipcListen(
      "interrogator:download_progress",
      (event) => {
        interrogateDownloadProgress = event.payload.done ? null : event.payload;
      },
    );
    const unlistenStage = await ipcListen("interrogator:stage", (event) => {
      interrogateStage = event.payload;
    });

    try {
      interrogateResult = await run();
    } catch (e) {
      console.error("Interrogation failed:", e);
      interrogateError = e instanceof Error ? e.message : String(e);
    } finally {
      interrogateLoading = false;
      interrogateStage = null;
      unlistenDownload();
      unlistenStage();
    }
  }

  /** Interrogate an in-memory image file (browser file input / drag-drop). */
  async function interrogateFileQuick(file: File) {
    const previewUrl = URL.createObjectURL(file);
    const bytes = new Uint8Array(await file.arrayBuffer());
    let binary = "";
    for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]);
    await runQuickInterrogation(previewUrl, () => interrogateImage(btoa(binary)));
  }

  /** Interrogate an image by filesystem path (Tauri dialog / native drop). */
  async function interrogatePathQuick(path: string) {
    let previewUrl: string | null = null;
    if (isTauri) {
      try {
        const { readFile } = await import("@tauri-apps/plugin-fs");
        const bytes = await readFile(path);
        previewUrl = URL.createObjectURL(new Blob([bytes]));
      } catch {
        previewUrl = null;
      }
    }
    await runQuickInterrogation(previewUrl, () => interrogateImagePath(path));
  }

  /** Interrogate whatever image is on the clipboard. */
  async function interrogatePasteQuick() {
    if (isBrowserMode) {
      try {
        const bytes = await readClipboardImageSafe();
        if (!bytes || bytes.length === 0) {
          showInterrogateQuickModal = false;
          showInterrogateModal = true;
          interrogateLoading = false;
          interrogateResult = null;
          interrogateError = locale.t("common.no_clipboard_image");
          return;
        }
        const blob = new Blob([new Uint8Array(bytes)], { type: "image/png" });
        const previewUrl = URL.createObjectURL(blob);
        const base64 = await new Promise<string>((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = () => resolve((reader.result as string).split(",")[1]);
          reader.onerror = () => reject(reader.error);
          reader.readAsDataURL(blob);
        });
        await runQuickInterrogation(previewUrl, () => interrogateImage(base64));
      } catch (e) {
        showInterrogateQuickModal = false;
        showInterrogateModal = true;
        interrogateLoading = false;
        interrogateResult = null;
        interrogateError = e instanceof Error ? e.message : String(e);
      }
      return;
    }
    // Read the pixels once more just for the preview; interrogation still
    // reads the clipboard natively. No preview is fine if this read fails.
    let previewUrl: string | null = null;
    try {
      const bytes = await readClipboardImageSafe();
      if (bytes.length > 0) previewUrl = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
    } catch {
      previewUrl = null;
    }
    await runQuickInterrogation(previewUrl, () => interrogateClipboard());
  }

  /** Tauri-only: pick an image via the native dialog, then interrogate it. */
  async function browseInterrogateQuick() {
    if (!isTauri) return;
    const { open } = await import("@tauri-apps/plugin-dialog");
    const selected = await open({
      multiple: false,
      filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] }],
    });
    if (!selected) return;
    await interrogatePathQuick(selected as string);
  }

  // Drag-hover-to-open: hovering a dragged image over the sidebar button for
  // ~1.5s pops the quick modal. Timer is shared by the HTML5 (browser) and
  // native Tauri drag paths below.
  const INTERROGATE_HOVER_MS = 1500;
  let interrogateHoverTimer: ReturnType<typeof setTimeout> | null = null;

  function startInterrogateHoverTimer() {
    if (interrogateHoverTimer || showInterrogateQuickModal) return;
    interrogateHoverTimer = setTimeout(() => {
      interrogateHoverTimer = null;
      showInterrogateQuickModal = true;
    }, INTERROGATE_HOVER_MS);
  }

  function cancelInterrogateHoverTimer() {
    if (interrogateHoverTimer) {
      clearTimeout(interrogateHoverTimer);
      interrogateHoverTimer = null;
    }
  }

  let unlistenInterrogateDragDrop: (() => void) | null = null;

  /** App-level native drag-drop wiring for the interrogate sidebar button/modal.
   *  Coexists with GenerationPage's own listener (multiple listeners are allowed;
   *  each hit-tests its own elements). */
  async function setupInterrogateTauriDragDrop() {
    if (!isTauri) return;
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const webview = getCurrentWebview();
    const scaleFactor = await getCurrentWindow().scaleFactor();

    const isOverButton = (cssX: number, cssY: number): boolean => {
      const rect = interrogateSidebarBtn?.getBoundingClientRect();
      if (!rect) return false;
      return cssX >= rect.left && cssX <= rect.right && cssY >= rect.top && cssY <= rect.bottom;
    };
    const isOverModal = (cssX: number, cssY: number): boolean => {
      const el = document.elementFromPoint(cssX, cssY);
      return !!(el as HTMLElement | null)?.closest?.("[data-interrogate-quick-modal]");
    };

    unlistenInterrogateDragDrop = await webview.onDragDropEvent(async (event) => {
      const payload = event.payload;
      if (payload.type === "enter" || payload.type === "over") {
        const cssX = payload.position.x / scaleFactor;
        const cssY = payload.position.y / scaleFactor;
        if (isOverButton(cssX, cssY)) {
          startInterrogateHoverTimer();
        } else {
          cancelInterrogateHoverTimer();
        }
      } else if (payload.type === "leave") {
        cancelInterrogateHoverTimer();
      } else if (payload.type === "drop") {
        const cssX = payload.position.x / scaleFactor;
        const cssY = payload.position.y / scaleFactor;
        cancelInterrogateHoverTimer();
        if (currentPage === "tagger") {
          const imgPaths = payload.paths.filter((p) => /\.(png|jpe?g|webp|gif|bmp)$/i.test(p));
          if (imgPaths.length > 0) {
            void tagger.addFilePaths(imgPaths);
            return;
          }
        }
        // Only claim the drop when it lands on the button or the open quick modal;
        // otherwise leave it to GenerationPage's drop handler.
        if (!isOverButton(cssX, cssY) && !(showInterrogateQuickModal && isOverModal(cssX, cssY))) return;
        const imgPath = payload.paths.find((p) => /\.(png|jpe?g|webp)$/i.test(p));
        if (!imgPath) return;
        await interrogatePathQuick(imgPath);
      }
    });
  }

  function boardLabel(image: OutputImage): string {
    return gallery.getBoard(image);
  }

  function assignBoard(image: OutputImage, board: string) {
    gallery.setBoard(image, board);
  }


  function parseSize(size?: string): { width: number; height: number } | null {
    if (!size) return null;
    const match = size.match(/^(\d+)x(\d+)$/i);
    if (!match) return null;
    const width = Number(match[1]);
    const height = Number(match[2]);
    if (!Number.isFinite(width) || !Number.isFinite(height)) return null;
    return { width, height };
  }

  function buildPngMetadata(
    params: GenerationParams,
    outputSize?: { width: number; height: number } | null,
    postProcessInfo?: NaiPostProcessInfo,
  ): Record<string, string> {
    // Re-append <segment:...> tags in canonical closed form so reimport/remix
    // restores them (the params prompt itself is segment-stripped).
    const positiveWithSegments = params.detail_segments?.length
      ? [params.positive_prompt, serializeSegmentTags(params.detail_segments)]
          .filter(Boolean)
          .join(", ")
      : params.positive_prompt;
    const metadata: Record<string, string> = {
      positive_prompt: positiveWithSegments,
      negative_prompt: params.negative_prompt,
      steps: String(params.steps),
      sampler: params.sampler_name,
      scheduler: params.scheduler,
      cfg: String(params.cfg),
      seed: String(params.seed),
      size: `${params.width}x${params.height}`,
      model: params.use_split_model ? (params.diffusion_model ?? "") : params.checkpoint,
      vae: params.vae ?? "",
      mode: params.mode,
      date: new Date().toISOString().split("T")[0] ?? "",
    };

    // A NovelAI standalone upscale is the one request whose params describe the
    // *input*: the API is told the source's size because that is what it scales
    // from, so `params.width/height` is the size before the 4x and recording it
    // makes the metadata panel report the old resolution for the new image.
    //
    // Scoped to that action deliberately. `size` is also what "Use these
    // settings" reads back into the generation panel, and for a ComfyUI run with
    // upscale_enabled the request size is exactly what should be reloaded.
    if (outputSize && params.novelai?.action === UPSCALE_ACTION) {
      metadata.size = `${outputSize.width}x${outputSize.height}`;
    }

    // Only include denoise for img2img/inpainting (txt2img is always 1.0)
    if (params.mode !== "txt2img") {
      metadata.denoise = String(params.denoise);
    }

    if (params.loras.length > 0) {
      metadata.loras = params.loras
        .map((l) => `${l.name}:${l.strength_model.toFixed(2)}:${l.strength_clip.toFixed(2)}`)
        .join(", ");
    }

    if (params.output_bit_depth !== "8bit") {
      metadata.bit_depth = params.output_bit_depth;
    }

    if (params.upscale_enabled) {
      if (params.upscale_method === NOVELAI_ENHANCE_UPSCALE_METHOD && params.novelai?.enhance) {
        const enh = params.novelai.enhance;
        const d = resolveEnhanceDenoise(enh);
        metadata.upscale_model = "NovelAI Enhance";
        metadata.upscale_scale = enh.scale;
        metadata.upscale_denoise = String(d.strength);
        metadata.mooshie_novelai_enhance_noise = String(d.noise);
        if (enh.use_advanced) {
          metadata.mooshie_novelai_enhance_advanced = "true";
        } else {
          metadata.mooshie_novelai_enhance_magnitude = String(enh.magnitude);
        }
      } else {
        if (params.upscale_method === "seedvr2") {
          metadata.upscale_model = "SeedVR2";
        } else if (params.upscale_method === "kandinsky_sr") {
          metadata.upscale_model = "Kandinsky ImageSR 2.0";
        } else if (params.upscale_denoise <= 0.001) {
          metadata.upscale_model = params.upscale_model
            ? `${params.upscale_model} (Pure Pixel)`
            : "Pure Pixel";
        } else {
          metadata.upscale_model = params.upscale_model ?? "";
        }
        metadata.upscale_scale = String(params.upscale_scale);
        metadata.upscale_denoise = String(params.upscale_denoise);
        metadata.mooshie_upscale_steps = String(params.upscale_steps);
        if (params.upscale_tiling) {
          metadata.mooshie_upscale_tiling = "true";
          metadata.mooshie_upscale_tile_size = String(params.upscale_tile_size);
        }
        if (params.upscale_soft_guidance) {
          metadata.mooshie_soft_guidance = String(params.upscale_soft_guidance_multiplier);
        }
      }
    }

    // MooshieUI-exclusive parameters
    metadata.mooshie_model_architecture = params.model_architecture;
    if (params.transparent_background) {
      metadata.mooshie_transparent_background = "true";
    }
    if (params.self_correction) {
      metadata.mooshie_self_correction = "true";
    }

    if (params.smart_guidance) {
      metadata.mooshie_smart_guidance = "true";
    }

    if (params.differential_diffusion) {
      metadata.mooshie_differential_diffusion = "true";
    }

    const cns =
      params.controlnets && params.controlnets.length > 0
        ? params.controlnets.filter((c) => c.enabled)
        : params.controlnet?.enabled
          ? [params.controlnet]
          : [];
    if (cns.length > 0) {
      const primary = cns[0];
      if (primary.preset) {
        metadata.mooshie_controlnet_preset = primary.preset;
      }
      const modelsList = cns
        .map((c) => c.controlnet_model)
        .filter((m): m is string => Boolean(m));
      if (modelsList.length > 0) {
        metadata.mooshie_controlnet_model =
          modelsList.length === 1 ? modelsList[0] : modelsList.join(", ");
      }
      metadata.mooshie_controlnet_strength =
        cns.length === 1
          ? String(primary.strength)
          : cns.map((c) => String(c.strength)).join(", ");
    }

    // Prompt scheduling — store as a separate metadata field, not inline in prompts
    const schedParts: string[] = [];
    for (const seg of params.positive_segments) {
      schedParts.push(`+${seg.text} [${Math.round(seg.start * 100)}%-${Math.round(seg.end * 100)}%]`);
    }
    for (const seg of params.negative_segments) {
      schedParts.push(`-${seg.text} [${Math.round(seg.start * 100)}%-${Math.round(seg.end * 100)}%]`);
    }
    if (schedParts.length > 0) {
      metadata.mooshie_prompt_schedule = schedParts.join(", ");
    }

    // NovelAI settings live in their own block, so the generic fields above
    // hold the ComfyUI values the local post-process would have used. Overwrite
    // the ones that have a NovelAI counterpart, and record the rest, so an
    // image that came back from NovelAI reads as a NovelAI image on reimport.
    //
    // Only a post-processed image is ever written with this map: a pure NovelAI
    // generation keeps NovelAI's own bytes (see `save_to_gallery_inner`) and is
    // read back through its chunks instead. The map still reaches SQLite either
    // way, which is what the in-app settings restore reads.
    const nai = params.novelai;
    if (nai) {
      metadata.mooshie_backend = "novelai";
      metadata.sampler = nai.sampler;
      metadata.scheduler = nai.noise_schedule;
      metadata.model = nai.model;
      metadata.mooshie_novelai_effort = nai.effort;
      metadata.mooshie_novelai_cfg_rescale = String(nai.cfg_rescale);
      metadata.mooshie_novelai_uncond_scale = String(nai.uncond_scale);
      metadata.mooshie_novelai_dynamic_thresholding = String(nai.dynamic_thresholding);
      metadata.mooshie_novelai_variety_plus = String(nai.variety_plus);
      metadata.mooshie_novelai_transparent_background = String(nai.transparent_background);
      metadata.mooshie_novelai_use_coords = String(nai.use_coords);
      metadata.mooshie_novelai_quality_toggle = String(nai.quality_toggle);
      metadata.mooshie_novelai_quality_preset = String(nai.quality_preset);
      metadata.mooshie_novelai_uc_preset = String(nai.uc_preset);
      metadata.mooshie_novelai_legacy_uc = String(nai.legacy_uc);
      if (params.mode === "img2img") {
        metadata.mooshie_novelai_strength = String(nai.strength);
        metadata.mooshie_novelai_noise = String(nai.noise);
      } else if (params.mode === "inpainting" || params.mode === "outpainting") {
        metadata.mooshie_novelai_inpaint_strength = String(nai.inpaint_strength);
        metadata.mooshie_novelai_focused_inpainting = String(nai.focused_inpainting);
      }
      const enabledCharacters = nai.characters.filter((c) => c.enabled && c.prompt.trim());
      if (enabledCharacters.length > 0) {
        metadata.mooshie_novelai_characters = JSON.stringify(enabledCharacters);
      }
      if (postProcessInfo) {
        if (postProcessInfo.local_refined || postProcessInfo.face_detailed) {
          // The reason this image no longer carries NovelAI's own signature: the
          // post-process pass re-encoded it, so novelai.net will not accept it back.
          metadata.mooshie_novelai_post_processed = "true";
        }
        if (postProcessInfo.local_refined && postProcessInfo.local_checkpoint) {
          metadata.mooshie_local_refiner = postProcessInfo.local_checkpoint;
        }
        if (postProcessInfo.local_refined && postProcessInfo.local_loras?.length) {
          metadata.mooshie_local_loras = postProcessInfo.local_loras
            .map((l) => `${l.name}:${l.strength_model.toFixed(2)}:${l.strength_clip.toFixed(2)}`)
            .join(", ");
        }
        if (postProcessInfo.face_engine) {
          metadata.mooshie_face_detail = postProcessInfo.face_engine;
        }
        if (postProcessInfo.local_refined && postProcessInfo.face_detailed && postProcessInfo.pass_order) {
          metadata.mooshie_local_pass_order = postProcessInfo.pass_order;
        }
      } else if (nai.local_post_process) {
        metadata.mooshie_novelai_post_processed = "true";
      }
    }

    return metadata;
  }

  type MetadataApplyMode = "settings" | "seed" | "remix";

  async function applyMetadataToGeneration(image: OutputImage, mode: MetadataApplyMode = "settings") {
    if (!image.gallery_filename) {
      gallery.showToast(locale.t("gallery.toast.metadata_only_saved"), "info");
      return;
    }

    try {
      const metadata = await readImageMetadata(image.gallery_filename);
      if (!metadata) {
        gallery.showToast(locale.t("gallery.toast.no_metadata"), "info");
        return;
      }

      image.metadata = metadata;
      lightboxMetadata = metadata;

      if (mode === "seed") {
        if (metadata.seed !== undefined) {
          // Assign the string as-is: Number() would round 63-bit seeds past 2^53.
          const seed = metadata.seed.trim();
          if (/^\d+$/.test(seed)) generation.seed = seed;
          gallery.showToast(locale.t("gallery.toast.applied_seed"), "success");
        } else {
          gallery.showToast(locale.t("gallery.toast.no_seed"), "info");
        }
        return;
      }

      // Mode before the prompts: image and video keep separate prompt buckets, so
      // switching modes swaps what is in the prompt boxes. Writing the prompt first
      // would park it in the bucket we are leaving and then overwrite it.
      if (metadata.mode === "txt2img" || metadata.mode === "img2img" || metadata.mode === "inpainting") {
        generation.mode = metadata.mode;
      }

      if (metadata.positive_prompt !== undefined) generation.positivePrompt = metadata.positive_prompt;
      if (metadata.negative_prompt !== undefined) generation.negativePrompt = metadata.negative_prompt;
      if (metadata.steps !== undefined) generation.steps = Number(metadata.steps) || generation.steps;
      if (metadata.sampler !== undefined) generation.samplerName = metadata.sampler;
      if (metadata.scheduler !== undefined) generation.scheduler = metadata.scheduler;
      if (metadata.cfg !== undefined) generation.cfg = Number(metadata.cfg) || generation.cfg;
      if (metadata.denoise !== undefined) generation.denoise = Number(metadata.denoise) || generation.denoise;

      const size = parseSize(metadata.size);
      if (size) {
        generation.width = size.width;
        generation.height = size.height;
      }

      if (metadata.mode === "txt2img" || metadata.mode === "img2img" || metadata.mode === "inpainting") {
        generation.mode = metadata.mode;
      }

      if (metadata.model && models.checkpoints.includes(metadata.model)) {
        generation.checkpoint = metadata.model;
      }

      if (metadata.vae !== undefined) {
        generation.vae = metadata.vae;
      }

      // LoRAs — stored as "name:strength_model:strength_clip, ..."
      if (metadata.loras !== undefined) {
        const parsed: { name: string; strength_model: number; strength_clip: number }[] = [];
        for (const entry of metadata.loras.split(",")) {
          const trimmed = entry.trim();
          if (!trimmed) continue;
          const parts = trimmed.split(":");
          const name = parts[0]?.trim();
          if (!name) continue;
          parsed.push({
            name,
            strength_model:
              parts[1] !== undefined && Number.isFinite(parseFloat(parts[1]))
                ? parseFloat(parts[1])
                : 1.0,
            strength_clip:
              parts[2] !== undefined && Number.isFinite(parseFloat(parts[2]))
                ? parseFloat(parts[2])
                : 1.0,
          });
        }
        // Only keep LoRAs that exist in the current model list
        const valid = parsed.filter((l) => models.loras.includes(l.name));
        generation.loras = valid.map((l) => ({
          name: l.name,
          strength_model: l.strength_model,
          strength_clip: l.strength_clip,
          enabled: true,
        }));
      } else {
        // No LoRAs in metadata — clear any active selection.
        generation.loras = [];
      }

      // MooshieUI-exclusive params round-trip
      if (metadata.mooshie_self_correction !== undefined) {
        generation.selfCorrection = metadata.mooshie_self_correction === "true";
      }
      if (metadata.mooshie_smart_guidance !== undefined) {
        generation.smartGuidance = metadata.mooshie_smart_guidance === "true";
      }
      if (metadata.mooshie_differential_diffusion !== undefined) {
        generation.differentialDiffusion = metadata.mooshie_differential_diffusion === "true";
      }
      if (metadata.mooshie_controlnet_preset !== undefined) {
        generation.controlnetPreset = metadata.mooshie_controlnet_preset;
      }
      if (metadata.mooshie_controlnet_model !== undefined) {
        generation.controlnetModel = metadata.mooshie_controlnet_model.split(",")[0]?.trim() || null;
      }
      if (metadata.mooshie_controlnet_strength !== undefined) {
        const firstStrength = Number(metadata.mooshie_controlnet_strength.split(",")[0]?.trim());
        generation.controlnetStrength = Number.isFinite(firstStrength) && firstStrength > 0
          ? firstStrength
          : generation.controlnetStrength;
      }

      if (mode === "remix") {
        generation.seed = "-1";
        gallery.showToast(locale.t("gallery.toast.loaded_remix"), "success");
        return;
      }

      if (metadata.seed !== undefined && /^\d+$/.test(metadata.seed.trim())) {
        generation.seed = metadata.seed.trim();
      }
      gallery.showToast(locale.t("gallery.toast.applied_settings"), "success");
    } catch (e) {
      console.error("Failed to apply metadata:", e);
      gallery.showToast(locale.t("gallery.toast.failed_metadata"), "error");
    }
  }

  /** Recover output images from the server temp cache (browser mode) when the
   *  output_image SSE event was dropped or its fetch failed. Without this the
   *  blurry progress frame stays as the displayed result. The `_temp_image`
   *  endpoint transcodes JXL to WebP, so the blobs are always displayable. */
  async function recoverMissingOutputImages(
    promptId: string,
    images: Array<{ blob: Blob; url: string; tempFilename?: string; displayTempFilename?: string }>,
  ): Promise<void> {
    if (isTauri) return;
    try {
      const recovered = await recoverPromptOutputs(promptId);
      for (const imgRef of recovered.images) {
        const tempFn = imgRef.temp_filename?.trim();
        if (!tempFn) continue;
        progress.registerPromptOutput(promptId, tempFn);
        try {
          const resp = await fetch(
            `/internal-api/_temp_image/${encodeURIComponent(tempFn)}`,
            { headers: authHeaders() },
          );
          if (resp.ok) {
            const blob = await resp.blob();
            const url = URL.createObjectURL(blob);
            images.push({ blob, url, tempFilename: tempFn });
          }
        } catch { /* individual image fetch failed */ }
      }
    } catch { /* recovery command failed */ }
  }

  /**
   * Finalize images received via WebSocket during generation.
   * MooshieSaveImage sends PNG bytes directly over WS — no disk round-trip.
   */
  async function prepareLatestInpaintResult(image: OutputImage, sourceVersion: number) {
    try {
      const prepared = await prepareOutputImageForEditMode(image, "inpainting");
      const normalized = prepared.normalized;
      if (!normalized) return;

      const response = await uploadImageBytes(prepared.uploadBytes, prepared.uploadFilename, generation.isNovelAi || generation.isComfyPartner);
      if (
        generation.mode !== "inpainting" ||
        !canvas.isCanvasMode ||
        canvas.inpaintSourceVersion !== sourceVersion
      ) {
        URL.revokeObjectURL(normalized.previewUrl);
        return;
      }
      // Display-only: preview the result without advancing the base, so the next
      // "Generate" re-rolls the original base + mask. "Apply" promotes it later.
      canvas.setPendingInpaintResult({
        previewUrl: normalized.previewUrl,
        width: normalized.width,
        height: normalized.height,
        uploadedInputName: response.name,
        owned: true,
      });
    } catch (e) {
      console.error("Failed to prepare latest inpaint result:", e);
    }
  }

  /**
   * A prompt this page only adopted from a queue update was queued by another
   * client (a second admin tab, a phone over LAN) that saves it itself, with
   * its params. Every admin client gets every completion, so give that save a
   * moment to land and reuse it. A page that queued the prompt and was then
   * reloaded finds no other save and still saves its own copy.
   */
  async function savedByAnotherClient(
    item: { restored?: boolean },
    promptId: string,
    imageCount: number,
  ): Promise<string[] | null> {
    if (!item.restored || imageCount === 0) return null;
    const files = await gallery.waitForSavedElsewhere(promptId, 8000);
    if (files) console.log("[gallery] prompt saved by another client, not saving again:", promptId, files);
    return files;
  }

  function finalizeOutputImages(
    promptId: string,
    mode: GenerationMode,
    wasUpscaled: boolean,
    params: GenerationParams | null,
    images: Array<{
      blob: Blob;
      url: string;
      tempFilename?: string;
      displayTempFilename?: string;
      width?: number;
      height?: number;
    }>,
    generationTimeMs?: number,
    tabId?: string,
    savedElsewhere?: string[] | null,
  ) {
    if (images.length === 0) return;

    const created: OutputImage[] = images.map((img, i) => {
      const ext =
        img.blob.type === "image/jxl" ? "jxl" : img.blob.type === "image/webp" ? "webp" : "png";
      return {
        filename: `${promptId}_${i}.${ext}`,
        subfolder: "",
        type: "output",
        prompt_id: promptId,
        generation_mode: mode,
        is_upscaled: wasUpscaled,
        url: img.url,
        sessionBlob: img.blob,
        tempFilename: img.tempFilename,
        displayTempFilename: img.displayTempFilename,
        file_size_bytes: img.blob.size,
        generated_at_ms: Date.now(),
        generationTimeMs,
      };
    });

    // Write through the gallery's own objects from here on: a write to
    // `created` (the saved filename, metadata) never reaches them. See addImages().
    const newImages = gallery.addImages(created);
    progress.setLastOutputForMode(mode, newImages[0]?.url ?? null, tabId);
    if (mode === "inpainting" && generation.mode === "inpainting" && canvas.isCanvasMode && newImages[0]) {
      const sourceVersion = canvas.inpaintSourceVersion;
      void prepareLatestInpaintResult(newImages[0], sourceVersion);
    }

    // One size for the batch: every image in a run comes back the same size,
    // and the metadata map is shared by all of them below.
    const first = images[0];
    const outputSize =
      first?.width && first?.height ? { width: first.width, height: first.height } : null;
    const postProcessInfo = postProcessInfoByPrompt.get(promptId);
    postProcessInfoByPrompt.delete(promptId);
    const metadata = params ? buildPngMetadata(params, outputSize, postProcessInfo) : undefined;
    const layerArch = params?.model_architecture;
    const perImageMetadata =
      layerArch && isMingLayerFamily(layerArch) && newImages.length > 1
        ? newImages.map((_, i) => ({
            ...(metadata ?? {}),
            mooshie_model_architecture: layerArch,
            mooshie_transparent_background: "true",
            mooshie_layer_index: String(i + 1),
            mooshie_layer_count: String(newImages.length),
          }))
        : undefined;
    for (let i = 0; i < newImages.length; i++) {
      newImages[i]!.metadata = perImageMetadata ? perImageMetadata[i]! : (metadata ?? null);
    }

    // In browser mode, embed metadata into the blob URLs immediately so that
    // right-click → Copy Image has stealth alpha from the start (no waiting
    // for persistImages to finish).  Uses the temp file path on the server to
    // avoid serializing multi-MB images as JSON number arrays.
    if (isBrowserMode && metadata) {
      for (let i = 0; i < images.length; i++) {
        const img = images[i]!;
        const outputImage = newImages[i]!;
        if (img.tempFilename) {
          embedTempMetadata(img.tempFilename, perImageMetadata?.[i] ?? metadata, outputImage);
        }
      }
    }

    // Pass blobs and temp filenames so persistImages can use the most efficient path
    const blobs = images.map((img) => img.blob);
    const tempFilenames = images.map((img) => img.tempFilename);
    console.log("[finalizeOutputImages] images:", newImages.length, "blob[0].type:", blobs[0]?.type, "blob[0].size:", blobs[0]?.size, "filename[0]:", newImages[0]?.filename);
    if (savedElsewhere) {
      // The client that queued this prompt already saved it, with its
      // metadata. Show that copy rather than writing a second one.
      void gallery.adoptSavedImages(newImages, savedElsewhere);
    } else {
      gallery.persistImages(newImages, metadata, blobs, generation.metadataMode, tempFilenames, perImageMetadata);
    }
    if (generation.finishSound) playFinishChime();
    showGenerationDoneToast(newImages);

    // An enhance, a set of variations or an upscale replaces what the lightbox
    // is showing: the source is what was being looked at, and the result is the
    // point of the click.  Placed here rather than further down because the
    // artist-preview and style-thumbnail blocks below return early.
    if (gallery.takeLightboxFollow(promptId)) {
      if (gallery.lightboxOpen && newImages[0]) {
        console.log("[lightbox] follow", promptId, "->", newImages[0].filename);
        void gallery.openLightbox(newImages[0]);
      } else {
        console.log("[lightbox] follow skipped, lightbox closed before", promptId, "landed");
      }
    }

    // A saved character's generated portrait or reference goes back to its card.
    const imageClaim = savedCharacters.resolveImageClaim(promptId);
    if (imageClaim !== null && newImages[0]) {
      if (imageClaim.target === "reference") {
        void applyCharacterGeneratedReference(imageClaim.cardId, newImages[0], {
          description: imageClaim.description,
          enablePr: imageClaim.enablePr,
          framing: imageClaim.framing,
        });
      } else {
        void applyCharacterPortrait(imageClaim.cardId, newImages[0]);
      }
    }

    // Route a finished Style Creator card back to its round. Must run before
    // the artist-preview block, which is followed by an early return.
    const creatorCard = styleCreator.resolve(promptId);
    if (creatorCard !== null) {
      const cardImage = newImages[0];
      if (cardImage) styleCreator.record(creatorCard, cardImage);
      else styleCreator.failAll();
    }

    // Route a finished Scenes keyframe back to its shot as that shot's
    // reference image, once it has a gallery filename the video job can read.
    const keyframeShot = animeScene.resolveKeyframe(promptId);
    if (keyframeShot !== null) {
      const keyframe = newImages[0];
      const persistPromise = keyframe ? gallery.getPersistPromise(keyframe) : null;
      if (keyframe && persistPromise) {
        void persistPromise
          .then((galleryFilename) => {
            if (galleryFilename) {
              animeScene.recordKeyframe(keyframeShot, galleryFilename, keyframe.thumbnailUrl ?? keyframe.url ?? null);
            } else {
              animeScene.failKeyframe(locale.t("scene.keyframe.not_saved"));
            }
          })
          .catch(() => animeScene.failKeyframe(locale.t("scene.keyframe.not_saved")));
      } else {
        animeScene.failKeyframe(locale.t("scene.keyframe.not_saved"));
      }
    }

    // Route a finished artist-preview generation back to its placeholder card.
    // Must run before the style-thumbnail block below, which returns early.
    const previewTarget = artistLocalPreviews.resolve(promptId);
    if (previewTarget) {
      if (isNovelAiModel(params?.checkpoint)) {
        void novelai.refreshSubscription();
      }
      const firstImage = newImages[0];
      if (!firstImage) {
        artistLocalPreviews.fail(previewTarget.slug, previewTarget.variant);
      } else {
        const persistPromise = gallery.getPersistPromise(firstImage);
        if (persistPromise) {
          void persistPromise
            .then((galleryFilename) => {
              if (galleryFilename) {
                artistLocalPreviews.record(
                  previewTarget.slug,
                  previewTarget.variant,
                  galleryFilename,
                );
              } else {
                artistLocalPreviews.fail(previewTarget.slug, previewTarget.variant);
              }
            })
            .catch(() => artistLocalPreviews.fail(previewTarget.slug, previewTarget.variant));
        } else {
          artistLocalPreviews.fail(previewTarget.slug, previewTarget.variant);
        }
      }
    }

    // A style with no thumbnail can ask the next generation to become one
    // (the regenerate button in the style list). Two things get stored: a
    // small data URL, which renders the tile instantly and outlives the
    // gallery entry, and the gallery filename, which lets the lightbox show
    // the picture at full resolution instead of upscaling the tile.
    if (stylesStore.pendingThumbnail?.promptId === promptId) {
      const styleId = stylesStore.pendingThumbnail.styleId;
      stylesStore.pendingThumbnail = null; // Clear immediately
      const firstImage = newImages[0];
      if (firstImage) {
        void (async () => {
          try {
            // `url` first: for a JXL generation it is the WebP blob the
            // session already decoded, and the raw JXL blob would not load.
            const source = firstImage.url ?? firstImage.sessionBlob ?? firstImage.fullImageUrl;
            if (!source) return;
            const dataUrl = await resizeImageToDataUrl(source);
            const galleryFilename =
              (await gallery.getPersistPromise(firstImage)) ?? firstImage.gallery_filename ?? null;
            stylesStore.setThumbnail(styleId, dataUrl, galleryFilename);
          } catch (e) {
            console.error("Failed to set style thumbnail:", e);
          }
        })();
      }
    }
  }

  function clearGenerationDoneToastTimers() {
    if (generationDoneToastTimer) clearTimeout(generationDoneToastTimer);
    if (generationDoneToastClearTimer) clearTimeout(generationDoneToastClearTimer);
    generationDoneToastTimer = null;
    generationDoneToastClearTimer = null;
  }

  function viewingGeneratePage(): boolean {
    return currentPage === "generate";
  }

  function dismissGenerationDoneToast() {
    if (!generationDoneToast || generationDoneToast.leaving) return;
    if (generationDoneToastTimer) clearTimeout(generationDoneToastTimer);
    generationDoneToastTimer = null;
    generationDoneToast = { ...generationDoneToast, leaving: true };
    generationDoneToastClearTimer = setTimeout(() => {
      generationDoneToast = null;
      generationDoneToastClearTimer = null;
    }, GENERATION_DONE_TOAST_EXIT_MS);
  }

  function showGenerationDoneToast(images: OutputImage[]) {
    if (images.length === 0 || viewingGeneratePage()) return;
    const image = images.find((candidate) => candidate.url) ?? images[0];
    if (!image?.url) return;

    notifications.addLocalNotification({
      title: locale.t("generation.toast.image_ready"),
      body: images.length > 1
        ? locale.t("generation.notification.images_ready_body", { count: images.length })
        : locale.t("generation.notification.image_ready_body"),
      kind: "success",
    });

    const osBody = images.length > 1
      ? locale.t("notifications.os.generation_done.body", { count: String(images.length) })
      : locale.t("notifications.os.generation_done.body_single");
    void maybeOsNotify(locale.t("notifications.os.generation_done.title"), osBody);

    clearGenerationDoneToastTimers();
    generationDoneToast = {
      id: ++generationDoneToastSeq,
      imageUrl: image.url,
      leaving: false,
    };
    generationDoneToastTimer = setTimeout(
      dismissGenerationDoneToast,
      GENERATION_DONE_TOAST_VISIBLE_MS,
    );
  }

  /**
   * Fire an OS notification if the user has enabled them and the
   * onlyWhenUnfocused condition (if set) is satisfied.
   */
  async function maybeOsNotify(title: string, body?: string): Promise<void> {
    if (!generation.osNotificationsEnabled) return;
    if (generation.osNotifyOnlyWhenUnfocused) {
      const unfocused = await isWindowUnfocused();
      if (!unfocused) return;
    }
    void notifyOs({ title, body });
  }

  function openGenerateFromDoneToast() {
    currentPage = "generate";
    dismissGenerationDoneToast();
  }

  $effect(() => {
    if (generationDoneToast && viewingGeneratePage()) {
      dismissGenerationDoneToast();
    }
  });

  /**
   * Embed metadata into a temp image on the server and upgrade the blob URL.
   * Runs async in the background — the image is already visible (blob URL),
   * this just replaces it with a metadata-embedded version.
   */
  async function embedTempMetadata(
    tempFilename: string,
    metadata: Record<string, string>,
    image: OutputImage,
  ) {
    try {
      const resp = await fetch("/internal-api/_embed_temp_metadata", {
        method: "POST",
        headers: { "content-type": "application/json", ...authHeaders() },
        body: JSON.stringify({
          tempFilename,
          metadata,
          metadataMode: generation.metadataMode,
        }),
      });
      if (!resp.ok) return;
      const result = await resp.json();
      const newTempFilename = result.tempFilename;
      if (!newTempFilename) return;

      // Fetch the metadata-embedded image as a new blob URL
      const imgResp = await fetch(
        `/internal-api/_temp_image/${encodeURIComponent(newTempFilename)}`,
        { headers: authHeaders() },
      );
      if (!imgResp.ok) return;
      const newBlob = await imgResp.blob();
      const newUrl = URL.createObjectURL(newBlob);

      // Revoke old blob URL and update the image
      const oldUrl = image.url;
      image.url = newUrl;
      image.sessionBlob = newBlob;
      image.tempFilename = newTempFilename;
      image.displayTempFilename = undefined;
      image.file_size_bytes = newBlob.size;

      // If the lightbox is showing this image's old blob URL, upgrade it
      if (gallery.lightboxOpen && gallery.lightboxUrl === oldUrl) {
        gallery.lightboxUrl = newUrl;
      }

      // Update progress store references so PreviewImage doesn't try to
      // load the revoked blob URL via displayImage / lastOutputImage.
      if (oldUrl) {
        progress.replaceOutputUrl(oldUrl, newUrl);
        window.setTimeout(() => {
          if (!gallery.sessionImages.some((img) => img.url === oldUrl)) {
            URL.revokeObjectURL(oldUrl);
          }
        }, 30_000);
      }

      // Trigger Svelte reactivity so lazyThumbnail actions pick up the new URL
      gallery.images = [...gallery.images];
      gallery.sessionImages = [...gallery.sessionImages];
    } catch (e) {
      // Non-critical — the image is still visible, just without embedded metadata
      console.warn("[embedTempMetadata] failed:", e);
    }
  }

  /**
   * Stitch completed grid cell images into a single XYZ-style grid image
   * with per-cell labels and a single MooshieUI watermark.
   */
  async function stitchGrid(
    cellImages: { blob: Blob; url: string }[],
    rows: number,
    cols: number,
    cellLabels: string[],
    mode: GenerationMode,
  ) {
    try {
      const loadImg = (src: string) => new Promise<HTMLImageElement>((resolve, reject) => {
        const img = new Image();
        img.onload = () => resolve(img);
        img.onerror = reject;
        img.src = src;
      });

      const includeBranding = !brandingHidden();
      const logoSource = resolveThemeLogoUrl();
      const imgElements = await Promise.all(cellImages.map(({ url }) => loadImg(url)));
      const logoImg = includeBranding
        ? await loadImg(logoSource).catch(() => loadImg(logoUrl)).catch(() => null)
        : null;

      const cellW = Math.max(...imgElements.map(img => img.naturalWidth));
      const cellH = Math.max(...imgElements.map(img => img.naturalHeight));
      const gap = 4;
      const fontSize = Math.max(14, Math.round(cellW * 0.028));
      const labelFont = `600 ${fontSize}px sans-serif`;
      const labelH = fontSize + 10;

      // Reserve footer space for the watermark below the grid (when branding is enabled)
      const wmSize = Math.max(20, Math.round(cellW * 0.045));
      const wmFont = `600 ${Math.round(wmSize * 0.8)}px sans-serif`;
      const wmPad = Math.round(wmSize * 0.5);
      const footerH = includeBranding ? wmSize + wmPad * 2 + wmPad : 0;

      const totalW = cols * cellW + (cols - 1) * gap;
      const totalH = rows * (labelH + cellH) + (rows - 1) * gap + footerH;

      const cvs = document.createElement("canvas");
      cvs.width = totalW;
      cvs.height = totalH;
      const ctx = cvs.getContext("2d")!;
      ctx.fillStyle = "#000";
      ctx.fillRect(0, 0, totalW, totalH);

      // Draw each cell with its label above
      for (let i = 0; i < imgElements.length; i++) {
        const r = Math.floor(i / cols);
        const c = i % cols;
        const x = c * (cellW + gap);
        const y = r * (labelH + cellH + gap);

        // Per-cell label
        const label = cellLabels[i] ?? "";
        if (label) {
          ctx.font = labelFont;
          ctx.textAlign = "center";
          ctx.textBaseline = "top";
          ctx.fillStyle = "#e5e5e5";
          ctx.fillText(label, x + cellW / 2, y + 3, cellW - 8);
        }

        // Cell image
        const img = imgElements[i]!;
        const ox = (cellW - img.naturalWidth) / 2;
        const oy = (cellH - img.naturalHeight) / 2;
        ctx.drawImage(img, x + ox, y + labelH + oy);
      }

      if (includeBranding && logoImg) {
        ctx.font = wmFont;
        const textW = ctx.measureText("MooshieUI").width;
        const pillW = wmSize + 6 + textW + wmPad * 2;
        const pillH = wmSize + wmPad;
        const gridBottom = rows * (labelH + cellH) + (rows - 1) * gap;
        const pillX = wmPad;
        const pillY = gridBottom + (footerH - pillH) / 2;

        ctx.fillStyle = "rgba(0, 0, 0, 0.6)";
        ctx.beginPath();
        ctx.roundRect(pillX, pillY, pillW, pillH, 6);
        ctx.fill();

        const lx = pillX + wmPad;
        const ly = pillY + (pillH - wmSize) / 2;
        ctx.drawImage(logoImg, lx, ly, wmSize, wmSize);

        ctx.font = wmFont;
        ctx.fillStyle = "rgba(255, 255, 255, 0.85)";
        ctx.textAlign = "left";
        ctx.textBaseline = "middle";
        ctx.fillText("MooshieUI", lx + wmSize + 6, pillY + pillH / 2);
      }

      const gridBlob = await new Promise<Blob>((resolve, reject) => {
        cvs.toBlob(
          (b) => b ? resolve(b) : reject(new Error("toBlob failed")),
          "image/png",
        );
      });

      const gridUrl = URL.createObjectURL(gridBlob);
      const gridPromptId = `grid_${Date.now()}`;

      const gridEntry: OutputImage = {
        filename: `${gridPromptId}.png`,
        subfolder: "",
        type: "output",
        prompt_id: gridPromptId,
        generation_mode: mode,
        is_upscaled: false,
        url: gridUrl,
        file_size_bytes: gridBlob.size,
        generated_at_ms: Date.now(),
      };

      // Save through the gallery's copy, as finalizeOutputImages does.
      const gridImage = gallery.addImages([gridEntry])[0]!;
      gallery.persistImages([gridImage], undefined, [gridBlob], generation.metadataMode);
      // Mirror the single-image path (finalizeOutputImages) so a completed grid
      // also surfaces a done toast / notification when off the generate page.
      showGenerationDoneToast([gridImage]);
    } catch (e) {
      console.error("Grid stitching failed:", e);
    }
  }

  /**
   * Save an image to a directory when manualSaveMode is on.
   * 0 dirs → native save-as dialog. 1 dir → save directly. 2+ dirs → show picker.
   */
  function saveToDir(image: OutputImage) {
    const dirs = generation.autoSaveDirs.filter(Boolean);
    if (dirs.length === 0) {
      gallery.saveImageAs(image);
    } else if (dirs.length === 1) {
      gallery.saveImageToDir(image, dirs[0]!);
    } else {
      dirPickerImage = image;
    }
  }

  // Keep explicit Target GPU worker synced with api.ts helpers.
  $effect(() => {
    setActiveTargetWorkerId(generation.isNovelAi || generation.isComfyPartner ? null : generation.targetWorker);
  });

  let cleanupRangeProgress: (() => void) | null = null;

  onMount(async () => {
    cleanupRangeProgress = installRangeProgressSync();
    // Start heartbeat in browser mode to keep backend alive
    startHeartbeat();
    idle.start();
    // Registered model architectures (labels, presets, downloads). Static
    // data from the backend; ModelSelector retries if this runs before login.
    void architectures.load();

    // Native drag-drop wiring for the interrogate sidebar button (Tauri only).
    setupInterrogateTauriDragDrop();

    // Suppress the native WebView context menu (the "Share", "Save As" (html),
    // "Print" and "Send link to..." entries that point at tauri.localhost and make
    // no sense in-app) everywhere except editable text, where the native
    // copy/paste/spellcheck menu is still useful. App-specific right-click menus
    // (gallery/session images, artist tags) call preventDefault themselves and are
    // unaffected — this only blocks the default menu where nothing else handles it (#392).
    window.addEventListener("contextmenu", (e) => {
      const target = e.target as HTMLElement | null;
      if (target?.closest('input, textarea, [contenteditable="true"]')) return;
      e.preventDefault();
    });

    // Restore window maximize state (Tauri only)
    if (isTauri) {
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const raw = localStorage.getItem(WIN_STATE_KEY);
        if (raw) {
          const { maximized } = JSON.parse(raw) as { maximized?: boolean };
          if (maximized) await getCurrentWindow().maximize();
        }
        // Persist maximize/restore changes
        await getCurrentWindow().onResized(async () => {
          const maximized = await getCurrentWindow().isMaximized();
          saveWindowMaximized(maximized);
        });
      } catch {}
    }

    gallery.loadViewPrefs();
    downloads.init();
    notifications.startPolling();

    // Check auth for browser mode LAN access (before any ipcInvoke calls)
    const authOk = await checkAuth();
    if (!authOk) return;

    void imageEditor.refreshRecoverableDraft();
    void canvas.refreshRecoverableDraft();

    // "Rerun setup" from Settings sets a one-shot flag and reloads. check_setup
    // would otherwise auto-recover the completion marker and skip the wizard, so
    // honor the flag here and force it. Running in a fresh session also avoids
    // re-registering initApp()'s listeners; initApp runs after the wizard finishes.
    if (localStorage.getItem("mooshieui_force_setup") === "1") {
      localStorage.removeItem("mooshieui_force_setup");
      setupComplete = false;
      return;
    }

    // Check if first-run setup is needed
    try {
      setupComplete = await ipcInvoke<boolean>("check_setup");
    } catch {
      setupComplete = false;
    }

    if (!setupComplete) return;

    // Setup already done — initialize the main app
    await initApp();
    whatsNew.checkOnStartup(appVersion);
  });

  async function onSetupDone(selectedMode: "app" | "browser") {
    if (isTauri && selectedMode === "browser") {
      try {
        console.log("Setup selected browser mode, switching UI now...");
        startupStatus = locale.t("app.status.connecting");
        startupStatusKind = "connecting";
        await ipcInvoke("switch_to_browser_mode");
        return;
      } catch (e) {
        console.error("Failed to switch to browser mode after setup:", e);
        const message = locale.t("app.status.failed_to_start", { message: String(e) });
        setupComplete = true;
        await initApp();
        startupStatus = message;
        startupStatusKind = "error";
        gallery.showToast(message, "error", true);
        return;
      }
    }
    setupComplete = true;
    await initApp();
  }

  let autoStartEnabled = $state(true); // will be read from config
  let managedComfyui = $state(false);

  /**
   * Manual save mode is owned by the frontend store. Rust only keeps a mirror
   * in AppConfig so the video output path (written server-side) can honour it,
   * so push the restored value whenever the two disagree.
   */
  async function syncManualSaveModeToConfig() {
    try {
      const cfg = await getConfig();
      if ((cfg.manual_save_mode ?? false) !== generation.manualSaveMode) {
        await updateConfig({ ...cfg, manual_save_mode: generation.manualSaveMode });
      }
    } catch {
      // Config not ready; the settings toggle re-syncs on the next change.
    }
  }

  let appDestroyed = false;
  let deepLinksInitialized = false;
  let unlistenDeepLink: (() => void) | null = null;
  let unlistenExtensionAction: (() => void) | null = null;
  let extensionPicker = $state<ExtensionPickerRequest | null>(null);
  let extensionPickerBusy = $state(false);
  let startupUnlockTimer: ReturnType<typeof setTimeout> | null = null;

  function closeExtensionPicker() {
    if (extensionPicker?.previewUrl.startsWith("blob:")) {
      URL.revokeObjectURL(extensionPicker.previewUrl);
    }
    extensionPicker = null;
  }

  function extensionRouterCallbacks() {
    return {
      navigate: (page: ExtensionPrimaryPage) => {
        currentPage = page;
      },
      openPicker: (req: ExtensionPickerRequest) => {
        if (extensionPicker?.tempFilename === req.tempFilename) {
          if (req.previewUrl.startsWith("blob:")) {
            URL.revokeObjectURL(req.previewUrl);
          }
          return;
        }
        closeExtensionPicker();
        extensionPicker = req;
      },
    };
  }

  async function pickExtensionTarget(target: ExtensionImageTarget) {
    const req = extensionPicker;
    if (!req || extensionPickerBusy) return;
    extensionPickerBusy = true;
    try {
      await dispatchExtensionImageTarget(
        target,
        req.bytes,
        req.filename,
        req.mimeType,
        extensionRouterCallbacks(),
      );
    } catch (err) {
      console.error("[extension-bridge] Picker action failed:", err);
      gallery.showToast(locale.t("extension_import.action_failed"), "error");
    } finally {
      extensionPickerBusy = false;
      closeExtensionPicker();
    }
  }

  function clearStartupUnlockFailsafe() {
    if (startupUnlockTimer) {
      clearTimeout(startupUnlockTimer);
      startupUnlockTimer = null;
    }
  }

  function armStartupUnlockFailsafe() {
    clearStartupUnlockFailsafe();
    startupUnlockTimer = setTimeout(() => {
      startupUnlockTimer = null;
      if (!comfyuiUpdate.updating) {
        startup.locked = false;
      }
    }, 120_000);
  }

  async function initApp() {
    // Block interaction until ComfyUI is reachable. Settings load asynchronously,
    // and a save triggered mid-load would persist in-memory defaults over the
    // restored values; model-family detection is in flight over the same window.
    startup.locked = true;
    startupStatus = locale.t("app.startup.loading_settings");
    startupStatusKind = "starting";
    // Never let the lock stick if no unlock path is reached (unreachable server,
    // dropped event); the banner still reports the real startup state.
    armStartupUnlockFailsafe();

    // Apply UI preferences (theme, font scale) immediately
    try {
      const cfg = await getConfig();
      applyTheme(cfg);
      applyFontScale(cfg.font_scale);
      autoStartEnabled = cfg.auto_start !== false;
      managedComfyui = cfg.server_mode === "autolaunch";
      comfyServerUrl = cfg.server_url || `http://127.0.0.1:${cfg.server_port ?? 18288}`;
    } catch {
      // Config not ready yet, defaults are fine
    }

    // Load persisted settings
    await Promise.all([generation.loadSettings(), autocomplete.loadSettings(), locale.loadSettings()]);
    // Wildcard files are read once up front so `__name__` resolves on the first Generate.
    void wildcards.load();
    // After the generation load, which restores the active tab's live settings.
    await generationTabs.load();
    void music.loadLibrary();
    // The NovelAI key flag gates the Opus subscription fetch behind the Anlas
    // estimate. ModelSelector also seeds it, but it lives in the right panel,
    // so with that panel collapsed the flag stayed off and the Generate badge
    // quoted full price to Opus accounts until the panel was opened.
    void novelai.refresh();
    await syncManualSaveModeToConfig();
    startupStatus = locale.t("app.status.starting_comfyui");

    // Pull the user's shared saved data (one copy for desktop and browser
    // mode, merging this mode's old separate copy in on its first start) once
    // local settings have loaded and the auth token is available.
    const prefsSyncReady = prefsSync.loadAndApply().then(syncManualSaveModeToConfig);

    // Wait for prefsSync to settle before applying cold-start deep links so
    // server-synced settings do not overwrite the inserted artist tags.
    if (isTauri && !isBrowserMode && !deepLinksInitialized) {
      deepLinksInitialized = true;
      void prefsSyncReady
        .finally(async () => {
          if (appDestroyed) return;
          const unlisten = await ipcListen("mooshieui:deep-link", (event: any) => {
            if (typeof event.payload === "string") handleDeepLinkUrl(event.payload);
          });
          if (appDestroyed) {
            unlisten();
            return;
          }
          unlistenDeepLink = unlisten;
          const pendingUrl = await takePendingDeepLink();
          if (!appDestroyed && pendingUrl) {
            handleDeepLinkUrl(pendingUrl);
          }
        })
        .catch((err) => console.warn("[deep-link] Failed to initialize deep-link listener:", err));
    }

    // Prompt assistant: detect hardware + pre-select recommended model at launch.
    promptAssistant.init();
    void comfyCredits.ensureLoaded();

    // Set up event listeners BEFORE starting so we don't miss events
    await Promise.all([
      ipcListen("comfyui:connection", (event: any) => {
        console.log("Connection event:", event.payload);
        if (event.payload?.on_demand && (models.hasLocalWorker || (event.payload?.worker_id ?? 0) > 0)) {
          void models.refreshWorkers();
          return;
        }
        connection.connected = event.payload.connected;
        if (event.payload.connected) {
          startup.locked = false;
          startupStatus = "";
          startupStatusKind = "idle";
          models.refresh().then(() => {
            generation.applyDefaultsIfNeeded(models.checkpoints, models.vaes);
          });
        }
      }),
      ipcListen("comfyui:server_restarted", (event: any) => {
        console.log("ComfyUI server restart detected:", event.payload);
        const workerId = event.payload?.worker_id;
        if (workerId == null) {
          if (progress.isGenerating) {
            progress.cancelAll();
          }
          progress.clearServerProgress();
        } else {
          for (const queued of [...progress.pendingPrompts]) {
            if (queued.workerId === workerId) {
              progress.removePrompt(queued.promptId);
            }
          }
        }
        startup.locked = false;
        startupStatus = "";
        startupStatusKind = "idle";
        connection.connected = true;
        void models.refresh().then(() => {
          generation.applyDefaultsIfNeeded(models.checkpoints, models.vaes);
        });
        void music.refresh();
      }),
      ipcListen("comfyui:server_ready", async () => {
        console.log("Server ready event received");
        void getConfig().then((cfg) => {
          comfyServerUrl = cfg.server_url;
          connection.serverUrl = cfg.server_url;
        }).catch((error) => console.warn("Could not refresh the ComfyUI endpoint:", error));
        // A healthy server is connected even before its first checkpoint is
        // downloaded. Music setup must work on a fresh managed installation.
        connection.connected = true;
        void music.refresh();
        // Unlock here too: with zero installed checkpoints connection.connected
        // is never set, so the connection handler above would never fire.
        startup.locked = false;
        startupStatus = "";
        startupStatusKind = "idle";
        // Load models now that server is up
        try {
          await models.refresh();
          console.log("Models loaded:", models.checkpoints);
          if (models.checkpoints.length > 0) {
            connection.connected = true;
            generation.applyDefaultsIfNeeded(models.checkpoints, models.vaes);
          }
        } catch (e) {
          console.error("Model refresh failed after server ready:", e);
        }
      }),
      ipcListen("comfyui:server_error", (event: any) => {
        if (comfyuiUpdate.updating) {
          console.warn("Ignoring server error while ComfyUI update is running:", event.payload);
          return;
        }
        console.error("Server error:", event.payload);
        showComfyStartupIssue(
          event.payload,
          event.payload?.error || locale.t("app.status.unknown_error"),
        );
      }),
      ipcListen("comfyui:progress", (event: any) => {
        const data = event.payload;
        if (music.handleEvent("progress", data)) return;
        if (model3d.handleEvent("progress", data)) return;
        if (!progress.isGenerating) return;
        lastProgressEventAt = Date.now();
        // Filter by prompt_id — reject events for other users' prompts
        if (data.prompt_id && !progress.pendingPrompts.some((p: any) => p.promptId === data.prompt_id)) return;
        if (data.prompt_id && progress.activePromptId && data.prompt_id !== progress.activePromptId) return;
        if (data.prompt_id) promptLastActivity.set(data.prompt_id, Date.now());
        if (data.prompt_id && !progress.activePromptId) {
          progress.setActivePrompt(data.prompt_id);
        }
        const node = data.node ?? progress.currentNode;
        progress.updateProgress(data.value, data.max, node);
      }),
      ...["execution_start", "execution_cached", "progress_state", "execution_interrupted"].map((type) =>
        ipcListen(`comfyui:${type}`, (event: any) => { music.handleEvent(type, event.payload); model3d.handleEvent(type, event.payload); }),
      ),
      ipcListen("novelai:face_pass", (event: any) => {
        const data = event.payload;
        const status = data?.status === "skipped" || data?.status === "partial" ? data.status : "failed";
        const body = NAI_FACE_PASS_BODIES[data?.reason] ?? "run_failed";
        notifications.addLocalNotification({
          title: locale.t(`notifications.nai_face_pass.${status}_title`),
          body: locale.t(`notifications.nai_face_pass.${body}`),
          kind: status === "skipped" ? "info" : "warning",
        });
      }),
      ipcListen("novelai:local_pass", (event: any) => {
        const data = event.payload;
        const status = data?.status === "skipped" ? "skipped" : "failed";
        const body = NAI_LOCAL_PASS_BODIES[data?.reason] ?? "run_failed";
        notifications.addLocalNotification({
          title: locale.t(`notifications.nai_local_pass.${status}_title`),
          body: locale.t(`notifications.nai_local_pass.${body}`),
          kind: status === "skipped" ? "info" : "warning",
        });
      }),
      ipcListen("novelai:enhance_pass", (event: any) => {
        const data = event.payload;
        const body = NAI_ENHANCE_PASS_BODIES[data?.reason] ?? "run_failed";
        notifications.addLocalNotification({
          title: locale.t("notifications.nai_enhance_pass.failed_title"),
          body: locale.t(`notifications.nai_enhance_pass.${body}`),
          kind: "warning",
        });
      }),
      ipcListen("novelai:post_process_info", (event: any) => {
        const data = event.payload;
        if (typeof data?.prompt_id === "string" && data.prompt_id) {
          postProcessInfoByPrompt.set(data.prompt_id, data);
        }
      }),
      ipcListen("novelai:outpaint_upscale", (event: any) => {
        const data = event.payload;
        const status = data?.status === "skipped" ? "skipped" : "failed";
        const body = NAI_OUTPAINT_UPSCALE_BODIES[data?.reason] ?? "run_failed";
        notifications.addLocalNotification({
          title: locale.t(`notifications.nai_outpaint_upscale.${status}_title`),
          body: locale.t(`notifications.nai_outpaint_upscale.${body}`),
          kind: status === "skipped" ? "info" : "warning",
        });
      }),
      ipcListen("novelai:char_pr_pass", (event: any) => {
        const data = event.payload;
        const status = data?.status === "skipped" || data?.status === "partial" ? data.status : "failed";
        const body = NAI_CHAR_PR_PASS_BODIES[data?.reason] ?? "run_failed";
        notifications.addLocalNotification({
          title: locale.t(`notifications.nai_char_pr_pass.${status}_title`),
          body: locale.t(`notifications.nai_char_pr_pass.${body}`),
          kind: status === "skipped" ? "info" : "warning",
        });
      }),
      ipcListen("mooshie:queue_update", (event: any) => {
        const data = event.payload;
        if (data.kind === "3d" || (data.prompt_id && model3d.isModel3DPrompt(data.prompt_id))) {
          if (data.prompt_id) model3d.rememberPrompt(data.prompt_id);
          model3d.handleEvent("queue", data);
          return;
        }
        if (data.kind === "music" || (data.prompt_id && music.isMusicPrompt(data.prompt_id))) {
          if (data.prompt_id) music.rememberPrompt(data.prompt_id);
          music.handleEvent("queue", data);
          return;
        }
        if (data.prompt_id && data.position != null && data.total != null) {
          // Restore the prompt to pendingPrompts if this is an initial burst after
          // a page refresh (the in-memory queue was lost but the server still has it).
          if (!progress.pendingPrompts.some((p: any) => p.promptId === data.prompt_id)) {
            progress.restoreFromSnapshot([data.prompt_id]);
          }
          // Reset before each new batch (detected by total changing or position 0)
          if (data.position === 0 || data.total !== progress.queueTotal) {
            progress.resetQueuePosition();
          }
          progress.updateQueuePosition(data.prompt_id, data.position, data.total);
        }
      }),
      ipcListen("mooshie:server_progress", (event: any) => {
        const data = event.payload;
        if (data.active && data.max > 0) {
          progress.updateServerProgress(data.value, data.max);
        } else {
          progress.clearServerProgress();
        }
      }),
      ipcListen("mooshie:queue_cleared", (_event: any) => {
        // Admin/mod cleared the queue — cancel all pending state on this client
        promptLastActivity.clear();
        progress.cancelAll();
        artistLocalPreviews.failAll();
        styleCreator.failAll();
        stylesStore.failThumbnail();
        savedCharacters.dropPortraitClaims();
        compare.clearGridBatch();
      }),
      ipcListen("novelai:vibes_encoded", (event: any) => {
        const data = event.payload;
        // The tokens are only ours if the prompt is. In browser mode every
        // client sees the event, and applying another client's tokens would
        // attach them to unrelated images.
        if (data.prompt_id && !progress.pendingPrompts.some((p: any) => p.promptId === data.prompt_id)) return;
        if (Array.isArray(data.vibes)) generation.applyNovelAiVibeEncodings(data.vibes);
      }),
      // An AI assistant generated this through the MCP server; the backend
      // already saved it, so only surface it at the top of the gallery.
      // Saves from any client; lets a page that only watched a prompt reuse
      // the submitter's save (see savedByAnotherClient).
      ipcListen("mooshie:image_saved", (event: any) => {
        const promptId = event.payload?.prompt_id;
        const filename = event.payload?.filename;
        if (typeof promptId === "string" && typeof filename === "string") gallery.noteSaved(promptId, filename);
      }),
      ipcListen("mcp:image_saved", (event: any) => {
        const filename = event.payload?.filename;
        if (typeof filename === "string" && filename) void gallery.addPersistedImage(filename);
      }),
      ipcListen("mooshieui:extension-action", (event: { payload: ExtensionActionPayload }) => {
        void handleExtensionAction(event.payload, extensionRouterCallbacks());
      }).then((unlisten) => {
        if (appDestroyed) {
          unlisten();
        } else {
          unlistenExtensionAction?.();
          unlistenExtensionAction = unlisten;
        }
      }),
      ipcListen("comfyui:preview", async (event: any) => {
        const data = event.payload;
        if (!progress.isGenerating) return;
        // Filter by prompt_id — reject events for other users' prompts
        if (data.prompt_id && !progress.pendingPrompts.some((p: any) => p.promptId === data.prompt_id)) return;
        if (data.prompt_id && progress.activePromptId && data.prompt_id !== progress.activePromptId) return;

        const seq = ++latestPreviewSeq;
        const targetPromptId = data.prompt_id ?? progress.activePromptId;

        if (data.temp_filename) {
          // The worker WebSocket delivers preview frames as temp-file
          // references (not inline base64). On desktop there is no HTTP server,
          // so a fetch to /internal-api would resolve to the SPA shell and
          // produce a broken <img>. Read the temp file via invoke() instead,
          // mirroring the output_image handler. See issue #309.
          try {
            let blob: Blob;
            if (isTauri) {
              const rawBytes = await readTempImage(data.temp_filename);
              // "webp" is the H3 live preview's animated clip; an <img> plays it.
              const mime = data.format === "png" || data.format === "webp" ? `image/${data.format}` : "image/jpeg";
              blob = new Blob([new Uint8Array(rawBytes)], { type: mime });
            } else {
              // SSE/browser path: fetch image from temp endpoint
              const resp = await fetch(`/internal-api/_temp_image/${encodeURIComponent(data.temp_filename)}`, {
                headers: authHeaders(),
              });
              if (!resp.ok) return;
              blob = await resp.blob();
            }
            // The prompt may have completed while the fetch was in flight
            // (common on remote browser mode with inpaint chains). Setting
            // previewImage now would overwrite the finalized output in the
            // lightbox with a stale blurry preview frame — and nothing would
            // ever clear it. The pendingPrompts check also covers the window
            // between one queued prompt completing and the next starting,
            // when activePromptId is briefly null.
            if (
              seq !== latestPreviewSeq ||
              !progress.isGenerating ||
              (targetPromptId && !progress.pendingPrompts.some((p: any) => p.promptId === targetPromptId)) ||
              (targetPromptId && progress.activePromptId && targetPromptId !== progress.activePromptId)
            ) {
              return;
            }
            const url = URL.createObjectURL(blob);
            // Revoke the previous preview blob URL to avoid memory leaks
            if (progress.previewImage?.startsWith("blob:")) URL.revokeObjectURL(progress.previewImage);
            progress.previewImage = url;
          } catch (e) {
            console.warn("[preview] failed to fetch temp image:", e);
          }
        } else if (data.image) {
          if (progress.previewImage?.startsWith("blob:")) URL.revokeObjectURL(progress.previewImage);
          progress.previewImage = `data:image/${data.format};base64,${data.image}`;
        }
      }),
      ipcListen("comfyui:output_image", (event: any) => {
        // MooshieSaveImage sends final PNG bytes over WS — collect per prompt.
        // NOTE: The actual image fetch (for SSE/browser path) is async but we
        // must register the promise *synchronously* so that the executing
        // node=null handler can await it before consuming pendingOutputImages.
        const data = event.payload;
        console.log("[output_image] event received — format:", data.format, "temp_filename:", data.temp_filename, "display_temp:", data.display_temp_filename, "jxl_image?:", !!data.jxl_image, "image?:", !!data.image, "isGenerating:", progress.isGenerating);

        const pid = data.prompt_id ?? progress.activePromptId;
        if (typeof data.temp_filename === "string" && data.temp_filename.trim() && pid) {
          progress.registerPromptOutput(pid, data.temp_filename);
        }

        if (!progress.isGenerating) return;
        // Filter by prompt_id — reject events for other users' prompts
        if (data.prompt_id && !progress.pendingPrompts.some((p: any) => p.promptId === data.prompt_id)) return;

        if (!pid) return;

        if (data.bit_depth === 16) {
          const now = Date.now();
          const sinceProgressMs = lastProgressEventAt > 0 ? now - lastProgressEventAt : null;
          const encodeMs = typeof data.encode_ms === "number" ? data.encode_ms : null;
          const imageBytes = typeof data.image_bytes === "number" ? data.image_bytes : null;

          if ((sinceProgressMs !== null && sinceProgressMs > 1500) || (encodeMs !== null && encodeMs > 250)) {
            console.warn("[16-bit diagnostics] output_image timing", {
              promptId: pid,
              sinceProgressMs,
              encodeMs,
              imageBytes,
              phaseLabel: progress.phaseLabel,
              currentStep: progress.currentStep,
              totalSteps: progress.totalSteps,
            });
          }
        }

        // Start the (possibly async) image fetch and register its promise
        // synchronously so the executing handler can await it.
        const fetchPromise = (async () => {
          let blob: Blob;
          let url: string;
          let tempFilename: string | undefined;
          let displayTempFilename: string | undefined;
          const isJxl = data.format === "jxl";

          if (data.temp_filename) {
            tempFilename = data.temp_filename;
            try {
              if (isTauri) {
                // Tauri desktop: no HTTP server — read temp files via invoke().
                // For JXL the event also carries display_temp_filename (WebP/PNG copy).
                if (isJxl) {
                  const displayFilename = data.display_temp_filename as string | undefined;
                  displayTempFilename = displayFilename;
                  console.log("[output_image] JXL temp path — jxl:", data.temp_filename, "display:", displayFilename, "display_format:", data.display_format);
                  const [jxlRaw, displayRaw] = await Promise.all([
                    readTempImage(data.temp_filename),
                    displayFilename ? readTempImage(displayFilename) : Promise.resolve(null as number[] | null),
                  ]);
                  console.log("[output_image] readTempImage done — jxlRaw:", jxlRaw?.length, "displayRaw:", displayRaw?.length ?? "null");
                  blob = new Blob([new Uint8Array(jxlRaw)], { type: "image/jxl" });
                  if (displayRaw && displayRaw.length > 0) {
                    const displayMime = data.display_format === "webp" ? "image/webp" : "image/png";
                    url = URL.createObjectURL(new Blob([new Uint8Array(displayRaw)], { type: displayMime }));
                    console.log("[output_image] display blob URL created, mime:", displayMime, "size:", displayRaw.length);
                  } else {
                    // No display copy — reuse last preview frame for display
                    url = progress.displayImage ?? "";
                    console.log("[output_image] no display copy, using displayImage:", url ? "present" : "EMPTY");
                  }
                } else {
                  // PNG and WebP are both WebView2-renderable, so the canonical
                  // file doubles as the display copy — no second temp file.
                  const rawBytes = await readTempImage(data.temp_filename);
                  const mime = data.format === "webp" ? "image/webp" : "image/png";
                  blob = new Blob([new Uint8Array(rawBytes)], { type: mime });
                  url = URL.createObjectURL(blob);
                }
              } else {
                // SSE/browser path: fetch image from temp endpoint (avoids multi-MB SSE payloads)
                if (isJxl) {
                  // Fetch raw JXL for gallery save (?raw=true skips transcoding)
                  // and display copy (pre-built WebP/PNG from display_temp_filename,
                  // or server-side transcode as fallback).
                  const displayFilename = data.display_temp_filename as string | undefined;
                  displayTempFilename = displayFilename;
                  const displayUrl = displayFilename
                    ? `/internal-api/_temp_image/${encodeURIComponent(displayFilename)}`
                    : `/internal-api/_temp_image/${encodeURIComponent(data.temp_filename)}?format=webp`;
                  const [canonicalResp, displayResp] = await Promise.all([
                    fetchTempImageWithRetry(
                      `/internal-api/_temp_image/${encodeURIComponent(data.temp_filename)}?raw=true`,
                    ),
                    fetchTempImageWithRetry(displayUrl),
                  ]);
                  if (!canonicalResp.ok) {
                    console.error(
                      "[output_image] JXL fetch failed:",
                      canonicalResp.status,
                      displayResp.status,
                    );
                    return;
                  }
                  blob = new Blob([await canonicalResp.arrayBuffer()], { type: "image/jxl" });
                  if (displayResp.ok) {
                    const displayBlob = await displayResp.blob();
                    url = URL.createObjectURL(displayBlob);
                  } else {
                    console.warn(
                      "[output_image] JXL display fetch failed; keeping canonical output:",
                      displayResp.status,
                    );
                    url = progress.displayImage ?? "";
                  }
                } else {
                  const resp = await fetchTempImageWithRetry(
                    `/internal-api/_temp_image/${encodeURIComponent(data.temp_filename)}`,
                  );
                  if (!resp.ok) {
                    console.error("[output_image] failed to fetch temp image:", resp.status);
                    return;
                  }
                  blob = await resp.blob();
                  url = URL.createObjectURL(blob);
                }
              }
            } catch (e) {
              console.error("[output_image] failed to read temp image:", e);
              return;
            }
          } else if (data.image) {
            // Tauri path: decode inline base64.
            // For JXL output: `data.image` is the WebP display copy (WebView2
            // can't decode JXL), and `data.jxl_image` is the canonical lossless
            // JXL bytes for gallery saving. For PNG output: `data.image` is the PNG.
            const raw = atob(data.image);
            const bytes = new Uint8Array(raw.length);
            for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
            // `display_format` only accompanies JXL; a plain WebP output is its
            // own display copy, so fall back to the canonical format.
            const displayMime =
              data.display_format === "webp" || data.format === "webp" ? "image/webp" : "image/png";
            const displayBlob = new Blob([bytes], { type: displayMime });
            url = URL.createObjectURL(displayBlob);

            if (isJxl && data.jxl_image) {
              // Use the JXL bytes as the canonical save blob (lossless)
              const jxlRaw = atob(data.jxl_image);
              const jxlBytes = new Uint8Array(jxlRaw.length);
              for (let i = 0; i < jxlRaw.length; i++) jxlBytes[i] = jxlRaw.charCodeAt(i);
              blob = new Blob([jxlBytes], { type: "image/jxl" });
            } else {
              blob = displayBlob;
            }
          } else if (isJxl && data.jxl_image) {
            // JXL-only fallback: no display copy (WebP/PNG encode both failed in Rust).
            // Save the JXL to gallery anyway; preview stays on the last blurry frame.
            console.warn("[output_image] JXL has no display copy — saving to gallery only");
            const jxlRaw = atob(data.jxl_image);
            const jxlBytes = new Uint8Array(jxlRaw.length);
            for (let i = 0; i < jxlRaw.length; i++) jxlBytes[i] = jxlRaw.charCodeAt(i);
            blob = new Blob([jxlBytes], { type: "image/jxl" });
            url = progress.displayImage ?? "";
          } else {
            console.warn("[output_image] event has neither temp_filename nor image");
            return;
          }

          // The size of what came back, when Rust could read it off the frame.
          // Not the same as the requested size for a NovelAI upscale, which is
          // sent the source's dimensions and returns a 4x image.
          const outWidth = typeof data.width === "number" ? data.width : undefined;
          const outHeight = typeof data.height === "number" ? data.height : undefined;
          const arr = pendingOutputImages.get(pid) ?? [];
          arr.push({ blob, url, tempFilename, displayTempFilename, width: outWidth, height: outHeight });
          pendingOutputImages.set(pid, arr);
        })();

        const fetches = pendingOutputFetches.get(pid) ?? [];
        fetches.push(fetchPromise);
        pendingOutputFetches.set(pid, fetches);
      }),
      ipcListen("comfyui:output_video", async (event: any) => {
        // MooshieSaveVideo (WS event 102) has already moved the mp4 and its
        // poster sidecar into the gallery directory and indexed them, so the
        // payload carries a gallery filename, not bytes.
        //
        // NOTE: this event is not registered with cache_temp_event, so an SSE
        // client that connects late gets no replay. Adding the entry here is
        // what makes the video appear without a manual refresh; late clients
        // fall back to the normal loadFromDisk() listing.
        const data = event.payload;

        // Filter by prompt_id, matching the output_image listener: reject
        // events belonging to another user's prompt in browser mode.
        if (data.prompt_id && !progress.pendingPrompts.some((p: any) => p.promptId === data.prompt_id)) return;

        const durationSeconds =
          typeof data.duration_seconds === "number" ? data.duration_seconds : undefined;
        const videoFps = typeof data.fps === "number" && data.fps > 0 ? data.fps : undefined;
        const generationTimeMs = data.prompt_id ? progress.peekDurationMs(data.prompt_id) : undefined;

        // When manual_save_mode is active, Rust skips the gallery write and
        // emits persisted:false + video_path instead of video_filename.
        if (data.persisted === false) {
          const rawPath = typeof data.video_path === "string" ? data.video_path : null;
          if (!rawPath) return;
          progress.clearError();
          progress.addPendingVideo(rawPath, {
            fps: videoFps ?? null,
            frameCount: typeof data.frame_count === "number" ? data.frame_count : 0,
            width: typeof data.width === "number" ? data.width : 0,
            height: typeof data.height === "number" ? data.height : 0,
            promptId: typeof data.prompt_id === "string" ? data.prompt_id : "",
          });
          return;
        }

        const videoFilename = data?.video_filename;
        if (typeof videoFilename !== "string" || !videoFilename) return;

        await gallery.addPersistedImage(
          videoFilename,
          { duration_seconds: durationSeconds, fps: videoFps, generationTimeMs },
          true,
        );
        if (typeof data.prompt_id === "string") {
          animeScene.recordClip(data.prompt_id, videoFilename);
          if (
            data.prompt_id.startsWith("comfy-h3-") ||
            data.prompt_id.startsWith("comfy-img-") ||
            data.prompt_id.startsWith("comfy-music-")
          ) {
            void comfyCredits.refresh();
          }
        }

        // Play it in the progress preview. The gallery URL is Range-served, so
        // the preview never buffers the whole clip.
        progress.clearError();
        progress.lastOutputVideo = await gallery.loadFullImage(videoFilename);
        progress.lastOutputVideoFps = videoFps ?? null;
        progress.lastOutputVideoFilename = videoFilename;
        const extendPrev =
          typeof data.prompt_id === "string"
            ? generation.consumeExtendSource(data.prompt_id)
            : null;
        if (extendPrev) {
          gallery.showToast(locale.t("gallery.toast.extend_ready"), "success", {
            durationMs: 15000,
            actionLabel: locale.t("gallery.toast.merge_previous_clip"),
            onAction: () => {
              void concatGalleryVideos([extendPrev, videoFilename])
                .then((merged) => {
                  gallery.showToast(
                    locale.t("gallery.toast.merged_clips", { filename: merged.filename }),
                    "success",
                  );
                })
                .catch((err) => {
                  gallery.showToast(String(err), "error");
                });
            },
          });
        }
        void maybeOsNotify(
          locale.t("notifications.os.video_done.title"),
          locale.t("notifications.os.video_done.body"),
        );
      }),
      ipcListen("comfyui:executing", async (event: any) => {
        const data = event.payload;
        if (
          data?.node === null &&
          typeof data?.prompt_id === "string" &&
          (data.prompt_id.startsWith("comfy-h3-") ||
            data.prompt_id.startsWith("comfy-img-") ||
            data.prompt_id.startsWith("comfy-music-"))
        ) {
          void comfyCredits.refresh();
        }
        if (music.handleEvent("executing", data)) return;
        if (model3d.handleEvent("executing", data)) return;
        console.log("Executing event:", data);
        // Ignore prompts not in our queue
        if (data.prompt_id && !progress.pendingPrompts.some((p: any) => p.promptId === data.prompt_id)) {
          return;
        }
        // Record activity so the reconciler knows this prompt is alive
        if (data.prompt_id) promptLastActivity.set(data.prompt_id, Date.now());
        if (data.node === null) {
          if (!progress.isGenerating) return;
          const promptId = data.prompt_id;
          if (!promptId) return;

          // Wait for any in-flight output_image fetches to complete before
          // consuming pendingOutputImages.  The output_image handler is async
          // (fetches temp images over HTTP) and SSE events fire synchronously,
          // so without this await the images map would be empty.
          const fetches = pendingOutputFetches.get(promptId);
          if (fetches && fetches.length > 0) {
            await awaitFetchesWithTimeout(fetches, promptId);
            pendingOutputFetches.delete(promptId);
          }

          // Read the collected output images first so completePrompt knows
          // whether a real final image is about to replace the preview frame.
          const images = pendingOutputImages.get(promptId) ?? [];
          const item = progress.completePrompt(promptId, images.length > 0);
          promptLastActivity.delete(promptId);
          if (item) {
            for (const img of images) {
              const tempFn = img.tempFilename?.trim();
              if (tempFn) progress.registerPromptOutput(promptId, tempFn);
            }
            pendingOutputImages.delete(promptId);

            // A run that stopped partway through its schedule waits for the
            // user to adjust settings and continue it. The half-denoised image
            // still lands in the preview and gallery below so there is
            // something to judge the pause point by.
            if (item.params?.pause_at_step && item.params.mode === "txt2img" && images.length > 0) {
              generation.recordPausedStage(item.params, promptId, item.workerId);
            }

            if (images.length === 0) {
              // The output_image event was dropped or its fetch failed — try
              // to recover from the server temp cache so the final image
              // replaces the blurry progress frame.
              await recoverMissingOutputImages(promptId, images);
            }

            const skipGallery = shouldSuppressRegionalChainGallerySave(promptId);
            if (skipGallery) {
              clearRegionalChainGallerySuppress(promptId);
              console.log("[regional] Skipping gallery save for chain intermediate:", promptId);
            } else {
              const savedElsewhere = await savedByAnotherClient(item, promptId, images.length);
              finalizeOutputImages(promptId, item.mode, item.wasUpscaled, item.params, images, item.durationMs, item.tabId, savedElsewhere);
            }

            // Track grid batch completion — stitch when all cells are done
            if (images.length > 0 && compare.isGridPrompt(promptId)) {
              const gridResult = compare.addGridResult(promptId, images[0]!);
              if (gridResult) {
                stitchGrid(gridResult.images, gridResult.rows, gridResult.cols, gridResult.cellLabels, item.mode);
              }
            }
          }
        } else {
          if (data.prompt_id) {
            progress.setActivePrompt(data.prompt_id);
          }
          progress.currentNode = data.node;
        }
      }),
      ipcListen("comfyui:execution_error", (event: any) => {
        const data = event.payload;
        terminalLog.noteError();
        if (music.handleEvent("execution_error", data)) return;
        if (model3d.handleEvent("execution_error", data)) return;
        console.error("Execution error:", event.payload);
        // Classify the failure into an actionable message. The raw ComfyUI
        // desktop payload exposes exception_message/exception_type/node_type/
        // traceback (no top-level `error`), so pass the whole payload, not just
        // data.error, or most desktop errors fall through to the generic toast.
        const classified = classifyGenerationError(data);
        const toastMsg = locale.t(classified.messageKey, classified.params);
        if (classified.clearStyleTransfer) {
          // Auto-clear style transfer state on failure so the user is not stuck unable to generate
          // normal images after enabling via a preview button (for example on a LoRA card). This addresses
          // reports of generation loading quickly with no final output.
          generation.styleTransferEnabled = false;
          generation.styleReferenceImage = null;
          generation.saveSettings();
        }
        const failedItem = data.prompt_id
          ? progress.pendingPrompts.find((p: any) => p.promptId === data.prompt_id)
          : progress.activePrompt ?? progress.pendingPrompts[0];
        const summary = formatExecutionErrorSummary(data, toastMsg);
        progress.setError({
          message: toastMsg,
          detail: summary.detail && summary.detail !== toastMsg ? summary.detail : undefined,
          nodeType: summary.nodeType,
          mode: failedItem?.mode,
          timestamp: Date.now(),
        });
        notifications.addLocalNotification({
          title: locale.t("notifications.generation_failed.title"),
          body: summary.detail && summary.detail !== toastMsg ? `${toastMsg}\n\n${summary.detail}` : toastMsg,
          kind: "error",
          action: "open_logs",
        });
        gallery.showToast(toastMsg, "error", {
          durationMs: Math.max(classified.durationMs ?? 8000, 8000),
          ...(terminalLog.canView
            ? {
                actionLabel: locale.t("terminal.view_logs"),
                onAction: () => terminalLog.openLog("comfyui"),
              }
            : {}),
        });
        void maybeOsNotify(
          locale.t("notifications.os.generation_error.title"),
          locale.t("notifications.os.generation_error.body"),
        );
        if (data.prompt_id) {
          progress.markFailed(data.prompt_id);
          pendingOutputImages.delete(data.prompt_id);
          pendingOutputFetches.delete(data.prompt_id);
          promptLastActivity.delete(data.prompt_id);
          progress.removePrompt(data.prompt_id);
          const errPreviewTarget = artistLocalPreviews.resolve(data.prompt_id);
          if (errPreviewTarget) artistLocalPreviews.fail(errPreviewTarget.slug, errPreviewTarget.variant);
          // `toastMsg` is the classified message the toast above already showed.
          styleCreator.fail(data.prompt_id, toastMsg);
          stylesStore.failThumbnail(data.prompt_id);
          savedCharacters.resolveImageClaim(data.prompt_id);
          compare.clearGridBatch();
        } else {
          // No prompt_id — clear everything
          for (const pending of progress.pendingPrompts) progress.markFailed(pending.promptId);
          pendingOutputImages.clear();
          pendingOutputFetches.clear();
          promptLastActivity.clear();
          progress.cancelAll();
          artistLocalPreviews.failAll();
          styleCreator.failAll();
          stylesStore.failThumbnail();
          savedCharacters.dropPortraitClaims();
          compare.clearGridBatch();
        }
      }),
      ipcListen("comfyui:execution_success", (event: any) => {
        music.handleEvent("execution_success", event.payload);
        model3d.handleEvent("execution_success", event.payload);
        // Image success is handled via executing node=null.
      }),
      ipcListen("comfyui:oom_restart", () => {
        terminalLog.noteError();
        notifications.addLocalNotification({
          title: locale.t("notifications.oom_restart.title"),
          body: locale.t("settings.performance.oom_restarting_toast"),
          kind: "warning",
          action: "open_logs",
        });
        gallery.showToast(locale.t("settings.performance.oom_restarting_toast"), "warning", {
          durationMs: 6000,
        });
      }),
    ]);

    // Stuck-generation reconciliation: periodically check if our pending prompts
    // still exist in ComfyUI's queue. If not, they completed but events were lost
    // (e.g. SSE broadcast lag). Clear them so the UI doesn't hang.
    reconcileIntervalId = setInterval(async () => {
      if (!progress.isGenerating || !connection.connected) return;
      try {
        const q = await getQueue();
        const allPromptIds = new Set<string>();
        const queueOrder: string[] = [];
        for (const item of [...q.queue_running, ...q.queue_pending]) {
          // ComfyUI queue entries: [number, prompt_id, ...] or {prompt_id: ...}
          const pid = Array.isArray(item)
            ? (item[1] as string)
            : (item as any)?.prompt_id;
          if (pid) {
            allPromptIds.add(pid);
            queueOrder.push(pid);
          }
        }
        const queueTotal = queueOrder.length;
        progress.resetQueuePosition();
        const now = Date.now();
        for (const p of progress.pendingPrompts) {
          // Keep queue position synced from the merged ComfyUI queue, not just
          // the internal fair-queue tracker. This avoids showing "Preparing..."
          // while this prompt is waiting behind existing external jobs.
          const queueIndex = queueOrder.indexOf(p.promptId);
          if (queueIndex >= 0) {
            progress.updateQueuePosition(p.promptId, queueIndex, queueTotal);
          }

          // Skip prompts that received an SSE event within the last 30s —
          // they're clearly still alive even if the queue query missed them.
          // Fall back to enqueuedAt so brand-new prompts (not yet in ComfyUI's
          // queue because submission is async) are also guarded for 30s.
          // If both are missing (shouldn't happen, but defensive), treat as
          // just-enqueued so we don't immediately fire "generation lost".
          const lastEvent = promptLastActivity.get(p.promptId) ?? p.enqueuedAt ?? now;
          if (now - lastEvent < 30_000) continue;

          if (!allPromptIds.has(p.promptId)) {
            console.warn(`[reconcile] Prompt ${p.promptId} no longer in ComfyUI queue — completing`);
            // Wait for any in-flight output_image fetches
            const fetches = pendingOutputFetches.get(p.promptId);
            if (fetches && fetches.length > 0) {
              await awaitFetchesWithTimeout(fetches, p.promptId);
              pendingOutputFetches.delete(p.promptId);
            }
            let images = pendingOutputImages.get(p.promptId) ?? [];
            const item = progress.completePrompt(p.promptId, images.length > 0);
            promptLastActivity.delete(p.promptId);
            if (item) {
              for (const img of images) {
                const tempFn = img.tempFilename?.trim();
                if (tempFn) progress.registerPromptOutput(p.promptId, tempFn);
              }
              pendingOutputImages.delete(p.promptId);

              if (images.length === 0) {
                // SSE event was likely dropped during a reconnect — the image was
                // saved to a temp file on the server and cached by the cleanup
                // reactor.  Try to recover it before giving up.
                await recoverMissingOutputImages(p.promptId, images);
              }

              if (images.length > 0) {
                const skipGallery = shouldSuppressRegionalChainGallerySave(p.promptId);
                if (skipGallery) {
                  clearRegionalChainGallerySuppress(p.promptId);
                  console.log("[regional] Skipping gallery save for chain intermediate:", p.promptId);
                } else {
                  const savedElsewhere = await savedByAnotherClient(item, p.promptId, images.length);
                  finalizeOutputImages(p.promptId, item.mode, item.wasUpscaled, item.params, images, item.durationMs, item.tabId, savedElsewhere);
                }
              } else {
                const failedStyleTransfer = item.params?.style_transfer_enabled;
                if (failedStyleTransfer) {
                  // Auto-clear to recover normal generation. Prevents being stuck in a
                  // non-generating state after a style reference (for example from LoRA preview) causes
                  // the style transfer workflow to produce no output image.
                  generation.styleTransferEnabled = false;
                  generation.styleReferenceImage = null;
                  generation.saveSettings();
                }
                const lostMsg = failedStyleTransfer
                  ? locale.t("generation.style_transfer.failed_no_output")
                  : locale.t("app.generation_lost");
                progress.setError({
                  message: lostMsg,
                  mode: item.mode,
                  timestamp: Date.now(),
                });
                terminalLog.noteError();
                notifications.addLocalNotification({
                  title: locale.t("notifications.generation_lost.title"),
                  body: lostMsg,
                  kind: "error",
                  action: "open_logs",
                });
                gallery.showToast(lostMsg, "error", {
                  durationMs: 8000,
                  ...(terminalLog.canView
                    ? {
                        actionLabel: locale.t("terminal.view_logs"),
                        onAction: () => terminalLog.openLog("comfyui"),
                      }
                    : {}),
                });
                // Recovery found nothing to show. A no-op for anything that
                // isn't this prompt's Style Creator card, but without it the
                // card's spinner would run forever.
                styleCreator.fail(p.promptId, locale.t("app.generation_lost"));
                stylesStore.failThumbnail(p.promptId);
                savedCharacters.resolveImageClaim(p.promptId);
              }
            } else {
              // `completePrompt` did not recognise this prompt at all. Same
              // give-up outcome as above, so the Style Creator card (if any)
              // must be released the same way.
              styleCreator.fail(p.promptId, locale.t("app.generation_lost"));
              stylesStore.failThumbnail(p.promptId);
              savedCharacters.resolveImageClaim(p.promptId);
            }
          }
        }
      } catch {
        // Queue check failed — not critical
      }
    }, 5_000);

    // On SSE reconnect, immediately trigger a reconcile check so missed
    // completion events are caught within seconds rather than up to 15s later.
    const handleSseReconnect = () => {
      if (progress.isGenerating && connection.connected) {
        // Reset last-activity timestamps so the reconciler doesn't skip prompts
        for (const p of progress.pendingPrompts) {
          promptLastActivity.set(p.promptId, 0);
        }
      }
    };
    sseReconnectHandler = handleSseReconnect;
    window.addEventListener("mooshie:sse-reconnected", handleSseReconnect);

    modelPreviewActionHandler = (event: Event) => {
      void handleModelPreviewAction(event);
    };
    window.addEventListener("mooshie:model-preview-action", modelPreviewActionHandler);

    // Bring ComfyUI up to the pinned tag before starting it. MooshieUI ships
    // against one exact ComfyUI release, so a MooshieUI update that bumps the
    // pin would otherwise leave the user running a stale ComfyUI until they
    // happened to find the button in Settings. The app is already
    // interaction-locked here, so the update just extends the startup lock
    // rather than interrupting anything.
    if (autoStartEnabled && managedComfyui) {
      try {
        await comfyuiUpdate.refresh();
        if (comfyuiUpdate.shouldAutoUpdate) {
          startupStatus = locale.t("app.status.updating_comfyui");
          startupStatusKind = "starting";
          await comfyuiUpdate.autoUpdateOnStartup((message) => {
            startupStatus = message;
          });
        }
      } catch (e) {
        // A failed update must never block launch — ComfyUI still starts on
        // whatever version is on disk, and the sidebar bubble reports it.
        console.error("ComfyUI auto-update failed:", e);
      }
      armStartupUnlockFailsafe();
    }

    // Start ComfyUI server — returns immediately, background task handles readiness
    // The backend will auto-connect WebSocket and emit comfyui:server_ready when done
    if (autoStartEnabled) {
      try {
        console.log("Starting ComfyUI...");
        const result = await ipcInvoke<string>("start_comfyui");
        console.log("start_comfyui returned:", result);
        if (result === "spawned") {
          startupStatus = locale.t("app.status.starting_comfyui");
          startupStatusKind = "starting";
        } else if (result === "already_running" || result === "skipped") {
          // SSE EventSource may not be connected yet, so the broadcast
          // comfyui:server_ready event could be lost. Handle it directly.
          startupStatus = locale.t("app.status.connecting");
          startupStatusKind = "connecting";
          try {
            await models.refresh();
            console.log("Models loaded (already running):", models.checkpoints);
            connection.connected = true;
            void music.refresh();
            if (models.checkpoints.length > 0) {
              connection.connected = true;
              generation.applyDefaultsIfNeeded(models.checkpoints, models.vaes);
            }
            startup.locked = false;
            startupStatus = "";
            startupStatusKind = "idle";
          } catch (e) {
            startup.locked = false;
            console.error("Model refresh failed (already running):", e);
          }
        }
      } catch (e) {
        console.error("Failed to start ComfyUI:", e);
        showComfyStartupIssue(e, String(e));
      }
    } else {
      // Manual mode: nothing is starting, so the user needs the UI (and the
      // banner's start button) immediately.
      startup.locked = false;
      startupStatus = locale.t("app.status.auto_start_disabled");
      startupStatusKind = "manual";
    }

    // Load persisted gallery images from disk (independent of server status)
    gallery.loadFromDisk();

    // Skip warming the large artist index during startup so prompt input stays responsive.
    // Artist-specific affordances can wait until a gallery flow actually needs the index.

    // Verify the installed ComfyUI is on the pinned version even for users who
    // never open Settings — features like Krea 2 fail validation on older
    // ComfyUI builds, so surface a notification instead of a silent failure.
    // Runs after the startup auto-update has had its turn, so this only fires
    // for the cases that pass cannot cover.
    void checkComfyuiVersion();
  }

  $effect(() => {
    void gallery.lightboxOpen;
    void gallery.selectedImage;

    if (!gallery.lightboxOpen || !gallery.selectedImage) {
      lightboxMetadata = null;
      loadingLightboxMetadata = false;
      return;
    }

    const target = gallery.selectedImage;

    // Use in-memory metadata if already present (session images from current generation)
    if (target.metadata) {
      lightboxMetadata = target.metadata;
      loadingLightboxMetadata = false;
      return;
    }

    const galleryFilename = target.gallery_filename;
    if (!galleryFilename) {
      loadingLightboxMetadata = false;
      lightboxMetadata = null;
      return;
    }
    loadingLightboxMetadata = true;
    readImageMetadata(galleryFilename)
      .then((metadata) => {
        if (gallery.selectedImage === target) {
          target.metadata = metadata;
          lightboxMetadata = metadata;
        }
      })
      .catch((e) => {
        console.error("Failed to load lightbox metadata:", e);
        if (gallery.selectedImage === target) {
          lightboxMetadata = null;
        }
      })
      .finally(() => {
        if (gallery.selectedImage === target) {
          loadingLightboxMetadata = false;
        }
      });
  });

  onDestroy(() => {
    cleanupRangeProgress?.();
    cleanupRangeProgress = null;
    appDestroyed = true;
    clearStartupUnlockFailsafe();
    if (unlistenDeepLink) {
      unlistenDeepLink();
      unlistenDeepLink = null;
    }
    if (unlistenExtensionAction) {
      unlistenExtensionAction();
      unlistenExtensionAction = null;
    }
    closeExtensionPicker();
    if (reconcileIntervalId) clearInterval(reconcileIntervalId);
    if (sseReconnectHandler) window.removeEventListener("mooshie:sse-reconnected", sseReconnectHandler);
    if (modelPreviewActionHandler) {
      window.removeEventListener("mooshie:model-preview-action", modelPreviewActionHandler);
    }
    cancelInterrogateHoverTimer();
    if (unlistenInterrogateDragDrop) unlistenInterrogateDragDrop();
    clearGenerationDoneToastTimers();
  });
</script>

{#if authRequired}
  {#if mustChangePassword}
    <!-- Forced password change screen -->
    <div class="flex items-center justify-center h-full bg-neutral-950">
      <div class="w-80 space-y-4">
        <div class="mooshie-branding flex items-center justify-center gap-3 mb-6">
          <img src={themeLogoUrl} alt={locale.t("app.brand_name")} class="w-10 h-10 aspect-square object-contain rounded-lg" />
          <h1 class="text-xl font-bold text-neutral-100">{locale.t("app.brand_name")}</h1>
        </div>
        <p class="text-sm text-neutral-400 text-center">{locale.t("auth.password_reset_by_admin")}</p>
        <input
          type="password"
          bind:value={newPass1}
          placeholder={locale.t("auth.new_password_placeholder")}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
          onkeydown={(e) => { if (e.key === "Enter") document.getElementById("confirm-pass")?.focus(); }}
        />
        <input
          id="confirm-pass"
          type="password"
          bind:value={newPass2}
          placeholder={locale.t("auth.confirm_password_placeholder")}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
          onkeydown={(e) => { if (e.key === "Enter") handleSetNewPassword(); }}
        />
        {#if changePassError}
          <p class="text-xs text-red-400">{changePassError}</p>
        {/if}
        <button
          class="w-full py-2 rounded-lg text-sm font-medium transition-colors cursor-pointer {changePassBusy ? 'bg-neutral-700 text-neutral-500' : 'bg-indigo-600 hover:bg-indigo-500 text-white'}"
          disabled={changePassBusy}
          onclick={handleSetNewPassword}
        >
          {changePassBusy ? locale.t("common.saving") : locale.t("auth.change_password")}
        </button>
      </div>
    </div>
  {:else}
  <!-- Login gate for LAN users -->
  <div class="flex items-center justify-center h-full bg-neutral-950">
    <div class="w-80 space-y-4">
      <div class="mooshie-branding flex items-center justify-center gap-3 mb-6">
        <img src={themeLogoUrl} alt={locale.t("app.brand_name")} class="w-10 h-10 aspect-square object-contain rounded-lg" />
        <h1 class="text-xl font-bold text-neutral-100">{locale.t("app.brand_name")}</h1>
      </div>
      <p class="text-sm text-neutral-400 text-center">{locale.t("auth.sign_in_continue")}</p>
      <input
        type="text"
        bind:value={loginUser}
        placeholder={locale.t("auth.username_placeholder")}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
        onkeydown={(e) => { if (e.key === "Enter") handleLogin(); }}
      />
      <input
        type="password"
        bind:value={loginPass}
        placeholder={locale.t("auth.password_placeholder")}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
        onkeydown={(e) => { if (e.key === "Enter") handleLogin(); }}
      />
      <label class="flex items-center gap-2 cursor-pointer select-none">
        <input
          type="checkbox"
          bind:checked={rememberMe}
          class="w-4 h-4 rounded border-neutral-600 bg-neutral-800 text-indigo-500 focus:ring-indigo-500 focus:ring-offset-0 cursor-pointer"
        />
        <span class="text-sm text-neutral-400">{locale.t("auth.remember_me")}</span>
      </label>
      {#if loginError}
        <p class="text-xs text-red-400">{loginError}</p>
      {/if}
      <button
        class="w-full py-2 rounded-lg text-sm font-medium transition-colors cursor-pointer {loginBusy ? 'bg-neutral-700 text-neutral-500' : 'bg-indigo-600 hover:bg-indigo-500 text-white'}"
        disabled={loginBusy}
        onclick={handleLogin}
      >
        {loginBusy ? locale.t("common.saving") : locale.t("auth.sign_in")}
      </button>

    </div>
  </div>
  {/if}
{:else if setupComplete === null}
  <!-- Loading state -->
  <div class="flex items-center justify-center h-full bg-neutral-950">
    <div
      class="w-8 h-8 border-2 border-indigo-500 border-t-transparent rounded-full animate-spin"
    ></div>
  </div>
{:else if !setupComplete}
  <SetupWizard onSetupComplete={onSetupDone} />
{:else if useMobileLayout}
  <MobileApp
    bind:page={currentPage}
    {canUseModelhub}
    {userRole}
    logoUrl={themeLogoUrl}
    {appVersion}
    banner={startupBanner}
    onOpenWorkspace={openGenerationWorkspace}
    onInterrogate={() => { dismissInterrogateHint(); showInterrogateQuickModal = true; }}
    onReportBug={() => (showBugReport = true)}
    onInsertArtistTag={handleArtistTagInsert}
    onInsertCharacter={handleCharacterInsert}
    onGenerateArtistPreview={handleArtistGeneratePreview}
    {artistPreviewStatus}
    onMake3D={model3d.enabled ? (image) => { void model3d.useGalleryImage(image); currentPage = "model3d"; } : undefined}
  />
{:else}
<div class="relative flex h-full flex-col bg-neutral-950">
<div class="flex min-h-0 flex-1 bg-neutral-950 text-neutral-100 md:gap-3 md:p-3 {visionSimClass}">
  <!-- SVG filters for color vision simulation -->
  <svg style="display: none">
    <defs>
      <filter id="protanopia">
        <feColorMatrix in="SourceGraphic" type="matrix" values="0.567 0.433 0 0 0 0.558 0.442 0 0 0 0 0.242 0.758 0 0 0 0 0 1 0" />
      </filter>
      <filter id="deuteranopia">
        <feColorMatrix in="SourceGraphic" type="matrix" values="0.625 0.375 0 0 0 0.7 0.3 0 0 0 0 0.3 0.7 0 0 0 0 0 1 0" />
      </filter>
      <filter id="tritanopia">
        <feColorMatrix in="SourceGraphic" type="matrix" values="0.95 0.05 0 0 0 0 0.433 0.567 0 0 0 0.475 0.525 0 0 0 0 0 1 0" />
      </filter>
    </defs>
  </svg>

  <!-- Sidebar column: unified nav rail -->
  <div class="flex w-14 shrink-0 flex-col self-stretch">
    <nav
      class="flex min-h-0 flex-1 flex-col items-stretch gap-1.5 border-r border-neutral-800 bg-neutral-900 px-1.5 py-2.5 md:rounded-2xl md:border"
    >
      <div
        class="theme-logo-panel mx-auto mb-0.5 flex shrink-0 items-center justify-center border-b border-neutral-800 pb-2 w-full"
      >
        <div
          class="flex size-8 items-center justify-center rounded-lg bg-neutral-800/60 text-neutral-400"
          title={locale.t("app.theme_logo")}
        >
          <img src={themeLogoUrl} alt={locale.t("app.theme_logo")} class="size-7 rounded-md object-contain" />
        </div>
      </div>
    <div class="relative mx-auto">
      <button
        class="w-8 h-8 rounded-lg flex items-center justify-center transition-colors {currentPage ===
        'generate' && generation.mode !== 'video'
          ? 'bg-indigo-600 text-white'
          : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}"
        onclick={() => openGenerationWorkspace("image")}
        title={locale.t('nav.generate')}
        aria-label={locale.t('nav.generate')}
        aria-current={currentPage === "generate" && generation.mode !== "video" ? "page" : undefined}
      >
        <svg
          xmlns="http://www.w3.org/2000/svg"
          class="w-4.5 h-4.5"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
          ><path d="M12 19l7-7 3 3-7 7-3-3z" /><path
            d="M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z"
          /><path d="M2 2l7.586 7.586" /><circle cx="11" cy="11" r="2" /></svg
        >
      </button>
      {#if progress.isGenerating && progress.currentMode !== "video"}
        <div
          class="absolute -top-1 -right-1 min-w-4 h-4 rounded-full text-[9px] font-bold flex items-center justify-center px-0.5 pointer-events-none
            {progress.queuePosition !== null && progress.queuePosition > 0 ? 'bg-amber-500 text-black' : 'bg-indigo-400 text-white animate-pulse'}"
          title={progress.phaseLabel}
        >
          {#if progress.queuePosition !== null && progress.queuePosition > 0}
            #{progress.queuePosition + 1}
          {:else}
            ●
          {/if}
        </div>
      {/if}
      {#if progress.isGenerating && progress.currentMode !== "video" && progress.totalSteps > 0 && (currentPage !== "generate" || generation.mode === "video")}
        <div class="absolute bottom-0 left-0.5 right-0.5 h-0.5 bg-neutral-700 rounded-full overflow-hidden pointer-events-none">
          <div
            class="h-full rounded-full transition-[width] duration-200 {progress.wasUpscaled && progress.samplingPass >= 2 ? 'bg-emerald-400' : 'bg-indigo-400'}"
            style="width: {progress.percentage}%"
          ></div>
        </div>
      {/if}
    </div>
    <div class="relative mx-auto">
      <button
        class="touch-target flex items-center justify-center rounded-lg transition-colors {currentPage === 'generate' && generation.mode === 'video' ? 'bg-indigo-600 text-white' : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}"
        onclick={() => openGenerationWorkspace("video")}
        title={locale.t("generation.mode.video")}
        aria-label={locale.t("generation.mode.video")}
        aria-current={currentPage === "generate" && generation.mode === "video" ? "page" : undefined}
      >
        <svg class="w-4.5 h-4.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="13" height="14" rx="2"/><path d="m16 10 5-3v10l-5-3"/></svg>
      </button>
      {#if progress.isGenerating && progress.currentMode === "video"}
        <span class="absolute -top-1 -right-1 min-w-4 h-4 rounded-full text-[9px] font-bold flex items-center justify-center px-0.5 pointer-events-none {progress.queuePosition !== null && progress.queuePosition > 0 ? 'bg-amber-500 text-black' : 'bg-indigo-400 text-white animate-pulse'}" title={progress.phaseLabel}>
          {progress.queuePosition !== null && progress.queuePosition > 0 ? `#${progress.queuePosition + 1}` : "●"}
        </span>
      {/if}
    </div>
    <button
      class="touch-target mx-auto flex items-center justify-center rounded-lg transition-colors {currentPage === 'music' ? 'bg-indigo-600 text-white' : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}"
      onclick={() => (currentPage = "music")}
      title={locale.t("nav.music")}
      aria-label={locale.t("nav.music")}
    >
      <svg class="w-4.5 h-4.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M9 18V5l12-2v13M9 9l12-2"/><ellipse cx="6" cy="18" rx="3" ry="3"/><ellipse cx="18" cy="16" rx="3" ry="3"/></svg>
    </button>
    {#if model3d.enabled}
      <div class="relative mx-auto">
        <button
          class="touch-target flex items-center justify-center rounded-lg transition-colors {currentPage === 'model3d' ? 'bg-indigo-600 text-white' : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}"
          onclick={() => (currentPage = "model3d")}
          title={locale.t("nav.model3d_experimental")}
          aria-label={locale.t("nav.model3d_experimental")}
          aria-current={currentPage === "model3d" ? "page" : undefined}
        >
          <svg class="w-4.5 h-4.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 2 3 7v10l9 5 9-5V7z"/><path d="m3 7 9 5 9-5M12 12v10"/></svg>
        </button>
        {#if model3d.busy}
          <span class="absolute -top-1 -right-1 h-2.5 w-2.5 rounded-full bg-indigo-400 motion-safe:animate-pulse pointer-events-none" aria-hidden="true"></span>
        {/if}
      </div>
    {/if}
    <button
      class="touch-target mx-auto flex items-center justify-center rounded-lg transition-colors {currentPage === 'comic' ? 'bg-indigo-600 text-white' : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}"
      onclick={() => (currentPage = "comic")}
      title={locale.t("nav.comic")}
      aria-label={locale.t("nav.comic")}
      aria-current={currentPage === "comic" ? "page" : undefined}
    >
      <svg class="w-4.5 h-4.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="1.5"/><path d="M3 10h18"/><path d="M12 10v11"/><path d="M9 3v7"/></svg>
    </button>
    <button
      class="touch-target mx-auto flex items-center justify-center rounded-lg transition-colors {currentPage === 'scene' ? 'bg-indigo-600 text-white' : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}"
      onclick={() => (currentPage = "scene")}
      title={locale.t("nav.scene")}
      aria-label={locale.t("nav.scene")}
      aria-current={currentPage === "scene" ? "page" : undefined}
    >
      <svg class="w-4.5 h-4.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2" y="4" width="20" height="14" rx="2"/><path d="M8 21h8"/><path d="M10 9.5v3l3-1.5z"/></svg>
    </button>
    <button
      class="w-8 h-8 rounded-lg flex items-center justify-center transition-colors {currentPage ===
      'gallery'
        ? 'bg-indigo-600 text-white'
        : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'} mx-auto"
      onclick={() => (currentPage = "gallery")}
      title={locale.t('nav.gallery')}
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="w-4.5 h-4.5"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        ><rect x="3" y="3" width="7" height="7" /><rect
          x="14"
          y="3"
          width="7"
          height="7"
        /><rect x="3" y="14" width="7" height="7" /><rect
          x="14"
          y="14"
          width="7"
          height="7"
        /></svg
      >
    </button>
    <button
      class="w-8 h-8 rounded-lg flex items-center justify-center transition-colors {currentPage ===
      'tagger'
        ? 'bg-indigo-600 text-white'
        : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'} mx-auto"
      onclick={() => (currentPage = "tagger")}
      title={locale.t("nav.tagger")}
      aria-label={locale.t("nav.tagger")}
      aria-current={currentPage === "tagger" ? "page" : undefined}
    >
      <svg xmlns="http://www.w3.org/2000/svg" class="w-4.5 h-4.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20.59 13.41l-7.17 7.17a2 2 0 0 1-2.83 0L2 12V2h10l8.59 8.59a2 2 0 0 1 0 2.82z"/><line x1="7" y1="7" x2="7.01" y2="7"/></svg>
    </button>
    {#if canUseModelhub}
    <button
      class="w-8 h-8 rounded-lg flex items-center justify-center transition-colors {currentPage ===
      'modelhub'
        ? 'bg-indigo-600 text-white'
        : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'} mx-auto"
      onclick={() => (currentPage = "modelhub")}
      title={locale.t('nav.modelhub')}
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="w-4.5 h-4.5"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        ><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" /><polyline points="7 10 12 15 17 10" /><line x1="12" y1="15" x2="12" y2="3" /></svg
      >
    </button>
    {/if}
    <button
      class="w-8 h-8 rounded-lg flex items-center justify-center transition-colors {currentPage ===
      'artists'
        ? 'bg-indigo-600 text-white'
        : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'} mx-auto"
      onclick={() => (currentPage = "artists")}
      title={locale.t("nav.artist_gallery")}
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="w-4.5 h-4.5"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        ><circle cx="12" cy="8" r="4" /><path d="M4 21c0-4 4-7 8-7s8 3 8 7" /></svg
      >
    </button>

    <div class="flex-1"></div>

    <div class="relative mx-auto">
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <button
        bind:this={interrogateSidebarBtn}
        class="w-8 h-8 rounded-lg flex items-center justify-center transition-colors {showInterrogateQuickModal
          ? 'bg-indigo-600 text-white'
          : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}"
        onclick={() => { dismissInterrogateHint(); showInterrogateQuickModal = true; }}
        ondragenter={(e) => { e.preventDefault(); startInterrogateHoverTimer(); }}
        ondragover={(e) => { e.preventDefault(); }}
        ondragleave={cancelInterrogateHoverTimer}
        title={locale.t('generation.interrogate.title')}
      >
        <svg
          xmlns="http://www.w3.org/2000/svg"
          class="w-4.5 h-4.5 pointer-events-none"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
          ><path d="M3 7V5a2 2 0 0 1 2-2h2" /><path d="M17 3h2a2 2 0 0 1 2 2v2" /><path d="M21 17v2a2 2 0 0 1-2 2h-2" /><path d="M7 21H5a2 2 0 0 1-2-2v-2" /><circle cx="12" cy="12" r="3" /><path d="m16 16-1.5-1.5" /></svg
        >
      </button>
      {#if showInterrogateHint}
        <div
          role="status"
          class="absolute left-full top-1/2 z-50 ml-3 w-56 -translate-y-1/2 rounded-lg border border-[var(--theme-accent-500)] bg-neutral-800 p-2.5 pr-7 shadow-xl shadow-black/40"
        >
          <div
            class="absolute top-1/2 -left-1.25 h-2 w-2 -translate-y-1/2 rotate-45 border-b border-l border-[var(--theme-accent-500)] bg-neutral-800"
          ></div>
          <p class="text-xs leading-snug text-neutral-200">
            {locale.t("generation.interrogate.hint_moved")}
          </p>
          <button
            class="absolute top-1 right-1 flex h-5 w-5 items-center justify-center rounded text-neutral-400 hover:bg-neutral-700 hover:text-neutral-200"
            onclick={dismissInterrogateHint}
            aria-label={locale.t("common.close")}
          >
            <svg
              xmlns="http://www.w3.org/2000/svg"
              class="h-3 w-3"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
              ><line x1="18" y1="6" x2="6" y2="18" /><line x1="6" y1="6" x2="18" y2="18" /></svg
            >
          </button>
        </div>
      {/if}
    </div>

    <button
      class="w-8 h-8 rounded-lg flex items-center justify-center transition-colors {currentPage ===
      'settings'
        ? 'bg-indigo-600 text-white'
        : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'} mx-auto"
      onclick={() => (currentPage = "settings")}
      title={locale.t('nav.settings')}
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="w-4.5 h-4.5"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        ><circle cx="12" cy="12" r="3" /><path
          d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"
        /></svg
      >
    </button>

    <NotificationBell onOpenSettings={() => (currentPage = "settings")} />

    {#if terminalLog.canView}
      <button
        type="button"
        class="relative w-8 h-8 rounded-lg flex items-center justify-center transition-colors mx-auto {terminalLog.open
          ? 'bg-indigo-600 text-white'
          : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}"
        onclick={() => terminalLog.toggle()}
        aria-pressed={terminalLog.open}
        title="{locale.t('nav.logs')} ({formatCombo(shortcuts.effectiveCombo('global.terminal_log'))})"
        aria-label={locale.t('nav.logs')}
      >
        <svg
          xmlns="http://www.w3.org/2000/svg"
          class="w-4.5 h-4.5"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <polyline points="4 17 10 11 4 5" />
          <line x1="12" y1="19" x2="20" y2="19" />
        </svg>
        {#if terminalLog.unreadErrors > 0 && !terminalLog.open}
          <span
            class="absolute -top-0.5 -right-0.5 w-2.5 h-2.5 rounded-full bg-red-500 ring-2 ring-neutral-900 pointer-events-none"
            aria-hidden="true"
          ></span>
        {/if}
      </button>
    {/if}

    <!-- Keyboard shortcuts cheat sheet -->
    <button
      type="button"
      class="w-8 h-8 rounded-lg flex items-center justify-center text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200 transition-colors mx-auto mb-1"
      onclick={() => shortcuts.openCheatSheet()}
      title="{locale.t('nav.shortcuts')} ({formatCombo(shortcuts.effectiveCombo('global.cheat_sheet'))})"
      aria-label={locale.t('nav.shortcuts')}
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="w-4.5 h-4.5"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <rect x="2" y="4" width="20" height="16" rx="2" />
        <path d="M6 8h.01" />
        <path d="M10 8h.01" />
        <path d="M14 8h.01" />
        <path d="M18 8h.01" />
        <path d="M6 12h.01" />
        <path d="M10 12h.01" />
        <path d="M14 12h.01" />
        <path d="M18 12h.01" />
        <path d="M7 16h10" />
      </svg>
    </button>

    <!-- Connection status dot -->
    <div
      class="w-3 h-3 rounded-full mb-2 mx-auto transition-colors {connection.connected
        ? 'bg-green-500'
        : startupStatus
          ? 'bg-amber-500 animate-pulse'
          : 'bg-red-500'}"
      title={connection.connected ? locale.t('nav.connected') : startupStatus || locale.t('nav.disconnected')}
    ></div>

    <!-- Report a problem -->
    <button
      class="w-8 h-8 rounded-lg flex items-center justify-center text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200 transition-colors mx-auto mb-1"
      onclick={() => (showBugReport = true)}
      title={locale.t('nav.report_bug')}
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="w-4.5 h-4.5"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        ><path d="m8 2 1.88 1.88" /><path d="M14.12 3.88 16 2" /><path
          d="M9 7.13v-1a3.003 3.003 0 1 1 6 0v1"
        /><path
          d="M12 20c-3.3 0-6-2.7-6-6v-3a4 4 0 0 1 4-4h4a4 4 0 0 1 4 4v3c0 3.3-2.7 6-6 6"
        /><path d="M12 20v-9" /><path d="M6.53 9C4.6 8.8 3 7.1 3 5" /><path
          d="M6 13H2"
        /><path d="M3 21c0-2.1 1.7-3.9 3.8-4" /><path d="M20.97 5c0 2.1-1.6 3.8-3.5 4" /><path
          d="M22 13h-4"
        /><path d="M17.2 17c2.1.1 3.8 1.9 3.8 4" /></svg
      >
    </button>

    <ComfyUiVersionBadge />
    <span
      class="mooshie-branding text-[10px] text-neutral-500 text-center mb-2 select-none cursor-default"
      role="button"
      tabindex="0"
      onclick={handleVersionTap}
      onkeydown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          handleVersionTap();
        }
      }}
    >v{appVersion}</span>
    </nav>
  </div>

  <!-- Main content, with the settings tabs above it on the Generate page so
       the sidebar column keeps the full height. -->
  <div class="flex min-w-0 flex-1 flex-col gap-1.5">
  {#if currentPage === "generate"}
    <GenerationTabStrip />
  {/if}
  <!-- The Generate page draws its own cards (side panels, preview, drawer), so it skips the frame. -->
  <main class="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden {currentPage === 'generate'
    ? ''
    : 'md:rounded-2xl md:border md:border-neutral-800 md:bg-neutral-950'}">
    <UpdateNotification {userRole} />
    <DownloadBanner />
    {@render startupBanner(false)}
    <div class="relative flex-1 overflow-hidden md:min-h-0" inert={startup.locked}>
    {#if currentPage === "generate"}
      <GenerationPage />
    {:else if currentPage === "music"}
      <MusicPage {userRole} />
    {:else if currentPage === "model3d" && model3d.enabled}
      <Model3DPage {userRole} />
    {:else if currentPage === "scene"}
      <ScenePage
        onOpenSettings={() => (currentPage = "settings")}
        onSwitchToGenerate={() => openGenerationWorkspace("video")}
      />
    {:else if currentPage === "comic"}
      <ComicPage />
    {:else if currentPage === "gallery"}
      <GalleryPage onSwitchToGenerate={() => (currentPage = "generate")} onMake3D={model3d.enabled ? (image) => { void model3d.useGalleryImage(image); currentPage = "model3d"; } : undefined} />
    {:else if currentPage === "tagger"}
      <TaggerPage onSendToGenerate={() => (currentPage = "generate")} onOpenSettings={() => (currentPage = "settings")} />
    {:else if currentPage === "modelhub"}
      <ModelHubPage />
    {:else if currentPage === "artists"}
      <ArtistGalleryPage
        manifestUrl={connection.artistGalleryManifestUrl}
        oninsertTag={handleArtistTagInsert}
        oninsertCharacter={handleCharacterInsert}
        ongeneratePreview={handleArtistGeneratePreview}
        previewStatus={artistPreviewStatus}
      />
    {:else if currentPage === "settings"}
      <SettingsPage {userRole} requestedCategory={requestedSettingsTab} />
    {/if}
    </div>
  </main>
  {#if terminalLog.canView && terminalLog.open}
    <TerminalLog onclose={() => terminalLog.close()} />
  {/if}
  </div>
</div>
<MusicBottomPlayer onOpen={() => { music.view = "generate"; currentPage = "music"; }} />
</div>
{/if}

<!-- Startup / ComfyUI status line; both layouts render it. -->
{#snippet startupBanner(phone: boolean)}
  {#if startupStatus && !connection.connected && !startup.locked}
    <div class="{phone ? 'mx-2 mt-2' : 'mb-1'} flex shrink-0 items-center gap-2 rounded-[var(--app-panel-radius)] border border-amber-800/60 bg-amber-950/85 px-4 py-2.5 text-sm text-amber-100 shadow-lg shadow-black/20 backdrop-blur-sm">
      {#if startupStatusKind === "manual" || startupStatusKind === "error"}
        <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/></svg>
        <span class="min-w-0 flex-1 truncate" title={startupStatus}>{startupStatus}</span>
        {#if startupStatusKind === "error"}
          <button
            class="shrink-0 px-2.5 py-1 bg-amber-900/70 hover:bg-amber-800/80 border border-amber-700/60 text-amber-100 rounded text-xs transition-colors cursor-pointer"
            onclick={() => {
              externalComfyOpen = true;
            }}
          >
            {locale.t("app.external_comfy.show_details")}
          </button>
        {/if}
        <button
          class="shrink-0 px-3 py-1 bg-indigo-600 hover:bg-indigo-500 text-white rounded text-xs transition-colors cursor-pointer"
          onclick={async () => {
            try {
              startupStatus = locale.t("app.status.starting_comfyui");
              startupStatusKind = "starting";
              const result = await ipcInvoke<string>("start_comfyui");
              if (result === "spawned") {
                startupStatus = locale.t("app.status.starting_comfyui");
                startupStatusKind = "starting";
              } else if (result === "already_running" || result === "skipped") {
                startupStatus = locale.t("app.status.connecting");
                startupStatusKind = "connecting";
                try {
                  await models.refresh();
                  if (models.checkpoints.length > 0) {
                    connection.connected = true;
                    generation.applyDefaultsIfNeeded(models.checkpoints, models.vaes);
                  }
                  startupStatus = "";
                  startupStatusKind = "idle";
                } catch (refreshError) {
                  console.error("Model refresh failed (already running):", refreshError);
                }
              }
            } catch (e) {
              showComfyStartupIssue(e, String(e));
            }
          }}
        >
          {locale.t("app.start_comfyui")}
        </button>
      {:else}
        <div class="w-4 h-4 shrink-0 border-2 border-amber-400 border-t-transparent rounded-full animate-spin"></div>
        <span class="min-w-0 flex-1 truncate" title={startupStatus}>{startupStatus}</span>
      {/if}
    </div>
  {/if}
  {#if startup.locked}
    <div class="{phone ? 'mx-2 mt-2' : 'mb-1'} flex shrink-0 items-center gap-3 rounded-[var(--app-panel-radius)] border border-neutral-700 bg-neutral-900 px-4 py-3 text-sm text-neutral-300" role="status">
      <div class="h-4 w-4 shrink-0 animate-spin rounded-full border-2 border-indigo-400 border-t-transparent"></div>
      <div class="min-w-0 flex-1">
        <span class="block truncate">{startupStatus || locale.t("app.startup.initializing")}</span>
        {#if comfyuiUpdate.updating && comfyuiUpdate.detail}
          <span class="mt-0.5 block truncate font-mono text-xs text-neutral-400" title={comfyuiUpdate.detail}>{comfyuiUpdate.detail}</span>
        {/if}
      </div>
    </div>
  {/if}
{/snippet}

<!-- App-wide modals (both portaled), opened from either layout. -->
<ExternalComfyModal
  open={externalComfyOpen}
  payload={externalComfyPayload}
  serverUrl={comfyServerUrl}
  onclose={() => {
    externalComfyOpen = false;
  }}
  onrestarted={() => {
    externalComfyOpen = false;
    startupStatus = locale.t("app.status.starting_comfyui");
    startupStatusKind = "starting";
  }}
/>
<ImageEditor onSwitchToGenerate={() => (currentPage = "generate")} />
<BgRemovalBanner />
<DepthMapBanner {userRole} />
<WorkspaceRecoveryBanner
  onRestoreCanvas={() => {
    currentPage = "generate";
    canvas.requestRecoveryRestore();
  }}
/>
<PhotopeaEditor
  open={photopeaOpen}
  image={photopeaImage}
  onclose={() => {
    photopeaOpen = false;
    photopeaImage = null;
  }}
  onsaved={(filename) => {
    void gallery.addPersistedImage(filename);
    gallery.showToast(locale.t("photopea.saved"), "success");
  }}
/>

<!-- Lightbox overlay -->
{#if gallery.lightboxOpen && (gallery.selectedImage || gallery.lightboxUrl)}
  <div
    use:portal
    class="lightbox-backdrop fixed inset-0 bg-black/90 z-50 flex {visionSimClass}"
    role="dialog"
    tabindex="-1"
    use:focusOnMount
  >
    <!-- Metadata side panel -->
    {#if gallery.selectedImage}
      <div class="h-full flex shrink-0" style="width: {metadataPanelCollapsed ? 36 : metadataPanelWidth}px;">
        {#if !metadataPanelCollapsed}
          <div class="flex-1 h-full overflow-y-auto bg-neutral-900/95 p-4 text-xs text-neutral-200 select-text" style="min-width: 0;">
            <div class="flex items-center justify-between gap-2 mb-3">
              <span class="font-semibold text-sm text-neutral-100">{locale.t("gallery.image_info")}</span>
              <div class="flex items-center gap-1">
                {#if loadingLightboxMetadata}
                  <span class="text-[10px] text-neutral-400">{locale.t("common.loading")}</span>
                {/if}
                <button
                  class="p-1 rounded transition-colors {imageInfoEditing ? 'bg-neutral-700 text-neutral-100' : 'text-neutral-400 hover:bg-neutral-700 hover:text-neutral-200'}"
                  onclick={() => (imageInfoEditing = !imageInfoEditing)}
                  aria-pressed={imageInfoEditing}
                  title={locale.t("gallery.info_fields.edit")}
                  aria-label={locale.t("gallery.info_fields.edit")}
                >
                  <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/></svg>
                </button>
                <button
                  class="p-1 rounded hover:bg-neutral-700 text-neutral-400 hover:text-neutral-200 transition-colors"
                  onclick={() => (metadataPanelCollapsed = true)}
                  title={locale.t("gallery.collapse_panel")}
                >
                  <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"/></svg>
                </button>
              </div>
            </div>

            <!-- Board selector -->
            <div class="mb-3">
              <label class="block text-[10px] text-neutral-500 mb-1 uppercase tracking-wider">{locale.t("gallery.board")}</label>
              <select
                class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-200"
                value={boardLabel(gallery.selectedImage)}
                onchange={(e) => assignBoard(gallery.selectedImage!, (e.target as HTMLSelectElement).value)}
              >
                <option value="Unsorted">{locale.t("gallery.unsorted")}</option>
                {#each gallery.boards as board}
                  <option value={board}>{board}</option>
                {/each}
              </select>
            </div>

            <div class="mb-1 flex items-center justify-between gap-2">
              <div class="flex items-center" role="group" aria-label={locale.t("gallery.rating")}>
                {#each Array.from({ length: GALLERY_MAX_RATING }, (_, i) => i + 1) as stars}
                  <button
                    class="px-0.5 text-lg leading-none transition-colors {stars <= gallery.getRating(gallery.selectedImage) ? 'text-amber-300' : 'text-neutral-600 hover:text-neutral-400'}"
                    title={locale.t("gallery.rate_stars", { count: String(stars) })}
                    aria-label={locale.t("gallery.rate_stars", { count: String(stars) })}
                    onclick={() => gallery.setRating(gallery.selectedImage!, gallery.getRating(gallery.selectedImage!) === stars ? 0 : stars)}
                  >★</button>
                {/each}
              </div>
              <div class="flex items-center gap-1">
                <button
                  class="px-2 py-1 rounded text-xs transition-colors {gallery.isFavourite(gallery.selectedImage) ? 'bg-pink-700/80 hover:bg-pink-600 text-white' : 'bg-neutral-800 hover:bg-neutral-700 text-neutral-300'}"
                  aria-pressed={gallery.isFavourite(gallery.selectedImage)}
                  title={locale.t(gallery.isFavourite(gallery.selectedImage) ? "gallery.unfavourite" : "gallery.favourite")}
                  onclick={() => gallery.toggleFavourite(gallery.selectedImage!)}
                >♥</button>
                <button
                  class="px-2 py-1 rounded text-[10px] font-semibold transition-colors {gallery.isNsfw(gallery.selectedImage) ? 'bg-red-900/80 hover:bg-red-800 text-red-200' : 'bg-neutral-800 hover:bg-neutral-700 text-neutral-300'}"
                  aria-pressed={gallery.isNsfw(gallery.selectedImage)}
                  title={locale.t(gallery.isNsfw(gallery.selectedImage) ? "gallery.mark_safe" : "gallery.mark_nsfw")}
                  onclick={() => gallery.toggleNsfw(gallery.selectedImage!)}
                >{locale.t("gallery.nsfw_badge")}</button>
              </div>
            </div>
            <p class="mb-3 text-[10px] text-neutral-500">{locale.t("gallery.lightbox_shortcuts")}</p>

            {#if gallery.selectedImage.linked_folder}
              <div class="mb-3">
                <div class="text-[10px] text-neutral-500 mb-1 uppercase tracking-wider">{locale.t("gallery.linked_folder")}</div>
                <p class="text-neutral-300 break-all">{gallery.selectedImage.linked_folder}</p>
              </div>
            {/if}

            {#if gallery.selectedImage.generationTimeMs != null}
              <div class="mb-3 flex justify-between gap-2">
                <span class="text-[10px] text-neutral-500 uppercase tracking-wider">{locale.t("gallery.generation_time")}</span>
                <span class="text-neutral-200">{formatGenerationTime(gallery.selectedImage.generationTimeMs, locale.current)}</span>
              </div>
            {/if}

            {#if imageInfoEditing}
              <!-- Field picker: show/hide and reorder. Applies to every image. -->
              <div class="mb-3 rounded-lg border border-neutral-700 bg-neutral-800/60 p-2">
                <div class="mb-1.5 flex items-center justify-between gap-2">
                  <span class="text-[10px] text-neutral-500 uppercase tracking-wider">{locale.t("gallery.info_fields.title")}</span>
                  <button
                    class="text-[10px] text-indigo-400 hover:text-indigo-300 disabled:text-neutral-600"
                    disabled={imageInfoPrefs.order.length === 0 && imageInfoPrefs.hidden.length === 0}
                    onclick={() => setImageInfoPrefs(EMPTY_PREFS)}
                  >{locale.t("common.reset")}</button>
                </div>
                <ul class="space-y-0.5">
                  {#each imageInfoEditorFields as key, i (key)}
                    {@const shown = !imageInfoPrefs.hidden.includes(key)}
                    <li class="flex items-center gap-1.5 rounded px-1 py-0.5 hover:bg-neutral-700/50">
                      <label class="flex min-w-0 flex-1 items-center gap-1.5 cursor-pointer {shown ? 'text-neutral-200' : 'text-neutral-500'}">
                        <input
                          type="checkbox"
                          class="accent-indigo-500"
                          checked={shown}
                          onchange={() => setImageInfoPrefs(toggleField(key, imageInfoPrefs))}
                        />
                        <span class="truncate">{metadataLabel(key)}</span>
                      </label>
                      <button
                        class="p-0.5 rounded text-neutral-400 hover:text-neutral-100 hover:bg-neutral-700 disabled:opacity-30 disabled:hover:bg-transparent"
                        disabled={i === 0}
                        onclick={() => setImageInfoPrefs(moveField(imageInfoEditorFields, key, -1, imageInfoPrefs))}
                        title={locale.t("gallery.info_fields.move_up")}
                        aria-label={locale.t("gallery.info_fields.move_up")}
                      >
                        <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="18 15 12 9 6 15"/></svg>
                      </button>
                      <button
                        class="p-0.5 rounded text-neutral-400 hover:text-neutral-100 hover:bg-neutral-700 disabled:opacity-30 disabled:hover:bg-transparent"
                        disabled={i === imageInfoEditorFields.length - 1}
                        onclick={() => setImageInfoPrefs(moveField(imageInfoEditorFields, key, 1, imageInfoPrefs))}
                        title={locale.t("gallery.info_fields.move_down")}
                        aria-label={locale.t("gallery.info_fields.move_down")}
                      >
                        <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>
                      </button>
                    </li>
                  {/each}
                </ul>
              </div>
            {/if}

            {#if lightboxMetadata}
              {@const fields = visibleFields(lightboxMetadata, imageInfoPrefs)}
              <div class="space-y-1.5">
                {#each fields as key, i (key)}
                  {@const value = lightboxMetadata[key]}
                  {#if BLOCK_FIELDS.has(key)}
                    <div class="{i > 0 ? 'pt-1.5' : ''} pb-1.5">
                      <label class="block text-[10px] text-neutral-500 mb-1 uppercase tracking-wider">{metadataLabel(key)}</label>
                      <p class="text-neutral-200 whitespace-pre-wrap wrap-break-word leading-relaxed">{value}</p>
                    </div>
                  {:else if key === "loras"}
                    {@const loras = parseLoraField(value)}
                    <div class="flex justify-between gap-2">
                      <span class="text-neutral-500 shrink-0">{metadataLabel(key)}</span>
                      <ul class="min-w-0 space-y-1 text-right">
                        {#each loras as lora, j (j)}
                          {@const weight = formatLoraWeight(lora)}
                          <li class="flex items-center justify-end gap-1.5">
                            <span class="min-w-0 truncate text-neutral-200" title={lora.name}>{loraDisplayName(lora.name)}</span>
                            {#if weight}
                              <span class="shrink-0 rounded px-1.5 py-px font-mono text-[10px] tabular-nums {lora.model !== null && lora.model < 0 ? 'bg-rose-500/15 text-rose-300' : 'bg-amber-500/15 text-amber-300'}">{weight}</span>
                            {/if}
                          </li>
                        {/each}
                      </ul>
                    </div>
                  {:else}
                    <div class="flex justify-between gap-2">
                      <span class="text-neutral-500 shrink-0">{metadataLabel(key)}</span>
                      <span class="text-neutral-200 text-right break-all">{value}</span>
                    </div>
                  {/if}
                {/each}
              </div>
            {:else if !loadingLightboxMetadata}
              <span class="text-neutral-500">{locale.t("gallery.no_metadata")}</span>
            {/if}
          </div>
          <!-- Resize handle -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            class="relative w-1.5 cursor-col-resize hover:bg-indigo-500/40 active:bg-indigo-500/60 transition-colors shrink-0 flex items-center justify-center group"
            onmousedown={startMetadataResize}
          >
          </div>
        {:else}
          <!-- Collapsed: just a narrow strip with expand button -->
          <div class="w-9 h-full bg-neutral-900/95 border-r border-neutral-700 flex flex-col items-center pt-4 shrink-0">
            <button
              class="p-1 rounded hover:bg-neutral-700 text-neutral-400 hover:text-neutral-200 transition-colors"
              onclick={() => (metadataPanelCollapsed = false)}
              title={locale.t("gallery.show_panel")}
            >
              <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"/></svg>
            </button>
          </div>
        {/if}
      </div>
    {/if}

    <!-- Image area -->
    <div
      class="flex-1 h-full flex items-center justify-center relative"
      role="button"
      tabindex="0"
      onclick={(e) => { if (e.target === e.currentTarget) gallery.closeLightbox(); }}
      onkeydown={handleLightboxAreaKeydown}
    >
      <!-- Close button -->
      <button
        class="absolute top-4 right-4 text-white text-2xl hover:text-neutral-300 z-10"
        onclick={() => gallery.closeLightbox()}
      >
        &times;
      </button>

      <!-- Grid/single toggle. Only a variations run has anything to toggle,
           so this is the one place the two views meet: the grid is the default
           for such a run, and this is the way back to a single image (and back
           again). Sits left of the close button; the next arrow shares the same
           column but is vertically centred, so they do not overlap. -->
      {#if gallery.lightboxHasBatchGrid}
        <button
          class="absolute top-4 right-14 z-10 w-8 h-8 flex items-center justify-center rounded-lg bg-black/40 hover:bg-black/70 text-white transition-colors"
          onclick={() => (gallery.lightboxGrid = !gallery.lightboxGrid)}
          title={locale.t(gallery.lightboxGrid ? "gallery.lightbox.single_title" : "gallery.lightbox.grid_title")}
        >
          {#if gallery.lightboxGrid}
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"/></svg>
          {:else}
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/></svg>
          {/if}
        </button>
      {/if}

      <!-- Arrow navigation -->
      {#if gallery.selectedImage && (visibleGalleryImages.length > 1 || gallery.sessionImages.length > 1)}
        <button
          class="absolute left-3 top-1/2 -translate-y-1/2 z-10 w-10 h-10 flex items-center justify-center rounded-full bg-black/40 hover:bg-black/70 text-white transition-colors"
          onclick={() => navigateLightbox("prev")}
          title={locale.t("gallery.lightbox.prev_title")}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-5 h-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"/></svg>
        </button>
        <button
          class="absolute right-14 top-1/2 -translate-y-1/2 z-10 w-10 h-10 flex items-center justify-center rounded-full bg-black/40 hover:bg-black/70 text-white transition-colors"
          onclick={() => navigateLightbox("next")}
          title={locale.t("gallery.lightbox.next_title")}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-5 h-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"/></svg>
        </button>
      {/if}

      <!-- Action buttons. For a video the player owns the bottom of the frame,
           so this bar sits above the player's control chrome (~90px tall)
           instead of on top of it.
           Hidden in grid mode: there each tile carries its own bar, and one
           shared bar floating over four images would not say which it acts on. -->
      {#if gallery.selectedImage && !gallery.lightboxGrid}
      <div class="absolute {gallery.lightboxIsVideo ? 'bottom-28' : 'bottom-6'} left-1/2 -translate-x-1/2 z-10 flex items-center gap-1.5 bg-neutral-900/70 backdrop-blur-sm rounded-xl px-2 py-1.5 border border-neutral-700/50">
        {#if !gallery.lightboxIsVideo}
        <!-- Generation group -->
        <button
          title={locale.t("gallery.img2img")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && img2imgImage(gallery.selectedImage)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/></svg>
        </button>
        <button
          title={locale.t("gallery.inpaint")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && inpaintImage(gallery.selectedImage)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19l7-7 3 3-7 7-3-3z"/><path d="M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z"/><path d="M2 2l7.586 7.586"/><circle cx="11" cy="11" r="2"/></svg>
        </button>
        {#if gallery.selectedImage && !gallery.selectedImage.is_upscaled}
          <button
            title={locale.t("gallery.upscale")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
            onclick={() => gallery.selectedImage && upscaleImage(gallery.selectedImage)}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="11" y1="8" x2="11" y2="14"/><line x1="8" y1="11" x2="14" y2="11"/></svg>
          </button>
        {/if}
        <!-- Director Tools. Gallery images are acted on from here far more often
             than from a grid tile's hover bar, so the NovelAI-only entry point
             has to exist at full size too. -->
        {#if directorToolsAvailable()}
          <button
            title={locale.t("novelai.director.action")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
            onclick={() => gallery.selectedImage && directorTools.open(gallery.selectedImage, gallery.lightboxUrl ?? null)}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 4V2"/><path d="M15 16v-2"/><path d="M8 9h2"/><path d="M20 9h2"/><path d="M17.8 11.8L19 13"/><path d="M15 9h.01"/><path d="M17.8 6.2L19 5"/><path d="M3 21l9-9"/><path d="M12.2 6.2L11 5"/></svg>
          </button>
        {/if}
        {#if generation.isNovelAi && generation.supportsNovelAiPreciseReference && gallery.selectedImage && !isVideoImage(gallery.selectedImage)}
          <button
            title={locale.t("generation.novelai.reference.send_to")}
            aria-label={locale.t("generation.novelai.reference.send_to")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
            onclick={() => gallery.selectedImage && void addOutputImageAsPreciseReference(gallery.selectedImage)}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><line x1="19" y1="8" x2="19" y2="14"/><line x1="22" y1="11" x2="16" y2="11"/></svg>
          </button>
        {/if}
        <!-- Enhance, Upscale and Variations. All three sit beside Director
             Tools for the same reason: the image being worked on is usually the
             one already open at full size here. They open one modal on three
             tabs, so landing on the wrong one costs a click, not a reopen. -->
        {#if naiImageEnhanceAvailable()}
          <button
            title={locale.t("novelai.enhance.tab_upscale")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
            onclick={() => gallery.selectedImage && naiImageEnhance.open(gallery.selectedImage, gallery.lightboxUrl ?? null, "upscale")}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6"/><path d="M20 4l-7 7"/><path d="M10 20H4v-6"/><path d="M4 20l7-7"/></svg>
          </button>
          <button
            title={locale.t("novelai.enhance.tab_variations")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
            onclick={() => gallery.selectedImage && naiImageEnhance.open(gallery.selectedImage, gallery.lightboxUrl ?? null, "variations")}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="12" height="12" rx="2"/><path d="M15 5.5A2.5 2.5 0 0 0 12.5 3h-7A2.5 2.5 0 0 0 3 5.5v7A2.5 2.5 0 0 0 5.5 15"/></svg>
          </button>
          <button
            title={locale.t("novelai.enhance.action")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
            onclick={() => gallery.selectedImage && naiImageEnhance.open(gallery.selectedImage, gallery.lightboxUrl ?? null)}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 20l9-9"/><path d="M14.5 6.5l3 3"/><path d="M13 3.5l1 2.2 2.2 1-2.2 1-1 2.2-1-2.2-2.2-1 2.2-1z"/><path d="M19 13l.7 1.6 1.6.7-1.6.7-.7 1.6-.7-1.6-1.6-.7 1.6-.7z"/></svg>
          </button>
        {/if}
        {#if naiPostProcessModalAvailable()}
          <button
            title={locale.t("novelai.enhance.tab_local_refine")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-indigo-300 hover:text-indigo-200 transition-colors"
            onclick={() => gallery.selectedImage && naiImageEnhance.open(gallery.selectedImage, gallery.lightboxUrl ?? null, "local_refine")}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="17 11 12 6 7 11"/><polyline points="17 18 12 13 7 18"/></svg>
          </button>
          <button
            title={locale.t("novelai.enhance.tab_face_detail")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-indigo-300 hover:text-indigo-200 transition-colors"
            onclick={() => gallery.selectedImage && naiImageEnhance.open(gallery.selectedImage, gallery.lightboxUrl ?? null, "face_detail")}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><circle cx="9" cy="10" r="1"/><circle cx="15" cy="10" r="1"/><path d="M8.5 14.5a4 4 0 0 0 7 0"/></svg>
          </button>
        {/if}
        <button
          title={locale.t("gallery.make_video")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && makeVideoFromImage(gallery.selectedImage)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="2" width="20" height="20" rx="2.18" ry="2.18"/><line x1="7" y1="2" x2="7" y2="22"/><line x1="17" y1="2" x2="17" y2="22"/><line x1="2" y1="12" x2="22" y2="12"/><line x1="2" y1="7" x2="7" y2="7"/><line x1="2" y1="17" x2="7" y2="17"/><line x1="17" y1="17" x2="22" y2="17"/><line x1="17" y1="7" x2="22" y2="7"/></svg>
        </button>
        <button
          title={locale.t("gallery.add_video_reference")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && addImageAsVideoReference(gallery.selectedImage)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 2 7 12 12 22 7 12 2"/><polyline points="2 17 12 22 22 17"/><polyline points="2 12 12 17 22 12"/></svg>
        </button>
        <button
          title={locale.t("gallery.remix")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && applyMetadataToGeneration(gallery.selectedImage, "remix")}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"/><polyline points="1 20 1 14 7 14"/><path d="M3.51 9a9 9 0 0114.13-3.36L23 10M1 14l5.37 4.36A9 9 0 0020.49 15"/></svg>
        </button>
        <button
          title={locale.t("gallery.edit")}
          aria-label={locale.t("gallery.edit")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && imageEditor.open(gallery.selectedImage, gallery.lightboxUrl ?? null)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M18 22V8a2 2 0 0 0-2-2H2"/></svg>
        </button>
        {#if gallery.selectedImage && !isVideoImage(gallery.selectedImage)}
          <button
            title={locale.t("gallery.remove_bg")}
            aria-label={locale.t("gallery.remove_bg")}
            disabled={bgRemoval.busy}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 disabled:opacity-40 transition-colors"
            onclick={() => gallery.selectedImage && void bgRemoval.runForGalleryImage(gallery.selectedImage, { openInLightbox: true })}
          >
            {#if bgRemoval.running}
              <Spinner size="h-4 w-4" />
            {:else}
              <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><line x1="20" y1="4" x2="8.12" y2="15.88"/><line x1="14.47" y1="14.48" x2="20" y2="20"/><line x1="8.12" y1="8.12" x2="12" y2="12"/></svg>
            {/if}
          </button>
          {#if connection.connected}
            <button
              title={locale.t("gallery.extract_depth")}
              aria-label={locale.t("gallery.extract_depth")}
              disabled={depthMap.busy}
              class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 disabled:opacity-40 transition-colors"
              onclick={() => gallery.selectedImage && void depthMap.runForGalleryImage(gallery.selectedImage, { openInLightbox: true })}
            >
              {#if depthMap.running}
                <Spinner size="h-4 w-4" />
              {:else}
                <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m8 3 4 8 5-5 5 15H2L8 3z"/></svg>
              {/if}
            </button>
          {/if}
        {/if}
        {#if !generation.isNovelAi && !generation.isComfyPartner && (!gallery.selectedImage || !isVideoImage(gallery.selectedImage))}
          <button
            title={locale.t("gallery.use_as_control")}
            aria-label={locale.t("gallery.use_as_control")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-indigo-300 hover:text-indigo-200 transition-colors"
            onclick={() => {
              const target = gallery.selectedImage
                ? useOutputImageAsControl(gallery.selectedImage)
                : gallery.lightboxUrl
                  ? useImageUrlAsControl(gallery.lightboxUrl)
                  : null;
              if (target) {
                void target.then((ok) => {
                  if (ok) {
                    currentPage = "generate";
                    gallery.closeLightbox();
                  }
                });
              }
            }}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="21" y1="4" x2="14" y2="4"/><line x1="10" y1="4" x2="3" y2="4"/><line x1="21" y1="12" x2="12" y2="12"/><line x1="8" y1="12" x2="3" y2="12"/><line x1="21" y1="20" x2="16" y2="20"/><line x1="12" y1="20" x2="3" y2="20"/><line x1="14" y1="2" x2="14" y2="6"/><line x1="8" y1="10" x2="8" y2="14"/><line x1="16" y1="18" x2="16" y2="22"/></svg>
          </button>
        {/if}
        <button
          title={locale.t("gallery.edit_photopea")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && editInPhotopea(gallery.selectedImage)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"/><path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4 12.5-12.5z"/></svg>
        </button>

        <!-- Separator -->
        <div class="w-px h-5 bg-neutral-700/60 mx-0.5"></div>

        <!-- Reuse group -->
        <button
          title={locale.t("gallery.interrogate_tags")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && interrogateFromGallery(gallery.selectedImage)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>
        </button>
        <button
          title={locale.t("gallery.open_in_tagger")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => {
            if (gallery.selectedImage) {
              void tagger.openWithGalleryImage(gallery.selectedImage);
              gallery.closeLightbox();
              currentPage = "tagger";
            }
          }}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20.59 13.41l-7.17 7.17a2 2 0 0 1-2.83 0L2 12V2h10l8.59 8.59a2 2 0 0 1 0 2.82z"/><line x1="7" y1="7" x2="7.01" y2="7"/></svg>
        </button>
        <button
          title={locale.t("gallery.reuse_settings")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && applyMetadataToGeneration(gallery.selectedImage, "settings")}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 00.33 1.82l.06.06a2 2 0 010 2.83 2 2 0 01-2.83 0l-.06-.06a1.65 1.65 0 00-1.82-.33 1.65 1.65 0 00-1 1.51V21a2 2 0 01-4 0v-.09A1.65 1.65 0 009 19.4a1.65 1.65 0 00-1.82.33l-.06.06a2 2 0 01-2.83-2.83l.06-.06A1.65 1.65 0 004.68 15a1.65 1.65 0 00-1.51-1H3a2 2 0 010-4h.09A1.65 1.65 0 004.6 9a1.65 1.65 0 00-.33-1.82l-.06-.06a2 2 0 012.83-2.83l.06.06A1.65 1.65 0 009 4.68a1.65 1.65 0 001-1.51V3a2 2 0 014 0v.09a1.65 1.65 0 001 1.51 1.65 1.65 0 001.82-.33l.06-.06a2 2 0 012.83 2.83l-.06.06A1.65 1.65 0 0019.4 9a1.65 1.65 0 001.51 1H21a2 2 0 010 4h-.09a1.65 1.65 0 00-1.51 1z"/></svg>
        </button>
        <button
          title={locale.t("gallery.reuse_seed")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && applyMetadataToGeneration(gallery.selectedImage, "seed")}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2v20"/><path d="M5 7h7"/><path d="M5 12h7"/><path d="M5 17h7"/></svg>
        </button>

        <!-- Separator -->
        <div class="w-px h-5 bg-neutral-700/60 mx-0.5"></div>

        <!-- Compare group -->
        {#if gallery.selectedImage?.gallery_filename}
          <button
            title={locale.t("gallery.semantic.find_similar")}
            aria-label={locale.t("gallery.semantic.find_similar")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-indigo-200 transition-colors"
            onclick={() => {
              const target = gallery.selectedImage;
              if (!target) return;
              gallery.closeLightbox();
              currentPage = "gallery";
              semantic.setSearchMode("semantic");
              void semantic.searchSimilarGalleryImage(target);
            }}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>
          </button>
        {/if}
        <button
          title={gallery.selectedImage ? comparePinLabel(gallery.selectedImage) : locale.t("gallery.compare.pin")}
          class="flex items-center justify-center w-8 h-8 rounded-lg transition-colors {gallery.comparePin && gallery.comparePin === gallery.selectedImage
            ? 'bg-indigo-600/80 hover:bg-indigo-500 text-neutral-100'
            : 'bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100'}"
          onclick={() => gallery.selectedImage && gallery.toggleComparePin(gallery.selectedImage)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><line x1="12" y1="4" x2="12" y2="20"/><polyline points="7 10 5 12 7 14"/><polyline points="17 10 19 12 17 14"/></svg>
        </button>
        <!-- Separator (inside the guard: with no image-only group there is
             nothing to separate, so a video would show a floating rule) -->
        <div class="w-px h-5 bg-neutral-700/60 mx-0.5"></div>
        {/if}

        <!-- Export group -->
        <button
          title={locale.t(gallery.lightboxIsVideo ? "gallery.save_video_as" : "gallery.save_as")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors disabled:opacity-50 disabled:cursor-not-allowed"
          disabled={gallery.saving}
          onclick={() => gallery.selectedImage && gallery.saveImageAs(gallery.selectedImage)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
        </button>
        {#if generation.manualSaveMode && gallery.selectedImage && !gallery.selectedImage.gallery_filename}
          <button
            title={locale.t('gallery.save_to_folder')}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-indigo-700/80 hover:bg-indigo-600 text-neutral-100 transition-colors"
            onclick={() => gallery.selectedImage && saveToDir(gallery.selectedImage)}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/><line x1="12" y1="11" x2="12" y2="17"/><line x1="9" y1="14" x2="15" y2="14"/></svg>
          </button>
        {/if}
        <button
          title={locale.t('gallery.copy_clipboard')}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
          onclick={() => gallery.selectedImage && gallery.copyToClipboard(gallery.selectedImage)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
        </button>

        <!-- Separator -->
        <div class="w-px h-5 bg-neutral-700/60 mx-0.5"></div>

        <!-- Delete (destructive) -->
        <button
          title={locale.t("gallery.delete")}
          class="flex items-center justify-center w-8 h-8 rounded-lg bg-red-900/60 hover:bg-red-800 text-red-400 hover:text-red-300 transition-colors"
          onclick={deleteLightboxImage}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>
        </button>
      </div>
      {/if}

      {#if !gallery.selectedImage && gallery.lightboxUrl}
        <div class="absolute bottom-6 left-1/2 -translate-x-1/2 z-10 flex items-center gap-1.5 bg-neutral-900/70 backdrop-blur-sm rounded-xl px-2 py-1.5 border border-neutral-700/50">
          <button
            title={locale.t("gallery.inpaint")}
            class="flex items-center justify-center w-8 h-8 rounded-lg bg-neutral-800/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
            onclick={inpaintLightboxPreview}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19l7-7 3 3-7 7-3-3z"/><path d="M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z"/><path d="M2 2l7.586 7.586"/><circle cx="11" cy="11" r="2"/></svg>
          </button>
        </div>
      {/if}

      {#if gallery.lightboxGrid}
        <!-- A variations run is one result in four pieces, so the lightbox
             shows all four rather than whichever came back last. Each tile is
             its own small lightbox: it selects on click (driving the metadata
             panel beside it), carries its own actions on hover, and can be
             expanded, sent onward or deleted without disturbing the others. -->
        <div class="w-full h-full overflow-y-auto p-6 pt-16 flex items-center justify-center">
          <div class="grid grid-cols-2 gap-3 w-full max-w-5xl">
            {#each gallery.lightboxBatch as tile (tile.filename)}
              {@const tileSrc = batchTileSrc(tile)}
              {@const isActive = tile === gallery.selectedImage}
              {@const tileTransparent = isTransparentImage(tile) || batchAlphaKeys.has(tile.filename)}
              {@const layerInfo = mingLayerBadgeInfo(tile, gallery.lightboxBatch)}
              <div
                class="group relative rounded-lg overflow-hidden bg-neutral-900/60 {isActive
                  ? 'ring-2 ring-indigo-400'
                  : 'ring-1 ring-neutral-800'}"
              >
                <button
                  class="flex w-full items-center justify-center cursor-zoom-in"
                  onclick={() => selectBatchTile(tile)}
                  title={locale.t("gallery.lightbox.open_tile")}
                >
                  {#if tileSrc}
                    <img
                      src={tileSrc}
                      alt={tile.filename}
                      onload={(e) => {
                        if (detectImageAlpha(e.currentTarget as HTMLImageElement)) {
                          batchAlphaKeys.add(tile.filename);
                        }
                      }}
                      class="max-w-full max-h-[38vh] object-contain select-none {tileTransparent ? CHECKERBOARD_CLASS : ''}"
                      draggable="false"
                    />
                  {:else}
                    <div class="w-full h-40 flex items-center justify-center text-xs text-neutral-500">
                      {locale.t("gallery.no_preview")}
                    </div>
                  {/if}
                </button>
                {#if layerInfo || isMingLayerImage(tile)}
                  <div class="absolute top-2 right-2 px-2 py-0.5 rounded-lg bg-indigo-950/90 border border-indigo-600/50 text-[11px] font-medium text-indigo-200 backdrop-blur-sm pointer-events-none">
                    {layerInfo
                      ? locale.t("gallery.layer_badge", { index: String(layerInfo.index), total: String(layerInfo.total) })
                      : locale.t("gallery.layer_item")}
                  </div>
                {/if}

                <!-- Per-tile timing. NovelAI returns the whole run from one
                     request, so every tile carries the run's duration: it is
                     honest about what was measured rather than inventing four
                     numbers out of one. -->
                {#if tile.generationTimeMs != null}
                  <div
                    class="absolute top-2 left-2 flex items-center gap-1.5 bg-black/60 text-white text-[11px] font-medium px-2 py-0.5 rounded-lg backdrop-blur-sm pointer-events-none"
                    title={locale.t("gallery.generation_time")}
                  >
                    <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 20 20" fill="currentColor"><path fill-rule="evenodd" d="M10 18a8 8 0 100-16 8 8 0 000 16zm1-12a1 1 0 10-2 0v4a1 1 0 00.293.707l2.828 2.829a1 1 0 101.415-1.415L11 9.586V6z" clip-rule="evenodd"/></svg>
                    {formatGenerationTime(tile.generationTimeMs, locale.current)}
                  </div>
                {/if}

                <div
                  class="absolute inset-x-0 bottom-0 p-2 flex flex-wrap items-center justify-center gap-1 bg-gradient-to-t from-black/85 to-transparent opacity-0 group-hover:opacity-100 focus-within:opacity-100 transition-opacity"
                >
                  <button
                    title={locale.t("gallery.lightbox.single_title")}
                    class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
                    onclick={() => expandBatchTile(tile)}
                  >
                    <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 3 21 3 21 9"/><polyline points="9 21 3 21 3 15"/><line x1="21" y1="3" x2="14" y2="10"/><line x1="3" y1="21" x2="10" y2="14"/></svg>
                  </button>
                  {#if naiImageEnhanceAvailable()}
                    <button
                      title={locale.t("novelai.enhance.tab_upscale")}
                      class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
                      onclick={() => naiImageEnhance.open(tile, batchTileSrc(tile), "upscale")}
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6"/><path d="M20 4l-7 7"/><path d="M10 20H4v-6"/><path d="M4 20l7-7"/></svg>
                    </button>
                    <button
                      title={locale.t("novelai.enhance.tab_variations")}
                      class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
                      onclick={() => naiImageEnhance.open(tile, batchTileSrc(tile), "variations")}
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="12" height="12" rx="2"/><path d="M15 5.5A2.5 2.5 0 0 0 12.5 3h-7A2.5 2.5 0 0 0 3 5.5v7A2.5 2.5 0 0 0 5.5 15"/></svg>
                    </button>
                    <button
                      title={locale.t("novelai.enhance.action")}
                      class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
                      onclick={() => naiImageEnhance.open(tile, batchTileSrc(tile))}
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 20l9-9"/><path d="M14.5 6.5l3 3"/><path d="M13 3.5l1 2.2 2.2 1-2.2 1-1 2.2-1-2.2-2.2-1 2.2-1z"/><path d="M19 13l.7 1.6 1.6.7-1.6.7-.7 1.6-.7-1.6-1.6-.7 1.6-.7z"/></svg>
                    </button>
                  {/if}
                  {#if naiPostProcessModalAvailable()}
                    <button
                      title={locale.t("novelai.enhance.tab_local_refine")}
                      class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-indigo-300 hover:text-indigo-200 transition-colors"
                      onclick={() => naiImageEnhance.open(tile, batchTileSrc(tile), "local_refine")}
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="17 11 12 6 7 11"/><polyline points="17 18 12 13 7 18"/></svg>
                    </button>
                    <button
                      title={locale.t("novelai.enhance.tab_face_detail")}
                      class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-indigo-300 hover:text-indigo-200 transition-colors"
                      onclick={() => naiImageEnhance.open(tile, batchTileSrc(tile), "face_detail")}
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><circle cx="9" cy="10" r="1"/><circle cx="15" cy="10" r="1"/><path d="M8.5 14.5a4 4 0 0 0 7 0"/></svg>
                    </button>
                  {/if}
                  <button
                    title={locale.t("gallery.img2img")}
                    class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
                    onclick={() => img2imgImage(tile)}
                  >
                    <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/></svg>
                  </button>
                  <button
                    title={locale.t("gallery.inpaint")}
                    class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
                    onclick={() => inpaintImage(tile)}
                  >
                    <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19l7-7 3 3-7 7-3-3z"/><path d="M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z"/><path d="M2 2l7.586 7.586"/><circle cx="11" cy="11" r="2"/></svg>
                  </button>
                  <button
                    title={locale.t("gallery.reuse_seed")}
                    class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
                    onclick={() => applyMetadataToGeneration(tile, "seed")}
                  >
                    <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2v20"/><path d="M5 7h7"/><path d="M5 12h7"/><path d="M5 17h7"/></svg>
                  </button>
                  <button
                    title={locale.t("gallery.save_as")}
                    class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
                    disabled={gallery.saving}
                    onclick={() => gallery.saveImageAs(tile)}
                  >
                    <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
                  </button>
                  <button
                    title={locale.t("gallery.copy_clipboard")}
                    class="flex items-center justify-center w-7 h-7 rounded-lg bg-neutral-900/80 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
                    onclick={() => gallery.copyToClipboard(tile)}
                  >
                    <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
                  </button>
                  <button
                    title={locale.t("gallery.delete")}
                    class="flex items-center justify-center w-7 h-7 rounded-lg bg-red-900/70 hover:bg-red-800 text-red-300 hover:text-red-100 transition-colors"
                    onclick={() => deleteBatchTile(tile)}
                  >
                    <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>
                  </button>
                </div>
              </div>
            {/each}
          </div>
        </div>
      {:else if gallery.lightboxUrl && gallery.lightboxIsVideo}
        <!-- The player owns its own chrome, keyboard handling (including the
             arrow-key stopPropagation that used to live inline here), and
             export affordances. Zoom and pan stay absent: they are for stills. -->
        <VideoPlayer
          src={gallery.lightboxUrl}
          fps={gallery.selectedImage?.fps ?? 24}
          density="full"
          filename={gallery.selectedImage?.gallery_filename}
          onContextMenu={openLightboxContextMenu}
          onExtend={() => {
            gallery.closeLightbox();
            openGenerationWorkspace("video");
          }}
        />
      {:else if gallery.lightboxUrl}
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <img
          bind:this={lbImgEl}
          src={gallery.lightboxUrl}
          alt={gallery.selectedImage?.filename ?? locale.t("gallery.no_preview")}
          onload={(e) => { lightboxHasAlpha = detectImageAlpha(e.currentTarget as HTMLImageElement); }}
          class="max-w-full max-h-[85vh] object-contain select-none {lightboxIsTransparent ? CHECKERBOARD_CLASS : ''} {lbPanning ? 'cursor-grabbing' : 'cursor-grab'}"
          draggable="false"
          style="transform-origin: center center; will-change: transform;"
          onwheel={zoomLightboxAtCursor}
          onmousedown={(e) => { if (e.button === 1) e.preventDefault(); startLightboxPan(e); }}
          onmousemove={updateLightboxPan}
          onmouseup={stopLightboxPan}
          onmouseleave={stopLightboxPan}
          onauxclick={(e) => e.preventDefault()}
          oncontextmenu={openLightboxContextMenu}
          ondblclick={resetLightboxZoom}
        />
      {:else if gallery.lightboxLoading}
        <div class="flex items-center justify-center">
          <Spinner size="w-8 h-8" class="text-indigo-400" />
        </div>
      {/if}

      <!-- NSFW cover. Sits over the image or player but under the controls
           (z-10), so paging, rating and closing still work while it is up. -->
      {#if lightboxHidden}
        <div class="absolute inset-0 z-5 flex items-center justify-center bg-black/60 backdrop-blur-3xl">
          <button
            class="px-4 py-2 rounded-lg border border-neutral-600 bg-neutral-900/90 text-sm text-neutral-100 hover:border-neutral-400"
            onclick={() => (lightboxRevealed = gallery.selectedImage)}
          >{locale.t("gallery.nsfw_reveal")}</button>
        </div>
      {/if}
    </div>
  </div>
{/if}

<!-- A/B comparison viewer (issue #517) -->
{#if gallery.compareOpen}
  <CompareViewer />
{/if}

<!-- Waiting for the second image of a comparison. Sits above the lightbox so the
     user can keep browsing there to find the counterpart. -->
{#if gallery.comparePin && !gallery.compareOpen}
  <div class="fixed bottom-4 left-1/2 -translate-x-1/2 z-70 flex items-center gap-3 rounded-xl border border-indigo-700/60 bg-neutral-900/95 px-3 py-2 shadow-2xl shadow-black/40 backdrop-blur-sm">
    {#if gallery.comparePin.url || gallery.comparePin.thumbnailUrl}
      <img
        src={gallery.comparePin.thumbnailUrl ?? gallery.comparePin.url}
        alt=""
        class="h-10 w-10 shrink-0 rounded-lg border border-neutral-700 object-cover bg-neutral-950"
      />
    {/if}
    <span class="text-xs text-neutral-200">{locale.t("gallery.compare.pick_second")}</span>
    <button
      class="px-2 py-1 text-xs rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 hover:text-neutral-100 transition-colors"
      onclick={() => gallery.cancelComparePin()}
    >
      {locale.t("common.cancel")}
    </button>
  </div>
{/if}

{#if generationDoneToast}
  {#key generationDoneToast.id}
    <div class="fixed bottom-5 right-4 z-10000 w-[min(22rem,calc(100vw-2rem))] md:right-5">
      <div
        class="generation-done-toast flex items-center gap-3 rounded-[var(--app-panel-radius)] border border-neutral-700 bg-neutral-900/95 p-2 shadow-2xl shadow-black/40 backdrop-blur-sm {generationDoneToast.leaving ? 'generation-done-toast-out' : 'generation-done-toast-in'}"
      >
        <button
          type="button"
          class="flex min-w-0 flex-1 items-center gap-3 rounded-lg p-1 text-left transition-colors hover:bg-neutral-800/70 focus:outline-none focus:ring-2 focus:ring-indigo-500"
          onclick={openGenerateFromDoneToast}
          aria-label={locale.t("generation.toast.image_ready")}
        >
          <img
            src={generationDoneToast.imageUrl}
            alt=""
            class="h-14 w-14 shrink-0 rounded-lg border border-neutral-700 object-cover bg-neutral-950"
          />
          <span class="min-w-0">
            <span class="block truncate text-sm font-semibold text-neutral-100">
              {locale.t("generation.toast.image_ready")}
            </span>
            <span class="block truncate text-xs text-neutral-400">{locale.t("nav.generate")}</span>
          </span>
        </button>
        <button
          type="button"
          class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-neutral-500 transition-colors hover:bg-neutral-800 hover:text-neutral-200 focus:outline-none focus:ring-2 focus:ring-indigo-500"
          onclick={dismissGenerationDoneToast}
          aria-label={locale.t("common.dismiss_notification")}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>
        </button>
      </div>
    </div>
  {/key}
{/if}

<!-- Toast notification -->
{#if gallery.toast}
  {@const type = gallery.toast.type}
  <div
    class="fixed bottom-6 left-1/2 z-10000 flex -translate-x-1/2 animate-fade-in items-center gap-2 rounded-[var(--app-panel-radius)] border px-4 py-2.5 text-sm shadow-2xl shadow-black/40 backdrop-blur-sm
    {type === 'success' ? 'border-green-700/80 bg-green-950/95 text-green-100' : 
     type === 'error' ? 'border-red-700/80 bg-red-950/95 text-red-100' :
     'border-neutral-700 bg-neutral-900/95 text-neutral-100'}"
  >
    {#if type === 'success'}
      <svg xmlns="http://www.w3.org/2000/svg" class="w-5 h-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>
    {:else if type === 'error'}
      <svg xmlns="http://www.w3.org/2000/svg" class="w-5 h-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="m15 9-6 6"/><path d="m9 9 6 6"/></svg>
    {:else}
      <svg xmlns="http://www.w3.org/2000/svg" class="w-5 h-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/></svg>
    {/if}
    {gallery.toast.message}
    {#if gallery.toast.actions?.length}
      {#each gallery.toast.actions as item (item.label)}
        <button
          type="button"
          class="ml-1 rounded border border-current/40 px-2 py-0.5 text-xs font-medium hover:bg-white/10"
          onclick={() => {
            if (item.dismiss !== false) gallery.clearToast();
            item.onAction();
          }}
        >{item.label}</button>
      {/each}
    {:else if gallery.toast.actionLabel && gallery.toast.onAction}
      {@const action = gallery.toast.onAction}
      <button
        type="button"
        class="ml-1 rounded border border-current/40 px-2 py-0.5 text-xs font-medium hover:bg-white/10"
        onclick={() => { gallery.clearToast(); action(); }}
      >{gallery.toast.actionLabel}</button>
    {/if}
  </div>
{/if}

<!-- Gallery context menu -->
<ContextMenu
  items={contextMenuItems}
  x={contextMenuX}
  y={contextMenuY}
  visible={showContextMenu}
  onclose={() => { showContextMenu = false; }}
/>

<!-- Interrogate modal (from gallery/lightbox) -->

<CharacterInsertModal onapplied={finishCharacterInsert} />

<!-- The Enhance chat, every flow. Mounted at root because it is app wide and
     outlives the prompt panel that opens it: switching to the gallery
     mid-conversation must not discard an answer not yet applied. -->
<EnhanceChatModal />
<DirectorToolsModal />
{#if promptAssistant.setupModalOpen}
  <PromptAssistantSetupModal
    onClose={() => promptAssistant.closeSetupModal()}
    onInstalled={() => promptAssistant.completeSetup()}
    onOpenSettings={() => {
      promptAssistant.closeSetupModal();
      requestedSettingsTab = { key: "prompt_assistant", seq: (requestedSettingsTab?.seq ?? 0) + 1 };
      currentPage = "settings";
    }}
  />
{/if}

<!-- NovelAI image Enhance. Root-mounted for the same reason Director Tools is:
     it acts on whatever image is open, not on the generation panel. -->
<NaiImageEnhanceModal />

<!-- Style Creator round. Root-mounted so the pair covers the whole window
     instead of the bottom panel that starts the round. -->
<StyleCreatorLightbox />

<!-- NovelAI character placement. Root-mounted because the prompt panel that
     opens it is a scroll container, which would bound the fixed overlay. -->
<NovelAiPositionModal />

<!-- Global human-readable error surface -->
<svelte:window onkeydown={handleGlobalShortcutKeydown} />

<GlobalErrorModal />
<WhatsNewModal />
<ShortcutCheatSheetModal onCustomize={openShortcutsSettings} />
<CommandPaletteModal
  {currentPage}
  {canUseModelhub}
  model3dEnabled={model3d.enabled}
  onNavigate={handlePaletteNavigate}
  onToggleTheme={() => {
    void toggleThemeFromPalette();
  }}
  onOpenShortcuts={() => shortcuts.openCheatSheet()}
/>

{#if showBugReport}
  <ReportErrorModal error={userInitiatedReport} generic onclose={() => (showBugReport = false)} />
{/if}

<!-- Dev-only error gallery (#error-gallery), never shipped in production -->
{#if showErrorGallery}
  <ErrorGallery />
{/if}

<!-- Artist tag conflict dialog -->
{#if artistInsertPending}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-[300] flex items-center justify-center bg-black/60"
    onclick={(e) => { if (e.target === e.currentTarget) artistInsert.dismiss(); }}
    onkeydown={(e) => { if (e.key === 'Escape') artistInsert.dismiss(); }}
  >
    <div class="w-96 max-w-full rounded-xl border border-neutral-700 bg-neutral-900 p-5 shadow-2xl">
      {#if !artistInsertPending.duplicate}
        <h2 class="mb-1 text-sm font-semibold text-neutral-100">{locale.t("artist_insert.artist_duplicate_title")}</h2>
        <p class="mb-3 text-xs text-neutral-400">
          {locale.t("artist_insert.artist_duplicate_body", {
            existing: artistInsertPending.existingTags.join(", "),
            tag: artistInsertPending.tag,
          })}
        </p>
        <div class="flex justify-end gap-2">
          <button
            type="button"
            class="rounded-md border border-neutral-700 bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 transition-colors hover:border-neutral-500"
            onclick={() => artistInsert.dismiss()}
          >
            {locale.t("common.cancel")}
          </button>
          <button
            type="button"
            class="rounded-md border border-neutral-700 bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 transition-colors hover:border-indigo-500"
            onclick={() => applyArtistPending('add')}
          >
            {locale.t("artist_insert.add_alongside")}
          </button>
          <button
            type="button"
            class="rounded-md bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white transition-colors hover:bg-indigo-500"
            onclick={() => applyArtistPending('replace')}
          >
            {locale.t("artist_insert.replace")}
          </button>
        </div>
      {/if}
    </div>
  </div>
{/if}

<!-- Compact interrogate modal (from the sidebar button / drag-hover) -->
{#if showInterrogateQuickModal}
  <InterrogateQuickModal
    onclose={() => (showInterrogateQuickModal = false)}
    onpaste={interrogatePasteQuick}
    onbrowse={browseInterrogateQuick}
    onfile={interrogateFileQuick}
  />
{/if}

<!-- Interrogate modal (from gallery/lightbox) -->
{#if showInterrogateModal}
  <InterrogateModal
    result={interrogateResult}
    loading={interrogateLoading}
    stage={interrogateStage}
    downloadProgress={interrogateDownloadProgress}
    imagePreviewUrl={interrogateImageUrl}
    sourceImage={interrogateSourceImage}
    error={interrogateError}
    onclose={() => {
      showInterrogateModal = false;
      interrogateResult = null;
      interrogateSourceImage = null;
      setInterrogatePreview(null);
      interrogateError = null;
    }}
  />
{/if}

<!-- Dir picker overlay — shown when manual save mode is on and 2+ save dirs configured -->
{#if dirPickerImage}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-[200] flex items-center justify-center bg-black/60"
    onclick={(e) => { if (e.target === e.currentTarget) dirPickerImage = null; }}
    onkeydown={(e) => { if (e.key === 'Escape') dirPickerImage = null; }}
  >
    <div class="bg-neutral-900 border border-neutral-700 rounded-xl shadow-2xl p-5 w-80 max-w-full">
      <h2 class="text-sm font-semibold text-neutral-100 mb-3">{locale.t('gallery.dir_picker_title')}</h2>
      <div class="space-y-2">
        {#each generation.autoSaveDirs.filter(Boolean) as dir}
          <button
            class="w-full text-left px-3 py-2.5 rounded-lg bg-neutral-800 hover:bg-indigo-700 border border-neutral-700 hover:border-indigo-500 text-sm text-neutral-200 hover:text-white transition-colors truncate"
            onclick={() => {
              const img = dirPickerImage;
              dirPickerImage = null;
              if (img) gallery.saveImageToDir(img, dir);
            }}
          >
            {dir}
          </button>
        {/each}
      </div>
      <button
        class="mt-3 w-full px-3 py-1.5 rounded-lg bg-neutral-800 hover:bg-neutral-700 text-xs text-neutral-400 hover:text-neutral-200 transition-colors"
        onclick={() => { dirPickerImage = null; }}
      >
        {locale.t('common.cancel')}
      </button>
    </div>
  </div>
{/if}

<!-- Artist style and prompt chunk editors. Mounted here rather than inside the
     Styles tab so they can be opened from anywhere (the prompt toolbar, the
     bottom panel) and so their full-screen overlay covers the window instead of
     the transformed mobile panel wrapper they used to live in. -->
{#if styleEditors.styleId}
  <StyleEditor styleId={styleEditors.styleId} onclose={() => styleEditors.closeStyle()} />
{/if}

{#if styleEditors.presetId}
  <PresetEditor presetId={styleEditors.presetId} onclose={() => styleEditors.closePreset()} />
{/if}

<!-- Same reason: the style list that opens this lives in the bottom panel. -->
<StyleThumbnailLightbox />

{#if modelCategories.modalOpen}
  <ModelCategoriesModal onclose={() => modelCategories.closeModal()} />
{/if}

<ExtensionImportModal
  request={extensionPicker}
  busy={extensionPickerBusy}
  onpick={(target) => { void pickExtensionTarget(target); }}
  onclose={closeExtensionPicker}
/>
