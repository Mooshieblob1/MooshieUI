import { describe, it } from "node:test";
import assert from "node:assert/strict";

import {
  COMFY_PARTNER_IMAGE_MODELS,
  COMFY_PARTNER_MUSIC_MODELS,
  estimateComfyImageUsd,
  estimateComfyMusicUsd,
  findComfyPartnerImageModel,
  findComfyPartnerMusicModel,
  isComfyPartnerImageModel,
  isComfyPartnerMusicModel,
  normalizePartnerImageOptions,
} from "../../src/lib/utils/comfyImageModels.js";
import {
  COMFY_VIDEO_MODELS,
  coerceComfyVideoModelForVariant,
  comfyVideoModelSpec,
  estimateComfyH3CostUsd,
  normalizeComfyVideoResolution,
  snapComfyVideoDuration,
} from "../../src/lib/utils/comfyVideo.js";

describe("Comfy Partner model registries", () => {
  it("lists all 13 image/edit models and 2 music models with unique comfy-partner IDs", () => {
    assert.equal(COMFY_PARTNER_IMAGE_MODELS.length, 13);
    const imgIds = new Set(COMFY_PARTNER_IMAGE_MODELS.map((m) => m.id));
    assert.equal(imgIds.size, 13);
    for (const m of COMFY_PARTNER_IMAGE_MODELS) {
      assert.ok(m.id.startsWith("comfy-partner:"));
      assert.ok(isComfyPartnerImageModel(m.id));
      assert.equal(findComfyPartnerImageModel(m.id)?.label, m.label);
    }
    assert.equal(isComfyPartnerImageModel("sdxl/illustrious.safetensors"), false);

    assert.equal(COMFY_PARTNER_MUSIC_MODELS.length, 2);
    for (const m of COMFY_PARTNER_MUSIC_MODELS) {
      assert.ok(m.id.startsWith("comfy-partner:"));
      assert.ok(isComfyPartnerMusicModel(m.id));
      assert.equal(findComfyPartnerMusicModel(m.id)?.label, m.label);
    }
    assert.equal(isComfyPartnerMusicModel("yue2_3b_bf16.safetensors"), false);
  });

  it("normalizes image options and estimates USD per image and track", () => {
    const gpt = findComfyPartnerImageModel("comfy-partner:gpt-image-2.6")!;
    assert.deepEqual(normalizePartnerImageOptions(gpt, "4k", "high", "21:9"), {
      resolution: "1K",
      quality: "high",
      aspectRatio: "1:1",
    });
    assert.equal(estimateComfyImageUsd("comfy-partner:gpt-image-2.6", "1K", "high", 2), 0.34);
    assert.equal(estimateComfyImageUsd("comfy-partner:cloud-flux-2", "1K", "", 1), null);

    assert.ok(
      Math.abs(
        (estimateComfyMusicUsd("comfy-partner:sonilo-music-1.5", 100) ?? 0) - 0.32175,
      ) < 1e-6,
    );
    assert.equal(estimateComfyMusicUsd("comfy-partner:minimax-music-3", 120), null);
  });

  it("lists all 12 partner video models with duration snapping, ratios, and pricing", () => {
    assert.equal(COMFY_VIDEO_MODELS.length, 12);
    const ids = new Set(COMFY_VIDEO_MODELS.map((m) => m.id));
    assert.equal(ids.size, 12);

    assert.equal(coerceComfyVideoModelForVariant("veo_3_1", "ref2va"), "minimax_h3");
    assert.equal(coerceComfyVideoModelForVariant("grok_video_1_5", "ref2va"), "grok_video_1_5");

    assert.equal(snapComfyVideoDuration("veo_3_1", 7), 8);
    assert.equal(snapComfyVideoDuration("ltx_2_5_fast", 9), 10);
    assert.equal(normalizeComfyVideoResolution("veo_3_1_lite", "4k"), "720p");

    const veoWithAudio = estimateComfyH3CostUsd("veo_3_1", "720p", 8, "fl2va", 0, true);
    const veoMuted = estimateComfyH3CostUsd("veo_3_1", "720p", 8, "fl2va", 0, false);
    assert.equal(veoWithAudio, 3.2);
    assert.equal(veoMuted, 1.6);

    assert.ok(comfyVideoModelSpec("flux_3_video").aspectRatios.includes("21:9"));
  });
});
