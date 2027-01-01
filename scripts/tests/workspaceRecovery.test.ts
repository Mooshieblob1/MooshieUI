import assert from "node:assert/strict";
import test from "node:test";
import {
  RECOVERY_MAX_AGE_MS,
  RECOVERY_MAX_BYTES,
  RECOVERY_SCHEMA_VERSION,
  estimateRecordBytes,
  exceedsRecoveryBudget,
  formatRecoveryAge,
  hasRecoverableCanvasContent,
  isRecoveryFresh,
  sanitizeCanvasRecoveryMeta,
  sanitizeEditorRecoveryMeta,
} from "../../src/lib/utils/workspaceRecoveryLogic.ts";

test("isRecoveryFresh accepts timestamps within maxAgeMs and rejects expired or invalid ones", () => {
  const now = 1_700_000_000_000;
  assert.equal(isRecoveryFresh(now, now), true);
  assert.equal(isRecoveryFresh(now - RECOVERY_MAX_AGE_MS, now), true);
  assert.equal(isRecoveryFresh(now - RECOVERY_MAX_AGE_MS - 1, now), false);
  assert.equal(isRecoveryFresh(0, now), false);
  assert.equal(isRecoveryFresh(-500, now), false);
  assert.equal(isRecoveryFresh(Number.NaN, now), false);
  assert.equal(isRecoveryFresh(now + 120_000, now), false);
});

test("estimateRecordBytes and exceedsRecoveryBudget ignore null entries and enforce cap", () => {
  assert.equal(estimateRecordBytes([null, undefined, { size: 1024 }, { size: 2048 }]), 3072);
  assert.equal(exceedsRecoveryBudget([{ size: RECOVERY_MAX_BYTES }]), false);
  assert.equal(exceedsRecoveryBudget([{ size: RECOVERY_MAX_BYTES }, { size: 1 }]), true);
  assert.equal(exceedsRecoveryBudget([{ size: 50 }, { size: 51 }], 100), true);
});

test("formatRecoveryAge formats just_now, minutes, hours, and days", () => {
  const now = 1_700_000_000_000;
  assert.deepEqual(formatRecoveryAge(now - 30_000, now), { unit: "just_now", count: 0 });
  assert.deepEqual(formatRecoveryAge(now - 5 * 60_000, now), { unit: "minutes", count: 5 });
  assert.deepEqual(formatRecoveryAge(now - 3 * 3_600_000, now), { unit: "hours", count: 3 });
  assert.deepEqual(formatRecoveryAge(now - 2 * 86_400_000, now), { unit: "days", count: 2 });
});

test("sanitizeEditorRecoveryMeta validates layers, text, guide flag, adjustments, and controlnetReturn", () => {
  const valid = sanitizeEditorRecoveryMeta({
    version: RECOVERY_SCHEMA_VERSION,
    savedAt: 1_700_000_000_000,
    name: "depth_edit.png",
    docW: 1024,
    docH: 1024,
    activeId: 2,
    adjustments: { brightness: 15, hue: 400, bogus: 99 },
    ops: [
      { op: "brush", n: 4 },
      { op: "crop", w: 512, h: 512 },
      { op: "invalid", n: 1 },
    ],
    sourceMetadata: { seed: "42", bad: 123 },
    editedFrom: "img_001.png",
    generationMode: "txt2img",
    controlnetReturn: { slotId: "cn_1", label: "depth" },
    layers: [
      {
        id: 1,
        name: "Background",
        visible: true,
        opacity: 150,
        blend: "multiply",
        maskOn: true,
        hasMask: true,
        text: null,
      },
      {
        id: 2,
        name: "Source Guide",
        visible: true,
        opacity: 35,
        blend: "unknown-mode",
        maskOn: false,
        hasMask: false,
        isGuide: true,
        text: {
          text: "Note",
          font: "sans-serif",
          size: 48,
          bold: true,
          italic: false,
          color: "#ffffff",
          x: 10,
          y: 20,
        },
      },
    ],
  });

  assert.ok(valid);
  assert.equal(valid.layers.length, 2);
  assert.equal(valid.layers[0].opacity, 100);
  assert.equal(valid.layers[0].blend, "multiply");
  assert.equal(valid.layers[1].blend, "normal");
  assert.equal(valid.layers[1].isGuide, true);
  assert.equal(valid.layers[1].text?.text, "Note");
  assert.equal(valid.adjustments.brightness, 15);
  assert.equal(valid.adjustments.hue, 180);
  assert.deepEqual(valid.ops, [
    { op: "brush", n: 4 },
    { op: "crop", w: 512, h: 512 },
  ]);
  assert.deepEqual(valid.sourceMetadata, { seed: "42" });
  assert.deepEqual(valid.controlnetReturn, { slotId: "cn_1", label: "depth" });

  assert.equal(sanitizeEditorRecoveryMeta({ version: 2, savedAt: 100, docW: 10, docH: 10, layers: [] }), null);
  assert.equal(sanitizeEditorRecoveryMeta({ version: 1, savedAt: 100, docW: 0, docH: 10, layers: [{ id: 1, name: "a", visible: true, opacity: 100, blend: "normal" }] }), null);
  assert.equal(sanitizeEditorRecoveryMeta({ version: 1, savedAt: 100, docW: 10, docH: 10, layers: [] }), null);
});

test("sanitizeCanvasRecoveryMeta and hasRecoverableCanvasContent guard empty and corrupt payloads", () => {
  const meta = sanitizeCanvasRecoveryMeta({
    version: RECOVERY_SCHEMA_VERSION,
    savedAt: 1_700_000_000_000,
    canvasWidth: 832,
    canvasHeight: 1216,
    mode: "inpainting",
    inpaintDrawMode: "mask",
    activeLayerId: "layer_2",
    uploadedInputName: "base.png",
    hasReferenceImage: true,
    layers: [
      { id: "layer_1", name: "Background", type: "raster", visible: true, opacity: 1, locked: false, order: 0 },
      { id: "layer_2", name: "Inpaint Mask", type: "mask", visible: true, opacity: 0.9, locked: false, order: 1 },
    ],
  });

  assert.ok(meta);
  assert.equal(hasRecoverableCanvasContent(meta, [0, 0]), false);
  assert.equal(hasRecoverableCanvasContent(meta, [0, 4200]), true);
  assert.equal(hasRecoverableCanvasContent(meta, [4200]), false);

  assert.equal(sanitizeCanvasRecoveryMeta(null), null);
  assert.equal(
    sanitizeCanvasRecoveryMeta({
      version: 1,
      savedAt: 1000,
      canvasWidth: 512,
      canvasHeight: 512,
      mode: "inpainting",
      inpaintDrawMode: "invalid",
      layers: [{ id: "l1", name: "Bg", type: "raster", visible: true, opacity: 1, locked: false, order: 0 }],
    }),
    null,
  );
});
