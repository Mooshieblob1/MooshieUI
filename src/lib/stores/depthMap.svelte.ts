import {
  checkNodeAvailable,
  generateControlnetPreprocessorPreview,
  installCustomNode,
  saveToGalleryBytes,
  startComfyui,
  stopComfyui,
  uploadImageBytes,
} from "../utils/api.js";
import {
  buildDepthMapFilename,
  buildDepthMapMetadata,
  DEPTH_PREPROCESSOR_CANDIDATES,
  imageBytesFromPreprocessorEvent,
  pickAvailableDepthPreprocessor,
} from "../utils/controlnetPreview.js";
import { loadOutputImageForGenerationInput } from "../utils/galleryActions.js";
import { ipcListen } from "../utils/ipc.js";
import type { OutputImage } from "../types/index.js";
import { connection } from "./connection.svelte.js";
import { gallery } from "./gallery.svelte.js";
import { generation } from "./generation.svelte.js";
import { imageEditor } from "./imageEditor.svelte.js";
import { locale } from "./locale.svelte.js";

const PREPROCESSOR_REPO = "https://github.com/Fannovel16/comfyui_controlnet_aux";
const PREPROCESSOR_DIR = "comfyui_controlnet_aux";
const EXTRACT_TIMEOUT_MS = 120_000;

class DepthMapStore {
  running = $state(false);
  installing = $state(false);
  installStep = $state("");
  needsInstallPrompt = $state(false);
  error = $state("");

  private pendingAction: (() => Promise<void>) | null = null;

  get busy(): boolean {
    return this.running || this.installing;
  }

  get active(): boolean {
    return this.running || this.installing || this.needsInstallPrompt || this.error.length > 0;
  }

  dismissPrompt() {
    this.needsInstallPrompt = false;
    this.pendingAction = null;
    this.error = "";
  }

  private async probeAvailablePreprocessor(): Promise<string | null> {
    const entries = await Promise.all(
      DEPTH_PREPROCESSOR_CANDIDATES.map(async (name) => {
        const ok = await checkNodeAvailable(name).catch(() => false);
        return [name, ok] as const;
      }),
    );
    return pickAvailableDepthPreprocessor(Object.fromEntries(entries));
  }

  async ensureReady(runAction: () => Promise<void>): Promise<string | null> {
    this.error = "";
    if (!connection.connected) {
      this.error = locale.t("depth_map.not_connected");
      return null;
    }
    const found = await this.probeAvailablePreprocessor();
    if (found) return found;
    this.pendingAction = runAction;
    this.needsInstallPrompt = true;
    return null;
  }

  async installPreprocessorsAndResume() {
    if (this.installing) return;
    this.installing = true;
    this.error = "";
    this.installStep = "clone";
    try {
      await installCustomNode(PREPROCESSOR_REPO, PREPROCESSOR_DIR);
      this.installStep = "restart";
      connection.connected = false;
      await stopComfyui();
      await startComfyui();

      await new Promise<void>((resolve, reject) => {
        const timeout = setTimeout(() => {
          reject(new Error(locale.t("generation.controlnet.install_timeout")));
        }, EXTRACT_TIMEOUT_MS);

        const unlistenReady = ipcListen("comfyui:server_ready", () => {
          clearTimeout(timeout);
          void unlistenReady.then((fn) => fn());
          void unlistenError.then((fn) => fn());
          resolve();
        });

        const unlistenError = ipcListen("comfyui:server_error", (event: any) => {
          clearTimeout(timeout);
          void unlistenReady.then((fn) => fn());
          void unlistenError.then((fn) => fn());
          reject(
            new Error(event.payload?.error || locale.t("generation.controlnet.install_start_failed")),
          );
        });
      });

      this.installStep = "verify";
      const found = await this.probeAvailablePreprocessor();
      if (!found) {
        this.error = locale.t("depth_map.missing_nodes");
        return;
      }
      this.needsInstallPrompt = false;
      const pending = this.pendingAction;
      this.pendingAction = null;
      if (pending) {
        await pending();
      }
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    } finally {
      this.installing = false;
      this.installStep = "";
    }
  }

  private async extractBytes(
    inputBytes: number[],
    inputFilename: string,
    preprocessor: string,
  ): Promise<{ bytes: number[]; blob: Blob }> {
    const uploaded = await uploadImageBytes(inputBytes, inputFilename, false);
    let expectedPromptId: string | null = null;
    const buffered = new Map<string, any>();
    const deferred: {
      resolve: ((data: any) => void) | null;
      reject: ((err: Error) => void) | null;
    } = { resolve: null, reject: null };

    const payloadPromise = new Promise<any>((resolve, reject) => {
      deferred.resolve = resolve;
      deferred.reject = reject;
    });

    const timeout = setTimeout(() => {
      deferred.reject?.(new Error(locale.t("gallery.bulk.batch_timeout")));
    }, EXTRACT_TIMEOUT_MS);

    const unlisten = await ipcListen("comfyui:controlnet_preprocessor", (event: any) => {
      const data = event.payload;
      const pid = data?.prompt_id as string | undefined;
      if (!pid) return;
      if (expectedPromptId && pid === expectedPromptId) {
        clearTimeout(timeout);
        deferred.resolve?.(data);
      } else {
        buffered.set(pid, data);
      }
    });

    try {
      const res = await generateControlnetPreprocessorPreview(uploaded.name, preprocessor);
      expectedPromptId = res.prompt_id;
      const hit = buffered.get(res.prompt_id);
      if (hit) {
        clearTimeout(timeout);
        buffered.clear();
        deferred.resolve?.(hit);
      }
      const eventData = await payloadPromise;
      const extracted = await imageBytesFromPreprocessorEvent(eventData);
      if (!extracted) {
        throw new Error(locale.t("generation.controlnet.no_image_data"));
      }
      return extracted;
    } finally {
      clearTimeout(timeout);
      unlisten();
    }
  }

  async runForGalleryImage(image: OutputImage, options?: { openInLightbox?: boolean }) {
    if (this.busy) return;
    const run = async () => {
      const preprocessor = await this.probeAvailablePreprocessor();
      if (!preprocessor) {
        this.pendingAction = run;
        this.needsInstallPrompt = true;
        return;
      }
      this.running = true;
      this.error = "";
      try {
        const source = await loadOutputImageForGenerationInput(image, "depth_source.png");
        const result = await this.extractBytes(source.bytes, source.filename, preprocessor);
        const outFilename = buildDepthMapFilename(image.filename || source.filename);
        const metadata = buildDepthMapMetadata(
          image.gallery_filename ?? image.filename ?? null,
          preprocessor,
        );
        const saved = await saveToGalleryBytes(
          result.bytes,
          outFilename,
          `depth_${Date.now()}`,
          undefined,
          metadata,
          generation.metadataMode,
          false,
        );
        await gallery.addPersistedImage(saved, undefined, false);
        const added = gallery.images.find((img) => img.gallery_filename === saved) ?? null;
        if (added && (options?.openInLightbox ?? gallery.lightboxOpen)) {
          void gallery.openLightbox(added);
        }
        const guideBlob = new Blob([new Uint8Array(source.bytes)], { type: "image/png" });
        gallery.showToast(locale.t("depth_map.saved_toast"), "success", {
          durationMs: 10000,
          actionLabel: locale.t("depth_map.edit_map"),
          onAction: () => {
            gallery.clearToast();
            imageEditor.source = {
              image: added,
              url: null,
              blob: result.blob,
              name: added?.filename || outFilename,
              guideLayer: {
                blob: guideBlob,
                opacity: 35,
              },
            };
          },
        });
      } catch (e) {
        const msg = e instanceof Error ? e.message : String(e);
        this.error = locale.t("depth_map.failed", { error: msg });
      } finally {
        this.running = false;
      }
    };

    if (await this.ensureReady(run)) {
      await run();
    }
  }

  async runForImageBytes(
    bytes: number[],
    filename: string,
    onSuccess: (result: { bytes: number[]; blob: Blob; preprocessor: string }) => Promise<void> | void,
  ) {
    if (this.busy) return;
    const run = async () => {
      const preprocessor = await this.probeAvailablePreprocessor();
      if (!preprocessor) {
        this.pendingAction = run;
        this.needsInstallPrompt = true;
        return;
      }
      this.running = true;
      this.error = "";
      try {
        const extracted = await this.extractBytes(bytes, filename, preprocessor);
        await onSuccess({ ...extracted, preprocessor });
      } catch (e) {
        const msg = e instanceof Error ? e.message : String(e);
        this.error = locale.t("depth_map.failed", { error: msg });
      } finally {
        this.running = false;
      }
    };

    if (await this.ensureReady(run)) {
      await run();
    }
  }
}

export const depthMap = new DepthMapStore();
