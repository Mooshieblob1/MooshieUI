import test from "node:test";
import assert from "node:assert/strict";
import {
  MODEL_PARAM_MEMORY_LIMIT,
  deleteModelParamSnapshot,
  getModelParamSnapshot,
  modelMemoryKey,
  parseModelParamMemory,
  pruneMissingLoras,
  upsertModelParamSnapshot,
  type ModelParamMemoryMap,
  type ModelParamSnapshot,
} from "../../src/lib/utils/modelParamMemory.js";

function makeSnapshot(overrides: Partial<ModelParamSnapshot> = {}): ModelParamSnapshot {
  return {
    steps: 24,
    cfg: 5.5,
    sampler: "euler_ancestral",
    scheduler: "karras",
    width: 1024,
    height: 1024,
    fluxGuidance: 3.5,
    vpredRescaleCfg: true,
    vpredRescaleCfgMultiplier: 0.7,
    smartGuidance: false,
    nagEnabled: false,
    apgEnabled: false,
    easycacheEnabled: false,
    loras: [],
    updatedAt: 1000,
    ...overrides,
  };
}

test("modelMemoryKey formats checkpoint and diffusion keys cleanly", () => {
  assert.equal(
    modelMemoryKey({ checkpoint: "illustriousXL.safetensors", useSplitModel: false }),
    "cp:illustriousXL.safetensors",
  );
  assert.equal(
    modelMemoryKey({
      checkpoint: "ignored.safetensors",
      useSplitModel: true,
      diffusionModel: "anima-preview3.safetensors",
    }),
    "dm:anima-preview3.safetensors",
  );
  assert.equal(
    modelMemoryKey({ checkpoint: "fallback.safetensors", useSplitModel: true, diffusionModel: null }),
    "cp:fallback.safetensors",
  );
  assert.equal(modelMemoryKey({ checkpoint: "   ", useSplitModel: false }), null);
});

test("parseModelParamMemory rejects corrupt JSON and invalid entries safely", () => {
  assert.deepEqual(parseModelParamMemory(null), {});
  assert.deepEqual(parseModelParamMemory("not-json"), {});
  assert.deepEqual(parseModelParamMemory("[1, 2, 3]"), {});

  const raw = JSON.stringify({
    "cp:good.safetensors": makeSnapshot({
      clipSkip: 2,
      loras: [
        { name: "style.safetensors", strength_model: 0.8, strength_clip: 0.6, enabled: true },
        { name: "", strength_model: 1, strength_clip: 1, enabled: true },
      ],
    }),
    "badkey:missing_prefix": makeSnapshot(),
    "cp:bad_steps.safetensors": makeSnapshot({ steps: 0 }),
    "cp:not_an_object.safetensors": "oops",
  });

  const parsed = parseModelParamMemory(raw);
  assert.deepEqual(Object.keys(parsed), ["cp:good.safetensors"]);
  assert.equal(parsed["cp:good.safetensors"].clipSkip, 2);
  assert.equal(parsed["cp:good.safetensors"].loras.length, 1);
  assert.equal(parsed["cp:good.safetensors"].loras[0].name, "style.safetensors");
});

test("upsertModelParamSnapshot enforces LRU eviction at 200 entries", () => {
  let map: ModelParamMemoryMap = {};
  for (let i = 1; i <= MODEL_PARAM_MEMORY_LIMIT + 5; i++) {
    map = upsertModelParamSnapshot(
      map,
      `cp:model-${i}.safetensors`,
      makeSnapshot({ steps: 20 + (i % 10), updatedAt: i * 100 }),
      MODEL_PARAM_MEMORY_LIMIT,
      i * 100,
    );
  }
  assert.equal(Object.keys(map).length, MODEL_PARAM_MEMORY_LIMIT);
  assert.equal(getModelParamSnapshot(map, "cp:model-1.safetensors"), null);
  assert.equal(getModelParamSnapshot(map, "cp:model-5.safetensors"), null);
  assert.ok(getModelParamSnapshot(map, "cp:model-6.safetensors"));
  assert.ok(getModelParamSnapshot(map, `cp:model-${MODEL_PARAM_MEMORY_LIMIT + 5}.safetensors`));

  // Touching model-6 moves its updatedAt forward so adding another model keeps it alive.
  map = upsertModelParamSnapshot(
    map,
    "cp:model-6.safetensors",
    makeSnapshot({ updatedAt: 999_999 }),
    MODEL_PARAM_MEMORY_LIMIT,
    999_999,
  );
  map = upsertModelParamSnapshot(
    map,
    "cp:model-new.safetensors",
    makeSnapshot({ updatedAt: 999_000 }),
    MODEL_PARAM_MEMORY_LIMIT,
    999_000,
  );
  assert.ok(getModelParamSnapshot(map, "cp:model-6.safetensors"));
  assert.equal(getModelParamSnapshot(map, "cp:model-7.safetensors"), null);
});

test("deleteModelParamSnapshot removes only the specified model", () => {
  let map: ModelParamMemoryMap = {};
  map = upsertModelParamSnapshot(map, "cp:a.safetensors", makeSnapshot({ steps: 20 }));
  map = upsertModelParamSnapshot(map, "dm:b.safetensors", makeSnapshot({ steps: 30 }));
  map = deleteModelParamSnapshot(map, "cp:a.safetensors");
  assert.equal(getModelParamSnapshot(map, "cp:a.safetensors"), null);
  assert.equal(getModelParamSnapshot(map, "dm:b.safetensors")?.steps, 30);
});

test("pruneMissingLoras removes uninstalled LoRAs once model list is loaded", () => {
  const saved = [
    { name: "installed.safetensors", strength_model: 0.7, strength_clip: 0.7, enabled: true },
    { name: "deleted.safetensors", strength_model: 1.0, strength_clip: 1.0, enabled: true },
  ];

  const deferred = pruneMissingLoras(saved, []);
  assert.equal(deferred.loras.length, 2);
  assert.equal(deferred.pruned.length, 0);

  const pruned = pruneMissingLoras(saved, ["installed.safetensors", "other.safetensors"]);
  assert.equal(pruned.loras.length, 1);
  assert.equal(pruned.loras[0].name, "installed.safetensors");
  assert.deepEqual(pruned.pruned, ["deleted.safetensors"]);
});
