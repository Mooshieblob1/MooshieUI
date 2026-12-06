import assert from "node:assert/strict";
import test from "node:test";

import type { ArchitectureSpec } from "../../src/lib/utils/architectures.js";
import {
  DISMISSED_MISPLACED_MODELS_KEY,
  dismissMisplacedModel,
  isAllInOneCheckpointFilename,
  isMisplacedModelDismissed,
  isSplitOnlyModelInCheckpoints,
  loadDismissedMisplacedModels,
} from "../../src/lib/utils/misplacedModel.js";

function makeArch(id: string, family: string, splitOnly: boolean): ArchitectureSpec {
  return {
    id,
    label: id,
    families: [
      {
        family,
        label: family,
        turbo: false,
        sampling: null,
        recommended: [],
        text_encoder: null,
        vae: null,
        manual_sigmas: null,
      },
    ],
    split_only: splitOnly,
    prompt_style: "natural",
    tensor_architecture: null,
    text_encoder: null,
    vae: null,
    model_slots: [],
    core_nodes: [],
    min_comfyui: null,
    int8_fast_model_type: null,
    modes: [],
    negative_prompt: true,
    resolution_multiple: 8,
    controlnet: false,
  };
}

function createMemoryStorage() {
  const map = new Map<string, string>();
  return {
    getItem(key: string) {
      return map.get(key) ?? null;
    },
    setItem(key: string, value: string) {
      map.set(key, value);
    },
  };
}

test("isSplitOnlyModelInCheckpoints returns false when split mode active or checkpoint empty", () => {
  assert.equal(isSplitOnlyModelInCheckpoints("", false, "anima", []), false);
  assert.equal(isSplitOnlyModelInCheckpoints("   ", false, "anima", []), false);
  assert.equal(isSplitOnlyModelInCheckpoints("anima-base.safetensors", true, "anima", []), false);
  assert.equal(isSplitOnlyModelInCheckpoints("model.safetensors", false, "unknown", []), false);
  assert.equal(isSplitOnlyModelInCheckpoints("model.safetensors", false, null, []), false);
});

test("isSplitOnlyModelInCheckpoints detects legacy split-only families and ignores non-split families", () => {
  const legacySplitOnly = [
    "anima",
    "zit",
    "zib",
    "flux1d",
    "flux1s",
    "flux1krea",
    "flux2d",
    "flux3klein",
    "flux3kleinbase",
    "qwen",
    "qwen_edit",
    "qwen_edit_plus",
    "krea2",
    "ideogram4",
  ];
  for (const family of legacySplitOnly) {
    assert.equal(
      isSplitOnlyModelInCheckpoints("some-model.safetensors", false, family, []),
      true,
      `expected ${family} to be split-only`,
    );
  }
  for (const fullFamily of ["sdxl", "illustrious", "pony", "sd15", "mugen"]) {
    assert.equal(
      isSplitOnlyModelInCheckpoints("some-ckpt.safetensors", false, fullFamily, []),
      false,
      `expected ${fullFamily} not to be split-only`,
    );
  }
});

test("isSplitOnlyModelInCheckpoints checks architectures registry split_only flag", () => {
  const registry = [
    makeArch("ming_image", "mingimage", true),
    makeArch("sd3", "sd3", false),
    makeArch("anima_override", "anima", false),
  ];

  assert.equal(isSplitOnlyModelInCheckpoints("ming.safetensors", false, "mingimage", registry), true);
  assert.equal(isSplitOnlyModelInCheckpoints("sd3.safetensors", false, "sd3", registry), false);
  assert.equal(isSplitOnlyModelInCheckpoints("anima_custom.safetensors", false, "anima", registry), false);
});

test("isSplitOnlyModelInCheckpoints excludes all-in-one checkpoint filenames", () => {
  const aioNames = [
    "anima-aio.safetensors",
    "flux1_all_in_one_fp8.safetensors",
    "qwen-all-in-one-v2.safetensors",
    "sub/zimage_AIO_bf16.safetensors",
    "allinone-flux.safetensors",
  ];
  for (const name of aioNames) {
    assert.equal(isAllInOneCheckpointFilename(name), true, name);
    assert.equal(isSplitOnlyModelInCheckpoints(name, false, "anima", []), false, name);
  }

  // Words that merely contain 'aio' inside another token are not excluded.
  assert.equal(isAllInOneCheckpointFilename("kaio_anima_v1.safetensors"), false);
  assert.equal(isSplitOnlyModelInCheckpoints("kaio_anima_v1.safetensors", false, "anima", []), true);
});

test("misplaced model dismissal persists per model under expected localStorage key", () => {
  const storage = createMemoryStorage();
  assert.equal(loadDismissedMisplacedModels(storage).size, 0);
  assert.equal(isMisplacedModelDismissed("anima.gguf", storage), false);

  const updated = dismissMisplacedModel("anima.gguf", storage);
  assert.equal(updated.has("anima.gguf"), true);
  assert.equal(isMisplacedModelDismissed("anima.gguf", storage), true);
  assert.equal(isMisplacedModelDismissed("flux1d.gguf", storage), false);

  const raw = storage.getItem(DISMISSED_MISPLACED_MODELS_KEY);
  assert.ok(raw);
  assert.deepEqual(JSON.parse(raw), ["anima.gguf"]);

  // Corrupted storage falls back safely to empty set.
  storage.setItem(DISMISSED_MISPLACED_MODELS_KEY, "{not-json");
  assert.equal(loadDismissedMisplacedModels(storage).size, 0);
});
