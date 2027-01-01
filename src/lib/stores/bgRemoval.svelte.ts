import { BIREFNET_MODEL_SPEC, hasBgRemovalModel } from "../utils/bgRemoval.js";
import {
  downloadModel,
  getBgRemovalStatus,
  removeBackgroundImage,
  type BgRemovalResult,
  type BgRemovalStatus,
} from "../utils/api.js";
import { ipcListen } from "../utils/ipc.js";
import type { OutputImage } from "../types/index.js";
import { gallery } from "./gallery.svelte.js";
import { locale } from "./locale.svelte.js";

async function urlToBase64Png(url: string): Promise<string> {
  const resp = await fetch(url);
  if (!resp.ok) {
    throw new Error(`HTTP ${resp.status}`);
  }
  const blob = await resp.blob();
  const bitmap = await createImageBitmap(blob);
  const canvas = document.createElement("canvas");
  canvas.width = bitmap.width;
  canvas.height = bitmap.height;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    bitmap.close();
    throw new Error("Canvas context unavailable");
  }
  ctx.drawImage(bitmap, 0, 0);
  bitmap.close();
  const dataUrl = canvas.toDataURL("image/png");
  return dataUrl.split(",")[1] ?? "";
}

class BgRemovalStore {
  status = $state<BgRemovalStatus | null>(null);
  running = $state(false);
  downloading = $state(false);
  downloadProgress = $state<{ downloaded: number; total: number; percent: number } | null>(null);
  needsModelPrompt = $state(false);
  error = $state("");

  private pendingAction: (() => Promise<void>) | null = null;

  get busy(): boolean {
    return this.running || this.downloading;
  }

  dismissPrompt() {
    this.needsModelPrompt = false;
    this.pendingAction = null;
    this.error = "";
  }

  private async ensureReady(runAction: () => Promise<void>): Promise<boolean> {
    this.error = "";
    try {
      const st = await getBgRemovalStatus();
      this.status = st;
      if (!st.available) {
        const missing = st.missing_nodes.join(", ");
        this.error = missing
          ? locale.t("bg_removal.nodes_missing", { nodes: missing })
          : locale.t("bg_removal.nodes_unavailable");
        return false;
      }
      if (!hasBgRemovalModel(st.models)) {
        this.pendingAction = runAction;
        this.needsModelPrompt = true;
        return false;
      }
      return true;
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      return false;
    }
  }

  async downloadModelAndResume() {
    if (this.downloading) return;
    this.downloading = true;
    this.error = "";
    this.downloadProgress = {
      downloaded: 0,
      total: BIREFNET_MODEL_SPEC.sizeBytes,
      percent: 0,
    };

    const unlisten = await ipcListen("download:progress", (event: any) => {
      const data = event.payload as {
        filename?: string;
        downloaded?: number;
        total?: number;
        done?: boolean;
      };
      if (data.filename && data.filename !== BIREFNET_MODEL_SPEC.filename) return;
      const downloaded = Number(data.downloaded ?? 0);
      const total = Number(data.total ?? BIREFNET_MODEL_SPEC.sizeBytes);
      const percent = total > 0 ? Math.max(0, Math.min(100, (downloaded / total) * 100)) : 0;
      this.downloadProgress = { downloaded, total, percent };
    });

    try {
      await downloadModel(
        BIREFNET_MODEL_SPEC.url,
        BIREFNET_MODEL_SPEC.category,
        BIREFNET_MODEL_SPEC.filename,
        undefined,
        BIREFNET_MODEL_SPEC.sha256,
      );
      this.status = await getBgRemovalStatus();
      this.needsModelPrompt = false;
      const pending = this.pendingAction;
      this.pendingAction = null;
      if (pending) {
        await pending();
      }
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    } finally {
      unlisten();
      this.downloading = false;
      this.downloadProgress = null;
    }
  }

  async runForGalleryImage(image: OutputImage, options?: { openInLightbox?: boolean }) {
    if (this.busy) return;
    const run = async () => {
      this.running = true;
      this.error = "";
      try {
        let res: BgRemovalResult;
        if (image.gallery_filename) {
          res = await removeBackgroundImage({
            galleryFilename: image.gallery_filename,
            saveToGallery: true,
          });
        } else if (image.url) {
          const inputBase64 = await urlToBase64Png(image.url);
          res = await removeBackgroundImage({
            inputBase64,
            saveToGallery: true,
          });
        } else {
          throw new Error(locale.t("bg_removal.no_image"));
        }

        if (res.gallery_filename) {
          await gallery.addPersistedImage(res.gallery_filename, undefined, false);
          const added = gallery.images.find(
            (img) => img.gallery_filename === res.gallery_filename,
          );
          if (added && (options?.openInLightbox ?? gallery.lightboxOpen)) {
            void gallery.openLightbox(added);
          }
        }
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
      } finally {
        this.running = false;
      }
    };

    if (await this.ensureReady(run)) {
      await run();
    }
  }

  async runForImageBytes(
    inputBase64: string,
    onSuccess: (result: BgRemovalResult) => Promise<void> | void,
  ) {
    if (this.busy) return;
    const run = async () => {
      this.running = true;
      this.error = "";
      try {
        const res = await removeBackgroundImage({
          inputBase64,
          saveToGallery: false,
        });
        await onSuccess(res);
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
      } finally {
        this.running = false;
      }
    };

    if (await this.ensureReady(run)) {
      await run();
    }
  }
}

export const bgRemoval = new BgRemovalStore();
