import assert from "node:assert/strict";
import test from "node:test";
import {
  formatStartupTechnicalDetails,
  summarizeStartupError,
} from "../../src/lib/utils/comfyStartup.ts";

test("formatStartupTechnicalDetails deduplicates error when it already contains log_excerpt", () => {
  const excerpt = "Traceback (most recent call last):\n  File \"main.py\", line 1\nImportError: boom";
  const error = `ComfyUI process exited with exit code: 1 — last log output:\n${excerpt}`;
  assert.equal(formatStartupTechnicalDetails({ error, log_excerpt: excerpt }), error);
});

test("formatStartupTechnicalDetails combines distinct error and log_excerpt", () => {
  const details = formatStartupTechnicalDetails({
    error: "ComfyUI did not start within 120 seconds",
    log_excerpt: "Loading checkpoint...\nCUDA error",
  });
  assert.equal(
    details,
    "ComfyUI did not start within 120 seconds\n\n--- ComfyUI stderr ---\nLoading checkpoint...\nCUDA error",
  );
});

test("formatStartupTechnicalDetails handles single-field and empty payloads", () => {
  assert.equal(formatStartupTechnicalDetails({ error: "only error", log_excerpt: null }), "only error");
  assert.equal(formatStartupTechnicalDetails({ error: "", log_excerpt: "only log" }), "only log");
  assert.equal(formatStartupTechnicalDetails({ error: "  ", log_excerpt: "  " }), "");
});

test("summarizeStartupError extracts first line and strips trailing last log output marker", () => {
  const multi =
    "ComfyUI process exited with exit code: 1 — last log output:\nline 1\nline 2";
  assert.equal(summarizeStartupError(multi), "ComfyUI process exited with exit code: 1");
  assert.equal(
    summarizeStartupError("\n  ComfyUI failed: last log output:\nmore"),
    "ComfyUI failed",
  );
});

test("summarizeStartupError truncates overly long single-line errors", () => {
  const longLine = "A".repeat(200);
  const summary = summarizeStartupError(longLine, 80);
  assert.equal(summary.length, 80);
  assert.ok(summary.endsWith("..."));
});
