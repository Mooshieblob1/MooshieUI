/**
 * Export a character portrait, turnaround sheet, or Precise Reference image as PNG.
 *
 * Resolves the highest-resolution source available first (live OutputImage,
 * persisted gallery file via Rust PNG transcode, then stored reference/thumbnail
 * data URL or bare NovelAI base64), and honors Tauri save-dialog cancellation
 * without falling back to a browser download.
 */
import { gallery } from "../stores/gallery.svelte.js";
import { locale } from "../stores/locale.svelte.js";
import type { OutputImage } from "../types/index.js";
import { loadGalleryImagePng, saveImageFile } from "./api.js";
import {
  characterImageExportFilename,
  decodeBareBase64Bytes,
  decodeBase64PngDataUrl,
  isPngMagicBytes,
  type CharacterImageExportKind,
} from "./characterImageExportLogic.js";
import { isTauri } from "./ipc.js";
import { novelAiBase64ToSrc } from "./novelaiImage.js";

export interface ExportCharacterImageOptions {
  name?: string | null;
  kind: CharacterImageExportKind;
  index?: number | null;
  fallbackPrefix?: string;
  filename?: string | null;
  outputImage?: OutputImage | null;
  galleryFilename?: string | null;
  source?: string | null;
  isBareBase64?: boolean;
}

export type ExportCharacterImageResult = "saved" | "downloaded" | "cancelled" | "failed";

let activeExport = false;

function urlToPngBytes(url: string): Promise<Uint8Array> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      const width = img.naturalWidth || img.width;
      const height = img.naturalHeight || img.height;
      if (width <= 0 || height <= 0) {
        reject(new Error("Decoded image has empty dimensions"));
        return;
      }
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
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
        blob.arrayBuffer().then(
          (buf) => resolve(new Uint8Array(buf)),
          reject,
        );
      }, "image/png");
    };
    img.onerror = () => reject(new Error("Failed to load image for PNG export"));
    img.src = url;
  });
}

async function blobToPngBytes(blob: Blob): Promise<Uint8Array> {
  if (blob.type === "image/png") {
    const raw = new Uint8Array(await blob.arrayBuffer());
    if (isPngMagicBytes(raw)) return raw;
  }
  const url = URL.createObjectURL(blob);
  try {
    return await urlToPngBytes(url);
  } finally {
    URL.revokeObjectURL(url);
  }
}

async function resolveExportPngBytes(options: ExportCharacterImageOptions): Promise<Uint8Array> {
  if (options.outputImage) {
    try {
      const bytes = await gallery.resolveImagePngBytes(options.outputImage);
      if (bytes.length > 0) return new Uint8Array(bytes);
    } catch (err) {
      console.warn("Output image PNG export fallback:", err);
    }
  }

  if (options.galleryFilename) {
    try {
      const bytes = await loadGalleryImagePng(options.galleryFilename);
      if (bytes.length > 0) {
        if (isPngMagicBytes(bytes)) return new Uint8Array(bytes);
        return await blobToPngBytes(new Blob([new Uint8Array(bytes)]));
      }
    } catch {
      // Gallery file may have been removed or synced from another device; fall through.
    }
  }

  if (options.source) {
    if (options.isBareBase64) {
      const raw = decodeBareBase64Bytes(options.source);
      if (raw && isPngMagicBytes(raw)) return raw;
      return await urlToPngBytes(novelAiBase64ToSrc(options.source));
    }
    const directPng = decodeBase64PngDataUrl(options.source);
    if (directPng) return directPng;
    return await urlToPngBytes(options.source);
  }

  throw new Error("No image source available to export");
}

function normalizedPngFilename(options: ExportCharacterImageOptions): string {
  const base =
    options.filename?.trim() ||
    characterImageExportFilename({
      name: options.name,
      kind: options.kind,
      index: options.index,
      fallbackPrefix: options.fallbackPrefix,
    });
  return base.toLowerCase().endsWith(".png") ? base : `${base.replace(/\.[^./\\]+$/, "")}.png`;
}

/** Export a character portrait, sheet, or Precise Reference image as PNG. */
export async function exportCharacterImage(
  options: ExportCharacterImageOptions,
): Promise<ExportCharacterImageResult> {
  if (activeExport) return "cancelled";
  activeExport = true;
  try {
    const pngBytes = await resolveExportPngBytes(options);
    const pngFilename = normalizedPngFilename(options);

    if (isTauri) {
      const { save } = await import("@tauri-apps/plugin-dialog");
      const path = await save({
        defaultPath: pngFilename,
        filters: [{ name: "PNG Image", extensions: ["png"] }],
      });
      if (!path) return "cancelled";
      await saveImageFile(Array.from(pngBytes), path);
      gallery.showToast(locale.t("gallery.toast.image_saved"), "success");
      return "saved";
    }

    const buffer = new ArrayBuffer(pngBytes.byteLength);
    new Uint8Array(buffer).set(pngBytes);
    const blob = new Blob([buffer], { type: "image/png" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = pngFilename;
    document.body.appendChild(a);
    try {
      a.click();
    } finally {
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
    }
    gallery.showToast(locale.t("gallery.toast.image_saved"), "success");
    return "downloaded";
  } catch (err) {
    console.error("Character image export failed:", err);
    gallery.showToast(locale.t("characters.image.export_failed"), "error");
    return "failed";
  } finally {
    activeExport = false;
  }
}
