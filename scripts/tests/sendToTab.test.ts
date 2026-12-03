import assert from "node:assert/strict";
import test from "node:test";
import {
  formatTabTargetLabel,
  listOtherTabTargets,
  targetModeForTab,
} from "../../src/lib/utils/sendToTab.ts";

test("targetModeForTab preserves inpainting and outpainting and maps others to img2img", () => {
  assert.equal(targetModeForTab("inpainting"), "inpainting");
  assert.equal(targetModeForTab("outpainting"), "outpainting");
  assert.equal(targetModeForTab("txt2img"), "img2img");
  assert.equal(targetModeForTab("img2img"), "img2img");
  assert.equal(targetModeForTab("image_edit"), "img2img");
  assert.equal(targetModeForTab("video"), "img2img");
});

test("listOtherTabTargets excludes active tab and preserves 1-based strip index", () => {
  const tabs = [
    { id: "t1", name: "Base", prompt: "1girl", mode: "txt2img" },
    { id: "t2", name: "", prompt: "artist:foo, portrait", mode: "img2img" },
    { id: "t3", name: "Fix", prompt: "", mode: "inpainting" },
  ];
  const targets = listOtherTabTargets(tabs, "t1", (t) => ({
    name: t.name,
    prompt: t.prompt,
    mode: t.mode,
  }));
  assert.deepEqual(targets, [
    { id: "t2", index: 2, name: "", prompt: "artist:foo, portrait", mode: "img2img" },
    { id: "t3", index: 3, name: "Fix", prompt: "", mode: "inpainting" },
  ]);

  const middleActive = listOtherTabTargets(tabs, "t2", (t) => ({
    name: t.name,
    prompt: t.prompt,
    mode: t.mode,
  }));
  assert.deepEqual(
    middleActive.map((t) => [t.id, t.index, t.mode]),
    [
      ["t1", 1, "img2img"],
      ["t3", 3, "inpainting"],
    ],
  );
});

test("formatTabTargetLabel prefers profile name, truncates long prompts, and handles empty prompts", () => {
  assert.equal(
    formatTabTargetLabel({ index: 2, name: "Medium I2I", prompt: "ignored" }, "Empty prompt"),
    "2. Medium I2I",
  );
  assert.equal(
    formatTabTargetLabel({ index: 3, name: "   ", prompt: "   " }, "Empty prompt"),
    "3. Empty prompt",
  );
  assert.equal(
    formatTabTargetLabel({ index: 1, name: "", prompt: "  1girl,   blue eyes  " }, "Empty prompt"),
    "1. 1girl, blue eyes",
  );
  const longLabel = formatTabTargetLabel(
    { index: 4, name: "", prompt: "1girl, solo, very long artist mix tag list that keeps going" },
    "Empty prompt",
    20,
  );
  assert.equal(longLabel, "4. 1girl, solo, very...");
});
