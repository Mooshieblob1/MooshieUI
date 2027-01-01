import assert from "node:assert/strict";
import test from "node:test";
import {
  buildBatchRefineParams,
  filterBatchStillImages,
  isBatchStillImage,
  runSequentialBatch,
  summarizeBatchTags,
} from "../../src/lib/utils/galleryBatch.ts";
import type { GenerationParams } from "../../src/lib/types/index.ts";

function sampleParams(): GenerationParams {
  return {
    mode: "txt2img",
    positive_prompt: "a portrait",
    negative_prompt: "blurry",
    positive_segments: [],
    negative_segments: [],
    detail_segments: [{ target: "face", prompt: "eyes", creativity: 0.3, threshold: 0.5 }],
    positive_regions: [{ prompt: "bg", x: 0, y: 0, w: 1, h: 1, strength: 1 }],
    checkpoint: "sdxl.safetensors",
    vae: null,
    loras: [],
    sampler_name: "euler",
    scheduler: "normal",
    steps: 20,
    cfg: 6,
    seed: "42",
    width: 1024,
    height: 1024,
    batch_size: 4,
    denoise: 1,
    differential_diffusion: false,
    input_image: null,
    mask_image: "mask.png",
    grow_mask_by: null,
    upscale_enabled: false,
    upscale_method: "model",
    upscale_model: "4x-UltraSharp.pth",
    upscale_scale: 2,
    upscale_model_downscale_ratio: 1,
    upscale_denoise: 0.35,
    upscale_steps: 12,
    upscale_tile_size: 1024,
    upscale_tiling: true,
    upscale_soft_guidance: true,
    upscale_soft_guidance_multiplier: 0.4,
    upscale_positive_prompt: null,
    upscale_negative_prompt: null,
    smart_guidance: false,
    use_split_model: false,
    diffusion_model: null,
    clip_model: null,
    clip_type: null,
    model_source_category: null,
    facefix_enabled: true,
    facefix_detector: "face_yolov8m.pt",
    facefix_denoise: 0.35,
    facefix_steps: 10,
    facefix_guide_size: 512,
    facefix_max_faces: 4,
    facefix_auto_prompt: false,
    controlnet: {
      enabled: true,
      preset: "canny",
      controlnet_model: "canny.safetensors",
      preprocessor: null,
      image: "edge.png",
      strength: 1,
      start_percent: 0,
      end_percent: 1,
    },
    controlnets: [],
    model_architecture: "sdxl",
    output_bit_depth: "8bit",
    output_format: "png",
    style_transfer_enabled: true,
    style_ref_enabled: true,
    pause_at_step: 4,
  };
}

test("filterBatchStillImages excludes video files and video media_type", () => {
  assert.equal(isBatchStillImage({ filename: "a.png" }), true);
  assert.equal(isBatchStillImage({ gallery_filename: "clip.mp4" }), false);
  assert.equal(isBatchStillImage({ filename: "still.webp", media_type: "video" }), false);

  const filtered = filterBatchStillImages([
    { filename: "1.png" },
    { filename: "2.mp4" },
    { filename: "3.jxl" },
    { filename: "4.webm" },
  ]);
  assert.deepEqual(
    filtered.map((x) => x.filename),
    ["1.png", "3.jxl"],
  );
});

test("buildBatchRefineParams prepares standalone checkpoint-free Kandinsky/SeedVR2 refine", () => {
  const base = sampleParams();
  const out = buildBatchRefineParams(base, {
    inputImageName: "img.png",
    method: "kandinsky_sr",
    scale: 6,
    creativity: 5.5,
  });

  assert.equal(out.mode, "img2img");
  assert.equal(out.refine_only, true);
  assert.equal(out.upscale_enabled, true);
  assert.equal(out.upscale_method, "kandinsky_sr");
  assert.equal(out.upscale_scale, 4);
  assert.equal(out.upscale_creativity, 5.5);
  assert.equal(out.input_image, "img.png");
  assert.equal(out.mask_image, null);
  assert.equal(out.batch_size, 1);
  assert.equal(out.seed, "-1");
  assert.equal(out.controlnet, null);
  assert.deepEqual(out.controlnets, []);
  assert.equal(out.facefix_enabled, false);
  assert.deepEqual(out.detail_segments, []);
  assert.equal(out.style_transfer_enabled, false);
  assert.equal(out.style_ref_enabled, false);
  assert.equal(out.pause_at_step, undefined);
});

test("runSequentialBatch processes items in order, isolates failures, and supports cancel", async () => {
  const seen: string[] = [];
  let cancel = false;

  const outcome = await runSequentialBatch({
    items: ["a", "b", "c", "d"],
    isCanceled: () => cancel,
    runItem: async (item) => {
      seen.push(item);
      if (item === "b") throw new Error("boom");
      if (item === "c") cancel = true;
      return item.toUpperCase();
    },
  });

  assert.deepEqual(seen, ["a", "b", "c"]);
  assert.equal(outcome.done, 3);
  assert.equal(outcome.total, 4);
  assert.equal(outcome.succeeded, 2);
  assert.equal(outcome.failed, 1);
  assert.equal(outcome.canceled, true);
  assert.deepEqual(outcome.results, ["A", "C"]);
  assert.deepEqual(outcome.errors, ["boom"]);
});

test("summarizeBatchTags aggregates counts and formats clipboard summary", () => {
  const summary = summarizeBatchTags([
    { filename: "one.png", tags: "1girl, solo, blue eyes" },
    { filename: "two.png", tags: "1girl, smile" },
  ]);

  assert.equal(summary.count, 2);
  assert.equal(summary.uniqueTags, 4);
  assert.equal(
    summary.clipboardText,
    "one.png: 1girl, solo, blue eyes\ntwo.png: 1girl, smile",
  );
});
