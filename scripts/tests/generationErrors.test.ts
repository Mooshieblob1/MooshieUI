import assert from "node:assert/strict";
import test from "node:test";
import { classifyGenerationError } from "../../src/lib/utils/generationErrors.ts";

test("classifyGenerationError surfaces structured ComfyUI API error message", () => {
  const err =
    'API error (400): {"error":{"type":"invalid_prompt","message":"Prompt outputs failed validation"},"node_errors":{}}';
  const res = classifyGenerationError(err);
  assert.equal(res.messageKey, "generation.toast.failed_detail");
  assert.deepEqual(res.params, { message: "Prompt outputs failed validation" });
});

test("classifyGenerationError surfaces plain string error JSON from remote proxy", () => {
  const err =
    'API error (502): {"error": "Colab wake failed: All Colab GPU allocations failed (G4: HTTP 503 Service Unavailable)"}';
  const res = classifyGenerationError(err);
  assert.equal(res.messageKey, "generation.toast.failed_detail");
  assert.deepEqual(res.params, {
    message: "Colab wake failed: All Colab GPU allocations failed (G4: HTTP 503 Service Unavailable)",
  });
});

test("classifyGenerationError prioritizes node_errors details over top-level message", () => {
  const err =
    'API error (400): {"error":{"message":"Validation failed"},"node_errors":{"4":{"errors":[{"message":"Value not in list","details":"ckpt_name: missing_model.safetensors not in []"}]}}}';
  const res = classifyGenerationError(err);
  assert.equal(res.messageKey, "generation.error.model_not_found");
  assert.deepEqual(res.params, { model: "missing_model.safetensors" });
});

test("classifyGenerationError identifies legacy INT8 missing-format quantization errors", () => {
  const res = classifyGenerationError(
    "Unknown quantization format for layer double_blocks.0.img_attn.qkv",
  );
  assert.equal(res.messageKey, "generation.error.legacy_int8_quant");
});
