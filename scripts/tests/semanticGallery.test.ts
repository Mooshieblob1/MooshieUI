import test from "node:test";
import assert from "node:assert/strict";

import {
  applySemanticScores,
  filterMapPointsByCluster,
  formatSemanticScore,
  hitTestMapPoint,
  projectMapPoint,
  screenToMapWorld,
  zoomAtCursor,
  type MapViewport,
} from "../../src/lib/utils/semanticGallery.ts";
import type { OutputImage, SemanticMapPoint } from "../../src/lib/types/index.ts";

function makeImg(filename: string, galleryFilename?: string): OutputImage {
  return {
    filename,
    subfolder: "",
    type: "output",
    prompt_id: "p1",
    gallery_filename: galleryFilename ?? filename,
  };
}

test("applySemanticScores filters and sorts descending while preserving tie order", () => {
  const images = [
    makeImg("a.png"),
    makeImg("b.png", "sub\\b.png"),
    makeImg("c.png"),
    makeImg("d.png"),
  ];
  const { filtered, scoreByKey } = applySemanticScores(images, [
    { path: "c.png", score: 0.25 },
    { path: "sub/b.png", score: 0.34 },
    { path: "d.png", score: 0.25 },
    { path: "missing.png", score: 0.99 },
  ]);

  assert.deepEqual(
    filtered.map((img) => img.filename),
    ["b.png", "c.png", "d.png"],
  );
  assert.equal(scoreByKey.get("sub/b.png"), 0.34);
  assert.equal(scoreByKey.has("a.png"), false);
});

test("formatSemanticScore clamps and rounds percentage", () => {
  assert.equal(formatSemanticScore(0.314), "31%");
  assert.equal(formatSemanticScore(1.05), "100%");
  assert.equal(formatSemanticScore(-0.2), "0%");
});

test("projectMapPoint, screenToMapWorld, and zoomAtCursor preserve cursor world coordinate", () => {
  const vp: MapViewport = { width: 800, height: 600, panX: 20, panY: -15, zoom: 1.5 };
  const worldBefore = screenToMapWorld(310, 240, vp);
  const zoomed = zoomAtCursor(vp, 310, 240, 2.0);
  const screenAfter = projectMapPoint(worldBefore.x, worldBefore.y, zoomed);

  assert.ok(Math.abs(screenAfter.cx - 310) < 1e-6);
  assert.ok(Math.abs(screenAfter.cy - 240) < 1e-6);
});

test("hitTestMapPoint respects cluster filter and topmost draw order", () => {
  const vp: MapViewport = { width: 600, height: 600, panX: 0, panY: 0, zoom: 1 };
  const pts: SemanticMapPoint[] = [
    { path: "first.png", x: 0, y: 0, cluster_id: 0 },
    { path: "second.png", x: 0, y: 0, cluster_id: 1 },
  ];

  // Center of 600x600 is (300, 300) where both points map.
  const hitAll = hitTestMapPoint(pts, vp, 303, 304, 10, null);
  assert.equal(hitAll?.path, "second.png");

  const hitCluster0 = hitTestMapPoint(pts, vp, 303, 304, 10, 0);
  assert.equal(hitCluster0?.path, "first.png");

  const miss = hitTestMapPoint(pts, vp, 450, 450, 10, null);
  assert.equal(miss, null);

  assert.equal(filterMapPointsByCluster(pts, 1).length, 1);
  assert.equal(filterMapPointsByCluster(pts, null).length, 2);
});
