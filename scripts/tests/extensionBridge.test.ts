import assert from "node:assert/strict";
import test from "node:test";
import {
  appendPromptText,
  formatPairingJson,
  mergeBooruTags,
  sanitizeExtensionImageTarget,
  sourceHostLabel,
} from "../../src/lib/utils/extensionBridgeLogic.ts";

test("sanitizeExtensionImageTarget accepts known targets regardless of case/whitespace", () => {
  assert.equal(sanitizeExtensionImageTarget("picker"), "picker");
  assert.equal(sanitizeExtensionImageTarget("  Img2Img "), "img2img");
  assert.equal(sanitizeExtensionImageTarget("VIDEO_FIRST_FRAME"), "video_first_frame");
  assert.equal(sanitizeExtensionImageTarget("model3d"), "model3d");
  assert.equal(sanitizeExtensionImageTarget("unknown_target"), null);
  assert.equal(sanitizeExtensionImageTarget(""), null);
});

test("appendPromptText appends cleanly without trailing or duplicate commas", () => {
  assert.equal(appendPromptText("", "1girl, blue hair,"), "1girl, blue hair");
  assert.equal(appendPromptText("1girl, solo,", ", blue eyes, smile"), "1girl, solo, blue eyes, smile");
  assert.equal(appendPromptText("1girl, solo", "   "), "1girl, solo");
});

test("mergeBooruTags normalizes underscores and deduplicates case-insensitively", () => {
  assert.equal(
    mergeBooruTags("1girl, Blue Eyes, solo", ["blue_eyes", "long_hair", "SOLO", "smile"]),
    "1girl, Blue Eyes, solo, long hair, smile",
  );
  assert.equal(mergeBooruTags("", ["  white_hair ", "red_eyes", "white hair"]), "white hair, red eyes");
  assert.equal(mergeBooruTags("scenery", []), "scenery");
});

test("formatPairingJson serializes URL and token", () => {
  const parsed = JSON.parse(formatPairingJson("http://127.0.0.1:3220", "tok-123"));
  assert.deepEqual(parsed, { url: "http://127.0.0.1:3220", token: "tok-123" });
});

test("sourceHostLabel extracts http/https hostnames and rejects unsafe schemes", () => {
  assert.equal(sourceHostLabel("https://civitai.red/models/123"), "civitai.red");
  assert.equal(sourceHostLabel("http://127.0.0.1:8188/view"), "127.0.0.1");
  assert.equal(sourceHostLabel("javascript:alert(1)"), null);
  assert.equal(sourceHostLabel("not a url"), null);
  assert.equal(sourceHostLabel(null), null);
});
