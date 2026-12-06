import assert from "node:assert/strict";
import test from "node:test";
import { computeRangePercent } from "../../src/lib/utils/rangeProgress.js";

test("computes percentage for standard non-negative ranges", () => {
  assert.equal(computeRangePercent(0, 0, 100), 0);
  assert.equal(computeRangePercent(50, 0, 100), 50);
  assert.equal(computeRangePercent(100, 0, 100), 100);
});

test("computes percentage for negative and fractional bounds", () => {
  assert.equal(computeRangePercent(-2, -2, 2), 0);
  assert.equal(computeRangePercent(0, -2, 2), 50);
  assert.equal(computeRangePercent(1, -2, 2), 75);
});

test("clamps out-of-range values and handles degenerate bounds", () => {
  assert.equal(computeRangePercent(-10, 0, 10), 0);
  assert.equal(computeRangePercent(25, 0, 10), 100);
  assert.equal(computeRangePercent(5, 10, 10), 0);
  assert.equal(computeRangePercent(5, 10, 5), 0);
});

test("falls back cleanly when inputs are non-finite", () => {
  assert.equal(computeRangePercent(Number.NaN, 10, 50), 0);
  assert.equal(computeRangePercent(50, Number.NaN, Number.NaN), 50);
});
