import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  clampOutpaintFeather,
  clampOutpaintPadding,
  computeOutpaintDimensions,
  computeOutpaintMaskValue,
  computeOutpaintPaddingForAspect,
  hasOutpaintPadding,
} from "../../src/lib/utils/outpaintCanvas.ts";

describe("outpaintCanvas helpers", () => {
  it("clamps padding and feather within supported bounds", () => {
    assert.equal(clampOutpaintPadding(-32), 0);
    assert.equal(clampOutpaintPadding(128.4), 128);
    assert.equal(clampOutpaintPadding(9999), 2048);
    assert.equal(clampOutpaintFeather(-5), 0);
    assert.equal(clampOutpaintFeather(40.6), 41);
    assert.equal(clampOutpaintFeather(1000), 512);
  });

  it("computes expanded canvas geometry and source offsets", () => {
    const pad = { top: 64, bottom: 128, left: 256, right: 0, feather: 40 };
    const geom = computeOutpaintDimensions(800, 600, pad);
    assert.equal(geom.width, 1056);
    assert.equal(geom.height, 792);
    assert.equal(geom.srcX, 256);
    assert.equal(geom.srcY, 64);
    assert.equal(geom.hasPadding, true);
    assert.equal(hasOutpaintPadding({ top: 0, bottom: 0, left: 0, right: 0, feather: 40 }), false);
  });

  it("feathers mask inward only along padded sides", () => {
    const pad = { top: 0, bottom: 0, left: 128, right: 0, feather: 40 };
    const geom = computeOutpaintDimensions(512, 512, pad);
    // Padded left margin is fully masked (255)
    assert.equal(computeOutpaintMaskValue(10, 200, geom, pad), 255);
    // Just inside padded left boundary is heavily masked
    assert.equal(computeOutpaintMaskValue(128, 200, geom, pad), 255);
    // Halfway through 40px feather band is ~128
    assert.equal(computeOutpaintMaskValue(148, 200, geom, pad), 128);
    // Center is preserved (0)
    assert.equal(computeOutpaintMaskValue(300, 200, geom, pad), 0);
    // Unpadded top and right edges stay preserved (0)
    assert.equal(computeOutpaintMaskValue(300, 0, geom, pad), 0);
    assert.equal(computeOutpaintMaskValue(geom.width - 1, 200, geom, pad), 0);
  });

  it("computes distortion-free padding for wider, taller, and matching target aspects", () => {
    // 1216x832 padded to 3440:1440 ultrawide -> horizontal padding only, exact target ratio.
    const wide = computeOutpaintPaddingForAspect(1216, 832, 3440, 1440);
    assert.equal(wide.top, 0);
    assert.equal(wide.bottom, 0);
    const wideGeom = computeOutpaintDimensions(1216, 832, { ...wide, feather: 40 });
    assert.ok(Math.abs(wideGeom.width / wideGeom.height - 3440 / 1440) < 0.01);

    // 1216x832 padded to 9:16 portrait -> vertical padding only, exact target ratio.
    const tall = computeOutpaintPaddingForAspect(1216, 832, 9, 16);
    assert.equal(tall.left, 0);
    assert.equal(tall.right, 0);
    const tallGeom = computeOutpaintDimensions(1216, 832, { ...tall, feather: 40 });
    assert.ok(Math.abs(tallGeom.width / tallGeom.height - 9 / 16) < 0.01);

    // Same-ratio chip (1:1 on 1024x1024) expands evenly around all sides without distortion.
    const sameChip = computeOutpaintPaddingForAspect(1024, 1024, 1, 1);
    assert.equal(sameChip.left, 128);
    assert.equal(sameChip.right, 128);
    assert.equal(sameChip.top, 128);
    assert.equal(sameChip.bottom, 128);

    // Explicit larger same-ratio target grows to requested size.
    const largerSame = computeOutpaintPaddingForAspect(1024, 1024, 2048, 2048);
    const largerGeom = computeOutpaintDimensions(1024, 1024, { ...largerSame, feather: 40 });
    assert.equal(largerGeom.width, 2048);
    assert.equal(largerGeom.height, 2048);
  });
});
