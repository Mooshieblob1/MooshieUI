import assert from "node:assert/strict";
import test from "node:test";
import {
  DEPTH_PREPROCESSOR_CANDIDATES,
  buildDepthMapFilename,
  buildDepthMapMetadata,
  isControlNetMapBypassed,
  pickAvailableDepthPreprocessor,
  resolveControlNetPrepareSource,
} from "../../src/lib/utils/controlnetPreviewLogic.ts";

test("pickAvailableDepthPreprocessor selects the highest-priority installed node", () => {
  assert.deepEqual(DEPTH_PREPROCESSOR_CANDIDATES, [
    "DepthAnythingV2Preprocessor",
    "DepthAnythingPreprocessor",
    "MiDaS-DepthMapPreprocessor",
  ]);
  assert.equal(
    pickAvailableDepthPreprocessor({
      DepthAnythingV2Preprocessor: true,
      DepthAnythingPreprocessor: true,
      "MiDaS-DepthMapPreprocessor": true,
    }),
    "DepthAnythingV2Preprocessor",
  );
  assert.equal(
    pickAvailableDepthPreprocessor({
      DepthAnythingV2Preprocessor: false,
      DepthAnythingPreprocessor: true,
      "MiDaS-DepthMapPreprocessor": true,
    }),
    "DepthAnythingPreprocessor",
  );
  assert.equal(
    pickAvailableDepthPreprocessor({
      DepthAnythingV2Preprocessor: false,
      DepthAnythingPreprocessor: false,
      "MiDaS-DepthMapPreprocessor": false,
    }),
    null,
  );
});

test("resolveControlNetPrepareSource prevents double-preprocessing on re-run", () => {
  const initial = resolveControlNetPrepareSource(
    "source_photo.png",
    "DepthAnythingV2Preprocessor",
    "DepthAnythingV2Preprocessor",
    null,
  );
  assert.deepEqual(initial, {
    inputImage: "source_photo.png",
    preprocessor: "DepthAnythingV2Preprocessor",
  });

  // After preparing once, slotImage holds the preprocessed output and slotPreprocessor is null.
  const rerun = resolveControlNetPrepareSource(
    "controlnet-preprocessed-123.png",
    null,
    null,
    {
      sourceImage: "source_photo.png",
      preprocessor: "DepthAnythingV2Preprocessor",
    },
  );
  assert.deepEqual(rerun, {
    inputImage: "source_photo.png",
    preprocessor: "DepthAnythingV2Preprocessor",
  });
});

test("buildDepthMapFilename normalizes extensions without duplicating _depth suffix", () => {
  assert.equal(buildDepthMapFilename("portrait_001.jxl"), "portrait_001_depth.png");
  assert.equal(buildDepthMapFilename("folder/scene.webp"), "scene_depth.png");
  assert.equal(buildDepthMapFilename("scene_depth.png"), "scene_depth.png");
  assert.equal(buildDepthMapFilename(null, 42), "depth_42.png");
});

test("buildDepthMapMetadata includes source lineage only when sourceFilename is non-empty", () => {
  assert.deepEqual(
    buildDepthMapMetadata("00012__txt2img__out.png", "DepthAnythingV2Preprocessor"),
    {
      mooshie_depth_from: "00012__txt2img__out.png",
      depth_preprocessor: "DepthAnythingV2Preprocessor",
    },
  );
  assert.deepEqual(
    buildDepthMapMetadata(null, "DepthAnythingPreprocessor"),
    { depth_preprocessor: "DepthAnythingPreprocessor" },
  );
});

test("isControlNetMapBypassed reports true when preprocessor is bypassed with a ready or edited map", () => {
  assert.equal(isControlNetMapBypassed(null, "ready", false), true);
  assert.equal(isControlNetMapBypassed("none", "idle", true), true);
  assert.equal(isControlNetMapBypassed("DepthAnythingV2Preprocessor", "ready", false), false);
  assert.equal(isControlNetMapBypassed(null, "idle", false), false);
});
