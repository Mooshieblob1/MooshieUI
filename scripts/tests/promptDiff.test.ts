import test from "node:test";
import assert from "node:assert/strict";
import { computePromptDiff } from "../../src/lib/utils/promptDiff.js";

test("computePromptDiff uses tag-clause mode when prompts contain commas", () => {
  const res = computePromptDiff(
    "1girl, solo, blue hair, smile, school uniform",
    "1girl, solo, silver hair, red eyes, smile, school uniform",
  );
  assert.equal(res.mode, "tags");
  assert.equal(res.changed, true);
  assert.equal(res.removedCount, 1);
  assert.equal(res.addedCount, 2);
  assert.deepEqual(res.tokens, [
    { kind: "same", text: "1girl" },
    { kind: "same", text: "solo" },
    { kind: "remove", text: "blue hair" },
    { kind: "add", text: "silver hair" },
    { kind: "add", text: "red eyes" },
    { kind: "same", text: "smile" },
    { kind: "same", text: "school uniform" },
  ]);
});

test("computePromptDiff uses word mode for prose prompts without commas", () => {
  const res = computePromptDiff(
    "a lone knight standing under rain",
    "a lone silver knight walking under warm lantern light",
  );
  assert.equal(res.mode, "words");
  assert.equal(res.changed, true);
  const removed = res.tokens.filter((t) => t.kind === "remove").map((t) => t.text);
  const added = res.tokens.filter((t) => t.kind === "add").map((t) => t.text);
  const same = res.tokens.filter((t) => t.kind === "same").map((t) => t.text);
  assert.deepEqual(removed, ["standing", "rain"]);
  assert.deepEqual(added, ["silver", "walking", "warm", "lantern", "light"]);
  assert.deepEqual(same, ["a", "lone", "knight", "under"]);
});

test("computePromptDiff handles identical and empty prompts", () => {
  const identical = computePromptDiff("1girl, smile", "1girl,  smile, ");
  assert.equal(identical.changed, false);
  assert.equal(identical.addedCount, 0);
  assert.equal(identical.removedCount, 0);
  assert.deepEqual(identical.tokens, [
    { kind: "same", text: "1girl" },
    { kind: "same", text: "smile" },
  ]);

  const emptyBoth = computePromptDiff("", "   ");
  assert.equal(emptyBoth.changed, false);
  assert.deepEqual(emptyBoth.tokens, []);

  const fromEmpty = computePromptDiff("", "sunrise over hills");
  assert.equal(fromEmpty.addedCount, 3);
  assert.equal(fromEmpty.removedCount, 0);
});
