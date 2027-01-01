import assert from "node:assert/strict";
import test from "node:test";
import {
  ENHANCE_MAX_PIXELS,
  clampEnhanceNoise,
  clampEnhanceStrength,
  clampMagnitude,
  magnitudeToDenoise,
  resolveEnhanceDenoise,
  resolveEnhanceScaleOptions,
} from "../../src/lib/utils/novelaiEnhance.ts";

test("resolveEnhanceScaleOptions resolves 1x, 1.5x, and Max for standard portrait", () => {
  const opts1x = resolveEnhanceScaleOptions(832, 1216, "1x");
  assert.deepEqual(opts1x.oneXSize, { width: 832, height: 1216 });
  assert.deepEqual(opts1x.midSize, { width: 1280, height: 1856 });
  assert.equal(opts1x.midScaleAvailable, true);
  assert.equal(opts1x.maxScaleAvailable, true);
  assert.equal(opts1x.effectiveChoice, "1x");
  assert.deepEqual(opts1x.targetSize, { width: 832, height: 1216 });

  const optsMid = resolveEnhanceScaleOptions(832, 1216, "1.5x");
  assert.equal(optsMid.effectiveChoice, "1.5x");
  assert.deepEqual(optsMid.targetSize, { width: 1280, height: 1856 });

  const optsMax = resolveEnhanceScaleOptions(832, 1216, "max");
  assert.equal(optsMax.effectiveChoice, "max");
  assert.ok(optsMax.targetSize.width * optsMax.targetSize.height <= ENHANCE_MAX_PIXELS);
  assert.ok(optsMax.targetSize.width > optsMax.midSize.width);
  assert.equal(optsMax.targetSize.width % 64, 0);
  assert.equal(optsMax.targetSize.height % 64, 0);
});

test("resolveEnhanceScaleOptions computes 1.5x for 1024x1024 and drops unavailable scales at 3 MP", () => {
  const squareMid = resolveEnhanceScaleOptions(1024, 1024, "1.5x");
  assert.equal(squareMid.midScaleAvailable, true);
  assert.deepEqual(squareMid.midSize, { width: 1536, height: 1536 });
  assert.deepEqual(squareMid.targetSize, { width: 1536, height: 1536 });

  // 1536x2048 is already at 3 MP (3,145,728 px).
  const atCeiling = resolveEnhanceScaleOptions(1536, 2048, "max");
  assert.equal(atCeiling.midScaleAvailable, false);
  assert.equal(atCeiling.maxScaleAvailable, false);
  assert.equal(atCeiling.effectiveChoice, "1x");
  assert.deepEqual(atCeiling.targetSize, { width: 1536, height: 2048 });
});

test("resolveEnhanceDenoise switches cleanly between magnitude interpolation and advanced overrides", () => {
  assert.deepEqual(magnitudeToDenoise(1), { strength: 0.3, noise: 0 });
  assert.deepEqual(magnitudeToDenoise(3), { strength: 0.5, noise: 0 });
  assert.deepEqual(magnitudeToDenoise(5), { strength: 0.7, noise: 0.2 });
  assert.deepEqual(magnitudeToDenoise(1.25), { strength: 0.33, noise: 0 });
  assert.deepEqual(magnitudeToDenoise(3.5), { strength: 0.55, noise: 0.05 });

  assert.equal(clampMagnitude(-10), 1);
  assert.equal(clampMagnitude(99), 5);
  assert.equal(clampMagnitude(Number.NaN), 3);

  assert.deepEqual(
    resolveEnhanceDenoise({
      magnitude: 4.5,
      use_advanced: false,
      strength: 0.2,
      noise: 0.1,
    }),
    { strength: 0.65, noise: 0.15 },
  );

  assert.deepEqual(
    resolveEnhanceDenoise({
      magnitude: 3,
      use_advanced: true,
      strength: 1.5,
      noise: -0.4,
    }),
    { strength: 0.99, noise: 0 },
  );

  assert.equal(clampEnhanceStrength(0), 0.01);
  assert.equal(clampEnhanceStrength(Number.NaN), 0.5);
  assert.equal(clampEnhanceNoise(2), 0.99);
  assert.equal(clampEnhanceNoise(Number.POSITIVE_INFINITY), 0);
});
