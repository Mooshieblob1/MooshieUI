import { tick } from "svelte";
import type { ExtensionActionPayload } from "../types/index.js";
import { canvas } from "../stores/canvas.svelte.js";
import { comic } from "../stores/comic.svelte.js";
import { gallery } from "../stores/gallery.svelte.js";
import { generation } from "../stores/generation.svelte.js";
import { imageEditor } from "../stores/imageEditor.svelte.js";
import { locale } from "../stores/locale.svelte.js";
import { model3d } from "../stores/model3d.svelte.js";
import { music } from "../stores/music.svelte.js";
import { progress } from "../stores/progress.svelte.js";
import { promptPresets } from "../stores/promptPresets.svelte.js";
import { savedCharacters } from "../stores/savedCharacters.svelte.js";
import { tagger } from "../stores/tagger.svelte.js";
import { wildcards } from "../stores/wildcards.svelte.js";
import { readImageMetadataBytes, readTempImage, uploadImageBytes } from "./api.js";
import { blobToCharacterThumbnail } from "./characterThumbnail.js";
import { MAX_INPUT_PIXELS_INPAINT, normalizeGenerationInputBytes } from "./editImagePreparation.js";
import {
  appendPromptText,
  mergeBooruTags,
  sanitizeExtensionImageTarget,
  type ExtensionImageTarget,
} from "./extensionBridgeLogic.js";
import { sendImageBytesToEditMode, useImageBytesAsControl } from "./galleryActions.js";
import { authHeaders, isTauri } from "./ipc.js";
import { handleMetadataImportBytes } from "./metadataImport.js";
import { fileToNovelAiBase64 } from "./novelaiImage.js";
import { NAI_REF_STYLE, NOVELAI_MAX_DIRECTOR_REFERENCES } from "./novelaiModels.js";

export type ExtensionPrimaryPage =
  | "generate"
  | "music"
  | "model3d"
  | "scene"
  | "comic"
  | "gallery"
  | "tagger"
  | "modelhub"
  | "artists"
  | "characters"
  | "settings";

export interface ExtensionPickerRequest {
  tempFilename: string;
  filename: string;
  mimeType: string;
  previewUrl: string;
  bytes: number[];
  sourceUrl: string | null;
  pageTitle: string | null;
  hasMetadata: boolean;
}

export interface ExtensionRouterCallbacks {
  navigate: (page: ExtensionPrimaryPage) => void;
  openPicker: (req: ExtensionPickerRequest) => void;
}

function pngFilename(filename: string | undefined, fallback: string): string {
  const clean = (filename && filename.trim()) || fallback;
  const normalized = clean.replace(/\.(jpe?g|webp|jxl|avif|gif|bmp)$/i, ".png");
  return /\.[A-Za-z0-9]+$/.test(normalized) ? normalized : `${normalized}.png`;
}

function filenameStem(filename: string | undefined, fallback: string): string {
  const clean = (filename && filename.trim()) || fallback;
  const stem = clean.replace(/\.[A-Za-z0-9]+$/, "").trim();
  return stem || fallback;
}

/** Load raw bytes from a bridge-staged file inside `_temp_image`. */
export async function loadExtensionTempBytes(tempFilename: string): Promise<number[]> {
  if (isTauri) {
    return readTempImage(tempFilename);
  }
  const response = await fetch(`/internal-api/_temp_image/${encodeURIComponent(tempFilename)}`, {
    headers: authHeaders(),
  });
  if (!response.ok) {
    throw new Error(`Temp file load failed (${response.status})`);
  }
  return Array.from(new Uint8Array(await response.arrayBuffer()));
}

function inferImageMime(filename: string, provided?: string): string {
  if (provided && provided.startsWith("image/")) return provided;
  const lower = filename.toLowerCase();
  if (lower.endsWith(".jpg") || lower.endsWith(".jpeg")) return "image/jpeg";
  if (lower.endsWith(".webp")) return "image/webp";
  if (lower.endsWith(".gif")) return "image/gif";
  if (lower.endsWith(".avif")) return "image/avif";
  return "image/png";
}

function inferAudioMime(filename: string | null | undefined): string {
  const lower = (filename ?? "").toLowerCase();
  if (lower.endsWith(".wav")) return "audio/wav";
  if (lower.endsWith(".ogg")) return "audio/ogg";
  if (lower.endsWith(".flac")) return "audio/flac";
  if (lower.endsWith(".m4a")) return "audio/mp4";
  return "audio/mpeg";
}

/** Route raw image bytes to a specific MooshieUI workspace target. */
export async function dispatchExtensionImageTarget(
  target: ExtensionImageTarget,
  bytes: number[],
  filename: string,
  mimeType: string,
  callbacks: ExtensionRouterCallbacks,
): Promise<boolean> {
  const blob = new Blob([new Uint8Array(bytes)], { type: inferImageMime(filename, mimeType) });

  switch (target) {
    case "metadata": {
      await handleMetadataImportBytes(bytes, "all", { kind: "bytes", bytes, filename });
      callbacks.navigate("generate");
      return true;
    }

    case "img2img":
    case "inpaint": {
      const ok = await sendImageBytesToEditMode(
        bytes,
        filename,
        target === "inpaint" ? "inpainting" : "img2img",
      );
      if (ok) callbacks.navigate("generate");
      return ok;
    }

    case "outpaint": {
      const normalized = await normalizeGenerationInputBytes(
        bytes,
        pngFilename(filename, "outpaint_input.png"),
        MAX_INPUT_PIXELS_INPAINT,
      );
      const uploaded = await uploadImageBytes(
        normalized.bytes,
        normalized.filename,
        generation.isNovelAi || generation.isComfyPartner,
      );
      generation.inputImage = uploaded.name;
      generation.width = normalized.width;
      generation.height = normalized.height;
      generation.mode = "outpainting";
      generation.upscaleEnabled = false;
      canvas.clearMask();
      canvas.clearStaging();
      canvas.clearInpaintSession();
      canvas.setReferenceImage(normalized.previewUrl);
      canvas.isCanvasMode = false;
      progress.setLastOutputForMode("outpainting", null);
      generation.saveSettings();
      callbacks.navigate("generate");
      await tick();
      window.dispatchEvent(
        new CustomEvent("mooshie:reveal-image-input", {
          detail: { width: normalized.width, height: normalized.height },
        }),
      );
      gallery.showToast(locale.t("extension_import.loaded_outpaint"), "success");
      return true;
    }

    case "edit": {
      const normalized = await normalizeGenerationInputBytes(
        bytes,
        pngFilename(filename, "edit_input.png"),
      );
      const uploaded = await uploadImageBytes(
        normalized.bytes,
        normalized.filename,
        generation.isNovelAi || generation.isComfyPartner,
      );
      URL.revokeObjectURL(normalized.previewUrl);
      const slotCount = Math.max(1, generation.editReferenceSlotCount);
      const freeSlot = generation.editReferenceImages
        .slice(0, slotCount)
        .findIndex((entry) => !entry);
      const targetSlot = freeSlot >= 0 ? freeSlot : 0;
      generation.editReferenceImages = generation.editReferenceImages.map((entry, idx) =>
        idx === targetSlot ? uploaded.name : entry,
      );
      generation.mode = "image_edit";
      generation.saveSettings();
      callbacks.navigate("generate");
      gallery.showToast(locale.t("extension_import.loaded_edit"), "success");
      return true;
    }

    case "controlnet": {
      const ok = await useImageBytesAsControl(bytes, filename);
      if (ok) callbacks.navigate("generate");
      return ok;
    }

    case "reference":
    case "style": {
      const description = target === "style" ? NAI_REF_STYLE : "character";
      if (generation.isNovelAi && generation.supportsNovelAiPreciseReference) {
        if (generation.novelaiSettings.director_references.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) {
          gallery.showToast(
            locale.t("generation.novelai.reference.toast_full", {
              max: String(NOVELAI_MAX_DIRECTOR_REFERENCES),
            }),
            "info",
          );
          return false;
        }
        const base64 = await fileToNovelAiBase64(blob);
        if (!base64) {
          gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
          return false;
        }
        if (generation.novelaiSettings.director_references.some((ref) => ref.image === base64)) {
          gallery.showToast(locale.t("generation.novelai.reference.toast_duplicate"), "info");
          return false;
        }
        generation.addNovelAiDirectorReference(base64, description);
        callbacks.navigate("generate");
        gallery.showToast(locale.t("generation.novelai.reference.toast_added"), "success");
        return true;
      }

      const normalized = await normalizeGenerationInputBytes(
        bytes,
        pngFilename(filename, `${target}_ref.png`),
      );
      const uploaded = await uploadImageBytes(normalized.bytes, normalized.filename, false);
      URL.revokeObjectURL(normalized.previewUrl);
      generation.styleRefImage = uploaded.name;
      generation.styleRefEnabled = true;
      generation.saveSettings();
      callbacks.navigate("generate");
      gallery.showToast(locale.t("extension_import.loaded_style"), "success");
      return true;
    }

    case "character": {
      const thumbs = await blobToCharacterThumbnail(blob);
      const arch = savedCharacters.currentArchitecture ?? "anima";
      savedCharacters.saveExtracted(
        [
          {
            name: filenameStem(filename, "Character"),
            prompt: "",
            negative: "",
            thumbnail: thumbs?.thumbnail ?? null,
            reference: thumbs?.reference ?? null,
            usePreciseReference: !!thumbs,
          },
        ],
        arch,
      );
      callbacks.navigate("characters");
      gallery.showToast(locale.t("extension_import.loaded_character"), "success");
      return true;
    }

    case "video_first_frame":
    case "video_last_frame": {
      const normalized = await normalizeGenerationInputBytes(
        bytes,
        pngFilename(filename, `${target}.png`),
      );
      const uploaded = await uploadImageBytes(
        normalized.bytes,
        normalized.filename,
        generation.videoUseComfyCloud,
        generation.videoUseComfyCloud ? null : undefined,
      );
      URL.revokeObjectURL(normalized.previewUrl);
      const aspect = `${normalized.width}:${normalized.height}`;
      generation.videoVariant = "fl2va";
      if (target === "video_first_frame") {
        generation.videoFirstFrame = uploaded.name;
        generation.videoFirstFrameAspect = aspect;
      } else {
        generation.videoLastFrame = uploaded.name;
        generation.videoLastFrameAspect = aspect;
        generation.videoFirstFrameAsLast = false;
      }
      generation.videoAspectRatio = "auto";
      generation.mode = "video";
      generation.saveSettings();
      callbacks.navigate("generate");
      gallery.showToast(
        locale.t(
          target === "video_first_frame"
            ? "gallery.toast.loaded_video_frame"
            : "extension_import.loaded_video_last_frame",
        ),
        "success",
      );
      return true;
    }

    case "video_reference": {
      const freeIndex = generation.videoRefImages.findIndex((slot) => !slot);
      if (freeIndex === -1) {
        gallery.showToast(
          locale.t("gallery.toast.video_refs_full", {
            count: String(generation.videoRefImages.length),
          }),
          "error",
        );
        return false;
      }
      const normalized = await normalizeGenerationInputBytes(
        bytes,
        pngFilename(filename, "video_reference.png"),
      );
      const uploaded = await uploadImageBytes(
        normalized.bytes,
        normalized.filename,
        generation.videoUseComfyCloud,
        generation.videoUseComfyCloud ? null : undefined,
      );
      URL.revokeObjectURL(normalized.previewUrl);
      generation.videoVariant = "ref2va";
      generation.videoRefImages = generation.videoRefImages.map((slot, idx) =>
        idx === freeIndex ? uploaded.name : slot,
      );
      generation.mode = "video";
      generation.saveSettings();
      callbacks.navigate("generate");
      gallery.showToast(
        locale.t("gallery.toast.loaded_video_reference", { index: String(freeIndex + 1) }),
        "success",
      );
      return true;
    }

    case "model3d": {
      if (!model3d.enabled) {
        gallery.showToast(locale.t("extension_import.model3d_disabled"), "info");
        return false;
      }
      const allowedMime = /^image\/(png|jpeg|webp)$/.test(blob.type)
        ? blob
        : new Blob(
            [
              new Uint8Array(
                (await normalizeGenerationInputBytes(bytes, pngFilename(filename, "model3d.png"))).bytes,
              ),
            ],
            { type: "image/png" },
          );
      model3d.setInput(allowedMime, pngFilename(filename, "model3d.png"));
      callbacks.navigate("model3d");
      gallery.showToast(locale.t("extension_import.loaded_model3d"), "success");
      return true;
    }

    case "comic": {
      const thumbs = await blobToCharacterThumbnail(blob);
      comic.addCastMember({
        name: filenameStem(filename, "Cast Member"),
        referenceImage: thumbs?.reference ?? thumbs?.thumbnail ?? null,
      });
      callbacks.navigate("comic");
      gallery.showToast(locale.t("extension_import.loaded_comic"), "success");
      return true;
    }

    case "tagger": {
      const file = new File([blob], filename, { type: blob.type });
      await tagger.addFiles([file], false);
      callbacks.navigate("tagger");
      void tagger.runSelected();
      gallery.showToast(locale.t("extension_import.loaded_tagger"), "success");
      return true;
    }

    case "editor": {
      imageEditor.openUrl(URL.createObjectURL(blob), filename);
      gallery.showToast(locale.t("extension_import.loaded_editor"), "success");
      return true;
    }

    case "gallery": {
      await gallery.loadFromDisk(false);
      gallery.showToast(locale.t("extension_import.saved_gallery"), "success");
      return true;
    }

    case "picker":
      return false;
  }
}

const MAX_SEEN_TEMP_FILES = 64;
const seenExtensionTempFiles = new Set<string>();

/** Handle an incoming `mooshieui:extension-action` IPC/SSE payload. */
export async function handleExtensionAction(
  payload: ExtensionActionPayload,
  callbacks: ExtensionRouterCallbacks,
): Promise<void> {
  try {
    if (payload.kind === "image") {
      const target = sanitizeExtensionImageTarget(payload.target);
      if (!target) return;

      if (target === "gallery") {
        await gallery.loadFromDisk(false);
        gallery.showToast(locale.t("extension_import.saved_gallery"), "success");
        return;
      }

      if (!payload.temp_filename) return;
      if (seenExtensionTempFiles.has(payload.temp_filename)) return;
      if (seenExtensionTempFiles.size >= MAX_SEEN_TEMP_FILES) {
        const oldest = seenExtensionTempFiles.values().next().value;
        if (oldest) seenExtensionTempFiles.delete(oldest);
      }
      seenExtensionTempFiles.add(payload.temp_filename);

      const bytes = await loadExtensionTempBytes(payload.temp_filename);
      const filename = payload.filename || "extension_import.png";
      const mimeType = inferImageMime(filename, payload.mime_type);

      if (target === "picker") {
        const meta = await readImageMetadataBytes(bytes).catch(() => null);
        const previewUrl = URL.createObjectURL(
          new Blob([new Uint8Array(bytes)], { type: mimeType }),
        );
        callbacks.openPicker({
          tempFilename: payload.temp_filename,
          filename,
          mimeType,
          previewUrl,
          bytes,
          sourceUrl: payload.source_url ?? null,
          pageTitle: payload.page_title ?? null,
          hasMetadata: !!meta && Object.keys(meta).length > 0,
        });
        return;
      }

      await dispatchExtensionImageTarget(target, bytes, filename, mimeType, callbacks);
      return;
    }

    if (payload.kind === "text") {
      switch (payload.target) {
        case "positive_append": {
          generation.positivePrompt = appendPromptText(generation.positivePrompt, payload.text);
          generation.saveSettings();
          callbacks.navigate("generate");
          gallery.showToast(locale.t("extension_import.prompt_updated"), "success");
          return;
        }
        case "positive_replace": {
          generation.positivePrompt = payload.text;
          generation.saveSettings();
          callbacks.navigate("generate");
          gallery.showToast(locale.t("extension_import.prompt_updated"), "success");
          return;
        }
        case "negative_append": {
          generation.negativePrompt = appendPromptText(generation.negativePrompt, payload.text);
          generation.saveSettings();
          callbacks.navigate("generate");
          gallery.showToast(locale.t("extension_import.prompt_updated"), "success");
          return;
        }
        case "negative_replace": {
          generation.negativePrompt = payload.text;
          generation.saveSettings();
          callbacks.navigate("generate");
          gallery.showToast(locale.t("extension_import.prompt_updated"), "success");
          return;
        }
        case "booru_tags": {
          const tags = payload.tags && payload.tags.length > 0
            ? payload.tags
            : payload.text.split(",").map((s) => s.trim()).filter(Boolean);
          generation.positivePrompt = mergeBooruTags(generation.positivePrompt, tags);
          generation.saveSettings();
          callbacks.navigate("generate");
          gallery.showToast(locale.t("extension_import.prompt_updated"), "success");
          return;
        }
        case "preset": {
          promptPresets.create(
            payload.name?.trim() || "Extension Preset",
            payload.text,
            payload.negative ?? "",
          );
          callbacks.navigate("generate");
          gallery.showToast(locale.t("extension_import.preset_created"), "success");
          return;
        }
        case "wildcard": {
          await wildcards.load(true);
          callbacks.navigate("generate");
          gallery.showToast(locale.t("extension_import.wildcard_saved"), "success");
          return;
        }
      }
      return;
    }

    if (payload.kind === "media") {
      if (payload.target === "music_link" && payload.url) {
        music.setCover(true);
        music.pendingExtensionLink = payload.url;
        music.view = "generate";
        callbacks.navigate("music");
        gallery.showToast(locale.t("extension_import.media_loaded"), "success");
        return;
      }

      if (payload.target === "music_style" && payload.temp_filename) {
        const bytes = await loadExtensionTempBytes(payload.temp_filename);
        const filename = payload.filename || "audio_reference.mp3";
        const file = new File([new Uint8Array(bytes)], filename, {
          type: inferAudioMime(filename),
        });
        music.setCover(true);
        music.reviewSource = file;
        music.view = "generate";
        callbacks.navigate("music");
        gallery.showToast(locale.t("extension_import.media_loaded"), "success");
        return;
      }

      if (payload.target === "video_scene") {
        callbacks.navigate("scene");
        gallery.showToast(locale.t("extension_import.media_loaded"), "success");
        return;
      }
      return;
    }

    if (payload.kind === "reveal_gallery") {
      let match = gallery.images.find((img) => img.gallery_filename === payload.filename);
      if (!match) {
        await gallery.loadFromDisk(false);
        match = gallery.images.find((img) => img.gallery_filename === payload.filename);
      }
      callbacks.navigate("gallery");
      if (match) {
        await gallery.openLightbox(match);
      } else {
        gallery.showToast(locale.t("extension_import.gallery_not_found"), "info");
      }
    }
  } catch (err) {
    console.error("[extension-bridge] Action failed:", err);
    gallery.showToast(locale.t("extension_import.action_failed"), "error");
  }
}
