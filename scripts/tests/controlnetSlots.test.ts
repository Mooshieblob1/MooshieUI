import assert from "node:assert/strict";
import test from "node:test";
import {
  MAX_CONTROLNET_SLOTS,
  countEnabledControlNetSlots,
  createControlNetSlot,
  normalizeControlNetSlots,
  serializeControlNetSlots,
  toActiveControlNetPayloads,
} from "../../src/lib/utils/controlnetSlots.ts";

test("normalizeControlNetSlots falls back to legacy controlnet fields", () => {
  const slots = normalizeControlNetSlots(undefined, {
    enabled: true,
    mode: "custom",
    preset: null,
    model: "control_canny.safetensors",
    preprocessor: "CannyEdgePreprocessor",
    strength: 0.85,
    startPercent: 0.1,
    endPercent: 0.9,
  });

  assert.equal(slots.length, 1);
  assert.equal(slots[0].enabled, true);
  assert.equal(slots[0].mode, "custom");
  assert.equal(slots[0].model, "control_canny.safetensors");
  assert.equal(slots[0].preprocessor, "CannyEdgePreprocessor");
  assert.equal(slots[0].image, null);
  assert.equal(slots[0].strength, 0.85);
  assert.equal(slots[0].startPercent, 0.1);
  assert.equal(slots[0].endPercent, 0.9);
});

test("normalizeControlNetSlots caps at MAX_CONTROLNET_SLOTS and clamps ranges", () => {
  const raw = Array.from({ length: 6 }, (_, i) => ({
    enabled: i % 2 === 0,
    mode: i === 1 ? "custom" : "preset",
    preset: i === 1 ? null : "depth",
    model: `m${i}.safetensors`,
    preprocessor: null,
    strength: i === 0 ? 99 : -5,
    startPercent: i === 0 ? -1 : 0.2,
    endPercent: i === 0 ? 4 : 0.8,
  }));

  const slots = normalizeControlNetSlots(raw);
  assert.equal(slots.length, MAX_CONTROLNET_SLOTS);
  assert.equal(slots[0].strength, 4);
  assert.equal(slots[0].startPercent, 0);
  assert.equal(slots[0].endPercent, 1);
  assert.equal(slots[1].strength, 0);
  assert.equal(slots[1].mode, "custom");
});

test("toActiveControlNetPayloads emits enabled layers only and drops preset in custom mode", () => {
  const slots = [
    createControlNetSlot({
      enabled: true,
      mode: "preset",
      preset: "depth",
      model: "depth.safetensors",
      preprocessor: "DepthAnythingV2Preprocessor",
      image: "a.png",
      strength: 0.9,
    }),
    createControlNetSlot({
      enabled: false,
      mode: "custom",
      preset: "canny",
      model: "off.safetensors",
      image: "off.png",
    }),
    createControlNetSlot({
      enabled: true,
      mode: "custom",
      preset: "canny",
      model: "canny.safetensors",
      preprocessor: null,
      image: "b.png",
      strength: 1.5,
    }),
  ];

  assert.equal(countEnabledControlNetSlots(slots), 2);
  const payloads = toActiveControlNetPayloads(slots);
  assert.equal(payloads.length, 2);
  assert.equal(payloads[0].preset, "depth");
  assert.equal(payloads[0].image, "a.png");
  assert.equal(payloads[1].preset, null);
  assert.equal(payloads[1].controlnet_model, "canny.safetensors");
  assert.equal(payloads[1].strength, 1.5);

  const persisted = serializeControlNetSlots(slots);
  assert.equal(persisted.length, 3);
  assert.equal("image" in persisted[0], false);
});
