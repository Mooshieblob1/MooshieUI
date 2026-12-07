import assert from "node:assert/strict";
import test from "node:test";
import {
  CONTROLNET_INTENTS,
  resolveControlNetIntent,
  type ControlNetIntent,
} from "../../src/lib/utils/controlnetIntents.ts";

test("all 7 ControlNet intents map to expected preprocessors", () => {
  const byId = Object.fromEntries(CONTROLNET_INTENTS.map((item) => [item.id, item.preprocessor]));
  assert.equal(byId.pose, "OpenposePreprocessor");
  assert.equal(byId.depth, "DepthAnythingV2Preprocessor");
  assert.equal(byId.canny, "CannyEdgePreprocessor");
  assert.equal(byId.lineart, "LineArtPreprocessor");
  assert.equal(byId.softedge, "HEDPreprocessor");
  assert.equal(byId.tile, "none");
  assert.equal(byId.inpaint, "none");
});

test("anima resolves from installedModelPatches for LLLite", () => {
  const patches = [
    "anima-lllite-depth-1.safetensors",
    "anima-lllite-any-test-like-1-step1000.safetensors",
    "anima-lllite-any-test-like-1-step2000.safetensors",
    "anima-lllite-inpainting-v1.safetensors",
  ];

  const depth = resolveControlNetIntent("depth", "anima", ["diffusers_xl_depth_full.safetensors"], patches);
  assert.equal(depth.isModelPatch, true);
  assert.equal(depth.matchedModel, "anima-lllite-depth-1.safetensors");
  assert.equal(depth.preprocessor, "DepthAnythingV2Preprocessor");

  const canny = resolveControlNetIntent("canny", "anima", [], patches);
  assert.equal(canny.isModelPatch, true);
  assert.equal(canny.matchedModel, "anima-lllite-any-test-like-1-step2000.safetensors");
  assert.equal(canny.preprocessor, "CannyEdgePreprocessor");

  const inpaint = resolveControlNetIntent("inpaint", "anima", [], patches);
  assert.equal(inpaint.isModelPatch, true);
  assert.equal(inpaint.matchedModel, "anima-lllite-inpainting-v1.safetensors");
  assert.equal(inpaint.preprocessor, "none");

  const missingInpaint = resolveControlNetIntent(
    "inpaint",
    "anima",
    [],
    ["anima-lllite-any-test-like-1-step2000.safetensors"],
  );
  assert.equal(missingInpaint.matchedModel, null);
  assert.equal(missingInpaint.suggestedModelHint, "anima-lllite-inpainting-v1.safetensors");
});

test("flux2* resolves Flux.2 Fun-ControlNet-Union without matching Flux.1", () => {
  const controlnets = [
    "FLUX.1-dev-Controlnet-Union-Pro.safetensors",
    "FLUX.2-dev-Fun-Controlnet-Union.safetensors",
  ];

  const res = resolveControlNetIntent("pose", "flux2klein9b", controlnets, []);
  assert.equal(res.isModelPatch, false);
  assert.equal(res.preprocessor, "OpenposePreprocessor");
  assert.equal(res.matchedModel, "FLUX.2-dev-Fun-Controlnet-Union.safetensors");

  const missing = resolveControlNetIntent("depth", "flux2d", ["FLUX.1-dev-Controlnet-Union-Pro.safetensors"], []);
  assert.equal(missing.matchedModel, null);
  assert.match(missing.suggestedModelHint, /Flux\.2/i);
});

test("qwen* resolves Qwen-Image ControlNet Union", () => {
  const controlnets = [
    "controlnet-union-sdxl-1.0-promax.safetensors",
    "InstantX-Qwen-Image-ControlNet-Union.safetensors",
  ];

  const res = resolveControlNetIntent("lineart", "qwenimage21", controlnets, []);
  assert.equal(res.isModelPatch, false);
  assert.equal(res.preprocessor, "LineArtPreprocessor");
  assert.equal(res.matchedModel, "InstantX-Qwen-Image-ControlNet-Union.safetensors");
});

test("sdxl, illustrious, and pony prefer family/intent matches then SDXL Union", () => {
  const controlnets = [
    "control_v11p_sd15_canny_fp16.safetensors",
    "diffusers_xl_canny_full.safetensors",
    "noob_sdxl_controlnet_canny.fp16.safetensors",
    "controlnet-union-sdxl-1.0-promax.safetensors",
  ];

  const ilCanny = resolveControlNetIntent("canny", "illustrious", controlnets, []);
  assert.equal(ilCanny.matchedModel, "noob_sdxl_controlnet_canny.fp16.safetensors");

  const sdxlCanny = resolveControlNetIntent("canny", "sdxl", controlnets, []);
  assert.equal(sdxlCanny.matchedModel, "diffusers_xl_canny_full.safetensors");

  const ponyTile = resolveControlNetIntent("tile", "pony", controlnets, []);
  assert.equal(ponyTile.matchedModel, "controlnet-union-sdxl-1.0-promax.safetensors");
  assert.equal(ponyTile.preprocessor, "none");
});

test("sd15 resolves control_v11 models and ignores sdxl models", () => {
  const controlnets = [
    "diffusers_xl_depth_full.safetensors",
    "control_v11f1p_sd15_depth_fp16.safetensors",
    "control_v11p_sd15_softedge_fp16.safetensors",
  ];

  const depth = resolveControlNetIntent("depth", "sd15", controlnets, []);
  assert.equal(depth.matchedModel, "control_v11f1p_sd15_depth_fp16.safetensors");

  const softedge = resolveControlNetIntent("softedge", "sd15", controlnets, []);
  assert.equal(softedge.matchedModel, "control_v11p_sd15_softedge_fp16.safetensors");
  assert.equal(softedge.preprocessor, "HEDPreprocessor");

  const missingPose = resolveControlNetIntent("pose", "sd15", ["diffusers_xl_canny_full.safetensors"], []);
  assert.equal(missingPose.matchedModel, null);
});

test("flux1* prefers intent-specific Flux.1 model and falls back to Flux.1 Union", () => {
  const controlnets = [
    "FLUX.2-dev-Fun-Controlnet-Union.safetensors",
    "flux-canny-controlnet-v3.safetensors",
    "FLUX.1-dev-Controlnet-Union-Pro.safetensors",
  ];

  const canny = resolveControlNetIntent("canny", "flux1d", controlnets, []);
  assert.equal(canny.matchedModel, "flux-canny-controlnet-v3.safetensors");

  const pose = resolveControlNetIntent("pose", "flux1s", controlnets, []);
  assert.equal(pose.matchedModel, "FLUX.1-dev-Controlnet-Union-Pro.safetensors");

  const intents: ControlNetIntent[] = ["pose", "depth", "canny", "lineart", "softedge", "tile", "inpaint"];
  for (const intent of intents) {
    const out = resolveControlNetIntent(intent, "flux1krea", [], []);
    assert.equal(out.intent, intent);
    assert.equal(out.matchedModel, null);
    assert.ok(out.suggestedModelHint.length > 0);
  }
});
