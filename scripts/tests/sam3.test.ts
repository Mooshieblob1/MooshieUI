import assert from "node:assert/strict";
import test from "node:test";
import {
  SAM3_MODEL_SPEC,
  hasSam3Checkpoint,
  maskBoundarySegments,
  parseHexRgb,
} from "../../src/lib/utils/sam3.js";

test("SAM3_MODEL_SPEC pins expected Comfy-Org checkpoint metadata", () => {
  assert.equal(SAM3_MODEL_SPEC.filename, "sam3.1_multiplex_fp16.safetensors");
  assert.equal(SAM3_MODEL_SPEC.category, "checkpoints");
  assert.equal(
    SAM3_MODEL_SPEC.sha256,
    "9ba99c92703c2e8b4f47de2d34a539bb8e18923049e238b780d70dbe6368eb03",
  );
  assert.ok(SAM3_MODEL_SPEC.url.startsWith("https://huggingface.co/Comfy-Org/sam3.1/"));
});

test("hasSam3Checkpoint matches bare and subfolder checkpoint paths case-insensitively", () => {
  assert.equal(hasSam3Checkpoint([]), false);
  assert.equal(hasSam3Checkpoint(["sd_xl_base_1.0.safetensors"]), false);
  assert.equal(hasSam3Checkpoint(["sam3.1_multiplex_fp16.safetensors"]), true);
  assert.equal(hasSam3Checkpoint(["sam3/SAM3.1_MULTIPLEX_FP16.SAFETENSORS"]), true);
  assert.equal(hasSam3Checkpoint(["sam3\\sam3.1_multiplex_fp16.safetensors"]), true);
});

test("parseHexRgb parses 6-digit, 3-digit, and falls back cleanly", () => {
  assert.deepEqual(parseHexRgb("#38bdf8"), { r: 56, g: 189, b: 248 });
  assert.deepEqual(parseHexRgb("#0f8"), { r: 0, g: 255, b: 136 });
  assert.deepEqual(parseHexRgb("invalid"), { r: 255, g: 51, b: 51 });
});

test("maskBoundarySegments extracts coalesced outer perimeter and inner hole edges", () => {
  // 3x3 square with hollow center (donut):
  // 1 1 1
  // 1 0 1
  // 1 1 1
  const segments = maskBoundarySegments(
    (x, y) => !(x === 1 && y === 1),
    3,
    3,
  );
  assert.ok(segments.some((s) => s.x1 === 0 && s.y1 === 0 && s.x2 === 3 && s.y2 === 0));
  assert.ok(segments.some((s) => s.x1 === 0 && s.y1 === 3 && s.x2 === 3 && s.y2 === 3));
  assert.ok(segments.some((s) => s.x1 === 1 && s.y1 === 1 && s.x2 === 2 && s.y2 === 1));
  assert.ok(segments.some((s) => s.x1 === 1 && s.y1 === 2 && s.x2 === 2 && s.y2 === 2));
});
