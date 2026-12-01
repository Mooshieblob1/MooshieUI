import type { ComfyCreditsStatus } from "../types/index.js";
import { checkComfyCreditsStatus } from "../utils/api.js";

/**
 * Tracks whether the user holds a paid Comfy Credits account with an active
 * balance (`has_credits && has_purchased_credits`).
 *
 * Used to gate Comfy Credits options cleanly so users without paid Comfy
 * Credits never see them pushed during setup, provider selection, or GPU selection.
 */
class ComfyCreditsStore {
  status = $state<ComfyCreditsStatus | null>(null);
  loading = $state(false);
  checked = $state(false);

  #loadPromise: Promise<ComfyCreditsStatus | null> | null = null;

  get configured(): boolean {
    return Boolean(this.status?.configured);
  }

  get eligible(): boolean {
    return Boolean(this.status?.eligible);
  }

  async ensureLoaded(): Promise<ComfyCreditsStatus | null> {
    if (this.checked) return this.status;
    return this.refresh();
  }

  async refresh(): Promise<ComfyCreditsStatus | null> {
    if (this.#loadPromise) return this.#loadPromise;
    this.loading = true;
    const task = (async () => {
      try {
        const next = await checkComfyCreditsStatus();
        this.status = next;
        this.checked = true;
        return next;
      } catch (e) {
        console.warn("[comfyCredits] failed to check Comfy Credits status:", e);
        this.checked = true;
        return this.status;
      } finally {
        this.loading = false;
        this.#loadPromise = null;
      }
    })();
    this.#loadPromise = task;
    return task;
  }
}

export const comfyCredits = new ComfyCreditsStore();
