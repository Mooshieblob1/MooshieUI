<script lang="ts">
  import { progress } from "../../stores/progress.svelte.js";
  import { terminalLog } from "../../stores/terminalLog.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { savedCharacters } from "../../stores/savedCharacters.svelte.js";
  import { matchImageToSavedCharacter } from "../../utils/characterPreciseRef.js";
  import { canvas } from "../../stores/canvas.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { generationTabs } from "../../stores/generationTabs.svelte.js";
  import { directorTools, directorToolsAvailable } from "../../stores/directorTools.svelte.js";
  import { imageEditor } from "../../stores/imageEditor.svelte.js";
  import {
    naiImageEnhance,
    naiImageEnhanceAvailable,
    naiPostProcessModalAvailable,
  } from "../../stores/naiImageEnhance.svelte.js";
  import { generate, uploadImageBytes, downloadModel, saveVideoToGalleryManual } from "../../utils/api.js";
  import {
    loadOutputImageForGenerationInput,
    uploadImageUrlForGenerationInput,
    imageUrlToPngBytes,
    addOutputImageAsPreciseReference,
    sendImageToTab,
    useOutputImageAsControl,
    useImageUrlAsControl,
  } from "../../utils/galleryActions.js";
  import { formatTabTargetLabel, listOtherTabTargets } from "../../utils/sendToTab.js";
  import { fileToNovelAiBase64 } from "../../utils/novelaiImage.js";
  import { NOVELAI_MAX_DIRECTOR_REFERENCES } from "../../utils/novelaiModels.js";
  import { normalizeGenerationInputBytes, MAX_INPUT_PIXELS_INPAINT } from "../../utils/editImagePreparation.js";
  import { formatGenerationTime } from "../../utils/localeFormat.js";
  import {
    DEFAULT_REFINE_UPSCALER,
    DEFAULT_REFINE_UPSCALER_SCALE,
    recommendedUpscaleModels,
  } from "../../utils/upscalers.js";
  import { ensureUpscalerInstalled } from "../../utils/upscalerInstall.js";
  import ContextMenu, { type ContextMenuItem } from "../ui/ContextMenu.svelte";
  import VideoPlayer from "../video/VideoPlayer.svelte";
  import type { GenerationParams } from "../../types/index.js";
  import { untrack } from "svelte";
  import {
    CHECKERBOARD_CLASS,
    detectImageAlpha,
    isMingLayerFamily,
    isTransparentImage,
  } from "../../utils/transparentBackdrop.js";

  let currentTipIndex = $state(0);
  let suppressOpenUntil = 0;

  // The box takes the shape of what it shows, so a landscape or portrait
  // result fills the free space instead of sitting letterboxed in a square.
  // A loaded image or video reports its own size; before that (empty,
  // generating with no preview yet) the requested size stands in.
  let mediaAspect = $state<number | null>(null);
  const activeGenTabId = $derived(
    progress.activePrompt?.tabId ?? progress.pendingPrompts[0]?.tabId ?? null,
  );
  const isActiveTabGenerating = $derived(
    progress.isGenerating && (!activeGenTabId || activeGenTabId === generationTabs.activeId),
  );
  const hasMedia = $derived(
    isActiveTabGenerating
      ? !!progress.previewImage
      : !!progress.lastOutputVideo || (!progress.lastUnsavedVideoPath && !!progress.displayImage),
  );
  const boxAspect = $derived.by(() => {
    if (hasMedia && mediaAspect) return mediaAspect;
    const { width, height } = generation;
    return width > 0 && height > 0 ? width / height : 1;
  });
  // Fit the box to the frame (a size container in GenerationPage) at that
  // aspect. The floors keep the hover actions and the tips readable: when an
  // extreme shape would make the box narrower or shorter than that, the box
  // stops shrinking and the media letterboxes inside it instead.
  const boxStyle = $derived(
    `--preview-aspect: ${boxAspect};` +
      " width: clamp(min(100cqw, 22rem), 100cqh * var(--preview-aspect), 100cqw);" +
      " height: clamp(min(100cqh, 16rem), 100cqw / var(--preview-aspect), 100cqh);",
  );

  // load/loadedmetadata don't bubble, so this runs on the capture phase to
  // catch both the preview <img> and VideoPlayer's <video>.
  let previewHasAlpha = $state(false);
  function handleMediaLoad(e: Event) {
    const el = e.target;
    let w = 0;
    let h = 0;
    if (el instanceof HTMLImageElement) {
      w = el.naturalWidth;
      h = el.naturalHeight;
      previewHasAlpha = detectImageAlpha(el);
    } else if (el instanceof HTMLVideoElement) {
      w = el.videoWidth;
      h = el.videoHeight;
      previewHasAlpha = false;
    }
    if (w > 0 && h > 0) mediaAspect = w / h;
  }

  // Right-click context menu for the output preview. Restores right-click-to-save
  // that the global native-menu suppressor (#392) removed, in desktop and browser.
  let ctxMenuItems = $state<ContextMenuItem[]>([]);
  let ctxMenuX = $state(0);
  let ctxMenuY = $state(0);
  let ctxMenuVisible = $state(false);

  let savingUnsavedVideo = $state(false);
  let saveVideoError = $state<string | null>(null);

  async function handleSaveVideoToGallery() {
    const path = progress.lastUnsavedVideoPath;
    const meta = progress.lastUnsavedVideoMeta;
    if (!path || !meta) return;
    savingUnsavedVideo = true;
    saveVideoError = null;
    try {
      const filename = await saveVideoToGalleryManual({
        videoPath: path,
        promptId: meta.promptId,
        fps: meta.fps ?? 0,
        frameCount: meta.frameCount,
        width: meta.width,
        height: meta.height,
      });
      // Persist into gallery and promote to the preview player.
      await gallery.addPersistedImage(
        filename,
        { fps: meta.fps ?? undefined },
        true,
      );
      progress.lastOutputVideo = await gallery.loadFullImage(filename);
      progress.lastOutputVideoFps = meta.fps;
      progress.lastOutputVideoFilename = filename;
      progress.removePendingVideo(path);
    } catch (e: any) {
      saveVideoError = e instanceof Error ? e.message : String(e);
    } finally {
      savingUnsavedVideo = false;
    }
  }

  function handleDiscardVideo() {
    const path = progress.lastUnsavedVideoPath;
    if (path) progress.removePendingVideo(path);
    saveVideoError = null;
  }

  // Each tip shows for 6.5 s. The progress bar is a compositor-only CSS
  // animation (`tip-progress` in app.css) whose end advances the carousel, so
  // the empty preview does no per-frame layout and stops entirely while the
  // app is resting (`.app-resting` pauses every animation).
  const baseTips = [
    // Prompt tips
    { category: "preview.tips.prompts", text: "preview.tip.prompt_clear" },
    { category: "preview.tips.prompts", text: "preview.tip.prompt_reuse" },
    { category: "preview.tips.prompts", text: "preview.tip.prompt_refine" },

    // Parameter tips
    { category: "preview.tips.parameters", text: "preview.tip.cfg" },
    { category: "preview.tips.parameters", text: "preview.tip.sampler" },
    { category: "preview.tips.parameters", text: "preview.tip.seed" },
    { category: "preview.tips.parameters", text: "preview.tip.hover" },

    // Workflow tips
    { category: "preview.tips.workflow", text: "preview.tip.lower_res" },
    { category: "preview.tips.workflow", text: "preview.tip.saved" },
    { category: "preview.tips.workflow", text: "preview.tip.simple" },
    { category: "preview.tips.workflow", text: "preview.tip.drag" },
  ];

  let tips = $derived(
    generation.autoQualityTags
      ? baseTips
      : [...baseTips, { category: "preview.tips.quality", text: "preview.tip.quality_tags" }]
  );

  function nextTip() {
    currentTipIndex = (currentTipIndex + 1) % tips.length;
  }

  function prevTip() {
    currentTipIndex = (currentTipIndex - 1 + tips.length) % tips.length;
  }

  function handleWheel(e: WheelEvent) {
    e.preventDefault();
    if (e.deltaY > 0) {
      nextTip();
    } else {
      prevTip();
    }
  }

  /** Make sure the default refine upscale model is installed, downloading it
   *  on first use (~1.6 MB). Returns false if it can't be made available. */
  async function ensureDefaultRefineUpscaler(): Promise<boolean> {
    if (models.upscaleModels.includes(DEFAULT_REFINE_UPSCALER)) return true;
    const rec = recommendedUpscaleModels.find((r) => r.filename === DEFAULT_REFINE_UPSCALER);
    if (!rec) return false;
    try {
      await downloadModel(rec.url, "upscale_models", rec.filename);
      await models.refresh();
      return true;
    } catch (e) {
      console.warn("Default refine upscaler download failed; keeping current upscale settings:", e);
      return false;
    }
  }

  /** Resolve the current preview image to a ComfyUI input/ filename, uploading the
   *  client-held bytes (saved gallery image) or the preview URL (browser-mode blob:)
   *  as needed. Returns null (and toasts) when there is no usable image. Shared by
   *  Refine and the send-to-img2img / send-to-inpaint buttons. */
  async function resolvePreviewUploadName(prefix: string): Promise<string | null> {
    const savedImage = getActiveSavedImage();
    if (!savedImage && !progress.lastOutputImage) {
      gallery.showToast(locale.t("preview.not_available"), "info");
      return null;
    }
    if (savedImage) {
      const source = await loadOutputImageForGenerationInput(savedImage, `${prefix}_${Date.now()}.png`);
      const upload = await uploadImageBytes(source.bytes, source.filename, generation.isNovelAi);
      return upload.name;
    }
    const sourceUrl = previewSrc ?? progress.lastOutputImage;
    if (!sourceUrl) {
      gallery.showToast(locale.t("preview.not_available"), "info");
      return null;
    }
    return uploadImageUrlForGenerationInput(sourceUrl, `${prefix}_${Date.now()}.png`, generation.isNovelAi);
  }

  /** Load the current preview into img2img mode without starting a generation (#391). */
  async function sendToImg2img() {
    try {
      let rawBytes: number[];
      let fallbackFilename = `img2img_${Date.now()}.png`;
      const savedImage = getActiveSavedImage();
      if (savedImage) {
        const source = await loadOutputImageForGenerationInput(savedImage, fallbackFilename);
        rawBytes = source.bytes;
        fallbackFilename = source.filename;
      } else {
        const sourceUrl = previewSrc ?? progress.lastOutputImage;
        if (!sourceUrl) {
          gallery.showToast(locale.t("preview.not_available"), "info");
          return;
        }
        rawBytes = await imageUrlToPngBytes(sourceUrl);
      }

      const normalized = await normalizeGenerationInputBytes(rawBytes, fallbackFilename);
      const upload = await uploadImageBytes(normalized.bytes, normalized.filename, generation.isNovelAi);
      generation.inputImage = upload.name;
      generation.mode = "img2img";
      generation.refineOnly = false;
      generation.upscaleEnabled = false;
      canvas.clearStaging();
      canvas.clearInpaintSession();
      canvas.setReferenceImage(normalized.previewUrl);
      window.dispatchEvent(
        new CustomEvent("mooshie:reveal-image-input", {
          detail: { width: normalized.width, height: normalized.height },
        }),
      );
      gallery.showToast(locale.t("gallery.toast.loaded_img2img"), "success");
    } catch (e) {
      console.error("Send to img2img failed:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  /** Load the current preview into inpainting mode (with canvas) without generating (#391).
   *  Mirrors the gallery send-to-inpaint path: fetches raw bytes, normalizes them
   *  (4 MP cap, snapped to multiples of 8), uploads, and re-initialises the canvas
   *  at the source image's true dimensions so the Rust ImageScale node is not needed. */
  async function sendToInpaint() {
    try {
      // Fetch raw bytes from the active preview (saved gallery image or blob URL).
      let rawBytes: number[];
      let fallbackFilename = `inpaint_${Date.now()}.png`;
      const savedImage = getActiveSavedImage();
      if (savedImage) {
        const source = await loadOutputImageForGenerationInput(savedImage, fallbackFilename);
        rawBytes = source.bytes;
        fallbackFilename = source.filename;
      } else {
        const sourceUrl = previewSrc ?? progress.lastOutputImage;
        if (!sourceUrl) {
          gallery.showToast(locale.t("preview.not_available"), "info");
          return;
        }
        rawBytes = await imageUrlToPngBytes(sourceUrl);
      }

      // Normalise: resize only if above the 4 MP inpaint cap, snap dims to multiple of 8.
      const normalized = await normalizeGenerationInputBytes(rawBytes, fallbackFilename, MAX_INPUT_PIXELS_INPAINT);

      // Upload normalised bytes and wire everything up.
      const upload = await uploadImageBytes(normalized.bytes, normalized.filename, generation.isNovelAi);
      generation.inputImage = upload.name;
      generation.width = normalized.width;
      generation.height = normalized.height;
      generation.mode = "inpainting";
      canvas.clearMask();
      canvas.isCanvasMode = true;
      canvas.clearStaging();
      canvas.setInpaintDrawMode("mask");
      progress.setLastOutputForMode("inpainting", null);
      canvas.setInpaintOriginalSource({
        previewUrl: normalized.previewUrl,
        width: normalized.width,
        height: normalized.height,
        uploadedInputName: upload.name,
      });
      if (canvas.layers.length === 0 || canvas.canvasWidth !== normalized.width || canvas.canvasHeight !== normalized.height) {
        canvas.initCanvas(normalized.width, normalized.height);
      }
      gallery.showToast(locale.t("generation.toast.loaded_inpaint"), "success");
    } catch (e) {
      console.error("Send to inpaint failed:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  async function sendToOutpaint() {
    try {
      let rawBytes: number[];
      let fallbackFilename = `outpaint_${Date.now()}.png`;
      const savedImage = getActiveSavedImage();
      if (savedImage) {
        const source = await loadOutputImageForGenerationInput(savedImage, fallbackFilename);
        rawBytes = source.bytes;
        fallbackFilename = source.filename;
      } else {
        const sourceUrl = previewSrc ?? progress.lastOutputImage;
        if (!sourceUrl) {
          gallery.showToast(locale.t("preview.not_available"), "info");
          return;
        }
        rawBytes = await imageUrlToPngBytes(sourceUrl);
      }

      const normalized = await normalizeGenerationInputBytes(rawBytes, fallbackFilename, MAX_INPUT_PIXELS_INPAINT);
      const upload = await uploadImageBytes(normalized.bytes, normalized.filename, generation.isNovelAi);
      generation.inputImage = upload.name;
      generation.width = normalized.width;
      generation.height = normalized.height;
      generation.denoise = 1.0;
      generation.mode = "outpainting";
      canvas.isCanvasMode = false;
      canvas.setReferenceImage(normalized.previewUrl);
      progress.setLastOutputForMode("outpainting", null);
      gallery.showToast(locale.t("generation.toast.loaded_outpaint"), "success");
    } catch (e) {
      console.error("Send to outpaint failed:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  async function upscaleImage() {
    // The Refine button takes the most-recent output and runs it back through
    // the upscale chain (MooshieUI's "refiner") at low denoise — analogous to
    // SwarmUI's "Refine Image" button. In NovelAI mode it means NovelAI's own
    // Enhance instead; see the branch at the top of the try.
    //
    // ComfyUI needs a real input/ filename here. Browser-mode preview URLs can
    // be blob: URLs, so resolve the client-held bytes first and upload them.
    try {
      // In NovelAI mode, Refine means NovelAI's own Enhance: a paid img2img pass
      // at a larger canvas, with the upscale amount, magnitude, strength and
      // noise controls NovelAI offers. The local upscale chain is a different
      // operation with none of those choices, so hand the image to the Enhance
      // modal and let the user set them.
      if (naiPostProcessModalAvailable()) {
        const source = getActiveSavedImage();
        if (!source) {
          gallery.showToast(locale.t("preview.not_available"), "info");
          return;
        }
        naiImageEnhance.open(
          source,
          previewSrc ?? progress.lastOutputImage,
          naiImageEnhanceAvailable() ? "enhance" : "local_refine",
        );
        return;
      }

      // NovelAI model with no key configured: Enhance is unreachable, and the
      // local chain cannot load a NovelAI checkpoint unless using SeedVR2 or pure
      // pixel upscale (`denoise === 0`).
      const checkpointFreeRefine =
        !(
          generation.novelaiSettings.face_detail.enabled &&
          generation.novelaiSettings.face_detail.detailer_engine === "local"
        ) &&
        (generation.upscaleMethod === "seedvr2" ||
          generation.upscaleMethod === "kandinsky_sr" ||
          generation.upscaleDenoise <= 0.001);
      if (
        generation.isNovelAi &&
        !checkpointFreeRefine &&
        !generation.novelaiSettings.local_checkpoint?.trim()
      ) {
        gallery.showToast(locale.t("preview.refine_needs_local_model"), "error");
        return;
      }

      const uploadName = await resolvePreviewUploadName("refine");
      if (!uploadName) return;

      // A refine is a separate one-pass job. An armed pause or a paused
      // txt2img run belongs to the text-to-image flow (the backend rejects
      // resume stages outside it), so the params carry no pause or resume
      // stages and the seed resolves normally instead of from the paused run.
      // The preview carries no seed of its own to reuse.
      const params = generation.toParams({ outsidePausedRun: true }) as GenerationParams;
      params.mode = "img2img";
      params.input_image = uploadName;
      // Style transfer is txt2img-only (and rejects upscale), so it would fail
      // validation on this img2img upscale pass.
      params.style_transfer_enabled = false;
      // Force refine-only mode so we don't re-do the main img2img sampler —
      // the upscale chain alone is the refiner pass.
      params.refine_only = true;
      params.upscale_enabled = true;
      // Default the refiner to the OmniSR 2x model upscaler unless the user
      // has explicitly chosen a model upscaler or SeedVR2 in the Upscale settings.
      let appliedDefaultUpscaler = false;
      if (
        generation.upscaleMethod !== "seedvr2" &&
        generation.upscaleMethod !== "kandinsky_sr" &&
        (generation.upscaleMethod !== "model" || !generation.upscaleModel)
      ) {
        if (await ensureDefaultRefineUpscaler()) {
          params.upscale_method = "model";
          params.upscale_model = DEFAULT_REFINE_UPSCALER;
          params.upscale_scale = DEFAULT_REFINE_UPSCALER_SCALE;
          appliedDefaultUpscaler = true;
        }
      }
      // A model the user picked themselves can have gone missing since.
      if (
        !appliedDefaultUpscaler &&
        params.upscale_method === "model" &&
        params.upscale_model &&
        !(await ensureUpscalerInstalled(params.upscale_model))
      ) {
        return;
      }
      // ControlNet on a refine pass would re-condition the existing image
      // against the original control input, which is rarely what the user
      // wants. Disable it for this pass.
      params.controlnet = null;
      params.controlnets = [];

      const result = await generate(params);
      params.seed = result.seed;
      progress.enqueue(result.prompt_id, true, "img2img", params);

      // Reflect the upload in the UI so a follow-up Generate also works.
      generation.mode = "img2img";
      generation.inputImage = uploadName;
      generation.upscaleEnabled = true;
      generation.refineOnly = true;
      if (appliedDefaultUpscaler) {
        generation.upscaleMethod = "model";
        generation.upscaleModel = DEFAULT_REFINE_UPSCALER;
        generation.upscaleScale = DEFAULT_REFINE_UPSCALER_SCALE;
      }
    } catch (e) {
      console.error("Refine failed:", e);
      gallery.showToast(`${locale.t("preview.refine_failed")}: ${e}`, "error");
    }
  }

  // Only the mode is a dependency here. `setActiveMode` reads
  // `progress.modeLastOutput`, and tracking that too made this re-run every
  // time any mode's result landed -- an NAI Enhance arrives as `image_edit`,
  // so the re-run snapped the preview straight back to the txt2img image.
  $effect(() => {
    const mode = generation.mode;
    untrack(() => progress.setActiveMode(mode));
  });

  function detailFacesPreview() {
    const source = getActiveSavedImage();
    if (!source) {
      gallery.showToast(locale.t("preview.not_available"), "info");
      return;
    }
    naiImageEnhance.open(source, previewSrc ?? progress.lastOutputImage, "face_detail");
  }

  /** What the Refine button does here: NovelAI's Enhance, or the local upscale
   *  chain. Naming it after the operation keeps the paid pass from looking like
   *  the free one. */
  const refineLabel = $derived(
    naiImageEnhanceAvailable()
      ? locale.t("novelai.enhance.action")
      : naiPostProcessModalAvailable()
        ? locale.t("novelai.enhance.tab_local_refine")
        : locale.t("preview.upscale")
  );

  function getSavedImageForUrl(url: string | null) {
    if (!url || url.startsWith("data:image/")) return null;
    return gallery.sessionImages.find((image) => image.url === url) ?? null;
  }

  function getActiveSavedImage() {
    return getSavedImageForUrl(progress.lastOutputImage);
  }

  /** Prefer the real backend URL (supports right-click → Save with metadata)
   *  once persistence completes — fall back to the blob URL for previews.
   *  For JXL gallery files, always use the blob URL: WebView2 cannot natively
   *  decode JXL so the gallery:// URL would render nothing. */
  const previewSrc = $derived.by(() => {
    if (progress.isGenerating && progress.previewImage) return progress.previewImage;
    const saved = getActiveSavedImage();
    const isJxlGallery = saved?.gallery_filename?.endsWith(".jxl") ?? false;
    if (saved?.fullImageUrl && !isJxlGallery) return saved.fullImageUrl;
    return progress.displayImage;
  });

  $effect(() => {
    void previewSrc;
    previewHasAlpha = false;
  });

  const previewIsTransparent = $derived.by(() => {
    if (previewHasAlpha) return true;
    const saved = getActiveSavedImage();
    if (isTransparentImage(saved)) return true;
    // While streaming/before metadata attaches, honor the active transparency modes.
    return progress.isGenerating && (generation.transparentBackgroundActive || isMingLayerFamily(generation.modelFamily));
  });

  /** Total generation time for the currently shown output, ms (badge). */
  const activeGenerationTimeMs = $derived.by(() => {
    if (progress.isGenerating || !progress.lastOutputImage) return null;
    return getActiveSavedImage()?.generationTimeMs ?? null;
  });

  function openPreviewLightbox() {
    if (Date.now() < suppressOpenUntil) return;

    if (progress.isGenerating && progress.previewImage) {
      gallery.openLightboxUrl(progress.previewImage);
      return;
    }

    const savedImage = getActiveSavedImage();
    if (savedImage) {
      gallery.openLightbox(savedImage);
      return;
    }

    const url = progress.displayImage;
    if (!url) return;

    gallery.openLightboxUrl(url);
  }

  function handleSave() {
    const savedImage = getActiveSavedImage();
    if (savedImage) {
      void gallery.saveImageAs(savedImage);
      return;
    }
    // Fall back to saving the visible preview/output image directly
    const url = progress.displayImage;
    if (url) {
      void gallery.saveBlobAs(url, `preview_${Date.now()}.png`);
      return;
    }
    gallery.showToast(locale.t('preview.not_available'), "info");
  }

  function handleCopy() {
    const savedImage = getActiveSavedImage();
    if (savedImage) {
      void gallery.copyToClipboard(savedImage);
      return;
    }
    // Fall back to copying the visible preview/output image directly
    const url = progress.displayImage;
    if (url) {
      void gallery.copyBlobToClipboard(url);
      return;
    }
    gallery.showToast(locale.t('preview.not_available'), "info");
  }

  function hasFilePayload(e: DragEvent): boolean {
    const dt = e.dataTransfer;
    if (!dt) return false;
    if (dt.files && dt.files.length > 0) return true;
    if (dt.items && Array.from(dt.items).some((item) => item.kind === "file")) return true;
    return false;
  }

  function suppressPreviewOpenOnFileDrop(e: DragEvent) {
    if (!hasFilePayload(e)) return;
    suppressOpenUntil = Date.now() + 500;
  }

  /** Open the built-in editor on the shown output, saved or not. */
  function openEditor() {
    const saved = getActiveSavedImage();
    const url = progress.displayImage;
    if (saved) imageEditor.open(saved, url);
    else if (url) imageEditor.openUrl(url, `preview_${Date.now()}.png`);
  }

  function openPreviewContextMenu(e: MouseEvent) {
    if (!progress.displayImage) return;
    e.preventDefault();
    e.stopPropagation();

    const savedImage = getActiveSavedImage();
    const fallbackUrl = previewSrc ?? progress.lastOutputImage;
    const otherTabs = listOtherTabTargets(generationTabs.stripTabs, generationTabs.activeId, (tab) =>
      generationTabs.label(tab),
    );

    const items: ContextMenuItem[] = [
      { label: locale.t("gallery.save_as"), action: () => void handleSave() },
      { label: locale.t("gallery.copy"), action: () => void handleCopy() },
      { label: "", action: () => {}, separator: true },
      { label: locale.t("gallery.send_to_img2img"), action: () => void sendToImg2img() },
      { label: locale.t("gallery.send_to_inpaint"), action: () => void sendToInpaint() },
      { label: locale.t("gallery.send_to_outpaint"), action: () => void sendToOutpaint() },
      ...(!generation.isNovelAi && !generation.isComfyPartner && (savedImage || fallbackUrl)
        ? [
            {
              label: locale.t("gallery.use_as_control"),
              action: () =>
                void (savedImage
                  ? useOutputImageAsControl(savedImage)
                  : useImageUrlAsControl(fallbackUrl!)),
            },
          ]
        : []),
      ...(otherTabs.length > 0 && (savedImage || fallbackUrl)
        ? [
            {
              label: locale.t("generation.tabs.send_to_tab"),
              children: otherTabs.map((target) => ({
                label: formatTabTargetLabel(target, locale.t("generation.tabs.empty_prompt")),
                hint: locale.t(`generation.mode.${target.mode}`),
                action: () =>
                  void sendImageToTab(
                    savedImage
                      ? { kind: "output", image: savedImage }
                      : { kind: "url", url: fallbackUrl!, filename: `tab_${Date.now()}.png` },
                    target.id,
                  ),
              })),
            },
          ]
        : []),
      { label: locale.t("gallery.edit"), action: () => openEditor() },
    ];
    if (!progress.wasUpscaled) {
      items.push({ label: refineLabel, action: () => void upscaleImage() });
    }
    // NovelAI only, and only once the output has been persisted: the tool sends
    // the real bytes, and a preview that is still just a blob has none to load.
    const directorSource = getActiveSavedImage();
    if (directorSource && directorToolsAvailable()) {
      items.push({
        label: locale.t("novelai.director.action"),
        action: () => directorTools.open(directorSource, previewSrc),
      });
    }
    if (generation.isNovelAi && generation.supportsNovelAiPreciseReference) {
      items.push({
        label: locale.t("generation.novelai.reference.send_to"),
        action: () => void sendToPreciseReference(),
      });
    }

    ctxMenuItems = items;
    ctxMenuX = e.clientX;
    ctxMenuY = e.clientY;
    ctxMenuVisible = true;
  }

  async function sendToPreciseReference() {
    const saved = getActiveSavedImage();
    if (saved) {
      await addOutputImageAsPreciseReference(saved);
      return;
    }
    if (generation.novelaiSettings.director_references.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) {
      gallery.showToast(
        locale.t("generation.novelai.reference.toast_full", {
          max: String(NOVELAI_MAX_DIRECTOR_REFERENCES),
        }),
        "info",
      );
      return;
    }
    const sourceUrl = previewSrc ?? progress.lastOutputImage;
    if (!sourceUrl) {
      gallery.showToast(locale.t("preview.not_available"), "info");
      return;
    }
    try {
      const bytes = await imageUrlToPngBytes(sourceUrl);
      const base64 = await fileToNovelAiBase64(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
      if (!base64) {
        gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
        return;
      }
      if (generation.novelaiSettings.director_references.some((r) => r.image === base64)) {
        gallery.showToast(locale.t("generation.novelai.reference.toast_duplicate"), "info");
        return;
      }
      const match = await matchImageToSavedCharacter(
        base64,
        savedCharacters.characters,
        savedCharacters.currentArchitecture,
      );
      if (generation.novelaiSettings.director_references.some((r) => r.image === base64)) {
        gallery.showToast(locale.t("generation.novelai.reference.toast_duplicate"), "info");
        return;
      }
      generation.addNovelAiDirectorReference(
        base64,
        "character",
        match
          ? { sourceCharacterId: match.characterId, sourceRefId: match.refId, autoAttached: false }
          : undefined,
      );
      gallery.showToast(locale.t("generation.novelai.reference.toast_added"), "success");
    } catch (e) {
      console.error("Send preview to Precise Reference failed:", e);
      gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
    }
  }
</script>

<div
  style={boxStyle}
  onloadcapture={handleMediaLoad}
  onloadedmetadatacapture={handleMediaLoad}
  class="relative shrink-0 bg-white dark:bg-neutral-900 rounded-xl border border-neutral-200 dark:border-neutral-800 flex items-center justify-center overflow-hidden group">
  {#if !isActiveTabGenerating && progress.lastError}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="absolute top-2 inset-x-2 z-20 flex items-start gap-2 rounded-lg border border-red-700/70 bg-red-950/95 px-3 py-2 text-xs text-red-100 shadow-lg shadow-black/40 backdrop-blur-sm"
      role="alert"
      onclick={(e) => e.stopPropagation()}
      onmousedown={(e) => e.stopPropagation()}
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="w-4 h-4 shrink-0 mt-0.5 text-red-400"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <circle cx="12" cy="12" r="10" />
        <line x1="12" y1="8" x2="12" y2="12" />
        <line x1="12" y1="16" x2="12.01" y2="16" />
      </svg>
      <div class="min-w-0 flex-1 space-y-0.5">
        <p class="font-medium leading-snug text-red-100">
          {progress.lastError.message || locale.t("preview.generation_failed")}
        </p>
        {#if progress.lastError.detail}
          <p
            class="truncate font-mono text-[11px] text-red-300/90"
            title={progress.lastError.detail}
          >
            {progress.lastError.detail.split("\n")[0]}
          </p>
        {/if}
      </div>
      {#if terminalLog.canView}
        <button
          type="button"
          class="shrink-0 rounded border border-red-500/50 bg-red-900/60 px-2 py-1 text-[11px] font-medium text-red-100 hover:bg-red-800/80 transition-colors cursor-pointer"
          onclick={() => terminalLog.openLog("comfyui")}
        >
          {locale.t("terminal.view_logs")}
        </button>
      {/if}
      <button
        type="button"
        class="shrink-0 rounded p-1 text-red-300/80 hover:bg-red-900/60 hover:text-white transition-colors cursor-pointer"
        onclick={() => progress.clearError()}
        title={locale.t("preview.dismiss_error")}
        aria-label={locale.t("preview.dismiss_error")}
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
      </button>
    </div>
  {/if}
  {#if isActiveTabGenerating}
    {#if progress.previewImage}
      <button
        class="w-full h-full flex items-center justify-center cursor-pointer"
        onclick={openPreviewLightbox}
        oncontextmenu={openPreviewContextMenu}
        ondragenter={suppressPreviewOpenOnFileDrop}
        ondragover={suppressPreviewOpenOnFileDrop}
        ondrop={suppressPreviewOpenOnFileDrop}
      >
        <img
          src={progress.previewImage}
          alt={locale.t("preview.alt")}
          class="max-w-full max-h-full object-contain {previewIsTransparent ? CHECKERBOARD_CLASS : ''}"
        />
      </button>
    {:else}
      <div class="flex flex-col items-center gap-2 text-neutral-400 dark:text-neutral-500">
        <div class="h-5 w-5 rounded-full border-2 border-indigo-500 border-t-transparent animate-spin"></div>
        <span class="text-sm">{progress.phaseLabel || locale.t('progress.generating')}</span>
      </div>
    {/if}
  {:else if progress.lastOutputVideo}
    <!-- A finished video wins over the last sampled still frame. No context
         menu: openPreviewContextMenu is image-scoped, and the player's own
         Export button covers save and copy for video. -->
    <VideoPlayer
      src={progress.lastOutputVideo}
      fps={progress.lastOutputVideoFps ?? 24}
      density="compact"
      filename={progress.lastOutputVideoFilename ?? undefined}
    />
  {:else if progress.lastUnsavedVideoPath}
    <!-- Manual save mode: video was generated but not saved to the gallery. -->
    <div class="flex flex-col items-center justify-center gap-3 px-4 text-center">
      <svg xmlns="http://www.w3.org/2000/svg" class="w-10 h-10 text-neutral-500" viewBox="0 0 24 24" fill="currentColor">
        <path d="M15 8v8H5V8h10m1-2H4a1 1 0 00-1 1v10a1 1 0 001 1h12a1 1 0 001-1v-3.5l4 4v-11l-4 4V7a1 1 0 00-1-1z"/>
      </svg>
      <p class="text-sm text-neutral-300">{locale.t('preview.video_unsaved_label')}</p>
      {#if progress.pendingVideos.length > 1}
        <p class="text-xs text-neutral-500">{locale.t('preview.video_pending_more', { count: String(progress.pendingVideos.length - 1) })}</p>
      {/if}
      {#if saveVideoError}
        <p class="text-xs text-red-400">{saveVideoError}</p>
      {/if}
      <div class="flex gap-2">
        <button
          class="px-4 py-1.5 rounded bg-indigo-600 hover:bg-indigo-500 text-white text-sm font-medium transition-colors disabled:opacity-50"
          onclick={handleSaveVideoToGallery}
          disabled={savingUnsavedVideo}
        >
          {savingUnsavedVideo ? locale.t('common.saving') : locale.t('preview.save_video_to_gallery')}
        </button>
        <button
          class="px-3 py-1.5 rounded border border-neutral-700 text-neutral-400 hover:text-neutral-200 hover:border-neutral-500 text-sm font-medium transition-colors disabled:opacity-50"
          onclick={handleDiscardVideo}
          disabled={savingUnsavedVideo}
        >
          {locale.t('preview.discard_video')}
        </button>
      </div>
    </div>
  {:else if progress.displayImage}
    <button
      class="w-full h-full flex items-center justify-center cursor-pointer"
      onclick={openPreviewLightbox}
      oncontextmenu={openPreviewContextMenu}
      ondragenter={suppressPreviewOpenOnFileDrop}
      ondragover={suppressPreviewOpenOnFileDrop}
      ondrop={suppressPreviewOpenOnFileDrop}
    >
      <img
        src={previewSrc}
        alt={locale.t("preview.alt")}
        class="max-w-full max-h-full object-contain {previewIsTransparent ? CHECKERBOARD_CLASS : ''}"
      />
    </button>
    {#if activeGenerationTimeMs != null}
      <div
        class="absolute top-3 left-3 flex items-center gap-1.5 bg-black/60 text-white text-xs font-medium px-2.5 py-1 rounded-lg shadow-lg backdrop-blur-sm pointer-events-none"
        title={locale.t("generation.gen_time_label")}
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 20 20" fill="currentColor">
          <path fill-rule="evenodd" d="M10 18a8 8 0 100-16 8 8 0 000 16zm1-12a1 1 0 10-2 0v4a1 1 0 00.293.707l2.828 2.829a1 1 0 101.415-1.415L11 9.586V6z" clip-rule="evenodd"/>
        </svg>
        {formatGenerationTime(activeGenerationTimeMs, locale.current)}
      </div>
    {/if}
    {#if !progress.isGenerating && progress.lastOutputImage}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="absolute top-3 right-3 flex gap-2 opacity-0 group-hover:opacity-100 transition-opacity"
        onmousedown={(e) => e.stopPropagation()}
        onclick={(e) => e.stopPropagation()}
      >
        {#if !progress.wasUpscaled}
          <button
            onclick={upscaleImage}
            class="flex items-center gap-1.5 bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-medium px-3 py-1.5 rounded-lg shadow-lg transition-colors"
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 20 20" fill="currentColor">
              <path fill-rule="evenodd" d="M3 4a1 1 0 011-1h4a1 1 0 010 2H6.414l2.293 2.293a1 1 0 01-1.414 1.414L5 6.414V8a1 1 0 01-2 0V4zm9 1a1 1 0 110-2h4a1 1 0 011 1v4a1 1 0 11-2 0V6.414l-2.293 2.293a1 1 0 11-1.414-1.414L13.586 5H12zm-9 7a1 1 0 112 0v1.586l2.293-2.293a1 1 0 011.414 1.414L6.414 15H8a1 1 0 110 2H4a1 1 0 01-1-1v-4zm13 3a1 1 0 01-1 1h-4a1 1 0 110-2h1.586l-2.293-2.293a1 1 0 011.414-1.414L15 13.586V12a1 1 0 112 0v4z" clip-rule="evenodd"/>
            </svg>
            {refineLabel}
          </button>
        {/if}
        {#if naiPostProcessModalAvailable()}
          <button
            onclick={detailFacesPreview}
            class="flex items-center gap-1.5 bg-neutral-700 hover:bg-neutral-600 text-white text-xs font-medium px-2.5 py-1.5 rounded-lg shadow-lg transition-colors"
            title={locale.t('novelai.enhance.tab_face_detail')}
          >
            {locale.t('novelai.enhance.tab_face_detail')}
          </button>
        {/if}
        <button
          onclick={sendToImg2img}
          class="flex items-center justify-center w-8 h-8 bg-neutral-700 hover:bg-neutral-600 text-white rounded-lg shadow-lg transition-colors"
          title={locale.t('gallery.send_to_img2img')}
          aria-label={locale.t('gallery.send_to_img2img')}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/></svg>
        </button>
        <button
          onclick={sendToInpaint}
          class="flex items-center justify-center w-8 h-8 bg-neutral-700 hover:bg-neutral-600 text-white rounded-lg shadow-lg transition-colors"
          title={locale.t('gallery.send_to_inpaint')}
          aria-label={locale.t('gallery.send_to_inpaint')}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19l7-7 3 3-7 7-3-3z"/><path d="M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z"/><path d="M2 2l7.586 7.586"/><circle cx="11" cy="11" r="2"/></svg>
        </button>
        <button
          onclick={openEditor}
          class="flex items-center gap-1.5 bg-neutral-700 hover:bg-neutral-600 text-white text-xs font-medium px-3 py-1.5 rounded-lg shadow-lg transition-colors"
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M18 22V8a2 2 0 0 0-2-2H2"/></svg>
          {locale.t('gallery.edit')}
        </button>
        <button
          onclick={handleSave}
          class="flex items-center justify-center w-8 h-8 bg-neutral-700 hover:bg-neutral-600 text-white rounded-lg shadow-lg transition-colors disabled:opacity-50 disabled:cursor-not-allowed"
          disabled={gallery.saving}
          title={locale.t('preview.save_as')}
          aria-label={locale.t('preview.save_as')}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
        </button>
        <button
          onclick={handleCopy}
          class="flex items-center justify-center w-8 h-8 bg-neutral-700 hover:bg-neutral-600 text-white rounded-lg shadow-lg transition-colors"
          title={locale.t('preview.copy_clipboard')}
          aria-label={locale.t('preview.copy_clipboard')}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
        </button>
      </div>
    {/if}
  {:else if progress.isGenerating}
    <div class="flex flex-col items-center gap-2 text-neutral-400 dark:text-neutral-500">
      <div class="h-5 w-5 rounded-full border-2 border-indigo-500 border-t-transparent animate-spin"></div>
      <span class="text-sm">{progress.phaseLabel || locale.t('progress.generating')}</span>
    </div>
  {:else}
    <!-- Tips Carousel -->
    <div class="flex flex-col items-center justify-center w-full h-full p-8 gap-6" onwheel={handleWheel}>
      <div class="flex flex-col items-center gap-3 max-w-md w-full">
        <span class="text-xs font-semibold text-indigo-600 dark:text-indigo-500 uppercase tracking-wide">
          {locale.t(tips[currentTipIndex].category)}
        </span>
        <p class="text-neutral-700 dark:text-neutral-300 text-sm text-center leading-relaxed">
          {locale.t(tips[currentTipIndex].text)}
        </p>
        
        <!-- Progress Bar -->
        <div class="w-full h-0.5 bg-neutral-200 dark:bg-neutral-700 rounded-full overflow-hidden mt-2">
          {#key currentTipIndex}
            <div
              class="h-full origin-left bg-indigo-600 dark:bg-indigo-500 animate-[tip-progress_6.5s_linear_forwards]"
              onanimationend={nextTip}
            ></div>
          {/key}
        </div>
      </div>
      
      <!-- Navigation Controls -->
      <div class="flex items-center gap-3">
        <button
          onclick={prevTip}
          class="p-2 rounded-lg bg-neutral-100 dark:bg-neutral-800 hover:bg-neutral-200 dark:hover:bg-neutral-700 text-neutral-600 dark:text-neutral-400 hover:text-neutral-700 dark:hover:text-neutral-200 transition-colors"
          title={locale.t('preview.previous_tip')}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 20 20" fill="currentColor">
            <path fill-rule="evenodd" d="M12.707 5.293a1 1 0 010 1.414L9.414 10l3.293 3.293a1 1 0 01-1.414 1.414l-4-4a1 1 0 010-1.414l4-4a1 1 0 011.414 0z" clip-rule="evenodd"/>
          </svg>
        </button>
        
        <div class="flex gap-1.5">
          {#each tips as _, index}
            <div
              class="w-1.5 h-1.5 rounded-full transition-colors {index === currentTipIndex ? 'bg-indigo-600 dark:bg-indigo-500' : 'bg-neutral-300 dark:bg-neutral-700'}"
            />
          {/each}
        </div>
        
        <button
          onclick={nextTip}
          class="p-2 rounded-lg bg-neutral-100 dark:bg-neutral-800 hover:bg-neutral-200 dark:hover:bg-neutral-700 text-neutral-600 dark:text-neutral-400 hover:text-neutral-700 dark:hover:text-neutral-200 transition-colors"
          title={locale.t('preview.next_tip')}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 20 20" fill="currentColor">
            <path fill-rule="evenodd" d="M7.293 14.707a1 1 0 010-1.414L10.586 10 7.293 6.707a1 1 0 011.414-1.414l4 4a1 1 0 010 1.414l-4 4a1 1 0 01-1.414 0z" clip-rule="evenodd"/>
          </svg>
        </button>
      </div>
      
      <span class="text-xs text-neutral-500 dark:text-neutral-600">
        {currentTipIndex + 1} / {tips.length}
      </span>
    </div>
  {/if}
</div>

<ContextMenu
  items={ctxMenuItems}
  x={ctxMenuX}
  y={ctxMenuY}
  visible={ctxMenuVisible}
  onclose={() => (ctxMenuVisible = false)}
/>
