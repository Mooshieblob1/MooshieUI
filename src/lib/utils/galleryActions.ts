/**
 * Shared gallery image actions used by both desktop App.svelte handlers and
 * the mobile action-sheet UI. These helpers wrap the gallery / generation
 * stores so callers don't need to duplicate the bytes-load + upload dance.
 */
import { tick } from "svelte";
import type { OutputImage } from "../types/index.js";
import { locale } from "../stores/locale.svelte.js";
import { gallery } from "../stores/gallery.svelte.js";
import { generation } from "../stores/generation.svelte.js";
import { generationTabs } from "../stores/generationTabs.svelte.js";
import { models } from "../stores/models.svelte.js";
import { canvas } from "../stores/canvas.svelte.js";
import { progress } from "../stores/progress.svelte.js";
import { authHeaders, isTauri } from "./ipc.js";
import {
  MAX_INPUT_PIXELS_INPAINT,
  normalizeGenerationInputBytes,
} from "./editImagePreparation.js";
import { formatTabTargetLabel, targetModeForTab } from "./sendToTab.js";
import { fileToNovelAiBase64 } from "./novelaiImage.js";
import {
  NAI_REF_STYLE,
  NOVELAI_MAX_DIRECTOR_REFERENCES,
  novelAiReferenceBaseType,
} from "./novelaiModels.js";
import {
  extractVideoFrame,
  loadGalleryImage,
  loadGalleryImagePng,
  getOutputImage,
  readImageMetadata,
  readTempImage,
  sceneLoadTake,
  uploadAudioBytes,
  uploadImageBytes,
} from "./api.js";
import { WAN_S2V_AUDIO_ENCODER, wanDiffusionChoices } from "./wanVideoModels.js";

function blobToBytes(blob: Blob): Promise<number[]> {
  return blob.arrayBuffer().then((buffer) => Array.from(new Uint8Array(buffer)));
}

function pngFilename(filename: string | undefined, fallback: string): string {
  const name = (filename && filename.trim()) || fallback;
  const pngName = name.replace(/\.(jpe?g|webp|jxl)$/i, ".png");
  return /\.[A-Za-z0-9]+$/.test(pngName) ? pngName : `${pngName}.png`;
}

function blobUrlToPngBytes(blobUrl: string): Promise<number[]> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      const canvas = document.createElement("canvas");
      canvas.width = img.naturalWidth;
      canvas.height = img.naturalHeight;
      const ctx = canvas.getContext("2d");
      if (!ctx) {
        reject(new Error("Canvas 2D context unavailable"));
        return;
      }
      ctx.drawImage(img, 0, 0);
      canvas.toBlob((blob) => {
        if (!blob) {
          reject(new Error("Canvas toBlob failed"));
          return;
        }
        blobToBytes(blob).then(resolve, reject);
      }, "image/png");
    };
    img.onerror = () => reject(new Error("Failed to load image URL"));
    img.src = blobUrl;
  });
}

async function blobToPngBytes(blob: Blob): Promise<number[]> {
  if (blob.type === "image/png") return blobToBytes(blob);
  const url = URL.createObjectURL(blob);
  try {
    return await blobUrlToPngBytes(url);
  } finally {
    URL.revokeObjectURL(url);
  }
}

/**
 * Base64-encode raw image bytes for an API that takes them as a string.
 *
 * Chunked rather than one `String.fromCharCode(...bytes)` call: a full-size PNG
 * runs to several million bytes, and spreading that many arguments overflows the
 * call stack.
 */
export function imageBytesToBase64(bytes: number[]): string {
  const CHUNK = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.length; i += CHUNK) {
    binary += String.fromCharCode(...bytes.slice(i, i + CHUNK));
  }
  return btoa(binary);
}

export async function imageUrlToPngBytes(url: string): Promise<number[]> {
  if (url.startsWith("blob:")) return blobUrlToPngBytes(url);

  const response = await fetch(url, { headers: authHeaders() });
  if (!response.ok) throw new Error(`Failed to fetch image: ${response.status}`);
  return blobToPngBytes(await response.blob());
}

async function tempImageToPngBytes(tempFilename: string, outputFilename: string): Promise<number[]> {
  const lowerTempFilename = tempFilename.toLowerCase();
  const sourceIsJxl = lowerTempFilename.endsWith(".jxl");
  const outputIsJxl = outputFilename.toLowerCase().endsWith(".jxl");
  if (isTauri) {
    if (sourceIsJxl) throw new Error(locale.t("gallery.error.jxl_copy_unavailable"));
    const bytes = await readTempImage(tempFilename);
    const type = lowerTempFilename.endsWith(".webp")
      ? "image/webp"
      : lowerTempFilename.endsWith(".jpg") || lowerTempFilename.endsWith(".jpeg")
        ? "image/jpeg"
        : "image/png";
    return blobToPngBytes(new Blob([new Uint8Array(bytes)], { type }));
  }

  const suffix = sourceIsJxl || outputIsJxl ? "?format=webp" : "";
  const response = await fetch(`/internal-api/_temp_image/${encodeURIComponent(tempFilename)}${suffix}`, {
    headers: authHeaders(),
  });
  if (!response.ok) throw new Error(`Temp image fetch failed: ${response.status}`);
  return blobToPngBytes(await response.blob());
}

export async function loadOutputImageForGenerationInput(
  image: OutputImage,
  fallbackFilename = "input.png",
): Promise<{ bytes: number[]; filename: string }> {
  const uploadFilename = pngFilename(image.filename, fallbackFilename);

  if (image.gallery_filename) {
    // JXL and WebP are transcoded to PNG server-side; PNG is the one format every
    // stage of the ComfyUI input pipeline is guaranteed to accept.
    const lower = image.gallery_filename.toLowerCase();
    const needsTranscode = lower.endsWith(".jxl") || lower.endsWith(".webp");
    const bytes = needsTranscode
      ? await loadGalleryImagePng(image.gallery_filename)
      : await loadGalleryImage(image.gallery_filename);
    return {
      bytes,
      filename: needsTranscode ? uploadFilename : image.filename || fallbackFilename,
    };
  }

  if (image.sessionBlob && image.sessionBlob.type !== "image/jxl") {
    return { bytes: await blobToPngBytes(image.sessionBlob), filename: uploadFilename };
  }

  if (image.displayTempFilename) {
    try {
      return {
        bytes: await tempImageToPngBytes(image.displayTempFilename, image.filename),
        filename: uploadFilename,
      };
    } catch (tempError) {
      if (!image.url) throw tempError;
      console.warn("Display temp image fetch failed; falling back to preview URL:", tempError);
    }
  }

  if (image.tempFilename && !image.tempFilename.toLowerCase().endsWith(".jxl")) {
    try {
      return {
        bytes: await tempImageToPngBytes(image.tempFilename, image.filename),
        filename: uploadFilename,
      };
    } catch (tempError) {
      if (!image.url) throw tempError;
      console.warn("Temp image fetch failed; falling back to preview URL:", tempError);
    }
  }

  const fallbackUrl = image.url || (gallery.selectedImage === image && gallery.lightboxUrl ? gallery.lightboxUrl : undefined);
  if (fallbackUrl) {
    try {
      return { bytes: await imageUrlToPngBytes(fallbackUrl), filename: uploadFilename };
    } catch (urlError) {
      if (!image.tempFilename) throw urlError;
      console.warn("Preview URL load failed; falling back to temp image:", urlError);
    }
  }

  if (image.tempFilename) {
    return {
      bytes: await tempImageToPngBytes(image.tempFilename, image.filename),
      filename: uploadFilename,
    };
  }

  const bytes = await getOutputImage(image.filename, image.subfolder);
  return { bytes, filename: image.filename || fallbackFilename };
}

export async function uploadOutputImageForGenerationInput(
  image: OutputImage,
  fallbackFilename = "input.png",
  allowLocalFallback = false,
): Promise<string> {
  const { bytes, filename } = await loadOutputImageForGenerationInput(image, fallbackFilename);
  const response = await uploadImageBytes(bytes, filename, allowLocalFallback);
  return response.name;
}

export async function uploadImageUrlForGenerationInput(
  url: string,
  fallbackFilename = "input.png",
  allowLocalFallback = false,
): Promise<string> {
  const bytes = await imageUrlToPngBytes(url);
  const response = await uploadImageBytes(bytes, pngFilename(fallbackFilename, "input.png"), allowLocalFallback);
  return response.name;
}

/**
 * Upload a gallery/session image as a ComfyUI input, reporting its own "W:H"
 * and an object URL for the slot thumbnail.
 *
 * The aspect string mirrors what a dragged file produces in the video panel, so
 * callers can set `videoAspectRatio = "auto"` and have the canvas match the
 * image the user picked. A decode failure is not fatal: the upload still
 * happens and the aspect comes back null.
 *
 * `previewUrl` belongs to the caller. The video panel hands it to `setPreview`,
 * which owns revoking it; callers that show no preview must revoke it directly.
 */
export async function uploadForVideo(
  image: OutputImage,
  fallback: string,
  allowLocalFallback = generation.videoUseComfyCloud,
): Promise<{ name: string; aspect: string | null; previewUrl: string }> {
  const { bytes, filename } = await loadOutputImageForGenerationInput(image, fallback);
  const blob = new Blob([new Uint8Array(bytes)], { type: mimeForFilename(filename) });
  let aspect: string | null = null;
  try {
    const bitmap = await createImageBitmap(blob);
    aspect = `${bitmap.width}:${bitmap.height}`;
    bitmap.close();
  } catch (e) {
    console.warn("Could not read frame dimensions; leaving the aspect ratio alone:", e);
  }
  const response = await uploadImageBytes(
    bytes,
    filename,
    allowLocalFallback,
    allowLocalFallback ? null : undefined,
  );
  return { name: response.name, aspect, previewUrl: URL.createObjectURL(blob) };
}

/** Best-effort image type for a preview blob, so the thumbnail renders. */
function mimeForFilename(filename: string): string {
  const ext = filename.toLowerCase().split(".").pop() ?? "";
  if (ext === "jpg" || ext === "jpeg") return "image/jpeg";
  if (ext === "webp") return "image/webp";
  return "image/png";
}

/** Load `image` as the first frame and switch to video mode. */
export async function sendImageToVideoFrame(image: OutputImage): Promise<void> {
  const { name, aspect, previewUrl } = await uploadForVideo(image, "video_first_frame.png");
  // The panel re-reads the slot from the store, so this caller shows no preview.
  URL.revokeObjectURL(previewUrl);
  generation.videoVariant = "fl2va";
  generation.videoFirstFrame = name;
  generation.videoFirstFrameAspect = aspect;
  if (aspect) generation.videoAspectRatio = "auto";
  generation.mode = "video";
  generation.saveSettings();
}

/** Reference slots still free in `videoRefImages`. */
export function videoReferenceSlotsFree(): number {
  return generation.videoRefImages.filter((slot) => !slot).length;
}

/** Append `image` to the reference list. Returns the 1-based slot it landed in. */
export async function addImageToVideoReference(image: OutputImage): Promise<number> {
  const index = generation.videoRefImages.findIndex((slot) => !slot);
  if (index === -1) throw new Error("video-refs-full");
  const { name, previewUrl } = await uploadForVideo(image, "video_reference.png");
  URL.revokeObjectURL(previewUrl);
  generation.videoVariant = "ref2va";
  generation.videoRefImages = generation.videoRefImages.map((current, i) =>
    i === index ? name : current,
  );
  generation.mode = "video";
  generation.saveSettings();
  return index + 1;
}

/**
 * Append `image` (gallery or session output, including `.jxl`/`.webp`) to
 * NovelAI's Precise Reference list without touching the prompt or model.
 */
export async function addOutputImageAsPreciseReference(
  image: OutputImage,
  description = "character",
): Promise<boolean> {
  if (!generation.isNovelAi || !generation.supportsNovelAiPreciseReference) return false;
  const refs = generation.novelaiSettings.director_references;
  if (refs.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) {
    gallery.showToast(
      locale.t("generation.novelai.reference.toast_full", {
        max: String(NOVELAI_MAX_DIRECTOR_REFERENCES),
      }),
      "info",
    );
    return false;
  }
  try {
    const { bytes } = await loadOutputImageForGenerationInput(image, "reference.png");
    const base64 = await fileToNovelAiBase64(
      new Blob([new Uint8Array(bytes)], { type: "image/png" }),
    );
    if (!base64) {
      gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
      return false;
    }
    if (generation.novelaiSettings.director_references.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) {
      gallery.showToast(
        locale.t("generation.novelai.reference.toast_full", {
          max: String(NOVELAI_MAX_DIRECTOR_REFERENCES),
        }),
        "info",
      );
      return false;
    }
    if (generation.novelaiSettings.director_references.some((r) => r.image === base64)) {
      gallery.showToast(locale.t("generation.novelai.reference.toast_duplicate"), "info");
      return false;
    }
    let sourceCharacterId: string | undefined;
    let sourceRefId: string | undefined;
    if (novelAiReferenceBaseType(description) !== NAI_REF_STYLE) {
      const [
        { savedCharacters },
        { matchImageToSavedCharacter },
        { detectSingleCharacterFromMetadata },
      ] = await Promise.all([
        import("../stores/savedCharacters.svelte.js"),
        import("./characterPreciseRef.js"),
        import("./characterPreciseRefLogic.js"),
      ]);
      const visual = await matchImageToSavedCharacter(
        base64,
        savedCharacters.characters,
        savedCharacters.currentArchitecture,
      );
      if (visual) {
        sourceCharacterId = visual.characterId;
        sourceRefId = visual.refId;
      } else {
        const meta =
          image.metadata ??
          (image.gallery_filename
            ? await readImageMetadata(image.gallery_filename).catch(() => null)
            : null);
        const card = detectSingleCharacterFromMetadata(meta, savedCharacters.currentCharacters);
        if (card) sourceCharacterId = card.id;
      }
      if (generation.novelaiSettings.director_references.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) {
        gallery.showToast(
          locale.t("generation.novelai.reference.toast_full", {
            max: String(NOVELAI_MAX_DIRECTOR_REFERENCES),
          }),
          "info",
        );
        return false;
      }
      if (generation.novelaiSettings.director_references.some((r) => r.image === base64)) {
        gallery.showToast(locale.t("generation.novelai.reference.toast_duplicate"), "info");
        return false;
      }
    }
    generation.addNovelAiDirectorReference(
      base64,
      description,
      sourceCharacterId ? { sourceCharacterId, sourceRefId, autoAttached: false } : undefined,
    );
    gallery.showToast(locale.t("generation.novelai.reference.toast_added"), "success");
    return true;
  } catch (e) {
    console.error("Failed to add image as Precise Reference:", e);
    gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
    return false;
  }
}

export type SendToTabSource =
  | { kind: "output"; image: OutputImage }
  | { kind: "url"; url: string; filename?: string };

/**
 * Load an output image or preview URL into another generation tab without
 * overwriting that tab's prompt, negative/UC, artist mix, or sampler settings.
 */
export async function sendImageToTab(
  source: SendToTabSource,
  targetTabId: string,
): Promise<boolean> {
  const strip = generationTabs.stripTabs;
  const targetIndex = strip.findIndex((t) => t.id === targetTabId);
  if (targetIndex < 0) return false;
  const targetTab = strip[targetIndex]!;
  const info = generationTabs.label(targetTab);
  const targetMode = targetModeForTab(info.mode);

  try {
    let rawBytes: number[];
    let fallbackFilename = `${targetMode}_${Date.now()}.png`;
    if (source.kind === "output") {
      const loaded = await loadOutputImageForGenerationInput(source.image, fallbackFilename);
      rawBytes = loaded.bytes;
      fallbackFilename = loaded.filename;
    } else {
      fallbackFilename = source.filename ?? fallbackFilename;
      rawBytes = await imageUrlToPngBytes(source.url);
    }

    const normalized = await normalizeGenerationInputBytes(
      rawBytes,
      fallbackFilename,
      targetMode === "img2img" ? undefined : MAX_INPUT_PIXELS_INPAINT,
    );

    generationTabs.switchTo(targetTabId);
    await tick();

    const upload = await uploadImageBytes(
      normalized.bytes,
      normalized.filename,
      generation.isNovelAi || generation.isComfyPartner,
    );

    generation.inputImage = upload.name;
    canvas.clearStaging();
    canvas.clearInpaintSession();
    canvas.setReferenceImage(normalized.previewUrl);

    if (targetMode === "img2img") {
      if (generation.mode !== "img2img") {
        generation.mode = "img2img";
      }
    } else if (targetMode === "inpainting") {
      generation.width = normalized.width;
      generation.height = normalized.height;
      generation.mode = "inpainting";
      canvas.clearMask();
      canvas.isCanvasMode = true;
      canvas.setInpaintDrawMode("mask");
      progress.setLastOutputForMode("inpainting", null);
      canvas.setInpaintOriginalSource({
        previewUrl: normalized.previewUrl,
        width: normalized.width,
        height: normalized.height,
        uploadedInputName: upload.name,
      });
      if (
        canvas.layers.length === 0 ||
        canvas.canvasWidth !== normalized.width ||
        canvas.canvasHeight !== normalized.height
      ) {
        canvas.initCanvas(normalized.width, normalized.height);
      }
    } else {
      generation.width = normalized.width;
      generation.height = normalized.height;
      generation.mode = "outpainting";
      canvas.isCanvasMode = false;
      progress.setLastOutputForMode("outpainting", null);
    }

    void generation.saveSettings();
    window.dispatchEvent(
      new CustomEvent("mooshie:reveal-image-input", {
        detail: { width: normalized.width, height: normalized.height },
      }),
    );

    const label = formatTabTargetLabel(
      { index: targetIndex + 1, name: info.name, prompt: info.prompt },
      locale.t("generation.tabs.empty_prompt"),
    );
    gallery.showToast(locale.t("generation.tabs.sent_to_tab", { tab: label }), "success");
    return true;
  } catch (e) {
    console.error("Send to tab failed:", e);
    gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    return false;
  }
}

async function applyControlNetBytes(
  bytes: number[],
  filename: string,
  previewUrl?: string,
): Promise<boolean> {
  const response = await uploadImageBytes(
    bytes,
    pngFilename(filename, "controlnet_input.png"),
    false,
  );
  const resolvedPreview =
    previewUrl ?? URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
  generation.setControlNetImage(response.name, resolvedPreview);
  generation.controlnetEnabled = true;
  generation.styleTransferEnabled = false;
  if (generation.mode === "video") {
    generation.mode = "txt2img";
  }
  generation.saveSettings();
  window.dispatchEvent(new CustomEvent("mooshie:reveal-controlnet"));
  gallery.showToast(locale.t("gallery.toast.loaded_controlnet"), "success");
  return true;
}

/** Upload a gallery/session OutputImage into ControlNet and enable it. */
export async function useOutputImageAsControl(image: OutputImage): Promise<boolean> {
  try {
    const { bytes, filename } = await loadOutputImageForGenerationInput(
      image,
      "controlnet_input.png",
    );
    return await applyControlNetBytes(bytes, filename);
  } catch (e) {
    console.error("Failed to load image for ControlNet:", e);
    gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    return false;
  }
}

/** Upload an image URL into ControlNet and enable it. */
export async function useImageUrlAsControl(
  url: string,
  fallbackFilename = "controlnet_input.png",
): Promise<boolean> {
  try {
    const bytes = await imageUrlToPngBytes(url);
    return await applyControlNetBytes(bytes, fallbackFilename);
  } catch (e) {
    console.error("Failed to load URL for ControlNet:", e);
    gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    return false;
  }
}

/** Upload PNG bytes (e.g. flattened from ImageEditor) into ControlNet and enable it. */
export async function useImageBytesAsControl(
  bytes: number[],
  filename = "controlnet_input.png",
): Promise<boolean> {
  try {
    return await applyControlNetBytes(bytes, filename);
  } catch (e) {
    console.error("Failed to load editor image for ControlNet:", e);
    gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    return false;
  }
}

/** Upload PNG bytes (e.g. flattened from ImageEditor) into Img2Img or Inpaint mode. */
export async function sendImageBytesToEditMode(
  bytes: number[],
  filename: string,
  mode: "img2img" | "inpainting",
): Promise<boolean> {
  try {
    const normalized = await normalizeGenerationInputBytes(
      bytes,
      pngFilename(filename, `${mode}_input.png`),
      mode === "img2img" ? undefined : MAX_INPUT_PIXELS_INPAINT,
    );
    const response = await uploadImageBytes(
      normalized.bytes,
      normalized.filename,
      generation.isNovelAi || generation.isComfyPartner,
    );
    generation.inputImage = response.name;
    canvas.clearMask();
    canvas.clearStaging();
    canvas.clearInpaintSession();
    canvas.setReferenceImage(normalized.previewUrl);
    generation.mode = mode;
    generation.upscaleEnabled = false;
    if (mode === "inpainting") {
      generation.width = normalized.width;
      generation.height = normalized.height;
      progress.setLastOutputForMode("inpainting", null);
      canvas.setInpaintDrawMode("mask");
      canvas.isCanvasMode = true;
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
    generation.saveSettings();
    window.dispatchEvent(
      new CustomEvent("mooshie:reveal-image-input", {
        detail: { width: normalized.width, height: normalized.height },
      }),
    );
    gallery.showToast(
      mode === "inpainting"
        ? locale.t("gallery.toast.loaded_inpaint")
        : locale.t("gallery.toast.loaded_img2img"),
      "success",
    );
    return true;
  } catch (e) {
    console.error(`Failed to load editor image into ${mode}:`, e);
    gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    return false;
  }
}

/**
 * Extract the last frame of an existing gallery video, load it into Video
 * generation mode as the start frame, and remember the source clip so a
 * completion toast can offer a 1-click concat merge afterwards.
 */
export async function extendVideoClip(
  filename: string,
  onDone?: () => void,
): Promise<boolean> {
  if (!filename.trim()) return false;
  try {
    const frame = await extractVideoFrame(filename, "last");
    generationTabs.leavePage();
    generation.setMode("video");
    canvas.isCanvasMode = false;
    if (generation.videoEngine === "minimax_h3" && generation.videoVariant !== "fl2va") {
      generation.videoVariant = "fl2va";
    }
    if (generation.videoEngine === "wan22" && generation.videoWanMode === "t2v") {
      generation.videoWanMode = "i2v";
    }
    generation.videoFirstFrame = frame.comfy_filename;
    generation.videoFirstFramePreviewUrl = frame.preview_base64;
    if (frame.width > 0 && frame.height > 0) {
      generation.videoFirstFrameAspect = `${frame.width}:${frame.height}`;
      generation.videoAspectRatio = "auto";
    }
    generation.videoLastFrame = null;
    generation.videoFirstFrameAsLast = false;
    generation.videoExtendSourceFilename = filename;
    generation.saveSettings();
    onDone?.();
    gallery.showToast(locale.t("gallery.toast.loaded_video_extend"), "success");
    return true;
  } catch (e) {
    console.error("Failed to extract last video frame for extension:", e);
    gallery.showToast(String(e), "error");
    return false;
  }
}

function decodeBase64Bytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/**
 * Send a rendered Scene voice take (plus optional character/shot image) straight
 * into local Wan 2.2 S2V lip-sync mode.
 */
export async function sendSceneTakeToWanS2v(
  takeId: string,
  referenceFilename?: string | null,
  onDone?: () => void,
): Promise<boolean> {
  try {
    const take = await sceneLoadTake(takeId);
    const rawAudio = decodeBase64Bytes(take.audio_base64);
    const ext = take.media_type.includes("wav")
      ? "wav"
      : take.media_type.includes("ogg")
        ? "ogg"
        : take.media_type.includes("mp4") || take.media_type.includes("m4a")
          ? "m4a"
          : "mp3";
    const uploadedAudio = await uploadAudioBytes(
      Array.from(rawAudio),
      `scene_take_${takeId}.${ext}`,
    );
    if (generation.videoAudioPreviewUrl?.startsWith("blob:")) {
      URL.revokeObjectURL(generation.videoAudioPreviewUrl);
    }
    const audioPreview = URL.createObjectURL(
      new Blob([new Uint8Array(rawAudio)], { type: take.media_type || "audio/mpeg" }),
    );

    if (referenceFilename) {
      const pngBytes = await loadGalleryImagePng(referenceFilename);
      const normalized = await normalizeGenerationInputBytes(pngBytes, referenceFilename);
      const imgRes = await uploadImageBytes(normalized.bytes, normalized.filename, false);
      generation.videoFirstFrame = imgRes.name;
      generation.videoFirstFramePreviewUrl = normalized.previewUrl;
      if (normalized.width > 0 && normalized.height > 0) {
        generation.videoFirstFrameAspect = `${normalized.width}:${normalized.height}`;
        generation.videoAspectRatio = "auto";
      }
    }

    generationTabs.leavePage();
    generation.setMode("video");
    canvas.isCanvasMode = false;
    generation.videoEngine = "wan22";
    generation.videoWanMode = "s2v";
    generation.videoAudioInput = uploadedAudio.name;
    generation.videoAudioPreviewUrl = audioPreview;
    generation.videoLastFrame = null;
    generation.videoFirstFrameAsLast = false;
    generation.videoExtendSourceFilename = null;

    if (!generation.videoDiffusionModel || !generation.videoDiffusionModel.toLowerCase().includes("s2v")) {
      const s2vMatch = wanDiffusionChoices(models.diffusionModels, "s2v", "high").find((m) =>
        m.toLowerCase().includes("s2v"),
      );
      if (s2vMatch) generation.videoDiffusionModel = s2vMatch;
    }
    if (!generation.videoAudioEncoder && models.audioEncoders.length > 0) {
      const preferred =
        models.audioEncoders.find(
          (a) => a.toLowerCase().endsWith(WAN_S2V_AUDIO_ENCODER.filename.toLowerCase()),
        ) ??
        models.audioEncoders.find((a) => a.toLowerCase().includes("wav2vec")) ??
        models.audioEncoders[0];
      if (preferred) generation.videoAudioEncoder = preferred;
    }

    generation.saveSettings();
    onDone?.();
    gallery.showToast(locale.t("scene.script.sent_to_s2v"), "success");
    return true;
  } catch (e) {
    console.error("Failed to send voice take to Wan 2.2 S2V:", e);
    gallery.showToast(String(e), "error");
    return false;
  }
}
