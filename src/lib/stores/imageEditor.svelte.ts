import type { OutputImage } from "../types/index.js";
import {
  clearEditorRecovery,
  peekEditorRecoverySummary,
  type EditorRecoverySummary,
} from "../utils/workspaceRecovery.js";

export interface ImageEditorGuideLayer {
  url?: string | null;
  blob?: Blob | null;
  name?: string;
  opacity?: number;
}

export interface ImageEditorControlNetReturn {
  slotId: string;
  label?: string;
  bypassPreprocessor?: boolean;
}

/** What the editor was opened on: a gallery/session image, a direct Blob, or a bare URL. */
export interface ImageEditorSource {
  image: OutputImage | null;
  /** Used when there is no `image`, or as a fallback for one with no file yet. */
  url: string | null;
  /** Direct binary payload when opening generated maps without relying on object URL lifetime. */
  blob?: Blob | null;
  /** Base name for the saved copy. */
  name: string;
  /** Optional non-exported overlay layer (for example, original photo over depth map). */
  guideLayer?: ImageEditorGuideLayer | null;
  /** Return target when editing a ControlNet map. */
  controlnetReturn?: ImageEditorControlNetReturn | null;
  /** Open the persisted IndexedDB recovery draft instead of loading `image`/`url`. */
  recoverDraft?: boolean;
}

/**
 * Open/close state for the built-in image editor. A leaf store: the editor
 * component owns the document, so anything that can show an image only needs
 * `imageEditor.open(image)`.
 */
class ImageEditorStore {
  /** Non-null exactly while the editor is open. */
  source = $state<ImageEditorSource | null>(null);
  recoverableDraft = $state<EditorRecoverySummary | null>(null);

  open(image: OutputImage, fallbackUrl: string | null = null) {
    this.source = { image, url: fallbackUrl, name: image.filename || "image.png" };
  }

  openUrl(url: string, name = "image.png") {
    this.source = { image: null, url, name };
  }

  openControlNetMap(opts: {
    url?: string | null;
    blob?: Blob | null;
    name?: string;
    guideUrl?: string | null;
    guideBlob?: Blob | null;
    slotId: string;
    label?: string;
  }) {
    const hasGuide = Boolean(opts.guideBlob || opts.guideUrl);
    this.source = {
      image: null,
      url: opts.url ?? null,
      blob: opts.blob ?? null,
      name: opts.name || "controlnet_map.png",
      guideLayer: hasGuide
        ? {
            blob: opts.guideBlob ?? null,
            url: opts.guideUrl ?? null,
            opacity: 35,
          }
        : null,
      controlnetReturn: {
        slotId: opts.slotId,
        label: opts.label,
        bypassPreprocessor: true,
      },
    };
  }

  openRecovered() {
    this.source = {
      image: null,
      url: null,
      name: this.recoverableDraft?.name ?? "image.png",
      recoverDraft: true,
    };
  }

  async refreshRecoverableDraft() {
    this.recoverableDraft = await peekEditorRecoverySummary();
  }

  async dismissRecoverableDraft() {
    await clearEditorRecovery();
    this.recoverableDraft = null;
  }

  close() {
    this.source = null;
  }
}

export const imageEditor = new ImageEditorStore();
