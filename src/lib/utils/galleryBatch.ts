import type { GenerationParams } from "../types/index.js";

export type BatchActionKind = "upscale" | "bg_removal" | "interrogate";
export type BatchUpscaleMethod = "seedvr2" | "kandinsky_sr" | "model";

export interface BatchRunProgress {
  kind: BatchActionKind;
  done: number;
  total: number;
  succeeded: number;
  failed: number;
  currentLabel: string;
  canceling: boolean;
}

export interface BatchRunOutcome<Result = unknown> {
  done: number;
  total: number;
  succeeded: number;
  failed: number;
  canceled: boolean;
  results: Result[];
  errors: string[];
}

export interface BatchRefineOptions {
  inputImageName: string;
  method: BatchUpscaleMethod;
  scale: number;
  upscaleModel?: string | null;
  creativity?: number;
}

export interface SequentialBatchOptions<Item, Result> {
  items: readonly Item[];
  isCanceled?: () => boolean;
  onProgress?: (state: {
    index: number;
    done: number;
    total: number;
    succeeded: number;
    failed: number;
    item: Item;
  }) => void;
  runItem: (item: Item, index: number) => Promise<Result>;
}

const VIDEO_EXT_RE = /\.(mp4|webm|mov|mkv|avi)$/i;

export function isBatchStillImage(image: {
  media_type?: string | null;
  filename?: string | null;
  gallery_filename?: string | null;
}): boolean {
  if (image.media_type === "video") return false;
  const name = image.gallery_filename ?? image.filename ?? "";
  return !VIDEO_EXT_RE.test(name);
}

export function filterBatchStillImages<
  T extends {
    media_type?: string | null;
    filename?: string | null;
    gallery_filename?: string | null;
  },
>(images: readonly T[]): T[] {
  return images.filter((image) => isBatchStillImage(image));
}

export function buildBatchRefineParams(
  base: GenerationParams,
  opts: BatchRefineOptions,
): GenerationParams {
  const scale = Number.isFinite(opts.scale) ? Math.max(1, Math.min(4, opts.scale)) : 2;
  const creativity =
    typeof opts.creativity === "number" && Number.isFinite(opts.creativity)
      ? Math.max(0, Math.min(8, opts.creativity))
      : typeof base.upscale_creativity === "number" && Number.isFinite(base.upscale_creativity)
        ? Math.max(0, Math.min(8, base.upscale_creativity))
        : 4.0;
  const checkpointFreeMethod = opts.method === "seedvr2" || opts.method === "kandinsky_sr";

  const out: GenerationParams = {
    ...base,
    loras: [...(base.loras ?? [])],
    positive_segments: [...(base.positive_segments ?? [])],
    negative_segments: [...(base.negative_segments ?? [])],
    detail_segments: checkpointFreeMethod ? [] : [...(base.detail_segments ?? [])],
    positive_regions: [],
    edit_reference_images: [],
    architecture_files: base.architecture_files ? { ...base.architecture_files } : undefined,
    mode: "img2img",
    input_image: opts.inputImageName,
    mask_image: null,
    batch_size: 1,
    seed: "-1",
    refine_only: true,
    upscale_enabled: true,
    upscale_method: opts.method,
    upscale_scale: scale,
    upscale_creativity: creativity,
    upscale_model:
      opts.method === "model"
        ? (opts.upscaleModel ?? base.upscale_model)
        : base.upscale_model,
    controlnet: null,
    controlnets: [],
    style_transfer_enabled: false,
    style_ref_enabled: false,
    facefix_enabled: checkpointFreeMethod ? false : base.facefix_enabled,
    pause_at_step: undefined,
    resume_stages: undefined,
  };
  return out;
}

export async function runSequentialBatch<Item, Result>(
  opts: SequentialBatchOptions<Item, Result>,
): Promise<BatchRunOutcome<Result>> {
  const { items, isCanceled, onProgress, runItem } = opts;
  const total = items.length;
  const results: Result[] = [];
  const errors: string[] = [];
  let done = 0;
  let succeeded = 0;
  let failed = 0;
  let canceled = false;

  for (let i = 0; i < total; i++) {
    if (isCanceled?.()) {
      canceled = true;
      break;
    }
    const item = items[i];
    onProgress?.({ index: i, done, total, succeeded, failed, item });
    try {
      const value = await runItem(item, i);
      results.push(value);
      succeeded += 1;
    } catch (e) {
      failed += 1;
      errors.push(e instanceof Error ? e.message : String(e));
    }
    done += 1;
    onProgress?.({ index: i, done, total, succeeded, failed, item });
  }

  return { done, total, succeeded, failed, canceled, results, errors };
}

export function summarizeBatchTags(
  entries: ReadonlyArray<{ filename: string; tags: string }>,
): { count: number; uniqueTags: number; clipboardText: string } {
  const unique = new Set<string>();
  const lines: string[] = [];
  for (const entry of entries) {
    const cleaned = entry.tags
      .split(",")
      .map((t) => t.trim())
      .filter((t) => t.length > 0);
    for (const tag of cleaned) {
      unique.add(tag.toLowerCase());
    }
    if (cleaned.length > 0) {
      lines.push(`${entry.filename}: ${cleaned.join(", ")}`);
    } else {
      lines.push(`${entry.filename}:`);
    }
  }
  return {
    count: entries.length,
    uniqueTags: unique.size,
    clipboardText: lines.join("\n"),
  };
}
