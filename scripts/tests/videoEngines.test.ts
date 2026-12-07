import test from "node:test";
import assert from "node:assert/strict";
import {
  computeLtxDimensions,
  computeLtxFrameLength,
  computeVideoDimensions,
  computeVideoFrameLength,
  computeWanDimensions,
  computeWanFrameLength,
  nativeVideoFps,
} from "../../src/lib/utils/videoParams.js";
import {
  LTX_MODEL_PAGE_URL,
  LTX_STACK_PRESETS,
  isLtxModelFilename,
  ltxPresetForDiffusion,
  ltxStackFiles,
} from "../../src/lib/utils/ltxModels.js";
import {
  WAN_I2V_HIGH_14B,
  WAN_I2V_LOW_14B,
  WAN_T2V_HIGH_14B,
  WAN_T2V_LOW_14B,
  WAN_TI2V_5B,
  findWanLowNoiseLoraPartner,
  findWanVideoLowNoisePartner,
  nonH3VideoLoraChoices,
  wanDiffusionChoices,
  wanLightX2vLoras,
  wanVideoStackEntries,
} from "../../src/lib/utils/wanVideoModels.js";

test("LTX-2.5 geometry matches Rust 8k+1 frame and 64-px resolution rules", () => {
  assert.equal(nativeVideoFps("ltx25"), 24);
  assert.equal(computeLtxFrameLength(4), 97);
  assert.equal(computeLtxFrameLength(5), 121);
  assert.equal(computeVideoFrameLength("ltx25", 4), 97);

  const dims = computeLtxDimensions("16:9", 0.5);
  assert.equal(dims.width % 64, 0);
  assert.equal(dims.height % 64, 0);
  assert.deepEqual(computeVideoDimensions("ltx25", "16:9", 0.5), dims);
});

test("Wan 2.2 geometry uses 16 fps 4k+1 frames and mode-specific alignment", () => {
  assert.equal(nativeVideoFps("wan22"), 16);
  assert.equal(computeWanFrameLength(5), 81);
  assert.equal(computeWanFrameLength(3), 49);
  assert.equal(computeVideoFrameLength("wan22", 5), 81);

  const dims14b = computeWanDimensions("16:9", 0.5, "t2v");
  assert.equal(dims14b.width % 16, 0);
  assert.equal(dims14b.height % 16, 0);

  const dims5b = computeWanDimensions("16:9", 0.5, "ti2v_5b");
  assert.equal(dims5b.width % 32, 0);
  assert.equal(dims5b.height % 32, 0);
});

test("LTX-2.5 catalog exposes verified SHA-256 hashes and gated metadata", () => {
  assert.equal(LTX_MODEL_PAGE_URL, "https://huggingface.co/Lightricks/LTX-2.5");
  for (const preset of LTX_STACK_PRESETS) {
    assert.match(preset.diffusion.sha256, /^[0-9a-f]{64}$/);
    assert.match(preset.textEncoder.sha256, /^[0-9a-f]{64}$/);
    assert.match(preset.videoVae.sha256, /^[0-9a-f]{64}$/);
    assert.match(preset.audioVae.sha256, /^[0-9a-f]{64}$/);
    assert.match(preset.latentUpscaler.sha256, /^[0-9a-f]{64}$/);
  }
  const gguf = LTX_STACK_PRESETS.find((p) => p.id === "gguf_q4")!;
  assert.equal(gguf.requiresHfAuth, false);
  const int8 = LTX_STACK_PRESETS.find((p) => p.id === "int8")!;
  assert.equal(int8.requiresHfAuth, true);

  assert.equal(ltxPresetForDiffusion("sub/ltx-2.5-22b-distilled-UD-Q4_K_XL.gguf"), "gguf_q4");
  assert.equal(isLtxModelFilename("ltx-2.5-22b-dev-transformer-bf16.safetensors"), true);
  assert.equal(ltxStackFiles("gguf_q4", true).length, 5);
  assert.equal(ltxStackFiles("gguf_q4", false).length, 4);
});

test("Wan 2.2 catalog has verified ungated 64-char SHA-256 hashes and high/low pairing", () => {
  for (const file of [
    WAN_T2V_HIGH_14B,
    WAN_T2V_LOW_14B,
    WAN_I2V_HIGH_14B,
    WAN_I2V_LOW_14B,
    WAN_TI2V_5B,
    ...wanLightX2vLoras("t2v"),
    ...wanLightX2vLoras("i2v"),
  ]) {
    assert.match(file.sha256, /^[0-9a-f]{64}$/);
    assert.ok(file.url.startsWith("https://huggingface.co/Comfy-Org/Wan_2.2_ComfyUI_Repackaged/"));
  }

  const installed = [
    WAN_T2V_HIGH_14B.filename,
    WAN_T2V_LOW_14B.filename,
    WAN_I2V_HIGH_14B.filename,
    WAN_I2V_LOW_14B.filename,
    WAN_TI2V_5B.filename,
  ];
  assert.equal(findWanVideoLowNoisePartner(WAN_T2V_HIGH_14B.filename, installed), WAN_T2V_LOW_14B.filename);
  assert.equal(findWanVideoLowNoisePartner(WAN_I2V_HIGH_14B.filename, installed), WAN_I2V_LOW_14B.filename);
  assert.deepEqual(wanDiffusionChoices(installed, "t2v", "high"), [WAN_T2V_HIGH_14B.filename]);
  assert.deepEqual(wanDiffusionChoices(installed, "i2v", "low"), [WAN_I2V_LOW_14B.filename]);
  assert.deepEqual(wanDiffusionChoices(installed, "ti2v_5b", "high"), [WAN_TI2V_5B.filename]);

  assert.equal(wanVideoStackEntries("t2v", true).length, 4);
  assert.equal(wanVideoStackEntries("t2v", false).length, 3);
  assert.equal(wanVideoStackEntries("ti2v_5b", true).length, 3);

  const loras = [
    "wan2.2_t2v_lightx2v_4steps_lora_v1.1_high_noise.safetensors",
    "wan2.2_t2v_lightx2v_4steps_lora_v1.1_low_noise.safetensors",
    "minimax_h3_style.safetensors",
  ];
  assert.equal(
    findWanLowNoiseLoraPartner(loras[0], loras),
    "wan2.2_t2v_lightx2v_4steps_lora_v1.1_low_noise.safetensors",
  );
  assert.deepEqual(
    nonH3VideoLoraChoices(loras, ["minimax_h3_style.safetensors"]),
    loras.slice(0, 2),
  );
});
