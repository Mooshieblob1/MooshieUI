import test from "node:test";
import assert from "node:assert/strict";

import type { ArchitectureSpec } from "../../src/lib/utils/architectures.js";
import {
  evaluateGenerateBlockers,
  type GenerateBlockerContext,
} from "../../src/lib/utils/generateBlockers.js";

const SAMPLE_ARCHS: ArchitectureSpec[] = [
  {
    id: "anima",
    label: "Anima",
    families: [
      {
        family: "anima",
        label: "Anima",
        turbo: false,
        sampling: null,
        recommended: [],
        text_encoder: null,
        vae: null,
        manual_sigmas: null,
      },
    ],
    split_only: true,
    prompt_style: "tags",
    tensor_architecture: null,
    text_encoder: {
      clip_type: "qwen_image",
      markers: ["qwen_3_0.6b"],
      strict: true,
      download: {
        filename: "qwen_3_0.6b_base.safetensors",
        url: "https://example.invalid/qwen_3_0.6b_base.safetensors",
        category: "text_encoders",
        size: "1.2 GB",
        sha256: null,
      },
    },
    vae: {
      basenames: ["qwen_image_vae.safetensors"],
      markers: ["qwen_image_vae"],
      strict: true,
      download: {
        filename: "qwen_image_vae.safetensors",
        url: "https://example.invalid/qwen_image_vae.safetensors",
        category: "vae",
        size: "250 MB",
        sha256: null,
      },
    },
    model_slots: [
      {
        key: "aux_adapter",
        label: "Aux Adapter",
        category: "model_patches",
        markers: ["anima_aux"],
        strict: true,
        download: {
          filename: "anima_aux_fp16.safetensors",
          url: "https://example.invalid/anima_aux_fp16.safetensors",
          category: "model_patches",
          size: "400 MB",
          sha256: null,
        },
      },
    ],
    core_nodes: [],
    min_comfyui: null,
    int8_fast_model_type: null,
    modes: [],
    negative_prompt: true,
    resolution_multiple: 16,
    controlnet: true,
  },
  {
    id: "sd3",
    label: "SD3.5",
    families: [
      {
        family: "sd3",
        label: "SD3.5",
        turbo: false,
        sampling: null,
        recommended: [],
        text_encoder: null,
        vae: null,
        manual_sigmas: null,
      },
    ],
    split_only: false,
    prompt_style: "natural",
    tensor_architecture: null,
    text_encoder: null,
    vae: {
      basenames: ["sd3_vae.safetensors"],
      markers: ["sd3"],
      strict: true,
      download: null,
    },
    model_slots: [],
    core_nodes: [],
    min_comfyui: null,
    int8_fast_model_type: null,
    modes: [],
    negative_prompt: true,
    resolution_multiple: 64,
    controlnet: true,
  },
];

function baseCtx(overrides: Partial<GenerateBlockerContext> = {}): GenerateBlockerContext {
  return {
    mode: "txt2img",
    isNovelAi: false,
    isComfyPartner: false,
    novelAiApiKeyConfigured: false,
    connected: true,
    useSplitModel: false,
    checkpoint: "sdxl_base.safetensors",
    diffusionModel: "",
    modelFamily: "sdxl",
    clipModel: "",
    vae: "",
    splitVaeFromModelFile: false,
    architectureFiles: {},
    inputImage: null,
    editReferenceImages: [],
    isCanvasMode: false,
    isPaused: false,
    pausedEditArmed: false,
    loras: [],
    cfg: 7.0,
    architectures: SAMPLE_ARCHS,
    ...overrides,
  };
}

test("evaluateGenerateBlockers reports no blockers for ready local generation", () => {
  const report = evaluateGenerateBlockers(baseCtx());
  assert.deepEqual(report.blockers, []);
  assert.deepEqual(report.warnings, []);
});

test("evaluateGenerateBlockers flags disconnected ComfyUI unless NovelAI or ComfyPartner", () => {
  const local = evaluateGenerateBlockers(baseCtx({ connected: false }));
  assert.deepEqual(local.blockers.map((b) => b.id), ["comfyui_disconnected"]);

  const nai = evaluateGenerateBlockers(
    baseCtx({ connected: false, isNovelAi: true, novelAiApiKeyConfigured: true }),
  );
  assert.deepEqual(nai.blockers, []);

  const partner = evaluateGenerateBlockers(
    baseCtx({ connected: false, isComfyPartner: true }),
  );
  assert.deepEqual(partner.blockers, []);
});

test("evaluateGenerateBlockers flags missing NovelAI key in NovelAI mode", () => {
  const report = evaluateGenerateBlockers(
    baseCtx({ isNovelAi: true, novelAiApiKeyConfigured: false, connected: false }),
  );
  assert.deepEqual(report.blockers.map((b) => b.id), ["missing_novelai_key"]);
});

test("evaluateGenerateBlockers flags missing model based on split-model mode", () => {
  const ckptMissing = evaluateGenerateBlockers(baseCtx({ checkpoint: "" }));
  assert.deepEqual(ckptMissing.blockers.map((b) => b.id), ["no_model"]);

  const splitReady = evaluateGenerateBlockers(
    baseCtx({
      useSplitModel: true,
      checkpoint: "",
      diffusionModel: "anima-preview.safetensors",
      modelFamily: "anima",
      clipModel: "qwen_3_0.6b_base.safetensors",
      vae: "qwen_image_vae.safetensors",
      architectureFiles: { aux_adapter: "anima_aux_fp16.safetensors" },
    }),
  );
  assert.deepEqual(splitReady.blockers, []);
});

test("evaluateGenerateBlockers flags strict encoder, strict VAE, and strict slots with download specs", () => {
  const report = evaluateGenerateBlockers(
    baseCtx({
      useSplitModel: true,
      checkpoint: "",
      diffusionModel: "anima-preview.safetensors",
      modelFamily: "anima",
      clipModel: "t5xxl_fp8.safetensors",
      vae: "",
      architectureFiles: {},
    }),
  );
  assert.deepEqual(
    report.blockers.map((b) => b.id),
    ["missing_strict_encoder", "missing_strict_vae", "missing_required_slot"],
  );
  assert.equal(report.blockers[0]?.download?.filename, "qwen_3_0.6b_base.safetensors");
  assert.equal(report.blockers[1]?.download?.filename, "qwen_image_vae.safetensors");
  assert.equal(report.blockers[2]?.slotKey, "aux_adapter");
});

test("evaluateGenerateBlockers respects baked VAE on full checkpoints and splitVaeFromModelFile", () => {
  const fullCkpt = evaluateGenerateBlockers(
    baseCtx({ modelFamily: "sd3", checkpoint: "sd3.5_medium_incl_clips.safetensors", vae: "" }),
  );
  assert.deepEqual(fullCkpt.blockers, []);

  const splitBaked = evaluateGenerateBlockers(
    baseCtx({
      useSplitModel: true,
      checkpoint: "sd3.5_large.safetensors",
      modelFamily: "sd3",
      vae: "",
      splitVaeFromModelFile: true,
    }),
  );
  assert.deepEqual(splitBaked.blockers, []);

  const wrongExplicitVae = evaluateGenerateBlockers(
    baseCtx({ modelFamily: "sd3", vae: "sdxl_vae.safetensors" }),
  );
  assert.deepEqual(wrongExplicitVae.blockers.map((b) => b.id), ["missing_strict_vae"]);
});

test("evaluateGenerateBlockers checks input images without false positives on canvas or paused edits", () => {
  const missingImg2img = evaluateGenerateBlockers(baseCtx({ mode: "img2img", inputImage: null }));
  assert.deepEqual(missingImg2img.blockers.map((b) => b.id), ["missing_input_image"]);

  const canvasInpaint = evaluateGenerateBlockers(
    baseCtx({ mode: "inpainting", inputImage: null, isCanvasMode: true }),
  );
  assert.deepEqual(canvasInpaint.blockers, []);

  const pausedEdit = evaluateGenerateBlockers(
    baseCtx({ mode: "inpainting", inputImage: null, pausedEditArmed: true }),
  );
  assert.deepEqual(pausedEdit.blockers, []);

  const missingEditRef = evaluateGenerateBlockers(
    baseCtx({ mode: "image_edit", editReferenceImages: [null, null] }),
  );
  assert.deepEqual(missingEditRef.blockers.map((b) => b.id), ["missing_input_image"]);

  const hasEditRef = evaluateGenerateBlockers(
    baseCtx({ mode: "image_edit", editReferenceImages: ["ref1.png", null] }),
  );
  assert.deepEqual(hasEditRef.blockers, []);
});

test("evaluateGenerateBlockers detects turbo/lightning LoRA with high CFG and suggests 1.0 CFG", () => {
  const turbo = evaluateGenerateBlockers(
    baseCtx({
      cfg: 7.0,
      loras: [{ name: "z_image_turbo_lora.safetensors", enabled: true, strength_model: 1.0 }],
    }),
  );
  assert.equal(turbo.warnings.length, 1);
  assert.equal(turbo.warnings[0]?.recommendedCfg, 1.0);
  assert.equal(turbo.warnings[0]?.recommendedSteps, 8);

  const lightning = evaluateGenerateBlockers(
    baseCtx({
      cfg: 5.0,
      loras: [{ name: "sdxl-lightning-4step-v1.safetensors", enabled: true, strength_model: 1.0 }],
    }),
  );
  assert.equal(lightning.warnings[0]?.recommendedSteps, 4);

  const disabledOrLowCfg = evaluateGenerateBlockers(
    baseCtx({
      cfg: 1.0,
      loras: [{ name: "sdxl-lightning-4step-v1.safetensors", enabled: true }],
    }),
  );
  assert.equal(disabledOrLowCfg.warnings.length, 0);

  const disabledLora = evaluateGenerateBlockers(
    baseCtx({
      cfg: 7.0,
      loras: [{ name: "sdxl-lightning-4step-v1.safetensors", enabled: false }],
    }),
  );
  assert.equal(disabledLora.warnings.length, 0);
});
